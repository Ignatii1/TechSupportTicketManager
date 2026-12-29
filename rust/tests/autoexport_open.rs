//! Открытые заявки с доски — в базу знаний, OPEN.md и GitHub на каждом заходе автовыгрузки (1.1.0, карточка C): вторая часть
//! захода `AutoExport::open_pass`, условия `open_can_run`/`any_can_run`, строка трея `pass_line`. Нового у C# нет — ожидания из
//! решений раунда («2026-12-19 — 1.1.0» в docs/HISTORY.md) и карточки; готовые части (`open_cards`, `open_index`, `Git::sync`,
//! движок выгрузки) проверены своими файлами. Здесь — как они сложены: сервер поддельный (loopback), git настоящий (голый
//! «GitHub», рабочая копия), запросы считаются по путям.

use chrono::TimeZone;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use ticketboard::autoexport::{self, AutoExport, OpenWork, Part, Written, pass_line};
use ticketboard::board::{Priority, Status};
use ticketboard::export::closed::BUDGET;
use ticketboard::export::run::{Options, Turn};
use ticketboard::git::{Git, GitOutcome, GitState};
use ticketboard::intraservice::{Client, Date, Found};
use ticketboard::knowledge::{InBase, OPEN_FILE, OpenCard, Silent, open_index};
use ticketboard::settings::Settings;

// ---------- время ----------

/// Даты проверок — в поясе ПК (как в `autoexport_pass.rs`): дата в имени и сообщении коммита не зависит от пояса машины.
fn at(y: i32, m: u32, d: u32, h: u32, mi: u32) -> Date {
    chrono::Local.with_ymd_and_hms(y, m, d, h, mi, 0).single().unwrap().fixed_offset()
}

fn now() -> Date {
    at(2026, 11, 26, 12, 0)
}

fn t0() -> Date {
    at(2026, 11, 25, 10, 0)
}

// ---------- поддельный сервер ----------

#[derive(Clone)]
struct T {
    id: i32,
    changed: Date,
    /// Карточка отвечает этим кодом (0 — как обычно).
    card_fails: u16,
    /// Вложения: номер, имя, байты.
    files: Vec<(i32, &'static str, Vec<u8>)>,
    /// Открытая переписка: когда, кто, что; пусто — записей нет.
    talk: Vec<(Date, &'static str, &'static str)>,
}

impl T {
    fn new(id: i32) -> T {
        T { id, changed: t0(), card_fails: 0, files: Vec::new(), talk: Vec::new() }
    }

    fn created(&self) -> Date {
        at(2026, 11, 10, 9, 0)
    }

    fn found(&self) -> Found {
        Found {
            id: self.id,
            name: format!("Заявка {}", self.id),
            status: "В работе".into(),
            created: Some(self.created()),
            changed: Some(self.changed),
            creator: Some("Петрова А.".into()),
            executors: Some("Я Сам".into()),
            ..Found::default()
        }
    }
}

struct State {
    tickets: Vec<T>,
    log: Vec<String>,
    /// Файлы вложений не отдаются (404).
    files_lost: bool,
}

struct Fake {
    state: Arc<Mutex<State>>,
    url: String,
}

fn json(code: u16, body: String) -> (u16, String) {
    (code, body)
}

fn reply(state: &Mutex<State>, path: &str, raise: &Option<(i32, Arc<AtomicBool>)>) -> (u16, String) {
    if path.starts_with("/api/user?") {
        return json(200, r#"{"Id":7,"Name":"Я Сам"}"#.into());
    }
    if let Some(rest) = path.strip_prefix("/api/taskfile/") {
        let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
        let st = state.lock().unwrap();
        return match st.tickets.iter().flat_map(|t| t.files.iter()).find(|f| f.0 == id && !st.files_lost) {
            Some(f) => (200, String::from_utf8_lossy(&f.2).into_owned()),
            None => json(404, r#"{"Message":"not found"}"#.into()),
        };
    }
    if let Some(query) = path.strip_prefix("/api/tasklifetime?") {
        let id = query.split('&').find_map(|p| p.to_lowercase().strip_prefix("taskid=").and_then(|v| v.parse::<i32>().ok()));
        let st = state.lock().unwrap();
        // как сервер: свежие сверху
        let talk = st.tickets.iter().filter(|t| Some(t.id) == id).flat_map(|t| t.talk.iter().rev());
        let events: Vec<_> = talk
            .map(|(when, who, text)| serde_json::json!({"Date": when.to_rfc3339(), "Editor": who, "Comments": text, "IsPublic": true}))
            .collect();
        let page =
            serde_json::json!({"TaskLifetimes": events, "Statuses": [], "Paginator": {"Count": events.len(), "Page": 1, "PageCount": 1}});
        return json(200, page.to_string());
    }
    if let Some(rest) = path.strip_prefix("/api/task/") {
        let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
        if let Some((when, flag)) = raise
            && *when == id
        {
            flag.store(true, SeqCst);
        }
        let st = state.lock().unwrap();
        let Some(t) = st.tickets.iter().find(|t| t.id == id) else { return json(404, r#"{"Message":"not found"}"#.into()) };
        if t.card_fails != 0 {
            return json(t.card_fails, String::new());
        }
        let mut task = serde_json::json!({
            "Id": t.id, "Name": t.found().name, "StatusName": "В работе", "StatusId": 32, "Creator": "Петрова А.",
            "Created": t.created().to_rfc3339(), "Changed": t.changed.to_rfc3339(), "Executors": "Я Сам",
        });
        if !t.files.is_empty() {
            let ids: Vec<String> = t.files.iter().map(|f| f.0.to_string()).collect();
            let names: Vec<&str> = t.files.iter().map(|f| f.1).collect();
            task["FileIds"] = ids.join(",").into();
            task["FileNames"] = names.join("||").into();
        }
        return json(200, serde_json::json!({ "Task": task }).to_string());
    }
    json(404, r#"{"Message":"not found"}"#.into())
}

fn serve_one(mut stream: TcpStream, state: &Mutex<State>, raise: &Option<(i32, Arc<AtomicBool>)>) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or("").to_string();
    state.lock().unwrap().log.push(path.clone());
    let (code, body) = reply(state, &path, raise);
    let reason = if code == 200 { "OK" } else { "Error" };
    let _ = write!(
        stream,
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

impl Fake {
    fn new(tickets: Vec<T>) -> Fake {
        Fake::raising(tickets, None)
    }

    /// Сервер, что поднимает `stop`, когда у него попросили карточку этой заявки: «остановили посреди захода».
    fn raising(tickets: Vec<T>, raise: Option<(i32, Arc<AtomicBool>)>) -> Fake {
        let state = Arc::new(Mutex::new(State { tickets, log: Vec::new(), files_lost: false }));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let inner = state.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let (state, raise) = (inner.clone(), raise.clone());
                thread::spawn(move || serve_one(stream, &state, &raise));
            }
        });
        Fake { state, url }
    }

    fn client(&self) -> Client {
        Client::new(&self.url, "u", "p", Duration::from_secs(10))
    }

    fn paths(&self) -> Vec<String> {
        self.state.lock().unwrap().log.clone()
    }

    fn count(&self, prefix: &str) -> usize {
        self.paths().iter().filter(|p| p.starts_with(prefix)).count()
    }

    fn cards(&self, id: i32) -> usize {
        self.count(&format!("/api/task/{id}?"))
    }

    fn lives(&self) -> usize {
        self.count("/api/tasklifetime")
    }

    /// Все запросы карточек и историй — то, что тратит заход на заявки.
    fn spent(&self) -> (usize, usize) {
        (self.count("/api/task/"), self.lives())
    }

    fn found(&self, id: i32) -> Found {
        self.state.lock().unwrap().tickets.iter().find(|t| t.id == id).unwrap().found()
    }

    fn edit(&self, id: i32, change: impl FnOnce(&mut T)) {
        change(self.state.lock().unwrap().tickets.iter_mut().find(|t| t.id == id).unwrap());
    }
}

// ---------- стенд ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-autoopen-{tag}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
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

fn card(id: i32, status: Status) -> OpenCard {
    OpenCard { id, title: format!("Заявка {id}"), status, priority: Priority::Mid, unread: 0, hand: None }
}

const FRESH: &str = "открытые свежие";
const NONE: &str = "открытых нет";
const PUSHED: &str = "в GitHub ✓";
const NOT_SENT: &str = "GitHub: не отправлено — подробности в errors.log";
const OPEN_FAILED: &str = "открытые: не удалось — подробности в errors.log";
const GIT_LOG: &str = "Отправка базы в GitHub: ";

fn updated(n: usize) -> String {
    format!("открытых обновлено {n}")
}

/// Папка данных (рядом с «exe»), сервер, настройки: открытые включены, отправка в GitHub выключена, закрытые выключены, база —
/// `data/kb` (или своя папка — репозиторий).
struct Env {
    fake: Fake,
    data: Tmp,
    kb: PathBuf,
    settings: Settings,
}

impl Env {
    fn new(tag: &str, tickets: Vec<T>) -> Env {
        let fake = Fake::new(tickets);
        Env::with(tag, fake)
    }

    fn with(tag: &str, fake: Fake) -> Env {
        let data = Tmp::new(tag);
        let kb = data.0.join("kb");
        let settings = Settings {
            base_url: fake.url.clone(),
            login: "me".into(),
            auto_sync_minutes: 5,
            auto_export_closed: false,
            knowledge_open_tickets: true,
            knowledge_git_push: false,
            knowledge_dir: kb.display().to_string(),
            ..Settings::default()
        };
        Env { fake, data, kb, settings }
    }

    /// База знаний — в этой папке (репозиторий стенда).
    fn in_folder(mut self, kb: &Path) -> Env {
        self.kb = kb.to_path_buf();
        self.settings.knowledge_dir = kb.display().to_string();
        self
    }

    fn export(&self) -> AutoExport {
        AutoExport::new(&self.settings, &self.data.0, Some(self.data.0.clone()))
    }

    /// Открытый заход: хвост строки трея, а не панику — проверка падает на значении («<None>» — заход ничего не вернул).
    fn tail(&self, ax: &mut AutoExport, work: &OpenWork) -> String {
        self.tail_at(ax, work, now())
    }

    fn tail_at(&self, ax: &mut AutoExport, work: &OpenWork, at: Date) -> String {
        ax.open_pass(&self.fake.client(), work, at, &AtomicBool::new(false), &fast()).unwrap_or_else(|| "<None>".into())
    }

    /// Работа окна: карточки доски и строки сервера для тех, у кого они «уже известны».
    fn work(&self, cards: &[OpenCard], with_rows: &[i32]) -> OpenWork {
        OpenWork { cards: cards.to_vec(), rows: with_rows.iter().map(|id| self.fake.found(*id)).collect(), ..OpenWork::default() }
    }

    /// Строки `errors.log` без метки времени.
    fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.data.0.join("errors.log")).unwrap_or_default();
        text.split("\n\n").filter(|b| !b.trim().is_empty()).map(|b| b.split_once("] ").map_or(b, |(_, t)| t).to_string()).collect()
    }

    fn open_md(&self) -> Option<String> {
        fs::read_to_string(self.kb.join(OPEN_FILE)).ok()
    }

    /// Путь файла заявки от корня базы через «/» — то, что нашлось на диске.
    fn rel(&self, id: i32) -> Option<String> {
        let tickets = self.kb.join("tickets");
        for month in fs::read_dir(&tickets).ok()?.flatten() {
            for entry in fs::read_dir(month.path()).ok()?.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".md") && name.starts_with(&format!("{id} ")) {
                    return Some(format!("tickets/{}/{name}", month.file_name().to_string_lossy()));
                }
            }
        }
        None
    }

    fn expected_open_md(&self, cards: &[OpenCard]) -> String {
        let read = |id| self.rel(id).map(|file| InBase::read(&self.kb, id, file, "Я Сам", &self.settings.closed_names()));
        let silent = Silent { after: self.settings.silent_days, today: now().date_naive() };
        open_index(cards, &ticketboard::board::Columns::default(), &read, silent)
    }
}

// ---------- 1. открытая часть: строки, карточки, свежие файлы ----------

#[test]
fn open_cards_with_rows_are_written_without_a_separate_card_read() {
    // решение 1: строка известна — карточка читается только движком выгрузки (один раз), файл пишется, итог — «обновлено N»
    let env = Env::new("rows", vec![T::new(1), T::new(2)]);
    let cards = [card(1, Status::InProgress), card(2, Status::Inbox)];
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1, 2])), updated(2));
    assert!(env.rel(1).is_some() && env.rel(2).is_some(), "файлы обеих заявок записаны в базу");
    assert_eq!((env.fake.cards(1), env.fake.cards(2)), (1, 1), "карточка — один раз на заявку, лишнего чтения нет");
    assert_eq!(env.fake.count("/api/task?"), 0, "список по StatusIds не спрашивается");
}

#[test]
fn a_fresh_file_costs_no_request_and_me_is_asked_once() {
    // решение 1: свежий файл не стоит ни карточки, ни истории; «кто я» — раз за запуск; итог — «открытые свежие»
    let env = Env::new("fresh", vec![T::new(1)]);
    let work = env.work(&[card(1, Status::InProgress)], &[1]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &work), updated(1));
    let spent = env.fake.spent();
    assert_eq!(spent, (1, 1), "первый заход: карточка и история одной заявки");
    assert_eq!(env.tail(&mut ax, &work), FRESH);
    assert_eq!(env.fake.spent(), spent, "второй заход над той же заявкой: ни карточки, ни истории");
    assert_eq!(env.fake.count("/api/user"), 1, "«кто я» спрошен один раз за два захода");
}

#[test]
fn a_ticket_changed_on_the_server_is_rewritten() {
    // обратная сторона «свежего»: строка новее файла — файл переписан, итог «обновлено 1»
    let env = Env::new("changed", vec![T::new(1)]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1])), updated(1));
    env.fake.edit(1, |t| t.changed = t0() + chrono::Duration::hours(3));
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1])), updated(1));
    let text = fs::read_to_string(env.kb.join(env.rel(1).unwrap())).unwrap();
    assert!(
        text.contains(&(t0() + chrono::Duration::hours(3)).format("изменена: %d.%m.%Y %H:%M").to_string()),
        "в файле новое время изменения:\n{text}"
    );
}

#[test]
fn a_card_without_a_row_is_read_with_get_task_and_a_fresh_file_then_costs_nothing_more() {
    // решение 1: строки нет — заход читает карточку сам (`get_task`) и строит строку; файл уже свежий — истории нет
    let env = Env::new("norow", vec![T::new(1)]);
    let cards = [card(1, Status::InProgress)];
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1])), updated(1)); // файл ложится по строке
    let before = env.fake.spent();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[])), FRESH, "строки нет, файл свежий");
    let after = env.fake.spent();
    assert_eq!((after.0 - before.0, after.1 - before.1), (1, 0), "одна карточка (заход строит строку), истории нет");
}

#[test]
fn a_card_without_a_row_and_without_a_file_is_written() {
    // тот же путь с нуля: строки и файла нет — карточка прочитана, файл записан
    let env = Env::new("norow-new", vec![T::new(1)]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[])), updated(1));
    assert!(env.rel(1).is_some(), "файл записан");
    assert!(env.fake.cards(1) >= 1);
}

#[test]
fn no_more_than_the_budget_of_cards_is_read_per_pass_and_the_rest_wait_without_a_link() {
    // решение 1: без строки — не больше BUDGET (30) карточек за заход, остальные ждут; их в OPEN.md — «файла в базе ещё нет»
    let total = BUDGET as i32 + 1;
    let env = Env::new("budget", (1..=total).map(T::new).collect());
    let cards: Vec<OpenCard> = (1..=total).map(|id| card(id, Status::InProgress)).collect();
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[])), updated(BUDGET));
    assert_eq!(env.fake.cards(total), 0, "последняя в порядке доски ждёт следующего захода");
    assert!(env.rel(total).is_none(), "её файла нет");
    assert!((1..total).all(|id| env.rel(id).is_some()), "первые {BUDGET} записаны");
    assert_eq!(env.open_md(), Some(env.expected_open_md(&cards)), "ссылки — у записанных, у последней — «файла ещё нет»");
}

#[test]
fn no_open_cards_say_so_and_still_write_an_empty_open_md() {
    // решение 4: открытых нет — «открытых нет»; OPEN.md — три пустых раздела (текст отличается от отсутствующего файла)
    let env = Env::new("empty", vec![]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &OpenWork::default()), NONE);
    assert_eq!(env.open_md(), Some(env.expected_open_md(&[])));
    assert_eq!(env.fake.spent(), (0, 0), "ни карточек, ни историй");
}

// ---------- 2. OPEN.md ----------

#[test]
fn open_md_lists_the_cards_with_links_to_their_files() {
    // решение 2: OPEN.md = open_index(карточки, путь файла от корня базы) — ссылка там, где файл записан
    let env = Env::new("openmd", vec![T::new(1), T::new(2), T::new(3)]);
    let cards = [card(1, Status::Inbox), card(2, Status::InProgress), card(3, Status::Waiting)];
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&cards, &[1, 2, 3]));
    let md = env.open_md().unwrap_or_default();
    assert!(!md.is_empty(), "OPEN.md в корне базы");
    assert_eq!(md, env.expected_open_md(&cards));
    assert!(md.contains(&format!("(<{}>)", env.rel(2).unwrap())), "ссылка на файл заявки 2:\n{md}");
}

/// Строки `OPEN.md` о заявке: она сама и чей ход.
fn about(env: &Env, id: i32) -> String {
    let md = env.open_md().unwrap_or_default();
    let start = format!("- [#{id} ");
    md.lines().skip_while(|l| !l.starts_with(&start)).take(2).collect::<Vec<_>>().join("\n")
}

#[test]
fn open_md_says_whose_turn_it_is_from_the_file_just_written_without_another_request() {
    let env = Env::new("turn", vec![T::new(1), T::new(2), T::new(3)]);
    let hour = |h: i64| t0() + chrono::Duration::hours(h);
    env.fake.edit(1, |t| t.talk = vec![(hour(1), "Я Сам", "Проверьте, пожалуйста"), (hour(2), "Петрова А.", "Не помогло")]);
    env.fake.edit(2, |t| t.talk = vec![(hour(1), "Петрова А.", "Не печатает"), (hour(2), "Я Сам", "Смотрю")]);
    let cards = [card(1, Status::Waiting), card(2, Status::Inbox), card(3, Status::Inbox)];
    let work = env.work(&cards, &[1, 2, 3]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &work), updated(3));
    assert_eq!(env.fake.spent(), (3, 3), "карточка и история — по разу на заявку, для выгрузки");
    let md = env.open_md().unwrap_or_default();
    assert!(md.contains("\nХод за нами — 2, с самых давних: #3, #1\n"), "третья ждёт с подачи:\n{md}");
    assert!(about(&env, 1).contains("· «В работе»"), "{md}");
    assert!(about(&env, 1).ends_with("\n  - ход за нами: заявитель Петрова А., 25.11.2026 12:00: «Не помогло»"), "{md}");
    assert!(about(&env, 2).ends_with("\n  - последнее слово — ваше (Я Сам), 25.11.2026 12:00: «Смотрю»"), "{md}");
    // ответили — ход перешёл этим же заходом
    env.fake.edit(1, |t| {
        t.talk.push((hour(3), "Я Сам", "Заменил картридж"));
        t.changed = hour(3);
    });
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1, 2, 3])), updated(1));
    assert!(about(&env, 1).ends_with(": «Заменил картридж»"), "{}", env.open_md().unwrap());
    assert!(env.open_md().unwrap().contains("\nХод за нами — 1, с самых давних: #3\n"));
}

#[test]
fn a_ticket_closed_by_the_names_of_the_settings_does_not_wait_for_us() {
    let mut env = Env::new("closed-names", vec![T::new(1)]);
    env.settings.closed_status_names = vec!["в работе".into()];
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[1]));
    let md = env.open_md().unwrap();
    assert!(!md.contains("Ход за нами —") && about(&env, 1).contains("\n  - открыто ещё никто не писал"), "{md}");
}

#[test]
fn open_md_links_the_answer_as_soon_as_it_is_there_and_says_when_it_is_older_than_the_last_word() {
    let env = Env::new("answer", vec![T::new(1)]);
    env.fake.edit(1, |t| t.talk = vec![(t0(), "Петрова А.", "Не печатает")]);
    let work = env.work(&[card(1, Status::Inbox)], &[1]);
    let mut ax = env.export();
    env.tail(&mut ax, &work);
    assert!(!about(&env, 1).contains("разбор"), "разбора ещё нет");
    fs::create_dir_all(env.kb.join("answers")).unwrap();
    let answer = env.kb.join("answers/1.md");
    fs::write(&answer, "# 1\n\nСуть.\n").unwrap();
    let written = |at: Date| fs::File::options().write(true).open(&answer).unwrap().set_modified(at.into()).unwrap();
    written(t0() + chrono::Duration::minutes(1));
    assert_eq!(env.tail(&mut ax, &work), FRESH, "заявка та же — выгружать нечего");
    assert!(about(&env, 1).contains(" · [разбор](<answers/1.md>)\n"), "{}", about(&env, 1));
    written(t0() - chrono::Duration::minutes(1));
    env.tail(&mut ax, &work);
    assert!(about(&env, 1).contains(" · [разбор](<answers/1.md>) (написан до последнего слова)\n"), "{}", about(&env, 1));
    // чьё бы оно ни было: «не помогло» пишет и третий
    env.fake.edit(1, |t| {
        t.talk.push((t0() + chrono::Duration::hours(1), "Соседов П.", "И у нас"));
        t.changed = t0() + chrono::Duration::hours(1);
    });
    written(t0() + chrono::Duration::minutes(1));
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[1]));
    assert!(about(&env, 1).contains("(написан до последнего слова)\n  - последнее слово — участник Соседов П."), "{}", about(&env, 1));
    // пустой файл — не разбор: и карточка его не покажет
    fs::write(&answer, "\n").unwrap();
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[1]));
    assert!(!about(&env, 1).contains("разбор"), "{}", about(&env, 1));
}

#[test]
fn a_ticket_that_could_not_be_exported_this_time_keeps_its_link_and_says_that_the_file_is_old() {
    let env = Env::new("old-file", vec![T::new(1)]);
    env.fake.edit(1, |t| t.talk = vec![(t0(), "Петрова А.", "Не печатает")]);
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[1]));
    assert!(env.open_md().unwrap().contains("Ход за нами — 1"), "проверка сама");
    // ей ответили, а карточка на этот раз не прочиталась: в файле — прежнее
    env.fake.edit(1, |t| {
        t.changed = t0() + chrono::Duration::hours(1);
        t.card_fails = 503;
    });
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[1])), OPEN_FAILED);
    let md = env.open_md().unwrap();
    assert!(
        about(&env, 1).starts_with(&format!("- [#1 Заявка 1](<{}>) · Средний · выгружена до последних изменений", env.rel(1).unwrap())),
        "{md}"
    );
    assert!(!md.contains("Ход за нами —"), "чей ход, по старому файлу не сказать:\n{md}");
}

#[test]
fn open_md_is_not_touched_on_a_pass_over_an_unchanged_board_and_is_rewritten_when_the_board_changes() {
    // решение 2: писать, только если текст отличается от файла: те же байты и то же время изменения; правка доски — запись
    let env = Env::new("untouched", vec![T::new(1), T::new(2)]);
    let mut ax = env.export();
    let cards = [card(1, Status::InProgress), card(2, Status::Inbox)];
    env.tail(&mut ax, &env.work(&cards, &[1, 2]));
    let path = env.kb.join(OPEN_FILE);
    assert!(path.exists(), "после первого захода OPEN.md записан");
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    let (bytes, stamp) = (fs::read(&path).unwrap(), fs::metadata(&path).unwrap().modified().unwrap());
    env.tail(&mut ax, &env.work(&cards, &[1, 2]));
    assert_eq!(fs::read(&path).unwrap(), bytes, "текст тот же");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp, "файл не переписан — время изменения прежнее");
    // колонка карточки сменилась — текст другой, файл записан
    let moved = [card(1, Status::Waiting), card(2, Status::Inbox)];
    env.tail(&mut ax, &env.work(&moved, &[1, 2]));
    assert_eq!(env.open_md(), Some(env.expected_open_md(&moved)), "доска изменилась — OPEN.md обновлён");
    assert_ne!(fs::metadata(&path).unwrap().modified().unwrap(), stamp, "и это настоящая запись");
    let leftovers: Vec<_> =
        fs::read_dir(&env.kb).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).collect();
    assert!(leftovers.is_empty(), "временного файла записи не осталось: {leftovers:?}");
}

/// Заявка, где я ответил 18 ноября — за восемь дней до «сегодня» стенда, и с тех пор молчат.
fn answered_long_ago(tag: &str) -> Env {
    let env = Env::new(tag, vec![T::new(1)]);
    env.fake.edit(1, |t| t.talk = vec![(at(2026, 11, 18, 10, 0), "Я Сам", "Проверьте, пожалуйста")]);
    env
}

#[test]
fn a_ticket_i_answered_long_ago_is_named_silent_in_open_md() {
    let env = answered_long_ago("silent");
    assert_eq!(env.settings.silent_days, 5, "порог по умолчанию");
    env.tail(&mut env.export(), &env.work(&[card(1, Status::Waiting)], &[1]));
    let md = env.open_md().unwrap_or_default();
    assert!(md.contains("\nМолчат 5 дней и дольше — 1, с самых давних: #1\n"), "{md}");
}

#[test]
fn the_silence_threshold_of_the_settings_decides_who_is_named() {
    let mut env = answered_long_ago("silent-setting");
    let cards = [card(1, Status::Waiting)];
    env.settings.silent_days = 9;
    env.tail(&mut env.export(), &env.work(&cards, &[1]));
    let md = env.open_md().unwrap_or_default();
    assert!(md.contains("Проверьте, пожалуйста") && !md.contains("Молчат"), "восемь дней из девяти — ещё не молчит:\n{md}");
    env.settings.silent_days = 8;
    env.tail(&mut env.export(), &env.work(&cards, &[1]));
    let md = env.open_md().unwrap_or_default();
    assert!(md.contains("\nМолчат 8 дней и дольше — 1, с самых давних: #1\n"), "порог восемь:\n{md}");
}

#[test]
fn a_second_pass_on_the_same_day_does_not_rewrite_the_open_md_with_a_silent_ticket() {
    let env = answered_long_ago("silent-quiet");
    let work = env.work(&[card(1, Status::Waiting)], &[1]);
    let mut ax = env.export();
    env.tail(&mut ax, &work);
    let md = env.open_md().unwrap_or_default();
    assert!(md.contains("\nМолчат "), "молчащий назван:\n{md}");
    let path = env.kb.join(OPEN_FILE);
    let old = std::time::SystemTime::now() - Duration::from_secs(3600);
    fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    env.tail_at(&mut ax, &work, at(2026, 11, 26, 23, 59));
    assert_eq!(env.open_md(), Some(md), "текст тот же");
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp, "файл не переписан");
}

#[test]
fn with_the_open_part_off_nothing_is_asked_and_an_old_open_md_stays() {
    // решения 1–2: выключено — ни запроса, ни OPEN.md; прежний остаётся как есть; без отправки в GitHub заход — None
    // для сравнения: те же карточка и строка при включённых открытых — заход идёт и пишет
    let control = Env::new("off-control", vec![T::new(1)]);
    assert_eq!(control.tail(&mut control.export(), &control.work(&[card(1, Status::InProgress)], &[1])), updated(1));
    let mut env = Env::new("off", vec![T::new(1)]);
    env.settings.knowledge_open_tickets = false;
    fs::create_dir_all(&env.kb).unwrap();
    fs::write(env.kb.join(OPEN_FILE), "старый список\n").unwrap();
    let mut ax = env.export();
    let line = ax.open_pass(&env.fake.client(), &env.work(&[card(1, Status::InProgress)], &[1]), now(), &AtomicBool::new(false), &fast());
    assert_eq!(line, None, "ничего не включено — хвоста нет");
    assert_eq!(env.fake.paths(), Vec::<String>::new(), "ни одного запроса");
    assert_eq!(env.open_md().as_deref(), Some("старый список\n"), "старый OPEN.md не тронут");
    assert!(env.rel(1).is_none(), "файл заявки не записан");
}

#[test]
fn the_folder_is_created_and_a_git_folder_gets_tmp_in_its_gitignore() {
    // решение 1: папку создаёт заход, как `pass_at`; в репозитории — строка *.tmp в .gitignore
    let env = Env::new("folder", vec![T::new(1)]);
    assert!(!env.kb.exists());
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1]));
    assert!(env.kb.join("tickets").is_dir(), "папки базы не было — заход её создал");
    let rig = Rig::new("gitignore");
    let env = Env::new("gitignore", vec![T::new(1)]).in_folder(&rig.kb);
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1]));
    let ignore = fs::read_to_string(rig.kb.join(".gitignore")).unwrap_or_default();
    assert!(ignore.lines().any(|l| l.trim() == "*.tmp"), "в .gitignore базы — *.tmp: {ignore:?}");
}

// ---------- 4. ошибки открытой части ----------

#[test]
fn a_card_the_server_cant_answer_fails_the_part_once_in_the_log() {
    // решение 4: сервер не отвечает (503 — сбой сервера, не заявки) — «открытые: не удалось …», в errors.log по разу на текст
    let mut broken = T::new(9);
    broken.card_fails = 503;
    let env = Env::new("cardfail", vec![broken]);
    let work = env.work(&[card(9, Status::InProgress)], &[]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &work), OPEN_FAILED);
    assert_eq!(env.tail(&mut ax, &work), OPEN_FAILED, "и второй заход");
    assert_eq!(env.log().len(), 1, "одна и та же ошибка — одна запись: {:?}", env.log());
}

#[test]
fn a_deleted_ticket_on_the_board_is_not_read_but_the_rest_goes_on() {
    // заявку удалили на сервере (404 — ошибка самой заявки): остальные выгружаются, в хвосте «не прочитано», лог — раз на заявку
    let mut gone = T::new(9);
    gone.card_fails = 404;
    let env = Env::new("gone", vec![gone, T::new(1)]);
    let work = env.work(&[card(9, Status::Inbox), card(1, Status::InProgress)], &[]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &work), "открытых обновлено 1, не прочитано 1 — подробности в errors.log");
    assert_eq!(env.tail(&mut ax, &work), "открытые свежие, не прочитано 1 — подробности в errors.log", "и дальше");
    let log = env.log();
    assert_eq!(log.len(), 1, "про удалённую — одна запись за два захода: {log:?}");
    assert!(log[0].contains("#9"), "{log:?}");
}

#[test]
fn after_an_outage_the_known_cards_keep_their_links_in_open_md() {
    // сервер лёг на карточке без строки: чтения прекращены, но карточки с известной строкой и файлом — со ссылкой в OPEN.md
    let mut down = T::new(1);
    down.card_fails = 503;
    let env = Env::new("outage-links", vec![down, T::new(2)]);
    let mut ax = env.export();
    let both = env.work(&[card(1, Status::Inbox), card(2, Status::InProgress)], &[2]);
    let _ = env.tail(&mut ax, &env.work(&[card(2, Status::InProgress)], &[2])); // файл заявки 2 уже в базе
    assert_eq!(env.tail(&mut ax, &both), OPEN_FAILED);
    let open = fs::read_to_string(env.kb.join("OPEN.md")).unwrap();
    let line = open.lines().find(|l| l.contains("#2 ")).unwrap_or_default().to_string();
    assert!(line.contains("](<tickets/"), "заявка 2 — со ссылкой: {open}");
}

#[test]
fn a_server_error_on_every_card_is_an_outage_not_a_list_of_unreadable_tickets() {
    // 500 — сбой сервера, а не «заявки нет»: своими считаются только 404 и 403
    let mut broken = T::new(1);
    broken.card_fails = 500;
    let env = Env::new("http500", vec![broken]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[])), OPEN_FAILED);
}

#[test]
fn a_server_that_stops_answering_stops_the_card_reads() {
    // 503 на первой карточке: сервер лежит — остальные карточки не спрашиваем (не 30 запросов в пустоту)
    let mut down = T::new(1);
    down.card_fails = 503;
    let env = Env::new("down", vec![down, T::new(2)]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::Inbox), card(2, Status::Inbox)], &[])), OPEN_FAILED);
    assert_eq!(env.fake.count("/api/task/2?"), 0, "вторую карточку не спрашивали");
}

#[test]
fn a_ticket_that_fails_inside_the_export_fails_the_part() {
    // строка известна (чтения карточки заходом нет), а выгрузка сама не прочитала заявку: файл не стал свежим — «не удалось»
    let mut broken = T::new(4);
    broken.card_fails = 503;
    let env = Env::new("rowfail", vec![broken]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(4, Status::InProgress)], &[4])), OPEN_FAILED);
    let log = env.log();
    assert!(log.iter().any(|l| l.contains("не выгружена #4")), "в errors.log — какая заявка не выгружена: {log:?}");
}

#[test]
fn an_export_error_is_reported_the_same_way() {
    // решение 4: ошибка выгрузки (папку базы не создать: на её месте файл) — та же часть «открытые: не удалось», запись в логе
    let env = Env::new("exportfail", vec![T::new(1)]);
    fs::write(&env.kb, "я файл, а не папка").unwrap();
    let mut ax = env.export();
    let tail = env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1]));
    assert!(tail.starts_with(OPEN_FAILED), "хвост: {tail}");
    assert_eq!(env.log().len(), 1, "{:?}", env.log());
}

#[test]
fn git_still_runs_after_an_open_part_error() {
    // решение 3–4: ошибка открытой части не отменяет отправку: изменение в папке базы уходит в GitHub
    let rig = Rig::new("after-error");
    let mut broken = T::new(9);
    broken.card_fails = 503;
    let mut env = Env::new("after-error", vec![broken]).in_folder(&rig.kb);
    env.settings.knowledge_git_push = true;
    fs::write(rig.kb.join("seed.md"), "изменённая\n").unwrap();
    let mut ax = env.export();
    let tail = env.tail(&mut ax, &env.work(&[card(9, Status::InProgress)], &[]));
    assert_eq!(tail, format!("{OPEN_FAILED}, {PUSHED}"));
    assert_eq!(rig.remote_file("kb/seed.md"), "изменённая", "изменение ушло в GitHub");
}

// ---------- 3. git ----------

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git запускается");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// «GitHub» — голый репозиторий, рабочая копия, папка базы `work/kb` с начальным коммитом (как `git_sync.rs`).
struct Rig {
    root: PathBuf,
    remote: PathBuf,
    work: PathBuf,
    kb: PathBuf,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        static N: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!("tb-autoopen-git-{tag}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let (remote, work) = (root.join("remote.git"), root.join("work"));
        git(&root, &["init", "--bare", "-b", "main", "remote.git"]);
        git(&root, &["clone", "-q", "remote.git", "work"]);
        git(&work, &["config", "user.name", "Тест"]);
        git(&work, &["config", "user.email", "test@example.invalid"]);
        git(&work, &["config", "http.proxy", ""]);
        git(&work, &["config", "core.autocrlf", "false"]); // Git for Windows: иначе после checkout файлы — с CRLF
        git(&work, &["checkout", "-q", "-B", "main"]);
        let kb = work.join("kb");
        fs::create_dir_all(&kb).unwrap();
        // база — подпапка хранилища Obsidian: подпапку TicketBoard отправляет, только когда корень — хранилище
        fs::create_dir_all(work.join(".obsidian")).unwrap();
        fs::write(kb.join("seed.md"), "одна\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-q", "-m", "init"]);
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        Rig { root, remote, work, kb }
    }

    fn remote_count(&self) -> u32 {
        git(&self.remote, &["rev-list", "--count", "main"]).parse().unwrap()
    }

    fn remote_file(&self, path: &str) -> String {
        git(&self.remote, &["show", &format!("main:{path}")])
    }

    fn remote_paths(&self) -> Vec<String> {
        git(&self.remote, &["-c", "core.quotepath=false", "ls-tree", "-r", "--name-only", "main"]).lines().map(String::from).collect()
    }

    fn break_origin(&self) {
        git(&self.work, &["remote", "set-url", "origin", self.root.join("nowhere.git").to_str().unwrap()]);
    }

    fn fix_origin(&self) {
        git(&self.work, &["remote", "set-url", "origin", self.remote.to_str().unwrap()]);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn git_env(tag: &str, tickets: Vec<T>, rig: &Rig) -> Env {
    let mut env = Env::new(tag, tickets).in_folder(&rig.kb);
    env.settings.knowledge_git_push = true;
    env
}

#[test]
fn the_exported_files_and_open_md_are_committed_and_pushed_and_a_quiet_pass_adds_no_commit() {
    // решение 3: после выгрузки — commit и push папки базы с сообщением «TicketBoard: база знаний дд.мм.гггг чч:мм»
    let rig = Rig::new("push");
    let env = git_env("push", vec![T::new(1)], &rig);
    let work = env.work(&[card(1, Status::InProgress)], &[1]);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &work), format!("{}, {PUSHED}", updated(1)));
    assert_eq!(rig.remote_count(), 2, "один новый коммит");
    assert_eq!(git(&rig.remote, &["log", "-1", "--format=%s", "main"]), "TicketBoard: база знаний 26.11.2026 12:00");
    let paths = rig.remote_paths();
    assert!(paths.contains(&"kb/OPEN.md".to_string()), "OPEN.md ушёл: {paths:?}");
    assert!(paths.contains(&format!("kb/{}", env.rel(1).unwrap())), "файл заявки ушёл: {paths:?}");
    assert_eq!(rig.remote_file("kb/OPEN.md"), env.open_md().unwrap().trim());
    // ничего не изменилось — коммита нет, а в трее всё равно «✓»
    assert_eq!(env.tail(&mut ax, &work), format!("{FRESH}, {PUSHED}"));
    assert_eq!(rig.remote_count(), 2, "второй заход — без нового коммита");
}

#[test]
fn a_folder_outside_a_repository_has_no_git_part() {
    // решение 3: не репозиторий — части про GitHub нет вовсе (и ошибки нет)
    let mut env = Env::new("notrepo", vec![T::new(1)]);
    env.settings.knowledge_git_push = true;
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1])), updated(1));
    assert!(env.log().is_empty(), "{:?}", env.log());
}

#[test]
fn with_the_open_part_off_a_git_folder_is_still_pushed_and_no_ticket_is_asked() {
    // решения 1 и 3 независимы: открытые выключены, отправка включена — изменения базы уходят, сервер молчит, OPEN.md прежний
    let rig = Rig::new("git-only");
    let mut env = git_env("git-only", vec![T::new(1)], &rig);
    env.settings.knowledge_open_tickets = false;
    fs::write(rig.kb.join(OPEN_FILE), "старый список\n").unwrap();
    fs::write(rig.kb.join("seed.md"), "правка\n").unwrap();
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1])), PUSHED);
    assert_eq!(env.fake.paths(), Vec::<String>::new(), "ни одного запроса");
    assert_eq!(rig.remote_file("kb/seed.md"), "правка");
    assert_eq!(rig.remote_file("kb/OPEN.md"), "старый список", "OPEN.md не пересоздан");
}

#[test]
fn a_failed_push_says_so_and_is_logged_once_per_distinct_text_and_a_success_clears_it() {
    // решение 3: «GitHub: не отправлено …» в трее, «Отправка базы в GitHub: <текст>» — один раз на повтор; успех — забыто
    let rig = Rig::new("fail");
    let env = git_env("fail", vec![T::new(1)], &rig);
    let cards = [card(1, Status::InProgress)];
    let mut ax = env.export();
    rig.break_origin();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1])), format!("{}, {NOT_SENT}", updated(1)));
    assert_eq!(
        env.tail(&mut ax, &env.work(&cards, &[1])),
        format!("{FRESH}, {NOT_SENT}"),
        "коммит остался локально — отправка снова не удалась"
    );
    let logged = || env.log().into_iter().filter(|l| l.starts_with(GIT_LOG)).count();
    assert_eq!(logged(), 1, "тот же сбой на втором заходе в лог не пишется: {:?}", env.log());
    rig.fix_origin();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1])), format!("{FRESH}, {PUSHED}"), "починили — всё, что осталось, ушло");
    assert_eq!(rig.remote_count(), 2);
    // успех забыл прежний сбой: тот же сбой снова — новая запись
    env.fake.edit(1, |t| t.changed = t0() + chrono::Duration::hours(2));
    rig.break_origin();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1])), format!("{}, {NOT_SENT}", updated(1)));
    assert_eq!(logged(), 2, "после успеха тот же текст логируется заново: {:?}", env.log());
}

#[test]
fn the_git_program_is_the_one_given_with_use_git() {
    // шов: свой git (программы нет) — Failed → «не отправлено», запись в логе; по умолчанию — настоящий `git`
    let mut env = Env::new("seam", vec![T::new(1)]);
    env.settings.knowledge_git_push = true;
    let mut ax = env.export();
    ax.use_git(Git { program: PathBuf::from("/nonexistent/tb-git"), timeout: Duration::from_secs(5) });
    let tail = env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1]));
    assert_eq!(tail, format!("{}, {NOT_SENT}", updated(1)));
    assert!(env.log().iter().any(|l| l.starts_with(GIT_LOG)), "{:?}", env.log());
}

// ---------- 5. остановка ----------

#[test]
fn a_stopped_pass_returns_nothing_and_logs_nothing() {
    // решение 5: остановили (посреди захода — сервер поднимает флаг, когда у него просят карточку 1, у которой строки нет) — None, лога нет, git не идёт
    // для сравнения: тот же заход без остановки сообщает об ошибке карточки
    let mut broken = T::new(1);
    broken.card_fails = 503;
    let rig = Rig::new("stop");
    let control = Env::new("stop-control", vec![broken.clone()]);
    let mut ax = control.export();
    assert_eq!(control.tail(&mut ax, &control.work(&[card(1, Status::InProgress)], &[])), OPEN_FAILED, "без остановки — ошибка");

    let stop = Arc::new(AtomicBool::new(false));
    let mut env = Env::with("stop", Fake::raising(vec![broken], Some((1, stop.clone())))).in_folder(&rig.kb);
    env.settings.knowledge_git_push = true;
    fs::write(rig.kb.join("seed.md"), "правка\n").unwrap();
    let mut ax = env.export();
    let line = ax.open_pass(&env.fake.client(), &env.work(&[card(1, Status::InProgress)], &[]), now(), &stop, &fast());
    assert!(stop.load(SeqCst), "сервер получил запрос карточки и поднял флаг");
    assert_eq!(line, None, "остановили — итога нет");
    assert!(env.log().is_empty(), "на свою остановку не жалуемся: {:?}", env.log());
    assert_eq!(rig.remote_count(), 1, "git после остановки не идёт");
}

// ---------- условия ----------

fn can(mutate: impl FnOnce(&mut Settings), has_client: bool, journal: bool) -> (bool, bool) {
    let mut s = Settings {
        base_url: "http://127.0.0.1:1/".into(),
        login: "me".into(),
        auto_sync_minutes: 5,
        auto_export_closed: false,
        knowledge_open_tickets: true,
        knowledge_git_push: true,
        ..Settings::default()
    };
    mutate(&mut s);
    let dir = std::env::temp_dir();
    let ax = AutoExport::new(&s, &dir, journal.then(|| dir.clone()));
    (ax.open_can_run(has_client), ax.any_can_run(has_client))
}

#[test]
fn the_open_part_runs_when_either_switch_is_on() {
    // условие: (открытые || отправка) при прочих — оба включены, один из двух, ни одного
    assert_eq!(can(|_| {}, true, true), (true, true), "оба включены");
    assert_eq!(can(|s| s.knowledge_git_push = false, true, true), (true, true), "только открытые");
    assert_eq!(can(|s| s.knowledge_open_tickets = false, true, true), (true, true), "только отправка");
    assert_eq!(
        can(
            |s| {
                s.knowledge_open_tickets = false;
                s.knowledge_git_push = false
            },
            true,
            true
        ),
        (false, false),
        "ни открытых, ни отправки, закрытые выключены — заходить незачем"
    );
}

#[test]
fn the_open_part_needs_auto_sync_a_server_and_a_writable_board() {
    // условие: автообновление не на нуле, сервер задан (клиент есть), доска пишется (journal)
    assert_eq!(can(|s| s.auto_sync_minutes = 0, true, true), (false, false), "автообновление 0");
    assert_eq!(can(|s| s.auto_sync_minutes = -1, true, true), (false, false), "автообновление меньше нуля");
    assert_eq!(can(|s| s.auto_sync_minutes = 1, true, true), (true, true), "минута — ещё идёт");
    assert_eq!(can(|_| {}, false, true), (false, false), "клиента нет");
    assert_eq!(can(|_| {}, true, false), (false, false), "доска только для чтения — ничего не пишется");
}

#[test]
fn any_can_run_adds_the_closed_export_to_the_open_part() {
    // заход нужен и ради закрытых одних: открытая часть выключена, а any_can_run — да
    let none = |s: &mut Settings| {
        s.knowledge_open_tickets = false;
        s.knowledge_git_push = false;
    };
    assert_eq!(
        can(
            |s| {
                none(s);
                s.auto_export_closed = true
            },
            true,
            true
        ),
        (false, true),
        "только закрытые"
    );
    assert_eq!(
        can(
            |s| {
                none(s);
                s.auto_export_closed = true;
                s.auto_sync_minutes = 0
            },
            true,
            true
        ),
        (false, false),
        "закрытые, но автообновление 0"
    );
    assert_eq!(
        can(
            |s| {
                none(s);
                s.auto_export_closed = true
            },
            false,
            true
        ),
        (false, false),
        "закрытые, но клиента нет"
    );
    assert_eq!(can(|s| s.auto_export_closed = true, true, true), (true, true), "все три");
}

// ---------- строка трея ----------

#[test]
fn the_tray_line_joins_the_closed_line_and_the_open_tail() {
    let closed = || Some("база знаний: 12:00, выгружено 3".to_string());
    let tail = || Some("открытых обновлено 2, в GitHub ✓".to_string());
    assert_eq!(
        pass_line(closed(), tail(), now()).as_deref(),
        Some("база знаний: 12:00, выгружено 3, открытых обновлено 2, в GitHub ✓"),
        "закрытые как есть, хвост через «, »"
    );
    assert_eq!(pass_line(closed(), None, now()).as_deref(), Some("база знаний: 12:00, выгружено 3"), "хвоста нет — строка закрытых");
    assert_eq!(
        pass_line(None, tail(), at(2026, 11, 26, 9, 5)).as_deref(),
        Some("база знаний: 09:05, открытых обновлено 2, в GitHub ✓"),
        "закрытых нет — «база знаний: ЧЧ:мм, хвост» со временем захода"
    );
    assert_eq!(pass_line(None, None, now()), None, "нет ничего — нет строки");
}

// ---------- F-pass: находки ревью раунда ----------

/// Стенд, у которого папка данных — `data` (внутри репозитория стенда), а база — `kb` или папка по умолчанию (`""`).
fn env_at(tag: &str, tickets: Vec<T>, data: &Path, kb: Option<&Path>) -> Env {
    let fake = Fake::new(tickets);
    fs::create_dir_all(data).unwrap();
    let mut env = Env::with(tag, fake);
    env.data = Tmp(data.to_path_buf());
    env.settings.knowledge_git_push = true;
    match kb {
        Some(kb) => {
            env.kb = kb.to_path_buf();
            env.settings.knowledge_dir = kb.display().to_string();
        }
        None => {
            env.kb = data.join("knowledge");
            env.settings.knowledge_dir = String::new();
        }
    }
    env
}

#[test]
fn p2_the_default_folder_inside_a_bigger_repository_is_not_pushed_but_a_chosen_one_is() {
    // F P2: папка «knowledge» рядом с exe, а репозиторий начинается выше (исходники программы, чужой проект) — не отправляется:
    // ни коммита, ни части про GitHub. Та же папка, названная в настройках явно (`KnowledgeDir`), — отправляется
    let rig = Rig::new("p2-default");
    let data = rig.work.join("app");
    let env = env_at("p2-default", vec![T::new(1)], &data, None);
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1])), updated(1), "по умолчанию — без части про GitHub");
    assert_eq!(rig.remote_count(), 1, "коммита нет");

    let rig = Rig::new("p2-chosen");
    let data = rig.work.join("app");
    let kb = data.join("knowledge");
    let env = env_at("p2-chosen", vec![T::new(1)], &data, Some(&kb));
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&[card(1, Status::InProgress)], &[1])), format!("{}, {PUSHED}", updated(1)));
    assert_eq!(rig.remote_count(), 2, "выбранную пользователем папку отправляют");
}

const INSIDE: &str = "папка базы содержит папку программы (settings.json, tickets.json) — не отправляю; выберите для базы другую папку";

fn app_files_stay_out(rig: &Rig, env: &Env) {
    let mut ax = env.export();
    let work = env.work(&[card(1, Status::InProgress)], &[1]);
    assert_eq!(env.tail(&mut ax, &work), format!("{}, {NOT_SENT}", updated(1)));
    assert_eq!(env.tail(&mut ax, &work), format!("{FRESH}, {NOT_SENT}"), "и вторым заходом");
    let told: Vec<String> = env.log().into_iter().filter(|l| l.starts_with(GIT_LOG)).collect();
    assert_eq!(told, vec![format!("{GIT_LOG}{INSIDE}")], "причина — в лог один раз");
    assert_eq!(rig.remote_count(), 1, "ничего не закоммичено и не отправлено");
    let paths = rig.remote_paths();
    assert!(!paths.iter().any(|p| p.ends_with("settings.json") || p.ends_with("tickets.json")), "настройки не ушли в GitHub: {paths:?}");
}

#[test]
fn p3_a_data_folder_inside_the_knowledge_folder_is_never_sent() {
    // F P3: база — папка, внутри которой лежат settings.json (логин, зашифрованный пароль) и tickets.json: не отправлять
    let rig = Rig::new("p3-inside");
    let data = rig.kb.join("app");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("settings.json"), r#"{"IntraserviceLogin":"me"}"#).unwrap();
    fs::write(data.join("tickets.json"), "[]").unwrap();
    let env = env_at("p3-inside", vec![T::new(1)], &data, Some(&rig.kb));
    app_files_stay_out(&rig, &env);
}

#[test]
fn p3_the_knowledge_folder_equal_to_the_data_folder_is_never_sent() {
    let rig = Rig::new("p3-equal");
    fs::write(rig.kb.join("settings.json"), r#"{"IntraserviceLogin":"me"}"#).unwrap();
    fs::write(rig.kb.join("tickets.json"), "[]").unwrap();
    let env = env_at("p3-equal", vec![T::new(1)], &rig.kb, Some(&rig.kb));
    app_files_stay_out(&rig, &env);
}

#[test]
fn p4_a_ticket_with_attachments_is_exported_and_rewritten_without_a_failure() {
    // F P4: в `ExportResult.error` идут и справки («Вложения: уже были 2.», «скачано 1 (20 КБ)») — это не сбой: хвост «обновлено 1»
    let mut ticket = T::new(1);
    ticket.files.push((5, "a.txt", b"hello".to_vec()));
    let mut env = Env::new("p4", vec![ticket]);
    env.settings.knowledge_attachments = ticketboard::export::AttachmentScope::All;
    let cards = [card(1, Status::InProgress)];
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1])), updated(1), "первый заход: файл и вложение");
    env.fake.edit(1, |t| t.changed = t0() + chrono::Duration::hours(2));
    assert_eq!(env.tail(&mut ax, &env.work(&cards, &[1])), updated(1), "переписан после новой даты изменения");
    let failures: Vec<String> = env.log().into_iter().filter(|l| l.starts_with("Открытые заявки:")).collect();
    assert!(failures.is_empty(), "справки о вложениях в лог как сбой не идут: {failures:?}");
}

#[test]
fn p5_a_stopped_pass_creates_no_folder_and_writes_no_gitignore() {
    // F P5: `stop` уже поднят — до всего: ни папки базы, ни .gitignore в репозитории
    let rig = Rig::new("p5");
    let mut env = Env::new("p5", vec![T::new(1)]);
    env.settings.knowledge_git_push = true;
    let fresh = env.kb.clone();
    let mut ax = env.export();
    let stop = AtomicBool::new(true);
    let line = ax.open_pass(&env.fake.client(), &env.work(&[card(1, Status::InProgress)], &[1]), now(), &stop, &fast());
    assert_eq!(line, None);
    assert!(!fresh.exists(), "папку базы остановленный заход не создаёт");
    // в репозитории — ни .gitignore
    let env = git_env("p5-repo", vec![T::new(1)], &rig);
    let mut ax = env.export();
    assert_eq!(ax.open_pass(&env.fake.client(), &env.work(&[card(1, Status::InProgress)], &[1]), now(), &stop, &fast()), None);
    assert!(!rig.kb.join(".gitignore").exists(), "и .gitignore не пишет");
    assert_eq!(env.fake.paths(), Vec::<String>::new(), "и сервер не спрошен");
}

/// Строка захода, в которой есть беда (точка в шапке окна поиска — жёлтая, 1.2.0): каждая неудача зовёт в errors.log, удача — нет.
#[test]
fn a_pass_line_in_trouble_is_told_from_a_good_one() {
    use ticketboard::autoexport::in_trouble;
    for good in ["база знаний: 12:05, выгружено 3 за 41 с, открытые свежие, в GitHub ✓", "база знаний: 12:05, открытых обновлено 2", ""]
    {
        assert!(!in_trouble(good), "{good}");
    }
    for bad in [
        "база знаний: не удалось (12:05) — подробности в errors.log",
        "база знаний: 12:05, новых нет, пропущено 2 (errors.log)",
        "база знаний: 12:05, открытые свежие, GitHub: не отправлено — подробности в errors.log",
    ] {
        assert!(in_trouble(bad), "{bad}");
    }
}

// ---------- Отчёт захода и отправка по кнопке: окно «База знаний» (1.5.0, проверки 9–10) ----------

fn named(id: i32, new: bool) -> Written {
    Written { id, title: format!("Заявка {id}"), new }
}

/// Часть «открытые» последнего захода.
fn open_of(ax: &mut AutoExport) -> Part {
    ax.take_report().open.expect("открытая часть шла")
}

#[test]
fn the_report_names_the_written_open_tickets_and_the_rows_they_were_checked_by() {
    let env = Env::new("r-open", vec![T::new(1), T::new(2), T::new(3)]);
    let cards = [card(1, Status::Inbox), card(2, Status::InProgress), card(3, Status::Waiting)];
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&cards, &[1, 2]));
    let report = ax.take_report();
    let mut written = report.open.clone().unwrap().written;
    written.sort_by_key(|w| w.id);
    assert_eq!(written, [named(1, true), named(2, true), named(3, true)]);
    assert_eq!(report.open.unwrap().error, "");
    assert!(report.closed.is_none() && report.git.is_none(), "закрытых и отправки заход не делал");
    let mut rows: Vec<_> = report.rows.iter().map(|r| (r.id, r.changed)).collect();
    rows.sort();
    assert_eq!(rows, [(1, Some(t0())), (2, Some(t0())), (3, Some(t0()))], "и той, что прочитана карточкой");
    assert!(ax.take_report().open.is_none(), "отданный отчёт забыт");
    // вторым заходом переписана одна — «обновлена», остальные свежие
    env.fake.edit(2, |t| t.changed = t0() + chrono::Duration::hours(2));
    env.tail(&mut ax, &env.work(&cards, &[1, 2, 3]));
    assert_eq!(open_of(&mut ax), Part { written: vec![named(2, false)], ..Part::default() });
    env.tail(&mut ax, &env.work(&cards, &[1, 2, 3]));
    assert_eq!(open_of(&mut ax), Part::default(), "ничего нового");
}

#[test]
fn the_report_tells_why_the_open_part_failed_and_how_many_were_not_read() {
    let mut gone = T::new(1);
    gone.card_fails = 404;
    let mut down = T::new(2);
    down.card_fails = 503;
    let env = Env::new("r-fail", vec![gone, down, T::new(3)]);
    let mut ax = env.export();
    let cards = [card(1, Status::Inbox), card(3, Status::Inbox)];
    env.tail(&mut ax, &env.work(&cards, &[3]));
    let part = open_of(&mut ax);
    assert_eq!((part.written, part.skipped, part.error.as_str()), (vec![named(3, true)], 1, ""));
    env.tail(&mut ax, &env.work(&[card(2, Status::Inbox)], &[]));
    let first = open_of(&mut ax).error;
    assert!(first.contains("503"), "{first}");
    env.tail(&mut ax, &env.work(&[card(2, Status::Inbox)], &[]));
    assert_eq!(open_of(&mut ax).error, first, "та же беда вторым заходом — в отчёте тоже, хоть в лог она и не идёт");
}

// ---------- Отчёт захода: что база знает об открытых заявках — доске (1.11.0, карточка S2) ----------

/// Что файлы этих заявок говорят сейчас — то, по чему заход писал `OPEN.md`.
fn in_files(env: &Env, ids: &[i32]) -> HashMap<i32, InBase> {
    let read = |id| InBase::read(&env.kb, id, env.rel(id).expect("файл заявки в базе"), "Я Сам", &env.settings.closed_names());
    ids.iter().map(|&id| (id, read(id))).collect()
}

fn known_ids(known: &HashMap<i32, InBase>) -> Vec<i32> {
    let mut ids: Vec<i32> = known.keys().copied().collect();
    ids.sort();
    ids
}

#[test]
fn the_report_carries_what_the_files_of_the_open_tickets_say_without_another_request() {
    let env = Env::new("k-all", vec![T::new(1), T::new(2), T::new(3)]);
    let hour = |h: i64| t0() + chrono::Duration::hours(h);
    env.fake.edit(1, |t| t.talk = vec![(at(2026, 11, 18, 10, 0), "Я Сам", "Проверьте, пожалуйста")]);
    env.fake.edit(2, |t| t.talk = vec![(hour(1), "Я Сам", "Смотрю"), (hour(2), "Петрова А.", "Не помогло")]);
    let cards = [card(1, Status::Waiting), card(2, Status::Inbox), card(3, Status::InProgress)];
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&cards, &[1, 2]));
    let known = ax.take_report().known;
    assert_eq!(known, in_files(&env, &[1, 2, 3]), "и у той, чью строку заход прочёл сам");
    let today = now().date_naive();
    assert_eq!([1, 2, 3].map(|id| known[&id].silent_days(today)), [Some(8), None, None], "и по этому видно, кто молчит");
    assert_eq!(env.fake.spent(), (4, 3), "карточка и история — для выгрузки, ещё карточка — строка третьей; больше ничего");
    let spent = env.fake.spent();
    env.tail(&mut ax, &env.work(&cards, &[1, 2, 3]));
    assert_eq!(ax.take_report().known, in_files(&env, &[1, 2, 3]), "свежие файлы прочитаны и вторым заходом");
    assert_eq!(env.fake.spent(), spent, "ни карточки, ни истории");
}

#[test]
fn the_report_knows_only_the_tickets_of_its_own_pass() {
    let env = Env::new("k-own", vec![T::new(1), T::new(2)]);
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox), card(2, Status::Inbox)], &[1, 2]));
    assert_eq!(known_ids(&ax.take_report().known), [1, 2]);
    assert_eq!(known_ids(&ax.take_report().known), [] as [i32; 0], "отданный отчёт забыт");
    env.tail(&mut ax, &env.work(&[card(2, Status::Inbox)], &[2]));
    assert_eq!(known_ids(&ax.take_report().known), [2], "первой на доске уже нет");
}

#[test]
fn a_ticket_the_pass_did_not_read_is_not_in_the_report_though_its_file_is_there() {
    let env = Env::new("k-unread", vec![T::new(1), T::new(2), T::new(3)]);
    let cards = [card(1, Status::Inbox), card(2, Status::Inbox), card(3, Status::Inbox)];
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&cards, &[1, 2, 3]));
    assert_eq!(known_ids(&ax.take_report().known), [1, 2, 3], "для сравнения: прочитаны все");
    let mut wrong = Vec::new();
    for code in [404, 403, 500, 503] {
        env.fake.edit(1, |t| t.card_fails = code);
        env.tail(&mut ax, &env.work(&cards, &[2, 3]));
        let known = known_ids(&ax.take_report().known);
        if known != [2, 3] {
            wrong.push(format!("{code}: {known:?}"));
        }
    }
    assert!(wrong.is_empty(), "без первой, остальные — с их строками: {wrong:?}");
}

#[test]
fn a_ticket_without_a_file_is_not_in_the_report_and_one_with_an_old_file_is_told_outdated() {
    // файл старше заявки прочитан, как и для `OPEN.md`: по нему не сказать, кто писал последним, и «молчат» — тоже
    let env = Env::new("k-old", vec![T::new(1), T::new(2)]);
    env.fake.edit(1, |t| t.talk = vec![(at(2026, 11, 18, 10, 0), "Я Сам", "Проверьте, пожалуйста")]);
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox)], &[1]));
    assert_eq!(ax.take_report().known, in_files(&env, &[1]), "для сравнения: файл свежий");
    for id in [1, 2] {
        env.fake.edit(id, |t| (t.changed, t.card_fails) = (t0() + chrono::Duration::hours(3), 503));
    }
    env.tail(&mut ax, &env.work(&[card(1, Status::Inbox), card(2, Status::Inbox)], &[1, 2]));
    let known = ax.take_report().known;
    let old = InBase { outdated: true, ..in_files(&env, &[1]).remove(&1).unwrap() };
    assert_eq!(known, HashMap::from([(1, old)]), "первая — со старым файлом, у второй файла ещё нет");
}

#[test]
fn a_file_too_big_to_read_is_linked_but_not_reported() {
    // ссылка в OPEN.md верна, а сказать по файлу нечего: у доски останется то, что она знала
    let env = Env::new("k-big", vec![T::new(1), T::new(2)]);
    let work = env.work(&[card(1, Status::Inbox), card(2, Status::Inbox)], &[1, 2]);
    let mut ax = env.export();
    env.tail(&mut ax, &work);
    assert_eq!(known_ids(&ax.take_report().known), [1, 2], "для сравнения: оба прочитаны");
    let path = env.kb.join(env.rel(1).unwrap());
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text + &" ".repeat(4 * 1024 * 1024 + 1)).unwrap();
    env.tail(&mut ax, &work);
    assert_eq!(known_ids(&ax.take_report().known), [2]);
    assert!(env.open_md().unwrap_or_default().contains("- [#1 "), "ссылка на файл на месте");
}

#[test]
fn a_stopped_pass_knows_nothing() {
    let stop = Arc::new(AtomicBool::new(false));
    let env = Env::with("k-stop", Fake::raising(vec![T::new(1), T::new(2)], Some((2, stop.clone()))));
    let work = env.work(&[card(1, Status::Inbox), card(2, Status::Inbox)], &[1]);
    let mut ax = env.export();
    // флаг, что поднимает сервер, этот заход не слушает: он доходит до конца
    env.tail(&mut ax, &work);
    assert_eq!(known_ids(&ax.take_report().known), [1, 2], "для сравнения: тот же заход, если не останавливать");
    stop.store(false, SeqCst);
    assert_eq!(ax.open_pass(&env.fake.client(), &work, now(), &stop, &fast()), None, "сервер остановил заход на второй");
    assert_eq!(known_ids(&ax.take_report().known), [] as [i32; 0]);
}

#[test]
fn a_pass_without_the_open_part_knows_nothing() {
    let rig = Rig::new("k-off");
    let mut env = Env::new("k-off", vec![T::new(1)]).in_folder(&rig.kb);
    let work = env.work(&[card(1, Status::Inbox)], &[1]);
    env.settings.knowledge_git_push = true;
    let mut ax = env.export();
    env.tail(&mut ax, &work);
    assert_eq!(known_ids(&ax.take_report().known), [1], "для сравнения: открытые включены");
    env.settings.knowledge_open_tickets = false;
    let mut ax = env.export();
    assert_eq!(env.tail(&mut ax, &work), PUSHED, "идёт одна отправка");
    assert_eq!(known_ids(&ax.take_report().known), [] as [i32; 0]);
}

#[test]
fn a_ticket_whose_attachment_did_not_come_is_not_told_as_written_every_pass() {
    // файл заявки записан без вложения и верным не стал: каждый заход перечитал бы и сказал «обновлена» снова и снова
    let mut ticket = T::new(1);
    ticket.files.push((5, "a.txt", b"hello".to_vec()));
    let mut env = Env::new("r-attach", vec![ticket, T::new(2)]);
    env.settings.knowledge_attachments = ticketboard::export::AttachmentScope::All;
    env.fake.state.lock().unwrap().files_lost = true;
    let cards = [card(1, Status::Inbox), card(2, Status::Inbox)];
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&cards, &[1, 2]));
    let part = open_of(&mut ax);
    assert_eq!(part.written, [named(2, true)]);
    assert!(part.error.contains("не скачалось вложение"), "{}", part.error);
}

#[test]
fn the_report_carries_how_the_push_went() {
    let rig = Rig::new("r-git");
    let env = git_env("r-git", vec![T::new(1)], &rig);
    let work = env.work(&[card(1, Status::Inbox)], &[1]);
    let mut ax = env.export();
    env.tail(&mut ax, &work);
    assert_eq!(ax.take_report().git, Some(GitOutcome::Pushed { commits: 1 }));
    env.tail(&mut ax, &work);
    assert_eq!(ax.take_report().git, Some(GitOutcome::Nothing));
    rig.break_origin();
    fs::write(rig.kb.join("own.md"), "своя\n").unwrap();
    env.tail(&mut ax, &work);
    let Some(GitOutcome::Failed(why)) = ax.take_report().git else { panic!("отправка не вышла") };
    assert!(why.starts_with("git push:"), "{why}");
    // папка базы — вне git: отправки не было, но это и сказано
    let mut env = Env::new("r-git-none", vec![T::new(1)]);
    env.settings.knowledge_git_push = true;
    let mut ax = env.export();
    env.tail(&mut ax, &env.work(&[], &[]));
    assert_eq!(ax.take_report().git, Some(GitOutcome::NotRepo));
}

#[test]
fn the_button_pushes_when_the_switch_is_off_and_asks_no_server() {
    let rig = Rig::new("push");
    let mut env = git_env("push", vec![T::new(1)], &rig);
    env.settings.knowledge_git_push = false;
    env.settings.knowledge_open_tickets = false;
    env.settings.auto_sync_minutes = 0;
    let mut ax = env.export();
    fs::write(rig.kb.join("own.md"), "своя\n").unwrap();
    assert_eq!(ax.push(now()), Some(GitOutcome::Pushed { commits: 1 }));
    assert_eq!(rig.remote_file("kb/own.md"), "своя");
    assert_eq!(
        git(&rig.remote, &["log", "-1", "--format=%s", "main"]),
        "TicketBoard: база знаний 26.11.2026 12:00",
        "сообщение — как у захода"
    );
    assert_eq!(ax.push(now()), Some(GitOutcome::Nothing));
    assert!(env.fake.paths().is_empty(), "Интрасервис не спрошен: {:?}", env.fake.paths());
    assert!(ax.take_report().git.is_none(), "это не заход");
}

#[test]
fn the_button_keeps_the_rules_of_the_pass() {
    // доска только для чтения не пишет ничего и никуда
    let rig = Rig::new("push-ro");
    let env = git_env("push-ro", vec![], &rig);
    fs::write(rig.kb.join("own.md"), "своя\n").unwrap();
    let mut reading = AutoExport::new(&env.settings, &env.data.0, None);
    assert_eq!(reading.push(now()), None);
    assert_eq!(rig.remote_count(), 1);
    // папка базы держит папку программы — отказ, в лог раз; тот же отказ заход в лог уже не повторит
    let data = rig.kb.join("app");
    fs::create_dir_all(&data).unwrap();
    let env = env_at("push-inside", vec![], &data, Some(&rig.kb));
    let mut ax = env.export();
    assert_eq!(ax.push(now()), Some(GitOutcome::Failed(INSIDE.into())));
    assert_eq!(ax.push(now()), Some(GitOutcome::Failed(INSIDE.into())));
    env.tail(&mut ax, &env.work(&[], &[]));
    assert_eq!(env.log().iter().filter(|l| l.starts_with(GIT_LOG)).count(), 1, "{:?}", env.log());
    assert_eq!(rig.remote_count(), 1);
}

#[test]
fn a_push_by_the_button_corrects_only_the_github_part_of_the_tray_line() {
    let sent = GitOutcome::Pushed { commits: 1 };
    let failed = GitOutcome::Failed("нет сети".into());
    let line = |tail: &str| format!("база знаний: 12:00, выгружено 2, открытые свежие, {tail}");
    assert_eq!(autoexport::with_git(&line(NOT_SENT), &sent), line(PUSHED));
    assert_eq!(autoexport::with_git(&line(NOT_SENT), &GitOutcome::Nothing), line(PUSHED), "уже ушло");
    assert_eq!(autoexport::with_git(&line(PUSHED), &failed), line(NOT_SENT));
    assert_eq!(autoexport::with_git(&line(NOT_SENT), &GitOutcome::NotRepo), line(NOT_SENT));
    let silent = "база знаний: 12:00, новых нет";
    assert_eq!(autoexport::with_git(silent, &sent), silent, "о GitHub не говорила — и не скажет");
    assert_eq!(autoexport::with_git("", &sent), "");
    let trouble = format!("{OPEN_FAILED}, {NOT_SENT}");
    assert_eq!(autoexport::with_git(&trouble, &sent), format!("{OPEN_FAILED}, {PUSHED}"), "беда выгрузки остаётся");
}

#[test]
fn the_state_of_the_folder_follows_the_settings_like_the_push() {
    let rig = Rig::new("st");
    let env = git_env("st", vec![], &rig);
    assert!(matches!(autoexport::git_state(&env.settings, &env.data.0), GitState::Repo { .. }), "выбранная подпапка хранилища");
    // папка по умолчанию внутри чужого репозитория — её никто не выбирал
    let data = rig.work.join("app");
    fs::create_dir_all(data.join("knowledge")).unwrap();
    let env = env_at("st-default", vec![], &data, None);
    assert_eq!(autoexport::git_state(&env.settings, &data), GitState::NotRepo);
    let data = rig.kb.join("app");
    fs::create_dir_all(&data).unwrap();
    let env = env_at("st-inside", vec![], &data, Some(&rig.kb));
    assert_eq!(autoexport::git_state(&env.settings, &data), GitState::Refused(INSIDE.into()));
}
