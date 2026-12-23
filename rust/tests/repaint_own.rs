//! Доска своего режима (1.7.0, проверка 16) рисуется на месте так же, как целым кадром, и на дробных масштабах: без кнопок
//! поиска и импорта, со своими названиями колонок. Как `repaint_similar.rs`, своим процессом: платформа Slint ставится раз.

mod common;
#[path = "common/repaint_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::{Windows, install};
use kit::{Run, resize, same_everywhere};
use look::{Role, find};
use slint::platform::software_renderer::RepaintBufferType;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use std::fs;
use std::time::Duration;
use ticketboard::app::App;

const CARD: &str = "00000000-0000-4000-8000-000000000001";

fn three(windows: &Windows) -> Vec<Run> {
    use RepaintBufferType::*;
    [NewBuffer, ReusedBuffer, SwappedBuffers]
        .into_iter()
        .enumerate()
        .map(|(n, mode)| {
            let dir = std::env::temp_dir().join(format!("tb-rs-repaint-own-{n}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("tickets.json"),
                format!(
                    r#"[{{"Id": "{CARD}", "Title": "Купить картридж", "Status": "Inbox"}},
                        {{"Id": "00000000-0000-4000-8000-000000000002", "Title": "Принтер", "Status": "InProgress", "IntraserviceId": 702180}}]"#
                ),
            )
            .unwrap();
            fs::write(dir.join("settings.json"), r#"{"UseIntraservice": false, "ColumnTitles": ["Стол", "Дела", "Жду", "Сдано"]}"#)
                .unwrap();
            let at = windows.borrow().len();
            let app = App::open(&dir, true).unwrap();
            app.window.show().unwrap();
            let search = windows.borrow()[at].clone();
            let count = if mode == SwappedBuffers { 2 } else { 1 };
            Run { app, search, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0, shown: 0 }
        })
        .collect()
}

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

#[test]
fn the_own_board_repaints_like_a_full_frame() {
    let (windows, _jobs) = install();
    let mut runs = three(&windows);
    let size = PhysicalSize::new(1400, 900);
    resize(&mut runs, 1.0, size);
    for name in ["Стол", "Дела", "Жду", "Сдано"] {
        assert_eq!(find(&runs[0].app.window, name, Role::List).len(), 1, "проверка сама: колонка «{name}»");
    }
    assert_eq!(find(&runs[0].app.window, "Новая задача", Role::Button).len(), 1, "проверка сама: свой режим");
    assert!(find(&runs[0].app.window, "Поиск заявок", Role::Button).is_empty(), "проверка сама: поиска нет");
    for scale in [1.1f32, 1.25, 1.5] {
        resize(&mut runs, scale, size);
        let w = size.width as f32 / scale;
        let steps: [(&str, f32, f32, bool); 5] = [
            ("мышь над кнопками", w - 120.0, 24.0, false),
            ("мышь над карточкой", 100.0, 130.0, false),
            ("открыть панель", 100.0, 130.0, true),
            ("мышь в панели", w - 100.0, 300.0, false),
            ("мышь над колонкой", 60.0, 500.0, false),
        ];
        for (what, x, y, press) in steps {
            runs.iter().for_each(|r| if press { click(r, x, y) } else { point(r, x, y) });
            slint::platform::update_timers_and_animations();
            still();
            same_everywhere(&mut runs, size, &format!("масштаб {scale}: {what}"));
        }
    }
}
