//! Окно «Настройки»: два выключателя открытых заявок и отправки в GitHub (1.1.0, карточка C, решение 7) — окно открывается на
//! сохранённом (нет полей в файле — оба включены), «Сохранить» пишет `KnowledgeOpenTickets` и `KnowledgeGitPush`, а заход
//! автовыгрузки начинается, когда включено хотя бы одно из трёх (закрытые, открытые, отправка): `App::auto_export_now`.
//! Окно без экрана (`common::window`): платформа Slint ставится раз на процесс — проверка одна, разделы идут под `catch_unwind`.

mod common;

use common::window::{Jobs, install, wait_for};
use common::{Reply, route_parallel};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;

struct Env {
    app: App,
    dir: PathBuf,
}

impl Env {
    /// Доска, что пишется, с `settings.json` из `fields` (JSON-поля через запятую) и поддельным сервером, что знает «кто я».
    fn open(tag: &str, fields: &str) -> Env {
        let (url, _seen) = route_parallel(|path| {
            if path.starts_with("/api/user?") {
                return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
            }
            Reply::new(404, "text/plain", "мимо")
        });
        let dir = std::env::temp_dir().join(format!("tb-rs-settings-knowledge-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tickets.json"), "[]").unwrap();
        let extra = if fields.is_empty() { String::new() } else { format!(", {fields}") };
        fs::write(
            dir.join("settings.json"),
            format!(
                r#"{{"IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA", "AutoSyncMinutes": 15, "AutoExportClosed": false{extra}}}"#
            ),
        )
        .unwrap();
        let app = App::open(&dir, true).unwrap();
        app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
        app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });
        Env { app, dir }
    }

    fn gear(&self) {
        self.app.window.invoke_open_settings();
    }

    fn switches(&self) -> (bool, bool) {
        (self.app.settings.get_knowledge_open_tickets(), self.app.settings.get_knowledge_git_push())
    }

    fn saved(&self) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join("settings.json")).unwrap()).unwrap()
    }

    fn flip(&self, open: bool, push: bool) {
        self.app.settings.set_knowledge_open_tickets(open);
        self.app.settings.set_knowledge_git_push(push);
        self.app.settings.invoke_edited();
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// В `settings.json` этих полей нет (старый файл C# и прежний Rust) — окно показывает оба включёнными, как `Settings::default`.
fn missing_fields_open_as_on() {
    let e = Env::open("defaults", "");
    e.gear();
    assert_eq!(e.switches(), (true, true), "полей нет — «Открытые заявки…» и «Отправлять в GitHub…» включены");
}

/// Сохранённое — в окне: false/false, потом true/false и false/true — каждый выключатель сам по себе.
fn saved_values_are_shown() {
    for (i, (open, push)) in [(false, false), (true, false), (false, true), (true, true)].into_iter().enumerate() {
        let e = Env::open(&format!("shown-{i}"), &format!(r#""KnowledgeOpenTickets": {open}, "KnowledgeGitPush": {push}"#));
        e.gear();
        assert_eq!(e.switches(), (open, push), "сохранено {open}/{push} — в окне то же");
    }
}

/// «Сохранить» пишет оба поля в `settings.json` под их постоянными именами; чужие поля и остальные настройки целы.
fn saving_writes_both_fields() {
    let e = Env::open("save-off", "");
    e.gear();
    e.flip(false, false);
    e.app.settings.invoke_save();
    let v = e.saved();
    assert_eq!(
        (v["KnowledgeOpenTickets"].clone(), v["KnowledgeGitPush"].clone()),
        (false.into(), false.into()),
        "выключили оба — в файле false/false"
    );
    assert_eq!(v["AutoSyncMinutes"], 15, "остальные настройки не тронуты");
    // включить обратно и открыть заново — окно показывает сохранённое
    e.gear();
    assert_eq!(e.switches(), (false, false), "следующее открытие — из сохранённого");
    e.flip(true, true);
    e.app.settings.invoke_save();
    let v = e.saved();
    assert_eq!((v["KnowledgeOpenTickets"].clone(), v["KnowledgeGitPush"].clone()), (true.into(), true.into()), "включили — true/true");

    // по одному: другой не меняется
    let e = Env::open("save-one", r#""KnowledgeOpenTickets": true, "KnowledgeGitPush": true"#);
    e.gear();
    e.flip(false, true);
    e.app.settings.invoke_save();
    let v = e.saved();
    assert_eq!(
        (v["KnowledgeOpenTickets"].clone(), v["KnowledgeGitPush"].clone()),
        (false.into(), true.into()),
        "выключены открытые, отправка прежняя"
    );
}

/// «Отмена»: правка выключателей без «Сохранить» файл не меняет.
fn cancel_keeps_the_file() {
    let e = Env::open("cancel", r#""KnowledgeOpenTickets": true, "KnowledgeGitPush": true"#);
    e.gear();
    e.flip(false, false);
    e.app.settings.invoke_cancel();
    let v = e.saved();
    assert_eq!(
        (v["KnowledgeOpenTickets"].clone(), v["KnowledgeGitPush"].clone()),
        (true.into(), true.into()),
        "без «Сохранить» файл прежний"
    );
}

/// Заход автовыгрузки идёт, когда включено хоть что-то из трёх; открытые одни (закрытые выключены) — заход начат и OPEN.md в базе.
fn the_tick_starts_for_the_open_part_alone(jobs: &Jobs) {
    let e = Env::open("tick-open", r#""KnowledgeOpenTickets": true, "KnowledgeGitPush": false"#);
    assert!(e.app.auto_export_now(), "закрытые выключены, открытые включены — заход начат");
    let md = e.dir.join("knowledge").join("OPEN.md");
    wait_for(jobs, "заход записал OPEN.md в базу", Duration::from_secs(10), || md.exists());
}

fn the_tick_does_nothing_when_all_three_are_off() {
    let e = Env::open("tick-off", r#""KnowledgeOpenTickets": false, "KnowledgeGitPush": false"#);
    assert!(!e.app.auto_export_now(), "закрытые, открытые и отправка выключены — заход не начат");
}

#[test]
fn the_knowledge_switches_in_the_settings_window() {
    let (_windows, jobs) = install();
    let mut failed: Vec<String> = Vec::new();
    let mut section = |name: &str, run: &dyn Fn()| {
        if let Err(e) = catch_unwind(AssertUnwindSafe(run)) {
            let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failed.push(format!("--- {name}\n{text}"));
        }
    };
    section("полей в файле нет — оба включены", &missing_fields_open_as_on);
    section("сохранённые значения в окне", &saved_values_are_shown);
    section("«Сохранить» пишет оба поля", &saving_writes_both_fields);
    section("«Отмена» не пишет", &cancel_keeps_the_file);
    section("заход по тику: открытые одни", &|| the_tick_starts_for_the_open_part_alone(&jobs));
    section("заход по тику: всё выключено", &the_tick_does_nothing_when_all_three_are_off);
    assert!(failed.is_empty(), "не прошли разделы:\n{}", failed.join("\n"));
}
