//! Автовыгрузка между заходами (карточка 4.5-3): состояние `AutoExport`, файл отметки `autoexport-rs.json`, строка итога для
//! подсказки трея, строки `errors.log`, подсказка трея и её связка с окном — без таймера (его 15 с и период — `FIRST_PASS`,
//! `next_pass_in`; сам таймер Slint на Linux без экрана не проверить, окно вызывает заход через `App::auto_export_now`).
//! Сценарии — из `TicketBoard.SelfCheck/AutoExportCheck.cs` (1, 3, 7а, 7ж, 10, 10б–10ж, 12 в том виде, что остаётся от неё при
//! «настройки читаются при запуске», 13) и `MirrorCheck.cs` (2, 6, 9, 10, 11): тексты итога и лога — слово в слово из
//! `MainViewModel.AutoExport.cs`. Сам заход (`run_pass`) и правила (`closed`) — `autoexport_pass.rs`, `autoexport_rules.rs`.
//! Заход — против поддельного сервера на loopback (он — копия сервера `autoexport_pass.rs` + «кто я», справочник статусов, задержка
//! карточки); часы — `now`, который проверка передаёт заходу (время в итоге — по его поясу).
//!
//! Окно: одна проверка на файл с окном (платформа Slint ставится один раз на процесс), остальные окон не создают.

mod common;

use chrono::{Duration as Span, TimeZone};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::autoexport::{
    AutoExport, FIRST_PASS, MARK_FILE, Part, SavedMark, Written, account_key, next_pass_in, read_mark, same_folder,
};
use ticketboard::export::closed::ExportReach;
use ticketboard::export::run::{Options, Turn, export_rows};
use ticketboard::export::{AttachmentScope, Context};
use ticketboard::intraservice::{Client, Date, Found, User};
use ticketboard::rules::ClosedNames;
use ticketboard::settings::{Settings, read_settings};

// ---------- время и номера ----------

const ME_ID: i32 = 7;
const ME: &str = "Я Сам";
const OTHER_ID: i32 = 60;
const REQUESTER: &str = "Петрова А.";
const REQUESTER_ID: i32 = 50;
const WORKING: i32 = 32;
const FINAL: i32 = 30;

/// Даты проверок — в поясе ПК: запрос захода идёт по часам ПК (C# `mark.Since.LocalDateTime`), и так часы дат и запроса
/// совпадают, где бы ни шла проверка.
fn at(y: i32, m: u32, d: u32, h: u32, mi: u32, s: u32) -> Date {
    chrono::Local.with_ymd_and_hms(y, m, d, h, mi, s).single().unwrap().fixed_offset()
}

/// «Сейчас» заходов: начальная отметка — неделя назад, 19.11.2026 12:00.
fn now() -> Date {
    at(2026, 11, 26, 12, 0, 0)
}

/// От него — изменения заявок (после начальной отметки), 25.11.2026 10:00:00.
fn t0() -> Date {
    at(2026, 11, 25, 10, 0, 0)
}

fn min(n: i64) -> Span {
    Span::minutes(n)
}

fn sec(n: i64) -> Span {
    Span::seconds(n)
}

// ---------- заявки на сервере ----------

#[derive(Clone)]
struct Ev {
    at: Date,
    editor: &'static str,
    editor_id: i32,
    status: Option<i32>,
    comment: Option<&'static str>,
}

#[derive(Clone)]
struct F {
    id: i32,
    name: &'static str,
    bytes: Vec<u8>,
    missing: bool,
}

#[derive(Clone)]
struct T {
    id: i32,
    status: i32,
    created: Date,
    changed: Date,
    executors: &'static str,
    executor_ids: Vec<i32>,
    creator: &'static str,
    creator_id: i32,
    observers: &'static str,
    observer_ids: Vec<i32>,
    /// Строка без номеров инициатора, исполнителей и наблюдателей — одни имена.
    no_ids: bool,
    events: Vec<Ev>,
    files: Vec<F>,
    /// Карточка отвечает этим кодом (0 — как обычно).
    card_fails: u16,
    /// История отвечает этим кодом (0 — как обычно).
    life_fails: u16,
    /// История без конца: по одной записи на страницу, страниц тысяча.
    long_history: bool,
}

impl T {
    /// Закрытая, я — исполнитель.
    fn mine(id: i32) -> T {
        T {
            id,
            status: FINAL,
            created: at(2026, 11, 10, 9, 0, 0),
            changed: t0(),
            executors: ME,
            executor_ids: vec![ME_ID],
            creator: REQUESTER,
            creator_id: REQUESTER_ID,
            observers: "",
            observer_ids: Vec::new(),
            no_ids: false,
            events: Vec::new(),
            files: Vec::new(),
            card_fails: 0,
            life_fails: 0,
            long_history: false,
        }
    }

    /// Закрытая, исполнитель — другой.
    fn foreign(id: i32) -> T {
        T { executors: "Иванов И.", executor_ids: vec![OTHER_ID], ..T::mine(id) }
    }

    fn at(mut self, changed: Date) -> T {
        self.changed = changed;
        self
    }

    fn status(mut self, status: i32) -> T {
        self.status = status;
        self
    }

    fn name(&self) -> String {
        format!("Заявка {}", self.id)
    }

    /// Строка списка — как её разбирает клиент.
    fn found(&self) -> Found {
        Found {
            id: self.id,
            name: self.name(),
            status: status_name(self.status).into(),
            created: Some(self.created),
            changed: Some(self.changed),
            ..Found::default()
        }
    }
}

fn status_name(id: i32) -> &'static str {
    match id {
        31 => "Открыта",
        32 => "В работе",
        29 => "Выполнена",
        30 => "Закрыта",
        34 => "Отменена",
        _ => "Иной",
    }
}

const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":32,"Name":"В работе"},{"Id":29,"Name":"Выполнена","IsFixed":true},{"Id":30,"Name":"Закрыта","IsFinal":true},{"Id":34,"Name":"Отменена"}]"#;

/// Что сервер делает со списком не так, как надо, — как поля `BoardServer` у C#.
#[derive(Clone, Default)]
struct Switches {
    /// Список отвечает этим кодом.
    fail_list: u16,
    /// В строках списка нет `Changed`.
    no_changed: bool,
    /// Порядок «Changed asc» не соблюдён: свежие сверху.
    ignore_sort: bool,
    /// `ChangedMoreThan` не применён.
    ignore_changed: bool,
    /// Сервер сам режет страницу до стольких строк (0 — нет).
    page_cap: usize,
    /// В ответе нет Paginator.
    no_paginator: bool,
    /// Сервер читает дату на столько минут раньше (другой пояс у его пользователя).
    skew_minutes: i64,
    /// Равные изменения идут по убыванию номеров.
    ties_descending: bool,
    /// Эту строку сервер повторил подряд (0 — нет).
    repeat_row: i32,
    /// Список отвечает не раньше чем через столько.
    list_delay: Duration,
    /// Карточка этой заявки ждёт, пока `release` (0 — нет).
    hold_card: i32,
    /// «Кто я» отвечает этим кодом (0 — как обычно).
    user_fails: u16,
    /// Справочник статусов вместо обычного (None — обычный).
    statuses: Option<&'static str>,
    /// Любая карточка отвечает не раньше чем через столько.
    card_delay: Duration,
}

struct State {
    tickets: BTreeMap<i32, T>,
    log: Vec<String>,
    sw: Switches,
}

struct Shared {
    state: Mutex<State>,
    released: AtomicBool,
}

struct Fake {
    shared: Arc<Shared>,
    url: String,
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn param(path: &str, key: &str) -> Option<String> {
    path.split_once('?')?.1.split('&').find_map(|kv| kv.strip_prefix(&format!("{key}=")).map(decode))
}

impl Shared {
    fn reply(&self, path: &str) -> (u16, String, Vec<u8>) {
        let json = |code: u16, body: String| (code, "application/json; charset=utf-8".to_string(), body.into_bytes());
        let (sw, delay) = {
            let st = self.state.lock().unwrap();
            (st.sw.clone(), st.sw.list_delay)
        };
        if path.starts_with("/api/user?") {
            if sw.user_fails != 0 {
                return json(sw.user_fails, String::new());
            }
            return json(200, format!(r#"{{"Id":{ME_ID},"Name":"{ME}"}}"#));
        }
        if path.starts_with("/api/taskstatus") {
            return json(200, sw.statuses.unwrap_or(STATUSES).to_string());
        }
        if let Some(rest) = path.strip_prefix("/api/taskfile/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            let st = self.state.lock().unwrap();
            let file = st.tickets.values().flat_map(|t| t.files.iter()).find(|f| f.id == id);
            return match file {
                Some(f) if !f.missing => (200, "application/octet-stream".into(), f.bytes.clone()),
                _ => json(404, r#"{"Message":"not found"}"#.into()),
            };
        }
        if path.starts_with("/api/tasklifetime?") {
            let id: i32 = param(path, "taskid").and_then(|v| v.parse().ok()).unwrap_or(0);
            let page: usize = param(path, "page").and_then(|v| v.parse().ok()).unwrap_or(1);
            let st = self.state.lock().unwrap();
            let Some(t) = st.tickets.get(&id) else { return json(404, r#"{"Message":"not found"}"#.into()) };
            if t.life_fails != 0 {
                return json(t.life_fails, String::new());
            }
            return json(200, life_json(t, page));
        }
        if let Some(rest) = path.strip_prefix("/api/task/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            thread::sleep(sw.card_delay);
            if sw.hold_card == id {
                let deadline = Instant::now() + Duration::from_secs(20);
                while !self.released.load(SeqCst) && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            let st = self.state.lock().unwrap();
            let Some(t) = st.tickets.get(&id) else { return json(404, r#"{"Message":"not found"}"#.into()) };
            if t.card_fails != 0 {
                return json(t.card_fails, String::new());
            }
            return json(200, card_json(t));
        }
        if path.starts_with("/api/task?") {
            thread::sleep(delay);
            if sw.fail_list != 0 {
                return json(sw.fail_list, String::new());
            }
            let st = self.state.lock().unwrap();
            return json(200, list_json(&st, path, &sw));
        }
        json(404, r#"{"Message":"not found"}"#.into())
    }
}

fn card_json(t: &T) -> String {
    let mut task = serde_json::json!({
        "Id": t.id, "Name": t.name(), "StatusName": status_name(t.status), "StatusId": t.status, "Creator": t.creator,
        "Created": t.created.to_rfc3339(), "Changed": t.changed.to_rfc3339(), "Executors": t.executors,
    });
    if !t.files.is_empty() {
        let ids: Vec<String> = t.files.iter().map(|f| f.id.to_string()).collect();
        let names: Vec<&str> = t.files.iter().map(|f| f.name).collect();
        task["FileIds"] = ids.join(",").into();
        task["FileNames"] = names.join("||").into();
    }
    serde_json::json!({ "Task": task }).to_string()
}

fn life_json(t: &T, page: usize) -> String {
    let statuses: serde_json::Value = serde_json::from_str(STATUSES).unwrap();
    if t.long_history {
        let when = t0() - min(page as i64);
        let event =
            serde_json::json!({ "Date": when.to_rfc3339(), "Editor": "Петров П.", "EditorId": 61, "Comments": format!("запись {page}") });
        return serde_json::json!({ "TaskLifetimes": [event], "Statuses": statuses,
            "Paginator": { "Count": 1, "Page": page, "PageCount": 1000 } })
        .to_string();
    }
    let mut all = t.events.clone();
    all.sort_by_key(|e| std::cmp::Reverse(e.at)); // свежие сверху
    let pages = all.len().div_ceil(50).max(1);
    let events: Vec<serde_json::Value> = all
        .iter()
        .skip((page - 1) * 50)
        .take(50)
        .map(|e| {
            let mut v = serde_json::json!({ "Date": e.at.to_rfc3339(), "Editor": e.editor, "EditorId": e.editor_id });
            if let Some(s) = e.status {
                v["StatusId"] = s.into();
            }
            if let Some(c) = e.comment {
                v["Comments"] = c.into();
            }
            v
        })
        .collect();
    serde_json::json!({ "TaskLifetimes": events, "Statuses": statuses,
        "Paginator": { "Count": events.len(), "Page": page, "PageCount": pages } })
    .to_string()
}

fn list_json(st: &State, path: &str, sw: &Switches) -> String {
    let statuses: Option<Vec<i32>> = param(path, "StatusIds").map(|v| v.split(',').filter_map(|s| s.parse().ok()).collect());
    let since = param(path, "ChangedMoreThan")
        .and_then(|v| chrono::NaiveDateTime::parse_from_str(&v, "%Y-%m-%d %H:%M").ok())
        .map(|d| d - Span::minutes(sw.skew_minutes));
    let mut rows: Vec<&T> = st
        .tickets
        .values()
        .filter(|t| statuses.as_ref().is_none_or(|s| s.contains(&t.status)))
        .filter(|t| sw.ignore_changed || since.is_none_or(|s| t.changed.naive_local() >= s))
        .collect();
    rows.sort_by_key(|t| (t.changed, if sw.ties_descending { -t.id } else { t.id }));
    if sw.ignore_sort {
        rows.reverse();
    }
    let total = rows.len();
    let size: usize = param(path, "pagesize").and_then(|v| v.parse().ok()).unwrap_or(25);
    let cap = if sw.page_cap > 0 { size.min(sw.page_cap) } else { size };
    let mut page: Vec<&T> = rows.into_iter().take(cap).collect();
    if let Some(i) = page.iter().position(|t| t.id == sw.repeat_row) {
        page.insert(i, page[i]);
    }
    let tasks: Vec<serde_json::Value> = page
        .iter()
        .map(|t| {
            let mut v = serde_json::json!({
                "Id": t.id, "Name": t.name(), "StatusId": t.status, "Created": t.created.to_rfc3339(), "Creator": t.creator,
                "Executors": t.executors, "Description": "",
            });
            if !sw.no_changed {
                v["Changed"] = t.changed.to_rfc3339().into();
            }
            if !t.observers.is_empty() {
                v["Observers"] = t.observers.into();
            }
            if !t.no_ids {
                v["CreatorId"] = t.creator_id.into();
                v["ExecutorIds"] = t.executor_ids.clone().into();
                if !t.observer_ids.is_empty() {
                    v["ObserverIds"] = t.observer_ids.clone().into();
                }
            }
            v
        })
        .collect();
    let mut body = serde_json::json!({ "Tasks": tasks, "Statuses": serde_json::from_str::<serde_json::Value>(STATUSES).unwrap() });
    if !sw.no_paginator {
        body["Paginator"] = serde_json::json!({
            "Count": total, "Page": 1, "PageCount": total.div_ceil(size.max(1)).max(1), "HasNextPage": total > page.len(),
        });
    }
    body.to_string()
}

fn serve_one(mut stream: TcpStream, shared: &Shared) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or("").to_string();
    shared.state.lock().unwrap().log.push(path.clone());
    let (code, content_type, body) = shared.reply(&path);
    let reason = match code {
        200 => "OK",
        404 => "Not Found",
        _ => "Error",
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(&body);
}

impl Fake {
    fn new(tickets: Vec<T>) -> Fake {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                tickets: tickets.into_iter().map(|t| (t.id, t)).collect(),
                log: Vec::new(),
                sw: Switches::default(),
            }),
            released: AtomicBool::new(false),
        });
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let inner = shared.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let shared = inner.clone();
                thread::spawn(move || serve_one(stream, &shared));
            }
        });
        Fake { shared, url }
    }

    fn client(&self) -> Client {
        Client::new(&self.url, "u", "p", Duration::from_secs(10))
    }

    fn edit(&self, id: i32, change: impl FnOnce(&mut T)) {
        change(self.shared.state.lock().unwrap().tickets.get_mut(&id).unwrap());
    }

    fn put(&self, t: T) {
        self.shared.state.lock().unwrap().tickets.insert(t.id, t);
    }

    fn switch(&self, change: impl FnOnce(&mut Switches)) {
        change(&mut self.shared.state.lock().unwrap().sw);
    }

    fn found(&self, id: i32) -> Found {
        self.shared.state.lock().unwrap().tickets[&id].found()
    }

    fn paths(&self) -> Vec<String> {
        self.shared.state.lock().unwrap().log.clone()
    }

    fn count(&self, prefix: &str) -> usize {
        self.paths().iter().filter(|p| p.starts_with(prefix)).count()
    }

    fn lists(&self) -> Vec<String> {
        self.paths().into_iter().filter(|p| p.starts_with("/api/task?")).collect()
    }

    fn cards(&self, id: i32) -> usize {
        self.count(&format!("/api/task/{id}?"))
    }

    /// Всего запросов карточек, историй и файлов — то, что тратит заход.
    fn spent(&self) -> (usize, usize, usize) {
        (self.count("/api/task/"), self.count("/api/tasklifetime"), self.count("/api/taskfile/"))
    }

    /// Отпустить удержанную карточку; в журнале — метка, раньше которой её никто не получит.
    fn release(&self) {
        self.shared.state.lock().unwrap().log.push("#release".into());
        self.shared.released.store(true, SeqCst);
    }
}

// ---------- запуск ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-autoapp-{tag}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fast() -> Options {
    Options { retry_delays: vec![Duration::ZERO; 3], vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() }
}

fn wait_until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "не дождались: {what}");
        thread::sleep(Duration::from_millis(1));
    }
}

// доски в этих проверках пустые, лимит 0: голова подсказки C# — «входящих нет», без строки перегруза
const HEAD: &str = "Заявки — входящих нет";
const MARK_KEPT: &str = "2026-11-25 10:00";
const WEEK_BACK: &str = "2026-11-19 12:00";

/// Папка данных (рядом с «exe»), поддельный сервер и настройки: автовыгрузка включена, автообновление 5 минут, охват «мои».
struct Env {
    fake: Fake,
    data: Tmp,
    settings: Settings,
}

impl Env {
    fn new(tag: &str, tickets: Vec<T>) -> Env {
        let fake = Fake::new(tickets);
        let settings = Settings {
            base_url: fake.url.clone(),
            login: "me".into(),
            auto_export_closed: true,
            auto_sync_minutes: 5,
            ..Settings::default()
        };
        Env { fake, data: Tmp::new(tag), settings }
    }

    /// Автовыгрузка доски, что пишется: журнал — в папке данных.
    /// Как запуск: отметку программа берёт из `settings.json`, что лежит в папке (прошлый заход, C# или `put`), остальные
    /// настройки — те, что у проверки.
    fn export(&self) -> AutoExport {
        let mut settings = self.settings.clone();
        if self.data.join("settings.json").exists() {
            let disk = read_settings(self.data.path()).0;
            settings.auto_export_since = disk.auto_export_since;
            settings.auto_export_seen = disk.auto_export_seen;
            settings.auto_export_dir = disk.auto_export_dir;
            settings.auto_export_mark_reach = disk.auto_export_mark_reach;
        }
        AutoExport::new(&settings, self.data.path(), Some(self.data.path().to_path_buf()))
    }

    /// Отметка, что стояла до запуска: записана в `settings.json` вместе с остальными настройками проверки.
    fn put(&self, mark: &Mark) {
        let mut settings = self.settings.clone();
        put_mark(&mut settings, mark);
        settings.save(self.data.path()).unwrap();
    }

    fn pass(&self, ax: &mut AutoExport, at: Date) -> Option<String> {
        let line = ax.pass(&self.fake.client(), at, &AtomicBool::new(false), &fast());
        flush(ax, &self.settings, self.data.path());
        line
    }

    /// Заход, что обязан дойти до итога.
    fn line(&self, ax: &mut AutoExport, at: Date) -> String {
        self.pass(ax, at).expect("заход пропущен, а должен был идти")
    }

    /// Строки `errors.log`: без метки времени.
    fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.data.join("errors.log")).unwrap_or_default();
        text.split("\n\n").filter(|b| !b.trim().is_empty()).map(|b| b.split_once("] ").map_or(b, |(_, t)| t).to_string()).collect()
    }

    /// Отметка в `settings.json` (поля C# `AutoExportSince`, `AutoExportSeen`, `AutoExportDir`, `AutoExportMarkReach`).
    fn mark(&self) -> Option<Mark> {
        mark_in(self.data.path())
    }

    /// Файл заявки в базе знаний (по умолчанию — `knowledge` рядом с данными).
    fn file(&self, id: i32) -> Option<PathBuf> {
        self.file_in(&self.data.join("knowledge"), id)
    }

    fn file_in(&self, root: &Path, id: i32) -> Option<PathBuf> {
        let tickets = root.join("tickets");
        for month in fs::read_dir(&tickets).ok()?.flatten() {
            for entry in fs::read_dir(month.path()).ok()?.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".md") && (name.starts_with(&format!("{id} — ")) || name == format!("{id}.md")) {
                    return Some(entry.path());
                }
            }
        }
        None
    }

    /// С какой минуты просил список последний заход.
    fn since(&self) -> String {
        let last = self.fake.lists().pop().expect("заход не просил список");
        param(&last, "ChangedMoreThan").unwrap_or_default()
    }

    fn requests(&self) -> usize {
        self.fake.paths().len()
    }
}

/// То, что делает окно после захода: отметка, что заход отдал (`take_unsent`), — в настройки и на диск (`settings.json`).
fn flush(ax: &mut AutoExport, base: &Settings, dir: &Path) {
    if let Some(mark) = ax.take_unsent() {
        let mut settings = if dir.join("settings.json").exists() { read_settings(dir).0 } else { base.clone() };
        mark.put_into(&mut settings);
        settings.save(dir).unwrap();
    }
}

/// Отметка автовыгрузки, как её хранит C# в `settings.json`: время, номера минуты, папка как в настройках, охват (null — «мои»).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mark {
    folder: String,
    reach: ExportReach,
    since: Date,
    seen: Vec<i32>,
}

/// Отметка из `settings.json` в папке; нет `AutoExportSince` — отметки нет.
fn mark_in(dir: &Path) -> Option<Mark> {
    let s = read_settings(dir).0;
    Some(Mark {
        folder: s.auto_export_dir.unwrap_or_default(),
        reach: s.auto_export_mark_reach.unwrap_or(ExportReach::Mine),
        since: s.auto_export_since?,
        seen: s.auto_export_seen.unwrap_or_default(),
    })
}

/// Поставить отметку в настройки (как будто её записал C# или прошлый заход).
fn put_mark(settings: &mut Settings, mark: &Mark) {
    settings.auto_export_since = Some(mark.since);
    settings.auto_export_seen = Some(mark.seen.clone());
    settings.auto_export_dir = Some(mark.folder.clone());
    settings.auto_export_mark_reach = Some(mark.reach);
}

/// Отметка на диске, как её пишет заход в папку по умолчанию.
fn saved(_env: &Env, since: Date, seen: &[i32]) -> Mark {
    Mark { folder: String::new(), reach: ExportReach::Mine, since, seen: seen.to_vec() }
}

/// Итог без «за N с»: сколько длился заход — у каждой машины своё (его вес — `tray_line_says_how_long_a_slow_pass_took`).
fn plain(line: &str) -> String {
    match line.split_once(" за ") {
        Some((before, after)) => format!("{before}{}", after.split_once(" с").map_or("", |(_, rest)| rest)),
        None => line.to_string(),
    }
}

/// Сервер, которого нет: заход не доходит ни до одного запроса.
fn dead() -> Client {
    Client::new("http://127.0.0.1:1/", "me", "p", Duration::from_secs(5))
}

fn failed_line(hhmm: &str) -> String {
    format!("база знаний: не удалось ({hhmm}) — подробности в errors.log")
}

const NOT_DONE_YET: &str = "Автовыгрузка: ";

// =====================================================================================================================
// Свободные функции: период, подсказка трея, учётная запись, папка
// =====================================================================================================================

#[test]
fn the_first_pass_is_fifteen_seconds_after_start_and_then_every_period_but_not_faster_than_a_minute() {
    // C# `ApplyAutoSync` (15 с) и таймер: `Math.Max(1, AutoSyncMinutes)` минут
    assert_eq!(FIRST_PASS, Duration::from_secs(15));
    assert_eq!(next_pass_in(5), Duration::from_secs(5 * 60));
    assert_eq!(next_pass_in(1), Duration::from_secs(60));
    assert_eq!(next_pass_in(90), Duration::from_secs(90 * 60));
    assert_eq!(next_pass_in(0), Duration::from_secs(60), "ноль — не «без периода», а не чаще минуты");
    assert_eq!(next_pass_in(-3), Duration::from_secs(60), "отрицательный — как ноль");
}

// сама подсказка и её обрезка до 127 единиц — `tests/tray.rs` (`tray::tip`)

#[test]
fn the_account_key_is_the_address_without_slashes_and_the_login_in_lower_case() {
    // C# `AccountKey`: `$"{url.Trim().TrimEnd('/')}|{login.Trim()}".ToLowerInvariant()`
    let key = |url: &str, login: &str| account_key(&Settings { base_url: url.into(), login: login.into(), ..Settings::default() });
    assert_eq!(key("https://Hd.Example.RU/", "Ivanov"), "https://hd.example.ru|ivanov");
    assert_eq!(
        key("  https://hd.example.ru///  ", "  Иванов И.  "),
        "https://hd.example.ru|иванов и.",
        "пробелы, все косые на конце, кириллица"
    );
    assert_eq!(key("https://hd", "me"), key("https://HD/", "ME"), "регистр и косая — та же запись");
    assert_ne!(key("https://hd", "me"), key("https://hd", "other"), "другой логин — другая");
    assert_ne!(key("https://hd", "me"), key("https://hd2", "me"), "другой адрес — другая");
    assert_eq!(key("", ""), "|");
}

#[test]
fn the_same_folder_is_compared_by_full_path_without_case_and_trailing_separator() {
    // C# `AppSettings.SameFolder`: пусто — «knowledge» рядом с данными; полный путь, без учёта регистра, без косой на конце
    let data = Path::new("/data/app");
    let same = |a: &str, b: &str| same_folder(a, b, data);
    assert!(same("", ""));
    assert!(same("", "/data/app/knowledge"), "пусто — knowledge рядом с данными");
    assert!(same("   ", "/data/app/knowledge/"), "пробелы — тоже пусто; косая на конце не в счёт");
    assert!(same("/DATA/App/Knowledge", ""), "регистр не в счёт");
    assert!(same(" /x/y ", "/x/y"), "пробелы вокруг пути срезаются");
    assert!(same("/x/y/", "/x/y"));
    assert!(same("/x/a/../y", "/x/y"), "полный путь — «..» разобран");
    assert!(!same("/data/app/other", ""));
    assert!(!same("/x/y", "/x/z"));
    assert!(!same_folder("", "/data/app/knowledge", Path::new("/moved")), "«knowledge» едет вместе с данными: у перенесённых — другая");
    assert!(same_folder("", "", Path::new("/moved")), "пусто и пусто — та же папка где бы ни лежали данные");
    assert!(same_folder("", "/moved/knowledge", Path::new("/moved")));
}

// =====================================================================================================================
// Файл отметки
// =====================================================================================================================

#[test]
fn the_old_mark_file_is_read_as_it_was_written() {
    // до А1-2 прототип писал `autoexport-rs.json` сам: папка как в настройках, учётная запись, охват, время (RFC 3339 со
    // смещением), номера; перенос при запуске читает его в прежнем виде
    let dir = Tmp::new("mark-old");
    assert_eq!(MARK_FILE, "autoexport-rs.json");
    assert_eq!(read_mark(dir.path()), None, "файла ещё нет — отметки нет");
    let stamp = at(2026, 11, 25, 10, 0, 7).to_rfc3339();
    fs::write(
        dir.join(MARK_FILE),
        format!(r#"{{"folder": "D:\\Знания", "account": "https://hd|me", "reach": "All", "since": "{stamp}", "seen": [3, 5]}}"#),
    )
    .unwrap();
    assert_eq!(
        read_mark(dir.path()),
        Some(SavedMark {
            folder: "D:\\Знания".into(),
            account: "https://hd|me".into(),
            reach: ExportReach::All,
            since: at(2026, 11, 25, 10, 0, 7),
            seen: vec![3, 5]
        })
    );
}

#[test]
fn a_missing_or_unreadable_mark_file_means_no_mark() {
    let dir = Tmp::new("mark-bad");
    for (what, text) in [("пустой", ""), ("не json", "это не json"), ("пустой объект", "{}"), ("массив", "[1, 2]"), ("оборван", "{\"")]
    {
        fs::write(dir.join(MARK_FILE), text).unwrap();
        assert_eq!(read_mark(dir.path()), None, "{what}: отметки нет, а не падение");
    }
    fs::remove_file(dir.join(MARK_FILE)).unwrap();
    fs::create_dir(dir.join(MARK_FILE)).unwrap();
    assert_eq!(read_mark(dir.path()), None, "на месте файла — папка");
}

// =====================================================================================================================
// Охрана: когда заход вообще идёт (C# 1, ExportCanRun)
// =====================================================================================================================

#[test]
fn can_run_wants_the_switch_a_period_a_client_and_a_board_that_is_written() {
    // C# `ExportCanRun`: включена, автообновление не на нуле, сервер задан; прототипу — ещё и доска, что пишется (журнал есть)
    let base = Settings { auto_export_closed: true, auto_sync_minutes: 5, ..Settings::default() };
    let dir = Tmp::new("can-run");
    let journal = Some(dir.path().to_path_buf());
    let can = |s: &Settings, client: bool, journal: &Option<PathBuf>| AutoExport::new(s, dir.path(), journal.clone()).can_run(client);
    assert!(can(&base, true, &journal), "всё есть — идёт");
    assert!(!can(&Settings { auto_export_closed: false, ..base.clone() }, true, &journal), "выключена");
    assert!(!can(&Settings { auto_sync_minutes: 0, ..base.clone() }, true, &journal), "автообновление 0");
    assert!(!can(&Settings { auto_sync_minutes: -1, ..base.clone() }, true, &journal), "автообновление меньше нуля");
    assert!(can(&Settings { auto_sync_minutes: 1, ..base.clone() }, true, &journal), "минута — ещё идёт");
    assert!(!can(&base, false, &journal), "сервера нет");
    assert!(!can(&base, true, &None), "доска только для чтения: ничего не пишется — и автовыгрузка тоже");
}

#[test]
fn a_switched_off_export_asks_nothing_keeps_no_file_and_says_nothing() {
    // C# 1: выключено — заход не начинается, ни одного запроса, в подсказке трея ничего
    let env = Env::new("off", vec![T::mine(1).at(t0())]);
    let mut off = Env { settings: Settings { auto_export_closed: false, ..env.settings.clone() }, ..env };
    let mut ax = off.export();
    assert_eq!(off.pass(&mut ax, now()), None);
    assert_eq!(off.requests(), 0, "ни одного запроса: {:?}", off.fake.paths());
    assert!(!off.data.join(MARK_FILE).exists() && !off.data.join("knowledge").exists(), "ни отметки, ни папки");
    assert!(off.log().is_empty());
    off.settings.auto_export_closed = true;
    off.settings.auto_sync_minutes = 0;
    let mut ax = off.export();
    assert_eq!(off.pass(&mut ax, now()), None, "автообновление 0 — тоже не идёт");
    assert_eq!(off.requests(), 0);
}

#[test]
fn a_read_only_board_runs_no_export_at_all() {
    // решение карточки: доска только для чтения (tickets.json не читается) — прототип нигде ничего не пишет, автовыгрузка тоже
    let env = Env::new("read-only", vec![T::mine(1).at(t0())]);
    let mut ax = AutoExport::new(&env.settings, env.data.path(), None);
    assert_eq!(env.pass(&mut ax, now()), None);
    assert_eq!(env.requests(), 0);
    assert!(!env.data.join("settings.json").exists() && !env.data.join("knowledge").exists() && env.log().is_empty());
}

// =====================================================================================================================
// Отметка между заходами (C# 3, 10ж, 12)
// =====================================================================================================================

#[test]
fn the_first_pass_keeps_the_start_mark_before_any_request_and_a_failing_pass_does_not_move_it() {
    // C# 12: «неделя назад» — от включения, а не от первого удачного захода: отметка начала записана первым делом (до папки и до
    // любого запроса — сервера тут нет вовсе) и не ползёт, пока заходы не удаются
    let env = Env::new("first-mark", vec![]);
    let mut ax = env.export();
    let line = ax.pass(&dead(), now(), &AtomicBool::new(false), &fast());
    flush(&mut ax, &env.settings, env.data.path());
    assert_eq!(line.as_deref(), Some(failed_line("12:00").as_str()));
    let week_ago = at(2026, 11, 19, 12, 0, 0);
    assert_eq!(env.mark(), Some(saved(&env, week_ago, &[])), "отметка начала записана, хотя заход не удался");
    let later = now() + Span::hours(3);
    let line = ax.pass(&dead(), later, &AtomicBool::new(false), &fast());
    flush(&mut ax, &env.settings, env.data.path());
    assert_eq!(line.as_deref(), Some(failed_line("15:00").as_str()));
    assert_eq!(env.mark(), Some(saved(&env, week_ago, &[])), "и не ползёт вперёд, пока заходы не удаются");
}

#[test]
fn a_good_pass_exports_says_so_and_moves_the_mark_in_its_own_file_only() {
    // C# 3: отметка — изменение последней разобранной и номера её минуты; с А1-2 она лежит в `settings.json`, как у C# (`KeepMark`:
    // `AutoExportSince/Seen/Dir/MarkReach`, и только они); своего autoexport-rs.json больше нет; строка итога — «база знаний: 12:00,
    // выгружено 2»
    let env = Env::new("good-pass", vec![T::mine(1).at(t0()), T::mine(2).at(t0() + min(1))]);
    let mut ax = env.export();
    let line = env.line(&mut ax, now());
    assert_eq!(plain(&line), "база знаний: 12:00, выгружено 2", "время — по часам захода");
    assert!(env.file(1).is_some() && env.file(2).is_some(), "обе выгружены");
    assert_eq!(env.mark(), Some(saved(&env, t0() + min(1), &[2])), "отметка — на последней, с номерами её минуты");
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(env.data.join("settings.json")).unwrap_or_default())
        .unwrap_or_else(|e| panic!("отметка — в settings.json, его нет или он не разбирается: {e}"));
    assert_eq!(json["AutoExportSeen"], serde_json::json!([2]), "номера минуты отметки");
    assert_eq!(json["AutoExportDir"], serde_json::json!(""), "папка по умолчанию — пустая строка, не null");
    assert_eq!(json["AutoExportMarkReach"], serde_json::json!("Mine"), "охват — именем C#");
    assert_eq!(
        chrono::DateTime::parse_from_rfc3339(json["AutoExportSince"].as_str().unwrap_or_default()).ok(),
        Some(t0() + min(1)),
        "время отметки — RFC 3339"
    );
    assert_eq!(json["AutoSyncAccount"], serde_json::Value::Null, "`KeepMark` учётную запись не записывает — её ставит `ApplySettings`");
    assert_eq!(json["IntraserviceLogin"], serde_json::json!("me"), "остальные поля настроек записаны как были");
    let mut names: Vec<String> =
        fs::read_dir(env.data.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["knowledge", "settings.json"], "в папке данных — settings.json и база знаний, своего файла отметки нет");
    assert!(env.log().is_empty(), "удачный заход в лог не пишет");
}

#[test]
fn a_second_pass_without_news_asks_only_the_list_and_the_statuses_and_says_so() {
    // C# 4: повторный заход без перемен — ни карточек, ни историй, один список; «новых нет»; «кто я» — раз за запуск (MeAsync)
    let env = Env::new("no-news", vec![T::mine(1).at(t0())]);
    let mut ax = env.export();
    env.line(&mut ax, now());
    let (lists, spent, users, statuses) =
        (env.fake.lists().len(), env.fake.spent(), env.fake.count("/api/user"), env.fake.count("/api/taskstatus"));
    let settings_before = fs::read(env.data.join("settings.json")).unwrap_or_default();
    assert!(!settings_before.is_empty(), "отметка первого захода — в settings.json");
    assert_eq!(users, 1);
    let line = env.line(&mut ax, now() + min(5));
    assert_eq!(line, "база знаний: 12:05, новых нет");
    assert_eq!(fs::read(env.data.join("settings.json")).unwrap(), settings_before, "отметка не сдвинулась — settings.json не переписан");
    assert_eq!(env.fake.spent(), spent, "ни карточек, ни историй, ни файлов");
    assert_eq!(env.fake.lists().len(), lists + 1, "один список");
    assert_eq!(env.fake.count("/api/taskstatus"), statuses + 1, "справочник статусов — каждым заходом");
    assert_eq!(env.fake.count("/api/user"), 1, "«кто я» — один раз за запуск, как у автообновления");
}

#[test]
fn a_restart_goes_on_from_the_saved_mark_and_only_new_tickets_are_exported() {
    // C# 3 («новый запуск») и решение карточки: отметка в файле переживает перезапуск
    let env = Env::new("restart", vec![T::mine(1).at(t0()), T::mine(2).at(t0() + min(1))]);
    env.line(&mut env.export(), now());
    let cards = env.fake.spent();
    let mut restarted = env.export();
    let line = env.line(&mut restarted, now() + min(10));
    assert_eq!(env.since(), "2026-11-25 10:01", "список — с минуты отметки, не с недели назад");
    assert_eq!(line, "база знаний: 12:10, новых нет");
    assert_eq!(env.fake.spent(), cards, "уже выгруженные не запрашиваются");
    env.fake.put(T::mine(3).at(t0() + min(2)));
    let line = env.line(&mut restarted, now() + min(15));
    assert_eq!(plain(&line), "база знаний: 12:15, выгружено 1");
    assert_eq!(env.mark(), Some(saved(&env, t0() + min(2), &[3])));
}

/// Отметка, записанная раньше, чужая в одном из трёх: папка, учётная запись, охват; заход с ней.
fn pass_with_old_mark(tag: &str, mark: impl FnOnce(&Env) -> Mark, tune: impl FnOnce(&mut Settings)) -> (Env, String) {
    let mut env = Env::new(tag, vec![]);
    let old = mark(&env);
    env.put(&old);
    tune(&mut env.settings);
    let mut ax = env.export();
    env.line(&mut ax, now());
    let since = env.since();
    (env, since)
}

fn old_mark(env: &Env) -> Mark {
    saved(env, at(2026, 11, 25, 10, 0, 30), &[5])
}

#[test]
fn a_mark_of_the_same_folder_account_and_reach_is_kept() {
    let (_env, since) = pass_with_old_mark("mark-kept", old_mark, |_| {});
    assert_eq!(since, MARK_KEPT, "та же папка, та же учётная запись, тот же охват — отметка годна");
}

#[test]
fn a_mark_of_another_folder_is_forgotten_and_the_new_pass_starts_a_week_back_into_the_new_one() {
    // C# 10: другая папка — отметка была про прежнюю: заново, с недели назад, и отметка теперь этой папки
    let other = std::env::temp_dir().join(format!("tb-autoapp-other-folder-{}", std::process::id()));
    let folder = other.display().to_string();
    let (env, since) = pass_with_old_mark("mark-folder", old_mark, |s| s.knowledge_dir = folder.clone());
    assert_eq!(since, WEEK_BACK);
    let kept = env.mark().expect("отметка записана в settings.json");
    assert_eq!((kept.folder.as_str(), kept.since, kept.seen.clone()), (folder.as_str(), at(2026, 11, 19, 12, 0, 0), vec![]));
    let _ = fs::remove_dir_all(other);
}

#[test]
fn a_mark_of_a_narrower_reach_is_forgotten_and_a_wider_one_is_kept() {
    // C# `MarkServes` (MirrorCheck 5, 6, 8): шире отметки — заново с недели назад; уже — отметка та же
    let (_env, since) = pass_with_old_mark("mark-wider-reach", old_mark, |s| s.auto_export_reach = ExportReach::Closed);
    assert_eq!(since, WEEK_BACK, "отметка «моих» не годится для «всех закрытых»");
    let closed = |env: &Env| Mark { reach: ExportReach::Closed, ..old_mark(env) };
    let (env, since) = pass_with_old_mark("mark-narrower-reach", closed, |_| {});
    assert_eq!(since, MARK_KEPT, "отметка «всех закрытых» годится для «моих»");
    assert_eq!(
        env.mark().expect("отметка записана в settings.json").reach,
        ExportReach::Closed,
        "ничего не сдвинулось — файл не переписан"
    );
    let (_env, since) = pass_with_old_mark(
        "mark-all-reach",
        |env| Mark { reach: ExportReach::All, ..old_mark(env) },
        |s| s.auto_export_reach = ExportReach::Closed,
    );
    assert_eq!(since, MARK_KEPT, "«все заявки» годится для «всех закрытых»");
    let (_env, since) = pass_with_old_mark("mark-closed-to-all", closed, |s| s.auto_export_reach = ExportReach::All);
    assert_eq!(since, WEEK_BACK, "«все закрытые» не годится для «всех заявок»");
}

#[test]
fn the_default_folder_travels_with_the_exe_and_a_full_path_with_a_slash_is_the_same_folder() {
    // C# 10ж: папка по умолчанию — в отметке пустая строка; перенесли программу (и файл отметки) — отметка та же; полный путь
    // той же папки, с косой на конце, — та же папка
    let env = Env::new("moved", vec![T::mine(1).at(t0())]);
    env.line(&mut env.export(), now());
    assert_eq!(env.mark().expect("отметка записана в settings.json").folder, "", "папка по умолчанию — пустая строка, как в настройках");
    let moved = Tmp::new("moved-exe");
    assert!(env.data.join("settings.json").exists(), "отметка записана в settings.json");
    fs::copy(env.data.join("settings.json"), moved.join("settings.json")).unwrap();
    let moved_settings = read_settings(moved.path()).0;
    let mut ax = AutoExport::new(&moved_settings, moved.path(), Some(moved.path().to_path_buf()));
    let line = env.line(&mut ax, now() + min(5));
    assert_eq!(env.since(), MARK_KEPT, "перенесли — отметка не сброшена");
    assert_eq!(line, "база знаний: 12:05, новых нет");
    // полным путём с косой на конце — тоже
    let mut env = Env::new("full-path", vec![]);
    let old = old_mark(&env);
    env.put(&old);
    env.settings.knowledge_dir = format!("{}/", env.data.join("knowledge").display());
    env.line(&mut env.export(), now());
    assert_eq!(env.since(), MARK_KEPT, "полный путь той же папки — отметка не сброшена");
}

#[test]
fn the_folder_is_kept_in_the_mark_as_typed_without_the_edge_spaces() {
    // C# `FolderSetting` = `KnowledgeDir.Trim()` и `KeepMark(…, folder, …)`
    let mut env = Env::new("folder-as-typed", vec![T::mine(1).at(t0())]);
    let typed = format!("{}/моя база", env.data.path().display());
    env.settings.knowledge_dir = format!("  {typed}  ");
    env.line(&mut env.export(), now());
    assert_eq!(env.mark().expect("отметка записана в settings.json").folder, typed);
    assert!(env.file_in(Path::new(&typed), 1).is_some(), "выгружено в эту папку");
}

// «Не удалось сохранить settings.json» при записи отметки — путь окна (сохраняет оно), проверка — в `autosync_app.rs`.

// =====================================================================================================================
// Кто я и справочник статусов
// =====================================================================================================================

#[test]
fn who_am_i_is_asked_once_per_run_and_asked_again_after_a_failure() {
    // C# `MeAsync`: раз за запуск; не ответил — «не удалось», в лог один раз, и спрашивается снова; сервер дальше не спрошен
    let env = Env::new("who-am-i", vec![T::mine(1).at(t0())]);
    env.fake.switch(|sw| sw.user_fails = 500);
    let mut ax = env.export();
    assert_eq!(env.line(&mut ax, now()), failed_line("12:00"));
    assert_eq!(env.line(&mut ax, now() + min(5)), failed_line("12:05"));
    assert_eq!(
        (env.fake.count("/api/user"), env.fake.count("/api/taskstatus"), env.fake.lists().len()),
        (2, 0, 0),
        "статусы и список — не спрошены"
    );
    let log = env.log();
    assert_eq!(log.len(), 1, "в лог — один раз за два сбойных захода: {log:?}");
    assert!(log[0].starts_with(NOT_DONE_YET) && log[0].contains("500"), "{log:?}");
    env.fake.switch(|sw| sw.user_fails = 0);
    assert_eq!(plain(&env.line(&mut ax, now() + min(10))), "база знаний: 12:10, выгружено 1");
    env.line(&mut ax, now() + min(15));
    assert_eq!(env.fake.count("/api/user"), 3, "ответил — запомнен: дальше не спрашивается");
}

#[test]
fn an_empty_status_directory_and_a_directory_without_closed_ones_fail_with_the_words_of_csharp() {
    // C# AutoExportAsync: две разные беды — первая на сервере, вторую чинит сам пользователь
    let env = Env::new("statuses", vec![T::mine(1).at(t0())]);
    let mut ax = env.export();
    env.fake.switch(|sw| sw.statuses = Some("[]"));
    assert_eq!(env.line(&mut ax, now()), failed_line("12:00"));
    assert_eq!(env.log(), ["Автовыгрузка: сервер не вернул ни одного статуса заявок"]);
    env.fake.switch(|sw| sw.statuses = Some(r#"[{"Id":31,"Name":"Открыта"},{"Id":32,"Name":"В работе"}]"#));
    assert_eq!(env.line(&mut ax, now() + min(5)), failed_line("12:05"));
    assert_eq!(
        env.log().last().unwrap(),
        "Автовыгрузка: ни один статус не считается закрытым — проверьте ClosedStatusNames в settings.json"
    );
    assert_eq!(env.fake.lists().len(), 0, "список не спрошен ни там, ни там");
}

#[test]
fn the_reach_of_all_tickets_asks_no_status_directory() {
    // C# `reach != ExportReach.All` — «всем заявкам» справочник ни к чему, хоть он и пуст
    let mut env = Env::new("all-no-statuses", vec![T::mine(1).at(t0()).status(WORKING)]);
    env.settings.auto_export_reach = ExportReach::All;
    env.fake.switch(|sw| sw.statuses = Some("[]"));
    let line = env.line(&mut env.export(), now());
    assert_eq!(plain(&line), "база знаний: 12:00, выгружено 1");
    assert_eq!(env.fake.count("/api/taskstatus"), 0);
}

// =====================================================================================================================
// Ошибки: строка трея и лог (C# 7а, 10г)
// =====================================================================================================================

#[test]
fn a_failing_list_is_logged_once_per_distinct_text_and_again_after_a_success() {
    // C# 7а: сбой списка — отметка стоит, в лог один раз за два сбойных захода; `_autoExportError` сбрасывается удачным заходом
    let env = Env::new("list-fails", vec![T::mine(1).at(t0())]);
    let mut ax = env.export();
    env.line(&mut ax, now());
    let mark = env.mark();
    env.fake.switch(|sw| sw.fail_list = 503);
    assert_eq!(env.line(&mut ax, now() + min(5)), failed_line("12:05"));
    assert_eq!(env.line(&mut ax, now() + min(10)), failed_line("12:10"));
    assert_eq!(env.mark(), mark, "отметка стоит");
    let log = env.log();
    assert_eq!(log.len(), 1, "в лог — один раз за два сбойных захода: {log:?}");
    assert!(log[0].starts_with(NOT_DONE_YET) && log[0].contains("503"), "{log:?}");
    env.fake.switch(|sw| sw.fail_list = 500);
    env.line(&mut ax, now() + min(15));
    assert_eq!(env.log().len(), 2, "другой текст ошибки — в лог снова");
    env.fake.switch(|sw| sw.fail_list = 0);
    assert_eq!(env.line(&mut ax, now() + min(20)), "база знаний: 12:20, новых нет");
    env.fake.switch(|sw| sw.fail_list = 503);
    env.line(&mut ax, now() + min(25));
    assert_eq!(env.log().len(), 3, "тот же текст после удачного захода — снова: сбой начался заново");
}

#[test]
fn a_folder_that_cannot_be_made_fails_before_any_request_logs_once_and_heals() {
    // C# 10г: папку не создать (на её месте файл — диска нет) — заход не удался, а не упал; сервер не спрошен вовсе; в лог один
    // раз; папка снова есть — заходы проходят, с недели назад
    let mut env = Env::new("no-folder", vec![T::mine(1).at(t0())]);
    let blocker = env.data.join("blocker.txt");
    fs::write(&blocker, "").unwrap();
    env.settings.knowledge_dir = format!("{}/kb", blocker.display());
    let mut ax = env.export();
    assert_eq!(env.line(&mut ax, now()), failed_line("12:00"));
    assert_eq!(env.line(&mut ax, now() + min(5)), failed_line("12:05"));
    assert_eq!(env.requests(), 0, "сервер не спрошен: ни «кто я», ни статусов, ни списка");
    let log = env.log();
    assert_eq!(log.len(), 1, "в лог — один раз: {log:?}");
    assert!(log[0].starts_with(NOT_DONE_YET), "{log:?}");
    assert_eq!(env.mark().map(|m| m.since), Some(at(2026, 11, 19, 12, 0, 0)), "отметка начала записана, хотя заход не дошёл до сервера");
    fs::remove_file(&blocker).unwrap();
    let line = env.line(&mut ax, now() + min(10));
    assert_eq!(plain(&line), "база знаний: 12:10, выгружено 1");
    assert_eq!(env.since(), WEEK_BACK, "с недели назад: отметка за это время не уползла");
}

// =====================================================================================================================
// .gitignore папки выгрузки (C# 10, 10б, 10в, 10д, 10е)
// =====================================================================================================================

/// Заход в указанную папку (она не по умолчанию): `(env, ax)`, заход уже прошёл.
fn pass_into(tag: &str, folder: &Path) -> (Env, AutoExport, String) {
    let mut env = Env::new(tag, vec![T::mine(1).at(t0())]);
    env.settings.knowledge_dir = folder.display().to_string();
    let mut ax = env.export();
    let line = env.line(&mut ax, now());
    (env, ax, line)
}

#[test]
fn a_folder_that_is_not_a_repository_gets_no_gitignore() {
    let plain_dir = Tmp::new("git-plain");
    let (env, _ax, line) = pass_into("git-plain-env", plain_dir.path());
    assert_eq!(plain(&line), "база знаний: 12:00, выгружено 1");
    assert!(!plain_dir.join(".gitignore").exists(), ".gitignore не заведён");
    assert!(env.file_in(plain_dir.path(), 1).is_some());
}

#[test]
fn a_folder_inside_a_repository_gets_the_tmp_line_in_its_own_gitignore_once() {
    // C# 10б: корень — хранилище Obsidian; *.tmp — в .gitignore самой папки выгрузки, корень не тронут; второй раз не дописывается;
    // удалили — следующий заход пишет снова
    let vault = Tmp::new("git-vault");
    fs::create_dir_all(vault.join(".git")).unwrap();
    let inner = vault.join("Заявки");
    fs::create_dir_all(&inner).unwrap();
    let (env, mut ax, _) = pass_into("git-vault-env", &inner);
    assert_eq!(fs::read_to_string(inner.join(".gitignore")).unwrap(), "*.tmp\n");
    assert!(!vault.join(".gitignore").exists(), "корень репозитория не тронут");
    env.line(&mut ax, now() + min(5));
    assert_eq!(fs::read_to_string(inner.join(".gitignore")).unwrap(), "*.tmp\n", "второй заход строку не дописывает");
    fs::remove_file(inner.join(".gitignore")).unwrap();
    env.line(&mut ax, now() + min(10));
    assert_eq!(fs::read_to_string(inner.join(".gitignore")).unwrap(), "*.tmp\n", "удалили — заход проверяет каждый раз");
}

#[test]
fn a_worktree_where_git_is_a_file_gets_the_tmp_line_too() {
    // C# 10в: .git — файл, а не папка (рабочее дерево, подмодуль)
    let tree = Tmp::new("git-worktree");
    fs::write(tree.join(".git"), "gitdir: ../vault/.git/worktrees/kb\n").unwrap();
    pass_into("git-worktree-env", tree.path());
    assert_eq!(fs::read_to_string(tree.join(".gitignore")).unwrap(), "*.tmp\n");
}

#[test]
fn a_folder_that_does_not_exist_yet_is_made_with_its_gitignore_and_the_log_stays_empty() {
    // C# 10д: новая подпапка хранилища: создаётся, и *.tmp в её .gitignore — тем же заходом
    let vault = Tmp::new("git-fresh");
    fs::create_dir_all(vault.join(".git")).unwrap();
    let fresh = vault.join("Новая");
    let (env, _ax, line) = pass_into("git-fresh-env", &fresh);
    assert_eq!(plain(&line), "база знаний: 12:00, выгружено 1");
    assert_eq!(fs::read_to_string(fresh.join(".gitignore")).unwrap(), "*.tmp\n");
    assert!(env.log().is_empty(), "{:?}", env.log());
}

#[test]
fn a_gitignore_that_cannot_be_written_is_logged_once_per_reason_and_the_passes_go_on() {
    // C# 10е: на месте .gitignore — папка: заходы проходят; в лог по разу на причину, а не каждым заходом; починили — строка
    // дописана; сломалось так же — не снова
    let vault = Tmp::new("git-stuck");
    fs::create_dir_all(vault.join(".git")).unwrap();
    let stuck = vault.join("Закрытая");
    fs::create_dir_all(stuck.join(".gitignore")).unwrap();
    let (env, mut ax, line) = pass_into("git-stuck-env", &stuck);
    assert_eq!(plain(&line), "база знаний: 12:00, выгружено 1", ".gitignore не дописать — заход всё равно прошёл");
    assert_eq!(plain(&env.line(&mut ax, now() + min(5))), "база знаний: 12:05, новых нет");
    let ours = |env: &Env| env.log().into_iter().filter(|l| l.contains("не удалось дописать *.tmp")).collect::<Vec<_>>();
    let lines = ours(&env);
    assert_eq!(lines.len(), 1, "в лог — один раз за два захода: {lines:?}");
    assert!(
        lines[0].starts_with("Автовыгрузка: не удалось дописать *.tmp")
            && lines[0].ends_with(". Пробую каждым заходом; так и не выйдет — допишите строку *.tmp в этот .gitignore сами."),
        "{lines:?}"
    );
    fs::remove_dir(stuck.join(".gitignore")).unwrap();
    env.line(&mut ax, now() + min(10));
    assert!(fs::read_to_string(stuck.join(".gitignore")).unwrap().contains("*.tmp"), "починили — строка дописана");
    fs::remove_file(stuck.join(".gitignore")).unwrap();
    fs::create_dir(stuck.join(".gitignore")).unwrap();
    env.line(&mut ax, now() + min(15));
    assert_eq!(ours(&env).len(), 1, "сломалось так же — не снова: эта строка в логе уже есть");
}

// =====================================================================================================================
// Строка итога: сколько длился заход, пропущенные, порции (C# 7д, MirrorCheck 10)
// =====================================================================================================================

#[test]
fn the_state_line_says_how_long_a_slow_pass_took() {
    // MirrorCheck 10: заход дольше секунды — сколько длился, в подсказке трея («выгружено 1 за N с»); быстрый — без «за»
    let env = Env::new("slow", vec![T::mine(1).at(t0())]);
    env.fake.switch(|sw| sw.card_delay = Duration::from_millis(1100));
    let line = env.line(&mut env.export(), now());
    let rest = line.strip_prefix("база знаний: 12:00, выгружено 1 за ").unwrap_or_else(|| panic!("нет «за N с»: {line}"));
    let seconds: u64 = rest.strip_suffix(" с").and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("после «за» — секунды: {line}"));
    assert!(seconds >= 1, "{line}");
}

const HOLD: Duration = Duration::from_secs(3);

/// Заход, что встал в очередь писать за другой выгрузкой (окно «Поиск заявок»), и ждал её 3 с — как у C#: на медленной машине
/// собственная работа захода дольше секунды не бывает, а ожидание, попавшее в «за N с», дало бы не меньше трёх; `(итог, журнал
/// запросов)`.
fn pass_behind_another_export() -> (Option<String>, Vec<String>, Env) {
    let env = Env::new("behind-turn", vec![T::mine(846).at(t0() + min(1))]);
    let other = Tmp::new("behind-turn-other");
    let turn = Turn::private(); // одна очередь на обоих
    let options = Options { turn: turn.clone(), ..fast() };
    env.fake.put(T::mine(9000).at(t0()).status(WORKING));
    env.fake.switch(|sw| sw.hold_card = 9000);
    let (client, row, dir, held) = (env.fake.client(), env.fake.found(9000), other.path().to_path_buf(), options.clone());
    let holder = thread::spawn(move || {
        let context =
            Context { me: Some(User { id: ME_ID, name: ME.into() }), closed: ClosedNames::default(), attachments: AttachmentScope::None };
        export_rows(&client, &[row], &dir, &|id| format!("https://hd/Task/View/{id}"), &context, &|_| {}, &AtomicBool::new(false), &held);
    });
    wait_until("карточка держащей очередь выгрузки", || env.fake.cards(9000) > 0);
    let (client, settings, data) = (env.fake.client(), env.settings.clone(), env.data.path().to_path_buf());
    let pass = thread::spawn(move || {
        let mut ax = AutoExport::new(&settings, &data, Some(data.clone()));
        ax.pass(&client, now(), &AtomicBool::new(false), &options)
    });
    wait_until("список захода", || !env.fake.lists().is_empty());
    // ждать надо столько, сколько и меряем: заход стоит в очереди три секунды — без вычета ожидания итог сказал бы «за 3 с»
    let since = Instant::now();
    while since.elapsed() < HOLD {
        thread::sleep(Duration::from_millis(5));
    }
    env.fake.release();
    holder.join().unwrap();
    let line = pass.join().unwrap();
    let paths = env.fake.paths();
    (line, paths, env)
}

#[test]
fn a_pass_waits_for_the_search_window_export_and_writes_after_it() {
    // C# 7ж: пока пишет другая выгрузка (окно «Поиск заявок»), автовыгрузка ждёт её, а не пишет рядом: карточка захода — после
    // того, как другая отпущена («#release» в журнале запросов раньше)
    let (line, paths, env) = pass_behind_another_export();
    assert!(line.is_some_and(|l| l.contains("выгружено 1")), "заход дождался и выгрузил");
    let released = paths.iter().position(|p| p == "#release").unwrap();
    let card = paths.iter().position(|p| p.starts_with("/api/task/846?")).expect("карточка захода");
    assert!(card > released, "карточка захода пришла, пока другая выгрузка писала: {paths:?}");
    assert!(env.file(846).is_some());
}

#[test]
fn the_wait_for_another_export_is_not_the_time_of_the_pass_in_the_state_line() {
    // MirrorCheck 10 (вторая половина) и C# 7ж: ожидание очереди — не время захода: ждала 1,5 с, а итог — без «за N с»
    let (line, _paths, _env) = pass_behind_another_export();
    let line = line.expect("итог захода");
    let rest = line.strip_prefix("база знаний: 12:00, выгружено 1").unwrap_or_else(|| panic!("итог: {line}"));
    // «за N с» — только собственная работа захода: быстрая — ничего, медленная машина — секунда-две, но не три ожидания
    let own: u64 = match rest.strip_prefix(" за ") {
        None => 0,
        Some(secs) => secs.strip_suffix(" с").and_then(|n| n.parse().ok()).unwrap_or(u64::MAX),
    };
    assert!(rest.is_empty() || own < HOLD.as_secs(), "ожидание очереди (3 с) попало во время захода: {line}");
}

#[test]
fn a_pass_that_is_stopped_while_waiting_for_the_search_window_gives_up_and_says_nothing() {
    // C# 7ж (в том виде, что остаётся: заход останавливает только выход): бросил ждать очередь, ничего не записал, в лог не
    // жалуется на собственную остановку, отметка не двинулась
    let env = Env::new("stopped", vec![T::mine(848).at(t0() + min(1))]);
    let other = Tmp::new("stopped-other");
    let turn = Turn::private();
    let options = Options { turn: turn.clone(), ..fast() };
    env.fake.put(T::mine(9000).at(t0()).status(WORKING));
    env.fake.switch(|sw| sw.hold_card = 9000);
    let (client, row, dir, held) = (env.fake.client(), env.fake.found(9000), other.path().to_path_buf(), options.clone());
    let holder = thread::spawn(move || {
        let context =
            Context { me: Some(User { id: ME_ID, name: ME.into() }), closed: ClosedNames::default(), attachments: AttachmentScope::None };
        export_rows(&client, &[row], &dir, &|id| format!("https://hd/Task/View/{id}"), &context, &|_| {}, &AtomicBool::new(false), &held);
    });
    wait_until("карточка держащей очередь выгрузки", || env.fake.cards(9000) > 0);
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let (client, settings, data, stop2, done2) =
        (env.fake.client(), env.settings.clone(), env.data.path().to_path_buf(), stop.clone(), done.clone());
    let pass = thread::spawn(move || {
        let mut ax = AutoExport::new(&settings, &data, Some(data.clone()));
        let line = ax.pass(&client, now(), &stop2, &options);
        flush(&mut ax, &settings, &data);
        done2.store(true, SeqCst);
        line
    });
    wait_until("список захода", || !env.fake.lists().is_empty());
    stop.store(true, SeqCst);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done.load(SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(1));
    }
    let finished = done.load(SeqCst);
    env.fake.release(); // как бы ни кончилось — другую отпускаем
    holder.join().unwrap();
    let line = pass.join().unwrap();
    assert!(finished, "заход не бросил ждать очередь, пока другая выгрузка держала её");
    assert_eq!(line, None, "остановленный заход итога не пишет");
    assert!(env.log().is_empty(), "…и в лог на свою остановку не жалуется: {:?}", env.log());
    assert!(env.file(848).is_none() && env.fake.cards(848) == 0, "ничего не записано");
    assert_eq!(env.mark().map(|m| m.since), Some(at(2026, 11, 19, 12, 0, 0)), "отметка — только начальная");
}

#[test]
fn a_ticket_that_never_exports_is_skipped_after_five_passes_and_an_hour_and_the_line_and_log_say_so() {
    // C# 7д: моя, у которой история не отдаётся (404), — после пяти заходов и часа пропущена: в итоге «пропущено 1 (errors.log)»,
    // в логе — номер, сколько заходов, с какого времени, что делать и её ошибка
    let env = Env::new("given-up", vec![T::mine(838).at(t0())]);
    env.fake.edit(838, |t| t.life_fails = 404);
    let mut ax = env.export();
    for i in 0..5 {
        assert_eq!(env.line(&mut ax, now() + min(i)), failed_line(&format!("12:0{i}")), "заход {}", i + 1);
    }
    assert!(env.file(838).is_none());
    let sixth = env.line(&mut ax, now() + min(61));
    assert_eq!(sixth, "база знаний: 13:01, новых нет, пропущено 1 (errors.log)");
    assert_eq!(ax.take_report().closed, Some(Part { skipped: 1, ..Part::default() }), "и в отчёте — для окна базы знаний");
    let skipped: Vec<String> = env.log().into_iter().filter(|l| l.contains("#838 пропущена")).collect();
    assert_eq!(skipped.len(), 1, "{:?}", env.log());
    assert!(
        skipped[0].starts_with(
            "Автовыгрузка: заявка #838 пропущена — не далась 5 заходов подряд, с 26.11 12:00. Если она ваша — выгрузите её из окна \
             «Поиск заявок»; изменится — автовыгрузка попробует снова. Последняя ошибка: "
        ) && skipped[0].contains("404"),
        "{skipped:?}"
    );
}

// =====================================================================================================================
// Зеркало: отдых между заходами (MirrorCheck 2, 3, 9)
// =====================================================================================================================

fn mirror(tag: &str, tickets: Vec<T>) -> Env {
    let mut env = Env::new(tag, tickets);
    env.settings.auto_export_reach = ExportReach::Closed;
    env
}

#[test]
fn the_mirror_rests_59_minutes_from_the_start_of_the_pass_that_caught_up() {
    // MirrorCheck 2: сразу после догнавшего захода — отдых, ни одного запроса; ровно через 59 минут от его начала — заход, и только
    // список (и справочник); подсказка трея прежняя, пока он отдыхает
    let env = mirror("rest", vec![T::mine(1).at(t0()), T::foreign(2).at(t0() + min(1))]);
    let mut ax = env.export();
    let first = env.line(&mut ax, now());
    assert_eq!(plain(&first), "база знаний: 12:00, выгружено 2", "зеркало берёт и чужую: все закрытые");
    let (asked, spent) = (env.requests(), env.fake.spent());
    assert_eq!(env.pass(&mut ax, now() + min(1)), None, "сразу после — отдыхает");
    assert_eq!(env.pass(&mut ax, now() + min(58) + sec(59)), None, "без секунды час — ещё отдыхает");
    assert_eq!(env.requests(), asked, "отдых — ни одного запроса");
    let lists = env.fake.lists().len();
    let line = env.line(&mut ax, now() + min(59));
    assert_eq!(line, "база знаний: 12:59, новых нет", "ровно час от начала захода — заход");
    assert_eq!(env.fake.lists().len(), lists + 1);
    assert_eq!(env.fake.spent(), spent, "ни карточек, ни историй, ни файлов");
}

#[test]
fn the_mine_reach_never_rests() {
    // C# `Due`: мои — каждым заходом автообновления
    let env = Env::new("no-rest-mine", vec![T::mine(1).at(t0())]);
    let mut ax = env.export();
    env.line(&mut ax, now());
    assert_eq!(env.line(&mut ax, now() + sec(1)), "база знаний: 12:00, новых нет");
    assert_eq!(env.line(&mut ax, now() + sec(2)), "база знаний: 12:00, новых нет");
}

#[test]
fn a_mirror_pass_that_failed_does_not_rest_and_the_next_one_that_caught_up_does() {
    // MirrorCheck 9: список не отдался — «не удалось», отдыха нет: следующий заход пробует снова; отдыхает зеркало только после
    // захода, что догнал без ошибок
    let env = mirror("rest-failed", vec![T::foreign(1).at(t0())]);
    let mut ax = env.export();
    env.fake.switch(|sw| sw.fail_list = 503);
    assert_eq!(env.line(&mut ax, now()), failed_line("12:00"));
    let lists = env.fake.lists().len();
    assert_eq!(env.line(&mut ax, now() + sec(1)), failed_line("12:00"), "следующий — сразу, без отдыха");
    assert_eq!(env.fake.lists().len(), lists + 1);
    env.fake.switch(|sw| sw.fail_list = 0);
    assert!(env.line(&mut ax, now() + sec(2)).contains("выгружено 1"), "сервер ожил — заход прошёл");
    let asked = env.requests();
    assert_eq!(env.pass(&mut ax, now() + sec(3)), None, "а после него — отдых");
    assert_eq!(env.requests(), asked);
}

#[test]
fn a_mirror_cut_by_the_portion_says_catching_up_and_does_not_rest() {
    // MirrorCheck 3: порция (30 заявок с запросами) кончилась — «догоняю» и следующий заход сразу; догнал — отдых
    let tickets: Vec<T> = (1..=35).map(|i| T::foreign(i).at(t0() + sec(i as i64))).collect();
    let env = mirror("rest-portion", tickets);
    let mut ax = env.export();
    assert_eq!(plain(&env.line(&mut ax, now())), "база знаний: 12:00, выгружено 30, догоняю");
    assert_eq!(plain(&env.line(&mut ax, now() + sec(1))), "база знаний: 12:00, выгружено 5", "следующий — сразу, без отдыха");
    let asked = env.requests();
    assert_eq!(env.pass(&mut ax, now() + sec(2)), None, "догнал — отдых");
    assert_eq!(env.requests(), asked);
}

#[test]
fn a_restart_forgets_the_rest_of_the_mirror() {
    // C# `_exportRest` — в памяти: программу перезапустили — зеркало заходит сразу
    let env = mirror("rest-restart", vec![T::foreign(1).at(t0())]);
    env.line(&mut env.export(), now());
    let line = env.line(&mut env.export(), now() + min(1));
    assert_eq!(line, "база знаний: 12:01, новых нет");
    assert_eq!(env.since(), MARK_KEPT, "а список — с отметки, что лежит в файле (зеркало отдыхает, отметка — нет), не с недели назад");
}

// =====================================================================================================================
// Раунд 4.5, карточка 4.5-4: что нашли четыре разбора (P1, P2, P5, T2, T3, T4)
// =====================================================================================================================

// С А1-2 «выключили выгрузку — отметка забыта» делает запуск окна (`ApplySettings`), а не `AutoExport::new`: проверки — в
// `autosync_app.rs` («выгрузка выключена — отметка забыта и записана», «только чтение — ничего не пишется»).

#[test]
fn the_time_in_the_state_line_is_the_end_of_the_pass_and_the_failed_one_too() {
    // C# `MainViewModel.AutoExport.cs` 110 и 167: время в строке — `DateTime.Now` после `RunAsync`, конец захода; `now` — начало.
    // Часы захода — шов `AutoExport::pass_at`: «прошло три минуты» не ждёт настоящих трёх минут
    let env = Env::new("end-time", vec![T::mine(1).at(t0())]);
    let mut ax = env.export();
    let lapse = || Duration::from_secs(3 * 60);
    let line = ax.pass_at(&env.fake.client(), now(), &lapse, &AtomicBool::new(false), &fast()).unwrap();
    assert_eq!(plain(&line), "база знаний: 12:03, выгружено 1", "удачный заход: конец, а не начало");
    env.fake.switch(|sw| sw.fail_list = 503);
    let line = ax.pass_at(&env.fake.client(), now() + min(10), &lapse, &AtomicBool::new(false), &fast()).unwrap();
    assert_eq!(line, failed_line("12:13"), "и «не удалось» — по концу захода");
}

#[test]
fn the_rest_of_the_mirror_counts_from_the_start_of_the_pass_not_from_its_end() {
    // MirrorCheck 2 и решение карточки: время в строке — конец захода, а отдых зеркала — от начала (`now`): заход, шедший три
    // минуты, всё равно пускает следующий ровно через час от своего начала
    let env = mirror("rest-from-start", vec![T::foreign(1).at(t0())]);
    let mut ax = env.export();
    let lapse = || Duration::from_secs(3 * 60);
    ax.pass_at(&env.fake.client(), now(), &lapse, &AtomicBool::new(false), &fast()).unwrap();
    assert_eq!(env.pass(&mut ax, now() + min(58) + sec(59)), None, "без секунды час от начала — отдыхает");
    assert_eq!(env.line(&mut ax, now() + min(59)), "база знаний: 12:59, новых нет", "час от начала, а не от конца в 12:03");
}

#[test]
fn a_tickets_folder_that_cannot_be_made_is_a_failed_pass_that_moves_nothing_and_is_logged_once() {
    // C# `KnowledgeExport.cs` 175 бросает внутри `InTurnAsync`, `AutoExport.cs` 115–118 — `AutoExportFailed`: «не удалось» в трее,
    // отметка там же, где была, одна запись в журнале (текст у .NET — со стеком, у прототипа свой: закреплено только «одна»)
    let env = Env::new("tickets-file", vec![T::foreign(5).at(t0()), T::mine(7).at(t0() + min(1))]);
    fs::create_dir_all(env.data.join("knowledge")).unwrap();
    fs::write(env.data.join("knowledge/tickets"), "я файл, а не папка").unwrap();
    let mut ax = env.export();
    assert_eq!(env.line(&mut ax, now()), failed_line("12:00"));
    assert_eq!(env.mark(), Some(saved(&env, at(2026, 11, 19, 12, 0, 0), &[])), "отметка осталась начальной: за #5 не ушла");
    assert_eq!(env.log().len(), 1, "в журнале — одна запись: {:?}", env.log());
    assert_eq!(env.line(&mut ax, now() + min(5)), failed_line("12:05"));
    assert_eq!(env.log().len(), 1, "та же ошибка во второй раз — не пишется: {:?}", env.log());
    assert_eq!(env.mark().map(|m| m.since), Some(at(2026, 11, 19, 12, 0, 0)));
}

#[test]
fn a_pass_of_mine_that_moved_the_mark_writes_its_own_reach_over_a_wider_one() {
    // C# MirrorCheck 5 («отметка — с охватом …»): отметка зеркала, а настройка — «мои»: заход годен (охват отметки шире), но сдвинул
    // её только по моим — в файле теперь охват «мои» и новое время; зеркало записывает свой охват так же
    let mut env = Env::new("mark-reach-mine", vec![T::mine(3).at(t0() + min(2))]);
    env.put(&Mark { reach: ExportReach::Closed, ..old_mark(&env) });
    env.line(&mut env.export(), now());
    assert_eq!(env.mark(), Some(saved(&env, t0() + min(2), &[3])), "охват — «мои», время и номера — нового захода");
    env.settings.auto_export_reach = ExportReach::Closed;
    env.put(&Mark { reach: ExportReach::Mine, ..old_mark(&env) }); // для «зеркала» отметка «мои» не годится — заново, и охват — «зеркало»
    env.line(&mut env.export(), now());
    let kept = env.mark().expect("отметка записана в settings.json");
    assert_eq!((kept.reach, kept.since, kept.seen), (ExportReach::Closed, t0() + min(2), vec![3]), "охват зеркала — в файле");
}

#[test]
fn the_first_mark_of_a_mirror_pass_that_failed_carries_the_reach_of_the_mirror() {
    // отметка начала записывается первым делом — и сразу с охватом этого захода
    let env = mirror("mark-reach-first", vec![]);
    env.fake.switch(|sw| sw.fail_list = 503);
    env.line(&mut env.export(), now());
    let kept = env.mark().expect("отметка начала записана");
    assert_eq!((kept.reach, kept.since, kept.seen), (ExportReach::Closed, at(2026, 11, 19, 12, 0, 0), vec![]));
}

/// Заход с таким охватом выгрузки и настройкой вложений; заявки «моя с файлом 9001» и «чужая с файлом 9002» — какие файлы запрошены.
fn downloaded_with(reach: ExportReach, scope: AttachmentScope) -> (usize, usize) {
    let file = |id: i32, name: &'static str| F { id, name, bytes: vec![1, 2, 3], missing: false };
    let mut env = Env::new("attachments-scope", vec![]);
    env.fake.put(T { files: vec![file(9001, "мой.png")], ..T::mine(1) }.at(t0()));
    env.fake.put(T { files: vec![file(9002, "чужой.png")], ..T::foreign(2) }.at(t0() + min(1)));
    env.settings.auto_export_reach = reach;
    env.settings.knowledge_attachments = scope;
    env.line(&mut env.export(), now());
    (env.fake.count("/api/taskfile/9001"), env.fake.count("/api/taskfile/9002"))
}

#[test]
fn the_setting_of_attachments_decides_what_a_pass_downloads_by_the_rule_of_the_scope() {
    // C# `ExportScope.Context` (ClosedExport.cs 62–64): «никаких» — ничего; у «моих» любая другая настройка — вложения всех
    // взятых заявок (`All`); у зеркала — только моих заявок (`Mine`), даже при «все»: чужие файлы зеркало не качает
    assert_eq!(downloaded_with(ExportReach::Mine, AttachmentScope::Mine), (1, 0), "мои, «мои»: файл моей заявки; чужую заход не берёт");
    assert_eq!(downloaded_with(ExportReach::Mine, AttachmentScope::All), (1, 0), "мои, «все»");
    assert_eq!(downloaded_with(ExportReach::Mine, AttachmentScope::None), (0, 0), "мои, «никаких»");
    assert_eq!(downloaded_with(ExportReach::Closed, AttachmentScope::Mine), (1, 0), "зеркало, «мои»: чужой файл не качается");
    assert_eq!(downloaded_with(ExportReach::Closed, AttachmentScope::All), (1, 0), "зеркало, «все»: тоже только мои");
    assert_eq!(downloaded_with(ExportReach::Closed, AttachmentScope::None), (0, 0), "зеркало, «никаких»");
}

#[test]
fn a_status_closed_only_by_its_name_is_asked_for_in_the_list_and_one_not_named_is_not() {
    // C# `ClosedStatusNames`: «Отменена» (34) — без признаков «закрыта» на сервере, закрыта по имени из настроек: её номер — в
    // StatusIds списка, заявка выгружена; убрали имя из настроек — номера нет, заявки тоже
    let env = Env::new("closed-by-name", vec![T::mine(3).at(t0()).status(34)]);
    let line = env.line(&mut env.export(), now());
    assert!(line.contains("выгружено 1"), "{line}");
    let asked = param(&env.fake.lists().pop().unwrap(), "StatusIds").unwrap_or_default();
    assert!(asked.split(',').any(|s| s == "34"), "«Отменена» — среди закрытых: {asked}");
    let mut other = Env::new("closed-not-named", vec![T::mine(3).at(t0()).status(34)]);
    other.settings.closed_status_names = vec!["Закрыта".to_string()];
    let line = other.line(&mut other.export(), now());
    assert_eq!(line, "база знаний: 12:00, новых нет");
    let asked = param(&other.fake.lists().pop().unwrap(), "StatusIds").unwrap_or_default();
    assert!(!asked.split(',').any(|s| s == "34"), "имени нет в настройках — номера 34 в списке нет: {asked}");
}

#[test]
fn a_foreign_ticket_behind_a_stuck_one_has_its_history_read_once_over_two_passes() {
    // C# 7б: «не мои» держит само окно между заходами — заявка за застрявшей моей (карточка 500) прочитана один раз, второй заход
    // не спрашивает её историю: изменения у неё нет
    let stuck = T { card_fails: 500, ..T::mine(1) }.at(t0());
    let env = Env::new("not-mine-carried", vec![stuck, T::foreign(2).at(t0() + sec(10))]);
    let mut ax = env.export();
    let reads = |env: &Env| env.fake.paths().iter().filter(|p| p.starts_with("/api/tasklifetime?") && p.contains("taskid=2&")).count();
    let first = env.line(&mut ax, now());
    assert_eq!(first, failed_line("12:00"), "застрявшая моя — заход не удался");
    assert_eq!(reads(&env), 1, "чужую прочитали: {:?}", env.fake.paths());
    env.line(&mut ax, now() + min(5));
    assert_eq!(reads(&env), 1, "второй заход её не перечитывает: {:?}", env.fake.paths());
}

// =====================================================================================================================
// Окно: заход по таймеру → подсказка трея (C# 13: доска не тронута)
// =====================================================================================================================

use common::window::pump_until;

/// Окно с доской в папке: `tickets.json` — `[]`, `settings.json` — автовыгрузка включена (или нет), база знаний — в `out`.
fn window_env(tag: &str, owner: bool, on: bool, fake: &Fake) -> (ticketboard::app::App, Tmp) {
    window_env_every(tag, owner, on, 5, fake)
}

/// То же с периодом автообновления в минутах.
fn window_env_every(tag: &str, owner: bool, on: bool, minutes: i32, fake: &Fake) -> (ticketboard::app::App, Tmp) {
    let dir = Tmp::new(tag);
    fs::write(dir.join("tickets.json"), "[]").unwrap();
    let out = serde_json::to_string(&dir.join("kb").display().to_string()).unwrap();
    fs::write(
        dir.join("settings.json"),
        format!(
            r#"{{"WipLimit": 0, "KnowledgeDir": {out}, "AutoExportClosed": {on}, "KnowledgeOpenTickets": false, "KnowledgeGitPush": false, "AutoSyncMinutes": {minutes}, "IntraserviceBaseUrl": "{}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#,
            fake.url
        ),
    )
    .unwrap();
    let app = ticketboard::app::App::open(dir.path(), owner).unwrap();
    app.use_client(Some(fake.client()));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, ..Options::default() });
    (app, dir)
}

#[test]
fn the_tick_runs_the_export_off_the_window_thread_and_the_line_lands_in_the_tray_tip() {
    // решение карточки: заход идёт в потоке, итог возвращается в подсказку трея (`tray_tip`); тик, пока заход идёт, ничего не
    // делает; выключено и доска только для чтения — тик ничего не спрашивает; доска и settings.json не тронуты (C# 13).
    // Сам таймер (15 с, потом период) на Linux без экрана не запустить — вместо него шов `App::auto_export_now`.
    // Платформа окна ставится один раз на процесс, поэтому всё, что нужно окну, — разделами этой одной проверки (ниже)
    let (_windows, jobs) = common::window::install();
    window_sections(&jobs);
}

fn the_tick_runs_a_pass_and_the_line_lands_in_the_tray_tip(jobs: &common::window::Jobs) {
    let changed = ticketboard::clock::now().fixed_offset() - chrono::Duration::days(2);
    let fake = Fake::new(vec![T::mine(1).at(changed)]);

    // выключено и только для чтения — тик ничего не делает
    let (off, off_dir) = window_env("win-off", true, false, &fake);
    let (read_only, ro_dir) = window_env("win-readonly", false, true, &fake);
    assert!(!off.auto_export_now(), "выключена — заход не начат");
    assert!(!read_only.auto_export_now(), "доска только для чтения — заход не начат");

    // хозяин: заход держит карточку, пока тик не повторят
    let (app, dir) = window_env("win-owner", true, true, &fake);
    assert_eq!(app.tray_tip(), HEAD, "до захода в подсказке — только заголовок");
    let account = account_key(&Settings { base_url: fake.url.clone(), login: "me".into(), ..Settings::default() });
    let json = |dir: &Tmp| -> serde_json::Value { serde_json::from_str(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap() };
    let (board, settings) = (fs::read(dir.join("tickets.json")).unwrap(), json(&dir));
    // запуск записал учётную запись (C# `ApplySettings`: адрес задан), отметки ещё нет
    assert_eq!(settings["AutoSyncAccount"], serde_json::json!(account), "запуск записал учётную запись в settings.json");
    assert_eq!(settings["AutoExportSince"], serde_json::Value::Null, "отметки до захода нет");
    fake.switch(|sw| sw.hold_card = 1);
    assert!(app.auto_export_now(), "первый тик начал заход");
    wait_until("заход дошёл до карточки", || fake.cards(1) > 0);
    // заход идёт — тик ничего не делает, и это видно из ответа, а не из паузы «а вдруг позже»
    assert!(!app.auto_export_now(), "второй тик, пока заход идёт, захода не начал");
    assert_eq!(app.tray_tip(), HEAD, "пока заход идёт — итога ещё нет");
    fake.release();
    pump_until(jobs, || app.tray_tip().contains("база знаний"));
    let tip = app.tray_tip();
    let line = tip.strip_prefix(&format!("{HEAD}\nбаза знаний: ")).unwrap_or_else(|| panic!("подсказка: {tip}"));
    assert!(plain(line).ends_with(", выгружено 1"), "{tip}");
    assert!(dir.join("kb").exists() && !dir.join(MARK_FILE).exists(), "база знаний есть, своего файла отметки нет");
    assert_eq!(fake.lists().len(), 1, "один заход: тик во время захода, выключенная и только читаемая доски — ничего не спрашивали");
    assert_eq!(fs::read(dir.join("tickets.json")).unwrap(), board, "доска не тронута");
    let after = json(&dir);
    assert!(after["AutoExportSince"].is_string(), "отметка — в settings.json: {after}");
    // отметка — конец захода (последняя выгруженная и номера её минуты), а не начальная «неделя назад»
    assert_eq!(after["AutoExportSeen"], serde_json::json!([1]), "номера выгруженных: {after}");
    let since = chrono::DateTime::parse_from_rfc3339(after["AutoExportSince"].as_str().unwrap()).unwrap();
    assert!((since - changed).num_seconds().abs() < 60, "отметка — минута изменения выгруженной заявки: {since} против {changed}");
    for (name, value) in settings.as_object().unwrap() {
        if !name.starts_with("AutoExport") || name == "AutoExportClosed" || name == "AutoExportReach" {
            assert_eq!(&after[name], value, "поле {name} не тронуто");
        }
    }
    assert!(!app.dirty());
    for (what, app, dir) in [("выключена", &off, &off_dir), ("только чтение", &read_only, &ro_dir)] {
        assert_eq!(app.tray_tip(), HEAD, "{what}: подсказка прежняя");
        assert!(!dir.join(MARK_FILE).exists() && !dir.join("kb").exists(), "{what}: ничего не записано");
        assert_eq!(json(dir)["AutoExportSince"], serde_json::Value::Null, "{what}: отметки в settings.json нет");
    }
    assert_eq!(json(&off_dir)["AutoSyncAccount"], serde_json::json!(account), "выключена, но запись своя: учётная запись записана");
    assert!(
        !fs::read_to_string(ro_dir.join("settings.json")).unwrap().contains("AutoSyncAccount"),
        "доска только для чтения: settings.json не переписан"
    );
}

type Section = (&'static str, fn(&common::window::Jobs));

/// Разделы окна, что запускают заход по-настоящему: каждый сам по себе, итог — все упавшие разом.
fn window_sections(jobs: &common::window::Jobs) {
    let sections: [Section; 8] = [
        (
            "тик идёт в потоке, итог — в подсказку трея, выключенная и читаемая доски молчат",
            the_tick_runs_a_pass_and_the_line_lands_in_the_tray_tip,
        ),
        ("итог захода доходит до подсказки трея", tray_sink_gets_the_tip),
        ("период таймера автовыгрузки", timer_period_follows_the_settings),
        ("«Остановить» останавливает идущий заход", stop_ends_a_running_pass),
        ("settings.json не прочитан — прежние файлы целы", an_unread_settings_file_leaves_the_old_files_alone),
        ("отметка «неделя назад» записана до первого запроса, не по концу захода", the_start_mark_is_in_settings_before_the_pass_ends),
        ("отметка другой папки забыта и новая записана сразу", a_foreign_mark_is_replaced_by_a_week_back_one_at_start),
        ("выход записывает отметку захода, которую окно ещё не разобрало", the_mark_of_a_finished_pass_is_saved_at_exit),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(jobs))).is_err() {
            failed.push(what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна (причины — выше): {failed:?}");
}

fn the_mark_of_a_finished_pass_is_saved_at_exit(jobs: &common::window::Jobs) {
    // заход кончился и отдал отметку окну сообщением, а выход (трей → «Выход») наступил раньше, чем окно его разобрало: прежде
    // отметку писал сам поток — теперь её пишет окно, и выход (`finish`) разбирает пришедшее, иначе следующий запуск
    // начал бы с недели назад
    let fake = recent_ticket_fake();
    let (app, dir) = window_env("win-exit", true, true, &fake);
    assert!(app.auto_export_now(), "заход начат");
    // сообщение захода пришло (поток поставил окну задание), но окно его не выполняло — цикла событий уже нет
    wait_until("заход кончился и прислал итог", || !app.auto_export_running());
    assert!(!jobs.lock().unwrap().is_empty(), "итог захода в очереди окна");
    let seen = |dir: &Tmp| -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap()["AutoExportSeen"]
            .clone()
    };
    assert_eq!(seen(&dir), serde_json::json!([]), "проверка сама: до разбора в settings.json — отметка начала захода");
    app.finish();
    assert_eq!(seen(&dir), serde_json::json!([1]), "выход записал отметку конца захода");
    jobs.lock().unwrap().clear(); // задание окна после выхода никому не нужно
}

fn recent_ticket_fake() -> Fake {
    let changed = ticketboard::clock::now().fixed_offset() - chrono::Duration::days(2);
    Fake::new(vec![T::mine(1).at(changed)])
}

fn tray_sink_gets_the_tip(jobs: &common::window::Jobs) {
    // `on_tray_tip` — куда окно отдаёт подсказку трея, когда она меняется: заголовок, «\n» и строка итога; та же, что `tray_tip()`
    let fake = recent_ticket_fake();
    let (app, _dir) = window_env("win-sink", true, true, &fake);
    let tips = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = tips.clone();
    app.on_tray_tip(move |tip| sink.borrow_mut().push(tip.to_string()));
    assert!(tips.borrow().is_empty(), "до захода трею ничего не отдано");
    assert!(app.auto_export_now());
    pump_until(jobs, || !tips.borrow().is_empty());
    let got = tips.borrow().clone();
    assert_eq!(got.len(), 1, "одна подсказка на один заход: {got:?}");
    let line = got[0].strip_prefix(&format!("{HEAD}\n")).unwrap_or_else(|| panic!("заголовок и «\\n»: {:?}", got[0]));
    assert!(line.starts_with("база знаний: ") && plain(line).ends_with(", выгружено 1"), "{line}");
    assert_eq!(got[0], app.tray_tip(), "трею отдана та же подсказка, что показывает окно");
}

fn timer_period_follows_the_settings(_jobs: &common::window::Jobs) {
    // C# `ApplyAutoSync`/`ExportCanRun`: таймер идёт, пока автовыгрузка может идти, с периодом `max(1, минуты)`; иначе таймера нет
    let fake = recent_ticket_fake();
    let every = |tag: &str, owner: bool, on: bool, minutes: i32| window_env_every(tag, owner, on, minutes, &fake).0.auto_export_every();
    assert_eq!(every("every-5", true, true, 5), Some(Duration::from_secs(300)), "пять минут — раз в пять");
    assert_eq!(every("every-1", true, true, 1), Some(Duration::from_secs(60)), "минута — раз в минуту");
    assert_eq!(every("every-off", true, false, 5), None, "выключена — таймера нет");
    assert_eq!(every("every-zero", true, true, 0), None, "автообновление 0 — таймера нет");
    assert_eq!(every("every-ro", false, true, 5), None, "доска только для чтения — таймера нет");
    let (no_server, _dir) = window_env("every-no-client", true, true, &fake);
    no_server.use_client(None);
    assert_eq!(no_server.auto_export_every(), None, "сервера нет — таймера нет");
}

fn stop_ends_a_running_pass(jobs: &common::window::Jobs) {
    // выход (`stop_auto_export`): идущий заход бросает работу — ничего не записано, отметка стоит, итога в трее нет. «Отпустили»
    // карточку после остановки; что заход кончился, видно по тому, что новый тик снова принимается (замок свободен), а запись
    // файла и сдвиг отметки — состояние: они были бы к этому мигу, не будь остановки. Заявка одна и держится: карточки идут по
    // четыре разом, и вторая, не держанная, успевала записаться до остановки
    let fake = Fake::new(vec![T::mine(1).at(ticketboard::clock::now().fixed_offset() - chrono::Duration::days(2))]);
    fake.switch(|sw| sw.hold_card = 1);
    let (app, dir) = window_env("win-stop", true, true, &fake);
    assert!(app.auto_export_now());
    wait_until("заход дошёл до карточки", || fake.cards(1) > 0);
    app.stop_auto_export();
    fake.release();
    wait_until("заход кончился (замок свободен)", || app.auto_export_now());
    pump_until(jobs, || true);
    assert_eq!(app.tray_tip(), HEAD, "остановленный заход итога не пишет");
    let written = markdown_files(&dir.join("kb/tickets"));
    assert!(written.is_empty(), "ни одного файла заявки: {written:?}");
    let mark = mark_in(dir.path()).expect("отметка начала записана до запросов — в settings.json");
    assert_eq!(mark.since.date_naive(), (ticketboard::clock::now() - chrono::Duration::days(7)).date_naive(), "отметка не сдвинулась");
}

fn an_unread_settings_file_leaves_the_old_files_alone(_jobs: &common::window::Jobs) {
    // settings.json не прочитался (занят — на его месте папка; значение, которого прототип не понимает, — испорчен и отложен) —
    // настройки по умолчанию, автовыгрузка выключена, но это не «выключили»; перенос прежних файлов не делается и ничего не
    // удаляется: у C# отметка лежит в том же settings.json и остаётся в нём (проверка ведущего 4.5, А1-2)
    let mark =
        r#"{"folder": "", "account": "https://hd.example.ru|me", "reach": "Mine", "since": "2026-11-20T10:00:00+00:00", "seen": [5]}"#;
    let skip = r#"{"account": "https://hd.example.ru|me", "skip": [1, 2]}"#;
    for (what, unread) in [("испорчен", false), ("не прочитан", true)] {
        let dir = Tmp::new(&format!("win-unread-{unread}"));
        fs::write(dir.join("tickets.json"), "[]").unwrap();
        if unread {
            fs::create_dir(dir.join("settings.json")).unwrap();
        } else {
            fs::write(dir.join("settings.json"), r#"{"AutoExportClosed": true, "AutoExportReach": "Everything"}"#).unwrap();
        }
        fs::write(dir.join(MARK_FILE), mark).unwrap();
        fs::write(dir.join("autosync-rs.json"), skip).unwrap();
        let app = ticketboard::app::App::open(dir.path(), true).unwrap();
        assert_eq!(app.auto_export_every(), None, "{what}: по умолчанию — выключена");
        assert_eq!(fs::read_to_string(dir.join(MARK_FILE)).unwrap(), mark, "{what}: прежняя отметка не тронута и не перенесена");
        assert_eq!(fs::read_to_string(dir.join("autosync-rs.json")).unwrap(), skip, "{what}: прежние пропуски не тронуты");
        assert_eq!(mark_in(dir.path()), None, "{what}: в настройки ничего не перенесено");
    }
}

/// Заход, что стоит на карточке (сервер её держит): остановить, отпустить и дождаться, что заход кончился, не разбирая его итог.
fn end_held_pass(app: &ticketboard::app::App, fake: &Fake) {
    app.stop_auto_export();
    fake.release();
    wait_until("заход кончился (замок свободен)", || app.auto_export_now());
}

fn the_start_mark_is_in_settings_before_the_pass_ends(_jobs: &common::window::Jobs) {
    // C# `KeepMark(ExportMark.Start(...))` → `TrySave` сразу, до любого запроса: «неделя назад» не ползёт вперёд, если выход (трей,
    // выключение) пришёл посреди захода. Окно решает отметку и пишет `settings.json` до потока захода; заход держится на карточке
    // и не кончается — итог окну не отдан, а отметка уже на диске. Время запроса списка — та же минута
    let fake = Fake::new(vec![T::mine(1).at(ticketboard::clock::now().fixed_offset() - chrono::Duration::days(2))]);
    fake.switch(|sw| sw.hold_card = 1);
    let (app, dir) = window_env("win-start-mark", true, true, &fake);
    assert_eq!(mark_in(dir.path()), None, "до захода отметки нет");
    assert!(app.auto_export_now(), "заход начат");
    let mark = mark_in(dir.path());
    let week_ago = (ticketboard::clock::now() - chrono::Duration::days(7)).date_naive();
    let kb = dir.join("kb").display().to_string();
    let got = mark.as_ref().map(|m| (m.since.date_naive(), m.folder.clone(), m.reach, m.seen.clone()));
    let want = Some((week_ago, kb, ExportReach::Mine, Vec::<i32>::new()));
    let kept = got == want;
    end_held_pass(&app, &fake);
    assert!(
        kept,
        "сразу после начала захода в settings.json — отметка «неделя назад» (дата, папка, охват, пусто):\nждали {want:?}\nвышло {got:?}"
    );
}

fn a_foreign_mark_is_replaced_by_a_week_back_one_at_start(_jobs: &common::window::Jobs) {
    // отметка записана для другой папки: её не слушают (`AutoExport::new`), заход начинает неделей назад — и её тоже записывает сразу
    let fake = Fake::new(vec![T::mine(1).at(ticketboard::clock::now().fixed_offset() - chrono::Duration::days(2))]);
    fake.switch(|sw| sw.hold_card = 1);
    let (app, dir) = window_env("win-start-foreign", true, true, &fake);
    let mut settings = read_settings(dir.path()).0;
    put_mark(
        &mut settings,
        &Mark { folder: "другая папка".into(), reach: ExportReach::Mine, since: at(2026, 11, 25, 10, 0, 0), seen: vec![5] },
    );
    settings.save(dir.path()).unwrap();
    drop(app);
    let app = ticketboard::app::App::open(dir.path(), true).unwrap();
    app.use_client(Some(fake.client()));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, ..Options::default() });
    assert!(app.auto_export_now(), "заход начат");
    let got = mark_in(dir.path()).map(|m| (m.since.date_naive(), m.folder, m.seen));
    let week_ago = (ticketboard::clock::now() - chrono::Duration::days(7)).date_naive();
    let want = Some((week_ago, dir.join("kb").display().to_string(), Vec::<i32>::new()));
    end_held_pass(&app, &fake);
    assert_eq!(got, want, "чужая отметка заменена записанной сразу «неделей назад» для этой папки");
}

/// Все `.md` под папкой, любой глубины (нет папки — нет и файлов).
fn markdown_files(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .flat_map(|e| if e.path().is_dir() { markdown_files(&e.path()) } else { vec![e.path()] })
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect()
}

// =====================================================================================================================
// Отчёт захода: окно «База знаний» (1.5.0, проверка 8)
// =====================================================================================================================

fn closed_of(ax: &mut AutoExport) -> Part {
    ax.take_report().closed.expect("закрытая часть шла")
}

fn told(id: i32, new: bool) -> Written {
    Written { id, title: format!("Заявка {id}"), new }
}

#[test]
fn the_report_names_the_written_closed_tickets() {
    let env = Env::new("report", vec![T::mine(1).at(t0()), T::mine(2).at(t0() + min(1))]);
    let mut ax = env.export();
    env.line(&mut ax, now());
    let mut part = closed_of(&mut ax);
    part.written.sort_by_key(|w| w.id);
    let titles: Vec<String> = [1, 2].map(|id| env.fake.found(id).name).to_vec();
    assert_eq!(
        part.written,
        [Written { title: titles[0].clone(), ..told(1, true) }, Written { title: titles[1].clone(), ..told(2, true) }]
    );
    assert_eq!((part.error.as_str(), part.skipped, part.more), ("", 0, false));
    env.line(&mut ax, now() + min(5));
    assert_eq!(closed_of(&mut ax), Part::default(), "новых нет");
    env.fake.put(T::mine(1).at(t0() + min(9)));
    env.line(&mut ax, now() + min(10));
    assert_eq!(closed_of(&mut ax).written.iter().map(|w| (w.id, w.new)).collect::<Vec<_>>(), [(1, false)], "изменилась — обновлена");
}

#[test]
fn the_report_of_a_failed_pass_says_why_and_a_skipped_pass_has_none() {
    let env = Env::new("report-fail", vec![]);
    let mut ax = env.export();
    ax.pass(&dead(), now(), &AtomicBool::new(false), &fast());
    let first = closed_of(&mut ax);
    assert!(!first.error.is_empty() && first.written.is_empty(), "{first:?}");
    ax.pass(&dead(), now() + min(5), &AtomicBool::new(false), &fast());
    assert_eq!(closed_of(&mut ax), first, "та же беда — в отчёте снова, хоть в лог и не идёт");
    ax.pass(&env.fake.client(), now(), &AtomicBool::new(true), &fast());
    assert!(ax.take_report().closed.is_none(), "остановленный заход не отчитывается");
    let mut off = Env::new("report-off", vec![]);
    off.settings.auto_export_closed = false;
    let mut ax = off.export();
    ax.pass(&off.fake.client(), now(), &AtomicBool::new(false), &fast());
    assert!(ax.take_report().closed.is_none(), "выключена — не шла");
}

#[test]
fn the_report_of_a_portion_says_there_is_more() {
    let mut env = Env::new("report-more", (1..=31).map(|i| T::mine(i).at(t0() + sec(i as i64))).collect());
    env.settings.auto_export_reach = ExportReach::Closed;
    let mut ax = env.export();
    env.line(&mut ax, now());
    let report = ax.take_report();
    assert!(!report.everything, "зеркало закрытых — всё ещё закрытые");
    let part = report.closed.expect("закрытая часть шла");
    assert_eq!((part.written.len(), part.more), (30, true));
    // «Все заявки, и открытые» — в отчёте это сказано: закрытыми их не назвать
    env.settings.auto_export_reach = ExportReach::All;
    let mut ax = env.export();
    env.line(&mut ax, now());
    assert!(ax.take_report().everything);
}
