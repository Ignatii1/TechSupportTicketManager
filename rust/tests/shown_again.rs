//! Окно снова показано — нарисовано целиком (найдено пользователем на рабочем ПК: после скрытия окно пустое, элементы
//! проявляются по одному при наведении). Slint на Windows рисует в тот же буфер только изменившееся (`ReusedBuffer`,
//! `i-slint-backend-winit` `renderer/sw.rs`) и выводит на экран только эти куски (`present_with_damage`); скрытое окно
//! Windows картинку теряет, а Slint об этом не знает (обход у Slint 1.18.1 — только для свёртывания: размер 0). Здесь —
//! то же без экрана: кадр, окно спрятано, показано нашим путём; следующий кадр обязан вывести всё окно, а не ничего.
//! Окна: доска (трей, клавиша), быстрое добавление, поиск, «База знаний» (1.5.0). Одна проверка на процесс — платформа ставится раз.
//!
//! Второй путь (1.0.2) — окно развернули из панели задач: мимо нашего кода, winit шлёт `Resized` прежнего размера
//! (свёрнутое — `Resized(0,0)`, `Occluded` на Windows не бывает). Slint на нулевой размер сбрасывает буфер (`occluded`), и
//! если, пока окно свёрнуто, в нём что-то поменялось, полный кадр уходит в свёрнутое окно — в никуда; после развёртывания
//! менять нечего, кадр пустой. Здесь события winit отдаются тому же `repaint::on_event`, что фильтр окна в приложении.

mod common;

use common::window::install;
use slint::ComponentHandle;
use slint::PhysicalSize;
use slint::platform::WindowEvent;
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::winit_030::winit::dpi::PhysicalSize as WinitSize;
use slint::winit_030::winit::event::WindowEvent as WinitEvent;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use ticketboard::app::repaint::{Epoch, on_event};
use ticketboard::app::{App, show_board};

const SIZE: PhysicalSize = PhysicalSize { width: 900, height: 600 };
/// Окно быстрого добавления — своего размера (`CaptureWindow` в board.slint): на Windows Slint ставит окну его, а здесь
/// окно без экрана размер не меняет — проверке он задан сразу.
const CAPTURE: PhysicalSize = PhysicalSize { width: 520, height: 180 };

/// Буфер окна, как у softbuffer на Windows: первый кадр — с нуля, дальше — на месте. Ответ — что выведено на экран
/// (прямоугольник перерисованного; ничего — None).
struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    size: PhysicalSize,
    pixels: Vec<PremultipliedRgbaColor>,
    fresh: bool,
}

impl Screen {
    fn new(window: Rc<MinimalSoftwareWindow>, size: PhysicalSize) -> Screen {
        window.set_size(size);
        window.dispatch_event(WindowEvent::Resized { size: size.to_logical(1.0) });
        Screen { window, size, pixels: vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize], fresh: true }
    }

    /// Всё окно как прямоугольник.
    fn whole(&self) -> Option<(i32, i32, u32, u32)> {
        Some((0, 0, self.size.width, self.size.height))
    }

    fn draw(&mut self) -> Option<(i32, i32, u32, u32)> {
        let mut shown = None;
        let (pixels, fresh, width) = (&mut self.pixels, &mut self.fresh, self.size.width as usize);
        self.window.draw_if_needed(|r| {
            r.set_repaint_buffer_type(if *fresh { RepaintBufferType::NewBuffer } else { RepaintBufferType::ReusedBuffer });
            let region = r.render(pixels, width);
            *fresh = false;
            let (at, size) = (region.bounding_box_origin(), region.bounding_box_size());
            if size.width > 0 && size.height > 0 {
                shown = Some((at.x, at.y, size.width, size.height));
            }
        });
        shown
    }
}

/// Окно показано, кадр нарисован; спрятано (крестик, клавиша); снова показано `show` — следующий кадр выводит всё окно.
fn whole_after_show_again(window: Rc<MinimalSoftwareWindow>, size: PhysicalSize, hide: &dyn Fn(), show: &dyn Fn()) {
    show();
    let mut screen = Screen::new(window, size);
    assert_eq!(screen.draw(), screen.whole(), "первый кадр — всё окно");
    assert_eq!(screen.draw(), None, "ничего не менялось — ничего не выведено (проверка сама: буфер на месте)");
    hide();
    show();
    let drawn = screen.draw();
    assert_eq!(drawn, screen.whole(), "показали снова — выведено всё окно, а не пустота");
}

/// Окно с кадром на экране свёрнуто в панель задач; пока свёрнуто, `change` что-то поменял (кадр — в никуда); развёрнуто —
/// следующий кадр выводит всё окно. Событие не о размере (`Focused`) кадра не просит.
fn whole_after_restore<W: Epoch>(component: &W, window: Rc<MinimalSoftwareWindow>, size: PhysicalSize, change: &dyn Fn()) {
    let _ = component.show();
    component.window().request_redraw(); // окно уже рисовали прежние сценарии: первый кадр — по просьбе
    let mut screen = Screen::new(window, size);
    assert_eq!(screen.draw(), screen.whole(), "первый кадр — всё окно");
    assert_eq!(screen.draw(), None, "ничего не менялось — ничего не выведено");
    let weak = component.as_weak();
    let _ = on_event(&weak, &WinitEvent::Resized(WinitSize::new(0, 0))); // свёрнуто
    screen.fresh = true; // Slint: размер 0 → `occluded(true)` → буфер новый
    change();
    assert_eq!(screen.draw(), screen.whole(), "свёрнутое окно поменялось — кадр целиком, но в никуда");
    let _ = on_event(&weak, &WinitEvent::Focused(true));
    assert_eq!(screen.draw(), None, "событие не о размере — кадра не просит");
    let _ = on_event(&weak, &WinitEvent::Resized(WinitSize::new(size.width, size.height))); // развёрнуто
    assert_eq!(screen.draw(), screen.whole(), "развернули из панели задач — выведено всё окно, а не пустота");
}

#[test]
fn a_window_shown_again_is_drawn_whole() {
    let (windows, _jobs) = install();
    let dir = std::env::temp_dir().join(format!("tb-rs-shown-again-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), r#"[{"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Первая", "Status": "Inbox"}]"#)
        .unwrap();
    let app = App::open(&dir, true).unwrap();
    // окна по порядку создания: доска, быстрое добавление, поиск
    let (board, capture, search) = {
        let w = windows.borrow();
        (w[0].clone(), w[1].clone(), w[2].clone())
    };

    let mut failures = Vec::new();
    let mut scenario = |name: &str, run: &mut dyn FnMut()| {
        if let Err(e) = catch_unwind(AssertUnwindSafe(run)) {
            let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failures.push(format!("{name}: {why}"));
        }
    };

    scenario("доска (трей, клавиша)", &mut || {
        whole_after_show_again(board.clone(), SIZE, &|| show_board(&app.window, false), &|| show_board(&app.window, true));
    });
    scenario("быстрое добавление", &mut || {
        whole_after_show_again(capture.clone(), CAPTURE, &|| app.capture.hide().unwrap(), &|| app.window.invoke_new_ticket());
    });
    scenario("поиск", &mut || {
        whole_after_show_again(search.clone(), SIZE, &|| app.finder.hide().unwrap(), &|| app.window.invoke_open_search());
    });

    // развёрнуто из панели задач: в свёрнутом окне поменялось поле
    let settings = windows.borrow()[3].clone();
    let centre = windows.borrow()[4].clone();
    scenario("база знаний", &mut || {
        whole_after_show_again(centre.clone(), SIZE, &|| app.centre.hide().unwrap(), &|| app.show_centre());
    });
    scenario("доска: развёрнута из панели задач", &mut || {
        whole_after_restore(&app.window, board.clone(), SIZE, &|| app.window.set_search_text("свёрнуто".into()));
    });
    scenario("быстрое добавление: развёрнуто из панели задач", &mut || {
        whole_after_restore(&app.capture, capture.clone(), CAPTURE, &|| app.capture.set_text("свёрнуто".into()));
    });
    scenario("поиск: развёрнут из панели задач", &mut || {
        whole_after_restore(&app.finder, search.clone(), SIZE, &|| app.finder.set_words("свёрнуто".into()));
    });
    scenario("настройки: развёрнуты из панели задач", &mut || {
        whole_after_restore(&app.settings, settings.clone(), SIZE, &|| app.settings.set_base_url("свёрнуто".into()));
    });
    scenario("база знаний: развёрнута из панели задач", &mut || {
        whole_after_restore(&app.centre, centre.clone(), SIZE, &|| app.centre.set_folder("свёрнуто".into()));
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
