//! База знаний сама (1.1.0) — в приложении: открытая карточка доски по таймеру попадает в базу (файл заявки, `OPEN.md`), а
//! строка захода — в подсказку значка; «Готово» и карточка без номера — нет. Модульные проверки захода — tests/autoexport_open.rs;
//! здесь — то, что ими не видно: снимок доски в окне (`OpenWork`), условие «заход нужен» и путь строки в трей.

mod common;

use common::window::{install, wait_for};
use common::{Reply, serve_paths};
use std::fs;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;

const CHANGED: &str = "2026-12-01T10:00:00+03:00";

#[test]
fn an_open_board_card_reaches_the_knowledge_base_and_the_tray() {
    let (_windows, jobs) = install();
    let (url, seen) = serve_paths(|path| {
        if path.starts_with("/api/user?") {
            return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
        }
        if path.starts_with("/api/task/501?") {
            return Reply::json(&format!(
                r#"{{"Task":{{"Id":501,"Name":"Не печатает принтер","StatusName":"В работе","StatusId":32,"Creator":"Петрова А.","Created":"{CHANGED}","Changed":"{CHANGED}","Executors":"Я Сам"}}}}"#
            ));
        }
        if path.starts_with("/api/tasklifetime?") {
            return Reply::json(r#"{"TaskLifetimes":[],"Statuses":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#);
        }
        Reply::new(404, "text/plain", "мимо")
    });
    let dir = std::env::temp_dir().join(format!("tb-rs-open-app-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("tickets.json"),
        r#"[{"Id": "00000000-0000-4000-8000-000000000501", "Title": "Не печатает принтер", "Status": "InProgress", "IntraserviceId": 501},
            {"Id": "00000000-0000-4000-8000-000000000502", "Title": "Готовая", "Status": "Done", "IntraserviceId": 502},
            {"Id": "00000000-0000-4000-8000-000000000503", "Title": "Своя заметка", "Status": "Inbox"}]"#,
    )
    .unwrap();
    // закрытые выключены, открытые включены, отправка выключена (папка — не репозиторий: отправлять и некуда)
    fs::write(
        dir.join("settings.json"),
        format!(
            r#"{{"IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA", "AutoSyncMinutes": 15, "AutoExportClosed": false, "KnowledgeOpenTickets": true, "KnowledgeGitPush": false}}"#
        ),
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });

    assert!(app.auto_export_now(), "закрытые выключены, открытые включены — заход начат");
    wait_for(&jobs, "строка захода в подсказке значка", Duration::from_secs(10), || {
        app.tray_tip().contains("открыт")
    });
    let tip = app.tray_tip();
    assert!(tip.contains("база знаний:") && tip.contains("открытых обновлено 1"), "строка открытой части в трее: {tip}");
    let open = fs::read_to_string(dir.join("knowledge").join("OPEN.md")).unwrap();
    assert!(open.contains("#501 Не печатает принтер"), "открытая карточка в списке: {open}");
    assert!(!open.contains("#502") && !open.contains("Своя заметка"), "«Готово» и карточки без номера — нет: {open}");
    assert!(open.contains("](<tickets/"), "у заявки ссылка на её файл: {open}");
    let paths = seen.lock().unwrap().clone();
    assert!(!paths.iter().any(|p| p.starts_with("/api/task/502?")), "«Готово» не спрашивали: {paths:?}");
    let _ = fs::remove_dir_all(&dir);
}
