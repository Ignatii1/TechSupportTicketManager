//! Окно «База знаний» (1.5.0, проверки 13, 16 и 22 из docs/HISTORY.md «1.5.0»): «Обновить базу», `F5` и таймер, занятость от начала
//! захода до конца; журнал на экране; своё — «В базу знаний» и выгрузка из окна поиска. Окно без экрана: сценарии под `catch_unwind`,
//! у каждого своя программа и папка. «Ничего не началось» — по состоянию и по запросам к поддельному серверу.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::*;
use look::Role;
use serde_json::json;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use world::{Env, card_key, run};

const REFRESH: &str = "Обновить базу (F5)";
/// Автообновление спрашивает список — первая стадия захода.
const SYNC: &str = "/api/task?";
const ADDED: &str = "#901 Заявка 901 — добавлена";

fn hold(e: &Env, path: &str) {
    e.world.holds.lock().unwrap().push(path.into());
}

fn release(e: &Env) {
    e.world.holds.lock().unwrap().clear();
}

/// Заход кончился: в журнале одна запись о 901, файл свежий, плитки и таблица новые.
#[track_caller]
fn brought_in(e: &Env) {
    pass_over(e);
    e.wait("после захода папка прочитана заново", || value(e, 0) == "1" && rows(e)[0].base == 1);
    assert_eq!(journal(e), [(ADDED.to_string(), 1)], "что добавлено — в журнале");
    let t = tiles(e);
    assert_eq!((t[1].1.as_str(), t[1].2), ("свежая", 2), "открытая заявка свежая");
    assert!(t[1].3.starts_with("проверены: "), "когда проверены: {}", t[1].3);
    assert!(!e.base_files().is_empty(), "файл заявки на месте");
}

// ---------- 13. «Обновить базу», F5, таймер ----------

fn the_button_runs_auto_sync_and_the_pass_and_is_busy_all_along(jobs: &Jobs) {
    let e = boot("cp-button", jobs, Setup::default());
    opened(&e);
    assert!(enabled(&e, REFRESH, Role::Button) && e.app.centre.get_can_refresh(), "проверка сама: кнопка доступна");
    assert!(rows(&e)[0].base != 1, "проверка сама: файла ещё нет");
    hold(&e, SYNC);
    click(&e, REFRESH);
    assert!(e.app.centre.get_busy(), "занято с самого начала — ещё на автообновлении");
    assert!(!e.app.centre.get_can_refresh(), "пока идёт — вторая «Обновить» недоступна");
    assert!(!enabled(&e, "Обновляю…", Role::Button), "кнопка говорит «Обновляю…» и серая");
    e.wait("запрос списка дошёл до сервера", || e.count(SYNC) == 1);
    assert!(!e.app.auto_export_running(), "проверка сама: идёт только автообновление");
    assert!(e.app.centre.get_busy());
    look::click(e.app.centre.window(), &e.app.centre, "Обновляю…", Role::Button);
    press(&e, Key::F5);
    e.fence();
    assert_eq!(e.count(SYNC), 1, "повторные нажатия ничего не начинают: {:?}", e.paths());
    release(&e);
    brought_in(&e);
    assert!(enabled(&e, REFRESH, Role::Button) && e.app.centre.get_can_refresh(), "кончилось — кнопка снова доступна");
}

fn f5_does_the_same_as_the_button(jobs: &Jobs) {
    let e = boot("cp-f5", jobs, Setup::default());
    opened(&e);
    press(&e, Key::F5);
    assert!(e.app.centre.get_busy(), "F5 начинает заход");
    e.wait("автообновление спросило список", || e.count(SYNC) >= 1);
    brought_in(&e);
}

fn the_timer_tick_makes_it_busy_and_fills_the_window(jobs: &Jobs) {
    let e = boot("cp-timer", jobs, Setup::default());
    opened(&e);
    hold(&e, SYNC);
    e.app.auto_tick();
    assert!(e.app.centre.get_busy(), "тик таймера: занято с начала");
    release(&e);
    brought_in(&e);
}

fn opened_during_a_pass_it_is_busy_at_once(jobs: &Jobs) {
    let e = boot("cp-mid", jobs, Setup::default());
    hold(&e, SYNC);
    e.app.auto_tick();
    open(&e);
    assert!(e.app.centre.get_busy() && !e.app.centre.get_can_refresh(), "открыли посреди захода — «Обновляю…»");
    loaded(&e);
    assert!(e.app.centre.get_busy(), "чтение папки занятость не снимает");
    release(&e);
    brought_in(&e);
}

fn a_pass_that_ends_while_the_window_is_hidden_is_in_the_journal(jobs: &Jobs) {
    let e = boot("cp-hidden", jobs, Setup::default());
    opened(&e);
    hold(&e, SYNC);
    click(&e, REFRESH);
    press(&e, Key::Escape);
    assert!(!visible(&e), "Esc прячет окно и посреди захода");
    release(&e);
    e.wait("заход кончился", || !e.app.auto_sync_running() && !e.app.auto_export_running() && !e.base_files().is_empty());
    settle(&e.jobs, std::time::Duration::ZERO, || true);
    open(&e);
    assert_eq!(said(&e), [ADDED], "запись захода есть при открытии, без ожиданий");
    assert!(!e.app.centre.get_busy());
}

fn a_pass_with_nothing_to_say_ends_too(jobs: &Jobs) {
    // только отправка, а папка не репозиторий: ни строки трея, ни отметки — поток окну ничего не шлёт
    let settings = json!({"KnowledgeOpenTickets": false, "KnowledgeGitPush": true});
    let e = boot("cp-nothing", jobs, Setup { settings, ..Setup::default() });
    opened(&e);
    click(&e, REFRESH);
    assert!(e.app.centre.get_busy(), "заход идёт");
    pass_over(&e);
    assert_eq!(said(&e), Vec::<String>::new(), "сказать нечего — журнал пуст");
    assert!(e.app.centre.get_can_refresh(), "кнопка снова доступна");
}

fn a_failed_pass_ends_and_tells_why(jobs: &Jobs) {
    let e = boot("cp-failed", jobs, Setup::default());
    e.world.errors.lock().unwrap().insert(901, 500);
    opened(&e);
    click(&e, REFRESH);
    assert!(e.app.centre.get_busy(), "заход идёт");
    pass_over(&e);
    e.wait("беда в журнале", || !said(&e).is_empty());
    let j = journal(&e);
    assert!(j[0].0.starts_with("Открытые: не удалось — ") && j[0].1 == 3, "беда словами: {j:?}");
    let t = tiles(&e);
    assert!(t[1].3.starts_with("не удалось: ") && t[1].4 == 3, "и в плитке открытых: {:?}", t[1]);
}

fn a_switch_during_a_pass_leaves_the_window_free(jobs: &Jobs) {
    let e = boot("cp-switch", jobs, Setup::default());
    opened(&e);
    hold(&e, SYNC);
    click(&e, REFRESH);
    assert!(e.app.centre.get_busy());
    tick_box(&e, "Мои закрытые");
    assert_eq!(e.settings()["AutoExportClosed"], json!(true), "галочка записана и посреди захода");
    assert!(e.app.centre.get_busy(), "заход ещё идёт");
    release(&e);
    pass_over(&e);
    assert!(e.app.centre.get_can_refresh(), "окно не застряло в «Обновляю…»");
}

fn a_row_click_works_during_a_pass(jobs: &Jobs) {
    let e = boot("cp-row", jobs, Setup::default());
    opened(&e);
    hold(&e, SYNC);
    click(&e, REFRESH);
    let name = row_name(&rows(&e)[0]);
    look::click(e.app.centre.window(), &e.app.centre, &name, Role::ListItem);
    assert_eq!(e.app.window.get_selected_key().as_str(), card_key(901), "строка показывает карточку и посреди захода");
    release(&e);
    pass_over(&e);
}

// ---------- 16. журнал на экране ----------

/// Верх строки журнала на экране.
#[track_caller]
fn top_of(e: &Env, text: &str) -> f32 {
    let found = look::named(&e.app.centre, text);
    assert_eq!(found.len(), 1, "строка журнала «{text}» на экране");
    look::rect(&found[0]).y
}

fn the_journal_is_on_screen_newest_on_top(jobs: &Jobs) {
    let e = boot("cp-journal", jobs, Setup::default());
    opened(&e);
    click(&e, REFRESH);
    brought_in(&e);
    let t = e.app.centre.get_journal().row_data(0).unwrap().time.to_string();
    let b = t.as_bytes();
    assert!(b.len() == 5 && b[2] == b':' && t.chars().filter(char::is_ascii_digit).count() == 4, "время сегодня — ЧЧ:ММ: «{t}»");
    assert!(!look::texts_with(&e.app.centre, &t).is_empty(), "время строки видно");
    click(&e, REFRESH);
    pass_over(&e);
    assert_eq!(said(&e), ["Всё свежее", ADDED], "свежее сверху");
    assert_eq!(journal(&e)[0].1, 0, "«Всё свежее» — серая");
    assert!(top_of(&e, "Всё свежее") < top_of(&e, ADDED), "на экране свежая строка выше");
    click(&e, REFRESH);
    assert!(e.app.centre.get_busy());
    pass_over(&e);
    assert_eq!(said(&e), ["Всё свежее", ADDED], "тот же тихий заход строк не добавляет");
}

// ---------- 22. своё ----------

/// Заявка выгружена не заходом: в журнале — `n` записей, в базе — `tickets` заявок.
#[track_caller]
fn counted(e: &Env, n: usize, tickets: &str) {
    e.wait("запись в журнале и новые числа", || said(e).len() == n && value(e, 0) == tickets);
}

fn the_panel_export_is_told_in_the_journal(jobs: &Jobs) {
    let e = boot("cp-panel", jobs, Setup::default());
    opened(&e);
    assert_eq!(value(&e, 0), "0", "проверка сама: база пуста");
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.set_panel_open(true);
    e.app.window.invoke_export_to_base();
    e.wait("выгрузка из панели кончилась", || !e.app.window.get_exporting_to_base());
    let message = e.app.window.get_sync_message().to_string();
    assert!(message.starts_with("в базе знаний: tickets/"), "проверка сама: что сказала команда: {message}");
    counted(&e, 1, "1");
    assert_eq!(said(&e), [format!("#901: {message}")], "в журнале — те же слова и о какой заявке");
    // «Спросить базу знаний» в базу ничего не пишет и в журнал не идёт
    e.app.window.invoke_ask_base();
    e.wait("запрос агенту готов", || !e.app.window.get_asking_base());
    assert_eq!(said(&e).len(), 1, "«Спросить» в журнал не пишет");
    e.app.window.invoke_export_to_base();
    e.wait("вторая выгрузка кончилась", || !e.app.window.get_exporting_to_base());
    counted(&e, 2, "1");
    assert!(said(&e)[0].starts_with("#901: в базе знаний уже свежая: tickets/"), "свежее сверху: {:?}", said(&e));
}

fn the_quick_search_export_is_told_in_the_journal(jobs: &Jobs) {
    let e = boot("cp-palette", jobs, Setup::default());
    opened(&e);
    look::key(e.app.window.window(), "k", true);
    assert!(e.app.window.get_palette_open(), "проверка сама: быстрый поиск открыт");
    for c in "901".chars() {
        look::key(e.app.window.window(), c.to_string(), false);
    }
    look::key(e.app.window.window(), "e", true);
    e.wait("файл заявки в базе", || !e.base_files().is_empty());
    counted(&e, 1, "1");
    assert!(said(&e)[0].starts_with("#901: в базе знаний: tickets/"), "что сказала команда: {:?}", said(&e));
}

fn an_export_from_the_search_window_is_told_in_the_journal(jobs: &Jobs) {
    let e = boot("cp-finder", jobs, Setup::default());
    *e.world.rows.lock().unwrap() = vec![world::row(905), world::row(906)];
    opened(&e);
    e.app.window.invoke_open_search();
    e.find("");
    assert_eq!(e.rows().len(), 2, "проверка сама: найдены две");
    e.app.finder.invoke_toggle_all();
    e.app.finder.invoke_export_selected();
    e.wait("выгрузка из окна поиска кончилась", || !e.app.finder.get_working() && e.base_files().len() == 2);
    let message = e.app.finder.get_work_message().to_string();
    let first = message.lines().next().unwrap_or_default().to_string();
    assert!(!first.is_empty(), "проверка сама: окно поиска сказало, что вышло");
    counted(&e, 1, "2");
    assert!(
        said(&e)[0].starts_with(&format!("Из окна поиска: {first}")),
        "в журнале — итог выгрузки одной строкой: {:?} против {message:?}",
        said(&e)
    );
    assert!(!said(&e)[0].contains('\n'), "одна строка");
}

#[test]
fn centre_pass() {
    run(&[
        ("13: кнопка", the_button_runs_auto_sync_and_the_pass_and_is_busy_all_along),
        ("13: F5", f5_does_the_same_as_the_button),
        ("13: таймер", the_timer_tick_makes_it_busy_and_fills_the_window),
        ("13: открыли посреди захода", opened_during_a_pass_it_is_busy_at_once),
        ("13: заход кончился при спрятанном окне", a_pass_that_ends_while_the_window_is_hidden_is_in_the_journal),
        ("13: сказать нечего", a_pass_with_nothing_to_say_ends_too),
        ("13: заход не удался", a_failed_pass_ends_and_tells_why),
        ("13: галочка посреди захода", a_switch_during_a_pass_leaves_the_window_free),
        ("13: строка посреди захода", a_row_click_works_during_a_pass),
        ("16: журнал на экране", the_journal_is_on_screen_newest_on_top),
        ("22: «В базу знаний» из панели", the_panel_export_is_told_in_the_journal),
        ("22: Ctrl+E в быстром поиске", the_quick_search_export_is_told_in_the_journal),
        ("22: выгрузка из окна поиска", an_export_from_the_search_window_is_told_in_the_journal),
    ]);
}
