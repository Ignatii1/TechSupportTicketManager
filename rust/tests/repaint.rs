//! Перерисовка на месте (rust-0.9.1, найдено на рабочем ПК: Ctrl+щелчок — «Копировать (N)» растёт, на «Выгрузить
//! выбранные (N)» число прежнее, хотя подпись в окне уже новая). На Windows программная отрисовка Slint рисует в тот же
//! буфер только изменившееся (возраст буфера 1 — `ReusedBuffer`, 2 — `SwappedBuffers`). Три одинаковых приложения делают
//! одно и то же: одно рисует с нуля (эталон), другое — на месте в свой буфер, третье — в два буфера по очереди; после
//! каждого щелчка картинки равны. Одна проверка на процесс — платформа ставится раз.

mod common;
#[path = "common/look.rs"]
mod look;

use common::window::{install, pump_until};
use slint::platform::WindowEvent;
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::intraservice::Client;

fn tasks(count: i32) -> common::Reply {
    let rows: Vec<String> = (1..=count).map(|id| format!(r#"{{"Id":{id},"Name":"Заявка {id}","StatusId":28}}"#)).collect();
    common::Reply::json(&format!(
        r#"{{"Tasks":[{}],"Statuses":[{{"Id":28,"Name":"Закрыта"}}],"Paginator":{{"Count":{count},"Page":1,"PageCount":1}}}}"#,
        rows.join(",")
    ))
}

type Screen = Vec<PremultipliedRgbaColor>;

/// Одно приложение: окно (поиска или доски) и его буфер(ы) — два, если буферы меняются по очереди. Тип отрисовки — на каждый кадр, как
/// у Slint на Windows (`i-slint-backend-winit` `renderer/sw.rs`: по возрасту буфера): новый буфер — с нуля, прежний — на
/// месте (`mode`).
struct Run {
    app: App,
    search: Rc<MinimalSoftwareWindow>,
    mode: RepaintBufferType,
    screens: Vec<Screen>,
    fresh: Vec<bool>,
    frame: usize,
}

impl Run {
    fn draw(&mut self, size: PhysicalSize) -> &Screen {
        let (width, n) = (size.width as usize, self.screens.len());
        if self.screens[0].len() != width * size.height as usize {
            // окно стало другого размера — буферы новые (возраст 0)
            self.screens = vec![vec![PremultipliedRgbaColor::default(); width * size.height as usize]; n];
            self.fresh = vec![true; n];
        }
        let i = self.frame % n;
        let (screen, fresh, mode) = (&mut self.screens[i], &mut self.fresh[i], self.mode);
        self.search.draw_if_needed(|r| {
            r.set_repaint_buffer_type(if *fresh { RepaintBufferType::NewBuffer } else { mode });
            r.render(screen, width);
            *fresh = false;
        });
        self.frame += 1;
        &self.screens[i]
    }
}

/// Сколько ступеней цвета (из 255) не считаем разницей: скруглённый угол, который разрезала граница перерисовки, Slint сглаживает
/// чуть иначе (до 7 ступеней на 8 точек у кнопок готовых поисков, 1.2.0) — глазом не видно. Забытая линия и старая заливка
/// строки — это от двадцати.
const SAME: u8 = 8;

fn other(x: &PremultipliedRgbaColor, y: &PremultipliedRgbaColor) -> bool {
    [(x.red, y.red), (x.green, y.green), (x.blue, y.blue), (x.alpha, y.alpha)].iter().any(|(a, b)| a.abs_diff(*b) > SAME)
}

fn differ(a: &Screen, b: &Screen) -> usize {
    a.iter().zip(b).filter(|(x, y)| other(x, y)).count()
}

/// Где картинки разошлись: (x0, y0, x1, y1) в пикселях окна — в сообщении проверки (на CI картинок не посмотреть).
fn where_differ(a: &Screen, b: &Screen, width: usize) -> Option<(usize, usize, usize, usize)> {
    let mut boxed: Option<(usize, usize, usize, usize)> = None;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if other(x, y) {
            let (px, py) = (i % width, i / width);
            boxed = Some(boxed.map_or((px, py, px, py), |(x0, y0, x1, y1)| (x0.min(px), y0.min(py), x1.max(px), y1.max(py))));
        }
    }
    boxed
}

fn open(windows: &common::window::Windows, url: &str, n: usize) -> (App, Rc<MinimalSoftwareWindow>) {
    let dir = std::env::temp_dir().join(format!("tb-rs-repaint-{n}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), "[]").unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(url, "me", "p", Duration::from_secs(10))));
    // окна приложения по порядку создания: доска, быстрое добавление, поиск, настройки
    let search = windows.borrow()[4 * n + 2].clone();
    app.finder.set_folder(r"D:\База".into()); // папка — одна у всех: своя временная разнилась бы в картинке
    (app, search)
}

/// Нарисованное на месте — то же, что с нуля.
#[track_caller]
fn same_everywhere(runs: &mut [Run], size: PhysicalSize, at: &str) {
    let reference = runs[0].draw(size).clone();
    for (i, name) in [(1, "на месте"), (2, "два буфера")] {
        let screen = runs[i].draw(size);
        assert_eq!(
            differ(screen, &reference),
            0,
            "{at}: {name} нарисовано не то, что с нуля, место {:?} из {}×{}",
            where_differ(screen, &reference, size.width as usize),
            size.width,
            size.height
        );
    }
}

/// Доска: двенадцать карточек в двух колонках (во «Входящих» — девять, колонка прокручивается), одна просрочена.
fn open_board(windows: &common::window::Windows, n: usize) -> (App, Rc<MinimalSoftwareWindow>) {
    let dir = std::env::temp_dir().join(format!("tb-rs-repaint-board-{n}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cards: Vec<String> = (1..=12)
        .map(|i| {
            let status = if i <= 9 { "Inbox" } else { "InProgress" };
            let old = if i == 2 { r#", "StatusChangedAt": "2025-01-01T09:00:00+03:00""# } else { "" };
            // у десятой — номер, ссылка, длинное описание и двадцать заметок: панель есть куда прокрутить при любом шрифте (у Windows он уже,
            // и одного описания на это не хватало)
            let text = "Не печатает с утра, перезагрузка не помогла. ".repeat(12);
            let notes: Vec<String> =
                (100..120).map(|n| format!(r#"{{"Id": "00000000-0000-4000-8000-{n:012}", "Text": "звонок {n}"}}"#)).collect();
            let full = if i == 10 {
                let notes = notes.join(",");
                format!(r#", "IntraserviceId": 702180, "Url": "https://hd.example/1", "Description": "{text}", "Notes": [{notes}]"#)
            } else {
                String::new()
            };
            format!(r#"{{"Id": "00000000-0000-4000-8000-{i:012}", "Title": "Заявка {i}: принтер не печатает", "Status": "{status}"{old}{full}}}"#)
        })
        .collect();
    std::fs::write(dir.join("tickets.json"), format!("[{}]", cards.join(","))).unwrap();
    let at = windows.borrow().len();
    let app = App::open(&dir, true).unwrap();
    app.window.show().unwrap();
    let window = windows.borrow()[at].clone();
    (app, window)
}

/// Мышь по карточкам, выбор и прокрутка колонки колесом на дробных масштабах — как целый кадр.
fn the_board_is_repainted_where_it_stands(windows: &common::window::Windows) {
    use RepaintBufferType::*;
    let mut runs: Vec<Run> = [NewBuffer, ReusedBuffer, SwappedBuffers]
        .into_iter()
        .enumerate()
        .map(|(n, mode)| {
            let (app, search) = open_board(windows, n);
            let count = if mode == SwappedBuffers { 2 } else { 1 };
            Run { app, search, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0 }
        })
        .collect();
    for scale in [1.1f32, 1.25, 1.5, 1.75] {
        let size = PhysicalSize::new((1100.0 * scale) as u32, (720.0 * scale) as u32);
        for r in &mut runs {
            r.search.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
            r.search.set_size(size);
            r.app.window.invoke_select("".into());
            r.app.window.set_panel_open(false);
        }
        slint::platform::update_timers_and_animations();
        for r in &mut runs {
            r.search.request_redraw();
            r.draw(size);
            if r.screens.len() == 2 {
                r.search.request_redraw();
                r.draw(size);
            }
        }
        let card = |i: usize| {
            let number = if i == 10 { "#702180 " } else { "" };
            look::place(&runs[0].app.window, &format!("{number}Заявка {i}: принтер не печатает"), look::Role::ListItem)
        };
        let cards = [card(1), card(2), card(3), card(10), card(2), card(1)];
        let move_to = |runs: &[Run], (x, y): (f32, f32)| {
            for r in runs {
                r.search.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
            }
            slint::platform::update_timers_and_animations();
        };
        for (i, c) in cards.iter().enumerate() {
            move_to(&runs, c.centre());
            same_everywhere(&mut runs, size, &format!("доска, масштаб {scale}, мышь на карточке, шаг {i}"));
        }
        for i in [3u32, 10] {
            for r in &runs {
                r.app.window.invoke_select(format!("00000000-0000-4000-8000-{i:012}").into());
            }
            slint::platform::update_timers_and_animations();
            same_everywhere(&mut runs, size, &format!("доска, масштаб {scale}, выбрана карточка {i}"));
        }
        // панель: мышь по её полям и прокрутка — линии над полем заметки и слева от панели на месте
        let panel = look::place(&runs[0].app.window, "Заявка", look::Role::Complementary);
        let (x, y) = panel.centre();
        let label = |runs: &[Run]| look::place(&runs[0].app.window, "Статус", look::Role::Text).y;
        let before = label(&runs);
        for (step, dy) in [-13.0f32, -37.0, -41.0, 29.0].into_iter().enumerate() {
            move_to(&runs, (x, y + 20.0 * step as f32));
            for r in &runs {
                let position = LogicalPosition::new(x, y);
                r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy });
            }
            slint::platform::update_timers_and_animations();
            same_everywhere(&mut runs, size, &format!("доска, масштаб {scale}, прокрутка панели, шаг {step}"));
        }
        let moved = before - label(&runs);
        assert!((moved - 62.0).abs() < 1.0, "проверка сама: панель прокрутилась на все 62 точки, а не на {moved}");
        for r in &runs {
            r.app.window.set_panel_open(false);
        }
        slint::platform::update_timers_and_animations();
        same_everywhere(&mut runs, size, &format!("доска, масштаб {scale}, панель закрыта"));
        let first = |runs: &[Run]| look::place(&runs[0].app.window, "Заявка 4: принтер не печатает", look::Role::ListItem);
        let before = first(&runs);
        let (x, y) = before.centre();
        move_to(&runs, (x, y));
        for step in 0..3 {
            for r in &runs {
                let position = LogicalPosition::new(x, y);
                r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -37.0 });
            }
            slint::platform::update_timers_and_animations();
            same_everywhere(&mut runs, size, &format!("доска, масштаб {scale}, прокрутка колесом, шаг {step}"));
        }
        assert!(first(&runs).y < before.y - 30.0, "проверка сама: колесо прокрутило колонку");
        for r in &runs {
            let position = LogicalPosition::new(x, y);
            r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: 1000.0 });
            r.search.dispatch_event(WindowEvent::PointerExited);
        }
        slint::platform::update_timers_and_animations();
    }
}

#[test]
fn the_windows_are_repainted_where_they_stand() {
    let (windows, jobs) = install();
    let finder = catch_unwind(AssertUnwindSafe(|| picked_rows_are_repainted_where_they_stand(&windows, &jobs)));
    let board = catch_unwind(AssertUnwindSafe(|| the_board_is_repainted_where_it_stands(&windows)));
    assert!(finder.is_ok() && board.is_ok(), "перерисовка: окно поиска цело — {}, доска цела — {}", finder.is_ok(), board.is_ok());
}

fn picked_rows_are_repainted_where_they_stand(windows: &common::window::Windows, jobs: &common::window::Jobs) {
    use RepaintBufferType::*;
    // окна: доска, быстрое добавление, поиск — у каждого приложения по три
    let (url, _) = common::route(|p| match p {
        p if p.starts_with("/api/task?") => tasks(6),
        _ => common::Reply::new(404, "text/plain", "мимо"),
    });
    let mut runs: Vec<Run> = [NewBuffer, ReusedBuffer, SwappedBuffers]
        .into_iter()
        .enumerate()
        .map(|(n, mode)| {
            let (app, search) = open(windows, &url, n);
            let count = if mode == SwappedBuffers { 2 } else { 1 };
            Run { app, search, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0 }
        })
        .collect();

    // и со списком, прокрученным на дробное число точек: граница строки — всё равно на целом пикселе
    for (scale, scroll) in [(1.0f32, 0.0f32), (1.25, 0.0), (1.5, 0.0), (1.75, 0.0), (1.25, -7.3), (1.5, -3.9)] {
        let size = PhysicalSize::new((1000.0 * scale) as u32, (700.0 * scale) as u32);
        for r in &mut runs {
            r.search.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
            r.search.set_size(size);
            r.app.window.invoke_server_search("принтер".into());
        }
        // и справочники (здесь — отказ, строка о нём над условиями): пришли бы посреди шагов — панель условий сменила бы
        // высоту, и сравнивался бы не перерисованный щелчок, а она (на Windows так и было)
        pump_until(jobs, || {
            runs.iter().all(|r| {
                let f = &r.app.finder;
                // и колонка «База знаний»: она приходит вторым ответом (1.2.0)
                let known = f.get_rows().row_count() == 6 && f.get_rows().iter().all(|r| r.base != 0);
                known && !f.get_busy() && !f.get_reference_notes().is_empty()
            })
        });
        for r in &mut runs {
            r.app.finder.set_list_viewport_y(scroll);
            r.search.request_redraw();
            r.draw(size);
            if r.screens.len() == 2 {
                r.search.request_redraw();
                r.draw(size);
            }
        }
        // щелчок, Ctrl+щелчок, ещё Ctrl, Ctrl снимает, Shift — подряд, щелчок
        for (step, (row, ctrl, shift)) in
            [(0, false, false), (2, true, false), (4, true, false), (2, true, false), (5, false, true), (1, false, false)]
                .into_iter()
                .enumerate()
        {
            for r in &runs {
                r.app.finder.invoke_pick(row, ctrl, shift);
            }
            pump_until(jobs, || runs.iter().all(|r| !r.app.finder.get_preview_busy()));
            slint::platform::update_timers_and_animations();
            let labels: Vec<String> = runs.iter().map(|r| r.app.finder.get_picked_label().to_string()).collect();
            assert!(labels.iter().all(|l| *l == labels[0]), "подписи одинаковы у всех трёх: {labels:?}");
            same_everywhere(&mut runs, size, &format!("масштаб {scale}, прокрутка {scroll}, шаг {step} ({})", labels[0]));
        }
        // мышь по строкам: перерисовывается ровно одна — и та, что над ней, и та, что под ней, остаются целы
        let (top, left) = (runs[0].app.finder.get_list_top(), runs[0].app.finder.get_list_left());
        let row = runs[0].app.finder.get_list_viewport_height() / 6.0;
        for i in [0, 1, 2, 3, 4, 3, 1, 0] {
            let position = LogicalPosition::new(left + 300.0, top + scroll + (i as f32 + 0.5) * row);
            for r in &runs {
                r.search.dispatch_event(WindowEvent::PointerMoved { position });
            }
            same_everywhere(&mut runs, size, &format!("масштаб {scale}, прокрутка {scroll}, мышь на строке {i}"));
        }
        for r in &runs {
            r.search.dispatch_event(WindowEvent::PointerExited);
        }
    }
}
