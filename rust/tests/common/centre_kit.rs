//! Окно «База знаний» (1.5.0) для проверок `centre_*.rs`: доска со своими карточками над поддельным сервером `finder_world.rs`,
//! чтение окна, репозиторий базы с «GitHub» и придержанный push. Подключается `#[path = "common/centre_kit.rs"] mod kit;` рядом с
//! `mod common;`, `mod look;` и `mod world;`.

#![allow(dead_code)]

use crate::common::window::Jobs;
use crate::look::{self, Role};
use crate::world::{Env, Opts, Row, card_key, row};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;
use ticketboard::settings::{Settings, read_settings};

/// Карточка доски с номером `n` (название — как тема заявки на сервере, заход его не переименует).
pub fn card(n: i32, status: &str) -> Value {
    json!({"Id": card_key(n), "Title": format!("Заявка {n}"), "Status": status, "IntraserviceId": n})
}

pub struct Setup {
    pub cards: Vec<Value>,
    /// Поверх: открытые пишутся, закрытые и отправка выключены, автообновление 15 минут.
    pub settings: Value,
    pub owner: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { cards: vec![card(901, "InProgress")], settings: json!({}), owner: true }
    }
}

fn client(url: &str, login: &str) -> Client {
    Client::new(url, login, "p", Duration::from_secs(20))
}

/// Программа с этими карточками и настройками, доска на экране 1280×720. Список заявок сервера пуст: автообновление
/// только перечитывает карточки доски.
#[track_caller]
pub fn boot(name: &str, jobs: &Jobs, s: Setup) -> Env {
    // лимит 0 из finder_world форма настроек не принимает
    let mut settings = json!({"KnowledgeOpenTickets": true, "WipLimit": 5});
    for (k, v) in s.settings.as_object().expect("settings — объект") {
        settings[k] = v.clone();
    }
    let mut e = Env::new(name, jobs, Opts { rows: Vec::new(), owner: s.owner, settings, ..Opts::default() });
    let _ = e.app.finder.hide();
    for c in &s.cards {
        if let Some(n) = c["IntraserviceId"].as_i64() {
            e.world.cards.lock().unwrap().push(row(n as i32));
        }
    }
    fs::write(e.dir.join("tickets.json"), Value::from(s.cards).to_string()).unwrap();
    reopen(&mut e, s.owner);
    e
}

/// Открыть программу заново над той же папкой (настройки и доска — с диска).
#[track_caller]
pub fn reopen(e: &mut Env, owner: bool) {
    e.app = App::open(&e.dir, owner).unwrap();
    // не настоящий буфер: на Windows в нём бывает картинка соседней проверки или человека
    e.app.use_pasted(|| ticketboard::clipboard::Pasted::Text);
    let url = e.url.clone();
    e.app.use_client_maker(move |s: &Settings| (!s.base_url.trim().is_empty()).then(|| client(&url, &s.login)));
    let text = fs::read_to_string(e.dir.join("settings.json")).unwrap_or_default();
    let no_api = serde_json::from_str::<Value>(&text).is_ok_and(|v| v["IntraserviceBaseUrl"] == "");
    e.app.use_client((!no_api).then(|| client(&e.url, "me")));
    e.app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });
    // свой буфер обмена: в Windows запрос агенту лёг бы в настоящий, и быстрое добавление чужой проверки взяло бы из него ссылку
    let clip = e.clip.clone();
    e.app.use_clipboard(move |text| {
        clip.borrow_mut().push(text.to_string());
        true
    });
    let seq = e.seq.clone();
    e.app.use_clipboard_sequence(move || seq.get());
    e.app.use_preview_delay(Duration::ZERO);
    e.app.use_palette_pause(Duration::ZERO);
    e.app.window.show().unwrap();
    size(e.app.window.window(), 1280, 720);
}

pub fn size(window: &slint::Window, width: u32, height: u32) {
    window.set_size(PhysicalSize::new(width, height));
    slint::platform::update_timers_and_animations();
}

/// Настройки, как их сохраняет окно «Настройки»: изменить, записать, применить.
pub fn apply(e: &Env, change: impl FnOnce(&mut Settings)) {
    let mut s = read_settings(&e.dir).0;
    change(&mut s);
    s.clone().save(&e.dir).unwrap();
    e.app.apply_settings(s);
}

// ---------- окно ----------

pub fn visible(e: &Env) -> bool {
    e.app.centre.window().is_visible()
}

/// `show_centre` — и окно на экране.
#[track_caller]
pub fn open(e: &Env) {
    e.app.show_centre();
    assert!(visible(e), "show_centre открывает окно «База знаний»");
    size(e.app.centre.window(), 1120, 700);
}

/// Открыть и дождаться, пока папка и git прочитаны.
#[track_caller]
pub fn opened(e: &Env) {
    open(e);
    loaded(e);
}

#[track_caller]
pub fn loaded(e: &Env) {
    e.wait("папка и git прочитаны: в плитках не «…»", || {
        let t = tiles(e);
        t.len() == 4 && t[0].0 != "…" && t[2].0 != "…"
    });
}

/// Плитки: значение, пояснение, его тон, мелкая строка, её тон.
pub fn tiles(e: &Env) -> Vec<(String, String, i32, String, i32)> {
    e.app.centre.get_tiles().iter().map(|t| (t.value.into(), t.note.into(), t.note_tone, t.detail.into(), t.detail_tone)).collect()
}

/// Крупное в плитке `n`; плиток ещё нет — пусто.
pub fn value(e: &Env, n: usize) -> String {
    tiles(e).get(n).map(|t| t.0.clone()).unwrap_or_default()
}

pub fn rows(e: &Env) -> Vec<ticketboard::OpenRowData> {
    e.app.centre.get_rows().iter().collect()
}

pub fn ids(e: &Env) -> Vec<i32> {
    rows(e).iter().map(|r| r.id).collect()
}

/// Журнал, свежие первыми: текст и тон.
pub fn journal(e: &Env) -> Vec<(String, i32)> {
    e.app.centre.get_journal().iter().map(|j| (j.text.into(), j.tone)).collect()
}

pub fn said(e: &Env) -> Vec<String> {
    journal(e).into_iter().map(|j| j.0).collect()
}

/// Строка таблицы на экране: «номер тема».
pub fn row_name(r: &ticketboard::OpenRowData) -> String {
    format!("{} {}", r.number, r.title)
}

#[track_caller]
pub fn click(e: &Env, name: &str) {
    look::click(e.app.centre.window(), &e.app.centre, name, Role::Button);
}

#[track_caller]
pub fn tick_box(e: &Env, name: &str) {
    look::click(e.app.centre.window(), &e.app.centre, name, Role::Checkbox);
}

#[track_caller]
pub fn ticked(e: &Env, name: &str) -> bool {
    look::one(&e.app.centre, name, Role::Checkbox).accessible_checked().unwrap_or(false)
}

#[track_caller]
pub fn enabled(e: &Env, name: &str, role: Role) -> bool {
    look::one(&e.app.centre, name, role).accessible_enabled().unwrap_or(true)
}

pub fn press(e: &Env, text: impl Into<slint::SharedString>) {
    look::key(e.app.centre.window(), text, false);
}

/// Заход не начинался — ни автообновление, ни выгрузка (начало захода видно сразу, без ожиданий).
#[track_caller]
pub fn no_pass(e: &Env, what: &str) {
    assert!(!e.app.auto_sync_running() && !e.app.auto_export_running(), "{what}: заход не начинается");
}

/// Конец захода: ни автообновления, ни выгрузки, что они прислали — разобрано, и окно не занято.
#[track_caller]
pub fn pass_over(e: &Env) {
    // второй раз — чтобы разобрать итог: поток отдаёт его и тут же снимает «занято», и первое ожидание могло кончиться между ними
    for _ in 0..2 {
        e.wait("конец захода: окно не занято", || {
            !e.app.auto_sync_running() && !e.app.auto_export_running() && !e.app.centre.get_busy()
        });
    }
}

/// Выполнять ответы потоков до условия, не падая: true — дождались.
pub fn settle(jobs: &Jobs, limit: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + limit;
    loop {
        let pending = std::mem::take(&mut *jobs.lock().unwrap());
        for job in pending {
            job();
        }
        if done() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
    }
}

// ---------- папка базы ----------

/// Файл заявки в папке базы (для счёта плитки «В базе»).
pub fn put_ticket(base: &Path, id: i32) {
    let month = base.join("tickets").join("2026-12");
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join(format!("{id} — Заявка {id}.md")), "---\nsource: intraservice\n---\n").unwrap();
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git запускается");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Папка базы — корень репозитория с «GitHub» (голый репозиторий рядом) и начальным коммитом.
pub struct Rig {
    pub remote: PathBuf,
    pub work: PathBuf,
}

impl Rig {
    pub fn new(e: &Env) -> Rig {
        git(&e.dir, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&e.dir, &["clone", "-q", "remote.git", &e.base.display().to_string()]);
        let work = e.base.clone();
        for (k, v) in [("user.name", "Тест"), ("user.email", "test@example.invalid"), ("http.proxy", ""), ("core.autocrlf", "false")] {
            git(&work, &["config", k, v]);
        }
        git(&work, &["checkout", "-q", "-B", "main"]);
        fs::write(work.join("seed.md"), "одна\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-q", "-m", "init"]);
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        Rig { remote: e.dir.join("remote.git"), work }
    }

    /// Есть что отправить.
    pub fn change(&self, text: &str) {
        fs::write(self.work.join("seed.md"), format!("{text}\n")).unwrap();
    }

    pub fn remote_seed(&self) -> String {
        git(&self.remote, &["show", "main:seed.md"])
    }

    pub fn break_origin(&self) {
        git(&self.work, &["remote", "set-url", "origin", self.remote.with_extension("нет").to_str().unwrap()]);
    }

    pub fn fix_origin(&self) {
        git(&self.work, &["remote", "set-url", "origin", self.remote.to_str().unwrap()]);
    }
}

/// `pre-push`, что ждёт файла (сам сдаётся через 20 с): push идёт, пока проверка не отпустит.
#[cfg(unix)]
pub struct Hold {
    arrived: PathBuf,
    release: PathBuf,
}

#[cfg(unix)]
impl Hold {
    pub fn new(e: &Env, rig: &Rig) -> Hold {
        use std::os::unix::fs::PermissionsExt;
        let (arrived, release) = (e.dir.join("hook-arrived"), e.dir.join("hook-release"));
        let hook = rig.work.join(".git").join("hooks").join("pre-push");
        fs::create_dir_all(hook.parent().unwrap()).unwrap();
        fs::write(
            &hook,
            format!(
                "#!/bin/sh\necho x >> '{}'\nn=0\nwhile [ ! -f '{}' ] && [ $n -lt 400 ]; do sleep 0.05; n=$((n+1)); done\n",
                arrived.display(),
                release.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        Hold { arrived, release }
    }

    /// Сколько раз push дошёл до «GitHub».
    pub fn pushes(&self) -> usize {
        fs::read_to_string(&self.arrived).map_or(0, |t| t.lines().count())
    }

    #[track_caller]
    pub fn reached(&self, e: &Env) {
        e.wait("push дошёл до крючка pre-push", || self.pushes() > 0);
    }

    pub fn release(&self) {
        let _ = fs::write(&self.release, "");
    }
}

#[cfg(unix)]
impl Drop for Hold {
    fn drop(&mut self) {
        self.release();
    }
}

/// Строка сервера: заявка закрыта вчера (её возьмёт выгрузка «Мои закрытые»).
pub fn closed_row(id: i32) -> Row {
    let yesterday = ticketboard::clock::now() - chrono::Duration::days(1);
    Row { status: 28, changed: yesterday.to_rfc3339_opts(chrono::SecondsFormat::Secs, false), ..row(id) }
}
