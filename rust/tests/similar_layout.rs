//! «Похожие решённые» (1.6.0, проверка 21): панель в узком (1100) и широком (1900) окне — длинные название, ответ и комментарий не выходят
//! за панель, ничего не налезает друг на друга, раздел стоит после кнопок базы и до заметок и прокручивается вместе с панелью.

#[path = "common/board_kit.rs"]
mod board;
mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/similar_kit.rs"]
mod similar_kit;

use board::{Kit, Section, card, folder, id, json, launch, run_sections};
use common::window::Jobs;
use look::{Rect, Role, click_at, move_to, place};
use similar_kit::*;
use slint::LogicalPosition;
use slint::platform::WindowEvent;
use std::fs;

const TITLE: &str = "alpha bravo";

fn long_title(n: u32) -> String {
    let mark = ["kilo", "lima", "mike"][n as usize];
    format!("{TITLE} {mark} {}", "очень длинное название заявки про печать в бухгалтерии и архиве ".repeat(4).trim_end())
}

/// Три похожие с длинными названиями, ответами и комментариями (один — без единого пробела); первая раскрыта.
fn setup(name: &str, jobs: &Jobs, width: u32, height: u32) -> (Kit, Vec<String>) {
    let dir = folder(&format!("similar-layout-{name}"));
    fs::write(
        dir.join("tickets.json"),
        json(&[card(1, TITLE, "Inbox", r#", "IntraserviceId": 702180, "Files": [{"Id": 1, "Name": "снимок.png"}]"#)]),
    )
    .unwrap();
    let days = ["2026-04-03", "2026-04-02", "2026-04-01"];
    let tickets: Vec<Tk> = (0..3)
        .map(|n| Tk {
            day: days[n as usize],
            solution: format!("Ответ {n}: {}", "переустановил драйвер и перезапустил службу печати ".repeat(5)),
            more: vec![
                said("2026-03-10T10:00", &format!("Комментарий {}", "с длинными словами про настройку порта ".repeat(10))),
                said("2026-03-11T10:00", &"непрерывнаястрока".repeat(14)),
            ],
            ..tk(11 + n as i32, &long_title(n))
        })
        .collect();
    write_base(&dir.join("knowledge"), &tickets);
    rules_give(&dir.join("knowledge"), TITLE, &["Закрыта"], &[11, 12, 13]);
    let labels: Vec<String> = (0..3).map(|n| format!("#{} {}", 11 + n, long_title(n))).collect();
    let k = launch(&dir, true, width, height);
    k.select(&id(1));
    until(jobs, || rows(&k.app.window).len() == 3);
    assert_eq!(rows(&k.app.window), labels, "три строки раздела");
    (k, labels)
}

#[track_caller]
fn open_first(jobs: &Jobs, k: &Kit, label: &str) {
    let (x, y) = row_place(&k.app.window, label).centre();
    let closed = row_place(&k.app.window, label).h;
    click_at(k.w(), x, y);
    until(jobs, || sees(&k.app.window, "непрерывнаястрока"));
    assert!(sees(&k.app.window, "непрерывнаястрока"), "комментарии раскрытой на экране");
    let open = row_place(&k.app.window, label).h;
    assert!(open > closed + 14.0, "название раскрытой — целиком, в несколько строк: было {closed}, стало {open}");
}

#[track_caller]
fn within(panel: Rect, r: Rect, what: &str) {
    assert!(r.x >= panel.x - 0.5 && r.right() <= panel.right() + 0.5, "{what} выходит за панель: {r:?} при панели {panel:?}");
}

/// Всё от заголовка раздела до заметок — внутри панели по ширине.
fn everything_stays_inside(k: &Kit, labels: &[String], what: &str) {
    let panel = k.panel();
    let head = place(&k.app.window, HEAD, Role::Text);
    let notes = place(&k.app.window, "Заметки", Role::Text);
    let ask = place(&k.app.window, "Спросить базу знаний", Role::Button);
    assert!(ask.bottom() <= head.y + 0.5, "{what}: раздел — после кнопок базы");
    assert!(head.bottom() <= notes.y + 0.5, "{what}: раздел — до заметок");
    let files = place(&k.app.window, "Вложения", Role::Text);
    let last = row_place(&k.app.window, labels.last().unwrap());
    assert!(last.bottom() <= files.y + 0.5 && files.y < notes.y, "{what}: и до вложений");
    let inside: Vec<(String, Rect)> =
        shown_texts(&k.app.window).into_iter().filter(|(_, r)| r.x >= panel.x - 1.0 && r.y >= head.y - 0.5 && r.y < notes.y).collect();
    assert!(inside.len() > 8, "{what}: в разделе есть что мерить: {inside:?}");
    for (text, r) in &inside {
        within(panel, *r, &format!("{what}: «{}»", text.chars().take(40).collect::<String>()));
    }
    let places: Vec<Rect> = labels.iter().map(|l| row_place(&k.app.window, l)).collect();
    for (i, r) in places.iter().enumerate() {
        within(panel, *r, &format!("{what}: строка {i}"));
        assert!(r.y >= head.bottom() - 0.5 && r.bottom() <= notes.y + 0.5, "{what}: строка {i} между заголовком и заметками: {r:?}");
        for (j, o) in places.iter().enumerate().skip(i + 1) {
            assert!(!r.overlaps(o), "{what}: строки {i} и {j} налезают: {r:?} и {o:?}");
        }
    }
    for button in ["В окне поиска", "В браузере"] {
        let r = place(&k.app.window, button, Role::Button);
        within(panel, r, &format!("{what}: «{button}»"));
        for (i, row) in places.iter().enumerate() {
            assert!(!r.overlaps(row), "{what}: «{button}» на строке {i}");
        }
    }
    // раскрытое — между своей строкой и следующей
    for part in ["Чем закрыли", "Последние комментарии", "непрерывнаястрока", "В окне поиска"]
    {
        let r = where_is(&k.app.window, part);
        assert!(
            r.y >= places[0].bottom() - 0.5 && r.bottom() <= places[1].y + 0.5,
            "{what}: «{part}» — под своей строкой, до следующей: {r:?}"
        );
    }
}

fn a_narrow_window_keeps_long_lines_inside_the_panel(jobs: &Jobs) {
    let (k, labels) = setup("narrow", jobs, 1100, 2600);
    open_first(jobs, &k, &labels[0]);
    everything_stays_inside(&k, &labels, "окно 1100");
}

fn a_wide_window_keeps_long_lines_inside_the_panel(jobs: &Jobs) {
    let (k, labels) = setup("wide", jobs, 1900, 2600);
    open_first(jobs, &k, &labels[0]);
    everything_stays_inside(&k, &labels, "окно 1900");
}

fn the_section_scrolls_with_the_panel(jobs: &Jobs) {
    // сначала высокое окно — раздел весь на экране; потом низкое: что ушло за край, того в окне не найти
    let (k, labels) = setup("scroll", jobs, 1100, 2600);
    open_first(jobs, &k, &labels[0]);
    k.size(1100, 620);
    assert!(!rows(&k.app.window).contains(&labels[2]), "проверка сама: в низком окне третья строка за краем");
    let panel = k.panel();
    let at = LogicalPosition::new(panel.x + panel.w / 2.0, 300.0);
    move_to(k.w(), at.x, at.y);
    k.w().dispatch_event(WindowEvent::PointerScrolled { position: at, delta_x: 0.0, delta_y: -10_000.0 });
    slint::platform::update_timers_and_animations();
    until(jobs, || rows(&k.app.window).contains(&labels[2]));
    assert!(rows(&k.app.window).contains(&labels[2]), "колесо над панелью доводит до конца раздела");
    assert!(!sees(&k.app.window, "Добавлена"), "и верх панели уехал: раздел прокручивается вместе с ней, а не своим списком");
    let (last, notes) = (row_place(&k.app.window, &labels[2]), place(&k.app.window, "Заметки", Role::Text));
    assert!(last.bottom() <= notes.y + 0.5, "за разделом — заметки: {last:?} и {notes:?}");
    assert!(sees(&k.app.window, "Удалить с доски"), "и до самого низа панели");
}

#[test]
fn similar_solved_tickets_fit_the_panel() {
    let scenarios: [Section; 3] = [
        ("узкое окно", a_narrow_window_keeps_long_lines_inside_the_panel),
        ("широкое окно", a_wide_window_keeps_long_lines_inside_the_panel),
        ("прокрутка", the_section_scrolls_with_the_panel),
    ];
    run_sections(&scenarios);
}
