//! Настройки, применённые на лету (карточка А2-2): `App::apply_settings` делает то же и в том же порядке, что `App.ApplySettings` и
//! `MainViewModel.ApplySettings` у C# (`App.xaml.cs` ~334-346, `MainViewModel.cs` ~99-145, `QuickCaptureViewModel.cs` ~39-44,
//! `SearchViewModel.cs` ~243-276), а заход, шедший во время записи, отбрасывается, когда он уже не про эти настройки
//! (`StillCurrent` в `MainViewModel.AutoSync.cs`, `StillExporting` в `MainViewModel.AutoExport.cs`, исход `Dropped`).
//!
//! Окно записало файл настроек до вызова (так делает окно А2-3): проверка кладёт новые настройки в `settings.json` сама и зовёт
//! `apply_settings`. Клиента из пароля DPAPI на Linux не собрать — `use_client_maker` подменяет сборку клиента (шов проверок, как
//! `use_client`). Таймер, клавиша и уведомление о ней живут в `main.rs` и без Windows не запускаются: проверяется то, чем `main.rs`
//! их кормит (`auto_every`, `hotkey()`, обратный вызов `on_settings_applied`).
//!
//! Заход «в пути» держит поддельный сервер: ответ придержан, настройки применены, ответ отпущен. «Ничего не случилось» у
//! автовыгрузки — через замок её состояния (`auto_every` ждёт, пока поток захода его отпустит) и короткое окно по часам; красным
//! такая проверка становится без ожидания, зелёной зря — только на очень медленной машине.
//!
//! Платформа Slint ставится один раз на процесс: окно — в одной проверке, её разделы идут под `catch_unwind`, упавшие называются
//! все разом.

mod common;

use common::window::{Jobs, conversation_text};
use common::{Reply, route_parallel};
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::autoexport::account_key;
use ticketboard::autosync::news::Note;
use ticketboard::board::{Ticket, parse_tickets};
use ticketboard::intraservice::Client;
use ticketboard::settings::{Settings, read_settings};

// ---------- мелочи ----------

fn key(n: i32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// Карточка в `tickets.json`: ключ по номеру, `extra` — лишние поля («,"AssignedToMe":true»).
fn card(n: i32, title: &str, status: &str, extra: &str) -> String {
    format!(r#"{{"Id":"{}","Title":"{title}","Status":"{status}","IntraserviceId":{n}{extra}}}"#, key(n))
}

/// Карточка без номера Интрасервиса: ключ по `n`, поля — `extra`.
fn plain(n: i32, title: &str, status: &str, extra: &str) -> String {
    format!(r#"{{"Id":"{}","Title":"{title}","Status":"{status}"{extra}}}"#, key(n))
}

/// Дата `days` дней назад по часам ПК — так, как её читает `tickets.json`.
fn days_ago(days: i64) -> String {
    (ticketboard::clock::now() - chrono::Duration::days(days)).to_rfc3339()
}

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        // на Linux в имени — «\\» и кавычка: путь, вставленный в JSON настроек, должен быть экранирован (на Windows в путях и так
        // обратные косые, а кавычку в имени Windows не разрешает)
        let odd = if cfg!(unix) { "-x\\y\"z" } else { "" };
        let path = std::env::temp_dir().join(format!("tb-settings-apply-{tag}-{}-{}{odd}", std::process::id(), N.fetch_add(1, SeqCst)));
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

#[track_caller]
fn until(jobs: &Jobs, what: &str, done: impl Fn() -> bool) {
    common::window::wait_for(jobs, what, Duration::from_secs(6), done);
}

/// Дать окну `d` по часам: потоки отвечают, таймеры идут. Только как запас после признака (замка захода, очереди ответов).
fn settle(jobs: &Jobs, d: Duration) {
    let end = Instant::now() + d;
    while Instant::now() < end {
        let pending = std::mem::take(&mut *jobs.lock().unwrap());
        for job in pending {
            job();
        }
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
    }
}

/// Заход автовыгрузки кончил и его итог уже в очереди окна (поток снимает «занято», отдав итог), а окно его ещё не разобрало:
/// очередь не трогаем. Не «очередь непуста» — в ней бывает и чужое, и тогда итог приходит уже после того, что проверка делает.
#[track_caller]
fn wait_for_the_export_answer_in_the_queue(app: &App) {
    let limit = Instant::now() + Duration::from_secs(6);
    while app.auto_export_running() {
        assert!(Instant::now() < limit, "заход автовыгрузки не кончил");
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---------- поддельный сервер ----------

const USER: &str = r#"{"Id":40800,"Name":"Иванов Иван Иванович"}"#;
const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":32,"Name":"В работе"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
const NO_LIFE: &str = r#"{"TaskLifetimes":[],"Paginator":{"Page":1,"PageCount":1}}"#;
const EMPTY_LIST: &str = r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#;
const NEW: &str = "2026-10-05T10:00:00";
const COMMENT_AT: &str = "2026-10-05T09:30:00";

/// Придержанный ответ: сервер взял запрос (`arrived`) и ждёт, пока проверка скажет `release`.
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

#[derive(Default)]
struct World {
    /// Мои открытые: (номер, название).
    list: Vec<(i32, String)>,
    /// История по номеру (тело ответа).
    lives: HashMap<i32, String>,
    /// Ближайший запрос списка «мои открытые» (заход автообновления) ждёт.
    hold_list: Option<Arc<Gate>>,
    /// Ближайший запрос справочника статусов (заход автовыгрузки) ждёт.
    hold_status: Option<Arc<Gate>>,
    /// `Executors` в ответе «карточка по номеру» (пусто — поля нет).
    executors: String,
    /// Строки (JSON через запятую) в ответе списка «изменённые с даты» — их читает автовыгрузка; пусто — список пуст.
    changed: String,
}

type Seen = Arc<Mutex<Vec<String>>>;

fn path_of(head: &str) -> &str {
    head.split(' ').nth(1).unwrap_or("")
}

fn id_after(path: &str, marker: &str) -> i32 {
    let rest = path.split(marker).nth(1).unwrap_or("");
    rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// История: записи свежими сверху — (дата, автор, номер автора, текст).
fn life(events: &[(&str, &str, i32, &str)]) -> String {
    let items: Vec<String> = events
        .iter()
        .map(|(at, who, id, text)| format!(r#"{{"Date":"{at}","Editor":"{who}","EditorId":{id},"Comments":"{text}"}}"#))
        .collect();
    format!(r#"{{"TaskLifetimes":[{}],"Paginator":{{"Page":1,"PageCount":1}}}}"#, items.join(","))
}

fn serve() -> (String, Seen, Arc<Mutex<World>>) {
    let world = Arc::new(Mutex::new(World::default()));
    let w = world.clone();
    let (url, seen) = route_parallel(move |path| {
        let is_list = path.starts_with("/api/task?") && !path.contains("ChangedMoreThan") && !path.contains("search=");
        let gate = {
            let mut w = w.lock().unwrap();
            if is_list {
                w.hold_list.take()
            } else if path == "/api/taskstatus" {
                w.hold_status.take()
            } else {
                None
            }
        };
        if let Some(gate) = gate {
            gate.held();
        }
        let w = w.lock().unwrap();
        match path {
            "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
            "/api/taskstatus" => Reply::json(STATUSES),
            p if p.starts_with("/api/tasklifetime?") => Reply::json(w.lives.get(&id_after(p, "taskid=")).map_or(NO_LIFE, String::as_str)),
            p if p.starts_with("/api/task/") => {
                let id = id_after(p, "/api/task/");
                let executors = if w.executors.is_empty() { String::new() } else { format!(r#","Executors":"{}""#, w.executors) };
                Reply::json(&format!(r#"{{"Task":{{"Id":{id},"Name":"Заявка {id}","StatusName":"Открыта"{executors}}}}}"#))
            }
            p if p.starts_with("/api/task?") && p.contains("ChangedMoreThan") && !w.changed.is_empty() => Reply::json(&format!(
                r#"{{"Tasks":[{}],"Statuses":[{{"Id":28,"Name":"Закрыта"}}],"Paginator":{{"Count":1,"Page":1,"PageCount":1}}}}"#,
                w.changed
            )),
            p if p.starts_with("/api/task?") && p.contains("ChangedMoreThan") => Reply::json(EMPTY_LIST),
            p if p.starts_with("/api/task?") && p.contains("search=") => Reply::json(
                r#"{"Tasks":[{"Id":700001,"Name":"Принтер не печатает","StatusId":28},{"Id":700002,"Name":"Принтер в бухгалтерии","StatusId":28}],
                "Statuses":[{"Id":28,"Name":"Закрыта"}],"Paginator":{"Count":2,"Page":1,"PageCount":1}}"#,
            ),
            p if p.starts_with("/api/task?") => {
                let items: Vec<String> = w
                    .list
                    .iter()
                    .map(|(id, name)| format!(r#"{{"Id":{id},"Name":"{name}","StatusName":"Открыта","Changed":"{NEW}"}}"#))
                    .collect();
                Reply::json(&format!(
                    r#"{{"Tasks":[{}],"Paginator":{{"Count":{n},"Page":1,"PageCount":1}}}}"#,
                    items.join(","),
                    n = items.len()
                ))
            }
            _ => Reply::new(404, "text/plain", "мимо"),
        }
    });
    (url, seen, world)
}

fn count(seen: &Seen, prefix: &str) -> usize {
    seen.lock().unwrap().iter().filter(|h| path_of(h).starts_with(prefix)).count()
}

/// Запросы списка «мои открытые» (автообновление): не поиск и не выгрузка по дате.
fn my_lists(seen: &Seen) -> usize {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|h| {
            let p = path_of(h);
            p.starts_with("/api/task?") && !p.contains("ChangedMoreThan") && !p.contains("search=")
        })
        .count()
}

fn whoami(seen: &Seen) -> usize {
    count(seen, "/api/user?getcurrentuserinfo=true")
}

// ---------- окно на доске ----------

#[derive(Default)]
struct Opts {
    tickets: Vec<String>,
    /// Минуты автообновления; None — пять.
    minutes: Option<i32>,
    export: bool,
    /// `AutoSyncSkipIds` (и учётная запись этого сервера при них).
    skip: Option<Vec<i32>>,
    /// Отметка автовыгрузки в `settings.json` (нужна выгрузка и учётная запись: ставится вместе с `skip`).
    mark: bool,
    /// `LastSearch` в `settings.json`: номера сервиса, типа, фильтра и статуса, «один статус».
    last_search: bool,
}

struct Env {
    app: App,
    dir: Tmp,
    url: String,
    seen: Seen,
    world: Arc<Mutex<World>>,
    jobs: Jobs,
    notes: Rc<RefCell<Vec<Note>>>,
    /// Что спросил шов сборки клиента: (адрес, логин) по порядку вызовов.
    made: Rc<RefCell<Vec<(String, String)>>>,
}

fn account_of(url: &str, login: &str) -> String {
    account_key(&Settings { base_url: url.into(), login: login.into(), ..Settings::default() })
}

impl Env {
    fn open(tag: &str, jobs: &Jobs, o: Opts) -> Env {
        let (url, seen, world) = serve();
        let dir = Tmp::new(tag);
        fs::write(dir.join("tickets.json"), format!("[{}]", o.tickets.join(","))).unwrap();
        let kb = serde_json::to_string(&dir.join("kb").display().to_string()).unwrap();
        let export = if o.export { format!(r#","AutoExportClosed":true,"KnowledgeDir":{kb}"#) } else { String::new() };
        let skip = o.skip.as_ref().map_or(String::new(), |ids| {
            format!(
                r#","AutoSyncSkipIds":{},"AutoSyncAccount":{}"#,
                serde_json::to_string(ids).unwrap(),
                serde_json::to_string(&account_of(&url, "me")).unwrap()
            )
        });
        let mark = if o.mark {
            format!(
                r#","AutoExportSince":"2026-11-20T10:00:00+00:00","AutoExportSeen":[3],"AutoExportDir":{kb},"AutoExportMarkReach":"Mine""#
            )
        } else {
            String::new()
        };
        let last = if o.last_search {
            r#","LastSearch":{"Words":"принтер","Status":"One","StatusId":31,"ServiceId":5,"TypeId":6,"SavedFilterId":7}"#
        } else {
            ""
        };
        // свои выключатели 1.1.0 (открытые в базу, git) — выключены: здесь сверяется `ApplySettings` C#, у которого их нет;
        // заход по открытым проверяют tests/autoexport_open.rs и tests/settings_knowledge.rs
        let settings = format!(
            r#"{{"AutoSyncMinutes":{},"IntraserviceBaseUrl":"{url}","IntraserviceLogin":"me","IntraservicePasswordProtected":"AQAA","KnowledgeOpenTickets":false,"KnowledgeGitPush":false{export}{skip}{mark}{last}}}"#,
            o.minutes.unwrap_or(5)
        );
        fs::write(dir.join("settings.json"), settings).unwrap();
        let app = App::open(dir.path(), true).unwrap();
        app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
        let made = Rc::new(RefCell::new(Vec::new()));
        let sink = made.clone();
        app.use_client_maker(move |s: &Settings| {
            sink.borrow_mut().push((s.base_url.clone(), s.login.clone()));
            (!s.base_url.trim().is_empty()).then(|| Client::new(&s.base_url, &s.login, "p", Duration::from_secs(10)))
        });
        app.use_export_options(ticketboard::export::run::Options { vanish_wait: Duration::ZERO, ..Default::default() });
        let notes = Rc::new(RefCell::new(Vec::new()));
        let sink = notes.clone();
        app.use_notify(move |note| {
            sink.borrow_mut().push(note.clone());
            true
        });
        Env { app, dir, url, seen, world, jobs: jobs.clone(), notes, made }
    }

    fn with(&self, change: impl FnOnce(&mut World)) {
        change(&mut self.world.lock().unwrap());
    }

    /// Так делает окно «Настройки»: новые настройки — в файл, потом `apply_settings`. Исходные — из файла (в них прежняя учётная
    /// запись `AutoSyncAccount`: окно её не меняет).
    fn apply(&self, change: impl FnOnce(&mut Settings)) -> Settings {
        let mut s = read_settings(self.dir.path()).0;
        change(&mut s);
        s.clone().save(self.dir.path()).unwrap();
        self.app.apply_settings(s.clone());
        s
    }

    /// Заход автообновления: начат и применён (в заголовке — итог).
    #[track_caller]
    fn pass(&self) {
        self.app.window.set_sync_state("".into());
        assert!(self.app.auto_sync_now(), "заход автообновления начат");
        until(&self.jobs, "итог захода в заголовке окна", || !self.app.window.get_sync_state().is_empty());
    }

    fn state(&self) -> String {
        self.app.window.get_sync_state().to_string()
    }

    fn file(&self) -> Vec<Ticket> {
        self.app.save_now();
        parse_tickets(&fs::read_to_string(self.dir.join("tickets.json")).unwrap()).unwrap()
    }

    fn on_disk(&self) -> Settings {
        read_settings(self.dir.path()).0
    }

    fn marked(&self) -> bool {
        let s = self.on_disk();
        s.auto_export_since.is_some() || s.auto_export_seen.is_some() || s.auto_export_dir.is_some() || s.auto_export_mark_reach.is_some()
    }

    fn hint(&self, column: usize) -> String {
        self.app.window.get_columns().row_data(column).expect("колонка есть").hint.to_string()
    }

    fn cards(&self, column: usize) -> Vec<ticketboard::CardData> {
        self.app.window.get_columns().row_data(column).expect("колонка есть").cards.iter().collect()
    }

    /// Строка итога автовыгрузки в подсказке трея («» — её нет): после «Заявки — входящих…» и, если есть, строки перегруза
    /// (подсказка C#: `App.xaml.cs` 206-209).
    fn export_line(&self) -> String {
        let tip = self.app.tray_tip();
        let mut lines = tip.lines();
        let head = lines.next().unwrap_or("");
        assert!(head.starts_with("Заявки — входящих"), "подсказка начинается как у C#: «{tip}»");
        let rest: Vec<&str> = lines.collect();
        let rest = if rest.first() == Some(&"«В работе» больше лимита") { &rest[1..] } else { &rest[..] };
        rest.join("\n")
    }

    /// Заход автовыгрузки начат и дошёл до итога в подсказке трея.
    #[track_caller]
    fn export_pass(&self) {
        assert!(self.app.auto_export_now(), "заход автовыгрузки начат");
        until(&self.jobs, "строка итога автовыгрузки в подсказке трея", || {
            !self.export_line().is_empty()
        });
    }

    /// Дать потоку захода автовыгрузки кончить и отнести ответ окну: `auto_every` ждёт замка состояния автовыгрузки, пока заход его
    /// держит; ответ после замка — в очередь, ему даётся короткое окно по часам.
    fn let_the_export_thread_end(&self) {
        let _ = self.app.auto_every();
        settle(&self.jobs, Duration::from_millis(300));
    }
}

fn keys(app: &App, column: usize) -> Vec<String> {
    app.window.get_columns().row_data(column).expect("колонка есть").cards.iter().map(|c| c.key.to_string()).collect()
}

/// Окно «Поиск»: условия и список после быстрого поиска (Enter в поле доски) и справочники, что читаются в фоне.
#[track_caller]
fn searched(env: &Env) {
    env.app.window.invoke_server_search("принтер".into());
    until(&env.jobs, "список поиска", || env.app.finder.get_rows().row_count() == 2 && !env.app.finder.get_busy());
    until(&env.jobs, "справочники окна поиска", || env.app.finder.get_status_choices().row_count() > 3);
}

// =====================================================================================================================
// 1. Клиент, «кто я»
// =====================================================================================================================

fn the_client_is_replaced_by_the_new_settings(jobs: &Jobs) {
    // C# `HttpIntraserviceClient.From(settings)` → `MainViewModel.ApplySettings(client)`: после сохранения запросы идут новому
    // серверу; клиента собирают из НОВЫХ настроек, один раз
    let env = Env::open("client", jobs, Opts::default());
    let (other_url, other_seen, _) = serve();
    env.apply(|s| {
        s.base_url = other_url.clone();
        s.login = "другой".into();
    });
    assert_eq!(*env.made.borrow(), vec![(other_url.clone(), "другой".to_string())], "клиента собрали один раз, из новых настроек");
    env.pass();
    assert_eq!(my_lists(&other_seen), 1, "заход пошёл на новый сервер: {:?}", other_seen.lock().unwrap());
    assert_eq!(my_lists(&env.seen), 0, "прежний сервер не спрашивали: {:?}", env.seen.lock().unwrap());
}

/// Что `main.rs` берёт у приложения для уведомления «Интрасервис по http» при запуске и после каждого применения настроек
/// (`App.xaml.cs` `WarnIfInsecure` ~444-448: клиент есть и адрес `http://` — предупреждение, иначе ничего).
fn the_http_note_follows_the_client_and_the_address(jobs: &Jobs) {
    let note = Some(("Интрасервис по http".to_string(), "Пароль передаётся открытым текстом. Лучше адрес https://".to_string()));
    let env = Env::open("http-note", jobs, Opts::default());
    assert!(env.url.starts_with("http://"), "поддельный сервер — по http: {}", env.url);
    assert_eq!(env.app.base_url(), env.url, "адрес из сохранённых настроек");
    assert!(env.app.has_client(), "адрес, логин и пароль есть — клиент есть");
    assert_eq!(ticketboard::tray::http_note(env.app.has_client(), &env.app.base_url()), note, "клиент и http — предупреждение");

    env.apply(|s| s.base_url = "https://helpdesk.example/".into());
    assert_eq!(env.app.base_url(), "https://helpdesk.example/", "после применения — новый адрес");
    assert!(env.app.has_client());
    assert_eq!(ticketboard::tray::http_note(env.app.has_client(), &env.app.base_url()), None, "https — без предупреждения");

    env.apply(|s| s.base_url = String::new());
    assert_eq!(env.app.base_url(), "", "адрес стёрт — пусто");
    assert!(!env.app.has_client(), "адреса нет — клиента нет");
    assert_eq!(ticketboard::tray::http_note(env.app.has_client(), &env.app.base_url()), None, "клиента нет — без предупреждения");

    env.apply(|s| s.base_url = "http://other.example".into());
    assert_eq!(env.app.base_url(), "http://other.example", "новый адрес по http");
    assert!(env.app.has_client(), "клиент снова есть");
    assert_eq!(ticketboard::tray::http_note(env.app.has_client(), &env.app.base_url()), note, "клиент и http — предупреждение снова");
}

fn without_an_address_the_api_is_off_after_the_save(jobs: &Jobs) {
    // `From` → null: адреса нет — API выключено; автообновление не идёт, таймеру нечего делать
    let env = Env::open("api-off", jobs, Opts::default());
    assert!(env.app.auto_every().is_some(), "до сохранения таймер нужен");
    env.apply(|s| s.base_url = String::new());
    assert!(!env.app.auto_sync_now(), "адреса нет — заход не начат");
    assert_eq!(env.app.auto_every(), None, "адреса нет — таймер не нужен");
    assert_eq!(env.seen.lock().unwrap().len(), 0, "сервер не спрашивали");
}

fn who_am_i_is_asked_again_by_the_sync_after_every_save(jobs: &Jobs) {
    // `_me = null` всегда, не только при смене учётной записи
    let env = Env::open("me-sync", jobs, Opts::default());
    env.pass();
    env.pass();
    assert_eq!(whoami(&env.seen), 1, "«кто я» — раз за запуск: {:?}", env.seen.lock().unwrap());
    env.apply(|s| s.wip_limit = 9); // учётная запись та же
    env.pass();
    assert_eq!(whoami(&env.seen), 2, "после сохранения спросили заново, хотя учётная запись та же");
}

fn who_am_i_is_asked_again_by_the_export_after_every_save(jobs: &Jobs) {
    // `_me` один на автообновление и автовыгрузку: сброс касается и выгрузки
    let env = Env::open("me-export", jobs, Opts { export: true, ..Opts::default() });
    let pass_done = |n: usize| {
        let seen = env.seen.clone();
        until(jobs, "заход автовыгрузки дошёл до списка", move || {
            count(&seen, "/api/task?") >= n && count(&seen, "/api/taskstatus") >= n
        });
    };
    assert!(env.app.auto_export_now(), "первый заход начат");
    pass_done(1);
    env.let_the_export_thread_end();
    assert!(env.app.auto_export_now(), "второй заход начат");
    pass_done(2);
    env.let_the_export_thread_end();
    assert_eq!(whoami(&env.seen), 1, "«кто я» — раз за запуск: {:?}", env.seen.lock().unwrap());
    env.apply(|s| s.wip_limit = 9);
    assert!(env.app.auto_export_now(), "третий заход начат");
    pass_done(3);
    env.let_the_export_thread_end();
    assert_eq!(whoami(&env.seen), 2, "после сохранения выгрузка спросила «кто я» заново");
}

// =====================================================================================================================
// 2. Учётная запись: «была моей», пропуски, отметка выгрузки — только при её смене
// =====================================================================================================================

fn marked_board(tag: &str, jobs: &Jobs) -> Env {
    let env = Env::open(
        tag,
        jobs,
        Opts {
            tickets: vec![card(101, "Заявка", "Inbox", r#","AssignedToMe":true"#)],
            export: true,
            skip: Some(vec![7]),
            mark: true,
            ..Opts::default()
        },
    );
    // исходное состояние — в самой проверке: без него «забыто» ничего не доказывало бы
    assert_eq!(env.file()[0].assigned_to_me, Some(true), "карточка была моей");
    assert_eq!(env.on_disk().auto_sync_skip_ids, Some(vec![7]), "пропуски записаны");
    assert!(env.marked(), "отметка выгрузки записана");
    env
}

fn a_changed_account_forgets_what_belonged_to_the_old_one(jobs: &Jobs) {
    // `MainViewModel.ApplySettings`: AutoSyncAccount != AccountKey и AutoSyncAccount не null → AssignedToMe = null у всех,
    // AutoSyncSkipIds = null, ForgetExport(); потом AutoSyncAccount = AccountKey и TrySave (адрес задан)
    let env = marked_board("account-forget", jobs);
    env.apply(|s| s.login = "другой".into());
    assert_eq!(env.file()[0].assigned_to_me, None, "«была моей» забыто");
    let on_disk = env.on_disk();
    assert_eq!(on_disk.auto_sync_skip_ids, None, "пропуски забыты и записаны");
    assert!(!env.marked(), "отметка выгрузки забыта и записана");
    assert_eq!(on_disk.auto_sync_account, Some(account_of(&env.url, "другой")), "новая учётная запись записана в настройки");
}

fn a_save_of_the_same_account_forgets_nothing(jobs: &Jobs) {
    // тот же адрес и логин (меняется, например, лимит «В работе») — ничего из учётной записи не забывается. Смотрим на память, а не
    // на settings.json: файл перед применением пишет сама проверка (как окно) — он ничего не доказал бы. Память видна по
    // следующим заходам: пропуски — какую заявку заход добавил, «была моей» — уведомление о переданной, отметка — с какого дня
    // выгрузка спрашивает.
    let env = marked_board("account-same", jobs);
    env.with(|w| w.list = vec![(7, "Седьмая".into()), (8, "Восьмая".into())]);
    env.apply(|s| s.wip_limit = 9);
    env.pass();
    let ids: Vec<Option<i32>> = env.file().iter().map(|t| t.intraservice_id).collect();
    assert!(ids.contains(&Some(8)) && !ids.contains(&Some(7)), "пропуски в памяти целы: 7 не вернули, 8 добавили — {ids:?}");
    assert!(env.notes.borrow().iter().any(|n| n.text.contains("#101")), "«была моей» в памяти цела: о переданной 101 сказано");
    env.export_pass();
    let asked = env.seen.lock().unwrap().iter().find(|h| h.contains("ChangedMoreThan=")).cloned().unwrap_or_default();
    assert!(asked.contains("ChangedMoreThan=2026-11-2"), "отметка в памяти цела: выгрузка спросила с неё, а не с недели назад: {asked}");
    assert_eq!(env.on_disk().auto_sync_account, Some(account_of(&env.url, "me")), "учётная запись прежняя");
}

fn an_account_change_restarts_the_export_from_a_week_ago(jobs: &Jobs) {
    // порядок `ApplySettings`: отметка забыта (`ForgetExport`) раньше, чем состояние выгрузки строится заново — иначе оно
    // подхватило бы отметку прежней учётной записи и первый заход пошёл бы с неё, а не с недели назад
    let env = marked_board("account-mark-order", jobs);
    env.apply(|s| s.login = "другой".into());
    env.export_pass();
    let since = env.on_disk().auto_export_since.expect("заход поставил отметку");
    assert!(
        since >= ticketboard::clock::now().to_utc() - chrono::Duration::days(8),
        "отметка новая (неделя назад или позже), не старая: {since}"
    );
}

fn the_stamp_is_not_saved_while_the_address_is_empty(jobs: &Jobs) {
    // `if (IntraserviceBaseUrl.Trim().Length > 0) TrySave`: адреса нет — в памяти забыто, на диск учётную запись не пишут (иначе
    // непрочитанный при запуске settings.json затёрся бы настройками по умолчанию)
    let env = marked_board("account-no-url", jobs);
    env.apply(|s| s.base_url = String::new());
    assert_eq!(env.file()[0].assigned_to_me, None, "«была моей» забыто и без адреса");
    assert_eq!(env.on_disk().auto_sync_account, Some(account_of(&env.url, "me")), "без адреса учётную запись на диск не пишут");
}

// =====================================================================================================================
// 3. Пороги, лимит, возраст, отбор
// =====================================================================================================================

fn the_wip_limit_hint_follows_the_setting(jobs: &Jobs) {
    let env = Env::open("wip", jobs, Opts::default());
    assert_eq!(env.hint(1), "лимит 5", "до сохранения — по умолчанию");
    env.apply(|s| s.wip_limit = 9);
    assert_eq!(env.hint(1), "лимит 9", "подпись «лимит N» у «В работе»");
}

fn the_overdue_days_recolour_the_cards(jobs: &Jobs) {
    // `TicketRules.OverdueDays` + `foreach t.RefreshAge()`: карточка четыре дня в «В работе» — просрочена при 3 днях, не при 10
    let aged = plain(1, "Старая", "InProgress", &format!(r#","StatusChangedAt":"{}""#, days_ago(4)));
    let env = Env::open("overdue", jobs, Opts { tickets: vec![aged], ..Opts::default() });
    assert_eq!(env.cards(1)[0].age_state, 2, "три дня по умолчанию — четыре дня просрочены");
    env.apply(|s| s.overdue_days = 10);
    assert_eq!(env.cards(1)[0].age_state, 0, "десять дней — четыре дня не просрочены");
    env.apply(|s| s.overdue_days = 4);
    assert_eq!(env.cards(1)[0].age_state, 2, "четыре дня — просрочена");
}

fn the_hide_done_days_refresh_the_done_column(jobs: &Jobs) {
    // `HideDoneDays` + `RefreshFilters`: подпись «скрыты >N д» и сами скрытые «Готово»: выполнена 5 дней назад
    let done = plain(2, "Давно", "Done", &format!(r#","CompletedAt":"{}","StatusChangedAt":"{}""#, days_ago(5), days_ago(5)));
    let env = Env::open("hide-done", jobs, Opts { tickets: vec![done], ..Opts::default() });
    assert_eq!((env.hint(3), env.cards(3).len()), ("скрыты >7 д".to_string(), 1), "семь дней по умолчанию — пять дней видна");
    env.apply(|s| s.hide_done_days = 3);
    assert_eq!((env.hint(3), env.cards(3).len()), ("скрыты >3 д".to_string(), 0), "три дня — пять дней скрыта");
    env.apply(|s| s.hide_done_days = 30);
    assert_eq!((env.hint(3), env.cards(3).len()), ("скрыты >30 д".to_string(), 1), "тридцать — снова видна");
}

fn the_hotkey_of_the_new_settings_is_reported(jobs: &Jobs) {
    // `HotkeyText`: main.rs регистрирует клавишу и подпись быстрого добавления по `App::hotkey`
    let env = Env::open("hotkey", jobs, Opts::default());
    assert_eq!(env.app.hotkey(), "Ctrl+Alt+Space");
    env.apply(|s| s.hotkey = "Ctrl+Shift+K".into());
    assert_eq!(env.app.hotkey(), "Ctrl+Shift+K");
}

// =====================================================================================================================
// 4. Переписка в памяти, выгрузка выключена / не может идти
// =====================================================================================================================

fn the_open_conversation_is_read_again_after_a_save(jobs: &Jobs) {
    // `_commentCache.Clear()` всегда, `LoadComments(SelectedTicket)`: переписка выбранной карточки — заново, хотя она ещё «свежа»
    let env = Env::open("conversation", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Первый ответ")]));
    });
    env.app.window.invoke_select(key(101).into());
    until(jobs, "переписка в панели", || conversation_text(&env.app.window).contains("Первый ответ"));
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Второй ответ")]));
    });
    env.apply(|s| s.wip_limit = 9);
    until(jobs, "новая переписка в панели", || conversation_text(&env.app.window).contains("Второй ответ"));
}

fn switching_the_export_off_forgets_the_mark_and_saves(jobs: &Jobs) {
    // `!AutoExportClosed && AutoExportSince != null` → ForgetExport() + TrySave
    let env = marked_board("export-off", jobs);
    env.apply(|s| s.auto_export_closed = false);
    assert!(!env.marked(), "отметка забыта и записана в settings.json");
}

fn a_save_with_the_export_on_keeps_its_mark(jobs: &Jobs) {
    // обратная сторона: выгрузка осталась включена — отметка та же
    let env = marked_board("export-on", jobs);
    env.apply(|s| s.auto_export_reach = ticketboard::export::closed::ExportReach::Mine);
    env.export_pass(); // отметка в памяти — по тому, с какого дня заход спрашивает
    let asked = env.seen.lock().unwrap().iter().find(|h| h.contains("ChangedMoreThan=")).cloned().unwrap_or_default();
    assert!(asked.contains("ChangedMoreThan=2026-11-2"), "выгрузка включена — отметка на месте: {asked}");
}

fn an_export_that_cannot_run_clears_the_tray_line(jobs: &Jobs) {
    // `!ExportCanRun` (автообновление 0 минут) → StopExportPass(), AutoExportState = ""
    let env = Env::open("line-zero", jobs, Opts { export: true, ..Opts::default() });
    env.export_pass();
    assert!(env.export_line().starts_with("база знаний:"), "итог захода в подсказке: {:?}", env.app.tray_tip());
    env.apply(|s| s.auto_sync_minutes = 0);
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "выгрузка идти не может — строки в подсказке нет");
}

fn an_export_without_a_client_clears_the_tray_line(jobs: &Jobs) {
    // `ExportCanRun` требует и адрес: клиента нет — то же
    let env = Env::open("line-no-client", jobs, Opts { export: true, ..Opts::default() });
    env.export_pass();
    env.apply(|s| s.base_url = String::new());
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "клиента нет — строки в подсказке нет");
}

fn an_export_that_still_can_run_keeps_the_tray_line(jobs: &Jobs) {
    let env = Env::open("line-keep", jobs, Opts { export: true, ..Opts::default() });
    env.export_pass();
    let line = env.export_line();
    env.apply(|s| s.wip_limit = 9);
    assert_eq!(env.export_line(), line, "выгрузка может идти — строка на месте");
}

fn the_timer_input_follows_the_new_settings(jobs: &Jobs) {
    // `ApplyAutoSync`: период — `max(1, минуты)` минут, пока что-то может идти; нечему идти — таймера нет (main.rs создаёт его
    // заново по `auto_every` и ставит первый тик через 15 с — без Windows не проверить)
    let env = Env::open("timer", jobs, Opts::default());
    assert_eq!(env.app.auto_every(), Some(Duration::from_secs(300)));
    env.apply(|s| s.auto_sync_minutes = 2);
    assert_eq!(env.app.auto_every(), Some(Duration::from_secs(120)), "две минуты — раз в две");
    env.apply(|s| s.auto_sync_minutes = 0);
    assert_eq!(env.app.auto_every(), None, "ноль — таймера нет");
    env.apply(|s| {
        s.auto_sync_minutes = 0;
        s.auto_export_closed = true;
    });
    assert_eq!(env.app.auto_every(), None, "ноль минут — и выгрузка не идёт: таймера нет");
    assert_eq!(env.app.auto_export_every(), None, "выгрузке на нуле минут идти нельзя");
    env.apply(|s| s.auto_sync_minutes = 3);
    assert_eq!(env.app.auto_every(), Some(Duration::from_secs(180)), "снова три минуты");
    assert_eq!(env.app.auto_export_every(), Some(Duration::from_secs(180)), "выгрузка включена — её период тот же");
}

fn the_title_is_cleared_when_the_sync_is_switched_off(jobs: &Jobs) {
    // `ApplyAutoSync`: минуты ≤ 0 → заголовок «» (прежнее «обновлено» уже ни к чему)
    let env = Env::open("title", jobs, Opts::default());
    env.pass();
    assert!(!env.state().is_empty());
    env.apply(|s| s.wip_limit = 9);
    assert!(!env.state().is_empty(), "сохранили лимит — «обновлено» остаётся");
    env.apply(|s| s.auto_sync_minutes = 0);
    assert_eq!(env.state(), "", "автообновление выключено — заголовок пуст");
}

// =====================================================================================================================
// 5. Обратный вызов main.rs
// =====================================================================================================================

fn the_host_is_told_once_per_save_after_the_apps_own_part(jobs: &Jobs) {
    let env = Env::open("host", jobs, Opts::default());
    let told: Rc<RefCell<Vec<(i64, String, String)>>> = Rc::default();
    let (sink, weak) = (told.clone(), env.app.window.as_weak());
    env.app.on_settings_applied(move |s: &Settings| {
        // к этому часу доска уже по новым настройкам: подпись «лимит N» — часть собственной работы приложения
        let hint = weak.upgrade().unwrap().get_columns().row_data(1).unwrap().hint.to_string();
        sink.borrow_mut().push((s.wip_limit, s.hotkey.clone(), hint));
    });
    assert!(told.borrow().is_empty(), "пока ничего не сохраняли — не звали");
    env.apply(|s| {
        s.wip_limit = 9;
        s.hotkey = "Ctrl+Shift+K".into();
    });
    assert_eq!(
        *told.borrow(),
        vec![(9, "Ctrl+Shift+K".to_string(), "лимит 9".to_string())],
        "один вызов, новые настройки, доска уже новая"
    );
    assert_eq!(env.app.hotkey(), "Ctrl+Shift+K");
    env.apply(|s| s.wip_limit = 3);
    assert_eq!(told.borrow().len(), 2, "каждое сохранение — один вызов");
    assert_eq!(told.borrow()[1].0, 3);
}

// =====================================================================================================================
// 6. Разбор ссылок — по новому шаблону сразу
// =====================================================================================================================

fn the_link_parser_uses_the_new_pattern_at_once(jobs: &Jobs) {
    // `IntraserviceLinkParser` читает шаблон на каждый разбор: сохранили — следующее добавление уже по нему
    let env = Env::open("parser", jobs, Opts::default());
    let add = |text: &str| {
        env.app.show_capture();
        env.app.capture.set_text(text.into());
        env.app.capture.invoke_edited(text.into());
        env.app.capture.invoke_accepted();
    };
    add("ID=654321 принтер");
    assert_eq!(env.file()[0].intraservice_id, None, "по шаблону по умолчанию номера в тексте нет");
    env.apply(|s| s.id_pattern = r"ID=(\d{4,8})".into());
    add("ID=654321 принтер");
    let numbers: Vec<Option<i32>> = env.file().iter().map(|t| t.intraservice_id).collect();
    assert!(numbers.contains(&Some(654321)), "по новому шаблону номер найден: {numbers:?}");
}

// =====================================================================================================================
// 7. Поиск: забывается только при смене учётной записи
// =====================================================================================================================

fn the_search_is_forgotten_when_the_account_changes(jobs: &Jobs) {
    // `SearchViewModel.ApplySettings`: учётная запись сменилась — списки, справочники и результаты забыты
    let env = Env::open("search-account", jobs, Opts::default());
    searched(&env);
    env.apply(|s| s.login = "другой".into());
    assert_eq!(env.app.finder.get_rows().row_count(), 0, "результаты забыты");
    assert_eq!(env.app.finder.get_status_choices().row_count(), 3, "справочник статусов забыт — остались «Любой», «Закрытые», «Открытые»");
}

fn the_search_is_kept_when_only_other_settings_change(jobs: &Jobs) {
    // S6: учётная запись та же (лимит «В работе», хоткей…) — результаты и справочники на месте (прежний `use_client` забывал их
    // безусловно)
    let env = Env::open("search-same", jobs, Opts::default());
    searched(&env);
    let statuses = env.app.finder.get_status_choices().row_count();
    let asked = count(&env.seen, "/api/taskstatus");
    env.apply(|s| s.wip_limit = 9);
    assert_eq!(env.app.finder.get_rows().row_count(), 2, "результаты на месте");
    assert_eq!(env.app.finder.get_status_choices().row_count(), statuses, "справочник на месте");
    assert_eq!(count(&env.seen, "/api/taskstatus"), asked, "справочник заново не читали");
}

fn a_preview_in_its_pause_ends_with_the_reason_when_the_client_goes(jobs: &Jobs) {
    // C# `SearchViewModel.cs` ~628-705: без клиента просмотр не остаётся «читаю заявку…» — в нём причина. Учётная запись та же
    // (адрес и логин прежние, пароль стёрт — клиента нет), поиск не забыт; пауза просмотра кончилась уже без клиента
    let env = Env::open("preview-no-client", jobs, Opts::default());
    searched(&env);
    env.app.use_preview_delay(Duration::from_millis(400));
    env.app.finder.invoke_select(0);
    assert!(env.app.finder.get_preview_busy(), "проверка сама: в паузе просмотр занят");
    env.app.use_client_maker(|_: &Settings| None);
    env.apply(|s| s.wip_limit = 9);
    assert_eq!(env.app.finder.get_rows().row_count(), 2, "проверка сама: учётная запись та же — список на месте");
    let until = Instant::now() + Duration::from_secs(5);
    while env.app.finder.get_preview_busy() && Instant::now() < until {
        settle(jobs, Duration::from_millis(20));
    }
    assert!(!env.app.finder.get_preview_busy(), "пауза кончилась, клиента нет — просмотр не остаётся «читаю заявку…»");
    assert_eq!(env.app.finder.get_preview_text().to_string(), "API не настроен: трей → Настройки…", "в просмотре — причина");
}

fn the_last_search_loses_the_ids_of_the_old_account(jobs: &Jobs) {
    // `SearchViewModel.ApplySettings`: учётная запись сменилась — в `LastSearch` номера сервиса, типа, фильтра и статуса — 0,
    // «один статус» — «любой», слова остаются; записано в settings.json
    use ticketboard::search::SearchStatus;
    let env = Env::open("last-search-account", jobs, Opts { last_search: true, ..Opts::default() });
    let before = env.on_disk().last_search.expect("LastSearch прочитан");
    assert_eq!((before.service_id, before.type_id, before.saved_filter_id, before.status_id), (5, 6, 7, 31), "исходные номера");
    assert_eq!(before.status, SearchStatus::One);
    env.apply(|s| s.login = "другой".into());
    env.pass(); // заход пишет настройки из памяти: файл — то, что в памяти, а не то, что записал сам `apply`
    let f = env.on_disk().last_search.expect("LastSearch на месте");
    assert_eq!((f.service_id, f.type_id, f.saved_filter_id, f.status_id), (0, 0, 0, 0), "номера прежнего сервера забыты и записаны");
    assert_eq!(f.status, SearchStatus::Any, "«один статус» стал «любым»");
    assert_eq!(f.words, "принтер", "слова остались");
}

fn the_last_search_is_kept_when_only_other_settings_change(jobs: &Jobs) {
    let env = Env::open("last-search-same", jobs, Opts { last_search: true, ..Opts::default() });
    let before = env.on_disk().last_search;
    env.apply(|s| s.wip_limit = 9);
    env.pass(); // заход пишет настройки из памяти: файл — то, что в памяти
    assert_eq!(env.on_disk().last_search, before, "учётная запись та же — условия поиска не тронуты");
}

// =====================================================================================================================
// 8. Заход, что шёл во время записи
// =====================================================================================================================

/// Заход автообновления начат и ждёт ответа сервера со списком (в списке — заявка 101, которой на доске нет).
fn sync_pass_in_flight(tag: &str, jobs: &Jobs) -> (Env, Arc<Gate>) {
    let env = Env::open(tag, jobs, Opts { skip: Some(vec![]), ..Opts::default() });
    let gate = Arc::new(Gate::default());
    env.with(|w| {
        w.list = vec![(101, "Новая".into())];
        w.hold_list = Some(gate.clone());
    });
    assert!(env.app.auto_sync_now(), "заход начат");
    until(jobs, "сервер взял запрос списка", || gate.arrived.load(SeqCst));
    (env, gate)
}

/// Ответ отпущен, окно применило (или отбросило) его: ждём, пока память захода вернётся окну — её возвращает только разбор
/// ответа. Не по очереди окна: в ней бывает и чужое (тогда проверки шли до ответа, а последняя падала — раз в 6 прогонов).
#[track_caller]
fn release_and_deliver(env: &Env, gate: &Gate) {
    assert!(env.app.auto_sync_running(), "заход ждёт сервер");
    gate.release.store(true, SeqCst);
    until(&env.jobs, "ответ захода разобран окном (память захода вернулась)", || {
        !env.app.auto_sync_running()
    });
}

fn a_sync_pass_is_dropped_when_the_account_changed(jobs: &Jobs) {
    // `StillCurrent`: учётная запись другая — итог захода не применяется (данные не той учётной записи)
    let (env, gate) = sync_pass_in_flight("drop-sync-account", jobs);
    assert_eq!(whoami(&env.seen), 1, "заход спросил «кто я»");
    env.apply(|s| s.login = "другой".into());
    env.app.window.set_sync_state("".into());
    // ответ разобран окном, когда память захода вернулась и следующий заход можно начать (любая другая работа окна этого не
    // делает); следующий заход держим на списке, чтобы до его итога посмотреть, что оставил отброшенный
    let next = Arc::new(Gate::default());
    env.with(|w| w.hold_list = Some(next.clone()));
    gate.release.store(true, SeqCst);
    until(jobs, "заход отброшен, память вернулась: следующий начат", || env.app.auto_sync_now());
    assert!(keys(&env.app, 0).is_empty() && env.file().is_empty(), "заявка 101 с ответа прежней учётной записи на доске не появилась");
    assert_eq!(env.state(), "", "итог прежнего захода в заголовок не попал");
    assert_eq!(env.on_disk().auto_sync_skip_ids, None, "прежний заход список пропусков не писал: учётная запись другая");
    assert!(env.notes.borrow().is_empty(), "уведомления нет");
    // список пропусков забыт (учётная запись другая) — это первый заход (`AutoSyncRules.Skip` без списка): открытая заявка вне
    // доски уходит в пропуски, а не на доску
    next.release.store(true, SeqCst);
    until(jobs, "заход новой учётной записи применён", || !env.state().is_empty());
    assert!(env.file().is_empty(), "первый заход не добавляет заявку на доску");
    assert_eq!(env.on_disk().auto_sync_skip_ids, Some(vec![101]), "заявка 101 — в списке пропусков");
    assert_eq!(whoami(&env.seen), 2, "«кто я» у нового захода спрошен заново (`_me = null`), а не взят из отброшенного");
}

fn a_sync_pass_is_dropped_when_the_sync_was_switched_off(jobs: &Jobs) {
    // `StillCurrent`: автообновление выключили (0 минут)
    let (env, gate) = sync_pass_in_flight("drop-sync-zero", jobs);
    env.apply(|s| s.auto_sync_minutes = 0);
    release_and_deliver(&env, &gate);
    assert!(env.file().is_empty(), "заявка 101 с ответа выключенного автообновления на доске не появилась");
    assert_eq!(env.state(), "", "заголовок пуст");
    assert!(env.notes.borrow().is_empty(), "уведомления нет");
    env.apply(|s| s.auto_sync_minutes = 5);
    assert!(env.app.auto_sync_now(), "включили снова — заход можно начать (память вернулась)");
}

fn a_sync_pass_survives_a_save_that_changes_nothing_of_its_own(jobs: &Jobs) {
    // обратная сторона: «просто сохранили настройки (хоткей, пароль) — заход доводим»: он уже записал на карточки что-то, и
    // потерять уведомление о нём нельзя
    let (env, gate) = sync_pass_in_flight("keep-sync", jobs);
    env.apply(|s| s.wip_limit = 9);
    release_and_deliver(&env, &gate);
    until(jobs, "итог захода в заголовке", || !env.state().is_empty());
    assert!(env.file().iter().any(|t| t.intraservice_id == Some(101)), "заход применён: заявка 101 на доске");
    assert_eq!(whoami(&env.seen), 1);
    env.pass();
    assert_eq!(whoami(&env.seen), 2, "сохранение посреди захода сбросило «кто я»: следующий заход спросил заново");
}

/// Заход автовыгрузки начат и ждёт справочника статусов.
fn export_pass_in_flight(tag: &str, jobs: &Jobs) -> (Env, Arc<Gate>) {
    let env = Env::open(tag, jobs, Opts { export: true, ..Opts::default() });
    let gate = Arc::new(Gate::default());
    env.with(|w| w.hold_status = Some(gate.clone()));
    assert!(env.app.auto_export_now(), "заход автовыгрузки начат");
    until(jobs, "сервер взял запрос статусов", || gate.arrived.load(SeqCst));
    (env, gate)
}

/// Новый заход, что начался, пока прежний держал сервер: держим его на справочнике статусов, чтобы он ничего не написал.
struct Parked(Arc<Gate>);

impl Drop for Parked {
    fn drop(&mut self) {
        self.0.release.store(true, SeqCst);
    }
}

/// Прежний заход автовыгрузки отпущен и кончил — об этом говорит одно: новый заход начался (`auto_export_now`: пока прежний идёт,
/// новый не начинается). Часов нет. `restore` возвращает то, что `apply` выключил, иначе новому нечему начаться. Потом окно
/// разбирает, что успели прислать.
#[track_caller]
fn let_the_old_export_pass_end(env: &Env, gate: &Gate, restore: impl FnOnce(&Env)) -> Parked {
    gate.release.store(true, SeqCst);
    restore(env);
    let next = Arc::new(Gate::default());
    env.with(|w| w.hold_status = Some(next.clone()));
    let parked = Parked(next.clone());
    until(&env.jobs, "прежний заход кончил — новый начат", || env.app.auto_export_now());
    until(&env.jobs, "новый заход дошёл до справочника статусов", || next.arrived.load(SeqCst));
    until(&env.jobs, "что прислал прежний заход, разобрано", || true);
    parked
}

fn an_export_pass_is_dropped_when_the_export_was_switched_off(jobs: &Jobs) {
    // `StillExporting` → `ExportCanRun`: выгрузку выключили
    let (env, gate) = export_pass_in_flight("drop-export-off", jobs);
    env.apply(|s| s.auto_export_closed = false);
    let _next = let_the_old_export_pass_end(&env, &gate, |e| {
        e.apply(|s| s.auto_export_closed = true);
    });
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "итог выключенной выгрузки в подсказку не попал");
}

fn an_export_pass_is_dropped_when_the_sync_went_to_zero(jobs: &Jobs) {
    // `ExportCanRun`: автообновление 0 минут — выгрузка идёт после его захода и без него не идёт
    let (env, gate) = export_pass_in_flight("drop-export-zero", jobs);
    env.apply(|s| s.auto_sync_minutes = 0);
    let _next = let_the_old_export_pass_end(&env, &gate, |e| {
        e.apply(|s| s.auto_sync_minutes = 5);
    });
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "итог выгрузки при нуле минут в подсказку не попал");
}

/// Закрытая заявка в ответе на список: заход, дойди он до списка, спросил бы её историю.
/// Закрытая заявка, изменённая вчера: первый заход выгрузки смотрит на неделю назад от сейчас (`ExportMark::since`).
/// Дата гвоздём однажды выпала из окна (2026-12-19: «2026-12-05» старше недели) — и проверка покраснела сама.
fn closed_ticket() -> String {
    let yesterday = ticketboard::clock::now() - chrono::Duration::days(1);
    format!(r#"{{"Id":700001,"Name":"Принтер","StatusId":28,"Changed":"{}"}}"#, yesterday.format("%Y-%m-%dT%H:%M:%S"))
}

/// Запросы списка закрытых (`/api/task?StatusIds=…`) и истории заявки: их делает выгрузка после справочника статусов.
fn export_reads(env: &Env) -> usize {
    count(&env.seen, "/api/task?StatusIds=") + count(&env.seen, "/api/tasklifetime")
}

fn an_export_pass_is_dropped_when_the_account_changed(jobs: &Jobs) {
    // `_settings.AccountKey == account`; C# проверяет это и сразу после справочника статусов (`StillExporting` перед
    // `ClosedExport.RunAsync`): заход прежней учётной записи дальше статусов ничего не спрашивает и ничего не пишет
    let (env, gate) = export_pass_in_flight("drop-export-account", jobs);
    env.with(|w| w.changed = closed_ticket());
    env.apply(|s| s.login = "другой".into());
    let _next = let_the_old_export_pass_end(&env, &gate, |_| {});
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "итог выгрузки прежней учётной записи в подсказку не попал");
    assert_eq!(export_reads(&env), 0, "заход прежней учётной записи после статусов ничего не спросил");
}

fn an_export_pass_is_dropped_when_the_folder_changed(jobs: &Jobs) {
    // `AppSettings.SameFolder(FolderSetting, folder, DataDir)`; и сразу после статусов — в прежнюю папку выгрузка не идёт
    let (env, gate) = export_pass_in_flight("drop-export-folder", jobs);
    env.with(|w| w.changed = closed_ticket());
    let elsewhere = env.dir.join("kb-elsewhere").display().to_string();
    env.apply(|s| s.knowledge_dir = elsewhere.clone());
    let _next = let_the_old_export_pass_end(&env, &gate, |_| {});
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "итог выгрузки в прежнюю папку в подсказку не попал");
    assert_eq!(export_reads(&env), 0, "заход в прежнюю папку после статусов ничего не спросил");
}

fn an_export_pass_is_dropped_when_the_export_was_switched_off_and_on_again(jobs: &Jobs) {
    // `StillExporting`: `!stop.IsCancellationRequested` — заход кончил и отдал итог окну, а до его разбора выгрузку выключили
    // (заход остановлен) и тут же включили: те же учётная запись и папка, но итог того захода не пишется — иначе его отметка
    // сломала бы «выключили и включили — опять с недели назад»
    let env = Env::open("drop-export-off-on", jobs, Opts { export: true, ..Opts::default() });
    assert!(env.app.auto_export_now(), "заход автовыгрузки начат");
    wait_for_the_export_answer_in_the_queue(&env.app); // итог захода уже у окна, но разобран будет позже
    assert!(!jobs.lock().unwrap().is_empty(), "заход прислал итог — иначе проверке нечего отбрасывать");
    env.apply(|s| s.auto_export_closed = false);
    env.apply(|s| s.auto_export_closed = true);
    until(jobs, "итог захода разобран окном", || true);
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "итог остановленного захода в подсказку не попал");
    assert!(!env.marked(), "отметка остановленного захода не записана");
}

fn a_running_export_pass_blocks_a_new_one_across_a_save(jobs: &Jobs) {
    // `_autoExporting`: заходы не накладываются — и когда между ними сохранили настройки
    let (env, gate) = export_pass_in_flight("export-overlap", jobs);
    env.apply(|s| s.wip_limit = 9);
    assert!(!env.app.auto_export_now(), "прежний заход ещё идёт — новый не начинается");
    gate.release.store(true, SeqCst);
    until(jobs, "прежний заход кончился — новый можно начать", || env.app.auto_export_now());
}

fn an_account_change_clears_the_export_line(jobs: &Jobs) {
    // `ForgetExport` → `AutoExportState = ""`
    let env = Env::open("line-account", jobs, Opts { export: true, ..Opts::default() });
    env.export_pass();
    assert!(env.export_line().starts_with("база знаний:"));
    env.apply(|s| s.login = "другой".into());
    assert_eq!(env.app.tray_tip(), "Заявки — входящих нет", "учётная запись другая — строки прежней выгрузки в подсказке нет");
}

fn a_pass_across_a_same_account_save_does_not_name_me_among_the_new_executors(jobs: &Jobs) {
    // уведомление «теперь: …» не называет самого пользователя: у захода свой «кто я» (`mine.Me`), сохранение его не стирает
    let env =
        Env::open("me-in-note", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![(101, "Заявка".into())]);
    env.pass(); // 101 — в моих открытых: карточка «моя»
    env.notes.borrow_mut().clear();
    let gate = Arc::new(Gate::default());
    env.with(|w| {
        w.list.clear(); // выпала из моих открытых, но открыта и уже на другом
        w.executors = "Иванов Иван Иванович, Кузнецов К.".into(); // «Иванов Иван Иванович» — это я (`USER`)
        w.hold_list = Some(gate.clone());
    });
    env.app.window.set_sync_state("".into());
    assert!(env.app.auto_sync_now());
    until(jobs, "сервер взял запрос списка", || gate.arrived.load(SeqCst));
    env.apply(|s| s.wip_limit = 9); // та же учётная запись
    gate.release.store(true, SeqCst);
    until(jobs, "уведомление захода", || !env.notes.borrow().is_empty());
    let text = env.notes.borrow()[0].text.clone();
    assert!(text.contains("теперь: Кузнецов К."), "кто теперь на заявке: {text}");
    assert!(!text.contains("Иванов"), "себя уведомление не называет: {text}");
}

fn an_export_pass_survives_a_save_that_changes_nothing_of_its_own(jobs: &Jobs) {
    // обратная сторона: лимит «В работе» — выгрузка та же, её итог нужен
    let (env, gate) = export_pass_in_flight("keep-export", jobs);
    env.with(|w| w.changed = closed_ticket());
    env.apply(|s| s.wip_limit = 9);
    gate.release.store(true, SeqCst);
    until(jobs, "строка итога автовыгрузки", || !env.export_line().is_empty());
    assert_eq!(export_reads(&env), 2, "заход без помехи спросил список закрытых и историю заявки (без этого «0» выше — пустое)");
    assert!(env.export_line().starts_with("база знаний:"), "{:?}", env.app.tray_tip());
}

fn the_next_export_pass_starts_from_the_mark_a_pass_saved_across_a_save(jobs: &Jobs) {
    // C# читает отметку из `_settings` на каждом заходе: заход, что шёл во время сохранения настроек, оставил отметку m1 — следующий
    // спрашивает с m1, а не с прежней m0
    let env = Env::open(
        "mark-across-save",
        jobs,
        Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], export: true, skip: Some(vec![7]), mark: true, ..Opts::default() },
    );
    let gate = Arc::new(Gate::default());
    // закрытая заявка, изменённая 5 декабря: отметка m1 = её время (после неё список приходит тот же — заход идёт «с m1»)
    env.with(|w| {
        // дата гвоздём — здесь можно: заход идёт с отметки m0 (20 ноября), не с «недели назад»
        w.changed = r#"{"Id":700001,"Name":"Принтер","StatusId":28,"Changed":"2026-12-05T10:00:00"}"#.into();
        w.hold_status = Some(gate.clone());
    });
    assert!(env.app.auto_export_now(), "заход автовыгрузки начат");
    until(jobs, "сервер взял запрос статусов", || gate.arrived.load(SeqCst));
    env.apply(|s| s.wip_limit = 9); // только лимит: выгрузка та же, итог захода нужен
    gate.release.store(true, SeqCst);
    until(jobs, "заход записал свою отметку в settings.json", || {
        env.on_disk().auto_export_since.is_some_and(|since| since.to_rfc3339().starts_with("2026-12-0"))
    });
    let asked =
        |env: &Env| -> Vec<String> { env.seen.lock().unwrap().iter().filter(|h| h.contains("ChangedMoreThan=")).cloned().collect() };
    until(jobs, "заход кончен — новый начат", || env.app.auto_export_now());
    until(jobs, "новый заход спросил список по дате", || asked(&env).len() >= 2);
    let (first, second) = (asked(&env)[0].clone(), asked(&env)[1].clone());
    assert!(first.contains("ChangedMoreThan=2026-11-2"), "первый заход — с отметки m0 (20 ноября): {first}");
    assert!(
        second.contains("ChangedMoreThan=2026-12-0"),
        "второй заход — с отметки m1 (5 декабря), что оставил первый, а не с прежней m0: {second}"
    );
}

fn good_settings_clear_the_settings_problem_and_the_header(_: &Jobs) {
    let dir = Tmp::new("problem-cleared");
    fs::write(dir.join("settings.json"), "{ not json").unwrap();
    fs::write(dir.join("tickets.json"), "[]").unwrap();
    let app = App::open(dir.path(), true).unwrap();
    let problem = app.settings_problem();
    assert!(problem.contains("settings.json"), "исходное состояние: файл испорчен, проблема названа: «{problem}»");
    assert!(app.window.get_notice().starts_with(problem.as_str()), "заголовок начинается с проблемы: «{}»", app.window.get_notice());
    let good = Settings { wip_limit: 7, ..Settings::default() };
    good.clone().save(dir.path()).unwrap();
    app.apply_settings(good);
    assert_eq!(app.settings_problem(), "", "хорошие настройки сохранены — проблемы больше нет");
    let header = app.window.get_notice().to_string();
    assert!(!header.contains(problem.as_str()), "заголовок доски больше не говорит о прочитанном плохо файле: «{header}»");
    assert!(header.contains("Доска"), "остальное, что в заголовке, на месте: «{header}»");
    assert!(!app.window.get_notice_shown(), "беды больше нет — нет и строки внизу");
    app.add_notice("Клавиша не заработала");
    assert!(app.window.get_notice_shown(), "есть что сказать — строка снова видна");
}

// =====================================================================================================================

#[test]
fn settings_are_applied_live_in_the_order_and_under_the_conditions_of_csharp() {
    let (_windows, jobs) = common::window::install();
    type Check = fn(&Jobs);
    let sections: &[(&str, Check)] = &[
        ("1. клиент заменён", the_client_is_replaced_by_the_new_settings),
        ("1. без адреса API выключено", without_an_address_the_api_is_off_after_the_save),
        ("1. «кто я» заново: автообновление", who_am_i_is_asked_again_by_the_sync_after_every_save),
        ("1. «кто я» заново: автовыгрузка", who_am_i_is_asked_again_by_the_export_after_every_save),
        ("2. смена учётной записи забывает прежнее", a_changed_account_forgets_what_belonged_to_the_old_one),
        ("2. та же учётная запись — ничего не забыто", a_save_of_the_same_account_forgets_nothing),
        ("2. смена учётной записи — выгрузка с недели назад", an_account_change_restarts_the_export_from_a_week_ago),
        ("2. без адреса учётная запись на диск не пишется", the_stamp_is_not_saved_while_the_address_is_empty),
        ("1. предупреждение об http: клиент и адрес", the_http_note_follows_the_client_and_the_address),
        ("3. лимит «В работе»", the_wip_limit_hint_follows_the_setting),
        ("3. просрочка — цвет карточек", the_overdue_days_recolour_the_cards),
        ("3. скрытые «Готово»", the_hide_done_days_refresh_the_done_column),
        ("3. клавиша", the_hotkey_of_the_new_settings_is_reported),
        ("4. переписка открытой карточки — заново", the_open_conversation_is_read_again_after_a_save),
        ("4. выгрузку выключили — отметка забыта", switching_the_export_off_forgets_the_mark_and_saves),
        ("4. выгрузка включена — отметка на месте", a_save_with_the_export_on_keeps_its_mark),
        ("4. выгрузка не может идти (0 минут) — строки нет", an_export_that_cannot_run_clears_the_tray_line),
        ("4. выгрузка без клиента — строки нет", an_export_without_a_client_clears_the_tray_line),
        ("4. выгрузка может идти — строка на месте", an_export_that_still_can_run_keeps_the_tray_line),
        ("4. период таймера", the_timer_input_follows_the_new_settings),
        ("4. заголовок при выключенном автообновлении", the_title_is_cleared_when_the_sync_is_switched_off),
        ("5. обратный вызов main.rs", the_host_is_told_once_per_save_after_the_apps_own_part),
        ("6. шаблон ссылки", the_link_parser_uses_the_new_pattern_at_once),
        ("7. поиск забывается при смене учётной записи", the_search_is_forgotten_when_the_account_changes),
        ("7. поиск не забывается без неё", the_search_is_kept_when_only_other_settings_change),
        ("7. просмотр в паузе без клиента — причина, не «занято»", a_preview_in_its_pause_ends_with_the_reason_when_the_client_goes),
        ("7. LastSearch: номера забыты при смене учётной записи", the_last_search_loses_the_ids_of_the_old_account),
        ("7. LastSearch: без смены — не тронут", the_last_search_is_kept_when_only_other_settings_change),
        ("8. автообновление: учётная запись сменилась", a_sync_pass_is_dropped_when_the_account_changed),
        ("8. автообновление: выключено", a_sync_pass_is_dropped_when_the_sync_was_switched_off),
        ("8. автообновление: обычное сохранение", a_sync_pass_survives_a_save_that_changes_nothing_of_its_own),
        ("8. автовыгрузка: выключена", an_export_pass_is_dropped_when_the_export_was_switched_off),
        ("8. автовыгрузка: 0 минут", an_export_pass_is_dropped_when_the_sync_went_to_zero),
        ("8. автовыгрузка: учётная запись", an_export_pass_is_dropped_when_the_account_changed),
        ("8. автовыгрузка: папка", an_export_pass_is_dropped_when_the_folder_changed),
        ("8. автовыгрузка: выключили и включили", an_export_pass_is_dropped_when_the_export_was_switched_off_and_on_again),
        ("8. автовыгрузка: заходы не накладываются", a_running_export_pass_blocks_a_new_one_across_a_save),
        ("4. смена учётной записи стирает строку выгрузки", an_account_change_clears_the_export_line),
        ("8. автообновление: «кто я» в уведомлении", a_pass_across_a_same_account_save_does_not_name_me_among_the_new_executors),
        ("8. автовыгрузка: обычное сохранение", an_export_pass_survives_a_save_that_changes_nothing_of_its_own),
        (
            "3. следующий заход начинает с отметки, оставленной через сохранение",
            the_next_export_pass_starts_from_the_mark_a_pass_saved_across_a_save,
        ),
        ("5. хорошие настройки снимают проблему в заголовке", good_settings_clear_the_settings_problem_and_the_header),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
