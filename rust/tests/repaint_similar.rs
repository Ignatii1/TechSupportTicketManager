//! «Похожие решённые» (1.6.0, проверка 22) рисуются на месте так же, как целым кадром, и на дробных масштабах: строки под мышью,
//! раскрыть и закрыть, прокрутка панели. Как `repaint_centre.rs`, своим процессом: платформа Slint ставится раз.

mod common;
#[path = "common/repaint_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/similar_kit.rs"]
mod similar_kit;

use common::window::{Jobs, Windows, install};
use kit::{Run, resize, same_everywhere};
use similar_kit::*;
use slint::platform::software_renderer::RepaintBufferType;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use std::fs;
use std::time::Duration;
use ticketboard::app::App;

const CARD: &str = "00000000-0000-4000-8000-000000000001";

/// Три приложения из одинаковых папок (путь на экране не виден): эталон, один буфер, два.
fn three(windows: &Windows, scale: u32) -> Vec<Run> {
    use RepaintBufferType::*;
    let modes = [NewBuffer, ReusedBuffer, SwappedBuffers];
    modes
        .into_iter()
        .enumerate()
        .map(|(n, mode)| {
            let dir = std::env::temp_dir().join(format!("tb-rs-repaint-similar-{scale}-{n}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let card = format!(r#"[{{"Id": "{CARD}", "Title": "alpha bravo", "Status": "Inbox", "IntraserviceId": 702180}}]"#);
            fs::write(dir.join("tickets.json"), card).unwrap();
            let tickets: Vec<Tk> = (0..5)
                .map(|i| Tk {
                    day: ["2026-04-05", "2026-04-04", "2026-04-03", "2026-04-02", "2026-04-01"][i as usize],
                    more: vec![said("2026-03-10T10:00", &format!("комментарий заявки {i}: проверил порт и очередь печати"))],
                    ..tk(11 + i, &format!("alpha bravo {}", ["kilo", "lima", "mike", "november", "oscar"][i as usize]))
                })
                .collect();
            write_base(&dir.join("knowledge"), &tickets);
            rules_give(&dir.join("knowledge"), "alpha bravo", &["Закрыта"], &[11, 12, 13, 14, 15]);
            // разбор заявки агентом (1.9.0) — над ними
            fs::create_dir(dir.join("knowledge/answers")).unwrap();
            let answer =
                "# x\n\nСуть: стоит служба печати, очередь не движется.\n\n## Что сделать\n1. Перезапустить её.\n2. Напечатать пробную.\n";
            fs::write(dir.join("knowledge/answers/702180.md"), answer).unwrap();
            let at = windows.borrow().len();
            let app = App::open(&dir, true).unwrap();
            app.window.show().unwrap();
            let search = windows.borrow()[at].clone();
            let count = if mode == SwappedBuffers { 2 } else { 1 };
            Run { app, search, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0, shown: 0 }
        })
        .collect()
}

fn all(runs: &[Run], act: impl Fn(&Run)) {
    runs.iter().for_each(act);
    slint::platform::update_timers_and_animations();
}

/// Цвета и полоса прокрутки меняются не сразу: сравнивается то, что стало.
fn still() {
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
    }
}

fn point(r: &Run, x: f32, y: f32) {
    r.search.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
}

fn click(r: &Run, x: f32, y: f32) {
    point(r, x, y);
    let position = LogicalPosition::new(x, y);
    r.search.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    r.search.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
}

#[track_caller]
fn all_wait(jobs: &Jobs, runs: &[Run], what: &str, done: impl Fn(&Run) -> bool) {
    until(jobs, || runs.iter().all(&done));
    assert!(runs.iter().all(&done), "{what}");
}

#[test]
fn similar_solved_tickets_are_repainted_where_they_stand() {
    let (windows, jobs) = install();
    for (n, scale) in [1.1f32, 1.25, 1.5, 1.75].into_iter().enumerate() {
        let mut runs = three(&windows, n as u32);
        // высокое окно: раздел весь на экране (что за краем прокрутки, по имени не найти); для прокрутки окно потом убавляется
        let size = PhysicalSize::new((1100.0 * scale) as u32, (1500.0 * scale) as u32);
        resize(&mut runs, scale, size);
        all(&runs, |r| r.app.window.invoke_select(CARD.into()));
        all_wait(&jobs, &runs, &format!("масштаб {scale}: пять строк раздела"), |r| rows(&r.app.window).len() == 5);
        still();
        let at = |step: &str| format!("масштаб {scale}: {step}");
        same_everywhere(&mut runs, size, &at("раздел появился"));
        let (x, y) = look::place(&runs[0].app.window, "Разбор заявки", look::Role::Button).centre();
        for (seen, what) in [(true, "разбор раскрыт"), (false, "разбор закрыт")] {
            all(&runs, |r| click(r, x, y));
            assert!(runs.iter().all(|r| sees(&r.app.window, "2. Напечатать пробную.") == seen), "{}", at(what));
            still();
            same_everywhere(&mut runs, size, &at(what));
        }
        let labels = rows(&runs[0].app.window);
        let centre = |runs: &[Run], i: usize| row_place(&runs[0].app.window, &labels[i]).centre();
        for i in [0, 1, 2, 1, 0] {
            let (x, y) = centre(&runs, i);
            all(&runs, |r| point(r, x, y));
            still();
            same_everywhere(&mut runs, size, &at(&format!("мышь на строке {i}")));
        }
        for (i, what) in [(0, "раскрыта первая"), (1, "раскрыта вторая"), (1, "закрыта")] {
            let (x, y) = centre(&runs, i);
            all(&runs, |r| click(r, x, y));
            if what != "закрыта" {
                let comment = format!("комментарий заявки {i}:");
                all_wait(&jobs, &runs, &at(&format!("{what}: комментарии на экране")), |r| {
                    sees(&r.app.window, &comment)
                });
            }
            still();
            same_everywhere(&mut runs, size, &at(what));
        }
        let (x, y) = centre(&runs, 0);
        all(&runs, |r| click(r, x, y));
        all_wait(&jobs, &runs, &at("снова раскрыта первая"), |r| sees(&r.app.window, "комментарий заявки 0:"));
        let size = PhysicalSize::new(size.width, (620.0 * scale) as u32);
        resize(&mut runs, scale, size);
        still();
        same_everywhere(&mut runs, size, &at("низкое окно"));
        for dy in [-13.0f32, -37.0, -200.0, -300.0, 29.0, 1000.0] {
            let position = LogicalPosition::new(x, 350.0);
            all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy }));
            still();
            same_everywhere(&mut runs, size, &at(&format!("прокрутка панели {dy}")));
        }
        all(&runs, |r| point(r, 40.0, 40.0));
        still();
        same_everywhere(&mut runs, size, &at("мышь ушла"));
    }
}
