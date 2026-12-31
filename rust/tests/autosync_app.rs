//! Автообновление в окне (карточка 5-W, пункты 22–28 слоя 5): таймер и когда заход не начинается, применение захода к доске
//! и окну, уведомление и щелчок по нему, счётчик закрытых в заголовке, переписка в панели и «прочитано», список «не
//! возвращать на доску» при удалении, импорте, быстром добавлении и «+ На доску», двойной щелчок по карточке.
//! Сценарии — из `MainViewModel.AutoSync.cs`, `.Comments.cs` и `TicketBoard.SelfCheck/BoardCheck.cs` (разделы 3–12б).
//!
//! Правила захода и тексты уведомлений — `autosync_apply.rs`, `autosync_news.rs`, `autosync_skip.rs`; здесь — только то, что
//! делает окно. Сам таймер (первый заход через `FIRST_PASS`, потом период) стоит в `main.rs` и без экрана не запускается:
//! проверяется период (`auto_every`) и тик (`auto_tick`), а не то, что Slint его вызовет.
//!
//! Платформа Slint ставится один раз на процесс: окно — в одной проверке, её разделы идут под `catch_unwind`, упавшие
//! называются все разом. Поддельный сервер — один на раздел, его ответы меняются из проверки между заходами.

mod common;
#[path = "common/look.rs"]
mod look;

use common::window::{Jobs, conversation_text};
use common::{Reply, route_parallel};
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::app::{App, PANEL_PAUSE};
use ticketboard::autoexport::account_key;
use ticketboard::autosync::news::{Click, Note};
use ticketboard::autosync::skip;
use ticketboard::board::{Date, Status, Ticket, parse_tickets};
use ticketboard::export::closed::ExportReach;
use ticketboard::export::run::Options;
use ticketboard::intraservice::{Client, parse};
use ticketboard::settings::{Settings, read_settings};

// ---------- мелочи ----------

/// Ключ карточки на доске по её номеру (у карточки без номера — свой, от 900).
fn key(n: i32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// Дата так, как её читает разбор ответов сервера.
fn date(s: &str) -> Date {
    parse::task(&format!(r#"{{"Id":1,"Name":"n","Changed":"{s}"}}"#), 1).unwrap().changed.unwrap()
}

/// Карточка в `tickets.json`: ключ по номеру, `extra` — лишние поля («,"UnreadComments":2»).
fn card(n: i32, title: &str, status: &str, extra: &str) -> String {
    format!(r#"{{"Id":"{}","Title":"{title}","Status":"{status}","IntraserviceId":{n}{extra}}}"#, key(n))
}

/// Карточка без номера.
fn own_card(n: i32, title: &str) -> String {
    format!(r#"{{"Id":"{}","Title":"{title}","Status":"InProgress"}}"#, key(n))
}

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        // на Linux в имени — «\\» и кавычка: на Windows путь и так с обратными косыми (а кавычку в имени Windows не
        // разрешает), и подстановка пути в JSON окружения (`fill`) должна его экранировать — на Linux видно то же
        let odd = if cfg!(unix) { "-x\\y\"z" } else { "" };
        let path = std::env::temp_dir().join(format!("tb-autosync-app-{tag}-{}-{}{odd}", std::process::id(), N.fetch_add(1, SeqCst)));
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

/// Выполнять ответы потоков, пока не выполнится условие; не дождались за 6 с — сказать, чего. (У `pump_until` общего набора —
/// 15 с и общие слова; здесь ждут многое, и красная проверка не должна стоить четверти минуты.)
#[track_caller]
fn until(jobs: &Jobs, what: &str, done: impl Fn() -> bool) {
    common::window::wait_for(jobs, what, Duration::from_secs(6), done);
}

/// Дать окну `d` по часам: потоки отвечают, таймеры идут. Для «ничего не случилось» без другого признака — у потока нет
/// способа сказать, что он закончил ничего не делать; зелёным такая проверка может стать зря на медленной машине, красным —
/// нет. Каждый раз рядом стоит и признак, где он есть.
fn settle(jobs: &Jobs, d: Duration) {
    let end = Instant::now() + d;
    let mut now = Instant::now();
    while now < end {
        let pending = std::mem::take(&mut *jobs.lock().unwrap());
        for job in pending {
            job();
        }
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
        now = Instant::now();
    }
}

/// Пауза панели перед тихим чтением и запас на ответ потока.
fn pause() -> Duration {
    PANEL_PAUSE + Duration::from_millis(300)
}

// ---------- поддельный сервер ----------

const USER: &str = r#"{"Id":40800,"Name":"Иванов Иван Иванович"}"#;
const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":32,"Name":"В работе"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
const NO_LIFE: &str = r#"{"TaskLifetimes":[],"Paginator":{"Page":1,"PageCount":1}}"#;
const EMPTY_LIST: &str = r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#;

/// Заявка изменена недавно: дата сервера без пояса, как отдаёт Интрасервис.
const NEW: &str = "2026-10-05T10:00:00";
/// Комментарий новее «прочитано до» (`OLD`) на дни: пояс ПК его не переставит.
const COMMENT_AT: &str = "2026-10-05T09:30:00";

#[derive(Clone)]
struct Row {
    id: i32,
    name: String,
    status: String,
    changed: String,
}

fn row(id: i32, name: &str, status: &str, changed: &str) -> Row {
    Row { id, name: name.into(), status: status.into(), changed: changed.into() }
}

/// Что отвечает сервер; проверка меняет это между заходами.
#[derive(Default)]
struct World {
    /// Мои открытые.
    list: Vec<Row>,
    /// Список отвечает этим кодом (0 — как обычно).
    list_code: u16,
    /// Карточка по номеру: статус и `Changed`; нет — «Открыта» без `Changed`.
    cards: HashMap<i32, (String, String)>,
    /// История по номеру (тело ответа); нет — пустая.
    lives: HashMap<i32, String>,
    /// История отвечает этим кодом (0 — как обычно).
    life_code: u16,
    /// Автор заявки в ответе «карточка по номеру»: по нему видно, что карточку прочитали (в панели — «Создал»).
    creators: HashMap<i32, String>,
    /// Эти карточки по номеру отвечают сбоем (500).
    card_fail: HashSet<i32>,
    /// Следующий запрос истории ответит, когда здесь станет true (тело — каким было при запросе); остальные запросы в это
    /// время идут своим чередом.
    life_hold: Option<Arc<AtomicBool>>,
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
        let mut w = w.lock().unwrap();
        match path {
            "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
            "/api/taskstatus" => Reply::json(STATUSES),
            p if p.starts_with("/api/tasklifetime?") => {
                if w.life_code != 0 {
                    return Reply::new(w.life_code, "application/json", r#"{"Message":"сбой"}"#);
                }
                let body = w.lives.get(&id_after(p, "taskid=")).map_or(NO_LIFE, String::as_str).to_string();
                if let Some(gate) = w.life_hold.take() {
                    drop(w);
                    let asked = Instant::now();
                    while !gate.load(SeqCst) && asked.elapsed() < Duration::from_secs(30) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                Reply::json(&body)
            }
            p if p.starts_with("/api/task/") => {
                let id = id_after(p, "/api/task/");
                if w.card_fail.contains(&id) {
                    return Reply::new(500, "application/json", r#"{"Message":"сбой"}"#);
                }
                let (status, changed) = w.cards.get(&id).cloned().unwrap_or(("Открыта".into(), String::new()));
                let changed = if changed.is_empty() { String::new() } else { format!(r#","Changed":"{changed}""#) };
                let creator = w.creators.get(&id).map_or(String::new(), |c| format!(r#","Creator":"{c}""#));
                Reply::json(&format!(r#"{{"Task":{{"Id":{id},"Name":"Заявка {id}","StatusName":"{status}"{changed}{creator}}}}}"#))
            }
            p if p.starts_with("/api/task?") && p.contains("ChangedMoreThan") => Reply::json(EMPTY_LIST), // автовыгрузка: закрытых нет
            p if p.starts_with("/api/task?") && p.contains("search=") => Reply::json(
                r#"{"Tasks":[{"Id":700001,"Name":"Принтер не печатает","StatusId":28},{"Id":700002,"Name":"Принтер в бухгалтерии","StatusId":28}],
                "Statuses":[{"Id":28,"Name":"Закрыта"}],"Paginator":{"Count":2,"Page":1,"PageCount":1}}"#,
            ),
            p if p.starts_with("/api/task?") => {
                if w.list_code != 0 {
                    return Reply::new(w.list_code, "application/json", r#"{"Message":"сбой"}"#);
                }
                let items: Vec<String> = w
                    .list
                    .iter()
                    .map(|r| format!(r#"{{"Id":{},"Name":"{}","StatusName":"{}","Changed":"{}"}}"#, r.id, r.name, r.status, r.changed))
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

/// Запросы списка «мои открытые» (автообновление и импорт): не поиск и не выгрузка по дате.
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

fn lives(seen: &Seen, n: i32) -> usize {
    count(seen, &format!("/api/tasklifetime?taskid={n}&"))
}

// ---------- окно на доске ----------

#[derive(Default)]
struct Opts {
    tickets: Vec<String>,
    /// Доска не своя (только чтение).
    read_only: bool,
    /// Минуты автообновления; None — пять.
    minutes: Option<i32>,
    export: bool,
    no_client: bool,
    /// `AutoSyncSkipIds` в `settings.json` — номера «не возвращать» (как записал бы TicketBoard.exe); учётная запись при них —
    /// эта, если `skip_account` не говорит другую.
    skip: Option<Vec<i32>>,
    /// `AutoSyncAccount` в `settings.json` (и без списка): None при `skip` — эта учётная запись, без `skip` — не записана.
    skip_account: Option<String>,
    /// Список в `settings.json` без учётной записи (`AutoSyncAccount` null), хотя `skip` задан.
    no_stamp: bool,
    /// Прежний `autosync-rs.json` прототипа (до А1-2): номера и учётная запись в нём (None — эта).
    legacy_skip: Option<Vec<i32>>,
    legacy_account: Option<String>,
    /// Прежний `autoexport-rs.json` целиком; «{KB}» — папка выгрузки окна, «{ACCOUNT}» — эта учётная запись, «{URL}» — сервер.
    legacy_mark: Option<String>,
    /// `settings.json` — папка вместо файла: не прочитан (занят), а не испорчен.
    unreadable_settings: bool,
    /// Весь `settings.json` вместо обычного.
    settings: Option<String>,
    /// `settings.json` нет совсем.
    no_settings: bool,
    /// Ещё поля в обычный `settings.json` (с запятой впереди); «{KB}» и «{ACCOUNT}» — как у `legacy_mark`.
    more_settings: String,
}

/// Поля отметки автовыгрузки в `settings.json`.
type MarkFields = (Option<Date>, Option<Vec<i32>>, Option<String>, Option<ExportReach>);

/// Время отметки, как оно в `settings.json`.
fn when(text: &str) -> Date {
    chrono::DateTime::parse_from_rfc3339(text).unwrap()
}

struct Env {
    app: App,
    dir: Tmp,
    url: String,
    seen: Seen,
    world: Arc<Mutex<World>>,
    jobs: Jobs,
    /// Уведомления, что окно «показало» (вместо трея Windows).
    notes: Rc<RefCell<Vec<Note>>>,
    /// Ссылки, что окно «открыло» (вместо оболочки Windows).
    opened: Rc<RefCell<Vec<String>>>,
    /// `settings.json` до запуска окна — для «не тронут».
    fresh: Vec<u8>,
    /// Вся папка (имена и байты) до запуска окна — для «папка байт в байт та же».
    listing_before: Vec<(String, Vec<u8>)>,
}

impl Env {
    fn open(tag: &str, jobs: &Jobs, o: Opts) -> Env {
        let (url, seen, world) = serve();
        let dir = Tmp::new(tag);
        fs::write(dir.join("tickets.json"), format!("[{}]", o.tickets.join(","))).unwrap();
        let kb = serde_json::to_string(&dir.join("kb").display().to_string()).unwrap();
        let export = if o.export { format!(r#","AutoExportClosed":true,"KnowledgeDir":{kb}"#) } else { String::new() };
        // пути подставляются внутрь строк JSON: экранированными (на Windows в них «\\»)
        let in_json = |p: String| {
            let quoted = serde_json::to_string(&p).unwrap();
            quoted[1..quoted.len() - 1].to_string()
        };
        let kb_path = in_json(dir.join("kb").display().to_string());
        let dir_path = in_json(dir.path().display().to_string());
        let fill = |text: &str| {
            text.replace("{DIR}", &dir_path).replace("{KB}", &kb_path).replace("{ACCOUNT}", &account_of(&url)).replace("{URL}", &url)
        };
        let stamp = match (o.skip_account.as_deref().map(fill), &o.skip) {
            (Some(account), _) => format!(r#","AutoSyncAccount":{}"#, serde_json::to_string(&account).unwrap()),
            (None, Some(_)) if o.no_stamp => String::new(),
            (None, Some(_)) => format!(r#","AutoSyncAccount":{}"#, serde_json::to_string(&account_of(&url)).unwrap()),
            (None, None) => String::new(),
        };
        let ids = o.skip.as_ref().map_or(String::new(), |ids| format!(r#","AutoSyncSkipIds":{}"#, serde_json::to_string(ids).unwrap()));
        let settings = o.settings.clone().unwrap_or_else(|| {
            format!(
                r#"{{"WipLimit":0,"AutoSyncMinutes":{},"IntraserviceBaseUrl":"{url}","IntraserviceLogin":"me","IntraservicePasswordProtected":"AQAA"{export}{ids}{stamp}{}}}"#,
                o.minutes.unwrap_or(5),
                fill(&o.more_settings)
            )
        });
        if o.unreadable_settings {
            fs::create_dir(dir.join("settings.json")).unwrap();
        } else if !o.no_settings {
            fs::write(dir.join("settings.json"), settings).unwrap();
        }
        if let Some(ids) = &o.legacy_skip {
            let account = o.legacy_account.as_deref().map_or_else(|| account_of(&url), fill);
            fs::write(dir.join(skip::FILE), serde_json::json!({"account": account, "skip": ids}).to_string()).unwrap();
        }
        if let Some(mark) = &o.legacy_mark {
            fs::write(dir.join("autoexport-rs.json"), fill(mark)).unwrap();
        }
        let fresh = fs::read(dir.join("settings.json")).unwrap_or_default();
        let listing_before = listing(dir.path());
        let app = App::open(dir.path(), !o.read_only).unwrap();
        if !o.no_client {
            app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
        }
        // автовыгрузка после захода — без трёх секунд ожидания перед проверкой файлов
        app.use_export_options(Options { vanish_wait: Duration::ZERO, ..Options::default() });
        let notes = Rc::new(RefCell::new(Vec::new()));
        let sink = notes.clone();
        app.use_notify(move |note| {
            sink.borrow_mut().push(note.clone());
            true
        });
        let opened = Rc::new(RefCell::new(Vec::new()));
        let sink = opened.clone();
        app.use_opener(move |url| sink.borrow_mut().push(url.to_string()));
        Env { app, dir, url, seen, world, jobs: jobs.clone(), notes, opened, fresh, listing_before }
    }

    fn with(&self, change: impl FnOnce(&mut World)) {
        change(&mut self.world.lock().unwrap());
    }

    /// Первый заход окна: начат и применён (в заголовке — итог). Часы ПК до и после — для «ЧЧ:ММ».
    #[track_caller]
    fn first_pass(&self) -> (chrono::DateTime<chrono::FixedOffset>, chrono::DateTime<chrono::FixedOffset>) {
        let before = ticketboard::clock::now();
        assert!(self.app.auto_sync_now(), "заход автообновления начат");
        until(&self.jobs, "итог захода в заголовке окна", || !self.app.window.get_sync_state().is_empty());
        (before, ticketboard::clock::now())
    }

    /// Ещё один заход: итог прошлого стирается, ждём новый (заголовок — признак, что заход применён).
    #[track_caller]
    fn pass_again(&self) {
        self.app.window.set_sync_state("".into());
        assert!(self.app.auto_sync_now(), "ещё один заход начат");
        until(&self.jobs, "итог ещё одного захода в заголовке окна", || {
            !self.app.window.get_sync_state().is_empty()
        });
    }

    fn state(&self) -> String {
        self.app.window.get_sync_state().to_string()
    }

    fn file(&self) -> Vec<Ticket> {
        self.app.save_now();
        parse_tickets(&fs::read_to_string(self.dir.join("tickets.json")).unwrap()).unwrap()
    }

    fn ticket(&self, n: i32) -> Ticket {
        self.file().into_iter().find(|t| t.intraservice_id == Some(n)).unwrap_or_else(|| panic!("в файле нет заявки {n}"))
    }

    /// `settings.json` как его читает программа: список пропусков и учётная запись (C#: `AutoSyncSkipIds`, `AutoSyncAccount`).
    fn skip_state(&self) -> (Option<Vec<i32>>, Option<String>) {
        let s = read_settings(self.dir.path()).0;
        (s.auto_sync_skip_ids, s.auto_sync_account)
    }

    /// Отметка автовыгрузки в `settings.json`: четыре поля C# — `AutoExportSince`, `AutoExportSeen`, `AutoExportDir`,
    /// `AutoExportMarkReach`; забытая отметка — все четыре None (`ForgetExport`).
    fn mark_fields(&self) -> MarkFields {
        let s = read_settings(self.dir.path()).0;
        (s.auto_export_since, s.auto_export_seen, s.auto_export_dir, s.auto_export_mark_reach)
    }

    /// Папка сейчас: имена и байты.
    fn listing_now(&self) -> Vec<(String, Vec<u8>)> {
        listing(self.dir.path())
    }

    /// Переписать `settings.json` не так, как пишет программа (компактно, ключи по алфавиту, лишнее поле), и вернуть его байты:
    /// ненужная перезапись программой поменяла бы их — «не переписан» без этого сравнивало бы файл с тем, что записала она сама.
    fn scramble_settings(&self) -> Vec<u8> {
        let mut json: serde_json::Value = serde_json::from_slice(&self.settings_bytes()).unwrap();
        json["ZzПосторонее"] = serde_json::json!(1);
        let text = serde_json::to_string(&json).unwrap();
        fs::write(self.dir.join("settings.json"), &text).unwrap();
        text.into_bytes()
    }

    /// Весь `settings.json` как лежит на диске: «не тронут» — это байты.
    fn settings_bytes(&self) -> Vec<u8> {
        fs::read(self.dir.join("settings.json")).unwrap_or_default()
    }

    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("errors.log")).unwrap_or_default()
    }

    fn select(&self, n: i32) {
        self.app.window.invoke_select(key(n).into());
    }
}

fn listing(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap_or_default()))
        .collect();
    all.sort();
    all
}

fn account_of(url: &str) -> String {
    account_key(&Settings { base_url: url.into(), login: "me".into(), ..Settings::default() })
}

fn keys(app: &App, column: usize) -> Vec<String> {
    app.window.get_columns().row_data(column).expect("колонка есть").cards.iter().map(|c| c.key.to_string()).collect()
}

fn card_data(app: &App, key: &str) -> ticketboard::CardData {
    app.window
        .get_columns()
        .iter()
        .flat_map(|c| c.cards.iter().collect::<Vec<_>>())
        .find(|c| c.key == key)
        .unwrap_or_else(|| panic!("карточки {key} в окне нет"))
}

fn unread(app: &App, n: i32) -> i32 {
    card_data(app, &key(n)).unread
}

/// Кто создал заявку по панели (выбранной карточки).
fn panel_creator(app: &App) -> String {
    app.window.get_panel().creator.to_string()
}

fn conversation(app: &App) -> String {
    conversation_text(&app.window)
}

/// Подождать, пока поток захода пришлёт окну свой ответ (не выполняя его): окно ещё «не знает» ответа. `since` — `posted()` до
/// начала захода; чужое, что лежало в очереди, не в счёт. Потоков, кроме захода, у проверки нет (карточка не выбрана).
#[track_caller]
fn wait_for_the_answer(since: usize) {
    common::window::wait_posted("ответ потока захода", since, 1, Duration::from_secs(6));
}

/// Окно поверх доски: (заголовок, текст, действие, отказ).
#[track_caller]
fn dialog(app: &App) -> (String, String, String, String) {
    let w = &app.window;
    assert!(w.get_dialog_open(), "окна с вопросом нет");
    (w.get_dialog_heading().into(), w.get_dialog_text().into(), w.get_dialog_action().into(), w.get_dialog_decline_text().into())
}

/// «обновлено ЧЧ:ММ» и хвост; ЧЧ:ММ — по часам ПК где-то между `before` и `after`.
#[track_caller]
fn assert_state(state: &str, tail: &str, at: &(chrono::DateTime<chrono::FixedOffset>, chrono::DateTime<chrono::FixedOffset>)) {
    let time = state
        .strip_prefix("обновлено ")
        .and_then(|rest| rest.strip_suffix(tail))
        .unwrap_or_else(|| panic!("в заголовке: «{state}», ждали «обновлено ЧЧ:ММ{tail}»"));
    let fits = [at.0, at.1].iter().any(|d| d.format("%H:%M").to_string() == time);
    assert!(fits, "время в заголовке «{time}» — не по часам ПК ({} … {})", at.0.format("%H:%M"), at.1.format("%H:%M"));
}

const CLOSED_TAIL: &str = " · закрыты в Интрасервисе: 1 — F5";

// =====================================================================================================================
// 22. Таймер: период, когда заход не идёт, второй заход, тик
// =====================================================================================================================

fn the_timer_period_follows_the_settings(jobs: &Jobs) {
    // C# `NewAutoSyncTimer`: период — `AutoSyncMinutes` (не меньше минуты), пока автообновление может идти; иначе таймера нет
    let every = |tag: &str, o: Opts| Env::open(tag, jobs, o).app.auto_every();
    assert_eq!(every("every-5", Opts::default()), Some(Duration::from_secs(300)), "пять минут — раз в пять");
    assert_eq!(every("every-1", Opts { minutes: Some(1), ..Opts::default() }), Some(Duration::from_secs(60)), "минута — раз в минуту");
    assert_eq!(
        every("every-export", Opts { export: true, ..Opts::default() }),
        Some(Duration::from_secs(300)),
        "автообновление и автовыгрузка идут на одном таймере"
    );
    assert_eq!(every("every-0", Opts { minutes: Some(0), ..Opts::default() }), None, "0 минут и автовыгрузка выключена — таймера нет");
    assert_eq!(every("every-ro", Opts { read_only: true, ..Opts::default() }), None, "доска только для чтения — таймера нет");
    assert_eq!(every("every-no-client", Opts { no_client: true, ..Opts::default() }), None, "сервера нет — таймера нет");
}

fn a_pass_that_cannot_run_is_not_started_and_asks_nothing(jobs: &Jobs) {
    let usable = Env::open("gate-ok", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    // не может идти: чужая доска, 0 минут, нет сервера — ни заход, ни запрос
    let read_only = Env::open("gate-ro", jobs, Opts { read_only: true, ..Opts::default() });
    let zero = Env::open("gate-0", jobs, Opts { minutes: Some(0), ..Opts::default() });
    let no_client = Env::open("gate-no-client", jobs, Opts { no_client: true, ..Opts::default() });
    for (what, env) in [("чужая доска", &read_only), ("0 минут", &zero), ("нет сервера", &no_client)] {
        assert!(!env.app.auto_sync_now(), "{what}: заход не начат");
        assert_eq!(env.seen.lock().unwrap().len(), 0, "{what}: сервер не спрашивали");
        assert_eq!(env.state(), "", "{what}: в заголовке ничего");
    }
    // а в обычных условиях тот же вызов заход начинает — отказы выше не от сломанной подготовки
    assert!(usable.app.auto_sync_now(), "обычная доска: заход начат");
}

fn a_second_call_before_the_answer_is_applied_starts_nothing(jobs: &Jobs) {
    // пока ответ прошлого захода не применён (его применяет окно, а окно здесь не крутится), второй заход не начинается
    let env = Env::open("twice", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW)]);
    assert!(env.app.auto_sync_now(), "первый заход начат");
    assert!(!env.app.auto_sync_now(), "второй, пока первый не применён, — нет");
    until(jobs, "итог первого захода", || !env.state().is_empty());
    assert_eq!(my_lists(&env.seen), 1, "на сервере один запрос списка: {:?}", env.seen.lock().unwrap());
    assert!(env.app.auto_sync_now(), "после применения — заход снова можно");
}

fn a_pass_is_skipped_while_import_runs(jobs: &Jobs) {
    let env =
        Env::open("busy-import", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW)]);
    env.app.window.invoke_import_mine();
    assert!(env.app.window.get_importing(), "импорт идёт");
    assert!(!env.app.auto_sync_now(), "идёт импорт — заход пропущен");
    until(jobs, "конец импорта", || !env.app.window.get_importing());
    env.app.window.invoke_dialog_close();
    assert_eq!(my_lists(&env.seen), 1, "список спросил только импорт: {:?}", env.seen.lock().unwrap());
    assert_eq!(env.state(), "", "захода не было — заголовок прежний");
    assert!(env.app.auto_sync_now(), "импорт кончился — заход можно");
}

fn a_pass_is_skipped_while_f5_runs(jobs: &Jobs) {
    let env = Env::open("busy-f5", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW)]);
    env.app.window.invoke_refresh_all();
    assert!(env.app.window.get_refreshing(), "F5 идёт");
    assert!(!env.app.auto_sync_now(), "идёт F5 — заход пропущен");
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    assert_eq!(my_lists(&env.seen), 0, "список не спрашивали: F5 читает карточки по одной");
    assert_eq!(env.state(), "", "захода не было");
    assert!(env.app.auto_sync_now(), "F5 кончился — заход можно");
}

fn the_tick_runs_the_sync_pass_and_after_it_the_export_pass(jobs: &Jobs) {
    // C# `timer.Tick`: `await AutoSyncAsync(); await AutoExportAsync();`
    let env = Env::open(
        "tick",
        jobs,
        Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), export: true, ..Opts::default() },
    );
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW)]);
    env.app.auto_tick();
    until(jobs, "строка автовыгрузки в подсказке трея", || env.app.tray_tip().contains("база знаний"));
    assert!(!env.state().is_empty(), "заход автообновления применён: в заголовке итог");
    let heads = env.seen.lock().unwrap().clone();
    let first = |pred: &dyn Fn(&str) -> bool| heads.iter().position(|h| pred(path_of(h)));
    let sync = first(&|p| p.starts_with("/api/task?") && !p.contains("ChangedMoreThan")).expect("список автообновления спрошен");
    let export = first(&|p| p.starts_with("/api/task?") && p.contains("ChangedMoreThan")).expect("список автовыгрузки спрошен");
    assert!(sync < export, "заход автообновления — раньше автовыгрузки: {heads:?}");
}

fn the_tick_runs_the_export_at_once_when_the_sync_pass_is_busy(jobs: &Jobs) {
    // автообновление занято (идёт F5) — пропуск, но автовыгрузка идёт: у C# она после `AutoSyncAsync` в любом случае
    let env = Env::open(
        "tick-busy",
        jobs,
        Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), export: true, ..Opts::default() },
    );
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW)]);
    env.app.window.invoke_refresh_all();
    assert!(env.app.window.get_refreshing());
    env.app.auto_tick();
    until(jobs, "строка автовыгрузки в подсказке трея", || env.app.tray_tip().contains("база знаний"));
    assert_eq!(my_lists(&env.seen), 0, "список автообновления не спрашивали: оно занято F5");
    assert_eq!(env.state(), "", "захода автообновления не было");
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
}

// =====================================================================================================================
// 23. Применение захода
// =====================================================================================================================

fn a_new_ticket_goes_on_top_of_inbox_is_saved_and_announced_once(jobs: &Jobs) {
    let env = Env::open("new", jobs, Opts { tickets: vec![card(101, "Старая", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Старая", "Открыта", NEW), row(106, "Не работает VPN", "Открыта", NEW)]);
    let at = env.first_pass();
    let inbox = keys(&env.app, 0);
    assert_eq!(inbox.len(), 2, "{inbox:?}");
    assert_eq!(inbox[1], key(101), "старая — под новой");
    let (number, title) = (card_data(&env.app, &inbox[0]).number, card_data(&env.app, &inbox[0]).title);
    assert_eq!((number.as_str(), title.as_str()), ("#106", "Не работает VPN"), "новая — наверху «Входящих»");
    assert_state(&env.state(), "", &at);
    // одно уведомление на заход: заголовок и строка — как их строит 5-3
    let notes = env.notes.borrow().clone();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!((notes[0].title.as_str(), notes[0].text.as_str()), ("Новая заявка на вас", "#106 Не работает VPN"));
    assert_eq!(notes[0].click, Some(Click::Reveal(inbox[0].clone())), "щелчок — показать карточку");
    // доска записывается: через паузу или сразу
    assert!(env.app.dirty(), "доска изменилась — запись ждёт");
    let new = env.ticket(106);
    assert_eq!((new.title.as_str(), new.status, new.assigned_to_me), ("Не работает VPN", Status::Inbox, Some(true)));
}

fn statuses_reach_the_cards_and_a_pass_without_news_says_nothing(jobs: &Jobs) {
    let env = Env::open("statuses", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "В работе", NEW)]);
    let at = env.first_pass();
    assert_state(&env.state(), "", &at);
    assert_eq!(env.ticket(101).external_status.as_deref(), Some("В работе"), "статус с сервера — на карточке и в файле");
    assert!(env.notes.borrow().is_empty(), "новостей нет — ничего не показано: {:?}", env.notes.borrow());
    assert!(!env.dir.join("errors.log").exists(), "ошибок нет — журнала нет");
    // щелчок после захода без новостей — нечего делать
    env.app.notification_clicked();
    assert!(!env.app.window.get_dialog_open() && env.app.window.get_selected_key() == "", "нет уведомления — нет действия");
}

fn a_ticket_closed_on_the_server_is_counted_in_the_title_and_announced(jobs: &Jobs) {
    let env = Env::open(
        "closed",
        jobs,
        Opts {
            tickets: vec![card(101, "Заявка", "Inbox", ""), card(102, "Принтер", "Inbox", "")], skip: Some(vec![]), ..Opts::default()
        },
    );
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        w.cards.insert(102, ("Закрыта".into(), NEW.into()));
    });
    let at = env.first_pass();
    assert_state(&env.state(), CLOSED_TAIL, &at);
    assert_eq!(keys(&env.app, 0).len(), 2, "сама в «Готово» карточка не уходит");
    let notes = env.notes.borrow().clone();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(
        (notes[0].title.as_str(), notes[0].text.as_str()),
        ("Заявка закрыта в Интрасервисе", "Щёлкните, чтобы перенести в «Готово»:\n#102 Принтер")
    );
    assert!(
        matches!(&notes[0].click, Some(Click::MoveClosed(keys, _)) if *keys == [key(102)]),
        "щелчок — вопрос о закрытых: {:?}",
        notes[0].click
    );
}

fn a_failed_list_says_so_in_the_title_and_the_log_and_leaves_the_board(jobs: &Jobs) {
    let env = Env::open("failed", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    env.with(|w| w.list_code = 503);
    env.first_pass();
    assert_eq!(env.state(), "не удалось обновить");
    let log = env.log();
    assert!(log.contains("Автообновление: ") && log.contains("503"), "в errors.log — строка захода: {log}");
    assert!(env.notes.borrow().is_empty(), "об ошибке уведомления нет: {:?}", env.notes.borrow());
    assert!(!env.app.dirty(), "доска не тронута");
    assert_eq!(keys(&env.app, 0), [key(101)]);
    assert_eq!(env.skip_state().0, None, "список не пришёл — AutoSyncSkipIds остаётся null");
}

fn the_first_pass_with_a_whole_list_writes_the_skip_list(jobs: &Jobs) {
    // C# `Skip`: первый заход — открытые мои, которых нет на доске, это «прошлое»: не добавляются, а номера — в файл
    let env = Env::open("first", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW), row(105, "Давняя", "Открыта", NEW)]);
    let at = env.first_pass();
    assert_state(&env.state(), "", &at);
    assert_eq!(keys(&env.app, 0), [key(101)], "первый заход ничего не добавляет");
    assert_eq!(env.skip_state(), (Some(vec![105]), Some(account_of(&env.url))), "в settings.json — пропуски и учётная запись");
    assert!(!env.dir.join(skip::FILE).exists(), "своего autosync-rs.json больше нет");
    assert!(env.notes.borrow().is_empty(), "уведомления нет: {:?}", env.notes.borrow());
}

// =====================================================================================================================
// 24–25. Щелчок по уведомлению и счётчик закрытых в заголовке
// =====================================================================================================================

/// Доска, где заход применён, а закрыты на сервере заявки `closed` (кроме 101, что в списке): окно у уведомления о закрытых.
fn closed_board(tag: &str, jobs: &Jobs, closed: &[i32]) -> Env {
    let mut tickets = vec![card(101, "Заявка", "Inbox", "")];
    tickets.extend(closed.iter().map(|n| card(*n, &format!("Принтер {}", n - 101), "Inbox", "")));
    let env = Env::open(tag, jobs, Opts { tickets, skip: Some(vec![]), ..Opts::default() });
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        for n in closed {
            w.cards.insert(*n, ("Закрыта".into(), NEW.into()));
        }
    });
    env.first_pass();
    assert_eq!(env.notes.borrow().len(), 1, "уведомление о закрытых показано");
    env
}

fn a_click_on_closed_asks_like_f5_and_accept_moves_them_to_done(jobs: &Jobs) {
    let env = closed_board("click-accept", jobs, &[102]);
    env.app.notification_clicked();
    let (heading, text, action, decline) = dialog(&env.app);
    assert_eq!(heading, "Перенести закрытые в «Готово»?");
    assert_eq!(text, "Закрыты в Интрасервисе (1):\n#102  Принтер 1", "вопрос — как у F5, без итога обновления");
    assert_eq!((action.as_str(), decline.as_str()), ("Перенести", "Оставить"));
    env.app.window.invoke_dialog_accept();
    assert!(!env.app.window.get_dialog_open());
    assert_eq!(keys(&env.app, 3), [key(102)], "перенесена в «Готово»");
    let state = env.state();
    assert!(state.starts_with("обновлено ") && !state.contains("закрыты"), "счётчик пропал после переноса: «{state}»");
    assert_eq!(env.ticket(102).status, Status::Done);
}

fn a_click_on_closed_with_keep_open_remembers_the_status_and_clears_the_counter(jobs: &Jobs) {
    let env = closed_board("click-decline", jobs, &[102]);
    env.app.notification_clicked();
    assert_eq!(dialog(&env.app).0, "Перенести закрытые в «Готово»?");
    env.app.window.invoke_dialog_decline();
    assert!(!env.app.window.get_dialog_open());
    assert_eq!(keys(&env.app, 0).len(), 2, "осталась во «Входящих»");
    assert_eq!(env.ticket(102).kept_open_status.as_deref(), Some("Закрыта"), "«Оставить» — карточка помнит статус");
    let state = env.state();
    assert!(state.starts_with("обновлено ") && !state.contains("закрыты"), "счётчик пропал после «Оставить»: «{state}»");
    env.app.notification_clicked();
    assert!(!env.app.window.get_dialog_open(), "оставленная больше не спрашивается");
}

fn a_hand_move_to_done_drops_the_counter_and_the_click_skips_that_card(jobs: &Jobs) {
    let env = closed_board("click-hand", jobs, &[102, 103]);
    assert!(env.state().ends_with(" · закрыты в Интрасервисе: 2 — F5"), "{}", env.state());
    env.select(103);
    env.app.window.invoke_move_to(3);
    assert!(env.state().ends_with(CLOSED_TAIL), "руками перенесли одну — счётчик 1: «{}»", env.state());
    env.app.notification_clicked();
    let (heading, text, _, _) = dialog(&env.app);
    assert_eq!(heading, "Перенести закрытые в «Готово»?");
    assert_eq!(text, "Закрыты в Интрасервисе (1):\n#102  Принтер 1", "о перенесённой руками не спрашиваем");
}

fn a_click_while_f5_runs_does_nothing(jobs: &Jobs) {
    let env = closed_board("click-f5", jobs, &[102]);
    env.app.window.invoke_refresh_all();
    assert!(env.app.window.get_refreshing());
    env.app.notification_clicked();
    assert!(!env.app.window.get_dialog_open(), "идёт F5 — он спросит сам, щелчок молчит");
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    assert_eq!(dialog(&env.app).0, "Перенести закрытые в «Готово»?", "вопрос — F5");
}

fn the_counter_is_recomputed_after_f5_keeps_a_ticket_open(jobs: &Jobs) {
    let env = closed_board("counter-f5", jobs, &[102]);
    assert!(env.state().ends_with(CLOSED_TAIL));
    env.app.window.invoke_refresh_all();
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    assert_eq!(dialog(&env.app).0, "Перенести закрытые в «Готово»?");
    env.app.window.invoke_dialog_decline();
    let state = env.state();
    assert!(state.starts_with("обновлено ") && !state.contains("закрыты"), "после F5 с «Оставить» счётчика нет: «{state}»");
}

fn a_click_on_a_new_ticket_selects_it_and_opens_the_panel(jobs: &Jobs) {
    let env =
        Env::open("click-reveal", jobs, Opts { tickets: vec![card(101, "Старая", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Старая", "Открыта", NEW), row(106, "Не работает VPN", "Открыта", NEW)]);
    env.first_pass();
    let new = keys(&env.app, 0)[0].clone();
    assert_ne!(new, key(101));
    env.app.window.set_panel_open(false);
    env.app.window.invoke_notification_clicked(); // щелчок по уведомлению — callback окна
    assert_eq!(env.app.window.get_selected_key(), new.as_str(), "выбрана карточка из уведомления");
    assert!(env.app.window.get_panel_open(), "панель открыта");
    // и прямой вызов: выбрали другую, закрыли панель — щелчок возвращает
    env.select(101);
    env.app.window.set_panel_open(false);
    env.app.notification_clicked();
    assert_eq!((env.app.window.get_selected_key().as_str(), env.app.window.get_panel_open()), (new.as_str(), true));
}

/// Колонку прокрутили вниз, а новая заявка встала наверх: щелчок по уведомлению подводит её под глаза.
fn a_click_on_a_new_ticket_brings_it_into_view(jobs: &Jobs) {
    let tickets = (201..=230).map(|n| card(n, &format!("Старая {n}"), "Inbox", "")).collect();
    let env = Env::open("click-deep", jobs, Opts { tickets, skip: Some(vec![]), ..Opts::default() });
    let mut list: Vec<Row> = (201..=230).map(|n| row(n, &format!("Старая {n}"), "Открыта", NEW)).collect();
    list.push(row(106, "Не работает VPN", "Открыта", NEW));
    env.with(|w| w.list = list);
    env.first_pass();
    let w = &env.app.window;
    w.window().set_size(slint::LogicalSize::new(1100.0, 700.0));
    slint::platform::update_timers_and_animations();
    let in_view = |label: &str| {
        let col = look::place(w, "Входящие", look::Role::List);
        look::find(w, label, look::Role::ListItem).iter().map(look::rect).any(|c| c.y >= col.y + 24.0 && c.bottom() <= col.bottom() + 0.5)
    };
    let brought = |label: &str| {
        let until = Instant::now() + Duration::from_secs(2);
        while !in_view(label) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        }
        in_view(label)
    };
    assert_eq!(keys(&env.app, 0).len(), 31, "проверка сама: новая на доске");
    let last = keys(&env.app, 0).last().unwrap().clone();
    let n = last.trim_start_matches(|c: char| !c.is_ascii_digit()).rsplit('-').next().unwrap().trim_start_matches('0').to_string();
    w.invoke_select(keys(&env.app, 0)[1].as_str().into());
    look::key(w.window(), slint::platform::Key::End, false);
    assert!(brought(&format!("#{n} Старая {n}")), "проверка сама: колонка прокручена до последней");
    assert!(!in_view("#106 Не работает VPN"), "проверка сама: новая — выше видимого");
    env.app.notification_clicked();
    assert!(brought("#106 Не работает VPN"), "новая — на виду");
}

fn a_click_that_shows_a_card_again_does_not_bring_back_its_old_sync_answer(jobs: &Jobs) {
    // C# `OnSelectedTicketChanged` стирает сообщение под ⟳ при любой смене выбранной — не только щелчком по карточке: здесь
    // выбор уходит к новой из быстрого ввода, а щелчок по уведомлению возвращает прежнюю — её старой ошибки под ⟳ нет
    let env =
        Env::open("click-message", jobs, Opts { tickets: vec![card(101, "Старая", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Старая", "Открыта", NEW), row(106, "Не работает VPN", "Открыта", NEW)]);
    env.first_pass();
    let new = keys(&env.app, 0)[0].clone();
    env.with(|w| {
        w.card_fail.insert(106);
    });
    env.app.window.invoke_select(new.as_str().into());
    env.app.window.invoke_sync();
    until(jobs, "ошибка под ⟳", || !env.app.window.get_syncing() && !env.app.window.get_sync_message().is_empty());
    let text = "купить картридж";
    env.app.capture.set_text(text.into());
    env.app.capture.invoke_edited(text.into());
    env.app.capture.invoke_accepted();
    assert_ne!(env.app.window.get_selected_key(), new.as_str(), "выбрана новая из быстрого ввода");
    env.app.notification_clicked();
    assert_eq!(env.app.window.get_selected_key(), new.as_str(), "щелчок вернул карточку из уведомления");
    assert_eq!(env.app.window.get_sync_message(), "", "старый ответ под ⟳ не вернулся");
}

fn a_click_with_no_notification_does_nothing(jobs: &Jobs) {
    // зелёная и на заготовке — держит «ничего» от неверной реализации: щелчок до первого уведомления не должен ни выбирать,
    // ни спрашивать
    let env = Env::open("click-none", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    env.app.notification_clicked();
    env.app.window.invoke_notification_clicked();
    assert!(!env.app.window.get_dialog_open(), "вопроса нет");
    assert_eq!((env.app.window.get_selected_key().as_str(), env.app.window.get_panel_open()), ("", false), "ничего не выбрано");
}

// =====================================================================================================================
// 26. Переписка в панели и «прочитано»
// =====================================================================================================================

const OLD_STAMP: &str = r#","CommentsCheckedFor":"2026-10-01T10:00:00+00:00","CommentsSeenAt":"2026-10-01T10:00:00+00:00""#;

/// Доска с карточкой 101, у которой «прочитано до» — `OLD`; на сервере её `Changed` сдвинулся и под ним — новый чужой
/// комментарий.
fn commented_board(tag: &str, jobs: &Jobs) -> Env {
    let env = Env::open(tag, jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", OLD_STAMP)], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Новый вопрос")]));
    });
    env
}

fn selecting_a_card_reads_its_history_after_the_pause_and_keeps_it_for_two_minutes(jobs: &Jobs) {
    let env = Env::open(
        "history",
        jobs,
        Opts { tickets: vec![card(101, "Первая", "Inbox", ""), card(102, "Вторая", "Inbox", "")], ..Opts::default() },
    );
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по первой")]));
        w.lives.insert(102, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по второй")]));
    });
    let picked = Instant::now();
    env.select(101);
    assert_eq!(conversation_text(&env.app.window), "", "до паузы переписки нет");
    until(jobs, "переписка первой в панели", || conversation_text(&env.app.window).contains("Ответ по первой"));
    assert!(picked.elapsed() >= PANEL_PAUSE, "прочитана после паузы, а не сразу");
    assert_eq!(lives(&env.seen, 101), 1, "первая страница истории запрошена один раз: {:?}", env.seen.lock().unwrap());
    assert!(
        env.seen
            .lock()
            .unwrap()
            .iter()
            .any(|h| path_of(h) == "/api/tasklifetime?taskid=101&include=status&lastcommentsontop=true&pagesize=50"),
        "это первая страница: {:?}",
        env.seen.lock().unwrap()
    );
    env.select(102);
    until(jobs, "переписка второй в панели", || conversation_text(&env.app.window).contains("Ответ по второй"));
    // вернулись меньше чем через две минуты: переписка — из памяти, запроса нет. Признак — переписка первой в панели;
    // «запроса нет» без другого признака — по счёту запросов после паузы с запасом
    env.select(101);
    settle(jobs, pause());
    assert!(conversation_text(&env.app.window).contains("Ответ по первой"), "переписка первой — на месте");
    assert_eq!(lives(&env.seen, 101), 1, "из памяти, без нового запроса");
}

fn a_pass_that_read_a_history_fills_the_memory_of_the_panel(jobs: &Jobs) {
    let env = commented_board("history-pass", jobs);
    env.first_pass();
    assert_eq!(lives(&env.seen, 101), 1, "заход прочитал историю");
    env.select(101);
    until(jobs, "переписка в панели", || conversation_text(&env.app.window).contains("Новый вопрос"));
    settle(jobs, pause());
    assert_eq!(lives(&env.seen, 101), 1, "панель взяла историю захода из памяти, а не спросила снова");
}

fn selecting_the_card_marks_its_comments_seen(jobs: &Jobs) {
    let env = commented_board("seen-select", jobs);
    env.first_pass();
    assert_eq!(unread(&env.app, 101), 1, "заход принёс чужой комментарий — бейдж");
    assert_eq!(env.notes.borrow()[0].title, "Новый комментарий в #101");
    env.select(101);
    until(jobs, "бейдж погас", || unread(&env.app, 101) == 0);
    let t = env.ticket(101);
    assert_eq!(t.unread_comments, 0);
    assert_eq!(t.comments_seen_at, Some(date(COMMENT_AT)), "«прочитано до» — дата самого свежего показанного комментария");
}

/// Выбрана 101, панель открыта, переписка показана (старый комментарий); заход принёс новый — переписка в панели новая, а
/// бейдж ещё горит: «прочитано» — только по действию.
fn comment_arrives_into_the_open_panel(tag: &str, jobs: &Jobs) -> Env {
    let env = commented_board(tag, jobs);
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        w.lives.insert(101, life(&[("2026-09-30T09:30:00", "Сидоров С.", 9, "Старый вопрос")]));
    });
    env.select(101);
    until(jobs, "старая переписка в панели", || conversation_text(&env.app.window).contains("Старый вопрос"));
    assert_eq!(unread(&env.app, 101), 0, "старый комментарий — не новость");
    let before = count(&env.seen, "/api/task/101");
    env.with(|w| {
        w.creators.insert(101, "Перечитана после захода".into());
        w.lives
            .insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Новый вопрос"), ("2026-09-30T09:30:00", "Сидоров С.", 9, "Старый вопрос")]));
    });
    env.first_pass();
    until(jobs, "новая переписка в панели", || conversation_text(&env.app.window).contains("Новый вопрос"));
    // заход принёс комментарий выбранной карточке при открытой панели — карточку перечитывают (с комментарием часто приходит снимок);
    // ждём, пока это чтение дойдёт до окна: бейдж гасит только действие человека, а не чтение
    until(jobs, "перечитанная карточка в панели (после захода)", || {
        panel_creator(&env.app) == "Перечитана после захода"
    });
    assert_eq!(count(&env.seen, "/api/task/101"), before + 1, "карточку перечитали после захода: {:?}", env.seen.lock().unwrap());
    assert_eq!(unread(&env.app, 101), 1, "бейдж остался: человек ещё ничего не сделал");
    assert_eq!(env.ticket(101).unread_comments, 1, "и в файле");
    env
}

fn new_comments_in_the_open_panel_are_read_by_a_key_on_the_board(jobs: &Jobs) {
    let env = comment_arrives_into_the_open_panel("seen-key", jobs);
    env.app.window.invoke_acted(); // любая клавиша доски
    assert_eq!(unread(&env.app, 101), 0, "клавиша — «прочитано»");
    let t = env.ticket(101);
    assert_eq!((t.unread_comments, t.comments_seen_at), (0, Some(date(COMMENT_AT))));
}

fn new_comments_in_the_open_panel_are_read_by_the_sync_button(jobs: &Jobs) {
    let env = comment_arrives_into_the_open_panel("seen-sync", jobs);
    env.app.window.invoke_sync();
    assert!(env.app.window.get_syncing(), "⟳ пошёл: «обновляю…»");
    until(jobs, "⟳ ответил", || !env.app.window.get_syncing());
    assert_eq!(unread(&env.app, 101), 0, "⟳ — «прочитано»");
    assert_eq!(env.ticket(101).comments_seen_at, Some(date(COMMENT_AT)));
}

// 5-G (2). Тихое чтение, начатое выбором, вернулось после захода: переписка захода новее — она и остаётся, а «прочитано»
// не ставится (выбор был до нового комментария; гасит действие человека после него)
fn a_slow_read_started_by_a_person_does_not_replace_the_newer_history_of_a_pass(jobs: &Jobs) {
    let env = commented_board("seen-stale", jobs);
    let release = Arc::new(AtomicBool::new(false));
    env.with(|w| {
        w.lives.insert(101, life(&[("2026-09-30T09:30:00", "Сидоров С.", 9, "Старый вопрос")]));
        w.creators.insert(101, "Прочитана при выборе".into());
        w.life_hold = Some(release.clone());
    });
    env.select(101);
    until(jobs, "чтение при выборе дошло до истории (её придержали)", || {
        lives(&env.seen, 101) == 1
    });
    env.with(|w| {
        w.creators.insert(101, "Перечитана после захода".into());
        w.lives
            .insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Новый вопрос"), ("2026-09-30T09:30:00", "Сидоров С.", 9, "Старый вопрос")]));
    });
    env.first_pass();
    until(jobs, "переписка захода в панели", || conversation_text(&env.app.window).contains("Новый вопрос"));
    until(jobs, "перечитанная после захода карточка в панели", || {
        panel_creator(&env.app) == "Перечитана после захода"
    });
    assert_eq!(unread(&env.app, 101), 1, "заход принёс чужой комментарий — бейдж");
    release.store(true, SeqCst);
    until(jobs, "придержанное чтение дошло до окна", || panel_creator(&env.app) == "Прочитана при выборе");
    assert!(conversation_text(&env.app.window).contains("Новый вопрос"), "старая страница не заменила новую: {:?}", conversation(&env.app));
    assert_eq!(unread(&env.app, 101), 1, "бейдж горит: человек ничего не сделал после нового комментария");
    assert_eq!(env.ticket(101).unread_comments, 1, "и в файле");
}

fn a_click_on_the_notification_that_shows_the_card_marks_it_seen(jobs: &Jobs) {
    let env = commented_board("seen-click", jobs);
    env.first_pass();
    assert_eq!(unread(&env.app, 101), 1);
    env.app.window.invoke_notification_clicked();
    until(jobs, "бейдж погас после щелчка", || unread(&env.app, 101) == 0);
    assert_eq!(env.ticket(101).comments_seen_at, Some(date(COMMENT_AT)));
}

fn a_failed_history_read_is_never_seen(jobs: &Jobs) {
    let env = Env::open(
        "seen-failed",
        jobs,
        Opts {
            tickets: vec![card(101, "Заявка", "Inbox", r#","UnreadComments":2,"CommentsSeenAt":"2026-10-01T10:00:00+00:00""#)],
            ..Opts::default()
        },
    );
    env.with(|w| w.life_code = 500);
    let seen_before = env.ticket(101).comments_seen_at;
    env.select(101);
    until(
        jobs,
        "в панели сказано (под «Перепиской»), что переписка не прочиталась: ответ сервера",
        || env.app.window.get_comments_message().contains("HTTP 500"),
    );
    env.app.window.invoke_acted();
    assert_eq!(unread(&env.app, 101), 2, "история не прочиталась — бейдж не гаснет");
    let t = env.ticket(101);
    assert_eq!((t.unread_comments, t.comments_seen_at), (2, seen_before), "и «прочитано до» не сдвинулось");
}

// =====================================================================================================================
// 5-F. Исправления после рецензий слоя 5
// =====================================================================================================================

/// Выбрана 101, панель закрыта, в панели — переписка (старый комментарий); заход принёс новый комментарий: бейдж горит,
/// переписка в памяти новая, карточку заход не перечитывал. Дальше — что сделает человек.
fn closed_panel_with_a_new_comment(tag: &str, jobs: &Jobs) -> Env {
    let env = commented_board(tag, jobs);
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        w.lives.insert(101, life(&[("2026-09-30T09:30:00", "Сидоров С.", 9, "Старый вопрос")]));
    });
    env.select(101);
    until(jobs, "старая переписка в панели", || conversation(&env.app).contains("Старый вопрос"));
    env.app.window.set_panel_open(false);
    env.with(|w| {
        w.creators.insert(101, "Прочитана при открытии панели".into());
        w.lives
            .insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Новый вопрос"), ("2026-09-30T09:30:00", "Сидоров С.", 9, "Старый вопрос")]));
    });
    env.first_pass();
    assert_eq!(unread(&env.app, 101), 1, "заход принёс чужой комментарий — бейдж");
    assert!(!env.app.window.get_panel_open(), "панель закрыта");
    env
}

// A. заход с новым комментарием перечитывает открытую карточку и бейдж не гасит
fn a_pass_with_a_new_comment_rereads_the_open_card_and_leaves_the_badge(jobs: &Jobs) {
    let env = comment_arrives_into_the_open_panel("reread", jobs);
    assert_eq!(count(&env.seen, "/api/task/101"), 2, "первый раз — выбор карточки, второй — заход: {:?}", env.seen.lock().unwrap());
    assert_eq!(unread(&env.app, 101), 1, "перечитанная карточка бейдж не гасит");
}

// B. щелчок «показать карточку» читает карточку и её переписку
fn a_click_that_shows_a_new_card_reads_the_card_and_its_history_after_the_pause(jobs: &Jobs) {
    let env =
        Env::open("click-reads", jobs, Opts { tickets: vec![card(101, "Старая", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| {
        w.list = vec![row(101, "Старая", "Открыта", NEW), row(106, "Не работает VPN", "Открыта", NEW)];
        w.lives.insert(106, life(&[(COMMENT_AT, "Сидоров С.", 9, "Пишу про VPN")]));
        w.creators.insert(106, "Прочитана при щелчке".into());
    });
    env.first_pass();
    assert_eq!((count(&env.seen, "/api/task/106"), lives(&env.seen, 106)), (0, 0), "заход новую карточку не читал");
    let clicked = Instant::now();
    env.app.window.invoke_notification_clicked();
    until(jobs, "карточка и её история прочитаны", || {
        count(&env.seen, "/api/task/106") >= 1 && lives(&env.seen, 106) >= 1
    });
    assert!(clicked.elapsed() >= PANEL_PAUSE, "прочитаны после паузы, а не сразу");
    until(jobs, "переписка новой карточки в панели", || conversation(&env.app).contains("Пишу про VPN"));
    until(jobs, "карточка в панели прочитана", || panel_creator(&env.app) == "Прочитана при щелчке");
}

fn a_click_that_shows_a_commented_card_whose_history_is_gone_reads_it_and_marks_it_seen(jobs: &Jobs) {
    let env = commented_board("click-after-f5", jobs);
    env.first_pass();
    assert_eq!((unread(&env.app, 101), lives(&env.seen, 101)), (1, 1), "заход принёс комментарий и прочитал историю");
    env.app.window.invoke_refresh_all(); // F5 забывает переписку в памяти
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    env.app.window.invoke_dialog_close();
    assert_eq!(unread(&env.app, 101), 1, "F5 бейдж не гасит");
    env.app.window.invoke_notification_clicked();
    until(jobs, "история прочитана после щелчка", || lives(&env.seen, 101) >= 2);
    until(jobs, "бейдж погас после щелчка", || unread(&env.app, 101) == 0);
    assert_eq!(env.ticket(101).comments_seen_at, Some(date(COMMENT_AT)));
}

// E. «прочитано»: ответ F5 с перепиской выбранной карточки; открытие панели
fn the_f5_answer_that_shows_the_conversation_marks_it_seen(jobs: &Jobs) {
    let env = comment_arrives_into_the_open_panel("seen-f5", jobs); // бейдж 1, панель открыта, переписка показана
    env.app.window.invoke_refresh_all(); // самой клавиши F5 здесь нет: «прочитано» — от ответа
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    assert_eq!(unread(&env.app, 101), 0, "F5 показал переписку выбранной карточки — «прочитано»");
    assert_eq!(env.ticket(101).comments_seen_at, Some(date(COMMENT_AT)));
}

fn opening_the_panel_marks_the_shown_conversation_seen(jobs: &Jobs) {
    let env = closed_panel_with_a_new_comment("seen-open", jobs);
    env.app.window.set_panel_open(true); // как Enter на доске: панель открыта, ни выбора, ни ключа
    until(jobs, "бейдж погас при открытии панели", || unread(&env.app, 101) == 0);
    assert_eq!(env.ticket(101).comments_seen_at, Some(date(COMMENT_AT)), "«прочитано до» — самый свежий показанный комментарий");
}

fn reopening_the_panel_reads_the_card_that_the_pass_left_unfresh(jobs: &Jobs) {
    // T5: заход с новым комментарием при закрытой панели карточку не читает; открыли панель — читают (она уже не свежая)
    let env = closed_panel_with_a_new_comment("reopen-reads", jobs);
    let before = count(&env.seen, "/api/task/101");
    settle(jobs, Duration::from_millis(300)); // «запроса нет» без другого признака: у потока нет способа сказать, что он ничего не делает
    assert_eq!(count(&env.seen, "/api/task/101"), before, "панель закрыта — карточку заход не читал: {:?}", env.seen.lock().unwrap());
    env.app.window.set_panel_open(true);
    until(jobs, "карточка прочитана после открытия панели", || {
        count(&env.seen, "/api/task/101") == before + 1
    });
    until(jobs, "карточка в панели прочитана", || panel_creator(&env.app) == "Прочитана при открытии панели");
}

// T4. панель закрыта — действие человека «прочитано» не ставит
fn an_action_with_the_panel_closed_marks_nothing(jobs: &Jobs) {
    let env = closed_panel_with_a_new_comment("acted-closed", jobs);
    env.app.window.invoke_acted();
    assert_eq!(unread(&env.app, 101), 1, "панель закрыта — переписку не видно, клавиша «прочитано» не ставит");
    assert_eq!(env.ticket(101).unread_comments, 1, "и в файле");
}

// H. выбор карточки без свежей переписки очищает показанное, пока тихое чтение не принесёт новую
fn selecting_a_card_without_a_fresh_history_clears_the_shown_conversation(jobs: &Jobs) {
    let env = Env::open(
        "select-clears",
        jobs,
        Opts {
            tickets: vec![card(101, "Заявка", "Inbox", OLD_STAMP), own_card(900, "Своя")], skip: Some(vec![]), ..Opts::default()
        },
    );
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Первый вопрос")]));
    });
    env.first_pass();
    env.select(101); // переписка из памяти захода — показана и «прочитана»
    assert_eq!((unread(&env.app, 101), conversation(&env.app).contains("Первый вопрос")), (0, true));
    env.select(900); // карточка без номера: читать нечего
    // второй комментарий — заход (панель на другой карточке: показывать нечего) …
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", "2026-10-06T10:00:00")];
        w.lives.insert(
            101,
            life(&[("2026-10-06T09:30:00", "Сидоров С.", 9, "Второй вопрос"), (COMMENT_AT, "Сидоров С.", 9, "Первый вопрос")]),
        );
    });
    env.pass_again();
    assert_eq!(unread(&env.app, 101), 1, "второй комментарий — бейдж");
    // … и F5, который забывает переписку в памяти
    env.app.window.invoke_refresh_all();
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    env.app.window.invoke_dialog_close();
    assert_eq!(unread(&env.app, 101), 1);
    // выбрали снова: свежей переписки нет — прежняя «показанная» не годится; ответ сервера ещё не пришёл (окно его не получило)
    env.select(101);
    assert_eq!(conversation(&env.app), "", "панель очищена до прихода новой переписки");
    assert_eq!(unread(&env.app, 101), 1, "выбор без свежей переписки «прочитано» не ставит");
    env.app.window.invoke_acted();
    assert_eq!(unread(&env.app, 101), 1, "и клавиша до прихода переписки — тоже");
}

// T3. переписка пришла по тихому чтению — «прочитано» без клавиши
fn a_quiet_read_that_brings_the_conversation_marks_it_seen_without_a_key(jobs: &Jobs) {
    let env = Env::open(
        "quiet-marks",
        jobs,
        Opts {
            tickets: vec![card(101, "Заявка", "Inbox", r#","UnreadComments":2,"CommentsSeenAt":"2026-10-01T10:00:00+00:00""#)],
            ..Opts::default()
        },
    );
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Вопрос")]));
    });
    env.select(101);
    assert_eq!(unread(&env.app, 101), 2, "переписки в памяти нет — пока бейдж горит");
    until(jobs, "бейдж погас, когда переписка пришла", || unread(&env.app, 101) == 0);
    assert_eq!(env.ticket(101).comments_seen_at, Some(date(COMMENT_AT)));
}

// I. ответ F5 и ⟳ — в панель только если карточку всё ещё выбирают
fn the_f5_answer_does_not_replace_the_conversation_of_another_selected_card(jobs: &Jobs) {
    let env = Env::open(
        "f5-moved-on",
        jobs,
        Opts { tickets: vec![card(101, "Первая", "Inbox", ""), card(102, "Вторая", "Inbox", "")], ..Opts::default() },
    );
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по первой")]));
        w.lives.insert(102, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по второй")]));
    });
    env.select(102);
    until(jobs, "переписка второй", || conversation(&env.app).contains("Ответ по второй"));
    env.select(101);
    until(jobs, "переписка первой", || conversation(&env.app).contains("Ответ по первой"));
    env.app.window.invoke_refresh_all(); // F5 с первой выбранной: её переписку и прочтёт
    env.select(102); // …а выбрали вторую: её переписка — из памяти
    assert!(conversation(&env.app).contains("Ответ по второй"), "вторая выбрана — её переписка на экране");
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    assert!(
        conversation(&env.app).contains("Ответ по второй") && !conversation(&env.app).contains("Ответ по первой"),
        "ответ F5 по первой карточке переписку второй не трогает: «{}»",
        conversation(&env.app)
    );
}

fn the_sync_answer_does_not_replace_the_conversation_of_another_selected_card(jobs: &Jobs) {
    let env = Env::open(
        "sync-moved-on",
        jobs,
        Opts { tickets: vec![card(101, "Первая", "Inbox", ""), card(102, "Вторая", "Inbox", "")], ..Opts::default() },
    );
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по первой")]));
        w.lives.insert(102, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по второй")]));
    });
    env.select(102);
    until(jobs, "переписка второй", || conversation(&env.app).contains("Ответ по второй"));
    env.select(101);
    until(jobs, "переписка первой", || conversation(&env.app).contains("Ответ по первой"));
    env.with(|w| {
        w.creators.insert(101, "Перечитана ⟳".into()); // по автору видно, что ответил именно ⟳, а не выбор карточки
    });
    env.app.window.invoke_sync(); // ⟳ первой …
    env.select(102); // … а выбрали вторую
    until(jobs, "⟳ первой ответил", || env.ticket(101).creator.as_deref() == Some("Перечитана ⟳"));
    assert!(
        conversation(&env.app).contains("Ответ по второй"),
        "ответ ⟳ по первой переписку второй не трогает: «{}»",
        conversation(&env.app)
    );
    assert!(!conversation(&env.app).contains("Ответ по первой"));
}

// M1. карточка свежая (прочитана ⟳ или F5), а переписки в памяти нет — читается только переписка
fn a_fresh_card_without_a_history_in_memory_reads_only_the_history(jobs: &Jobs) {
    let env = Env::open("fresh-no-life", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    env.with(|w| {
        w.lives.insert(101, life(&[(COMMENT_AT, "Сидоров С.", 9, "Ответ по заявке")]));
    });
    env.app.window.invoke_refresh_all(); // читает карточку и забывает переписку
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    env.app.window.invoke_dialog_close();
    assert_eq!((count(&env.seen, "/api/task/101"), lives(&env.seen, 101)), (1, 0));
    env.select(101);
    until(jobs, "переписка в панели", || conversation(&env.app).contains("Ответ по заявке"));
    assert_eq!(lives(&env.seen, 101), 1, "переписку прочитали");
    assert_eq!(count(&env.seen, "/api/task/101"), 1, "карточка свежая — второй раз не читается: {:?}", env.seen.lock().unwrap());
}

// G. перемена только в отметках — всё равно записывается
fn a_pass_whose_only_change_is_the_assigned_flag_still_saves_the_board(jobs: &Jobs) {
    let env = Env::open(
        "save-flag",
        jobs,
        Opts { tickets: vec![card(101, "Заявка", "Done", r#","AssignedToMe":true"#)], skip: Some(vec![]), ..Opts::default() },
    );
    env.first_pass(); // список пуст: «Готово» выпала из моих, ничего другого не меняется
    assert_eq!(env.ticket(101).assigned_to_me, Some(false), "перемену записали в tickets.json");
}

// J. нет settings.json — настройки по умолчанию, это не другая учётная запись
fn missing_settings_json_forgets_nothing(jobs: &Jobs) {
    let got = assigned_after_start(
        "account-no-settings",
        jobs,
        Opts {
            tickets: mine_tickets(),
            legacy_skip: Some(vec![1]),
            legacy_account: Some("https://other.example.ru|someone".into()),
            no_settings: true,
            ..Opts::default()
        },
    );
    assert_eq!(got, [Some(true), Some(true), Some(false)], "settings.json нет — «была моей» не забыто");
}

// T1. память между заходами
fn the_same_list_error_is_logged_once_over_two_failed_passes(jobs: &Jobs) {
    let env = Env::open("memory-error", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], ..Opts::default() });
    env.with(|w| w.list_code = 503);
    env.first_pass();
    env.pass_again();
    assert_eq!(my_lists(&env.seen), 2, "заходов было два");
    assert_eq!(env.state(), "не удалось обновить");
    let lines = env.log().lines().filter(|l| l.contains("503")).count();
    assert_eq!(lines, 1, "та же ошибка — в журнале один раз: {}", env.log());
}

fn who_am_i_is_asked_once_over_two_passes(jobs: &Jobs) {
    let env = Env::open("memory-me", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW)]);
    env.first_pass();
    env.pass_again();
    assert_eq!(my_lists(&env.seen), 2, "заходов было два");
    assert_eq!(count(&env.seen, "/api/user?getcurrentuserinfo"), 1, "«кто я» — раз за запуск: {:?}", env.seen.lock().unwrap());
}

fn the_reread_rotation_continues_in_the_second_pass(jobs: &Jobs) {
    // 25 выпавших из моих, и все отвечают сбоем: первый заход читает 20, второй — начинает с тех, до кого не дошёл
    let tickets: Vec<String> = (201..=225).map(|n| card(n, "Выпавшая", "InProgress", r#","AssignedToMe":true"#)).collect();
    let env = Env::open("memory-rotation", jobs, Opts { tickets, skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.card_fail = (201..=225).collect());
    env.first_pass();
    let first: Vec<i32> = (201..=225).filter(|n| count(&env.seen, &format!("/api/task/{n}")) > 0).collect();
    assert_eq!(first.len(), 20, "первый заход читает не больше 20: {first:?}");
    env.pass_again();
    let all: Vec<i32> = (201..=225).filter(|n| count(&env.seen, &format!("/api/task/{n}")) > 0).collect();
    assert_eq!(all.len(), 25, "второй заход дочитал тех, до кого первый не дошёл: прочитаны {all:?}");
}

fn f5_running_at_apply_time_means_no_closed_news(jobs: &Jobs) {
    let env = Env::open(
        "memory-f5",
        jobs,
        Opts {
            tickets: vec![card(101, "Заявка", "Inbox", ""), card(102, "Принтер", "Inbox", "")], skip: Some(vec![]), ..Opts::default()
        },
    );
    env.with(|w| {
        w.list = vec![row(101, "Заявка", "Открыта", NEW)];
        w.cards.insert(102, ("Закрыта".into(), NEW.into()));
    });
    let since = common::window::posted();
    assert!(env.app.auto_sync_now());
    wait_for_the_answer(since); // ответ захода готов, окно его ещё не применило
    env.app.window.invoke_refresh_all(); // идёт F5: он сам спросит о закрытых
    assert!(env.app.window.get_refreshing());
    until(jobs, "итог захода в заголовке", || !env.state().is_empty());
    assert!(env.notes.borrow().is_empty(), "во время F5 о закрытых не объявляем: {:?}", env.notes.borrow());
    until(jobs, "конец F5", || !env.app.window.get_refreshing());
    assert_eq!(dialog(&env.app).0, "Перенести закрытые в «Готово»?", "о закрытых спросил F5");
}

fn the_selected_cards_history_is_read_first_when_more_than_ten_are_due(jobs: &Jobs) {
    let tickets: Vec<String> = (101..=112).map(|n| card(n, &format!("Заявка {n}"), "Inbox", OLD_STAMP)).collect();
    let env = Env::open("memory-selected", jobs, Opts { tickets, skip: Some(vec![]), ..Opts::default() });
    env.with(|w| w.list = (101..=112).map(|n| row(n, &format!("Заявка {n}"), "Открыта", NEW)).collect());
    env.app.window.set_selected_key(key(112).into()); // без обратного вызова: тихое чтение не запускается
    env.first_pass();
    let read: Vec<i32> = (101..=112).filter(|n| lives(&env.seen, *n) > 0).collect();
    assert_eq!(read.len(), 10, "историй читается не больше десяти: {read:?}");
    assert!(read.contains(&112), "выбранная карточка — первой в очереди: прочитаны {read:?}");
}

// T7. уведомление не показалось — в журнал один раз
fn a_notification_that_could_not_be_shown_is_logged_once_over_two_passes(jobs: &Jobs) {
    let env =
        Env::open("notify-failed", jobs, Opts { tickets: vec![card(101, "Старая", "Inbox", "")], skip: Some(vec![]), ..Opts::default() });
    let tries = Rc::new(RefCell::new(0));
    let counter = tries.clone();
    env.app.use_notify(move |_| {
        *counter.borrow_mut() += 1;
        false
    });
    env.with(|w| w.list = vec![row(101, "Старая", "Открыта", NEW), row(106, "Первая новая", "Открыта", NEW)]);
    env.first_pass();
    env.with(|w| w.list.push(row(107, "Вторая новая", "Открыта", NEW)));
    env.pass_again();
    assert_eq!(*tries.borrow(), 2, "оба захода принесли новости — уведомление пробовали дважды");
    let lines = env.log().lines().filter(|l| l.contains("Автообновление: уведомление не показалось")).count();
    assert_eq!(lines, 1, "а в журнале одна строка: {}", env.log());
}

// =====================================================================================================================
// 27. Список «не возвращать на доску'
// =====================================================================================================================

fn deleting_a_numbered_card_adds_its_number_to_the_skip_list(jobs: &Jobs) {
    // C# `SkipOnAutoSync` → `SaveSkip`: в `settings.json`, по возрастанию
    let env = Env::open(
        "skip-delete",
        jobs,
        Opts {
            tickets: vec![card(101, "Принтер", "Inbox", ""), card(150, "Сеть", "Inbox", ""), own_card(900, "Своя")],
            skip: Some(vec![200]),
            ..Opts::default()
        },
    );
    let delete = |n: i32| {
        env.select(n);
        env.app.window.invoke_delete_card();
        assert_eq!(dialog(&env.app).0, "Удалить заявку с доски?");
        env.app.window.invoke_dialog_accept();
        env.app.save_now();
    };
    delete(150);
    assert_eq!(env.skip_state(), (Some(vec![150, 200]), Some(account_of(&env.url))), "номер удалённой — в пропусках");
    delete(101);
    assert_eq!(env.skip_state().0, Some(vec![101, 150, 200]), "по возрастанию, а не по порядку удаления");
    // без номера — в список нечего добавлять: settings.json не переписан (файл до шага — не в том виде, как пишет программа)
    let before = env.scramble_settings();
    delete(900);
    assert!(env.settings_bytes() == before, "карточка без номера settings.json не меняет");
    assert!(!env.dir.join(skip::FILE).exists(), "своего файла не появилось");
}

fn deleting_before_the_first_pass_writes_nothing(jobs: &Jobs) {
    // списка ещё нет (первый заход его заведёт): удаление ничего не пишет — первый заход учтёт карточку сам
    let env = Env::open("skip-delete-early", jobs, Opts { tickets: vec![card(101, "Принтер", "Inbox", "")], ..Opts::default() });
    let before = env.scramble_settings();
    env.select(101);
    env.app.window.invoke_delete_card();
    env.app.window.invoke_dialog_accept();
    env.app.save_now();
    assert_eq!(keys(&env.app, 0).len(), 0, "карточка удалена");
    assert_eq!(env.skip_state().0, None, "списка не было — и не появилось");
    assert!(env.settings_bytes() == before, "settings.json не переписан");
}

fn import_takes_the_imported_numbers_out_of_the_skip_list_and_rewrites_only_on_change(jobs: &Jobs) {
    let env =
        Env::open("skip-import", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![9, 7]), ..Opts::default() });
    let import = |env: &Env| {
        env.app.window.invoke_import_mine();
        until(&env.jobs, "конец импорта", || !env.app.window.get_importing());
        env.app.window.invoke_dialog_close();
    };
    // импорт принёс 7 — её из пропусков; 9 остаётся
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW), row(7, "Семь", "Открыта", NEW)]);
    import(&env);
    assert_eq!(env.skip_state(), (Some(vec![9]), Some(account_of(&env.url))));
    // импорт ничего нового не принёс — settings.json не трогается (байт в байт); C# `AllowAutoSync`: один раз на пачку и только
    // если что-то поменялось
    let before = env.scramble_settings();
    import(&env);
    assert!(env.settings_bytes() == before, "список не менялся — settings.json не переписан");
}

fn the_skip_list_is_written_in_ascending_order_whatever_order_it_was_read_in(jobs: &Jobs) {
    // C# `SaveSkip`: `skip.Order().ToArray()` — список из settings.json мог лежать как угодно
    let env = Env::open(
        "skip-order",
        jobs,
        Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![9, 7, 5]), ..Opts::default() },
    );
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW), row(7, "Семь", "Открыта", NEW)]);
    env.app.window.invoke_import_mine();
    until(&env.jobs, "конец импорта", || !env.app.window.get_importing());
    env.app.window.invoke_dialog_close();
    assert_eq!(env.skip_state().0, Some(vec![5, 9]), "7 снята, остальные — по возрастанию");
}

fn quick_capture_of_a_numbered_ticket_takes_it_out_of_the_skip_list(jobs: &Jobs) {
    let env = Env::open("skip-capture", jobs, Opts { tickets: vec![], skip: Some(vec![5, 70112]), ..Opts::default() });
    let add = |text: &str| {
        env.app.show_capture();
        env.app.capture.set_text(text.into());
        env.app.capture.invoke_edited(text.into());
        env.app.capture.invoke_accepted();
    };
    let before = env.scramble_settings();
    add("Купить картридж"); // без номера — список не трогается
    assert!(env.settings_bytes() == before, "карточка без номера settings.json не меняет");
    add(&format!("{}/Task/View/70112", env.url.trim_end_matches('/')));
    assert_eq!(env.skip_state(), (Some(vec![5]), Some(account_of(&env.url))), "добавили руками — автообновление снова ведёт её");
}

fn plus_on_board_in_the_search_window_takes_the_ticket_out_of_the_skip_list(jobs: &Jobs) {
    let env = Env::open(
        "skip-finder",
        jobs,
        Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], skip: Some(vec![5, 700001]), ..Opts::default() },
    );
    env.app.window.invoke_server_search("принтер".into());
    until(jobs, "строки поиска", || env.app.finder.get_rows().row_count() == 2);
    env.app.finder.invoke_add(0);
    assert_eq!(env.skip_state(), (Some(vec![5]), Some(account_of(&env.url))), "700001 — из пропусков");
}

/// Доска из трёх карточек с «моя»; после запуска и правки — что стало с «моя» в `tickets.json`.
fn started(tag: &str, jobs: &Jobs, o: Opts) -> (Env, Vec<Option<bool>>) {
    let env = Env::open(tag, jobs, o);
    env.select(101);
    env.app.window.invoke_edit_title("правка".into()); // следующая запись пишет все карточки
    let flags = env.file().iter().filter(|t| t.intraservice_id.is_some()).map(|t| t.assigned_to_me).collect();
    (env, flags)
}

fn assigned_after_start(tag: &str, jobs: &Jobs, o: Opts) -> Vec<Option<bool>> {
    started(tag, jobs, o).1
}

fn mine_tickets() -> Vec<String> {
    vec![
        card(101, "Раз", "Inbox", r#","AssignedToMe":true"#),
        card(102, "Два", "Inbox", r#","AssignedToMe":true"#),
        card(103, "Три", "Done", r#","AssignedToMe":false"#),
    ]
}

const KEPT: [Option<bool>; 3] = [Some(true), Some(true), Some(false)];
const OTHER: &str = "https://other.example.ru|someone";
/// Отметка в `settings.json`: время, номера минуты, папка выгрузки окна, охват — полным набором полей C#.
const MARK_IN_SETTINGS: &str =
    r#","AutoExportSince":"2026-11-24T10:00:00+00:00","AutoExportSeen":[9],"AutoExportDir":"{KB}","AutoExportMarkReach":"Mine""#;

fn another_account_forgets_who_was_mine_on_every_card(jobs: &Jobs) {
    // C# `ApplySettings`: `AutoSyncAccount != AccountKey` и он был записан → «была моей» у всех карточек, `AutoSyncSkipIds` = null,
    // `ForgetExport()` (все четыре поля отметки), потом `AutoSyncAccount = AccountKey` — и на диск, раз адрес задан
    let (env, got) = started(
        "account-other",
        jobs,
        Opts {
            tickets: mine_tickets(),
            skip: Some(vec![1]),
            skip_account: Some(OTHER.into()),
            export: true,
            more_settings: MARK_IN_SETTINGS.into(),
            ..Opts::default()
        },
    );
    assert_eq!(got, [None, None, None], "список другой учётной записи — «была моей» забыто у всех карточек");
    assert_eq!(env.skip_state(), (None, Some(account_of(&env.url))), "в settings.json — пропуски забыты, учётная запись эта");
    assert_eq!(env.mark_fields(), (None, None, None, None), "отметка выгрузки — тоже чужая: все четыре поля забыты");
}

fn a_start_with_the_account_not_stamped_stamps_it_and_saves_when_there_is_an_address(jobs: &Jobs) {
    // C#: `AutoSyncAccount` null ≠ `AccountKey` → не было записано — ничего не забываем; записываем её и сохраняем, если адрес задан
    let (env, got) = started("stamp-null", jobs, Opts { tickets: mine_tickets(), ..Opts::default() });
    assert_eq!(got, KEPT, "учётная запись не была записана — «была моей» помнится");
    assert_eq!(env.skip_state(), (None, Some(account_of(&env.url))), "учётная запись записана в settings.json, списка по-прежнему нет");
    // адреса нет (настройки по умолчанию в памяти, файл — без адреса): не сохраняем — ни записи, ни забытого
    // и прежние файлы остаются: чьи они, без адреса не сказать — не переносятся и не удаляются
    let no_url = Env::open(
        "stamp-no-url",
        jobs,
        Opts {
            settings: Some(r#"{"WipLimit":0}"#.into()),
            legacy_skip: Some(vec![1]),
            legacy_mark: Some(mark_json("{KB}", "{ACCOUNT}", "Mine", "2026-11-22T08:00:00+00:00", &[5])),
            ..Opts::default()
        },
    );
    assert!(no_url.settings_bytes() == no_url.fresh, "адреса нет — settings.json не переписан");
    assert_eq!(no_url.skip_state().1, None, "и учётной записи в нём нет");
    assert!(
        no_url.dir.join(skip::FILE).exists() && no_url.dir.join("autoexport-rs.json").exists(),
        "адреса нет — прежние файлы не удалены"
    );
}

fn a_start_with_nothing_to_change_writes_nothing(jobs: &Jobs) {
    // та же учётная запись, отметка годна, выгрузка включена, переносить нечего — settings.json не трогается (C# пишет только
    // при перемене)
    let env = Env::open(
        "nothing-to-save",
        jobs,
        Opts { skip: Some(vec![4]), export: true, more_settings: MARK_IN_SETTINGS.into(), ..Opts::default() },
    );
    assert!(env.settings_bytes() == env.fresh, "ничего не поменялось — ничего не записано");
    assert_eq!(env.mark_fields().1, Some(vec![9]), "отметка цела");
}

fn a_start_with_the_export_off_forgets_the_mark_and_saves(jobs: &Jobs) {
    // C# `ApplySettings`: `!AutoExportClosed && AutoExportSince is not null` → `ForgetExport()` и запись; учётная запись та же
    let own = Some("{ACCOUNT}".to_string());
    let env =
        Env::open("export-off-mark", jobs, Opts { skip_account: own.clone(), more_settings: MARK_IN_SETTINGS.into(), ..Opts::default() });
    assert_eq!(env.mark_fields(), (None, None, None, None), "выгрузку выключили — отметка забыта и записана");
    assert_eq!(env.skip_state().1, Some(account_of(&env.url)), "учётная запись не тронута");
    // отметки нет — нечего забывать, нечего писать
    let env = Env::open("export-off-no-mark", jobs, Opts { skip_account: own, ..Opts::default() });
    assert!(env.settings_bytes() == env.fresh, "отметки нет — settings.json не переписан");
}

fn forgetting_who_was_mine_is_saved_at_once_and_the_old_file_is_gone(jobs: &Jobs) {
    // 5-G (1) по-новому: список TicketBoard.exe без учётной записи берётся; свой файл — другой учётной записи. Решение «сегодняшнее»
    // (`skip::start`): «была моей» забыть, список — какой есть, учётная запись — этой; свой файл — устарел, удалён
    let (env, got) = started(
        "account-once",
        jobs,
        Opts {
            tickets: mine_tickets(),
            legacy_skip: Some(vec![1]),
            legacy_account: Some(OTHER.into()),
            more_settings: r#","AutoSyncSkipIds":[5]"#.into(),
            ..Opts::default()
        },
    );
    assert_eq!(got, [None, None, None], "забытое записано без других правок");
    assert_eq!(env.skip_state(), (Some(vec![5]), Some(account_of(&env.url))), "учётная запись — этой: следующий запуск не забудет снова");
    assert!(!env.dir.join(skip::FILE).exists(), "прежний файл удалён");
}

fn a_read_only_board_forgets_nothing_writes_nothing_and_deletes_nothing(jobs: &Jobs) {
    let (env, got) = started(
        "account-ro",
        jobs,
        Opts {
            tickets: mine_tickets(),
            skip: Some(vec![1]),
            skip_account: Some(OTHER.into()),
            legacy_skip: Some(vec![2]),
            legacy_mark: Some(mark_json("{KB}", "{ACCOUNT}", "Mine", "2026-11-22T08:00:00+00:00", &[5])),
            export: true,
            more_settings: MARK_IN_SETTINGS.into(),
            read_only: true,
            ..Opts::default()
        },
    );
    assert_eq!(got, KEPT, "доска только для чтения — «была моей» не забыто");
    assert!(env.settings_bytes() == env.fresh, "settings.json — байт в байт");
    assert!(env.dir.join(skip::FILE).exists() && env.dir.join("autoexport-rs.json").exists(), "прежние файлы не удалены");
    // выгрузка выключена, отметка стоит: только чтение её не забывает и не пишет (C# забыл бы и записал — у него писать можно)
    let env = Env::open(
        "export-off-ro",
        jobs,
        Opts { skip_account: Some("{ACCOUNT}".into()), more_settings: MARK_IN_SETTINGS.into(), read_only: true, ..Opts::default() },
    );
    assert!(env.settings_bytes() == env.fresh, "выгрузка выключена, но доска только для чтения — settings.json байт в байт");
}

fn a_read_only_board_leaves_the_folder_byte_identical_even_with_stale_files_of_another_account(jobs: &Jobs) {
    // settings.json — этой учётной записи, прежние файлы — другой: хозяин их удалил бы как устаревшие, доска только для чтения — нет
    let env = Env::open(
        "ro-folder",
        jobs,
        Opts {
            skip: Some(vec![5]),
            legacy_skip: Some(vec![1]),
            legacy_account: Some(OTHER.into()),
            legacy_mark: Some(mark_json("{KB}", OTHER, "Mine", "2026-11-22T08:00:00+00:00", &[5])),
            read_only: true,
            ..Opts::default()
        },
    );
    let names = |l: &[(String, Vec<u8>)]| l.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert!(
        env.listing_now() == env.listing_before,
        "папка байт в байт та же: ничего не записано, не перенесено, не удалено (было {:?}, стало {:?})",
        names(&env.listing_before),
        names(&env.listing_now())
    );
}

fn a_read_only_board_reads_the_settings_it_does_not_write(jobs: &Jobs) {
    // читает настоящие настройки (адрес из файла), а не значения по умолчанию; свойство окна `can-check` ушло (его никто не читал)
    let env = Env::open("ro-reads", jobs, Opts { read_only: true, ..Opts::default() });
    assert_eq!(env.app.base_url(), env.url, "адрес из settings.json прочитан, а не значение по умолчанию");
    // испорчен — доска говорит об этом и файл не затирает
    let env = Env::open("ro-corrupt", jobs, Opts { settings: Some("{ \"WipLimit\": ".into()), read_only: true, ..Opts::default() });
    let notice = env.app.window.get_notice().to_string();
    assert!(
        notice.starts_with("settings.json испорчен — пока настройки по умолчанию, файл не затирается. "),
        "в уведомлении — причина: {notice}"
    );
    assert!(env.settings_bytes() == env.fresh, "испорченный файл не тронут");
}

fn the_account_forgotten_on_the_cards_is_saved_without_any_other_edit(jobs: &Jobs) {
    // другая учётная запись: «была моей» забыта у всех — и доска записана сама (`dirty`), без правки карточки
    let env = Env::open(
        "forget-dirty",
        jobs,
        Opts { tickets: mine_tickets(), skip: Some(vec![1]), skip_account: Some(OTHER.into()), ..Opts::default() },
    );
    env.app.save_now();
    let text = fs::read_to_string(env.dir.join("tickets.json")).unwrap();
    assert!(!text.contains("AssignedToMe"), "в tickets.json «была моей» не осталось: {text}");
}

fn the_same_account_and_unreadable_settings_forget_nothing(jobs: &Jobs) {
    let (env, same) = started("account-same", jobs, Opts { tickets: mine_tickets(), skip: Some(vec![1]), ..Opts::default() });
    assert_eq!(same, KEPT, "та же учётная запись — всё помнится");
    assert!(env.settings_bytes() == env.fresh, "и ничего не записано");
    // settings.json испорчен: прочитан не будет — настройки по умолчанию, это не «другая учётная запись», и переносить нечего
    let legacy = || Opts {
        tickets: mine_tickets(),
        legacy_skip: Some(vec![1]),
        legacy_account: Some(OTHER.into()),
        legacy_mark: Some(mark_json("{KB}", "{ACCOUNT}", "Mine", "2026-11-22T08:00:00+00:00", &[5])),
        ..Opts::default()
    };
    let (env, corrupt) = started("account-corrupt", jobs, Opts { settings: Some("{ \"WipLimit\": ".into()), ..legacy() });
    assert_eq!(corrupt, KEPT, "settings.json не прочитан — ничего не забыто");
    assert!(env.dir.join(skip::FILE).exists() && env.dir.join("autoexport-rs.json").exists(), "испорчен — прежние файлы на месте");
    assert_eq!(env.skip_state(), (None, None), "настройки по умолчанию: ни списка, ни учётной записи");
    // не прочитан (на месте файла папка) — то же
    let (env, unread) = started("account-unread", jobs, Opts { unreadable_settings: true, ..legacy() });
    assert_eq!(unread, KEPT, "settings.json не прочитан — ничего не забыто");
    assert!(env.dir.join(skip::FILE).exists() && env.dir.join("autoexport-rs.json").exists(), "не прочитан — прежние файлы на месте");
    assert!(env.dir.join("settings.json").is_dir(), "и settings.json не тронут");
}

// ---------- перенос прежних файлов ----------

/// Прежний `autosync-rs.json`-подобный «свой» файл отметки: `{"folder", "account", "reach", "since", "seen"}`.
fn mark_json(folder: &str, account: &str, reach: &str, since: &str, seen: &[i32]) -> String {
    serde_json::json!({"folder": folder, "account": account, "reach": reach, "since": since, "seen": seen}).to_string()
}

const FILE_SINCE: &str = "2026-11-22T08:00:00+00:00";

/// Окно с выгрузкой и прежним файлом отметки; `settings_mark` — отметка в `settings.json` уже есть.
fn moved_mark(tag: &str, jobs: &Jobs, legacy: String, settings_mark: &str, more: Opts) -> (Env, MarkFields) {
    let env = Env::open(tag, jobs, Opts { legacy_mark: Some(legacy), more_settings: settings_mark.into(), export: true, ..more });
    let fields = env.mark_fields();
    (env, fields)
}

fn kb_of(env: &Env) -> Option<String> {
    Some(env.dir.join("kb").display().to_string())
}

fn the_own_mark_of_this_account_folder_and_reach_becomes_the_mark_in_settings_json(jobs: &Jobs) {
    let (env, got) = moved_mark("mark-move", jobs, mark_json("{KB}", "{ACCOUNT}", "Mine", FILE_SINCE, &[5]), "", Opts::default());
    assert_eq!(got, (Some(when(FILE_SINCE)), Some(vec![5]), kb_of(&env), Some(ExportReach::Mine)), "отметка прежнего файла — отметка C#");
    assert!(!env.dir.join("autoexport-rs.json").exists(), "прежний файл удалён");
    // второй запуск: переносить нечего, settings.json не переписан
    let after = env.scramble_settings();
    let second = App::open(env.dir.path(), true).unwrap();
    assert!(env.settings_bytes() == after, "второй запуск ничего не переносит и не пишет");
    drop(second);
}

fn a_moved_mark_keeps_the_folder_as_it_is_typed_in_the_settings(jobs: &Jobs) {
    // C# `FolderSetting` = `KnowledgeDir.Trim()`: папка по умолчанию — пустая строка, хотя в прежнем файле лежал полный путь к ней
    let env = Env::open(
        "mark-default-folder",
        jobs,
        Opts {
            legacy_mark: Some(mark_json("{DIR}/knowledge", "{ACCOUNT}", "Mine", FILE_SINCE, &[5])),
            more_settings: r#","AutoExportClosed":true"#.into(),
            ..Opts::default()
        },
    );
    assert_eq!(
        env.mark_fields(),
        (Some(when(FILE_SINCE)), Some(vec![5]), Some(String::new()), Some(ExportReach::Mine)),
        "в отметке — папка, как в настройках (пусто), не путь из прежнего файла"
    );
}

fn a_mark_of_another_account_folder_or_reach_is_not_moved_and_the_file_is_deleted(jobs: &Jobs) {
    let none = (None, None, None, None);
    for (what, text) in [
        ("другая учётная запись", mark_json("{KB}", OTHER, "Mine", FILE_SINCE, &[5])),
        ("другая папка", mark_json("/elsewhere/kb", "{ACCOUNT}", "Mine", FILE_SINCE, &[5])),
        ("другой охват", mark_json("{KB}", "{ACCOUNT}", "Closed", FILE_SINCE, &[5])),
        ("файл не читается", "{ \"folder\": ".into()),
    ] {
        let (env, got) = moved_mark(&format!("mark-skip-{}", what.len()), jobs, text, "", Opts::default());
        assert_eq!(got, none, "{what}: отметка не переносится");
        assert!(!env.dir.join("autoexport-rs.json").exists(), "{what}: прежний файл устарел — удалён");
    }
}

fn the_mark_in_settings_json_wins_only_when_it_is_for_the_same_folder_and_reach_and_not_earlier(jobs: &Jobs) {
    let file = || mark_json("{KB}", "{ACCOUNT}", "Mine", FILE_SINCE, &[5]);
    let theirs = |since: &str, dir: &str, reach: &str| {
        format!(r#","AutoExportSince":"{since}","AutoExportSeen":[9],"AutoExportDir":"{dir}","AutoExportMarkReach":{reach}"#)
    };
    let kept = |since: &str, reach: Option<ExportReach>, env: &Env| (Some(when(since)), Some(vec![9]), kb_of(env), reach);
    let moved = |env: &Env| (Some(when(FILE_SINCE)), Some(vec![5]), kb_of(env), Some(ExportReach::Mine));
    // позже — остаётся своя
    let (env, got) = moved_mark("mark-later", jobs, file(), &theirs("2026-11-24T10:00:00+00:00", "{KB}", r#""Mine""#), Opts::default());
    assert_eq!(got, kept("2026-11-24T10:00:00+00:00", Some(ExportReach::Mine), &env), "в settings.json позже — остаётся");
    // ровно столько же — тоже остаётся (и номера её, не файла)
    let (env, got) = moved_mark("mark-equal", jobs, file(), &theirs(FILE_SINCE, "{KB}", r#""Mine""#), Opts::default());
    assert_eq!(got, kept(FILE_SINCE, Some(ExportReach::Mine), &env), "в settings.json столько же — остаётся");
    // раньше — переносится
    let (env, got) = moved_mark("mark-earlier", jobs, file(), &theirs("2026-11-20T10:00:00+00:00", "{KB}", r#""Mine""#), Opts::default());
    assert_eq!(got, moved(&env), "в settings.json раньше — заменена прежней");
    // позже, но для другой папки — переносится
    let (env, got) =
        moved_mark("mark-folder", jobs, file(), &theirs("2026-11-24T10:00:00+00:00", "/elsewhere/kb", r#""Mine""#), Opts::default());
    assert_eq!(got, moved(&env), "в settings.json позже, но для другой папки — заменена");
    // позже, но для другого охвата — переносится
    let (env, got) = moved_mark("mark-reach", jobs, file(), &theirs("2026-11-24T10:00:00+00:00", "{KB}", r#""Closed""#), Opts::default());
    assert_eq!(got, moved(&env), "в settings.json позже, но для другого охвата — заменена");
    // папка отметки не записана (null; C#: `AutoExportDir is { }` — годится любая): позже — остаётся
    let (env, got) = moved_mark(
        "mark-null-dir",
        jobs,
        file(),
        r#","AutoExportSince":"2026-11-24T10:00:00+00:00","AutoExportSeen":[9],"AutoExportDir":null,"AutoExportMarkReach":"Mine""#,
        Opts::default(),
    );
    assert_eq!(got, (Some(when("2026-11-24T10:00:00+00:00")), Some(vec![9]), None, Some(ExportReach::Mine)), "{:?}", env.dir.path());
    // охват null — «мои», как у C#: позже — остаётся (с null)
    let (env, got) = moved_mark("mark-null-reach", jobs, file(), &theirs("2026-11-24T10:00:00+00:00", "{KB}", "null"), Opts::default());
    assert_eq!(got, kept("2026-11-24T10:00:00+00:00", None, &env), "охват null — это «мои»: отметка того же охвата, позже — остаётся");
}

fn a_mark_is_forgotten_after_the_move_when_the_export_is_off_or_the_account_is_another(jobs: &Jobs) {
    // порядок решения: сначала перенос, потом правила `ApplySettings` — выгрузка выключена: отметка забыта
    let env = Env::open(
        "mark-move-off",
        jobs,
        Opts { legacy_mark: Some(mark_json("", "{ACCOUNT}", "Mine", FILE_SINCE, &[5])), ..Opts::default() },
    );
    assert_eq!(env.mark_fields(), (None, None, None, None), "выгрузка выключена — перенесённая отметка забыта");
    assert!(!env.dir.join("autoexport-rs.json").exists(), "файл удалён");
    // в settings.json записана другая учётная запись, а прежняя отметка — этой (файл помечен ею): смена учётной записи забывает
    // отметку settings.json (она той, другой), а своя отметка этой учётной записи переносится — она не чужая
    let (env, got) = moved_mark(
        "mark-move-other-stamp",
        jobs,
        mark_json("{KB}", "{ACCOUNT}", "Mine", FILE_SINCE, &[5]),
        "",
        Opts { skip_account: Some(OTHER.into()), ..Opts::default() },
    );
    assert_eq!(got, (Some(when(FILE_SINCE)), Some(vec![5]), kb_of(&env), Some(ExportReach::Mine)), "своя отметка этой учётной записи");
    assert_eq!(env.skip_state().1, Some(account_of(&env.url)));
}

fn a_mark_of_another_account_in_settings_json_never_survives_the_move(jobs: &Jobs) {
    // в settings.json — отметка другой учётной записи (её `AutoSyncAccount`), позже своей; прежний список пропусков этой
    // учётной записи ставит в settings.json её отметку учётной записи, и правило `ApplySettings` уже ничего не видит: чужая
    // отметка должна уйти раньше — иначе выгрузка этой учётной записи пошла бы с чужой отметки и пропустила свои заявки
    let theirs =
        r#","AutoExportSince":"2026-11-24T10:00:00+00:00","AutoExportSeen":[9],"AutoExportDir":"{KB}","AutoExportMarkReach":"Mine""#;
    let (env, got) = moved_mark(
        "mark-foreign-later",
        jobs,
        mark_json("{KB}", "{ACCOUNT}", "Mine", FILE_SINCE, &[5]),
        theirs,
        Opts { skip_account: Some(OTHER.into()), legacy_skip: Some(vec![3]), ..Opts::default() },
    );
    assert_eq!(
        got,
        (Some(when(FILE_SINCE)), Some(vec![5]), kb_of(&env), Some(ExportReach::Mine)),
        "своя отметка, не чужая, хоть та и позже"
    );
    // своей отметки нет — чужая всё равно забыта: выгрузка начнёт с недели назад
    let env = Env::open(
        "mark-foreign-only",
        jobs,
        Opts {
            more_settings: theirs.into(),
            export: true,
            skip_account: Some(OTHER.into()),
            legacy_skip: Some(vec![3]),
            ..Opts::default()
        },
    );
    assert_eq!(env.mark_fields(), (None, None, None, None), "отметка другой учётной записи забыта");
    assert_eq!(env.skip_state().1, Some(account_of(&env.url)));
}

fn the_own_skip_file_of_this_account_moves_into_settings_json_and_is_deleted(jobs: &Jobs) {
    let env = Env::open("skip-move", jobs, Opts { legacy_skip: Some(vec![7, 3]), ..Opts::default() });
    assert_eq!(env.skip_state(), (Some(vec![3, 7]), Some(account_of(&env.url))), "номера — в settings.json по возрастанию");
    assert!(!env.dir.join(skip::FILE).exists(), "прежний файл удалён");
    let after = env.scramble_settings();
    let second = App::open(env.dir.path(), true).unwrap();
    assert!(env.settings_bytes() == after, "второй запуск ничего не переносит и не пишет");
    drop(second);
    // и свой файл другой учётной записи — не переносится, а удаляется
    let env = Env::open(
        "skip-move-other",
        jobs,
        Opts { legacy_skip: Some(vec![7, 3]), legacy_account: Some(OTHER.into()), skip: Some(vec![4]), ..Opts::default() },
    );
    assert_eq!(env.skip_state().0, Some(vec![4]), "чужие номера не перенесены");
    assert!(!env.dir.join(skip::FILE).exists(), "чужой прежний файл устарел — удалён");
}

/// Строки (C# `MainViewModel.ApplySettings` и прежний `skip::start`): (свой файл, учётная запись в settings.json, список в
/// нём) → (список после запуска, «была моей» забыто). Ответы — сегодняшнего `skip::start`: карточка А1-2 велит сохранить их.
#[allow(clippy::type_complexity)]
const START_TABLE: &[(Option<&str>, Option<&str>, Option<&[i32]>, Option<&[i32]>, bool)] = &[
    (None, None, None, None, false),
    (None, None, Some(&[4, 2]), Some(&[4, 2]), false),
    (None, Some("this"), None, None, false),
    (None, Some("this"), Some(&[4, 2]), Some(&[4, 2]), false),
    (None, Some("other"), None, None, true),
    (None, Some("other"), Some(&[4, 2]), None, true),
    (Some("this"), None, None, Some(&[3, 7]), false),
    (Some("this"), None, Some(&[4, 2]), Some(&[2, 3, 4, 7]), false),
    (Some("this"), Some("this"), None, Some(&[3, 7]), false),
    (Some("this"), Some("this"), Some(&[4, 2]), Some(&[2, 3, 4, 7]), false),
    (Some("this"), Some("other"), None, Some(&[3, 7]), false),
    (Some("this"), Some("other"), Some(&[4, 2]), Some(&[3, 7]), false),
    (Some("other"), None, None, None, true),
    (Some("other"), None, Some(&[4, 2]), Some(&[4, 2]), true),
    (Some("other"), Some("this"), None, None, false),
    (Some("other"), Some("this"), Some(&[4, 2]), Some(&[4, 2]), false),
    (Some("other"), Some("other"), None, None, true),
    (Some("other"), Some("other"), Some(&[4, 2]), None, true),
];

fn the_start_keeps_every_decision_of_the_old_start_for_the_account_and_the_lists(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for (i, (own, account, list, saved, forget)) in START_TABLE.iter().enumerate() {
        let who = |w: &str| if w == "this" { "{ACCOUNT}".to_string() } else { OTHER.to_string() };
        let (env, got) = started(
            &format!("table-{i}"),
            jobs,
            Opts {
                tickets: mine_tickets(),
                skip: list.map(<[i32]>::to_vec),
                skip_account: account.map(who),
                no_stamp: account.is_none(),
                legacy_skip: own.map(|_| vec![7, 3]),
                legacy_account: own.map(who),
                ..Opts::default()
            },
        );
        let want_assigned: Vec<Option<bool>> = if *forget { vec![None; 3] } else { KEPT.to_vec() };
        let state = env.skip_state();
        if got != want_assigned || state != (saved.map(<[i32]>::to_vec), Some(account_of(&env.url))) || env.dir.join(skip::FILE).exists() {
            wrong.push(format!(
                "строка {i} {:?}: «была моей» {got:?} (ждали {want_assigned:?}), settings.json {state:?} (ждали {saved:?} и эту учётную запись), файл {}",
                (own, account, list),
                if env.dir.join(skip::FILE).exists() { "остался" } else { "удалён" }
            ));
        }
    }
    assert!(wrong.is_empty(), "расходятся строки:\n{}", wrong.join("\n"));
}

// ---------- запись списка ----------

fn a_failed_save_of_the_list_logs_the_text_of_csharp_and_the_list_stays_right(jobs: &Jobs) {
    // C# `SaveSkip`: `LogSaveError` — «Не удалось сохранить settings.json: …»; в памяти список верный — до следующей записи
    let env = Env::open(
        "skip-unsaved",
        jobs,
        Opts { tickets: vec![card(101, "Раз", "Inbox", ""), card(150, "Два", "Inbox", "")], skip: Some(vec![5]), ..Opts::default() },
    );
    let delete = |n: i32| {
        env.select(n);
        env.app.window.invoke_delete_card();
        env.app.window.invoke_dialog_accept();
        env.app.save_now();
    };
    fs::remove_file(env.dir.join("settings.json")).unwrap();
    fs::create_dir(env.dir.join("settings.json")).unwrap(); // на месте файла папка: подмена не выйдет
    delete(101);
    let log = env.log();
    assert_eq!(log.matches("Не удалось сохранить settings.json: ").count(), 1, "в errors.log — одна строка C#: {log}");
    fs::remove_dir(env.dir.join("settings.json")).unwrap();
    delete(150);
    assert_eq!(env.skip_state().0, Some(vec![5, 101, 150]), "в памяти список был верным: следующая запись несёт обе удалённые");
}

fn a_failed_save_of_the_export_mark_logs_the_text_of_csharp(jobs: &Jobs) {
    // C# `KeepMark`: `LogSaveError` — «Не удалось сохранить settings.json: …»; заход при этом проходит
    let env = Env::open("mark-unsaved", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], export: true, ..Opts::default() });
    fs::remove_file(env.dir.join("settings.json")).unwrap();
    fs::create_dir(env.dir.join("settings.json")).unwrap();
    assert!(env.app.auto_export_now());
    until(jobs, "строка автовыгрузки в подсказке трея", || env.app.tray_tip().contains("база знаний"));
    until(jobs, "строка C# в errors.log", || env.log().contains("Не удалось сохранить settings.json: "));
}

// ---------- сервер и состояние двух половин ----------

fn the_sync_list_and_the_export_mark_live_in_one_settings_json_and_do_not_erase_each_other(jobs: &Jobs) {
    // автообновление пишет список, автовыгрузка — отметку, оба — в один `settings.json`: ни одна запись не затирает чужое
    let env =
        Env::open("shared-sync-first", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], export: true, ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW), row(105, "Давняя", "Открыта", NEW)]);
    env.app.auto_tick(); // заход автообновления, за ним — автовыгрузки
    until(jobs, "строка автовыгрузки в подсказке трея", || env.app.tray_tip().contains("база знаний"));
    assert_eq!(env.skip_state(), (Some(vec![105]), Some(account_of(&env.url))), "список автообновления цел после записи отметки");
    let (since, seen, dir, reach) = env.mark_fields();
    assert!(since.is_some() && seen.is_some(), "отметка записана: {since:?} {seen:?}");
    assert_eq!((dir, reach), (kb_of(&env), Some(ExportReach::Mine)), "папка и охват — этого захода");
    // удалили карточку — список пишет окно, отметка выгрузки остаётся
    env.select(101);
    env.app.window.invoke_delete_card();
    env.app.window.invoke_dialog_accept();
    assert_eq!(env.skip_state().0, Some(vec![101, 105]));
    assert!(env.mark_fields().0.is_some(), "отметка цела после записи списка");
}

fn an_export_mark_written_first_survives_the_sync_list_written_after_it(jobs: &Jobs) {
    let env =
        Env::open("shared-export-first", jobs, Opts { tickets: vec![card(101, "Заявка", "Inbox", "")], export: true, ..Opts::default() });
    env.with(|w| w.list = vec![row(101, "Заявка", "Открыта", NEW), row(105, "Давняя", "Открыта", NEW)]);
    assert!(env.app.auto_export_now(), "заход автовыгрузки начат");
    until(jobs, "строка автовыгрузки в подсказке трея", || env.app.tray_tip().contains("база знаний"));
    let mark = env.mark_fields();
    assert!(mark.0.is_some(), "отметка записана");
    env.first_pass(); // первый заход автообновления — список в settings.json
    assert_eq!(env.skip_state().0, Some(vec![105]), "список записан");
    assert_eq!(env.mark_fields(), mark, "и отметка выгрузки осталась такой, какой была");
}

// =====================================================================================================================
// 28. Двойной щелчок по карточке
// =====================================================================================================================

fn double_click_opens_only_a_web_link(jobs: &Jobs) {
    let url = |n: i32, u: &str| card(n, "Заявка", "Inbox", &format!(r#","Url":"{u}""#));
    let env = Env::open(
        "open-card",
        jobs,
        Opts {
            tickets: vec![
                url(101, "http://hd.example.ru/Task/View/101"),
                url(102, "ftp://hd.example.ru/file"),
                url(103, ""),
                url(104, "file:///C:/Windows/notepad.exe"),
                url(105, "HTTPS://hd.example.ru/Task/View/105"),
            ],
            ..Opts::default()
        },
    );
    for n in [101, 102, 103, 104, 105] {
        env.app.window.invoke_open_card(key(n).into());
    }
    assert_eq!(
        *env.opened.borrow(),
        ["http://hd.example.ru/Task/View/101", "HTTPS://hd.example.ru/Task/View/105"],
        "в оболочку уходят только http(s): пустая ссылка, ftp и file — нет"
    );
    env.app.window.invoke_open_card("нет-такой-карточки".into());
    assert_eq!(env.opened.borrow().len(), 2, "неизвестная карточка — ничего");
}

fn two_quick_clicks_on_a_card_open_its_link(jobs: &Jobs) {
    // настоящие нажатия мыши в безэкранном окне: первый щелчок выбирает карточку, второй в пределах двойного — открывает ссылку
    let env = Env::open(
        "double-click",
        jobs,
        Opts { tickets: vec![card(101, "Принтер", "Inbox", r#","Url":"http://hd.example.ru/Task/View/101""#)], ..Opts::default() },
    );
    env.app.window.window().set_size(slint::PhysicalSize::new(1100, 720));
    env.app.window.show().unwrap();
    let click = || {
        use slint::platform::{PointerEventButton, WindowEvent};
        let w = env.app.window.window();
        let position = slint::LogicalPosition::new(100.0, 110.0); // первая карточка «Входящих» (как в `ui.rs`)
        w.dispatch_event(WindowEvent::PointerMoved { position });
        w.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
        w.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
        slint::platform::update_timers_and_animations();
    };
    click();
    assert_eq!(env.app.window.get_selected_key(), key(101).as_str(), "первый щелчок выбрал карточку");
    assert!(env.opened.borrow().is_empty(), "одного щелчка мало: {:?}", env.opened.borrow());
    click();
    assert_eq!(*env.opened.borrow(), ["http://hd.example.ru/Task/View/101"], "двойной щелчок — ссылка заявки");
}

// =====================================================================================================================

type Section = (&'static str, fn(&Jobs));

#[test]
fn the_board_window_with_auto_sync() {
    let (_windows, jobs) = common::window::install();
    let sections: &[Section] = &[
        ("22. период таймера", the_timer_period_follows_the_settings),
        ("22. заход не начат и ничего не спрашивает", a_pass_that_cannot_run_is_not_started_and_asks_nothing),
        ("22. второй вызов до применения — нет", a_second_call_before_the_answer_is_applied_starts_nothing),
        ("22. идёт импорт — пропуск", a_pass_is_skipped_while_import_runs),
        ("22. идёт F5 — пропуск", a_pass_is_skipped_while_f5_runs),
        ("22. тик: обновление, потом выгрузка", the_tick_runs_the_sync_pass_and_after_it_the_export_pass),
        ("22. тик: обновление занято — выгрузка сразу", the_tick_runs_the_export_at_once_when_the_sync_pass_is_busy),
        ("23. новая заявка — наверх «Входящих», запись, одно уведомление", a_new_ticket_goes_on_top_of_inbox_is_saved_and_announced_once),
        ("23. статусы — на карточки, без новостей — тишина", statuses_reach_the_cards_and_a_pass_without_news_says_nothing),
        ("23. закрытая на сервере — счётчик и уведомление", a_ticket_closed_on_the_server_is_counted_in_the_title_and_announced),
        ("23. список не пришёл — «не удалось», журнал", a_failed_list_says_so_in_the_title_and_the_log_and_leaves_the_board),
        ("23. первый заход пишет пропуски", the_first_pass_with_a_whole_list_writes_the_skip_list),
        ("24. щелчок по закрытым — вопрос, «Перенести»", a_click_on_closed_asks_like_f5_and_accept_moves_them_to_done),
        ("24. щелчок по закрытым — «Оставить»", a_click_on_closed_with_keep_open_remembers_the_status_and_clears_the_counter),
        ("24–25. руками в «Готово» — счётчик и вопрос без неё", a_hand_move_to_done_drops_the_counter_and_the_click_skips_that_card),
        ("24. щелчок, пока идёт F5 — ничего", a_click_while_f5_runs_does_nothing),
        ("25. счётчик после F5 и «Оставить»", the_counter_is_recomputed_after_f5_keeps_a_ticket_open),
        ("24. щелчок по новой заявке — выбрана, панель открыта", a_click_on_a_new_ticket_selects_it_and_opens_the_panel),
        ("24. щелчок по новой заявке — и на виду", a_click_on_a_new_ticket_brings_it_into_view),
        (
            "24а. щелчок возвращает карточку — без её старого ответа под ⟳",
            a_click_that_shows_a_card_again_does_not_bring_back_its_old_sync_answer,
        ),
        ("24. щелчок без уведомления — ничего", a_click_with_no_notification_does_nothing),
        ("26. история при выборе, пауза, кэш", selecting_a_card_reads_its_history_after_the_pause_and_keeps_it_for_two_minutes),
        ("26. история захода — в память панели", a_pass_that_read_a_history_fills_the_memory_of_the_panel),
        ("26. выбор — «прочитано»", selecting_the_card_marks_its_comments_seen),
        ("26. новый комментарий в открытой панели — клавиша", new_comments_in_the_open_panel_are_read_by_a_key_on_the_board),
        ("26. новый комментарий в открытой панели — ⟳", new_comments_in_the_open_panel_are_read_by_the_sync_button),
        ("26. щелчок по уведомлению — «прочитано»", a_click_on_the_notification_that_shows_the_card_marks_it_seen),
        ("26. сбой истории — не «прочитано»", a_failed_history_read_is_never_seen),
        (
            "5-F A. заход с новым комментарием перечитывает карточку, бейдж горит",
            a_pass_with_a_new_comment_rereads_the_open_card_and_leaves_the_badge,
        ),
        (
            "5-F B. щелчок читает новую карточку и её переписку",
            a_click_that_shows_a_new_card_reads_the_card_and_its_history_after_the_pause,
        ),
        (
            "5-F B. щелчок после F5 читает переписку и гасит бейдж",
            a_click_that_shows_a_commented_card_whose_history_is_gone_reads_it_and_marks_it_seen,
        ),
        ("5-F E. ответ F5 с перепиской — «прочитано»", the_f5_answer_that_shows_the_conversation_marks_it_seen),
        ("5-F E. открытие панели — «прочитано»", opening_the_panel_marks_the_shown_conversation_seen),
        ("5-F T5. открытие панели читает карточку, что заход не читал", reopening_the_panel_reads_the_card_that_the_pass_left_unfresh),
        ("5-F T4. панель закрыта — клавиша не «прочитано»", an_action_with_the_panel_closed_marks_nothing),
        ("5-F H. выбор без свежей переписки очищает показанное", selecting_a_card_without_a_fresh_history_clears_the_shown_conversation),
        (
            "5-F T3. тихое чтение с перепиской — «прочитано» без клавиши",
            a_quiet_read_that_brings_the_conversation_marks_it_seen_without_a_key,
        ),
        (
            "5-F I. ответ F5 не подменяет переписку другой карточки",
            the_f5_answer_does_not_replace_the_conversation_of_another_selected_card,
        ),
        (
            "5-F I. ответ ⟳ не подменяет переписку другой карточки",
            the_sync_answer_does_not_replace_the_conversation_of_another_selected_card,
        ),
        (
            "5-F M1. свежая карточка без переписки — читается только переписка",
            a_fresh_card_without_a_history_in_memory_reads_only_the_history,
        ),
        ("5-F G. перемена только в «моя» — запись доски", a_pass_whose_only_change_is_the_assigned_flag_still_saves_the_board),
        ("5-F J. нет settings.json — «была моей» помнится", missing_settings_json_forgets_nothing),
        ("5-F T1. одна ошибка списка — один раз в журнале", the_same_list_error_is_logged_once_over_two_failed_passes),
        ("5-F T1. «кто я» — один раз за два захода", who_am_i_is_asked_once_over_two_passes),
        ("5-F T1. перечитывание идёт по кругу", the_reread_rotation_continues_in_the_second_pass),
        ("5-F T1. идёт F5 — о закрытых не объявляется", f5_running_at_apply_time_means_no_closed_news),
        ("5-F T1. выбранная карточка — первой в очереди переписки", the_selected_cards_history_is_read_first_when_more_than_ten_are_due),
        ("5-F T7. уведомление не показалось — в журнал один раз", a_notification_that_could_not_be_shown_is_logged_once_over_two_passes),
        ("27. удаление — в пропуски", deleting_a_numbered_card_adds_its_number_to_the_skip_list),
        ("27. удаление до первого захода — ничего не пишется", deleting_before_the_first_pass_writes_nothing),
        ("27. импорт — из пропусков", import_takes_the_imported_numbers_out_of_the_skip_list_and_rewrites_only_on_change),
        ("27. быстрое добавление — из пропусков", quick_capture_of_a_numbered_ticket_takes_it_out_of_the_skip_list),
        ("27. «+ На доску» — из пропусков", plus_on_board_in_the_search_window_takes_the_ticket_out_of_the_skip_list),
        ("27. другая учётная запись — «моя» забыта", another_account_forgets_who_was_mine_on_every_card),
        ("27. та же запись и битые настройки — не забыто", the_same_account_and_unreadable_settings_forget_nothing),
        (
            "5-G 1. «была моей» забыто — записано сразу, прежний файл удалён",
            forgetting_who_was_mine_is_saved_at_once_and_the_old_file_is_gone,
        ),
        (
            "А1-2. учётная запись не записана — записывается, с адресом",
            a_start_with_the_account_not_stamped_stamps_it_and_saves_when_there_is_an_address,
        ),
        (
            "А1-5. только чтение — папка байт в байт",
            a_read_only_board_leaves_the_folder_byte_identical_even_with_stale_files_of_another_account,
        ),
        ("А1-5. только чтение читает настройки", a_read_only_board_reads_the_settings_it_does_not_write),
        ("А1-5. забытое «была моей» записано без правок", the_account_forgotten_on_the_cards_is_saved_without_any_other_edit),
        ("А1-5. пропуски пишутся по возрастанию", the_skip_list_is_written_in_ascending_order_whatever_order_it_was_read_in),
        ("А1-5. перенесённая отметка — папка как в настройках", a_moved_mark_keeps_the_folder_as_it_is_typed_in_the_settings),
        ("А1-2. нечего менять — ничего не пишется", a_start_with_nothing_to_change_writes_nothing),
        ("А1-2. выгрузка выключена — отметка забыта и записана", a_start_with_the_export_off_forgets_the_mark_and_saves),
        ("А1-2. только чтение — ничего не пишется и не удаляется", a_read_only_board_forgets_nothing_writes_nothing_and_deletes_nothing),
        ("А1-2. решения прежнего start — каждая строка", the_start_keeps_every_decision_of_the_old_start_for_the_account_and_the_lists),
        ("А1-2. перенос: свои пропуски", the_own_skip_file_of_this_account_moves_into_settings_json_and_is_deleted),
        (
            "А1-2. перенос: отметка этой записи, папки и охвата",
            the_own_mark_of_this_account_folder_and_reach_becomes_the_mark_in_settings_json,
        ),
        (
            "А1-2. перенос: чужая запись, папка, охват — не переносится",
            a_mark_of_another_account_folder_or_reach_is_not_moved_and_the_file_is_deleted,
        ),
        (
            "А1-2. перенос: отметка в settings.json — позже или равна",
            the_mark_in_settings_json_wins_only_when_it_is_for_the_same_folder_and_reach_and_not_earlier,
        ),
        (
            "А1-2. после переноса — правила ApplySettings",
            a_mark_is_forgotten_after_the_move_when_the_export_is_off_or_the_account_is_another,
        ),
        ("А1-6. чужая отметка в settings.json не переживает перенос", a_mark_of_another_account_in_settings_json_never_survives_the_move),
        ("А1-2. не записалось — строка C# и верный список", a_failed_save_of_the_list_logs_the_text_of_csharp_and_the_list_stays_right),
        ("А1-2. отметка не записалась — строка C#", a_failed_save_of_the_export_mark_logs_the_text_of_csharp),
        (
            "А1-2. список и отметка — в одном settings.json, не затирают друг друга (автообновление первым)",
            the_sync_list_and_the_export_mark_live_in_one_settings_json_and_do_not_erase_each_other,
        ),
        (
            "А1-2. отметка выгрузки пережила запись списка (выгрузка первой)",
            an_export_mark_written_first_survives_the_sync_list_written_after_it,
        ),
        (
            "5-G 2. медленное чтение при выборе не заменяет переписку захода",
            a_slow_read_started_by_a_person_does_not_replace_the_newer_history_of_a_pass,
        ),
        ("28. двойной щелчок — только http(s)", double_click_opens_only_a_web_link),
        ("28. два быстрых щелчка мышью по карточке", two_quick_clicks_on_a_card_open_its_link),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
