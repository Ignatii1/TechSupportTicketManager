//! Свои названия колонок на виду (1.7.0, проверка 14): название в 60 букв обрезается в шапке, счётчик виден, ничего не
//! налезает друг на друга при ширинах 1000, 1280 и 1900; список колонок в панели и строки Ctrl+K тоже держатся в своих местах.

#[path = "common/board_kit.rs"]
mod board;
mod common;
#[path = "common/look.rs"]
mod look;

use board::{Kit, Section, card, id, json, run_sections};
use common::window::Jobs;
use i_slint_backend_testing::ElementQuery;
use look::{Rect, Role, find, named, rect};

/// Четыре названия по 60 букв; третье — без единого пробела.
fn long() -> [String; 4] {
    [
        "Первая очень длинная колонка про задачи на этой неделе ааааа".into(),
        "Вторая очень длинная колонка про то что делаю сейчас ааааааа".into(),
        "Третьяоченьдлиннаяколонкабезединогопробелапроожиданиеааааааа".into(),
        "Четвёртая очень длинная колонка про сделанное за неделю аааа".into(),
    ]
}

fn launch(name: &str, width: u32, cards: &[String]) -> Kit {
    let names = long();
    assert!(names.iter().all(|n| n.chars().count() == 60), "проверка сама: по 60 букв");
    let settings = serde_json::json!({"ColumnTitles": names, "WipLimit": 1}).to_string();
    let k = board::open(&format!("own-layout-{name}-{width}"), &json(cards), Some(&settings));
    k.size(width, 720);
    k
}

fn full() -> Vec<String> {
    vec![
        card(1, "Принтер", "Inbox", r#", "IntraserviceId": 901"#),
        card(2, "Сеть", "InProgress", ""),
        card(3, "Доступ", "InProgress", ""),
        card(4, "Ждём", "Waiting", ""),
        card(5, "Готово давно", "Done", ""),
    ]
}

/// Тексты с центром внутри области: подпись и место.
fn texts(k: &Kit, area: Rect) -> Vec<(String, Rect)> {
    ElementQuery::from_root(&k.app.window)
        .match_accessible_role(Role::Text)
        .find_all()
        .iter()
        .map(|e| (e.accessible_label().unwrap_or_default().to_string(), rect(e)))
        .filter(|(_, r)| r.w > 0.0 && r.h > 0.0 && area.holds(r.centre().0, r.centre().1))
        .fold(Vec::new(), |mut out: Vec<(String, Rect)>, t| {
            if !out.contains(&t) {
                out.push(t);
            }
            out
        })
}

#[track_caller]
fn apart(list: &[(String, Rect)], inside: Rect, what: &str) {
    for (i, (a, r)) in list.iter().enumerate() {
        assert!(r.x >= inside.x - 0.5 && r.right() <= inside.right() + 0.5, "{what}: «{a}» выходит за край: {r:?} из {inside:?}");
        for (b, o) in &list[i + 1..] {
            assert!(!r.overlaps(o), "{what}: «{a}» и «{b}» налезают: {r:?} и {o:?}");
        }
    }
}

fn heads_at(width: u32) {
    let k = launch("heads", width, &full());
    let counts = ["1", "2", "1", "1"];
    for (i, name) in long().iter().enumerate() {
        let column = k.col(name);
        let head = Rect { x: column.x, y: column.y, w: column.w, h: 32.0 };
        let shown = texts(&k, head);
        let title = shown.iter().find(|t| &t.0 == name).unwrap_or_else(|| panic!("{width}: в шапке нет названия «{name}»: {shown:?}"));
        assert!(title.1.w >= 40.0, "{width}: название видно хотя бы началом: {:?}", title.1);
        let count = shown.iter().find(|t| t.0 == counts[i]);
        assert!(count.is_some_and(|c| c.1.w >= 4.0), "{width}: счётчик «{}» виден: {shown:?}", counts[i]);
        apart(&shown, column, &format!("{width}, колонка {i}"));
    }
}

/// Обычные названия влезают целиком и в самых узких колонках (окно 1000 с открытой панелью, перегруз, глаз): ширина та же, что в широком.
fn usual_heads_are_whole(_: &Jobs) {
    let usual = ["Входящие", "В работе", "Ждёт ответа", "Готово"];
    let widths = |k: &Kit| -> Vec<f32> {
        usual
            .iter()
            .map(|name| {
                let column = k.col(name);
                let head = Rect { x: column.x, y: column.y, w: column.w, h: 32.0 };
                texts(k, head).iter().find(|t| t.0 == *name).unwrap_or_else(|| panic!("в шапке нет «{name}»")).1.w
            })
            .collect()
    };
    let wide = board::open("own-layout-usual-1900", &json(&full()), Some(r#"{"WipLimit": 1}"#));
    wide.size(1900, 720);
    let narrow = board::open("own-layout-usual-1100", &json(&full()), Some(r#"{"WipLimit": 1}"#));
    for (width, panel) in [(1000, false), (1100, true), (720, false)] {
        narrow.size(width, 720);
        if panel {
            narrow.select(&id(4));
        }
        assert_eq!(widths(&narrow), widths(&wide), "{width}, панель открыта: {panel}");
    }
}

fn heads_1000(_: &Jobs) {
    heads_at(1000);
}
fn heads_1280(_: &Jobs) {
    heads_at(1280);
}
fn heads_1900(_: &Jobs) {
    heads_at(1900);
}

fn the_empty_first_column_note_stays_inside(_: &Jobs) {
    let k = launch("empty", 1000, &[card(2, "Сеть", "InProgress", "")]);
    let column = k.col(&long()[0]);
    let note = texts(&k, column);
    assert!(note.iter().any(|t| t.0.contains(long()[0].as_str()) && t.1.y > column.y + 32.0), "пометка называет колонку: {note:?}");
    for (t, r) in &note {
        assert!(r.x >= column.x - 0.5 && r.right() <= column.right() + 0.5, "«{t}» выходит за колонку: {r:?} из {column:?}");
    }
}

fn the_list_in_the_panel_stays_inside(_: &Jobs) {
    for width in [1000, 1280, 1900] {
        let k = launch("panel", width, &full());
        k.col(&long()[0]);
        k.select(&id(4));
        let panel = k.panel();
        let list = named(&k.app.window, "Колонка карточки");
        let r = rect(list.first().expect("список колонок в панели"));
        assert!(r.x >= panel.x - 0.5 && r.right() <= panel.right() + 0.5, "{width}: список выходит за панель: {r:?} из {panel:?}");
        assert_eq!(list[0].accessible_value().unwrap_or_default().as_str(), long()[2].as_str(), "{width}: в списке своё название");
    }
}

fn the_quick_search_rows_do_not_overlap(_: &Jobs) {
    for width in [1000, 1280] {
        let k = launch("palette", width, &full());
        k.col(&long()[0]);
        // под слоем доска никуда не делась: её тексты в строку не считаем
        let whole = Rect { x: 0.0, y: 0.0, w: width as f32, h: 720.0 };
        let behind = texts(&k, whole);
        look::key(k.w(), "k", true);
        for c in "Сеть".chars() {
            k.key(c.to_string());
        }
        slint::platform::update_timers_and_animations();
        let rows = find(&k.app.window, "Сеть", Role::ListItem);
        let row = rect(rows.iter().find(|r| rect(r).h < 60.0).expect("строка Ctrl+K"));
        let shown: Vec<_> = texts(&k, row).into_iter().filter(|t| !behind.contains(t)).collect();
        let place = shown.iter().find(|t| t.0 == long()[1]).unwrap_or_else(|| panic!("{width}: в строке колонка: {shown:?}"));
        assert!(place.1.w <= 181.0, "{width}: название колонки не теснит название карточки: {:?}", place.1);
        apart(&shown, row, &format!("{width}: строка Ctrl+K"));
    }
}

#[test]
fn own_layout() {
    let sections: &[Section] = &[
        ("14: шапки 1000", heads_1000),
        ("14: шапки 1280", heads_1280),
        ("14: шапки 1900", heads_1900),
        ("14: обычные названия целиком", usual_heads_are_whole),
        ("14: пустая первая колонка", the_empty_first_column_note_stays_inside),
        ("14: список в панели", the_list_in_the_panel_stays_inside),
        ("14: строки Ctrl+K", the_quick_search_rows_do_not_overlap),
    ];
    run_sections(sections);
}
