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
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, SharedString, VecModel};
use std::time::Duration;
use ticketboard::{PaletteData, PaletteRow};

/// Как ответ сервера: карточки доски, найденное с пометками базы, фишки условий, просмотр на два экрана.
fn fill(r: &Run, stale: bool, selected: i32, said: &str) {
    let w = &r.app.window;
    let row = |kind: i32, number: &str, title: &str, place: &str, tone: i32| PaletteRow {
        kind,
        number: number.into(),
        title: title.into(),
        place: place.into(),
        tone,
        stale: stale && kind == 1 && tone > 0,
    };
    let mut rows = vec![
        row(0, "", "На доске · 2", "", 0),
        row(1, "#702180", "Не печатает принтер", "Входящие", 0),
        row(1, "#701990", "Заменить картридж", "Ждёт ответа", 0),
        row(0, "", "Интрасервис · 40", "", 0),
        row(1, "#702185", "Принтер не печатает на складе", "в базе", 1),
        row(1, "#702140", "Замятие бумаги", "в базе устарела", 2),
        row(2, "", "Вложенные сервисы вошли не все", "", 0),
    ];
    rows.extend((0..8).map(|i| row(1, &format!("#70200{i}"), "Картридж", "нет в базе", 0)));
    w.set_palette_rows(ModelRc::new(VecModel::from(rows)));
    w.set_palette_chips(ModelRc::new(VecModel::from(vec![SharedString::from("Исполнитель: я"), "Статус: закрытые".into()])));
    w.set_palette(PaletteData {
        selected,
        title: "#702185 Принтер не печатает на складе".into(),
        meta: "Закрыта · Печать".into(),
        description: "Не печатает с утра.\n".repeat(20).into(),
        note_head: "Последний комментарий · Иванов И. И. · 06.11.2026 11:30".into(),
        note: "Переустановил драйвер.".into(),
        open_label: "Открыть в окне поиска".into(),
        can_add: true,
        can_ask: true,
        said: said.into(),
        ..Default::default()
    });
}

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
        still();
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
        let (left, right) = ((layer.x + 100.0, layer.y + 140.0), (layer.right() - 100.0, layer.y + 110.0));
        for (x, y) in [left, (left.0, left.1 + 38.0), (left.0, left.1 + 60.0), right, (right.0, layer.bottom() - 60.0), left] {
            all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) }));
            same_everywhere(&mut runs, size, &at(&format!("мышь в {x}, {y}")));
        }
        // список с фишками, пометками и бледными строками, просмотр длиннее своего места — какими их собирает palette.rs
        all(&runs, |r| fill(r, false, 4, ""));
        still();
        same_everywhere(&mut runs, size, &at("ответ сервера"));
        for (what, selected, said) in [("ниже", 5, ""), ("ещё ниже", 9, ""), ("сказано", 9, "Уже на доске"), ("выше", 1, "")]
        {
            all(&runs, |r| fill(r, false, selected, said));
            same_everywhere(&mut runs, size, &at(&format!("выбор: {what}")));
        }
        let place_of = |runs: &[Run], text: &str| look::find(&runs[0].app.window, text, look::Role::Text).first().map(|e| look::rect(e).y);
        for (what, (x, y), watched) in [("список", left, "На доске · 2"), ("просмотр", right, "#702185 Принтер не печатает на складе")]
        {
            let before = place_of(&runs, watched);
            assert!(before.is_some(), "проверка сама: «{watched}» на экране");
            for (i, dy) in [-13.0f32, -37.0, 29.0, -7.0].into_iter().enumerate() {
                let position = LogicalPosition::new(x, y);
                all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy }));
                same_everywhere(&mut runs, size, &at(&format!("прокрутка: {what}, {dy}")));
                assert!(i > 0 || place_of(&runs, watched) != before, "проверка сама: {what} прокручивается");
            }
        }
        all(&runs, |r| fill(r, true, 1, "готовлю запрос агенту…"));
        same_everywhere(&mut runs, size, &at("прежние строки бледны"));
        all(&runs, |r| look::key(r.app.window.window(), Key::Escape, false));
        assert!(runs.iter().all(|r| !r.app.window.get_palette_open()), "проверка сама: Esc закрыл");
        same_everywhere(&mut runs, size, &at("закрыт"));
    }
}
