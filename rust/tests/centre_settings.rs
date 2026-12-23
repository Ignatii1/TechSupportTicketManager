//! Окно «База знаний» (1.5.0, проверки 15 и 18 из docs/HISTORY.md «1.5.0»): три галочки — те же настройки, что в «Настройках»:
//! пишутся сразу и в работе, открытая форма получает то же, отказ записи возвращает галочку; почему база не обновляется — строкой,
//! «Обновить базу» серая. Окно без экрана: сценарии под `catch_unwind`, у каждого своя программа и папка.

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
use serde_json::{Value, json};
use slint::platform::Key;
use std::fs;
use world::{Env, run};

const OPEN: &str = "Открытые с доски";
const CLOSED: &str = "Мои закрытые";
const PUSH: &str = "В GitHub — сами";
const REFRESH: &str = "Обновить базу (F5)";
const SWITCHES: [(&str, &str); 3] = [(OPEN, "KnowledgeOpenTickets"), (CLOSED, "AutoExportClosed"), (PUSH, "KnowledgeGitPush")];

fn all_off() -> Value {
    json!({"KnowledgeOpenTickets": false, "AutoExportClosed": false, "KnowledgeGitPush": false})
}

/// Что в `settings.json`, кроме названного поля: всё прежнее осталось.
#[track_caller]
fn rest_is_kept(before: &Value, after: &Value, changed: &str) {
    for (k, v) in before.as_object().unwrap() {
        if k != changed {
            assert_eq!(&after[k], v, "поле {k} не тронуто");
        }
    }
}

// ---------- 15. галочки ----------

fn the_ticks_show_the_settings(jobs: &Jobs) {
    let settings = json!({"KnowledgeOpenTickets": true, "AutoExportClosed": false, "KnowledgeGitPush": true});
    let e = boot("cs-show", jobs, Setup { settings, ..Setup::default() });
    opened(&e);
    assert_eq!((ticked(&e, OPEN), ticked(&e, CLOSED), ticked(&e, PUSH)), (true, false, true));
    assert!(e.app.centre.get_can_switch() && SWITCHES.iter().all(|(n, _)| enabled(&e, n, Role::Checkbox)), "галочки доступны");
}

fn the_closed_tick_is_named_by_the_reach(jobs: &Jobs) {
    for (reach, label) in [("Closed", "Все закрытые"), ("All", "Все заявки")] {
        let e = boot("cs-reach", jobs, Setup { settings: json!({"AutoExportReach": reach}), ..Setup::default() });
        opened(&e);
        assert_eq!(e.app.centre.get_closed_label().as_str(), label);
        look::one(&e.app.centre, label, Role::Checkbox);
    }
}

fn a_tick_is_written_at_once_and_other_fields_stay(jobs: &Jobs) {
    let settings = json!({"KnowledgeOpenTickets": false, "FieldOfTheFuture": 42, "OverdueDays": 6});
    let e = boot("cs-write", jobs, Setup { settings, ..Setup::default() });
    // файл в том виде, в каком его пишет программа: дальше сравниваются все поля
    apply(&e, |_| {});
    opened(&e);
    for (name, field) in SWITCHES {
        let before = e.settings();
        let was = ticked(&e, name);
        tick_box(&e, name);
        let after = e.settings();
        assert_eq!(after[field], json!(!was), "«{name}» записана сразу в {field}");
        assert_eq!(ticked(&e, name), !was, "галочка показывает новое");
        rest_is_kept(&before, &after, field);
        tick_box(&e, name);
        assert_eq!(e.settings()[field], json!(was), "и обратно");
    }
}

fn a_tick_is_in_work_at_once(jobs: &Jobs) {
    let e = boot("cs-work", jobs, Setup { settings: all_off(), ..Setup::default() });
    opened(&e);
    assert!(e.app.auto_export_every().is_none(), "проверка сама: всё выключено — заходов нет");
    tick_box(&e, OPEN);
    assert!(e.app.auto_export_every().is_some(), "включили — заходы идут");
    assert!(e.app.auto_export_now(), "и начинаются");
    e.wait("строка захода в трее", || e.app.tray_tip().contains("база знаний"));
    pass_over(&e);
    tick_box(&e, OPEN);
    assert!(e.app.auto_export_every().is_none(), "выключили — заходов нет");
    assert!(!e.app.tray_tip().contains("база знаний"), "и строки трея нет: {}", e.app.tray_tip());
}

fn an_open_settings_form_gets_the_value_and_keeps_it(jobs: &Jobs) {
    let e = boot("cs-form", jobs, Setup { settings: all_off(), ..Setup::default() });
    opened(&e);
    e.app.show_settings();
    let s = &e.app.settings;
    s.set_wip_limit("9".into());
    s.invoke_edited();
    for name in [OPEN, CLOSED, PUSH] {
        tick_box(&e, name);
    }
    assert_eq!(
        (s.get_knowledge_open_tickets(), s.get_auto_export_closed(), s.get_knowledge_git_push()),
        (true, true, true),
        "открытая форма показывает то же"
    );
    assert_eq!(s.get_wip_limit().as_str(), "9", "набранное в форме не пропало");
    s.invoke_save();
    let file = e.settings();
    assert_eq!(
        (&file["KnowledgeOpenTickets"], &file["AutoExportClosed"], &file["KnowledgeGitPush"], &file["WipLimit"]),
        (&json!(true), &json!(true), &json!(true), &json!(9)),
        "«Сохранить» не вернуло прежние галочки"
    );
}

fn a_tick_that_cannot_be_written_goes_back(jobs: &Jobs) {
    let e = boot("cs-denied", jobs, Setup::default());
    opened(&e);
    let every = e.app.auto_export_every();
    assert!(every.is_some() && ticked(&e, OPEN), "проверка сама: открытые включены");
    let file = e.dir.join("settings.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    tick_box(&e, OPEN);
    assert!(ticked(&e, OPEN), "не записалось — галочка назад");
    assert!(e.app.centre.get_keep_open());
    let trouble = e.app.centre.get_trouble().to_string();
    assert!(trouble.starts_with("Не удалось сохранить: "), "причина словами: «{trouble}»");
    assert!(!look::texts_with(&e.app.centre, "Не удалось сохранить: ").is_empty(), "и на экране");
    assert_eq!(e.app.auto_export_every(), every, "в работе — прежнее");
    fs::remove_dir(&file).unwrap();
    tick_box(&e, OPEN);
    assert!(!ticked(&e, OPEN), "записалось — галочка снята");
    assert_eq!(e.settings()["KnowledgeOpenTickets"], json!(false));
}

fn grey_ticks(e: &Env, what: &str) {
    let file = fs::read(e.dir.join("settings.json")).unwrap();
    assert!(!e.app.centre.get_can_switch(), "{what}: галочки серые");
    for (name, _) in SWITCHES {
        assert!(!enabled(e, name, Role::Checkbox), "{what}: «{name}» серая");
        let was = ticked(e, name);
        tick_box(e, name);
        assert_eq!(ticked(e, name), was, "{what}: серая не переключается");
    }
    assert_eq!(fs::read(e.dir.join("settings.json")).unwrap(), file, "{what}: settings.json не тронут");
}

fn a_read_only_board_has_grey_ticks(jobs: &Jobs) {
    let e = boot("cs-ro", jobs, Setup { owner: false, ..Setup::default() });
    opened(&e);
    grey_ticks(&e, "доска только для чтения");
}

fn unreadable_settings_have_grey_ticks(jobs: &Jobs) {
    let mut e = boot("cs-broken", jobs, Setup::default());
    fs::write(e.dir.join("settings.json"), "{ не json").unwrap();
    reopen(&mut e, true);
    opened(&e);
    grey_ticks(&e, "settings.json не читается");
    let trouble = e.app.centre.get_trouble().to_string();
    assert!(trouble.starts_with("База не обновляется: settings.json"), "настоящая причина, а не «API не настроен»: {trouble}");
}

// ---------- 18. почему не обновляется ----------

#[track_caller]
fn stopped(e: &Env, why: &str) {
    assert!(e.app.centre.get_trouble().starts_with(why), "причина: «{}», ждали «{why}»", e.app.centre.get_trouble());
    assert!(!look::texts_with(&e.app.centre, why).is_empty(), "причина на экране");
    assert!(!e.app.centre.get_can_refresh() && !enabled(e, REFRESH, Role::Button), "«Обновить базу» серая");
    let asked = e.paths();
    click(e, REFRESH);
    press(e, Key::F5);
    no_pass(e, "серая кнопка и F5");
    e.fence();
    assert_eq!(e.paths(), asked, "сервер ни о чём не спрашивали");
}

#[track_caller]
fn gone(e: &Env) {
    e.wait("причина пропала", || e.app.centre.get_trouble().is_empty() && e.app.centre.get_can_refresh());
    assert!(enabled(e, REFRESH, Role::Button), "«Обновить базу» доступна");
}

/// Форма настроек: изменить и «Сохранить».
#[track_caller]
fn saved(e: &Env, change: impl FnOnce(&ticketboard::SettingsWindow)) {
    e.app.show_settings();
    change(&e.app.settings);
    e.app.settings.invoke_edited();
    e.app.settings.invoke_save();
    assert_eq!(e.app.settings.get_save_error().as_str(), "", "проверка сама: форма записалась");
}

fn nothing_stops_the_base_by_default(jobs: &Jobs) {
    let e = boot("cs-fine", jobs, Setup::default());
    opened(&e);
    assert_eq!(e.app.centre.get_trouble().as_str(), "");
    assert!(e.app.centre.get_can_refresh() && enabled(&e, REFRESH, Role::Button));
}

fn a_read_only_board_says_so(jobs: &Jobs) {
    let e = boot("cs-why-ro", jobs, Setup { owner: false, ..Setup::default() });
    opened(&e);
    stopped(&e, "Доска только для чтения — база не обновляется");
}

fn no_api_says_so_until_it_is_set(jobs: &Jobs) {
    let e = boot("cs-why-api", jobs, Setup { settings: json!({"IntraserviceBaseUrl": ""}), ..Setup::default() });
    opened(&e);
    stopped(&e, "База не обновляется: API не настроен");
    let url = e.url.clone();
    saved(&e, |s| s.set_base_url(url.as_str().into()));
    gone(&e);
}

fn zero_minutes_says_so_until_a_period_is_set(jobs: &Jobs) {
    let e = boot("cs-why-zero", jobs, Setup { settings: json!({"AutoSyncMinutes": 0}), ..Setup::default() });
    opened(&e);
    stopped(&e, "База не обновляется: автообновление выключено (период 0 минут в настройках)");
    saved(&e, |s| s.set_auto_sync_minutes("15".into()));
    gone(&e);
}

fn everything_off_says_so_until_one_tick(jobs: &Jobs) {
    let e = boot("cs-why-off", jobs, Setup { settings: all_off(), ..Setup::default() });
    opened(&e);
    stopped(&e, "База не обновляется: всё, что держит её свежей, выключено внизу");
    tick_box(&e, CLOSED);
    gone(&e);
    tick_box(&e, CLOSED);
    stopped(&e, "База не обновляется: всё, что держит её свежей, выключено внизу");
}

#[test]
fn centre_settings() {
    run(&[
        ("15: галочки показывают настройки", the_ticks_show_the_settings),
        ("15: имя галочки закрытых", the_closed_tick_is_named_by_the_reach),
        ("15: пишется сразу", a_tick_is_written_at_once_and_other_fields_stay),
        ("15: в работе сразу", a_tick_is_in_work_at_once),
        ("15: открытая форма настроек", an_open_settings_form_gets_the_value_and_keeps_it),
        ("15: отказ записи", a_tick_that_cannot_be_written_goes_back),
        ("15: только для чтения", a_read_only_board_has_grey_ticks),
        ("15: настройки не читаются", unreadable_settings_have_grey_ticks),
        ("18: всё в порядке", nothing_stops_the_base_by_default),
        ("18: только для чтения", a_read_only_board_says_so),
        ("18: нет API", no_api_says_so_until_it_is_set),
        ("18: 0 минут", zero_minutes_says_so_until_a_period_is_set),
        ("18: всё выключено", everything_off_says_so_until_one_tick),
    ]);
}
