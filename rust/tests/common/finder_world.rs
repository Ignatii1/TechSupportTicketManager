//! Окно «Поиск заявок» (1.2.0) для проверок `finder_line`, `finder_ticks`, `finder_base`, `finder_preview`: поддельный сервер с
//! переключателями и журналом путей, доска во временной папке, буфер обмена и счётчик, что крутит проверка. Подключается
//! `#[path]`, чтобы не трогать `common/mod.rs`.

#![allow(dead_code)]

use super::common::window::{Jobs, install, wait_for};
use super::common::{Reply, serve_paths};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;

pub const CHANGED: &str = "2026-10-14T12:00:00+03:00";
pub const STATUSES: &str =
    r#"[{"Id":31,"Name":"Открыта"},{"Id":38,"Name":"Ожидание ответа пользователя"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;

/// Вложение на сервере: номер файла, имя, байты.
pub type ServerFile = (i32, String, Vec<u8>);

#[derive(Clone)]
pub struct Row {
    pub id: i32,
    pub name: String,
    pub status: i32,
    pub changed: String,
}

#[derive(Default)]
pub struct World {
    /// Первая страница списка и вторая; общее число — их сумма.
    pub rows: Mutex<Vec<Row>>,
    pub page2: Mutex<Vec<Row>>,
    /// Заявки, что есть на сервере, но не в списке (по номеру).
    pub cards: Mutex<Vec<Row>>,
    /// Карточка отвечает этим кодом.
    pub errors: Mutex<HashMap<i32, u16>>,
    pub lives: Mutex<HashMap<i32, String>>,
    /// Поля заявки поверх обычных (`Executors`…): и в строке списка, и в карточке.
    pub fields: Mutex<HashMap<i32, Value>>,
    /// Вложения заявки: номер файла, имя, байты.
    pub files: Mutex<HashMap<i32, Vec<ServerFile>>>,
    pub statuses: Mutex<String>,
    /// Сколько заявок «найдено» по словам сервера; None — сколько строк.
    pub total: Mutex<Option<usize>>,
    /// Пути с таким началом не отвечают, пока начало здесь.
    pub holds: Mutex<Vec<String>>,
}

fn status_name(id: i32) -> &'static str {
    match id {
        38 => "Ожидание ответа пользователя",
        28 => "Закрыта",
        _ => "Открыта",
    }
}

fn row_json(r: &Row) -> Value {
    json!({"Id": r.id, "Name": r.name, "StatusId": r.status, "Creator": "Петрова Анна", "Executors": "Я Сам", "ExecutorIds": "7",
        "Created": "2026-10-14T11:00:00+03:00", "Changed": r.changed, "ServiceId": 900, "Description": format!("Описание заявки {}.", r.id)})
}

impl World {
    fn task(&self, r: &Row) -> Value {
        let mut task = row_json(r);
        for (name, value) in self.fields.lock().unwrap().get(&r.id).and_then(Value::as_object).into_iter().flatten() {
            task[name] = value.clone();
        }
        task
    }

    fn all(&self) -> Vec<Row> {
        let mut all = self.rows.lock().unwrap().clone();
        all.extend(self.page2.lock().unwrap().clone());
        all.extend(self.cards.lock().unwrap().clone());
        all
    }

    fn list(&self, page: i32) -> String {
        let (first, second) = (self.rows.lock().unwrap().clone(), self.page2.lock().unwrap().clone());
        let total = self.total.lock().unwrap().unwrap_or(first.len() + second.len());
        let rows = match page {
            1 => first,
            2 => second,
            _ => Vec::new(),
        };
        let pages = if self.page2.lock().unwrap().is_empty() { 1 } else { 2 };
        json!({"Tasks": rows.iter().map(|r| self.task(r)).collect::<Vec<_>>(),
            "Statuses": serde_json::from_str::<Value>(&self.statuses.lock().unwrap()).unwrap(),
            "Services": [{"Id": 900, "Name": "Печать"}],
            "Paginator": {"Count": total, "Page": page, "PageCount": pages}})
        .to_string()
    }

    fn card(&self, id: i32) -> Option<String> {
        let row = self.all().into_iter().find(|r| r.id == id)?;
        let mut t = self.task(&row);
        t["StatusName"] = status_name(row.status).into();
        t["ServiceName"] = "Печать".into();
        if let Some(files) = self.files.lock().unwrap().get(&id) {
            t["FileIds"] = files.iter().map(|f| f.0.to_string()).collect::<Vec<_>>().join(", ").into();
            t["FileNames"] = files.iter().map(|f| f.1.clone()).collect::<Vec<_>>().join("||").into();
        }
        Some(json!({"Task": t}).to_string())
    }

    fn answer(&self, path: &str) -> Reply {
        let until = Instant::now() + Duration::from_secs(12);
        while self.holds.lock().unwrap().iter().any(|p| path.starts_with(p.as_str())) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let plain = decode(path);
        if path.starts_with("/api/user?getcurrentuserinfo") {
            return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
        }
        if path.starts_with("/api/user?") {
            let users =
                if plain.contains("search=Петров") { json!([{"Id": 55, "Name": "Петров Иван"}]) } else { json!([]) };
            let n = users.as_array().unwrap().len();
            return Reply::json(&json!({"Users": users, "Paginator": {"Count": n, "Page": 1, "PageCount": 1}}).to_string());
        }
        if path == "/api/taskstatus" {
            return Reply::json(&self.statuses.lock().unwrap());
        }
        if path.starts_with("/api/service?") {
            return Reply::json(
                r#"{"ServiceList":{"Services":[{"Id":840,"Name":"ТСД","Path":"840|"},{"Id":900,"Name":"Печать","Path":"900|"}],"Paginator":{"Count":2,"Page":1,"PageCount":1}}}"#,
            );
        }
        if path.starts_with("/api/tasktype?") {
            return Reply::json(
                r#"{"TaskTypeList":{"TaskTypes":[{"Id":1009,"Name":"Запрос на обслуживание"},{"Id":3,"Name":"Инцидент"}],"Paginator":{"Count":2,"Page":1,"PageCount":1}}}"#,
            );
        }
        if path.starts_with("/api/filter?") {
            return Reply::json(r#"{"ArrayOfFilterView":{"FilterView":[{"Id":4,"Name":"Мои из веба"}]}}"#);
        }
        if let Some(rest) = path.strip_prefix("/api/taskfile/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            let body = self.files.lock().unwrap().values().flatten().find(|f| f.0 == id).map(|f| f.2.clone());
            return body.map_or_else(|| Reply::new(404, "text/plain", ""), |b| Reply::new(200, "application/octet-stream", b));
        }
        if let Some(rest) = path.strip_prefix("/api/task/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            if let Some(&code) = self.errors.lock().unwrap().get(&id) {
                return Reply::new(code, "text/plain", "");
            }
            return self.card(id).map_or_else(|| Reply::new(404, "text/plain", ""), |c| Reply::json(&c));
        }
        if let Some(rest) = path.strip_prefix("/api/tasklifetime?") {
            let id: i32 = rest.split("taskid=").nth(1).and_then(|r| r.split('&').next()).and_then(|n| n.parse().ok()).unwrap_or(0);
            let body = self.lives.lock().unwrap().get(&id).cloned();
            return Reply::json(&body.unwrap_or_else(|| {
                json!({"TaskLifetimes": [{"Date": "2026-10-02T14:00:48", "EditorId": 1, "Editor": "Иванов Иван", "StatusId": 31}],
                    "Statuses": [{"Id": 31, "Name": "Открыта"}], "Paginator": {"Count": 1, "Page": 1, "PageCount": 1}})
                .to_string()
            }));
        }
        if path.starts_with("/api/task?") {
            let page = plain.split("&page=").nth(1).and_then(|r| r.split('&').next()).and_then(|n| n.parse().ok()).unwrap_or(1);
            return Reply::json(&self.list(page));
        }
        Reply::new(404, "text/plain", "мимо")
    }
}

/// `%XX` → знак: в проверках запросы читаются по-русски.
pub fn decode(path: &str) -> String {
    let b = path.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(n) = u8::from_str_radix(&path[i + 1..i + 3], 16)
        {
            out.push(n);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub struct Opts {
    /// Номера строк первой страницы.
    pub rows: Vec<i32>,
    pub owner: bool,
    /// Поля settings.json поверх обычных.
    pub settings: Value,
    /// Карточки доски: номер заявки и колонка.
    pub board: Vec<(i32, &'static str)>,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts { rows: vec![900, 901, 902, 903, 904], owner: true, settings: json!({}), board: Vec::new() }
    }
}

pub struct Env {
    pub app: App,
    pub jobs: Jobs,
    pub world: Arc<World>,
    seen: Arc<Mutex<Vec<String>>>,
    pub url: String,
    pub dir: PathBuf,
    /// Папка базы знаний из settings.json.
    pub base: PathBuf,
    pub clip: Rc<RefCell<Vec<String>>>,
    pub seq: Rc<Cell<u32>>,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.world.holds.lock().unwrap().clear();
        let _ = self.app.finder.hide();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub fn row(id: i32) -> Row {
    Row { id, name: format!("Заявка {id}"), status: 31, changed: CHANGED.into() }
}

pub fn card_key(n: i32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

impl Env {
    /// Окно поиска открыто и справочники загружены; форма пуста (если `settings` не говорит иного).
    #[track_caller]
    pub fn new(name: &str, jobs: &Jobs, o: Opts) -> Env {
        let world = Arc::new(World::default());
        *world.statuses.lock().unwrap() = STATUSES.into();
        *world.rows.lock().unwrap() = o.rows.iter().map(|&i| row(i)).collect();
        let w = world.clone();
        let (url, seen) = serve_paths(move |p| w.answer(p));
        let dir = std::env::temp_dir().join(format!("tb-rs-finder-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("my-base");
        let tickets: Vec<Value> = o
            .board
            .iter()
            .map(|&(n, status)| json!({"Id": card_key(n), "Title": format!("Карточка {n}"), "Status": status, "IntraserviceId": n}))
            .collect();
        for &(n, _) in &o.board {
            world.cards.lock().unwrap().push(row(n));
        }
        std::fs::write(dir.join("tickets.json"), Value::from(tickets).to_string()).unwrap();
        let mut settings = json!({"WipLimit": 0, "IntraserviceBaseUrl": url, "IntraserviceLogin": "me",
            "IntraservicePasswordProtected": "AQAA", "KnowledgeDir": base.display().to_string(), "AutoSyncMinutes": 15,
            "LastSearch": {"Mine": false}, "AutoExportClosed": false, "KnowledgeOpenTickets": false, "KnowledgeGitPush": false});
        for (k, v) in o.settings.as_object().expect("settings — объект") {
            settings[k] = v.clone();
        }
        std::fs::write(dir.join("settings.json"), settings.to_string()).unwrap();
        let app = App::open(&dir, o.owner).unwrap();
        app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(20))));
        app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });
        app.use_preview_delay(Duration::ZERO);
        let clip = Rc::new(RefCell::new(Vec::new()));
        let c = clip.clone();
        app.use_clipboard(move |text| {
            c.borrow_mut().push(text.to_string());
            true
        });
        let seq = Rc::new(Cell::new(1));
        let s = seq.clone();
        app.use_clipboard_sequence(move || s.get());
        let env = Env { app, jobs: jobs.clone(), world, seen, url, dir, base, clip, seq };
        // Интрасервис выключен (1.7.0): окно поиска не открывается, справочникам прийти неоткуда
        let alone = o.settings["UseIntraservice"] == json!(false);
        env.app.window.invoke_open_search();
        env.wait("справочники окна", || {
            if alone {
                return true;
            }
            let f = &env.app.finder;
            f.get_status_choices().row_count() > 3
                && f.get_service_choices().row_count() > 1
                && f.get_type_choices().row_count() > 1
                && f.get_filter_choices().row_count() > 1
        });
        env
    }

    /// Все пути запросов, по-русски, без проверочных.
    pub fn paths(&self) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|p| !p.starts_with("/api/fence")).map(|p| decode(p)).collect()
    }
    pub fn starting(&self, prefix: &str) -> Vec<String> {
        self.paths().into_iter().filter(|p| p.starts_with(prefix)).collect()
    }
    pub fn count(&self, prefix: &str) -> usize {
        self.starting(prefix).len()
    }
    /// Запросы списка заявок.
    pub fn lists(&self) -> Vec<String> {
        self.starting("/api/task?")
    }
    pub fn last_list(&self) -> String {
        self.lists().pop().unwrap_or_default()
    }

    /// Круг до сервера по новому соединению: запросы, что потоки отправили раньше, успели дойти (вместо паузы по часам).
    pub fn fence(&self) {
        let host = self.url.trim_start_matches("http://").trim_end_matches('/').to_string();
        let mut s = TcpStream::connect(&host).unwrap();
        s.write_all(format!("GET /api/fence HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        let mut answer = Vec::new();
        let _ = s.read_to_end(&mut answer);
    }

    #[track_caller]
    pub fn wait(&self, what: &str, done: impl Fn() -> bool) {
        wait_for(&self.jobs, what, Duration::from_secs(6), done);
    }

    /// Поиск кончился: не занято и есть строка итога или ошибки.
    #[track_caller]
    pub fn done(&self) {
        let f = &self.app.finder;
        self.wait("конец поиска", || !f.get_busy() && !f.get_message().is_empty());
    }

    /// Набрать строку и «Найти»; дождаться итога.
    #[track_caller]
    pub fn find(&self, words: &str) {
        self.app.finder.set_words(words.into());
        self.app.finder.invoke_search();
        self.done();
    }

    /// Найти и дождаться столько строк.
    #[track_caller]
    pub fn listed(&self, words: &str, n: usize) {
        self.find(words);
        let f = &self.app.finder;
        assert_eq!(f.get_rows().row_count(), n, "поиск дал {n} строк: {}", f.get_message());
    }

    pub fn rows(&self) -> Vec<ticketboard::FoundRow> {
        self.app.finder.get_rows().iter().collect()
    }
    pub fn ticks(&self) -> Vec<usize> {
        self.rows().iter().enumerate().filter(|(_, r)| r.picked).map(|(i, _)| i).collect()
    }
    pub fn chips(&self) -> Vec<String> {
        self.app.finder.get_chips().iter().map(|c| c.text.to_string()).collect()
    }
    pub fn chip_key(&self, text_start: &str) -> String {
        let all = self.chips();
        self.app
            .finder
            .get_chips()
            .iter()
            .find(|c| c.text.starts_with(text_start))
            .unwrap_or_else(|| panic!("нет фишки «{text_start}…»: {all:?}"))
            .key
            .to_string()
    }

    /// Просмотр прочитан (или не прочитался).
    #[track_caller]
    pub fn previewed(&self) {
        let f = &self.app.finder;
        self.wait("просмотр прочитан", || !f.get_preview_busy() && !f.get_preview_text().is_empty());
    }

    /// Действие внизу кончилось; строка под кнопками.
    #[track_caller]
    pub fn worked(&self) -> String {
        let f = &self.app.finder;
        self.wait("конец действия", || !f.get_working() && !f.get_work_message().is_empty());
        f.get_work_message().to_string()
    }

    pub fn settings(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join("settings.json")).expect("settings.json есть"))
            .expect("settings.json — JSON")
    }

    /// Названия карточек колонки, сверху вниз.
    pub fn column(&self, i: usize) -> Vec<String> {
        let column = self.app.window.get_columns().row_data(i).expect("колонка есть");
        column.cards.iter().map(|c| c.title.to_string()).collect()
    }

    /// Все файлы базы знаний с таким номером в имени.
    pub fn base_files(&self) -> Vec<String> {
        fn walk(dir: &std::path::Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    walk(&e.path(), out);
                } else {
                    out.push(e.file_name().to_string_lossy().into_owned());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.base.join("tickets"), &mut out);
        out.retain(|n| !n.starts_with('_'));
        out.sort();
        out
    }
}

thread_local! {
    static WINDOWS: RefCell<Option<super::common::window::Windows>> = const { RefCell::new(None) };
}

/// Все окна процесса, по порядку создания.
pub fn windows() -> super::common::window::Windows {
    WINDOWS.with(|w| w.borrow().clone().expect("окна ставит run"))
}

/// Окно доски последнего открытого приложения, нарисованное сейчас (масштаб 1): точки строками и ширина.
pub fn board_picture() -> (Vec<slint::platform::software_renderer::PremultipliedRgbaColor>, usize) {
    let window = WINDOWS.with(|w| {
        let all = w.borrow();
        let all = all.as_ref().expect("окна ставит run").borrow();
        all[all.len() - 5].clone() // пять окон на приложение, доска — первое
    });
    let size = slint::platform::WindowAdapter::size(&*window);
    let mut picture = vec![Default::default(); (size.width * size.height) as usize];
    window.request_redraw();
    window.draw_if_needed(|r| {
        r.render(&mut picture, size.width as usize);
    });
    (picture, size.width as usize)
}

pub type Scenario = (&'static str, fn(&Jobs));

/// Один `#[test]` на файл: платформа окна ставится раз; каждый сценарий под `catch_unwind`, упавший не прячет следующий.
pub fn run(scenarios: &[Scenario]) {
    let (windows, jobs) = install();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows));
    let mut failed = Vec::new();
    for &(name, scenario) in scenarios {
        let start = Instant::now();
        if catch_unwind(AssertUnwindSafe(|| scenario(&jobs))).is_err() {
            eprintln!("УПАЛ: {name}");
            failed.push(name);
        }
        eprintln!("{} мс: {name}", start.elapsed().as_millis()); // видно с --nocapture: какой сценарий тянет весь файл
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
