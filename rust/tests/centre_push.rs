//! Окно «База знаний» (1.5.0, проверка 14 из docs/HISTORY.md «1.5.0»): «Отправить в GitHub сейчас» — только git, и когда «отправлять
//! сами» выключено и автообновление на нуле; не репозиторий и доска только для чтения — серая; сбой — словами; пока отправка идёт,
//! ничего другого не начинается (push держит крючок `pre-push`). Окно без экрана: сценарии под `catch_unwind`.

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
#[cfg(unix)]
use slint::ComponentHandle;
#[cfg(unix)]
use slint::platform::Key;
use std::fs;
#[cfg(unix)]
use world::card_key;
use world::{Env, run};

const PUSH: &str = "Отправить в GitHub сейчас";
const REFRESH: &str = "Обновить базу (F5)";
const SENT: &str = "Отправлено в GitHub";

/// Нажать кнопку и дождаться конца отправки.
#[track_caller]
fn push(e: &Env) {
    let before = journal(e).len();
    click(e, PUSH);
    e.wait("отправка кончилась", || !e.app.centre.get_busy() && journal(e).len() > before);
}

fn it_pushes_with_the_switch_off_and_auto_sync_at_zero(jobs: &Jobs) {
    let e = boot("cg-off", jobs, Setup { settings: json!({"AutoSyncMinutes": 0}), ..Setup::default() });
    let rig = Rig::new(&e);
    rig.change("правка руками");
    opened(&e);
    assert_eq!(e.settings()["KnowledgeGitPush"], json!(false), "проверка сама: «отправлять сами» выключено");
    assert_eq!(tiles(&e)[2].1, "ждёт отправки 1 файл");
    assert!(e.app.centre.get_can_push() && enabled(&e, PUSH, Role::Button), "кнопка доступна");
    let asked = e.paths();
    click(&e, PUSH);
    assert!(e.app.centre.get_busy(), "пока идёт отправка — занято");
    e.wait("отправка кончилась", || !e.app.centre.get_busy() && !said(&e).is_empty());
    assert_eq!(journal(&e), [(SENT.to_string(), 2)], "журнал говорит, что ушло");
    assert_eq!(rig.remote_seed(), "правка руками", "на «GitHub» — правка");
    e.wait("плитка GitHub прочитана заново", || tiles(&e)[2].1 == "всё отправлено");
    e.fence();
    assert_eq!(e.paths(), asked, "Интрасервис ни о чём не спрашивали");
    assert!(e.base_files().is_empty(), "заявки заново не выгружались");
    push(&e);
    assert_eq!(said(&e)[0], "Отправлять нечего: в GitHub всё уже есть", "по кнопке отвечает всегда");
}

fn the_row_of_the_ticket_turns_from_waiting_to_sent(jobs: &Jobs) {
    let e = boot("cg-rows", jobs, Setup::default());
    let _rig = Rig::new(&e);
    opened(&e);
    assert!(e.app.auto_export_now(), "заход начат");
    e.wait("файл заявки ждёт отправки", || rows(&e)[0].base == 1 && rows(&e)[0].sent == 2);
    pass_over(&e);
    push(&e);
    e.wait("отправлена", || rows(&e)[0].sent == 1);
}

fn a_folder_that_is_not_a_repository_has_it_grey(jobs: &Jobs) {
    let e = boot("cg-norepo", jobs, Setup::default());
    opened(&e);
    assert_eq!(tiles(&e)[2].1, "папка не в git-репозитории");
    assert!(!e.app.centre.get_can_push() && !enabled(&e, PUSH, Role::Button), "отправлять некуда — кнопка серая");
    click(&e, PUSH);
    assert!(!e.app.centre.get_busy() && said(&e).is_empty(), "серая ничего не делает");
    assert!(enabled(&e, REFRESH, Role::Button), "«Обновить базу» доступна");
}

fn a_read_only_board_has_it_grey(jobs: &Jobs) {
    let e = boot("cg-ro", jobs, Setup { owner: false, ..Setup::default() });
    let rig = Rig::new(&e);
    rig.change("не уйдёт");
    opened(&e);
    assert_eq!(tiles(&e)[2].1, "ждёт отправки 1 файл", "проверка сама: репозиторий прочитан");
    assert!(!e.app.centre.get_can_push() && !enabled(&e, PUSH, Role::Button), "доска только для чтения — кнопка серая");
    click(&e, PUSH);
    assert!(!e.app.centre.get_busy(), "серая ничего не делает");
    assert_eq!(rig.remote_seed(), "одна");
}

fn a_failed_push_is_told_in_words(jobs: &Jobs) {
    let e = boot("cg-fail", jobs, Setup::default());
    let rig = Rig::new(&e);
    rig.change("правка");
    rig.break_origin();
    opened(&e);
    push(&e);
    let j = journal(&e);
    assert!(j.len() == 1 && j[0].0.starts_with("GitHub: не отправлено — ") && j[0].1 == 3, "беда словами: {j:?}");
    e.wait("плитка помнит сбой, хоть «сама» и выключено", || {
        let t = &tiles(&e)[2];
        t.3.starts_with("не отправлено: ") && t.4 == 3
    });
    assert!(e.app.centre.get_can_push(), "кнопка снова доступна");
    let log = fs::read_to_string(e.dir.join("errors.log")).unwrap_or_default();
    assert!(log.contains("Отправка базы в GitHub: "), "подробности — в errors.log: {log}");
    rig.fix_origin();
    push(&e);
    assert_eq!(said(&e)[0], SENT, "починили — ушло");
}

fn the_tray_line_follows_the_push(jobs: &Jobs) {
    let settings = json!({"KnowledgeOpenTickets": false, "KnowledgeGitPush": true});
    let e = boot("cg-tray", jobs, Setup { settings, ..Setup::default() });
    let rig = Rig::new(&e);
    rig.change("правка");
    rig.break_origin();
    opened(&e);
    assert!(e.app.auto_export_now(), "заход начат");
    e.wait("строка трея о неотправленном", || e.app.tray_tip().contains("GitHub: не отправлено"));
    pass_over(&e);
    rig.fix_origin();
    push(&e);
    let tip = e.app.tray_tip();
    assert!(tip.contains("в GitHub ✓") && !tip.contains("не отправлено"), "трей — вслед за кнопкой: {tip}");
}

/// Отправка держится на крючке: репозиторий с правкой, кнопка нажата.
#[cfg(unix)]
#[track_caller]
fn pushing(name: &str, jobs: &Jobs) -> (Env, Rig, Hold) {
    let e = boot(name, jobs, Setup::default());
    let rig = Rig::new(&e);
    rig.change("правка");
    let hold = Hold::new(&e, &rig);
    opened(&e);
    click(&e, PUSH);
    hold.reached(&e);
    (e, rig, hold)
}

#[cfg(unix)]
#[track_caller]
fn finished(e: &Env, rig: &Rig, hold: &Hold) {
    hold.release();
    e.wait("отправка кончилась", || !e.app.centre.get_busy() && !said(e).is_empty());
    assert_eq!(said(e), [SENT], "одна запись об одной отправке");
    assert_eq!(hold.pushes(), 1, "отправка одна");
    assert_eq!(rig.remote_seed(), "правка");
}

#[cfg(unix)]
fn while_pushing_both_buttons_and_f5_start_nothing(jobs: &Jobs) {
    let (e, rig, hold) = pushing("cg-busy", jobs);
    assert!(e.app.centre.get_busy() && !e.app.centre.get_can_push() && !e.app.centre.get_can_refresh(), "обе кнопки серые");
    assert!(!enabled(&e, "Обновляю…", Role::Button), "кнопка говорит «Обновляю…»");
    assert!(!enabled(&e, PUSH, Role::Button));
    let asked = e.paths();
    press(&e, Key::F5);
    assert!(!e.app.auto_sync_running(), "F5 во время отправки: заход не начинается");
    look::click(e.app.centre.window(), &e.app.centre, "Обновляю…", Role::Button);
    assert!(!e.app.auto_sync_running(), "«Обновить» во время отправки: заход не начинается");
    click(&e, PUSH);
    e.fence();
    assert_eq!(e.paths(), asked, "сервер ни о чём не спрашивали");
    finished(&e, &rig, &hold);
}

#[cfg(unix)]
fn while_pushing_esc_and_a_row_still_work(jobs: &Jobs) {
    let (e, rig, hold) = pushing("cg-esc", jobs);
    let name = row_name(&rows(&e)[0]);
    look::click(e.app.centre.window(), &e.app.centre, &name, Role::ListItem);
    assert_eq!(e.app.window.get_selected_key().as_str(), card_key(901), "строка показывает карточку");
    press(&e, Key::Escape);
    assert!(!visible(&e), "Esc прячет окно и посреди отправки");
    hold.release();
    // спрятанное окно не трогают: конец отправки виден по «занято» приложения, а её итог — уже в очереди окна
    e.wait("отправка кончилась", || !e.app.auto_export_running());
    e.wait("итог разобран", || true);
    open(&e);
    assert_eq!(said(&e), [SENT], "запись есть при открытии");
    assert!(!e.app.centre.get_busy());
    assert_eq!(rig.remote_seed(), "правка");
}

#[cfg(unix)]
fn while_pushing_a_switch_and_settings_keep_the_outcome(jobs: &Jobs) {
    let (e, rig, hold) = pushing("cg-switch", jobs);
    tick_box(&e, "Мои закрытые");
    assert_eq!(e.settings()["AutoExportClosed"], json!(true), "галочка записана");
    apply(&e, |s| s.wip_limit = 3);
    assert!(e.app.centre.get_busy(), "отправка ещё идёт");
    finished(&e, &rig, &hold);
    assert!(e.app.centre.get_can_push(), "окно не застряло");
}

#[test]
fn centre_push() {
    run(&[
        ("14: выключено и 0 минут", it_pushes_with_the_switch_off_and_auto_sync_at_zero),
        ("14: строка таблицы", the_row_of_the_ticket_turns_from_waiting_to_sent),
        ("14: не репозиторий", a_folder_that_is_not_a_repository_has_it_grey),
        ("14: только для чтения", a_read_only_board_has_it_grey),
        ("14: сбой", a_failed_push_is_told_in_words),
        ("14: строка трея", the_tray_line_follows_the_push),
        #[cfg(unix)]
        ("14: пока идёт — ничего другого", while_pushing_both_buttons_and_f5_start_nothing),
        #[cfg(unix)]
        ("14: пока идёт — Esc и строка", while_pushing_esc_and_a_row_still_work),
        #[cfg(unix)]
        ("14: пока идёт — галочка и настройки", while_pushing_a_switch_and_settings_keep_the_outcome),
    ]);
}
