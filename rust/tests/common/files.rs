//! Вложения панели (карточка Б1-3): поддельный сервер, который умеет файлы (Range, 404, сбой по счёту, придержанный ответ, ответ
//! без длины), окно на доске с поддельной оболочкой Windows (`Shell`) и мелочи ожидания. Общее у `tests/panel_files.rs` и
//! `tests/panel_files_save.rs`. Сервер ведёт журнал запросов: по нему видно, был ли запрос, один ли он и шёл ли с `Range`.

use super::window::{Jobs, wait_for};
use slint::Model;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::intraservice::Client;
use ticketboard::settings::{Settings, read_settings};
use ticketboard::shell::Shell;

pub const USER: &str = r#"{"Id":40800,"Name":"Иванов Иван Иванович"}"#;
pub const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":32,"Name":"В работе"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
pub const NO_LIFE: &str = r#"{"TaskLifetimes":[],"Paginator":{"Page":1,"PageCount":1}}"#;
pub const EMPTY_LIST: &str = r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#;
pub const NEW: &str = "2026-10-05T10:00:00";
pub const COMMENT_AT: &str = "2026-10-05T09:30:00";

/// Байты файла: по номеру и зерну — у разных файлов разные, чтобы «не тот файл» было видно.
pub fn bytes(length: usize, seed: usize) -> Vec<u8> {
    (0..length).map(|i| ((i * 31 + seed) % 251) as u8).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// Придержанный ответ
// ---------------------------------------------------------------------------------------------------------------------

/// Сервер взял запрос (`arrived`) и ждёт, пока проверка не скажет `open`.
#[derive(Default)]
pub struct Gate {
    arrived: AtomicBool,
    release: AtomicBool,
}

/// Отпускает придержанный ответ, когда проверка кончилась (и упавшая тоже): сервер не ждёт зря до своего срока.
pub struct Release(pub Arc<Gate>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.open();
    }
}

impl Gate {
    pub fn new() -> Arc<Gate> {
        Arc::new(Gate::default())
    }
    pub fn arrived(&self) -> bool {
        self.arrived.load(SeqCst)
    }
    pub fn open(&self) {
        self.release.store(true, SeqCst);
    }
    fn held(&self) {
        self.arrived.store(true, SeqCst);
        let asked = Instant::now();
        while !self.release.load(SeqCst) && asked.elapsed() < Duration::from_secs(30) {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Поддельный сервер
// ---------------------------------------------------------------------------------------------------------------------

/// Что сервер отвечает про файл. Запрос с `Range` («размер») и без («скачать») различаются.
#[derive(Default)]
pub struct FileSpec {
    pub body: Vec<u8>,
    /// Файла на сервере нет (404).
    pub missing: bool,
    /// Столько следующих «скачать» ответят сбоем `fail_code` (проба сбоев не считает).
    pub fails: usize,
    pub fail_code: u16,
    /// Ответ без Content-Length и без Range: тело — до закрытия соединения.
    pub no_length: bool,
    /// Перед ответом молчать (проверка «по одному»).
    pub delay: Duration,
    /// Ближайшая проба размера отвечает, когда её отпустят.
    pub probe_hold: Option<Arc<Gate>>,
    /// Ближайшее «скачать» отдаёт `hold_after` байт тела и ждёт, пока его отпустят.
    pub body_hold: Option<Arc<Gate>>,
    pub hold_after: usize,
    /// Ответ — `text/html` (html-вложение: у него это файл, а не страница входа вместо файла).
    pub html: bool,
}

/// Карточка на сервере: вложения — (номер, имя); `changed` — её `Changed` (пусто — поля нет).
#[derive(Default, Clone)]
pub struct CardSpec {
    pub title: String,
    pub files: Vec<(i32, Option<String>)>,
    pub changed: String,
}

#[derive(Default)]
pub struct World {
    pub cards: HashMap<i32, CardSpec>,
    pub files: HashMap<i32, FileSpec>,
    /// История по номеру (тело ответа).
    pub lives: HashMap<i32, String>,
    /// Мои открытые: (номер, название, Changed).
    pub list: Vec<(i32, String, String)>,
    /// Чтение карточки `/api/task/{номер}` отвечает, когда его отпустят (ближайшее одно).
    pub card_holds: HashMap<i32, Arc<Gate>>,
    /// Ответ про историю `/api/tasklifetime?taskid={номер}` ждёт, пока его отпустят (ближайший один).
    pub life_holds: HashMap<i32, Arc<Gate>>,
    /// История по номеру отвечает этим кодом без тела (403 — «нет доступа»).
    pub life_errors: HashMap<i32, u16>,
    /// Что находит поиск по словам (`search=`): (номер, название); пусто — ничего.
    pub found: Vec<(i32, String)>,
}

pub struct Req {
    pub path: String,
    /// В запросе был `Range: bytes=0-0`.
    pub range: bool,
    pub at: Instant,
    /// Сервер дописал ответ (или обрыв).
    pub finished: bool,
}

#[derive(Clone)]
pub struct Server {
    /// Адрес без «/» на конце.
    pub url: String,
    pub world: Arc<Mutex<World>>,
    pub log: Arc<Mutex<Vec<Req>>>,
    inflight: Arc<AtomicUsize>,
    max_inflight: Arc<AtomicUsize>,
    /// Запись этому серверу — только с разрешения проверки (`super::writes`).
    guard: Arc<super::Guard>,
}

impl Server {
    pub fn with(&self, change: impl FnOnce(&mut World)) {
        change(&mut self.world.lock().unwrap());
    }
    /// Запросов, чей путь начинается с `prefix`.
    pub fn count(&self, prefix: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|r| r.path.starts_with(prefix)).count()
    }
    /// Запросов файла: с `Range` (проба размера) или без (скачивание).
    pub fn file_requests(&self, id: i32, range: bool) -> usize {
        let path = format!("/api/taskfile/{id}");
        self.log.lock().unwrap().iter().filter(|r| r.path == path && r.range == range).count()
    }
    pub fn all_file_requests(&self) -> usize {
        self.count("/api/taskfile/")
    }
    /// Сколько запросов файлов было в пути одновременно, самое большее.
    pub fn most_files_at_once(&self) -> usize {
        self.max_inflight.load(SeqCst)
    }
    /// Когда пришёл `n`-й (с нуля) запрос с таким путём.
    pub fn arrival(&self, prefix: &str, n: usize) -> Option<Instant> {
        self.log.lock().unwrap().iter().filter(|r| r.path.starts_with(prefix)).nth(n).map(|r| r.at)
    }
    /// Все запросы с этим путём дописаны сервером.
    pub fn finished(&self, prefix: &str) -> bool {
        self.log.lock().unwrap().iter().filter(|r| r.path.starts_with(prefix)).all(|r| r.finished)
    }
    /// Круг до сервера и обратно по новому соединению (ответ 404 без тела): запросы, что потоки окна отправили до этого вызова,
    /// успели дойти — «ничего не спросили» после него честнее, чем после паузы по часам.
    pub fn fence(&self) {
        let host = self.url.trim_start_matches("http://");
        let mut s = TcpStream::connect(host).unwrap();
        s.write_all(format!("GET /api/fence HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        let mut answer = Vec::new();
        let _ = s.read_to_end(&mut answer);
    }
    pub fn paths(&self) -> Vec<String> {
        self.log.lock().unwrap().iter().map(|r| format!("{}{}", r.path, if r.range { " [Range]" } else { "" })).collect()
    }
}

fn card_json(id: i32, c: &CardSpec) -> String {
    let mut t = serde_json::json!({"Id": id, "Name": c.title, "StatusName": "Открыта"});
    if !c.changed.is_empty() {
        t["Changed"] = c.changed.clone().into();
    }
    if !c.files.is_empty() {
        t["FileIds"] = c.files.iter().map(|(i, _)| i.to_string()).collect::<Vec<_>>().join(", ").into();
        if c.files.iter().all(|(_, n)| n.is_some()) {
            t["FileNames"] = c.files.iter().map(|(_, n)| n.clone().unwrap()).collect::<Vec<_>>().join("||").into();
        }
    }
    serde_json::json!({"Task": t}).to_string()
}

fn id_after(path: &str, marker: &str) -> i32 {
    let rest = path.split(marker).nth(1).unwrap_or("");
    rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

fn reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        206 => "Partial Content",
        404 => "Not Found",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        _ => "Service Unavailable",
    }
}

fn send(s: &mut TcpStream, code: u16, headers: &[(&str, String)], length: Option<usize>, body: &[u8]) {
    let mut head = format!("HTTP/1.1 {code} {}\r\n", reason(code));
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(n) = length {
        head.push_str(&format!("Content-Length: {n}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
}

fn json(s: &mut TcpStream, body: &str) {
    send(s, 200, &[("Content-Type", "application/json; charset=utf-8".into())], Some(body.len()), body.as_bytes());
}

fn answer_file(s: &mut TcpStream, world: &Mutex<World>, id: i32, range: bool) {
    struct Plan {
        body: Vec<u8>,
        missing: bool,
        fail: Option<u16>,
        no_length: bool,
        delay: Duration,
        hold: Option<Arc<Gate>>,
        hold_after: usize,
        html: bool,
    }
    let plan = {
        let mut w = world.lock().unwrap();
        match w.files.get_mut(&id) {
            None => Plan {
                body: vec![],
                missing: true,
                fail: None,
                no_length: false,
                delay: Duration::ZERO,
                hold: None,
                hold_after: 0,
                html: false,
            },
            Some(f) => Plan {
                body: f.body.clone(),
                missing: f.missing,
                fail: (!range && f.fails > 0).then(|| {
                    f.fails -= 1;
                    f.fail_code
                }),
                no_length: f.no_length,
                delay: f.delay,
                hold: if range { f.probe_hold.take() } else { f.body_hold.take() },
                hold_after: f.hold_after,
                html: f.html,
            },
        }
    };
    thread::sleep(plan.delay);
    let octet = ("Content-Type", if plan.html { "text/html; charset=utf-8" } else { "application/octet-stream" }.to_string());
    if range && let Some(gate) = &plan.hold {
        gate.held();
    }
    // тела ошибок — как у `BoardServer.cs` (~274, ~338): json с `Message`, двустрочная ошибка клиента (`brief` склеивает её в строку)
    if plan.missing {
        let body = r#"{"Message":"file not found"}"#;
        return send(s, 404, &[("Content-Type", "application/json".into())], Some(body.len()), body.as_bytes());
    }
    if let Some(code) = plan.fail {
        let body = format!(r#"{{"Message":"{}"}}"#, reason(code));
        return send(s, code, &[("Content-Type", "application/json".into())], Some(body.len()), body.as_bytes());
    }
    if range && !plan.no_length {
        if plan.body.is_empty() {
            return send(s, 416, &[("Content-Range", "bytes */0".into())], Some(0), b"");
        }
        return send(s, 206, &[octet, ("Content-Range", format!("bytes 0-0/{}", plan.body.len()))], Some(1), &plan.body[..1]);
    }
    let length = (!plan.no_length).then_some(plan.body.len());
    match &plan.hold {
        Some(gate) => {
            let first = plan.hold_after.min(plan.body.len());
            send(s, 200, &[octet], length, &plan.body[..first]);
            gate.held();
            let _ = s.write_all(&plan.body[first..]);
            let _ = s.flush();
        }
        None => send(s, 200, &[octet], length, &plan.body),
    }
}

fn handle(mut s: TcpStream, server: &Server) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && s.read(&mut byte).is_ok_and(|n| n == 1) {
        head.push(byte[0]);
    }
    if server.guard.turned_away(&mut s, &String::from_utf8_lossy(&head)) {
        return;
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    // голова — в нижнем регистре: пути у сервера без заглавных, заголовок `Range` ищется без учёта регистра
    let path = head.split(' ').nth(1).unwrap_or("").to_string();
    let range = head.lines().any(|l| l.trim() == "range: bytes=0-0");
    let index = {
        let mut log = server.log.lock().unwrap();
        log.push(Req { path: path.clone(), range, at: Instant::now(), finished: false });
        log.len() - 1
    };
    let is_file = path.starts_with("/api/taskfile/");
    if is_file {
        let now = server.inflight.fetch_add(1, SeqCst) + 1;
        server.max_inflight.fetch_max(now, SeqCst);
    }
    let world = &server.world;
    match path.as_str() {
        _ if is_file => answer_file(&mut s, world, id_after(&path, "/api/taskfile/"), range),
        "/api/user?getcurrentuserinfo=true" => json(&mut s, USER),
        "/api/taskstatus" => json(&mut s, STATUSES),
        p if p.starts_with("/api/tasklifetime?") => {
            let hold = world.lock().unwrap().life_holds.remove(&id_after(p, "taskid="));
            if let Some(gate) = hold {
                gate.held();
            }
            let failure = world.lock().unwrap().life_errors.get(&id_after(p, "taskid=")).copied();
            match failure {
                Some(code) => send(&mut s, code, &[], Some(0), b""),
                None => {
                    let body = world.lock().unwrap().lives.get(&id_after(p, "taskid=")).cloned().unwrap_or_else(|| NO_LIFE.to_string());
                    json(&mut s, &body)
                }
            }
        }
        p if p.starts_with("/api/task/") => {
            let id = id_after(p, "/api/task/");
            let hold = world.lock().unwrap().card_holds.remove(&id);
            if let Some(gate) = hold {
                gate.held();
            }
            let card = world.lock().unwrap().cards.get(&id).cloned();
            match card {
                Some(c) => json(&mut s, &card_json(id, &c)),
                None => send(&mut s, 404, &[], Some(0), b""),
            }
        }
        p if p.starts_with("/api/task?") && p.contains("search=") && !world.lock().unwrap().found.is_empty() => {
            let items: Vec<String> =
                world.lock().unwrap().found.iter().map(|(id, name)| format!(r#"{{"Id":{id},"Name":"{name}","StatusId":28}}"#)).collect();
            json(
                &mut s,
                &format!(r#"{{"Tasks":[{}],"Paginator":{{"Count":{n},"Page":1,"PageCount":1}}}}"#, items.join(","), n = items.len()),
            )
        }
        p if p.starts_with("/api/task?") && (p.contains("changedmorethan") || p.contains("search=")) => json(&mut s, EMPTY_LIST),
        p if p.starts_with("/api/task?") => {
            let items: Vec<String> = world
                .lock()
                .unwrap()
                .list
                .iter()
                .map(|(id, name, changed)| format!(r#"{{"Id":{id},"Name":"{name}","StatusName":"Открыта","Changed":"{changed}"}}"#))
                .collect();
            json(
                &mut s,
                &format!(r#"{{"Tasks":[{}],"Paginator":{{"Count":{n},"Page":1,"PageCount":1}}}}"#, items.join(","), n = items.len()),
            )
        }
        _ => send(&mut s, 404, &[("Content-Type", "text/plain".into())], Some(0), b""),
    }
    if is_file {
        server.inflight.fetch_sub(1, SeqCst);
    }
    server.log.lock().unwrap()[index].finished = true;
}

pub fn serve() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = Server {
        url: format!("http://{}", listener.local_addr().unwrap()),
        world: Arc::default(),
        log: Arc::default(),
        inflight: Arc::default(),
        max_inflight: Arc::default(),
        guard: super::guard(&listener),
    };
    let shared = server.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let server = shared.clone();
            thread::spawn(move || handle(stream, &server));
        }
    });
    server
}

// ---------------------------------------------------------------------------------------------------------------------
// Оболочка Windows, какой её видит проверка
// ---------------------------------------------------------------------------------------------------------------------

/// Что оболочка записала и что отвечает.
pub struct Rec {
    pub opened: RefCell<Vec<PathBuf>>,
    pub shown: RefCell<Vec<PathBuf>>,
    /// Имена, предложенные окну «Сохранить».
    pub asked: RefCell<Vec<String>>,
    /// Папка, куда окно «Сохранить» кладёт; None — окно закрыли.
    pub save_dir: RefCell<Option<PathBuf>>,
    /// Окончание пути, которое Windows считает опасным.
    pub dangerous: RefCell<Option<String>>,
    /// Что вернёт открытие: Some — ошибка.
    pub open_error: RefCell<Option<String>>,
    pub marks: RefCell<Vec<(PathBuf, String, String)>>,
    pub mark_result: Cell<bool>,
    pub marked: Cell<bool>,
    /// Удавшаяся пометка делает файл помеченным (`is_marked` — true), как на диске NTFS.
    pub mark_sets_marked: Cell<bool>,
    /// Сколько пометок уже было в тот миг, когда оболочке сказали «открыть» (по разу на открытие).
    pub marks_at_open: RefCell<Vec<usize>>,
    /// Что делает человек, пока открыто окно «Сохранить» (окно без хозяина: доска принимает щелчки).
    #[allow(clippy::type_complexity)]
    pub while_asked: RefCell<Option<Box<dyn Fn()>>>,
}

/// Подмена временного на место: первые `BUSY_MOVES` раз — «файл занят» (код 32), как держит антивирус.
pub static BUSY_MOVES: AtomicUsize = AtomicUsize::new(0);
/// Сколько раз подмену пробовали.
pub static MOVES: AtomicUsize = AtomicUsize::new(0);
/// Подмена отказывает не «занято», а иначе (диск полон): повтора нет, ошибка — сразу.
pub static REFUSE_MOVES: AtomicBool = AtomicBool::new(false);

pub fn flaky_move(from: &Path, to: &Path) -> io::Result<()> {
    MOVES.fetch_add(1, SeqCst);
    if REFUSE_MOVES.load(SeqCst) {
        return Err(io::Error::other("диск полон"));
    }
    if BUSY_MOVES.load(SeqCst) > 0 {
        BUSY_MOVES.fetch_sub(1, SeqCst);
        return Err(io::Error::from_raw_os_error(32));
    }
    fs::rename(from, to)
}

// ---------------------------------------------------------------------------------------------------------------------
// Окно
// ---------------------------------------------------------------------------------------------------------------------

pub struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-panel-files-{tag}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
    pub fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        // файлы кэша — «только для чтения»: на Windows их без снятия не удалить
        fn writable(dir: &Path) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    writable(&p);
                } else if let Ok(m) = fs::metadata(&p) {
                    let mut perms = m.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(&p, perms);
                }
            }
        }
        writable(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn key(n: i32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// Вложение карточки: номер, имя (None — сервер имени не прислал) и байты на сервере.
pub struct File {
    pub id: i32,
    pub name: Option<String>,
    pub body: Vec<u8>,
}

pub fn file(id: i32, name: &str, body: Vec<u8>) -> File {
    File { id, name: Some(name.to_string()), body }
}

pub struct Card {
    pub n: i32,
    pub files: Vec<File>,
    /// Карточка своя, без номера Интрасервиса.
    pub plain: bool,
    /// Лишние поля в `tickets.json` («,"CommentsCheckedFor":…»).
    pub extra: String,
}

pub fn card(n: i32, files: Vec<File>) -> Card {
    Card { n, files, plain: false, extra: String::new() }
}

/// Как сделать вложение, зная папку карточки во временных.
pub type LateFile = Box<dyn Fn(&Path) -> File>;

pub struct Opts {
    pub cards: Vec<Card>,
    pub no_client: bool,
    pub read_only: bool,
    pub marks_matter: bool,
    pub retry_delays: Vec<Duration>,
    /// Папка кэша — под обычным файлом: создать её нельзя.
    pub cache_blocked: bool,
    /// Автообновление: список пропусков и учётная запись в `settings.json`, как у проверок захода.
    pub sync_account: bool,
    /// Ещё одно вложение первой карточки, имя которого зависит от её папки во временных (длина пути): получает эту папку.
    pub late_file: Option<LateFile>,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts {
            cards: Vec::new(),
            no_client: false,
            read_only: false,
            marks_matter: false,
            retry_delays: vec![Duration::ZERO; 3],
            cache_blocked: false,
            sync_account: false,
            late_file: None,
        }
    }
}

pub struct Env {
    pub app: App,
    pub dir: Tmp,
    pub server: Server,
    pub jobs: Jobs,
    pub rec: Rc<Rec>,
    pub cache_root: PathBuf,
    pub save_dir: PathBuf,
}

impl Env {
    pub fn open(tag: &str, jobs: &Jobs, mut o: Opts) -> Env {
        BUSY_MOVES.store(0, SeqCst);
        MOVES.store(0, SeqCst);
        REFUSE_MOVES.store(false, SeqCst);
        let server = serve();
        let dir = Tmp::new(tag);
        let cache_root = if o.cache_blocked { dir.join("занято").join("files") } else { dir.join("temp-files") };
        if let Some(make) = o.late_file.take() {
            let folder = ticketboard::attachments::files_folder(&cache_root, &server.url, o.cards[0].n);
            o.cards[0].files.push(make(&folder));
        }
        let mut tickets = Vec::new();
        for c in &o.cards {
            let files: Vec<serde_json::Value> = c.files.iter().map(|f| serde_json::json!({"Id": f.id, "Name": f.name})).collect();
            let mut t = serde_json::json!({
                "Id": key(c.n), "Title": format!("Заявка {}", c.n), "Status": "InProgress",
                "Url": format!("https://hd/Task/View/{}", c.n), "Files": files,
            });
            if !c.plain {
                t["IntraserviceId"] = c.n.into();
            }
            let mut text = t.to_string();
            if !c.extra.is_empty() {
                text.pop();
                text.push_str(&c.extra);
                text.push('}');
            }
            tickets.push(text);
            if !c.plain {
                server.with(|w| {
                    w.cards.insert(
                        c.n,
                        CardSpec {
                            title: format!("Заявка {}", c.n),
                            files: c.files.iter().map(|f| (f.id, f.name.clone())).collect(),
                            changed: String::new(),
                        },
                    );
                });
            }
            for f in &c.files {
                server.with(|w| {
                    w.files.insert(f.id, FileSpec { body: f.body.clone(), fail_code: 503, ..FileSpec::default() });
                });
            }
        }
        fs::write(dir.join("tickets.json"), format!("[{}]", tickets.join(","))).unwrap();
        let account = if o.sync_account {
            let s = Settings { base_url: server.url.clone(), login: "me".into(), ..Settings::default() };
            format!(
                r#","AutoSyncSkipIds":[],"AutoSyncAccount":{}"#,
                serde_json::to_string(&ticketboard::autoexport::account_key(&s)).unwrap()
            )
        } else {
            String::new()
        };
        let settings = format!(
            r#"{{"AutoSyncMinutes":5,"IntraserviceBaseUrl":"{}","IntraserviceLogin":"me","IntraservicePasswordProtected":"AQAA"{account}}}"#,
            server.url
        );
        fs::write(dir.join("settings.json"), settings).unwrap();
        let app = App::open(dir.path(), !o.read_only).unwrap();
        let url = server.url.clone();
        let maker = url.clone();
        if o.no_client {
            app.use_client(None);
        } else {
            app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
        }
        app.use_client_maker(move |s: &Settings| {
            (!s.base_url.trim().is_empty()).then(|| Client::new(&maker.clone(), &s.login, "p", Duration::from_secs(10)))
        });
        if o.cache_blocked {
            fs::write(dir.join("занято"), b"x").unwrap();
        }
        let save_dir = dir.join("saved");
        fs::create_dir_all(&save_dir).unwrap();
        let rec = Rc::new(Rec {
            opened: RefCell::default(),
            shown: RefCell::default(),
            asked: RefCell::default(),
            save_dir: RefCell::new(Some(save_dir.clone())),
            dangerous: RefCell::default(),
            open_error: RefCell::default(),
            marks: RefCell::default(),
            mark_result: Cell::new(true),
            marked: Cell::new(true),
            mark_sets_marked: Cell::new(false),
            marks_at_open: RefCell::default(),
            while_asked: RefCell::default(),
        });
        let shell = Shell {
            open: {
                let r = rec.clone();
                Rc::new(move |p| {
                    r.marks_at_open.borrow_mut().push(r.marks.borrow().len());
                    r.opened.borrow_mut().push(p.to_path_buf());
                    r.open_error.borrow().clone().map_or(Ok(()), Err)
                })
            },
            show_in_folder: {
                let r = rec.clone();
                Rc::new(move |p| r.shown.borrow_mut().push(p.to_path_buf()))
            },
            is_dangerous: {
                let r = rec.clone();
                Rc::new(move |p| r.dangerous.borrow().as_ref().is_some_and(|d| p.to_string_lossy().ends_with(d.as_str())))
            },
            ask_save_path: {
                let r = rec.clone();
                Rc::new(move |name| {
                    r.asked.borrow_mut().push(name.to_string());
                    if let Some(meanwhile) = r.while_asked.borrow().as_ref() {
                        meanwhile();
                    }
                    r.save_dir.borrow().as_ref().map(|d| d.join(name))
                })
            },
            mark: {
                let r = rec.clone();
                Rc::new(move |p, ticket, file| {
                    r.marks.borrow_mut().push((p.to_path_buf(), ticket.to_string(), file.to_string()));
                    // как Windows: поток `:Zone.Identifier` в файл «только для чтения» не пишется — пометка не ложится
                    if Env::read_only(p) {
                        return false;
                    }
                    if r.mark_result.get() && r.mark_sets_marked.get() {
                        r.marked.set(true);
                    }
                    r.mark_result.get()
                })
            },
            is_marked: {
                let r = rec.clone();
                Rc::new(move |_| r.marked.get())
            },
            marks_matter: o.marks_matter,
            cache_root: cache_root.clone(),
            retry_delays: o.retry_delays,
            move_file: flaky_move,
        };
        app.use_shell(shell);
        Env { app, dir, server, jobs: jobs.clone(), rec, cache_root, save_dir }
    }

    pub fn select(&self, n: i32) {
        self.app.window.invoke_select(key(n).into());
    }

    pub fn rows(&self) -> Vec<ticketboard::AttachmentData> {
        self.app.window.get_attachments().iter().collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.rows().iter().map(|r| r.name.to_string()).collect()
    }

    /// Строка вложения по имени.
    #[track_caller]
    pub fn row(&self, name: &str) -> ticketboard::AttachmentData {
        self.rows().into_iter().find(|r| r.name == name).unwrap_or_else(|| panic!("в панели нет вложения «{name}»: {}", self.dump()))
    }

    pub fn index(&self, name: &str) -> i32 {
        self.names().iter().position(|n| n == name).unwrap_or_else(|| panic!("в панели нет вложения «{name}»: {}", self.dump())) as i32
    }

    /// Размер в строке; нет строки — пусто (ждущие условия не падают, пока строки нет: их сообщение скажет, что видно в окне).
    pub fn size_of(&self, name: &str) -> String {
        self.rows().into_iter().find(|r| r.name == name).map(|r| r.size.to_string()).unwrap_or_default()
    }

    pub fn status_of(&self, name: &str) -> String {
        self.rows().into_iter().find(|r| r.name == name).map(|r| r.status.to_string()).unwrap_or_default()
    }

    pub fn busy_of(&self, name: &str) -> bool {
        self.rows().into_iter().find(|r| r.name == name).is_some_and(|r| r.busy)
    }

    /// «Открыть» у вложения с этим именем.
    pub fn open_file(&self, name: &str) {
        self.app.window.invoke_open_attachment(self.index(name));
    }

    pub fn save_file(&self, name: &str) {
        self.app.window.invoke_save_attachment(self.index(name));
    }

    /// Где лежит вложение в папке временных (`attachments::{files_folder, cache_path}` — только чтобы найти файл).
    pub fn cached(&self, n: i32, id: i32, name: &str) -> PathBuf {
        ticketboard::attachments::cache_path(&ticketboard::attachments::files_folder(&self.cache_root, &self.server.url, n), id, name)
    }

    /// Всё, что видно проверке: строки панели, оболочка, запросы — для сообщения, когда не дождались.
    pub fn dump(&self) -> String {
        let rows: Vec<String> =
            self.rows().iter().map(|r| format!("{}: размер «{}», строка «{}», занято {}", r.name, r.size, r.status, r.busy)).collect();
        format!(
            "\n  строки: {rows:#?}\n  открыто: {:?}\n  показано в папке: {:?}\n  спрошено у окна «Сохранить»: {:?}\n  запросы: {:#?}",
            self.rec.opened.borrow(),
            self.rec.shown.borrow(),
            self.rec.asked.borrow(),
            self.server.paths()
        )
    }

    /// Ждать признака следствия; не дождались — сказать чего и что видно в окне.
    #[track_caller]
    pub fn until(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(6);
        let what = what.to_string();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_for(&self.jobs, &what, end.saturating_duration_since(Instant::now()), &done)
        }));
        if result.is_err() {
            panic!("не дождались: {what}{}", self.dump());
        }
    }

    /// Дать окну `d` по часам: потоки отвечают, таймеры идут. Только для «ничего не случилось» — рядом с признаком.
    pub fn settle(&self, d: Duration) {
        let end = Instant::now() + d;
        while Instant::now() < end {
            let pending = std::mem::take(&mut *self.jobs.lock().unwrap());
            for job in pending {
                job();
            }
            thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
    }

    /// Так делает окно «Настройки»: новые настройки — в файл, потом `apply_settings`.
    pub fn apply(&self, change: impl FnOnce(&mut Settings)) {
        let mut s = read_settings(self.dir.path()).0;
        change(&mut s);
        s.clone().save(self.dir.path()).unwrap();
        self.app.apply_settings(s);
    }

    /// Заход автообновления: начат и применён.
    #[track_caller]
    pub fn sync_pass(&self) {
        self.app.window.set_sync_state("".into());
        assert!(self.app.auto_sync_now(), "заход автообновления начат");
        self.until("итог захода в заголовке окна", || !self.app.window.get_sync_state().is_empty());
    }

    /// Временные файлы («….tmp») под папкой.
    pub fn temps(&self, under: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, found);
                } else if p.to_string_lossy().ends_with(".tmp") {
                    found.push(p);
                }
            }
        }
        walk(under, &mut found);
        found
    }

    /// Файл только для чтения.
    pub fn read_only(path: &Path) -> bool {
        fs::metadata(path).map(|m| m.permissions().readonly()).unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Общие заготовки проверок вложений
// ---------------------------------------------------------------------------------------------------------------------

pub fn images() -> Vec<File> {
    vec![
        file(900101, "экран.png", bytes(3000, 1)),
        file(900102, "setup.exe", bytes(500, 2)),
        file(900103, "акт.pdf", bytes(4000, 3)),
        file(900104, "отчёт.docx", bytes(7000, 4)),
        file(900105, "смета.xlsx", bytes(9000, 5)),
        file(900106, "пропал.pdf", bytes(100, 6)),
    ]
}

/// Доска с карточкой 7101 и пустой карточкой 7102 (туда «уходят»).
pub fn board(tag: &str, jobs: &Jobs, files: Vec<File>) -> Env {
    Env::open(tag, jobs, Opts { cards: vec![card(7101, files), card(7102, vec![])], ..Opts::default() })
}

pub fn lost(env: &Env, ids: &[i32]) {
    env.server.with(|w| {
        for id in ids {
            w.files.get_mut(id).unwrap().missing = true;
        }
    });
}

/// Карточка выбрана, размер вложения пришёл.
#[track_caller]
pub fn sized(env: &Env, name: &str) {
    env.until(&format!("размер «{name}» в панели"), || !env.size_of(name).is_empty());
}

/// Открытие кончилось: оболочке сказано (`opened`) и строка больше не занята.
#[track_caller]
pub fn opened(env: &Env, count: usize, name: &str) {
    env.until(&format!("вложение «{name}» открыто ({count}-й раз) и строка свободна"), || {
        env.rec.opened.borrow().len() + env.rec.shown.borrow().len() >= count && !env.busy_of(name)
    });
}

pub fn tmp_free(env: &Env) -> bool {
    env.temps(&env.cache_root).is_empty()
}
