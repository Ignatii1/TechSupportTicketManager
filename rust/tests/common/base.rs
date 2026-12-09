//! База знаний из панели (карточка Б2-3): окно на доске с заявками 70114–70116 и без номера, поддельный сервер (карточка, история,
//! «кто я» — с переключателями сценария), буфер обмена и его счётчик, что кладёт и меняет проверка, и «чужая выгрузка», что держит
//! очередь пишущих. Общее у `tests/panel_ask.rs` и `tests/panel_export.rs`. Пути запросов — как у `finder_export.rs` (`serve_paths`).

use super::files::key;
use super::window::{Jobs, wait_for};
use super::{Reply, serve_paths};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn, export_rows};
use ticketboard::export::{AttachmentScope, Context};
use ticketboard::intraservice::{Client, Date, Found};
use ticketboard::rules::ClosedNames;

/// Телефон инициатора: в запрос и в файл базы он не попадает (`CardCheck.cs`: `Phone`).
pub const PHONE: &str = "+7 900 123-45-67";
pub const TITLE: &str = "Нет доступа к 1С";
/// Путь файла заявки 70114 в базе (месяц — по дате создания 2026-09-10).
pub const FILE: &str = "tickets/2026-09/70114 — Нет доступа к 1С.md";
pub const NO_API: &str = "API не настроен: трей → Настройки…";
pub const GATHERING: &str = "готовлю запрос агенту…";
pub const EXPORTING: &str = "выгружаю в базу знаний…";
pub const COMMENT: &str = "Перезапустила 1С — снова «нет лицензии»";
pub const DESCRIPTION: &str = "остаток < 5 шт, заказ > 10 шт";

/// Вложение на сервере: номер, имя, байты, «файла нет» (404).
pub type ServerFile = (i32, String, Vec<u8>, bool);

/// Что делает сервер сейчас: переключатели сценария.
#[derive(Default)]
pub struct World {
    pub me_down: AtomicBool,
    pub card_fails: AtomicBool,
    pub life_fails: AtomicBool,
    pub no_created: AtomicBool,
    /// Карточки не отвечают, пока флаг поднят; `card_in` — сколько запросов карточки пришло.
    pub hold: AtomicBool,
    pub card_in: AtomicUsize,
    pub description: Mutex<String>,
    pub comment: Mutex<String>,
    /// Инициатор и исполнители карточки на сервере (по умолчанию «Петрова Анна»; «7» — «Я Сам»).
    pub creator: Mutex<String>,
    pub executors: Mutex<(String, String)>,
    /// `Changed` карточки; сменили — файл базы стал старше заявки.
    pub changed: Mutex<String>,
    /// Вложения заявки 70114: номер, имя, байты, «на сервере нет» (404).
    pub files: Mutex<Vec<ServerFile>>,
}

impl World {
    fn new() -> Arc<World> {
        let w = World::default();
        *w.description.lock().unwrap() = DESCRIPTION.to_string();
        *w.comment.lock().unwrap() = COMMENT.to_string();
        *w.creator.lock().unwrap() = "Петрова Анна".to_string();
        *w.executors.lock().unwrap() = ("7".to_string(), "Я Сам".to_string());
        *w.changed.lock().unwrap() = "2026-09-20T12:00:00+03:00".to_string();
        Arc::new(w)
    }

    fn card(&self, id: i32) -> Option<String> {
        let name = match id {
            70114 => TITLE,
            70115 => "Другая заявка",
            70116 => "Не работает 1С, пароль: Zq81xk",
            _ => return None,
        };
        let created = if self.no_created.load(SeqCst) { String::new() } else { r#""Created":"2026-09-10T10:00:00+03:00","#.to_string() };
        let files = self.files.lock().unwrap();
        let executors = self.executors.lock().unwrap().clone();
        let attached = if id == 70114 && !files.is_empty() {
            let ids: Vec<String> = files.iter().map(|f| f.0.to_string()).collect();
            let names: Vec<&str> = files.iter().map(|f| f.1.as_str()).collect();
            format!(r#""FileIds":"{}","FileNames":{},"#, ids.join(", "), serde_json::to_string(&names.join("||")).unwrap())
        } else {
            String::new()
        };
        Some(format!(
            r#"{{"Task":{{"Id":{id},"Name":{},"StatusName":"Открыта","Creator":{},"CreatorPhone":"{PHONE}",{created}{attached}"Changed":"{}","ExecutorIds":{},"Executors":{},"Description":{}}}}}"#,
            serde_json::to_string(name).unwrap(),
            serde_json::to_string(&*self.creator.lock().unwrap()).unwrap(),
            self.changed.lock().unwrap(),
            serde_json::to_string(&executors.0).unwrap(),
            serde_json::to_string(&executors.1).unwrap(),
            serde_json::to_string(&*self.description.lock().unwrap()).unwrap(),
        ))
    }

    fn life(&self) -> String {
        format!(
            r#"{{"TaskLifetimes":[{{"Date":"2026-09-11T10:00:00","EditorId":501,"Editor":"Петрова Анна","IsPublic":true,"Comments":{}}}],"Statuses":[{{"Id":31,"Name":"Открыта"}}],"Paginator":{{"Count":1,"Page":1,"PageCount":1}}}}"#,
            serde_json::to_string(&*self.comment.lock().unwrap()).unwrap()
        )
    }

    fn answer(&self, path: &str) -> Reply {
        if path == "/api/user?getcurrentuserinfo=true" {
            return if self.me_down.load(SeqCst) {
                Reply::new(503, "text/plain", "")
            } else {
                Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#)
            };
        }
        if let Some(rest) = path.strip_prefix("/api/task/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            self.card_in.fetch_add(1, SeqCst);
            let until = Instant::now() + Duration::from_secs(20);
            while self.hold.load(SeqCst) && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
            if self.card_fails.load(SeqCst) {
                return Reply::new(500, "text/plain", "");
            }
            return self.card(id).map_or_else(|| Reply::new(404, "text/plain", ""), |c| Reply::json(&c));
        }
        if path.starts_with("/api/tasklifetime?") {
            return if self.life_fails.load(SeqCst) { Reply::new(500, "text/plain", "") } else { Reply::json(&self.life()) };
        }
        if let Some(rest) = path.strip_prefix("/api/taskfile/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            let file = self.files.lock().unwrap().iter().find(|f| f.0 == id).cloned();
            return match file {
                Some((_, _, body, false)) => Reply::new(200, "application/octet-stream", body),
                _ => Reply::new(404, "application/json", r#"{"Message":"file not found"}"#),
            };
        }
        if path == "/api/taskstatus" {
            return Reply::json("[]");
        }
        Reply::new(404, "text/plain", "мимо")
    }
}

pub struct Env {
    pub app: App,
    pub jobs: Jobs,
    pub world: Arc<World>,
    pub seen: Arc<Mutex<Vec<String>>>,
    pub url: String,
    /// Папка доски (`App.DataDir`); база знаний по умолчанию — `dir/knowledge`.
    pub dir: PathBuf,
    /// Что положили в буфер обмена (и когда он был занят — тоже: каждая попытка).
    pub clip: Rc<RefCell<Vec<String>>>,
    /// Занят ли буфер обмена другой программой: false в записи — «занят».
    pub clip_free: Rc<Cell<bool>>,
    /// Счётчик буфера обмена Windows: проверка двигает его, чтобы показать «кто-то скопировал своё».
    pub seq: Rc<Cell<u32>>,
    /// Очередь пишущих выгрузок окна: проверка держит её «чужой выгрузкой».
    pub turn: Turn,
}

/// `owner` — доска своя (пишется); `with_client` — API настроен.
pub fn open(tag: &str, jobs: &Jobs, owner: bool, with_client: bool) -> Env {
    open_with(tag, jobs, owner, with_client, true)
}

/// То же; `urls` — у заявок есть своя ссылка (`Url` в `tickets.json`); нет — берётся из настроек.
pub fn open_with(tag: &str, jobs: &Jobs, owner: bool, with_client: bool, urls: bool) -> Env {
    let world = World::new();
    let w = world.clone();
    let (url, seen) = serve_paths(move |p| w.answer(p));
    let dir = std::env::temp_dir().join(format!("tb-rs-panel-base-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ticket = |n: i32, title: &str| {
        let mut t = serde_json::json!({"Id": key(n), "Title": title, "Status": "InProgress", "IntraserviceId": n});
        if urls {
            t["Url"] = format!("https://hd/Task/View/{n}").into();
        }
        t
    };
    let plain = serde_json::json!({"Id": key(1), "Title": "Позвонить Иванову", "Status": "InProgress"});
    let tickets =
        serde_json::json!([ticket(70114, "Заявка с номером"), ticket(70115, "Другая заявка"), ticket(70116, "Пароль в названии"), plain]);
    std::fs::write(dir.join("tickets.json"), tickets.to_string()).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"WipLimit": 0, "IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#),
    )
    .unwrap();
    let app = App::open(&dir, owner).unwrap();
    let client = |u: &str| Client::new(u, "me", "p", Duration::from_secs(10));
    app.use_client(with_client.then(|| client(&url)));
    let maker = url.clone();
    app.use_client_maker(move |s: &ticketboard::settings::Settings| (!s.base_url.trim().is_empty()).then(|| client(&maker)));
    let turn = Turn::private();
    // выгрузка без трёх секунд ожидания перед проверкой файлов и без пауз повторов; очередь — своя у этого окна
    app.use_export_options(Options {
        vanish_wait: Duration::ZERO,
        retry_delays: vec![Duration::ZERO; 3],
        turn: turn.clone(),
        ..Options::default()
    });
    let clip = Rc::new(RefCell::new(Vec::new()));
    let clip_free = Rc::new(Cell::new(true));
    let (c, f) = (clip.clone(), clip_free.clone());
    app.use_clipboard(move |text| {
        c.borrow_mut().push(text.to_string());
        f.get()
    });
    let seq = Rc::new(Cell::new(100));
    let s = seq.clone();
    app.use_clipboard_sequence(move || s.get());
    Env { app, jobs: jobs.clone(), world, seen, url, dir, clip, clip_free, seq, turn }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Целое с разделителем тысяч U+00A0 (`ToString("N0")` у ru-RU).
pub fn n0(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

impl Env {
    pub fn base(&self) -> PathBuf {
        self.dir.join("knowledge")
    }

    pub fn select(&self, n: i32) {
        self.app.window.invoke_select(key(n).into());
    }

    /// Карточка без номера.
    pub fn select_plain(&self) {
        self.app.window.invoke_select(key(1).into());
    }

    pub fn message(&self) -> String {
        self.app.window.get_sync_message().to_string()
    }

    pub fn written(&self) -> usize {
        self.clip.borrow().len()
    }

    pub fn last(&self) -> String {
        self.clip.borrow().last().cloned().unwrap_or_default()
    }

    /// Запросов с этим началом пути пришло на сервер.
    pub fn count(&self, prefix: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|p| p.starts_with(prefix)).count()
    }

    #[track_caller]
    pub fn wait(&self, what: &str, done: impl Fn() -> bool) {
        wait_for(&self.jobs, what, Duration::from_secs(8), done);
    }

    /// Открыть заявку в панели и дождаться тихого чтения, что идёт при выборе (карточка и переписка): после него доска не меняется
    /// сама, а счётчики запросов — только от нажатий.
    #[track_caller]
    pub fn open_card(&self, n: i32) {
        self.select(n);
        self.wait("тихое чтение карточки при выборе — переписка в панели", || {
            self.app.window.get_comments_message() != "загружаю…"
        });
    }

    /// Сообщение под ⟳ стёрто (выбрали другую заявку и вернулись) — следующий итог не спутать с прежним.
    #[track_caller]
    pub fn fresh(&self, n: i32) {
        self.select(70115 + i32::from(n == 70115));
        self.open_card(n);
        assert_eq!(self.message(), "", "сообщение стёрто сменой карточки");
    }

    /// Итог команды — строка под ⟳, что не «готовлю…» и не «выгружаю…»; ждём её, как она есть. Не дождались — сказать, что
    /// есть вместо неё: ожидание — не утверждение, а ответ «ничего не вышло» должен быть виден.
    #[track_caller]
    pub fn outcome(&self) -> String {
        let done = || {
            let m = self.message();
            !m.is_empty() && m != GATHERING && m != EXPORTING
        };
        let end = Instant::now() + Duration::from_secs(6);
        let waited = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_for(&self.jobs, "итог команды", end.saturating_duration_since(Instant::now()), done)
        }));
        assert!(
            waited.is_ok(),
            "ждали итог команды в строке под ⟳, а там «{}»; в буфере записей {}; запросов к серверу {}",
            self.message(),
            self.written(),
            self.count("/api/")
        );
        self.message()
    }

    /// Нажать «Спросить базу знаний» на выбранной заявке и дождаться итога.
    #[track_caller]
    pub fn ask(&self) -> String {
        self.app.window.invoke_ask_base();
        self.outcome()
    }

    /// Нажать «В базу знаний» на выбранной заявке и дождаться итога.
    #[track_caller]
    pub fn export(&self) -> String {
        self.app.window.invoke_export_to_base();
        self.outcome()
    }

    /// Файл заявки 70114 в своём месяце (путь — на диске).
    pub fn own(&self) -> PathBuf {
        self.base().join("tickets").join("2026-09").join(format!("70114 — {TITLE}.md"))
    }

    /// Читается ли файл: текст или «нет файла».
    pub fn own_text(&self) -> String {
        std::fs::read_to_string(self.own()).unwrap_or_else(|_| "нет файла".to_string())
    }

    /// Карточки на сервере перестают отвечать, пока их не отпустят; сколько запросов карточки пришло до этого — вернуть.
    pub fn hold_cards(&self) -> usize {
        let before = self.world.card_in.load(SeqCst);
        self.world.hold.store(true, SeqCst);
        before
    }

    pub fn release_cards(&self) {
        self.world.hold.store(false, SeqCst);
    }

    /// Чужая выгрузка берёт очередь и держит, пока её не отпустят (`Holder::release`); возвращается, когда очередь уже у неё.
    #[track_caller]
    pub fn hold_the_turn(&self) -> Holder {
        let arrived = Arc::new(AtomicBool::new(false));
        let open = Arc::new(AtomicBool::new(false));
        let (a, o) = (arrived.clone(), open.clone());
        let (url, _) = serve_paths(move |p| {
            if p.starts_with("/api/task/") {
                a.store(true, SeqCst);
                let until = Instant::now() + Duration::from_secs(20);
                while !o.load(SeqCst) && Instant::now() < until {
                    thread::sleep(Duration::from_millis(2));
                }
                return Reply::json(
                    r#"{"Task":{"Id":1,"Name":"Чужая","StatusName":"Открыта","Created":"2026-09-10T10:00:00+03:00","Changed":"2026-09-20T12:00:00+03:00"}}"#,
                );
            }
            if p.starts_with("/api/tasklifetime?") {
                return Reply::json(r#"{"TaskLifetimes":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#);
            }
            Reply::new(404, "text/plain", "")
        });
        let options =
            Options { vanish_wait: Duration::ZERO, retry_delays: vec![Duration::ZERO; 3], turn: self.turn.clone(), ..Options::default() };
        let theirs = self.dir.join("чужая база");
        let handle = thread::spawn(move || {
            let created: Date = chrono::DateTime::parse_from_rfc3339("2026-09-10T10:00:00+03:00").unwrap();
            let row =
                Found { id: 1, name: "Чужая".into(), status: "Открыта".into(), created: Some(created), ..Found::default() };
            let context = Context { me: None, closed: ClosedNames::default(), attachments: AttachmentScope::None };
            let client = Client::new(&url, "u", "p", Duration::from_secs(10));
            export_rows(
                &client,
                &[row],
                &theirs,
                &|n| format!("https://hd/Task/View/{n}"),
                &context,
                &|_| {},
                &AtomicBool::new(false),
                &options,
            );
        });
        let holder = Holder { open, handle: Some(handle) };
        self.wait("чужая выгрузка взяла очередь и ждёт свою карточку", || arrived.load(SeqCst));
        holder
    }
}

/// Чужая выгрузка, что держит очередь; отпускается (и ждётся) и при падении проверки.
pub struct Holder {
    open: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl Holder {
    pub fn release(&mut self) {
        self.open.store(true, SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        self.release();
    }
}

/// Все файлы под папкой (пусто, если папки нет).
pub fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else { return found };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_under(&path));
        } else {
            found.push(path);
        }
    }
    found
}
