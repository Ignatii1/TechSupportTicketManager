//! Настройки сохранены, пока идёт заход автовыгрузки (1.1.0, ревью, находка C1): с выключателями по умолчанию (открытые и отправка
//! включены) выключили выгрузку закрытых — прежний заход закрытых должен быть остановлен, его строка не попадает в трей, а его
//! отметка не возвращается в settings.json. Окно без экрана: платформа Slint ставится раз на процесс — проверка одна.

mod common;

use common::window::{install, wait_for};
use common::{Reply, route_parallel};
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;
use ticketboard::settings::read_settings;

#[derive(Default)]
struct Gate {
    arrived: AtomicBool,
    release: AtomicBool,
}

impl Gate {
    fn held(&self) {
        self.arrived.store(true, SeqCst);
        let asked = Instant::now();
        while !self.release.load(SeqCst) && asked.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn a_closed_export_switched_off_mid_pass_leaves_no_mark_and_no_line_even_with_the_open_part_on() {
    let (_windows, jobs) = install();
    let statuses_gate = Arc::new(Gate::default());
    let user_gate = Arc::new(Gate::default());
    let users = Arc::new(AtomicUsize::new(0));
    let yesterday = ticketboard::clock::now() - chrono::Duration::days(1);
    let changed = yesterday.format("%Y-%m-%dT%H:%M:%S").to_string();
    let (sg, ug, n) = (statuses_gate.clone(), user_gate.clone(), users.clone());
    let (url, _seen) = route_parallel(move |path| {
        if path.starts_with("/api/user?") {
            // первый раз («кто я» прежнего захода) отвечаем сразу; следующие (новый заход после сохранения) держим
            if n.fetch_add(1, SeqCst) > 0 {
                ug.held();
            }
            return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
        }
        if path.starts_with("/api/taskstatus") {
            sg.held();
            return Reply::json(r#"[{"Id":28,"Name":"Закрыта","IsFinal":true}]"#);
        }
        if path.starts_with("/api/tasklifetime?") {
            return Reply::json(r#"{"TaskLifetimes":[],"Statuses":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#);
        }
        if path.starts_with("/api/task/700001") {
            return Reply::json(&format!(
                r#"{{"Task":{{"Id":700001,"Name":"Принтер","StatusName":"Закрыта","StatusId":28,"Creator":"Петрова А.","Created":"{changed}","Changed":"{changed}","Executors":"Я Сам"}}}}"#
            ));
        }
        if path.starts_with("/api/task?") && path.contains("StatusIds") {
            return Reply::json(&format!(
                r#"{{"Tasks":[{{"Id":700001,"Name":"Принтер","StatusId":28,"Created":"{changed}","Changed":"{changed}","Creator":"Петрова А.","CreatorId":50,"Executors":"Я Сам","ExecutorIds":[7]}}],"Paginator":{{"Count":1,"Page":1,"PageCount":1,"HasNextPage":false}}}}"#
            ));
        }
        Reply::json(r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1,"HasNextPage":false}}"#)
    });
    let dir = std::env::temp_dir().join(format!("tb-rs-midpass-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("tickets.json"), "[]").unwrap();
    fs::write(
        dir.join("settings.json"),
        format!(
            r#"{{"IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA", "AutoSyncMinutes": 15, "AutoExportClosed": true}}"#
        ),
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    let maker_url = url.clone();
    app.use_client_maker(move |_s: &ticketboard::settings::Settings| Some(Client::new(&maker_url, "me", "p", Duration::from_secs(10))));
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });
    let marked = |dir: &std::path::Path| read_settings(dir).0.auto_export_since.is_some();

    assert!(app.auto_export_now(), "заход начат");
    wait_for(&jobs, "заход дошёл до справочника статусов", Duration::from_secs(10), || {
        statuses_gate.arrived.load(SeqCst)
    });
    assert!(marked(&dir), "начало захода записано в settings.json (без этого проверка ниже пуста)");
    // выгрузку закрытых выключили, открытые и отправка — по умолчанию включены
    let mut s = read_settings(&dir).0;
    assert!(s.knowledge_open_tickets && s.knowledge_git_push, "выключатели по умолчанию");
    s.auto_export_closed = false;
    s.clone().save(&dir).unwrap();
    app.apply_settings(s);
    assert!(!marked(&dir), "выключили выгрузку — отметка забыта");
    statuses_gate.release.store(true, SeqCst);
    // прежний заход кончил — об этом говорит одно: новый заход начался и встал на «кто я» (его держит сервер)
    wait_for(&jobs, "прежний заход кончил — новый начат", Duration::from_secs(10), || app.auto_export_now());
    wait_for(&jobs, "новый заход дошёл до «кто я»", Duration::from_secs(10), || user_gate.arrived.load(SeqCst));
    wait_for(&jobs, "что прислал прежний заход, разобрано", Duration::from_secs(2), || true);
    let tip = app.tray_tip();
    user_gate.release.store(true, SeqCst);
    let mut wrong = Vec::new();
    if tip.contains("выгружено") || tip.contains("новых нет") {
        wrong.push(format!("строка закрытых прежнего захода попала в трей: {tip}"));
    }
    if marked(&dir) {
        wrong.push("отметка прежнего захода вернулась в settings.json".to_string());
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
