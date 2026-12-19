//! Отправку в GitHub выключили, пока идёт заход автовыгрузки (1.1.0, ревью тестов): прежний заход остановлен и в GitHub ничего не
//! отправляет — хотя начинал с включённой отправкой. Пара к tests/settings_knowledge_midpass.rs (там выключают закрытые).
//! Окно без экрана: платформа Slint ставится раз на процесс — проверка одна.

mod common;

use common::window::{install, wait_for};
use common::{Reply, route_parallel};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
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

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git запускается");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn push_switched_off_mid_pass_sends_nothing() {
    let (_windows, jobs) = install();
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    let (url, _seen) = route_parallel(move |path| {
        if path.starts_with("/api/user?") {
            return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
        }
        if path.starts_with("/api/taskstatus") {
            g.held(); // заход закрытых держим здесь, пока не сохраним настройки
            return Reply::json(r#"[{"Id":28,"Name":"Закрыта","IsFinal":true}]"#);
        }
        Reply::json(r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1,"HasNextPage":false}}"#)
    });
    let dir = std::env::temp_dir().join(format!("tb-rs-midpush-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    // база — корень своего репозитория с «GitHub» (голый репозиторий рядом); в ней уже есть правка, которую отправил бы git
    git(&dir, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    git(&dir, &["clone", "-q", "remote.git", "kb"]);
    let kb = dir.join("kb");
    for (k, v) in [("user.name", "Тест"), ("user.email", "test@example.invalid"), ("http.proxy", ""), ("core.autocrlf", "false")] {
        git(&kb, &["config", k, v]);
    }
    fs::write(kb.join("seed.md"), "одна\n").unwrap();
    git(&kb, &["add", "-A"]);
    git(&kb, &["commit", "-q", "-m", "init"]);
    git(&kb, &["push", "-q", "-u", "origin", "main"]);
    fs::write(kb.join("seed.md"), "правка, которую не отправят\n").unwrap();
    let data = dir.join("app");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("tickets.json"), "[]").unwrap();
    let kb_json = serde_json::to_string(&kb.display().to_string()).unwrap();
    fs::write(
        data.join("settings.json"),
        format!(
            r#"{{"IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA", "AutoSyncMinutes": 15, "AutoExportClosed": true, "KnowledgeDir": {kb_json}, "KnowledgeOpenTickets": true, "KnowledgeGitPush": true}}"#
        ),
    )
    .unwrap();
    let app = App::open(&data, true).unwrap();
    let maker_url = url.clone();
    app.use_client_maker(move |_s: &ticketboard::settings::Settings| Some(Client::new(&maker_url, "me", "p", Duration::from_secs(10))));
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });

    assert!(app.auto_export_now(), "заход начат");
    wait_for(&jobs, "заход дошёл до справочника статусов", Duration::from_secs(10), || {
        gate.arrived.load(SeqCst)
    });
    let mut s = read_settings(&data).0;
    s.knowledge_git_push = false;
    s.clone().save(&data).unwrap();
    app.apply_settings(s);
    gate.release.store(true, SeqCst);
    // прежний заход кончил — новый начинается (отправка выключена, он git не трогает)
    wait_for(&jobs, "прежний заход кончил", Duration::from_secs(10), || app.auto_export_now());
    let remote_commits = git(&dir.join("remote.git"), &["rev-list", "--count", "main"]);
    let local_commits = git(&kb, &["rev-list", "--count", "HEAD"]);
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(remote_commits, "1", "выключили отправку посреди захода — в GitHub ничего не ушло");
    assert_eq!(local_commits, "1", "и коммита не было");
}
