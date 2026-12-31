//! Форма «Ответить…» (1.14.0) для проверок `reply_app` и следующих за ней: поддельный Интрасервис, который принимает запись и ведёт
//! себя, как настоящий (`Changed` не тот — 409, записал — статус, переписка и `Changed` другие), придерживает ответы и врёт, когда велят;
//! доска над ним; шаги человека в форме. Подключается `#[path = "common/reply_kit.rs"] mod kit;` рядом с `mod common;` и `mod look;`.
//! Люди и заявки придуманы.
//!
//! Главное — счёт записей: `puts` сверяет, сколько их дошло, сразу, а `run` — ещё раз для всех сценариев в самом конце: запись,
//! которую программа послала позже, чем проверка смотрела, краснит файл и называет сценарий.

#![allow(dead_code)]

use crate::common::window::{Headless, Jobs, Windows};
use crate::common::{Reply, Written, no_writes, serve_paths, writes};
use crate::look;

use serde_json::{Value, json};
use slint::platform::{Clipboard, EventLoopProxy, Platform, WindowAdapter};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::board::parse_tickets;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;
use ticketboard::settings::{Settings, read_settings};
use ticketboard::{MainWindow, ReplyData};

pub const ME: &str = "Я Сам";
pub const REQUESTER: &str = "Петрова Анна";
pub const COLLEAGUE: &str = "Кузнецова Ольга";
/// Пароль учётной записи: ему не место ни в окне, ни в журнале.
pub const PASSWORD: &str = "пароль-Ё-42";

/// Заявки доски: обе «В работе»; третья карточка — без номера.
pub const A: i32 = 702180;
pub const B: i32 = 702181;
pub const PLAIN: i32 = 5;

pub const OPENED: i32 = 31;
pub const WORK: i32 = 32;
/// Без комментария не примут.
pub const CANCELLED: i32 = 33;
pub const DONE: i32 = 29;
pub const WAITS: i32 = 38;

pub const WAITS_NAME: &str = "Ожидание ответа пользователя";

fn status_name(id: i32) -> &'static str {
    match id {
        OPENED => "Открыта",
        WORK => "В работе",
        CANCELLED => "Отменена",
        DONE => "Выполнена",
        WAITS => WAITS_NAME,
        _ => "?",
    }
}

fn directory() -> Value {
    let one = |id: i32| json!({"Id": id, "Name": status_name(id), "IsFixed": id == DONE, "IsFinal": id == CANCELLED, "IsCommentRequired": id == CANCELLED});
    [OPENED, WORK, CANCELLED, WAITS, DONE].into_iter().map(one).collect()
}

// ---------- часы ----------

/// На сколько часы окна ушли вперёд настоящих, мс: паузы в минуты и часы проходят сразу.
static AHEAD: AtomicU64 = AtomicU64::new(0);

/// Окно без экрана (`window.rs`), чьи часы проверка может перевести вперёд.
struct Clocked(Headless);

impl Platform for Clocked {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        self.0.create_window_adapter()
    }
    fn duration_since_start(&self) -> Duration {
        self.0.start.elapsed() + Duration::from_millis(AHEAD.load(SeqCst))
    }
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        self.0.new_event_loop_proxy()
    }
    fn set_clipboard_text(&self, text: &str, which: Clipboard) {
        self.0.set_clipboard_text(text, which);
    }
    fn clipboard_text(&self, which: Clipboard) -> Option<String> {
        self.0.clipboard_text(which)
    }
}

/// Перевести часы окна: таймеры, чей срок вышел, срабатывают здесь же.
pub fn pass_time(ms: u64) {
    AHEAD.fetch_add(ms, SeqCst);
    slint::platform::update_timers_and_animations();
}

// ---------- сервер ----------

/// Чем сервер отвечает на запись.
#[derive(Clone)]
pub enum Put {
    /// Как настоящий: `Changed` не тот — 409, иначе записал.
    Honest,
    /// Отказал и ничего не записал.
    Refuse(u16, &'static str),
    /// Записал, а ответ — ошибка: узнать об этом можно, только перечитав.
    Lost,
    /// Ошибка, и ничего не записано.
    Nowhere,
    /// Ошибка; статус сменился, а слова пропали.
    StatusOnly,
}

#[derive(Clone)]
pub struct Ticket {
    /// Как у сервера — может быть и с переводом строки.
    pub name: String,
    pub status: i32,
    pub changed: String,
    /// Свежие сверху.
    pub life: Vec<Value>,
    /// Куда можно перевести; None — сервер прав не прислал.
    pub rights: Option<Vec<i32>>,
    /// Заявитель и исполнители — полными именами.
    pub creator: String,
    pub executors: String,
}

type Meddle = Box<dyn FnOnce(&World) + Send>;

pub struct World {
    /// Как пользователя зовут на сервере.
    pub me: Mutex<String>,
    pub tickets: Mutex<BTreeMap<i32, Ticket>>,
    pub put: Mutex<Put>,
    /// Что успели сделать с заявкой другие, пока запись шла: выполняется, когда она пришла, до её разбора.
    pub meddle: Mutex<Option<Meddle>>,
    /// Не отвечают, пока начало здесь: «GET» — любое чтение, «PUT» — запись, путь — он.
    holds: Mutex<Vec<String>>,
    /// Отвечают этим кодом, пока начало пути здесь.
    errors: Mutex<Vec<(String, u16)>>,
}

/// Время записи — разное у каждой, даже в одну секунду.
fn stamp() -> String {
    static N: AtomicUsize = AtomicUsize::new(1);
    let part = N.fetch_add(1, SeqCst);
    format!("{}.{part:06}", ticketboard::clock::now().format("%Y-%m-%dT%H:%M:%S"))
}

/// Запись переписки: `day` — число декабря (давняя), 0 — сейчас.
pub fn event(day: u32, who: &str, text: &str, public: bool, status: i32) -> Value {
    let date = if day == 0 { stamp() } else { format!("2026-12-{day:02}T10:05:33.25") };
    let id = if who == ME { 7 } else { 9 };
    let mut e = json!({"Date": date, "Editor": who, "EditorId": id, "StatusId": status, "IsPublic": public});
    if !text.is_empty() {
        e["Comments"] = text.into();
    }
    e
}

fn number(text: &str) -> i32 {
    text.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

impl World {
    fn new() -> World {
        let ticket = |n: i32, name: &str| Ticket {
            name: name.into(),
            status: WORK,
            changed: "2026-12-10T15:54:43.460865".into(),
            life: vec![
                event(10, REQUESTER, &format!("Не печатает {n}"), true, WORK),
                event(9, COLLEAGUE, "", true, WORK),
                event(8, COLLEAGUE, "Посмотрю завтра", false, OPENED),
            ],
            rights: Some(vec![OPENED, CANCELLED, DONE, WAITS]),
            creator: REQUESTER.into(),
            executors: ME.into(),
        };
        World {
            me: Mutex::new(ME.into()),
            tickets: Mutex::new(BTreeMap::from([(A, ticket(A, "Принтер\r\nна складе")), (B, ticket(B, "Сканер в архиве"))])),
            put: Mutex::new(Put::Honest),
            meddle: Mutex::default(),
            holds: Mutex::default(),
            errors: Mutex::default(),
        }
    }

    /// Ещё одна моя открытая заявка на сервере, которой на доске нет.
    pub fn add(&self, n: i32, name: &str) {
        let mut all = self.tickets.lock().unwrap();
        let ticket = Ticket { name: name.into(), ..all[&A].clone() };
        all.insert(n, ticket);
    }

    /// Поправить заявку; `Changed` не трогает.
    pub fn edit(&self, n: i32, change: impl FnOnce(&mut Ticket)) {
        change(self.tickets.lock().unwrap().get_mut(&n).unwrap());
    }

    pub fn ticket(&self, n: i32) -> Ticket {
        self.tickets.lock().unwrap()[&n].clone()
    }

    /// В заявке написали: и переписка, и `Changed`.
    pub fn say(&self, n: i32, who: &str, text: &str) {
        self.edit(n, |t| {
            t.life.insert(0, event(0, who, text, true, t.status));
            t.changed = stamp();
        });
    }

    /// Статус сменили без слов.
    pub fn turn(&self, n: i32, status: i32) {
        self.edit(n, |t| {
            t.status = status;
            t.life.insert(0, event(0, COLLEAGUE, "", true, status));
            t.changed = stamp();
        });
    }

    pub fn answers(&self, put: Put) {
        *self.put.lock().unwrap() = put;
    }

    /// Не отвечать на такие запросы, пока не `release`.
    pub fn hold(&self, what: &str) {
        self.holds.lock().unwrap().push(what.into());
    }

    pub fn release(&self) {
        self.holds.lock().unwrap().clear();
    }

    /// Отпустить только такие.
    pub fn let_through(&self, what: &str) {
        self.holds.lock().unwrap().retain(|h| h != what);
    }

    /// Такие чтения отвечают ошибкой, пока не `mend`.
    pub fn break_down(&self, path: &str, code: u16) {
        self.errors.lock().unwrap().push((path.into(), code));
    }

    pub fn mend(&self) {
        self.errors.lock().unwrap().clear();
    }

    fn held(&self, method: &str, path: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        let stands = || self.holds.lock().unwrap().iter().any(|h| h == method || path.starts_with(h.as_str()));
        while stands() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn task(&self, n: i32, t: &Ticket) -> Value {
        json!({"Id": n, "Name": t.name, "StatusId": t.status, "StatusName": status_name(t.status), "Creator": t.creator, "CreatorId": 9,
            "Executors": t.executors, "ExecutorIds": "7", "Created": "2026-12-08T09:00:00", "Changed": t.changed, "Description": "Описание"})
    }

    fn read(&self, path: &str) -> Reply {
        if path.starts_with("/api/fence") {
            return Reply::new(404, "text/plain", "");
        }
        self.held("GET", path);
        if let Some((_, code)) = self.errors.lock().unwrap().iter().find(|(p, _)| path.starts_with(p.as_str())) {
            return Reply::new(*code, "text/plain; charset=utf-8", "сервер прилёг");
        }
        if path.starts_with("/api/user?getcurrentuserinfo") {
            return Reply::json(&json!({"Id": 7, "Name": *self.me.lock().unwrap()}).to_string());
        }
        if path.starts_with("/api/taskstatus") {
            return Reply::json(&directory().to_string());
        }
        let ticket = |n: i32| self.tickets.lock().unwrap().get(&n).cloned();
        if let Some(n) = path.strip_prefix("/api/task/").map(number) {
            let Some(t) = ticket(n) else { return Reply::new(404, "text/plain", "") };
            let mut card = json!({"Task": self.task(n, &t)});
            if let Some(to) = t.rights.filter(|_| path.contains("usertaskrights")) {
                card["Rights"] = json!({"ToStatuses": to.iter().map(|id| json!({"Id": id})).collect::<Vec<_>>()});
            }
            return Reply::json(&card.to_string());
        }
        if let Some(n) = path.split("/api/tasklifetime?taskid=").nth(1).map(number) {
            let life = ticket(n).map_or(Vec::new(), |t| t.life);
            let page =
                json!({"TaskLifetimes": life, "Statuses": directory(), "Paginator": {"Count": life.len(), "Page": 1, "PageCount": 1}});
            return Reply::json(&page.to_string());
        }
        if path.starts_with("/api/task?") {
            let tasks: Vec<Value> = self.tickets.lock().unwrap().iter().map(|(n, t)| self.task(*n, t)).collect();
            let pages = json!({"Count": tasks.len(), "Page": 1, "PageCount": 1, "HasNextPage": false});
            return Reply::json(&json!({"Tasks": tasks, "Statuses": directory(), "Paginator": pages}).to_string());
        }
        Reply::new(404, "text/plain", "")
    }

    /// Записать, как настоящий: статус, запись переписки (сервер хранит разметку), другой `Changed`.
    fn apply(&self, n: i32, body: &Value, words: bool) {
        self.edit(n, |t| {
            if let Some(status) = body["StatusId"].as_i64() {
                t.status = status as i32;
            }
            let text =
                body["Comment"].as_str().filter(|_| words).map(|c| format!("<p>{}</p>", c.replace('\n', "<br />"))).unwrap_or_default();
            t.life.insert(0, event(0, ME, &text, body["IsPrivateComment"] != json!(true), t.status));
            t.changed = stamp();
        });
    }

    fn write(&self, w: &Written) -> Reply {
        let meddle = self.meddle.lock().unwrap().take();
        if let Some(meddle) = meddle {
            meddle(self);
        }
        self.held("PUT", &w.path);
        let n = w.path.strip_prefix("/api/task/").map_or(0, number);
        let body: Value = serde_json::from_str(&w.body).unwrap_or(Value::Null);
        let Some(changed) = self.tickets.lock().unwrap().get(&n).map(|t| t.changed.clone()) else {
            return Reply::new(404, "text/plain", "");
        };
        let failed = || Reply::json_with(500, r#"{"Message":"Сбой записи"}"#);
        let put = self.put.lock().unwrap().clone();
        match put {
            Put::Refuse(code, why) => Reply::json_with(code, &json!({"Message": why}).to_string()),
            Put::Nowhere => failed(),
            Put::Honest if body["Changed"].as_str().is_some_and(|c| c != changed) => {
                Reply::json_with(409, r#"{"Message":"Заявка изменена другим пользователем"}"#)
            }
            Put::Honest => {
                self.apply(n, &body, true);
                Reply::json("{}")
            }
            Put::Lost => {
                self.apply(n, &body, true);
                failed()
            }
            Put::StatusOnly => {
                self.apply(n, &body, false);
                failed()
            }
        }
    }
}

trait JsonWith {
    fn json_with(code: u16, body: &str) -> Reply;
}

impl JsonWith for Reply {
    fn json_with(code: u16, body: &str) -> Reply {
        Reply::new(code, "application/json; charset=utf-8", body)
    }
}

/// Круг до сервера по новому соединению: запросы, что программа отправила раньше, успели дойти.
fn fence(url: &str) {
    let host = url.trim_start_matches("http://").trim_end_matches('/');
    let mut s = TcpStream::connect(host).unwrap();
    s.write_all(format!("GET /api/fence HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
    let mut answer = Vec::new();
    let _ = s.read_to_end(&mut answer);
}

/// Ещё один такой же сервер (другой адрес в «Настройках»): адрес и записи, что до него дошли.
pub fn another_server() -> (String, Arc<Mutex<Vec<Written>>>) {
    let world = Arc::new(World::new());
    let (reads, takes) = (world.clone(), world);
    let (url, _) = serve_paths(move |path| reads.read(path));
    let written = writes(&url, move |w| takes.write(w));
    LEDGER.with(|l| {
        l.borrow_mut()
            .push(Account { name: "другой сервер".into(), url: url.clone(), written: written.clone(), told: Rc::default() })
    });
    (url, written)
}

// ---------- сценарии ----------

/// Записи одного сервера и сколько их насчитала проверка.
struct Account {
    name: String,
    url: String,
    written: Arc<Mutex<Vec<Written>>>,
    told: Rc<Cell<usize>>,
}

thread_local! {
    static LEDGER: RefCell<Vec<Account>> = const { RefCell::new(Vec::new()) };
    static WINDOWS: RefCell<Option<Windows>> = const { RefCell::new(None) };
}

pub type Scenario = (&'static str, fn(&Jobs));

/// Один `#[test]` на файл: платформа окна ставится раз; каждый сценарий под `catch_unwind`, упавший не прячет следующий. В самом конце —
/// ещё раз счёт записей всех сценариев: сколько их насчитала проверка, столько и дошло.
pub fn run(scenarios: &[Scenario]) {
    let (windows, jobs): (Windows, Jobs) = Default::default();
    let platform = Headless { windows: windows.clone(), start: Instant::now(), jobs: jobs.clone() };
    crate::common::window::stand_on_day();
    slint::platform::set_platform(Box::new(Clocked(platform))).unwrap();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows));
    // `REPLY=часть имени` — только эти сценарии: круг при работе
    let only = std::env::var("REPLY").unwrap_or_default();
    let mut failed = Vec::new();
    for &(name, scenario) in scenarios.iter().filter(|(name, _)| name.contains(&only)) {
        let (start, counted) = (Instant::now(), LEDGER.with(|l| l.borrow().len()));
        if catch_unwind(AssertUnwindSafe(|| scenario(&jobs))).is_err() {
            eprintln!("УПАЛ: {name}");
            failed.push(name.to_string());
            LEDGER.with(|l| l.borrow_mut().truncate(counted)); // до счёта он мог и не дойти
        }
        jobs.lock().unwrap().clear(); // ответы закрытой программы
        eprintln!("{} мс: {name}", start.elapsed().as_millis());
    }
    let count = scenarios.len();
    LEDGER.with(|l| {
        for a in l.borrow().iter() {
            fence(&a.url);
            let came = a.written.lock().unwrap().len();
            if came != a.told.get() {
                failed.push(format!("{}: после проверки дошли ещё записи — {came} вместо {}", a.name, a.told.get()));
            }
        }
    });
    assert!(failed.is_empty(), "упали сценарии ({} из {count}): {failed:#?}", failed.len());
}

// ---------- доска ----------

pub fn key(n: i32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

pub struct Env {
    pub app: App,
    pub jobs: Jobs,
    pub world: Arc<World>,
    pub url: String,
    pub dir: PathBuf,
    /// Папка базы знаний.
    pub base: PathBuf,
    written: Arc<Mutex<Vec<Written>>>,
    seen: Arc<Mutex<Vec<String>>>,
    told: Rc<Cell<usize>>,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.world.release();
        let _ = self.app.window.hide();
        let _ = self.app.capture.hide();
        let _ = self.app.finder.hide();
        let _ = self.app.centre.hide();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Разрешено отвечать; поверх — `settings`.
pub fn boot(name: &str, jobs: &Jobs, settings: Value) -> Env {
    boot_as(name, jobs, settings, true)
}

pub fn boot_as(name: &str, jobs: &Jobs, settings: Value, owner: bool) -> Env {
    boot_with(name, jobs, settings, owner, Duration::from_secs(20))
}

/// `within` — срок ответа на запись.
pub fn boot_with(name: &str, jobs: &Jobs, settings: Value, owner: bool, within: Duration) -> Env {
    boot_cards(name, jobs, settings, owner, within, ME, &|_| {})
}

/// То же, а пользователя на сервере зовут `me`, и карточки доски (первые две — `A` и `B`) поправляет `patch`; заявитель и исполнители
/// на сервере — те же, что на карточке.
pub fn boot_cards(name: &str, jobs: &Jobs, settings: Value, owner: bool, within: Duration, me: &str, patch: &dyn Fn(&mut [Value])) -> Env {
    static N: AtomicUsize = AtomicUsize::new(0);
    let world = Arc::new(World::new());
    let (reads, takes) = (world.clone(), world.clone());
    let (url, seen) = serve_paths(move |path| reads.read(path));
    let written = writes(&url, move |w| takes.write(w));
    let dir = std::env::temp_dir().join(format!("tb-rs-reply-{name}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let base = dir.join("my-base");
    let mut cards: Vec<Value> = [(A, "Принтер"), (B, "Сканер")]
        .into_iter()
        .map(|(n, title)| json!({"Id": key(n), "Title": title, "Status": "InProgress", "IntraserviceId": n, "ExternalStatus": "В работе", "Url": format!("https://hd/Task/View/{n}")}))
        .collect();
    cards.push(json!({"Id": key(PLAIN), "Title": "Своё дело", "Status": "InProgress"}));
    patch(&mut cards);
    *world.me.lock().unwrap() = me.into();
    for (n, card) in [A, B].into_iter().zip(&cards) {
        world.edit(n, |t| {
            t.creator = card["Creator"].as_str().unwrap_or(REQUESTER).into();
            t.executors = card["Executors"].as_str().unwrap_or(me).into();
        });
    }
    std::fs::write(dir.join("tickets.json"), Value::from(cards).to_string()).unwrap();
    let mut all = json!({"IntraserviceBaseUrl": url, "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA", "AutoSyncMinutes": 15,
        "KnowledgeDir": base.display().to_string(), "KnowledgeOpenTickets": false, "KnowledgeGitPush": false, "AutoExportClosed": false,
        "CheckUpdates": false, "AllowIntraserviceWrite": true});
    for (k, v) in settings.as_object().expect("settings — объект") {
        all[k] = v.clone();
    }
    std::fs::write(dir.join("settings.json"), all.to_string()).unwrap();
    let app = App::open(&dir, owner).unwrap();
    let client = move |url: &str, login: &str| Client::new(url, login, PASSWORD, Duration::from_secs(20)).with_write_timeout(within);
    app.use_client_maker(move |s: &Settings| (!s.base_url.trim().is_empty()).then(|| client(&s.base_url, &s.login)));
    app.use_client(Some(client(&url, "me")));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });
    app.use_clipboard(|_| true);
    // не настоящий буфер: на Windows в нём бывает картинка соседней проверки или человека
    app.use_pasted(|| ticketboard::clipboard::Pasted::Text);
    // панель сама ничего не читает: запросы — только формы и того, что попросит проверка
    app.use_panel_pause(Duration::from_secs(1_000_000_000));
    app.use_preview_delay(Duration::ZERO);
    app.use_palette_pause(Duration::ZERO);
    app.use_notify(|_| true);
    app.window.show().unwrap();
    app.window.window().set_size(PhysicalSize::new(1280, 720));
    slint::platform::update_timers_and_animations();
    let told: Rc<Cell<usize>> = Rc::default();
    let test = name.to_string();
    LEDGER.with(|l| l.borrow_mut().push(Account { name: test, url: url.clone(), written: written.clone(), told: told.clone() }));
    Env { app, jobs: jobs.clone(), world, url, dir, base, written, seen, told }
}

/// Настройки, как их сохраняет окно «Настройки»: изменить, записать, применить.
pub fn apply(e: &Env, change: impl FnOnce(&mut Settings)) {
    let mut s = read_settings(&e.dir).0;
    change(&mut s);
    s.clone().save(&e.dir).unwrap();
    e.app.apply_settings(s);
}

/// Разрешить или запретить отвечать.
pub fn allow(s: &mut Settings, on: bool) {
    s.kept.insert("AllowIntraserviceWrite".into(), on.into());
}

impl Env {
    pub fn w(&self) -> &MainWindow {
        &self.app.window
    }

    // ----- сервер

    /// Все запросы по порядку; запись — «PUT /api/task/N».
    pub fn paths(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|p| !p.starts_with("/api/fence")).cloned().collect()
    }

    /// Чтений карточки с правами: ими форма открывается и сверяется.
    pub fn looks(&self) -> usize {
        self.paths().iter().filter(|p| p.contains("usertaskrights")).count()
    }

    pub fn arrived(&self) -> usize {
        self.written.lock().unwrap().len()
    }

    /// Ровно столько записей дошло до сервера за весь сценарий; все они — с методом PUT. Возвращает путь и тело каждой.
    #[track_caller]
    pub fn puts(&self, n: usize, what: &str) -> Vec<(String, Value)> {
        self.turn();
        fence(&self.url);
        self.turn();
        let all = self.written.lock().unwrap().clone();
        self.told.set(all.len());
        assert_eq!(all.len(), n, "{what}: записей в Интрасервис. Дошло: {all:#?}{}", self.dump());
        assert!(all.iter().all(|w| w.method == "PUT"), "{what}: записи — только PUT: {all:#?}");
        all.iter().map(|w| (w.path.clone(), serde_json::from_str(&w.body).expect("тело записи — json"))).collect()
    }

    // ----- ожидание

    /// Выполнить, что потоки уже прислали окну.
    pub fn turn(&self) {
        let pending = std::mem::take(&mut *self.jobs.lock().unwrap());
        for job in pending {
            job();
        }
        slint::platform::update_timers_and_animations();
    }

    #[track_caller]
    pub fn wait(&self, what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(6);
        loop {
            no_writes();
            self.turn();
            if done() {
                return self.drawn();
            }
            assert!(Instant::now() < until, "не дождались: {what}{}", self.dump());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Slint создаёт то, что стоит за условием (форму, вопрос), и берёт фокус, только когда окно рисуют: на экране это следующий кадр,
    /// а здесь — обход элементов.
    fn drawn(&self) {
        let _ = look::inputs(self.w());
        slint::platform::update_timers_and_animations();
    }

    /// Что видно и что спрошено — для сообщения упавшей проверки.
    pub fn dump(&self) -> String {
        let (w, r) = (self.w(), self.r());
        format!(
            "\n  форма {}: «{}», «{}», статус «{}», читает {}, занята {}, не прочитана {}, строка «{}»\n  текст «{}», выбран {}, кнопка «{}» — {}\n  под заголовком панели «{}», вопрос {}: «{}» «{}»\n  запросы: {:#?}",
            if w.get_reply_open() { "открыта" } else { "закрыта" },
            r.heading,
            r.title,
            r.status,
            r.loading,
            r.busy,
            r.failed,
            r.note,
            w.get_reply_text(),
            r.chosen,
            r.button,
            if r.enabled { "нажимается" } else { "недоступна" },
            w.get_sync_message(),
            if w.get_dialog_open() { "открыт" } else { "закрыт" },
            w.get_dialog_heading(),
            w.get_dialog_text(),
            self.paths()
        )
    }

    // ----- доска

    pub fn select(&self, n: i32) {
        self.w().invoke_select(key(n).into());
        slint::platform::update_timers_and_animations();
    }

    /// В какой колонке карточка: 0 «Входящие», 1 «В работе», 2 «Ждёт ответа», 3 «Готово»; -1 — нет на доске.
    pub fn column(&self, n: i32) -> i32 {
        let number = format!("#{n}");
        self.w().get_columns().iter().position(|c| c.cards.iter().any(|c| c.number == number.as_str())).map_or(-1, |i| i as i32)
    }

    /// Карточка на доске.
    #[track_caller]
    pub fn card(&self, n: i32) -> ticketboard::CardData {
        let number = format!("#{n}");
        let columns = self.w().get_columns();
        let found = columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>()).find(|c| c.number == number.as_str());
        found.unwrap_or_else(|| panic!("карточки #{n} нет на доске"))
    }

    /// Колонка и статус Интрасервиса карточки, как они записаны на диск.
    #[track_caller]
    pub fn saved(&self, n: i32) -> (ticketboard::board::Status, String) {
        let all = parse_tickets(&std::fs::read_to_string(self.dir.join("tickets.json")).unwrap()).unwrap();
        let t = all.into_iter().find(|t| t.intraservice_id == Some(n)).unwrap_or_else(|| panic!("карточки #{n} нет в tickets.json"));
        (t.status, t.external_status.unwrap_or_default())
    }

    /// Переписка панели — на экран (⟳ у её заголовка).
    #[track_caller]
    pub fn read_panel(&self) {
        self.w().invoke_refresh_comments();
        self.wait("переписка в панели", || self.w().get_comments().row_count() > 0);
    }

    pub fn journal(&self) -> String {
        std::fs::read_to_string(self.dir.join("errors.log")).unwrap_or_default()
    }

    // ----- форма

    pub fn r(&self) -> ReplyData {
        self.w().get_reply()
    }

    pub fn is_open(&self) -> bool {
        self.w().get_reply_open()
    }

    /// Нажать «Ответить…»: форма на экране сразу.
    #[track_caller]
    pub fn press_reply(&self, n: i32) {
        self.select(n);
        self.w().invoke_open_reply();
        assert!(self.is_open(), "«Ответить…» у #{n} открывает форму сразу, не дожидаясь сервера{}", self.dump());
        self.drawn();
    }

    /// Открыть и дождаться, пока заявка прочитана.
    #[track_caller]
    pub fn open(&self, n: i32) {
        self.press_reply(n);
        self.loaded();
    }

    #[track_caller]
    pub fn loaded(&self) {
        self.wait("заявка в форме прочитана", || self.is_open() && !self.r().loading && !self.r().failed);
    }

    /// Набрать в поле: текст в нём другой, и форма об этом узнаёт.
    pub fn write(&self, text: &str) {
        self.w().set_reply_text(text.into());
        self.w().invoke_reply_edited(text.into());
    }

    pub fn statuses(&self) -> Vec<String> {
        self.w().get_reply_statuses().iter().map(|s| s.to_string()).collect()
    }

    #[track_caller]
    pub fn choose(&self, status: &str) {
        let all = self.statuses();
        let at = all.iter().position(|s| s == status).unwrap_or_else(|| panic!("в форме нет статуса «{status}»: {all:?}{}", self.dump()));
        self.w().invoke_reply_status(at as i32);
        assert_eq!(self.r().chosen, at as i32, "выбран «{status}»");
    }

    /// Название выбранного статуса; не менять — пусто.
    pub fn chosen(&self) -> String {
        usize::try_from(self.r().chosen).ok().and_then(|i| self.statuses().get(i).cloned()).unwrap_or_default()
    }

    /// Нажать кнопку отправки.
    pub fn press_send(&self) {
        self.w().invoke_reply_send();
    }

    /// То же, а кнопка перед этим — нажимается.
    #[track_caller]
    pub fn send(&self) {
        assert!(self.r().enabled, "кнопка отправки нажимается{}", self.dump());
        self.press_send();
    }

    /// Записи формы, свежие первыми: слова и «новая ли».
    pub fn records(&self) -> Vec<(String, bool)> {
        self.w().get_reply_records().iter().map(|r| (r.data.text.to_string(), r.fresh)).collect()
    }

    pub fn note(&self) -> String {
        self.r().note.to_string()
    }

    /// Всё, что программа сказала человеку: строка открытой формы, вопрос поверх доски, строка под заголовком панели.
    pub fn said(&self) -> String {
        let w = self.w();
        let mut all = vec![w.get_sync_message().to_string()];
        if self.is_open() {
            all.push(self.note());
        }
        if w.get_dialog_open() {
            all.push(format!("{} {}", w.get_dialog_heading(), w.get_dialog_text()));
        }
        all.join("\n")
    }

    /// Отправка кончилась: сказано об этом (`words`, без учёта регистра), и форма, если открыта, снова свободна.
    #[track_caller]
    pub fn told(&self, words: &str) {
        self.wait(&format!("сказано: «{words}»"), || {
            self.said().to_lowercase().contains(&words.to_lowercase()) && !(self.is_open() && (self.r().busy || self.r().loading))
        });
    }

    /// Запись дошла до сервера (он её держит).
    #[track_caller]
    pub fn on_its_way(&self, n: usize) {
        self.wait("запись дошла до сервера", || self.arrived() >= n);
    }

    /// Отправлено: форма закрылась, под заголовком панели — «отправлено 28.12 в 17:40».
    #[track_caller]
    pub fn sent(&self) {
        self.wait("отправлено: форма закрылась, в панели сказано", || {
            !self.is_open() && self.sent_line()
        });
    }

    /// Строка «отправлено ДД.ММ в ЧЧ:ММ» — с нынешним временем (или минутой раньше).
    pub fn sent_line(&self) -> bool {
        let line = self.w().get_sync_message().to_string();
        let at = |ago: i64| (ticketboard::clock::now() - chrono::Duration::seconds(ago)).format("отправлено %d.%m в %H:%M").to_string();
        line == at(0) || line == at(60)
    }
}
