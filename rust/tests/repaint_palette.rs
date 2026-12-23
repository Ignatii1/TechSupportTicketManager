//! Быстрый поиск поверх доски (1.4.0) рисуется на месте так же, как целым кадром, и на дробных масштабах: набор, стрелки, мышь по строкам,
//! прокрутка списка и просмотра, закрытие. Как в `repaint.rs`, но своим процессом: платформа Slint ставится раз.

mod common;
#[path = "common/repaint_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::install;
use kit::{Run, resize, same_everywhere, three_boards};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize, SharedString};
use std::time::Duration;

fn all(runs: &[Run], act: impl Fn(&Run)) {
    runs.iter().for_each(act);
    slint::platform::update_timers_and_animations();
}

/// Полоса прокрутки появляется и растёт 150 мс (стиль Fluent) — у каждого окна в свой миг: сравнивается то, что стало.
fn still() {
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
    }
}

#[test]
fn the_quick_search_is_repainted_where_it_stands() {
    let (windows, _jobs) = install();
    let mut runs = three_boards(&windows);
    for r in &runs {
        r.app.use_palette_pause(Duration::ZERO);
        r.app.use_preview_delay(Duration::ZERO);
    }
    for scale in [1.1f32, 1.25, 1.5, 1.75] {
        // самое маленькое окно: список и просмотр прокручиваются
        let size = PhysicalSize::new((960.0 * scale) as u32, (480.0 * scale) as u32);
        resize(&mut runs, scale, size);
        let at = |step: &str| format!("масштаб {scale}: {step}");
        all(&runs, |r| look::key(r.app.window.window(), "k", true));
        assert!(runs.iter().all(|r| r.app.window.get_palette_open()), "проверка сама: Ctrl+K открыл");
        same_everywhere(&mut runs, size, &at("открыт"));
        for letter in ["з", "а", "я"] {
            all(&runs, |r| look::key(r.app.window.window(), SharedString::from(letter), false));
            still();
            same_everywhere(&mut runs, size, &at(&format!("буква «{letter}»")));
        }
        for i in 0..6 {
            all(&runs, |r| look::key(r.app.window.window(), Key::DownArrow, false));
            same_everywhere(&mut runs, size, &at(&format!("стрелка {i}")));
        }
        let layer = look::place(&runs[0].app.window, "Быстрый поиск", look::Role::Search);
        let (left, right) = ((layer.x + 100.0, layer.y + 140.0), (layer.right() - 100.0, layer.y + 90.0));
        for (x, y) in [left, (left.0, left.1 + 38.0), (left.0, left.1 + 60.0), right, (right.0, layer.bottom() - 60.0), left] {
            all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) }));
            same_everywhere(&mut runs, size, &at(&format!("мышь в {x}, {y}")));
        }
        for (what, (x, y)) in [("список", left), ("просмотр", right)] {
            for dy in [13.0f32, 200.0, -7.0, -29.0, 11.0] {
                let position = LogicalPosition::new(x, y);
                all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy }));
                same_everywhere(&mut runs, size, &at(&format!("прокрутка: {what}, {dy}")));
            }
        }
        all(&runs, |r| look::key(r.app.window.window(), Key::Escape, false));
        assert!(runs.iter().all(|r| !r.app.window.get_palette_open()), "проверка сама: Esc закрыл");
        same_everywhere(&mut runs, size, &at("закрыт"));
    }
}
