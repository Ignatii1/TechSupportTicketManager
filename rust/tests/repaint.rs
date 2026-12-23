//! Перерисовка на месте (rust-0.9.1, найдено на рабочем ПК: Ctrl+щелчок — «Копировать (N)» растёт, на «Выгрузить
//! выбранные (N)» число прежнее, хотя подпись в окне уже новая). На Windows программная отрисовка Slint рисует в тот же
//! буфер только изменившееся (возраст буфера 1 — `ReusedBuffer`, 2 — `SwappedBuffers`). Три одинаковых приложения делают
//! одно и то же: одно рисует с нуля (эталон), другое — на месте в свой буфер, третье — в два буфера по очереди; после
//! каждого щелчка картинки равны. Одна проверка на процесс — платформа ставится раз.

mod common;
#[path = "common/repaint_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::{install, pump_until};
use kit::{Run, same_everywhere, three_boards};
use slint::platform::WindowEvent;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::{LogicalPosition, Model, PhysicalSize};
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

fn open(windows: &common::window::Windows, url: &str, n: usize) -> (App, Rc<MinimalSoftwareWindow>) {
    let dir = std::env::temp_dir().join(format!("tb-rs-repaint-{n}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), "[]").unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(url, "me", "p", Duration::from_secs(10))));
    // окна приложения по порядку создания: доска, быстрое добавление, поиск, настройки, база знаний
    let search = windows.borrow()[5 * n + 2].clone();
    app.finder.set_folder(r"D:\База".into()); // папка — одна у всех: своя временная разнилась бы в картинке
    (app, search)
}

/// Мышь по карточкам, выбор и прокрутка колонки колесом на дробных масштабах — как целый кадр.
fn the_board_is_repainted_where_it_stands(windows: &common::window::Windows) {
    let mut runs = three_boards(windows);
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
            Run { app, search, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0, shown: 0 }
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
