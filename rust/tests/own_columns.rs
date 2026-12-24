//! Свои названия колонок (1.7.0, проверки 12 и 13 из docs/HISTORY.md «1.7.0»): видны всюду, где колонка названа, в обоих
//! режимах; пустое — прежнее; тексты с обычными названиями не меняются. Чистые правила — своими проверками; окно без экрана —
//! сценарии под `catch_unwind`, у каждого своя программа и папка.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/own_kit.rs"]
mod own;
#[path = "common/palette_kit.rs"]
mod pal;
#[path = "common/finder_world.rs"]
mod world;

use chrono::DateTime;
use common::window::{Jobs, set_clipboard};
use kit::{Setup, apply, boot, card};
use look::{Role, click_at, find, input_asking, key, named, one};
use own::{OWN, none_of, shown, some_of, turn};
use serde_json::{Value, json};
use slint::ComponentHandle;
use slint::platform::{Key, PointerEventButton};
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use ticketboard::autosync::News;
use ticketboard::autosync::news::note;
use ticketboard::board::{Board, Columns, Priority, Status, Ticket};
use ticketboard::intraservice::Event;
use ticketboard::knowledge::{OpenCard, open_index};
use ticketboard::refresh::move_title;
use ticketboard::rules::ClosedNames;
use ticketboard::tray::{Badge, tip};
use world::{Env, Opts, card_key, run};

const USUAL: [&str; 4] = ["Входящие", "В работе", "Ждёт ответа", "Готово"];

fn own_names() -> Columns {
    Columns::new(&OWN.map(String::from))
}

// ---------- чистые правила ----------

fn board_of(id: &str) -> Board {
    let mut t = Ticket::new(DateTime::parse_from_rfc3339("2026-10-01T09:00:00+03:00").unwrap());
    t.id = id.into();
    t.intraservice_id = Some(5);
    t.title = "Принтер".into();
    Board::new(vec![t])
}

fn said_of(news: News, columns: &Columns) -> String {
    let closed = ClosedNames::new(&["Закрыта".to_string()]);
    note(&news, &board_of("k5"), &closed, None, columns).expect("новости есть").text
}

fn key5() -> Vec<String> {
    vec!["k5".into()]
}

fn answer() -> News {
    let event = Event { author: "Петров".into(), comment: Some("да".into()), ..Default::default() };
    News { answered: vec![("k5".into(), vec![event])], ..Default::default() }
}

#[test]
fn the_reopened_notice_names_the_inbox() {
    let news = || News { reopened: key5(), ..Default::default() };
    assert_eq!(said_of(news(), &own_names()), "Снова в «Стол»:\n#5 Принтер");
    assert_eq!(said_of(news(), &Columns::default()), "Снова во «Входящих»:\n#5 Принтер", "с обычным названием — как прежде");
}

#[test]
fn the_answered_notice_names_the_work_column() {
    assert_eq!(said_of(answer(), &own_names()), "Снова в «Дела»:\n#5 Петров: да");
    assert_eq!(said_of(answer(), &Columns::default()), "Снова «В работе»:\n#5 Петров: да", "с обычным названием — как прежде");
}

#[test]
fn the_closed_notice_and_the_question_name_the_done_column() {
    let news = || News { closed: key5(), ..Default::default() };
    assert_eq!(said_of(news(), &own_names()), "Щёлкните, чтобы перенести в «Сдано»:\n#5 Принтер");
    assert_eq!(move_title(&own_names()), "Перенести закрытые в «Сдано»?");
    assert_eq!(said_of(news(), &Columns::default()), "Щёлкните, чтобы перенести в «Готово»:\n#5 Принтер");
    assert_eq!(move_title(&Columns::default()), "Перенести закрытые в «Готово»?");
}

#[test]
fn the_tray_tip_names_the_overloaded_column() {
    let badge = Badge { inbox: 1, overloaded: true };
    assert_eq!(tip(badge, "", &own_names()), "Заявки — входящих: 1\n«Дела» больше лимита");
    assert_eq!(tip(badge, "", &Columns::default()), "Заявки — входящих: 1\n«В работе» больше лимита");
}

#[test]
fn the_open_list_of_the_base_has_the_own_headings() {
    let card = |status| OpenCard { id: 5, title: "Принтер".into(), status, priority: Priority::Mid, unread: 0 };
    let cards = [card(Status::InProgress)];
    let text = open_index(&cards, &own_names(), &|_| None);
    for head in ["## Стол — 0", "## Дела — 1", "## Жду — 0"] {
        assert!(text.contains(head), "в OPEN.md нет «{head}»:\n{text}");
    }
    assert!(!text.contains("## Входящие") && !text.contains("## Сдано"), "без обычных названий и без «Готово»:\n{text}");
}

// ---------- окно ----------

fn settings() -> Value {
    json!({"ColumnTitles": OWN, "WipLimit": 1})
}

fn cards() -> Vec<Value> {
    vec![card(901, "InProgress"), card(902, "InProgress"), card(903, "Waiting"), card(904, "Done")]
}

#[track_caller]
fn named_board(name: &str, jobs: &Jobs, cards: Vec<Value>, settings: Value) -> Env {
    let e = boot(name, jobs, Setup { cards, settings, ..Setup::default() });
    apply(&e, |_| {});
    e
}

#[track_caller]
fn heads(e: &Env, names: [&str; 4]) {
    for n in names {
        assert_eq!(find(&e.app.window, n, Role::List).len(), 1, "в шапке колонки «{n}»; на экране {:?}", shown(&e.app.window));
    }
}

fn the_heads_have_own_names(jobs: &Jobs) {
    let e = named_board("col-heads", jobs, cards(), settings());
    heads(&e, OWN);
    for usual in USUAL {
        none_of(&e.app.window, usual, "шапки");
    }
}

fn blank_names_give_the_usual_ones(jobs: &Jobs) {
    let e = named_board("col-blank", jobs, cards(), json!({"ColumnTitles": ["   ", "", "Жду", ""]}));
    heads(&e, ["Входящие", "В работе", "Жду", "Готово"]);
}

fn names_apply_at_once_and_go_back(jobs: &Jobs) {
    let e = named_board("col-live", jobs, cards(), json!({}));
    heads(&e, USUAL);
    apply(&e, |s| s.column_titles = OWN.map(String::from));
    heads(&e, OWN);
    apply(&e, |s| s.column_titles = Default::default());
    heads(&e, USUAL);
}

fn names_are_there_without_intraservice(jobs: &Jobs) {
    let e = named_board("col-own", jobs, cards(), settings());
    turn(&e, false);
    heads(&e, OWN);
    e.app.window.invoke_select(card_key(901).into());
    assert!(find(&e.app.window, "Поиск заявок", Role::Button).is_empty(), "проверка сама: свой режим");
}

fn the_panel_list_has_own_names(jobs: &Jobs) {
    let e = named_board("col-panel", jobs, cards(), settings());
    for (n, name) in [(901, "Дела"), (903, "Жду"), (904, "Сдано")] {
        e.app.window.invoke_select(card_key(n).into());
        slint::platform::update_timers_and_animations();
        let list = named(&e.app.window, "Колонка карточки");
        let value = list.first().and_then(|c| c.accessible_value()).unwrap_or_default();
        assert_eq!(value.as_str(), name, "список колонок в панели, карточка {n}");
    }
}

fn the_card_menu_has_own_names(jobs: &Jobs) {
    let e = named_board("col-menu", jobs, vec![card(901, "InProgress")], settings());
    let (x, y) = look::place(&e.app.window, "#901 Заявка 901", Role::ListItem).centre();
    look::move_to(e.app.window.window(), x, y);
    look::button(e.app.window.window(), x, y, PointerEventButton::Right, true);
    look::button(e.app.window.window(), x, y, PointerEventButton::Right, false);
    let menu = shown(&e.app.window);
    assert!(menu.iter().any(|t| t.contains("Удалить")), "проверка сама: меню карточки открыто: {menu:?}");
    for name in OWN {
        assert!(menu.iter().any(|t| t.contains(name)), "в меню карточки нет «{name}»: {menu:?}");
    }
    assert!(!menu.iter().any(|t| t == "Во входящие" || t == "Ждёт ответа" || t == "Готово"), "обычных названий в меню нет: {menu:?}");
}

fn the_quick_search_rows_have_own_names(jobs: &Jobs) {
    let e = named_board("col-palette", jobs, cards(), settings());
    pal::open(&e);
    pal::paste(&e, "Заявка 90");
    e.wait("карточки нашлись", || pal::rows(&e).iter().filter(|r| r.kind == 1).count() >= 4);
    let got: Vec<(String, String)> =
        pal::rows(&e).iter().filter(|r| r.kind == 1).map(|r| (r.number.to_string(), r.place.to_string())).collect();
    for (number, name) in [("#901", "Дела"), ("#903", "Жду"), ("#904", "Сдано")] {
        let place = got.iter().find(|g| g.0 == number).map(|g| g.1.as_str());
        assert_eq!(place, Some(name), "строка {number} в Ctrl+K: {got:?}");
    }
    let meta = e.app.window.get_palette().meta.to_string();
    assert!(OWN.iter().any(|n| meta.starts_with(n)), "в просмотре колонка по-своему: «{meta}»");
}

fn adding_from_the_quick_search_names_the_inbox(jobs: &Jobs) {
    let e = named_board("col-add-palette", jobs, Vec::new(), settings());
    e.world.rows.lock().unwrap().push(world::row(950));
    pal::open(&e);
    pal::paste(&e, "Заявка");
    pal::answered(&e);
    pal::ctrl(&e, "b");
    let said = e.app.window.get_palette().said.to_string();
    assert!(said.contains("«Стол»") && !said.contains("Входящ"), "добавили из Ctrl+K: «{said}»");
}

fn adding_from_the_search_window_names_the_inbox(jobs: &Jobs) {
    for (board, said) in [(vec![], "На доску, в «Стол»: 3"), (vec![(901, "InProgress")], "На доску, в «Стол»: 2; уже были там: 1")]
    {
        let e = Env::new("col-finder", jobs, Opts { settings: settings(), board, ..Opts::default() });
        e.listed("принтер", 5);
        for i in [0, 1, 2] {
            e.app.finder.invoke_toggle(i, false);
        }
        e.app.finder.invoke_add_picked();
        assert_eq!(e.app.finder.get_work_message().as_str(), said);
    }
}

fn the_base_table_has_own_names(jobs: &Jobs) {
    let e = named_board("col-centre", jobs, cards(), settings());
    kit::opened(&e);
    e.wait("таблица окна", || kit::rows(&e).len() == 3);
    let got: Vec<(i32, String)> = kit::rows(&e).iter().map(|r| (r.id, r.column.to_string())).collect();
    for (id, name) in [(901, "Дела"), (903, "Жду")] {
        let column = got.iter().find(|g| g.0 == id).map(|g| g.1.as_str());
        assert_eq!(column, Some(name), "колонка в таблице окна «База знаний»: {got:?}");
    }
}

fn open_md_is_written_with_own_names(jobs: &Jobs) {
    let e = named_board("col-openmd", jobs, cards(), settings());
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    let file = e.base.join("OPEN.md");
    e.wait("OPEN.md записан", || file.exists() && !e.app.auto_export_running());
    let text = fs::read_to_string(file).unwrap();
    for head in ["## Стол — 0", "## Дела — 2", "## Жду — 1"] {
        assert!(text.contains(head), "в OPEN.md нет «{head}»:\n{text}");
    }
}

fn the_f5_question_names_the_done_column(jobs: &Jobs) {
    let e = named_board("col-f5", jobs, vec![card(901, "InProgress")], settings());
    e.world.cards.lock().unwrap().iter_mut().for_each(|r| r.status = 28);
    e.app.window.invoke_refresh_all();
    e.wait("вопрос F5", || e.app.window.get_dialog_open());
    assert_eq!(e.app.window.get_dialog_heading().as_str(), "Перенести закрытые в «Сдано»?");
}

fn the_notice_and_its_question_name_the_done_column(jobs: &Jobs) {
    let e = named_board("col-notice", jobs, vec![card(901, "InProgress")], settings());
    let notes = Rc::new(RefCell::new(Vec::new()));
    let n = notes.clone();
    e.app.use_notify(move |note| {
        n.borrow_mut().push(note.text.clone());
        true
    });
    e.world.cards.lock().unwrap().iter_mut().for_each(|r| r.status = 28);
    assert!(e.app.auto_sync_now(), "проверка сама: заход");
    e.wait("уведомление", || !notes.borrow().is_empty());
    assert!(notes.borrow()[0].contains("Щёлкните, чтобы перенести в «Сдано»:"), "уведомление: {:?}", notes.borrow());
    e.app.notification_clicked();
    e.wait("вопрос по щелчку", || e.app.window.get_dialog_open());
    assert_eq!(e.app.window.get_dialog_heading().as_str(), "Перенести закрытые в «Сдано»?");
}

fn the_tray_tip_of_the_app_names_the_work_column(jobs: &Jobs) {
    let e = named_board("col-tray", jobs, cards(), settings());
    let tip = e.app.tray_tip();
    assert!(tip.contains("«Дела» больше лимита"), "две в работе при лимите 1: {tip}");
}

fn the_empty_inbox_note_names_the_inbox(jobs: &Jobs) {
    let e = named_board("col-empty", jobs, vec![card(901, "InProgress")], settings());
    some_of(&e.app.window, "Стол", "пометка о пустой первой колонке");
    none_of(&e.app.window, "Входящих", "пометка о пустой первой колонке");
}

// ---------- окно настроек ----------

#[track_caller]
fn form(e: &Env) {
    e.app.show_settings();
    e.app.settings.window().set_size(slint::PhysicalSize::new(720, 2400));
    slint::platform::update_timers_and_animations();
}

/// Набрать в поле «Названия колонок» с этой подсказкой: заменить всё, что в нём было.
#[track_caller]
fn type_name(e: &Env, hint: &str, text: &str) {
    let w = e.app.settings.window();
    let (x, y) = input_asking(&e.app.settings, hint).centre();
    click_at(w, x, y);
    key(w, "a", true);
    if text.is_empty() {
        key(w, Key::Delete, false);
    } else {
        set_clipboard(text);
        key(w, "v", true);
    }
}

/// Пояснения окна настроек называют колонки так же, как доска.
fn the_notes_of_the_settings_have_own_names(jobs: &Jobs) {
    let e = named_board("col-form-notes", jobs, cards(), settings());
    form(&e);
    for usual in ["Входящ", "В работе", "Ждёт ответа", "Готово"] {
        none_of(&e.app.settings, usual, "окно настроек");
    }
    some_of(&e.app.settings, "попадают в «Стол»", "пояснение об автообновлении");
    some_of(&e.app.settings, "«Стол», «Дела», «Жду»", "пояснение об открытых заявках");
}

/// И в самом узком окне настроек каждое поле — целиком в окне: четыре названия в ряд уходили за правый край.
fn every_field_of_the_settings_is_inside_the_window(jobs: &Jobs) {
    let e = named_board("col-form-narrow", jobs, cards(), settings());
    e.app.show_settings();
    for width in [460u32, 560] {
        e.app.settings.window().set_size(slint::PhysicalSize::new(width, 2600));
        slint::platform::update_timers_and_animations();
        let fields = look::inputs(&e.app.settings);
        assert!(fields.len() >= 12, "проверка сама: поля на экране: {fields:?}");
        for (value, r) in fields.iter().filter(|(_, r)| r.w > 0.0) {
            assert!(r.x >= 0.0 && r.right() <= width as f32 - 8.0, "{width}: поле «{value}» выходит за край: {r:?}");
        }
    }
}

fn the_settings_window_sets_the_names(jobs: &Jobs) {
    let e = named_board("col-form", jobs, cards(), json!({}));
    form(&e);
    some_of(&e.app.settings, "Названия колонок", "раздел настроек");
    for (hint, name) in USUAL.iter().zip(OWN) {
        type_name(&e, hint, &format!("  {name} "));
    }
    e.app.settings.invoke_save();
    assert_eq!(e.app.settings.get_save_error().as_str(), "");
    assert_eq!(e.settings()["ColumnTitles"], json!(OWN), "записаны без пробелов по краям");
    heads(&e, OWN);
    // открыли заново: в полях сохранённое; сохранение другой настройки названия не теряет
    form(&e);
    let values: Vec<String> = look::inputs(&e.app.settings).into_iter().map(|i| i.0).collect();
    for name in OWN {
        assert!(values.iter().any(|v| v == name), "в поле нет сохранённого «{name}»: {values:?}");
    }
    e.app.settings.set_wip_limit("9".into());
    e.app.settings.invoke_edited();
    e.app.settings.invoke_save();
    assert_eq!(e.settings()["ColumnTitles"], json!(OWN), "названия на месте после сохранения другого");
    // стёрли одно — снова прежнее
    form(&e);
    type_name(&e, "В работе", "");
    e.app.settings.invoke_save();
    heads(&e, ["Стол", "В работе", "Жду", "Сдано"]);
}

fn cancel_drops_the_typed_names(jobs: &Jobs) {
    let e = named_board("col-cancel", jobs, cards(), json!({}));
    form(&e);
    type_name(&e, "Входящие", "Стол");
    e.app.settings.invoke_cancel();
    assert!(e.settings()["ColumnTitles"].is_null(), "«Отмена» не пишет");
    heads(&e, USUAL);
    form(&e);
    input_asking(&e.app.settings, "Входящие");
    assert!(look::inputs(&e.app.settings).iter().all(|i| i.0 != "Стол"), "открыта заново — поле пустое");
    let _ = one(&e.app.settings, "Работать с Интрасервисом", Role::Checkbox);
}

#[test]
fn own_columns() {
    run(&[
        ("12: шапки", the_heads_have_own_names),
        ("13: пустое — прежнее", blank_names_give_the_usual_ones),
        ("12: применяются сразу", names_apply_at_once_and_go_back),
        ("12: без Интрасервиса тоже", names_are_there_without_intraservice),
        ("12: список в панели", the_panel_list_has_own_names),
        ("12: меню карточки", the_card_menu_has_own_names),
        ("12: строки Ctrl+K", the_quick_search_rows_have_own_names),
        ("12: добавление из Ctrl+K", adding_from_the_quick_search_names_the_inbox),
        ("12: добавление из окна поиска", adding_from_the_search_window_names_the_inbox),
        ("12: таблица «Базы знаний»", the_base_table_has_own_names),
        ("12: OPEN.md", open_md_is_written_with_own_names),
        ("12: вопрос F5", the_f5_question_names_the_done_column),
        ("12: уведомление и вопрос по щелчку", the_notice_and_its_question_name_the_done_column),
        ("12: подсказка трея", the_tray_tip_of_the_app_names_the_work_column),
        ("12: пустая первая колонка", the_empty_inbox_note_names_the_inbox),
        ("12: окно настроек", the_settings_window_sets_the_names),
        ("пояснения настроек", the_notes_of_the_settings_have_own_names),
        ("поля настроек в окне", every_field_of_the_settings_is_inside_the_window),
        ("12: окно настроек — отмена", cancel_drops_the_typed_names),
    ]);
}
