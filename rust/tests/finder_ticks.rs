//! Окно «Поиск заявок»: галочки отдельно от строки в просмотре, действия над отмеченными, «На доску» по нескольким (1.2.0,
//! правила T1–T8 карточки 1.2.0-3; docs/HISTORY.md 2026-12-22, решение 5).

mod common;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use serde_json::json;
use slint::Model;
use world::{Env, Opts, run};

/// Окно со списком из пяти заявок (900–904).
fn env(name: &str, jobs: &Jobs) -> Env {
    let e = Env::new(name, jobs, Opts::default());
    e.listed("принтер", 5);
    e
}

fn shown(e: &Env) -> i32 {
    e.app.finder.get_selected()
}

fn a_click_shows_and_keeps_ticks(jobs: &Jobs) {
    let e = env("t1", jobs);
    let f = &e.app.finder;
    f.invoke_pick(0, false, false);
    e.previewed();
    f.invoke_pick(2, false, false);
    assert_eq!((shown(&e), e.ticks()), (2, vec![]), "щелчок показывает, не отмечая");
    f.invoke_toggle(1, false);
    f.invoke_pick(3, false, false);
    assert_eq!((shown(&e), e.ticks()), (3, vec![1]), "щелчок не сбрасывает галочки");
    assert_eq!(f.get_ticked(), 1);
}

fn without_ticks_the_shown_row_is_acted_on(jobs: &Jobs) {
    let e = env("t2-shown", jobs);
    let f = &e.app.finder;
    f.invoke_pick(1, false, false);
    e.previewed();
    assert_eq!(f.get_picked_label(), "#901");
    assert!(f.get_can_copy() && f.get_can_export());
    f.invoke_export_selected();
    let said = e.worked();
    assert!(said.starts_with("Готово"), "{said}");
    let files = e.base_files();
    assert!(files.len() == 1 && files[0].starts_with("901 "), "ровно показанная: {files:?}");
}

fn with_ticks_exactly_the_ticked_in_tick_order(jobs: &Jobs) {
    let e = env("t2-ticked", jobs);
    let f = &e.app.finder;
    f.invoke_toggle(3, false);
    f.invoke_toggle(0, false);
    f.invoke_pick(2, false, false);
    e.previewed();
    assert_eq!(f.get_picked_label(), "Выбрано: 2");
    f.invoke_copy();
    e.worked();
    let text = e.clip.borrow().last().cloned().expect("в буфере есть текст");
    let at = |n: i32| text.find(&format!("Описание заявки {n}."));
    assert!(at(903).is_some() && at(900).is_some() && at(902).is_none(), "копируются отмеченные, не показанная");
    assert!(at(903) < at(900), "в порядке галочек");
    f.invoke_dismiss_work();
    f.invoke_export_selected();
    let said = e.worked();
    assert!(said.starts_with("Готово"), "{said}");
    let files = e.base_files();
    assert!(files.len() == 2 && files[0].starts_with("900 ") && files[1].starts_with("903 "), "файлы отмеченных: {files:?}");
}

fn the_tick_leaves_the_preview_alone(jobs: &Jobs) {
    let e = env("t3", jobs);
    let f = &e.app.finder;
    f.invoke_pick(0, false, false);
    e.previewed();
    let cards = e.count("/api/task/");
    f.invoke_toggle(2, false);
    assert!(!f.get_preview_busy(), "просмотр не читается");
    e.fence();
    assert_eq!((e.ticks(), shown(&e), e.count("/api/task/")), (vec![2], 0, cards), "отмечена только строка, просмотр тот же");
    f.invoke_toggle(2, false);
    assert_eq!(e.ticks(), Vec::<usize>::new(), "второй раз — снята");
}

fn shift_on_the_tick_marks_from_the_last_one(jobs: &Jobs) {
    let e = env("t3-shift", jobs);
    let f = &e.app.finder;
    f.invoke_pick(1, false, false);
    f.invoke_toggle(3, true);
    assert_eq!(e.ticks(), [1, 2, 3], "от щёлкнутой строки");
    f.invoke_untick();
    f.invoke_toggle(0, false);
    f.invoke_toggle(4, false);
    f.invoke_toggle(2, true);
    assert_eq!(e.ticks(), [0, 2, 3, 4], "от последней отмеченной, прежние остаются");
}

fn all_then_none_then_untick(jobs: &Jobs) {
    let e = env("t3-all", jobs);
    let f = &e.app.finder;
    f.invoke_toggle(1, false);
    f.invoke_toggle_all();
    assert_eq!(e.ticks(), [0, 1, 2, 3, 4], "все");
    f.invoke_toggle_all();
    assert_eq!(e.ticks(), Vec::<usize>::new(), "ещё раз — ни одной");
    f.invoke_toggle(1, false);
    f.invoke_toggle(3, false);
    f.invoke_untick();
    assert_eq!((e.ticks(), f.get_ticked()), (vec![], 0), "«Снять выбор»");
}

fn ctrl_click_starts_with_the_shown_row(jobs: &Jobs) {
    let e = env("t4", jobs);
    let f = &e.app.finder;
    f.invoke_pick(0, false, false);
    e.previewed();
    f.invoke_pick(2, true, false);
    assert_eq!((e.ticks(), shown(&e)), (vec![0, 2], 2), "отмечены обе");
    f.invoke_pick(2, true, false);
    assert_eq!((e.ticks(), shown(&e)), (vec![0], 0), "снята — показана последняя отмеченная");
    f.invoke_pick(0, true, false);
    assert_eq!((e.ticks(), shown(&e)), (vec![], -1), "снята последняя — не показано ничего");
    assert_eq!(f.get_preview_title(), "");
    assert_eq!(f.get_picked_label(), "");
    assert!(!f.get_can_copy() && !f.get_can_export() && !f.get_can_add(), "действий нет");
}

fn shift_click_replaces_its_own_range(jobs: &Jobs) {
    let e = env("t5", jobs);
    let f = &e.app.finder;
    f.invoke_toggle(4, false);
    f.invoke_pick(1, false, false);
    f.invoke_pick(3, false, true);
    assert_eq!(e.ticks(), [1, 2, 3, 4], "диапазон от щёлкнутой");
    f.invoke_pick(2, false, true);
    assert_eq!(e.ticks(), [1, 2, 4], "узкий диапазон заменяет прежний, чужая галочка цела");
}

fn space_and_all_keys(jobs: &Jobs) {
    let e = env("t6-space", jobs);
    let f = &e.app.finder;
    f.invoke_pick(1, false, false);
    e.previewed();
    let cards = e.count("/api/task/");
    f.invoke_list_key("space".into(), false);
    assert_eq!(e.ticks(), [1], "пробел отмечает показанную");
    f.invoke_list_key("space".into(), false);
    assert_eq!(e.ticks(), Vec::<usize>::new(), "и снимает");
    f.invoke_list_key("all".into(), false);
    assert_eq!(e.ticks(), [0, 1, 2, 3, 4], "Ctrl+A отмечает все");
    assert!(!f.get_preview_busy());
    e.fence();
    assert_eq!((shown(&e), e.count("/api/task/")), (1, cards), "просмотр не тронут");
}

fn arrows_move_and_shift_extends(jobs: &Jobs) {
    let e = env("t6-arrows", jobs);
    let f = &e.app.finder;
    f.invoke_toggle(4, false);
    f.invoke_pick(1, false, false);
    f.invoke_list_key("down".into(), false);
    assert_eq!((shown(&e), e.ticks()), (2, vec![4]), "стрелка вниз двигает, галочки целы");
    f.invoke_list_key("up".into(), false);
    assert_eq!((shown(&e), e.ticks()), (1, vec![4]));
    f.invoke_list_key("down".into(), true);
    assert_eq!((shown(&e), e.ticks()), (2, vec![1, 2, 4]), "Shift+вниз отмечает подряд");
}

/// Список 900–904, на доске карточки `board`.
fn boarded(name: &str, jobs: &Jobs, owner: bool, board: Vec<(i32, &'static str)>) -> Env {
    let e = Env::new(name, jobs, Opts { owner, board, ..Opts::default() });
    e.listed("принтер", 5);
    e
}

fn add_several_to_the_board(jobs: &Jobs) {
    let e = boarded("t7-many", jobs, true, vec![(901, "InProgress"), (999, "Inbox")]);
    let f = &e.app.finder;
    for i in [3, 1, 0] {
        f.invoke_toggle(i, false);
    }
    assert!(f.get_can_add());
    f.invoke_add_picked();
    assert_eq!(e.column(0), ["Заявка 903", "Заявка 900", "Карточка 999"], "новые сверху «Входящих» в порядке галочек");
    e.wait("новые карточки прочитаны", || e.count("/api/task/903") == 1 && e.count("/api/task/900") == 1);
    assert_eq!(e.count("/api/task/901"), 0, "бывшую не читали");
    // и ответы дошли до карточек: статус из Интрасервиса на них, ⟳ снова свободен
    for n in ["Заявка 903", "Заявка 900"] {
        let key = e.app.window.get_columns().row_data(0).unwrap().cards.iter().find(|c| c.title == n).unwrap().key;
        e.app.window.invoke_select(key);
        e.wait("карточка заполнена", || e.app.window.get_panel().external_status == "Открыта");
    }
    e.app.window.invoke_select("".into());
    let said = f.get_work_message().to_string();
    assert!(said.contains('2') && said.contains("уже") && said.contains('1'), "сколько добавлено и сколько уже было: {said}");
    assert!(!e.app.window.get_panel_open(), "несколько — доска стоит как стояла");
    assert_eq!(e.app.window.get_selected_key(), "", "и ничего не выбрано");
    e.app.save_now();
    let saved = std::fs::read_to_string(e.dir.join("tickets.json")).unwrap();
    for n in [900, 901, 903] {
        assert_eq!(saved.matches(&format!("\"IntraserviceId\": {n}")).count(), 1, "#{n} в tickets.json один раз: {saved}");
    }
}

fn add_one_new_of_one_acted_row_opens_it(jobs: &Jobs) {
    let e = boarded("t7-one", jobs, true, vec![]);
    let f = &e.app.finder;
    f.invoke_toggle(2, false);
    f.invoke_add_picked();
    assert_eq!(e.column(0), ["Заявка 902"]);
    assert!(e.app.window.get_panel_open(), "одна — панель открыта");
    let key = e.app.window.get_selected_key().to_string();
    let card = e.app.window.get_columns().row_data(0).unwrap().cards.row_data(0).unwrap();
    assert_eq!(key, card.key.as_str(), "и выбрана новая карточка");
    e.wait("карточка прочитана", || e.count("/api/task/902") > 0);
}

fn a_read_only_board_adds_nothing(jobs: &Jobs) {
    let e = boarded("t7-ro", jobs, false, vec![(999, "Inbox")]);
    let f = &e.app.finder;
    f.invoke_toggle(0, false);
    f.invoke_toggle(1, false);
    assert!(!f.get_can_add(), "кнопка недоступна");
    f.invoke_add_picked();
    e.fence();
    assert_eq!(e.column(0), ["Карточка 999"], "ничего не добавлено");
    assert!(f.get_work_message().contains("только для чтения"), "сказано почему: {}", f.get_work_message());
    assert_eq!(e.count("/api/task/900"), 0);
}

fn can_add_is_false_when_all_are_on_the_board(jobs: &Jobs) {
    let e = boarded("t7-all", jobs, true, vec![(900, "Inbox"), (901, "InProgress")]);
    let f = &e.app.finder;
    f.invoke_toggle(0, false);
    f.invoke_toggle(1, false);
    assert!(!f.get_can_add(), "все уже на доске");
    f.invoke_add_picked();
    assert_eq!(f.get_work_message(), "Все отмеченные уже на доске");
    f.invoke_toggle(2, false);
    assert!(f.get_can_add(), "есть новая — можно");
}

fn show_more_keeps_ticks_and_the_shown_row(jobs: &Jobs) {
    let e = Env::new("t8", jobs, Opts::default());
    *e.world.page2.lock().unwrap() = vec![world::row(905), world::row(906)];
    e.listed("принтер", 5);
    let f = &e.app.finder;
    f.invoke_toggle(1, false);
    f.invoke_pick(3, false, false);
    e.previewed();
    f.invoke_more();
    e.wait("вторая страница", || f.get_rows().row_count() == 7);
    assert_eq!((e.ticks(), shown(&e), f.get_ticked()), (vec![1], 3, 1), "галочки и строка на месте");
}

/// Галочка у строки, которой нет (список сменился под щелчком), не отмечает ничего.
fn a_tick_past_the_list_marks_nothing(jobs: &Jobs) {
    let e = Env::new("t-past", jobs, Opts::default());
    e.listed("принтер", 5);
    e.app.finder.invoke_toggle(5, false);
    assert_eq!((e.ticks(), e.app.finder.get_ticked()), (vec![], 0));
}

/// Дата в строке — день изменения; сервер её не прислал — пусто.
fn a_row_shows_the_day_it_changed(jobs: &Jobs) {
    let e = Env::new("t-changed", jobs, Opts::default());
    e.world.rows.lock().unwrap()[1].changed = "2026-11-03T09:00:00+03:00".into();
    e.listed("принтер", 5);
    assert_eq!(e.rows()[1].changed, "03.11.2026");
}

/// Цвет статуса: открыта, ждёт, закрыта — по признаку справочника, хоть названия и нет в настройках.
fn a_row_says_what_kind_its_status_is(jobs: &Jobs) {
    let e = Env::new("t-kind", jobs, Opts { settings: json!({"ClosedStatusNames": ["Отменена"]}), ..Opts::default() });
    for (i, status) in [31, 38, 28].into_iter().enumerate() {
        e.world.rows.lock().unwrap()[i].status = status;
    }
    e.listed("принтер", 5);
    assert_eq!(e.rows().iter().map(|r| r.kind).collect::<Vec<_>>(), [0, 1, 2, 0, 0]);
}

#[test]
fn finder_ticks() {
    run(&[
        ("Р вид статуса", a_row_says_what_kind_its_status_is),
        ("Р дата строки", a_row_shows_the_day_it_changed),
        ("T1 щелчок", a_click_shows_and_keeps_ticks),
        ("T2 без галочек", without_ticks_the_shown_row_is_acted_on),
        ("T2 с галочками", with_ticks_exactly_the_ticked_in_tick_order),
        ("T3 галочка без просмотра", the_tick_leaves_the_preview_alone),
        ("T3 Shift на галочке", shift_on_the_tick_marks_from_the_last_one),
        ("T3 все, ни одной, снять", all_then_none_then_untick),
        ("T3 галочка мимо списка", a_tick_past_the_list_marks_nothing),
        ("T4 Ctrl", ctrl_click_starts_with_the_shown_row),
        ("T5 Shift-диапазон", shift_click_replaces_its_own_range),
        ("T6 пробел и Ctrl+A", space_and_all_keys),
        ("T6 стрелки", arrows_move_and_shift_extends),
        ("T7 несколько на доску", add_several_to_the_board),
        ("T7 одна на доску", add_one_new_of_one_acted_row_opens_it),
        ("T7 только чтение", a_read_only_board_adds_nothing),
        ("T7 всё уже на доске", can_add_is_false_when_all_are_on_the_board),
        ("T8 «Показать ещё»", show_more_keeps_ticks_and_the_shown_row),
    ]);
}
