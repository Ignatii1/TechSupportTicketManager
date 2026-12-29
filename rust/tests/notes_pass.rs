//! Заметки карточки в базе знаний (1.13.0, карточка К2; docs/HISTORY.md, проверки 14–16 и 18): ни одна выгрузка раздел «Мои заметки» не
//! теряет и там, где заметок нет, не заводит; заход кладёт заметки карточек в файлы их заявок и последнюю — в `OPEN.md`; что сказано
//! агенту в `SCHEMA.md`. Сервер поддельный (loopback), папки временные. Сами правила раздела — в `notes.rs`, окно — в `notes_app.rs`.

mod common;

use chrono::{NaiveDateTime, TimeZone};
use common::{Reply, serve_paths};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use ticketboard::autoexport::{AutoExport, OpenWork};
use ticketboard::board::{Columns, Priority, Status};
use ticketboard::export::notes::{CardNotes, Noted, sync};
use ticketboard::export::run::{ExportResult, Options, Turn, export_found, export_rows};
use ticketboard::export::{Context, FORMAT_VERSION, escape, mask, table};
use ticketboard::intraservice::query::TaskQuery;
use ticketboard::intraservice::{Client, Date, Found};
use ticketboard::knowledge::{InBase, LastNote, OpenCard, Role, Silent, Word, open_index};
use ticketboard::settings::Settings;

// ---------- сервер ----------

fn at(d: u32, h: u32) -> Date {
    chrono::Local.with_ymd_and_hms(2026, 11, d, h, 0, 0).single().unwrap().fixed_offset()
}

/// «Сейчас» заходов.
fn now() -> Date {
    at(26, 12)
}

#[derive(Clone)]
struct T {
    name: String,
    changed: Date,
    /// Слова заявителя, старые первыми.
    talk: Vec<&'static str>,
    /// Карточка отвечает этим кодом (0 — как обычно).
    fails: u16,
}

#[derive(Default)]
struct World {
    tickets: Mutex<BTreeMap<i32, T>>,
    /// Карточка этой заявки не отвечает, пока номер здесь; пришли ли за ней.
    hold: Mutex<Option<i32>>,
    arrived: AtomicBool,
}

fn found(id: i32, t: &T) -> Found {
    Found {
        id,
        name: t.name.clone(),
        status: "Закрыта".into(),
        creator: Some("Петрова А.".into()),
        executors: Some("Я Сам".into()),
        created: Some(at(10, 9)),
        changed: Some(t.changed),
        ..Found::default()
    }
}

fn number(text: &str) -> i32 {
    text.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

impl World {
    fn task(&self, id: i32, t: &T) -> serde_json::Value {
        json!({"Id": id, "Name": t.name, "StatusId": 30, "StatusName": "Закрыта", "Creator": "Петрова А.", "CreatorId": 9,
            "Executors": "Я Сам", "ExecutorIds": [7], "Created": at(10, 9).to_rfc3339(), "Changed": t.changed.to_rfc3339(),
            "Description": format!("Описание {id}")})
    }

    fn answer(&self, path: &str) -> Reply {
        const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":30,"Name":"Закрыта","IsFinal":true}]"#;
        if path.starts_with("/api/user?") {
            return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
        }
        if path.starts_with("/api/taskstatus") {
            return Reply::json(STATUSES);
        }
        if path.starts_with("/api/task?") {
            let tickets = self.tickets.lock().unwrap();
            let mut rows: Vec<(&i32, &T)> = tickets.iter().collect();
            rows.sort_by_key(|(id, t)| (t.changed, **id));
            let tasks: Vec<_> = rows.into_iter().map(|(id, t)| self.task(*id, t)).collect();
            let statuses: serde_json::Value = serde_json::from_str(STATUSES).unwrap();
            let pages = json!({"Count": tasks.len(), "Page": 1, "PageCount": 1, "HasNextPage": false});
            return Reply::json(&json!({"Tasks": tasks, "Statuses": statuses, "Paginator": pages}).to_string());
        }
        let ticket = |id: i32| self.tickets.lock().unwrap().get(&id).cloned();
        if let Some(id) = path.strip_prefix("/api/task/").map(number) {
            if *self.hold.lock().unwrap() == Some(id) {
                self.arrived.store(true, SeqCst);
                let until = Instant::now() + Duration::from_secs(12);
                while *self.hold.lock().unwrap() == Some(id) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            return match ticket(id) {
                Some(t) if t.fails != 0 => Reply::new(t.fails, "text/plain", ""),
                Some(t) => Reply::json(&json!({"Task": self.task(id, &t)}).to_string()),
                None => Reply::new(404, "text/plain", ""),
            };
        }
        if let Some(rest) = path.strip_prefix("/api/tasklifetime?") {
            let id = rest.split("taskid=").nth(1).map_or(0, number);
            let talk = ticket(id).map_or(Vec::new(), |t| t.talk);
            // сервер отдаёт свежие сверху
            let events: Vec<_> = (talk.iter().enumerate().rev())
                .map(|(n, text)| {
                    json!({"Date": (at(11, 10) + chrono::Duration::days(n as i64)).to_rfc3339(), "Editor": "Петрова А.", "EditorId": 9,
                        "Comments": text, "IsPublic": true})
                })
                .collect();
            let pages = json!({"Count": events.len(), "Page": 1, "PageCount": 1});
            return Reply::json(&json!({"TaskLifetimes": events, "Statuses": [], "Paginator": pages}).to_string());
        }
        Reply::new(404, "text/plain", "")
    }
}

// ---------- стенд ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-notes-pass-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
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

fn long_ago() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

fn fast() -> Options {
    Options { retry_delays: vec![Duration::ZERO; 3], vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() }
}

const MONTH: &str = "2026-11";
const FRESH: &str = "открытые свежие";
const NONE: &str = "открытых нет";
const OPEN_FAILED: &str = "открытые: не удалось — подробности в errors.log";

/// Папка данных, база `kb` в ней, сервер с заявками; настройки: открытые в базу — да, закрытые и отправка — нет.
struct Env {
    world: Arc<World>,
    data: Tmp,
    kb: PathBuf,
    settings: Settings,
}

impl Env {
    fn new(ids: &[i32]) -> Env {
        let world = Arc::new(World::default());
        let ticket = |id: &i32| (*id, T { name: format!("Заявка {id}"), changed: at(25, 10), talk: vec!["Не печатает"], fails: 0 });
        *world.tickets.lock().unwrap() = ids.iter().map(ticket).collect();
        let served = world.clone();
        let (url, _) = serve_paths(move |path| served.answer(path));
        Env::over(world, url)
    }

    /// Тот же сервер, а база и папка данных — свои, пустые.
    fn twin(&self) -> Env {
        Env::over(self.world.clone(), self.settings.base_url.clone())
    }

    fn over(world: Arc<World>, url: String) -> Env {
        let data = Tmp::new();
        let kb = data.0.join("kb");
        let settings = Settings {
            base_url: url,
            login: "me".into(),
            auto_sync_minutes: 5,
            auto_export_closed: false,
            knowledge_open_tickets: true,
            knowledge_git_push: false,
            knowledge_dir: kb.display().to_string(),
            ..Settings::default()
        };
        Env { world, data, kb, settings }
    }

    fn client(&self) -> Client {
        Client::new(&self.settings.base_url, "u", "p", Duration::from_secs(20))
    }

    fn edit(&self, id: i32, change: impl FnOnce(&mut T)) {
        change(self.world.tickets.lock().unwrap().get_mut(&id).unwrap());
    }

    /// В заявке написали.
    fn talk(&self, id: i32) {
        self.edit(id, |t| {
            t.talk.push(NEWS);
            t.changed += chrono::Duration::hours(1);
        });
    }

    fn rows(&self, ids: &[i32]) -> Vec<Found> {
        let tickets = self.world.tickets.lock().unwrap();
        ids.iter().map(|id| found(*id, &tickets[id])).collect()
    }

    fn export_to(&self, dir: &Path, ids: &[i32], options: &Options) -> ExportResult {
        let context = Context { closed: self.settings.closed_names(), ..Context::default() };
        let url = |id: i32| self.settings.ticket_url(id);
        export_rows(&self.client(), &self.rows(ids), dir, &url, &context, &|_| {}, &AtomicBool::new(false), options)
    }

    /// Выбранные заявки — в базу: так пишут и окно поиска, и кнопка «В базу знаний».
    fn export(&self, ids: &[i32]) -> ExportResult {
        self.export_to(&self.kb, ids, &fast())
    }

    /// Файл заявки, каким выгрузка пишет его в пустую папку, — без времени выгрузки.
    fn plain(&self, id: i32) -> String {
        let empty = Tmp::new();
        self.export_to(&empty.0, &[id], &fast());
        let folder = empty.0.join("tickets").join(MONTH);
        timeless(&fs::read_to_string(folder.join(names(&folder, id).remove(0))).unwrap())
    }

    fn folder(&self) -> PathBuf {
        self.kb.join("tickets").join(MONTH)
    }

    /// Единственный файл заявки в её месяце.
    #[track_caller]
    fn path(&self, id: i32) -> PathBuf {
        let mut names = names(&self.folder(), id);
        assert_eq!(names.len(), 1, "файл заявки {id} один: {names:?}");
        self.folder().join(names.remove(0))
    }

    #[track_caller]
    fn text(&self, id: i32) -> String {
        fs::read_to_string(self.path(id)).unwrap()
    }

    /// Положить файл, записанный «давно»: перепишут — видно по времени.
    fn lay(&self, rel: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.kb.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        age(&path);
        path
    }

    /// Вписать в лежащий файл заявки раздел с этими заметками.
    fn write_notes(&self, id: i32, notes: &[(&str, &str)]) {
        let path = self.path(id);
        fs::write(&path, with_notes(&fs::read_to_string(&path).unwrap(), notes)).unwrap();
        age(&path);
    }

    fn work(&self, cards: &[(i32, Status)], notes: &[(i32, &[(&str, &str)])]) -> OpenWork {
        let card = |(id, status): &(i32, Status)| OpenCard {
            id: *id,
            title: format!("Заявка {id}"),
            status: *status,
            priority: Priority::Mid,
            unread: 0,
            hand: None,
        };
        let ids: Vec<i32> = cards.iter().map(|c| c.0).collect();
        OpenWork {
            cards: cards.iter().map(card).collect(),
            rows: self.rows(&ids),
            notes: notes.iter().map(|(id, list)| card_notes(*id, list)).collect(),
        }
    }

    fn auto(&self) -> AutoExport {
        AutoExport::new(&self.settings, &self.data.0, Some(self.data.0.clone()))
    }

    /// Открытая часть захода; хвост строки трея.
    fn open(&self, ax: &mut AutoExport, work: &OpenWork) -> String {
        ax.open_pass(&self.client(), work, now(), &AtomicBool::new(false), &fast()).unwrap_or_else(|| "<None>".into())
    }

    fn open_md(&self) -> String {
        fs::read_to_string(self.kb.join("OPEN.md")).unwrap_or_else(|e| format!("(OPEN.md: {e})"))
    }

    /// Записи `errors.log` без времени.
    fn log(&self) -> Vec<String> {
        let text = fs::read_to_string(self.data.0.join("errors.log")).unwrap_or_default();
        text.split("\n\n").filter(|b| !b.trim().is_empty()).map(|b| b.split_once("] ").map_or(b, |(_, t)| t).to_string()).collect()
    }
}

const NEWS: &str = "Новое слово";

fn age(path: &Path) {
    fs::OpenOptions::new().write(true).open(path).unwrap().set_modified(long_ago()).unwrap();
}

fn rewritten(path: &Path) -> bool {
    fs::metadata(path).unwrap().modified().unwrap() != long_ago()
}

/// Файлы заявки в папке по порядку имён.
fn names(folder: &Path, id: i32) -> Vec<String> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let mut out: Vec<String> = all.filter(|n| n.starts_with(&format!("{id} — "))).collect();
    out.sort();
    out
}

/// Без строки `exported`: минута выгрузки у каждой своя.
fn timeless(text: &str) -> String {
    text.split_inclusive('\n').filter(|l| !l.starts_with("exported: ")).collect()
}

/// Раздел, как он решён; заметки — (минута, текст в файле).
fn section(notes: &[(&str, &str)]) -> String {
    let mut out = String::from(
        "## Мои заметки\n\n_Заметки с карточки TicketBoard: пишутся там, правки здесь пропадут. В Интрасервис не уходят._\n\n",
    );
    notes.iter().for_each(|(when, md)| out.push_str(&format!("### {when}\n\n{md}\n\n")));
    out
}

/// Файл с разделом перед перепиской; заметок нет — как был.
fn with_notes(text: &str, notes: &[(&str, &str)]) -> String {
    let (head, tail) = text.split_at(text.find("\n## Переписка").expect("в файле есть переписка") + 1);
    if notes.is_empty() { text.to_string() } else { format!("{head}{}{tail}", section(notes)) }
}

fn when(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%d.%m.%Y %H:%M").unwrap()
}

fn card_notes(id: i32, notes: &[(&str, &str)]) -> CardNotes {
    CardNotes { id, since: when("28.12.2026 10:00"), notes: notes.iter().map(|(at, text)| Noted::new(when(at), text)).collect() }
}

const OLD: (&str, &str) = ("20.12.2026 08:00", "от прежней карточки");
const A: (&str, &str) = ("28.12.2026 17:40", "позвонить\n\n\\## Переписка\n\\---");
const B: (&str, &str) = ("29.12.2026 09:05", "перезвонила");

/// Где файл не такой: первая строка, что отличается.
fn differs(got: &str, want: &str) -> String {
    let (mut got, mut want, mut line) = (got.split('\n'), want.split('\n'), 1);
    loop {
        match (got.next(), want.next()) {
            (None, None) => return "одинаковы".into(),
            (a, b) if a != b => return format!("строка {line}: {a:?} вместо {b:?}"),
            _ => line += 1,
        }
    }
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

// ---------- 14. выгрузка не теряет раздел — и не заводит его ----------

type Export = (&'static str, fn(&Env));

/// Все, кто пишет файлы заявок. Заметок карточек выгрузка не получает: раздел она берёт только из прежнего файла.
const PATHS: [Export; 4] = [
    ("«В базу знаний» и выбранные в поиске", |e| {
        e.export(&[901, 902]);
    }),
    ("«Выгрузить найденное»", |e| {
        let url = |id: i32| e.settings.ticket_url(id);
        let context = Context { closed: e.settings.closed_names(), ..Context::default() };
        let query = TaskQuery::default();
        export_found(&e.client(), &query, 0, &e.kb, &url, &context, &|_| {}, &AtomicBool::new(false), &fast());
    }),
    ("заход по закрытым", |e| {
        let settings = Settings { auto_export_closed: true, knowledge_open_tickets: false, ..e.settings.clone() };
        let mut ax = AutoExport::new(&settings, &e.data.0, Some(e.data.0.clone()));
        ax.pass(&e.client(), now(), &AtomicBool::new(false), &fast());
    }),
    ("заход по открытым", |e| {
        // у карточки 902 заметок нет; о заметках 901 заходу не сказано — их несёт сама выгрузка
        e.open(&mut e.auto(), &e.work(&[(901, Status::InProgress), (902, Status::Inbox)], &[(902, &[])]));
    }),
];

#[test]
fn no_export_loses_the_section_or_makes_an_empty_one() {
    assert_eq!(FORMAT_VERSION, 8, "формат прежний: ради заметок старые файлы не переписываются");
    let mut wrong = Vec::new();
    for (path, run) in PATHS {
        for renamed in [false, true] {
            let what = format!("{path}, {}", if renamed { "заявку переименовали" } else { "в заявке написали" });
            let env = Env::new(&[901, 902]);
            let mut must = |ok: bool, how: String| {
                if !ok {
                    wrong.push(format!("{what} — {how}"));
                }
            };
            // первая выгрузка: заметок нет ни у кого
            run(&env);
            let first = [901, 902].map(|id| env.text(id));
            must(first.iter().all(|t| !t.contains("Мои заметки")), "раздел без заметок в новом файле".into());
            env.write_notes(901, &[OLD, A, B]);
            for id in [901, 902] {
                env.talk(id);
                if renamed {
                    env.edit(id, |t| t.name = format!("Другое название {id}"));
                }
            }
            run(&env);
            // тот же путь в пустую базу: каким был бы файл без всяких заметок
            let clean = env.twin();
            run(&clean);
            let (noted, plain) = (timeless(&env.text(901)), timeless(&clean.text(901)));
            must(plain.contains(NEWS), "проверка сама: заявка выгружена заново".into());
            let want = with_notes(&plain, &[OLD, A, B]);
            must(noted == want, format!("заметки не перенесены, {}", differs(&noted, &want)));
            must(timeless(&env.text(902)) == timeless(&clean.text(902)), "файл без заметок не такой, как без них".into());
            // ничего не изменилось — ни один не переписан
            let both = [901, 902].map(|id| env.path(id));
            both.iter().for_each(|p| age(p));
            run(&env);
            must(both.iter().all(|p| p.exists() && !rewritten(p)), "неизменный файл переписан".into());
            must(timeless(&env.text(901)) == noted, "неизменный файл другой".into());
        }
    }
    none_of(wrong);
}

#[test]
fn notes_are_carried_over_from_a_former_file_of_any_look() {
    type Lay = fn(&Env, String);
    let rows: [(&str, Lay); 4] = [
        ("git вернул файл с CRLF", |e, text| {
            e.lay("tickets/2026-11/901 — Заявка 901.md", text.replace('\n', "\r\n"));
        }),
        ("формат прежней версии", |e, text| {
            e.lay("tickets/2026-11/901 — Заявка 901.md", text.replace("\nformat: 8\n", "\nformat: 7\n"));
        }),
        ("файл под другим именем", |e, text| {
            e.lay("tickets/2026-11/901 — Как называлась.md", text);
        }),
        ("файл прямо в tickets", |e, text| {
            e.lay("tickets/901 — Заявка 901.md", text);
        }),
    ];
    let mut wrong = Vec::new();
    for (what, lay) in rows {
        let env = Env::new(&[901]);
        env.export(&[901]);
        let text = with_notes(&env.text(901), &[OLD, A]);
        fs::remove_file(env.path(901)).unwrap();
        lay(&env, text);
        env.talk(901);
        let r = env.export(&[901]);
        let (got, want) = (timeless(&env.text(901)), with_notes(&env.plain(901), &[OLD, A]));
        if got != want || (r.updated, r.failed) != (1, 0) {
            wrong.push(format!("{what}: обновлено {}, не выгружено {}, {}", r.updated, r.failed, differs(&got, &want)));
        }
        if env.kb.join("tickets/901 — Заявка 901.md").exists() {
            wrong.push(format!("{what}: прежний файл остался"));
        }
    }
    none_of(wrong);
}

#[test]
fn notes_of_two_files_of_one_ticket_come_together_once_each() {
    // прежний файл не удалился (его держал редактор): в месяце два, часть заметок — в обоих
    let env = Env::new(&[901]);
    env.export(&[901]);
    let text = env.text(901);
    env.write_notes(901, &[OLD, B]);
    env.lay("tickets/2026-11/901 — Как называлась.md", with_notes(&text, &[OLD, A]));
    env.talk(901);
    env.export(&[901]);
    assert_eq!(timeless(&env.text(901)), with_notes(&env.plain(901), &[OLD, A, B]), "по времени, общая — один раз");
}

#[test]
fn a_users_own_file_gives_no_notes_and_stays() {
    let env = Env::new(&[901, 902]);
    let own = format!("# Мысли\n\n{}## Переписка\n", section(&[A]));
    let path = env.lay("tickets/2026-11/901 — мои мысли.md", &own);
    env.export(&[901, 902]);
    env.write_notes(902, &[A]);
    env.talk(901);
    env.talk(902);
    env.export(&[901, 902]);
    assert_eq!((fs::read_to_string(&path).unwrap(), rewritten(&path)), (own, false), "файл человека не тронут");
    let ours = fs::read_to_string(env.folder().join("901 — Заявка 901.md")).unwrap();
    assert!(ours.contains(NEWS) && !ours.contains("Мои заметки"), "чужой раздел в файл заявки не попал:\n{ours}");
    // рядом — заявка со своим разделом: переносится он, а не «никакой»
    assert_eq!(timeless(&env.text(902)), with_notes(&env.plain(902), &[A]));
}

#[test]
fn notes_survive_a_former_file_that_is_hard_to_read() {
    // выгрузка может их перенести или отказаться писать — потерять не может
    let mut wrong = Vec::new();
    for what in ["не UTF-8", "больше четырёх мегабайт"] {
        let env = Env::new(&[901]);
        env.export(&[901]);
        let text = with_notes(&env.text(901), &[OLD, A]);
        let bytes = match what {
            "не UTF-8" => [text.as_bytes(), b"\n\xCF\xF0\xE8\xE2\xE5\xF2\n"].concat(),
            _ => text.replace("Описание 901", &"Очень длинное описание. ".repeat(110_000)).into_bytes(),
        };
        let path = env.path(901);
        fs::write(&path, bytes).unwrap();
        env.talk(901);
        env.export(&[901]);
        let left = String::from_utf8_lossy(&fs::read(env.path(901)).unwrap()).into_owned();
        if !left.contains(&section(&[OLD, A])) {
            wrong.push(format!("{what}: заметок нет"));
        }
    }
    none_of(wrong);
}

/// Файл, что не открывается: на Linux — без прав (от root их мало — проверка запускает себя же от `nobody`, как в `ask.rs`), на Windows
/// его держит другая программа, а подменить даёт.
#[cfg(unix)]
struct Shut(PathBuf);

#[cfg(unix)]
impl Shut {
    fn new(path: &Path) -> Shut {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(fs::read(path).is_err(), "проверка сама: файл закрыт");
        Shut(path.into())
    }
    fn open(self) {
        use std::os::unix::fs::PermissionsExt;
        // выгрузка могла его заменить — тогда права уже обычные
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o644));
    }
}

#[cfg(windows)]
struct Shut(fs::File);

#[cfg(windows)]
impl Shut {
    fn new(path: &Path) -> Shut {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_DELETE: u32 = 4;
        let held = fs::File::options().read(true).share_mode(SHARE_DELETE).open(path).unwrap();
        assert!(fs::read(path).is_err(), "проверка сама: файл закрыт");
        Shut(held)
    }
    fn open(self) {
        drop(self.0);
    }
}

/// true — проверка уже прошла в процессе `nobody`: root читает всё, и закрыть от него файл нельзя.
#[cfg(unix)]
fn ran_as_nobody(test: &str) -> bool {
    let id = std::process::Command::new("id").arg("-u").output().expect("id -u");
    if String::from_utf8_lossy(&id.stdout).trim() != "0" {
        return false;
    }
    let out = std::process::Command::new("setpriv")
        .args(["--reuid=65534", "--regid=65534", "--clear-groups"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .output()
        .expect("setpriv (util-linux) нужен, чтобы под root'ом закрыть файл от чтения");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "от nobody:\n{said}");
    true
}

#[cfg(windows)]
fn ran_as_nobody(_test: &str) -> bool {
    false
}

#[test]
fn a_former_file_that_cannot_be_read_is_not_replaced() {
    if ran_as_nobody("a_former_file_that_cannot_be_read_is_not_replaced") {
        return;
    }
    let env = Env::new(&[901, 902]);
    env.export(&[901, 902]);
    env.write_notes(901, &[OLD, A]);
    let before = env.text(901);
    env.talk(901);
    env.talk(902);
    let held = Shut::new(&env.path(901));
    let r = env.export(&[901, 902]);
    held.open();
    assert_eq!(env.text(901), before, "прежний файл с заметками на месте");
    assert_eq!((r.updated, r.failed), (1, 1), "не выгружена одна, соседняя обновлена");
    assert!(r.not_written.contains(&901) && r.errors.contains_key(&901), "и названа: {:?}", r.errors);
    env.export(&[901, 902]);
    assert_eq!(timeless(&env.text(901)), with_notes(&env.plain(901), &[OLD, A]), "отпустили — выгружена вместе с заметками");
}

// ---------- 15. две записи разом ----------

/// Отпускает карточку, что держит сервер, чем бы проверка ни кончилась.
struct Release<'a>(&'a World);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        *self.0.hold.lock().unwrap() = None;
    }
}

/// Дать неверному время ошибиться: условие наступило или прошло 150 мс. Верному всё равно, сколько ждали.
fn tempt(done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_millis(150);
    while !done() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn notes_wait_for_another_export_and_go_into_the_file_it_has_written() {
    let env = Env::new(&[901, 902]);
    env.export(&[901, 902]);
    let other = env.path(902);
    age(&other);
    env.talk(901);
    let turn = Turn::private();
    let cards = [card_notes(902, &[B]), card_notes(901, &[B])];
    let (mut cut, mut known) = (HashMap::new(), HashMap::new());
    let options = Options { turn: turn.clone(), ..fast() };
    let (stop, go) = (AtomicBool::new(false), AtomicBool::new(false));
    std::thread::scope(|s| {
        *env.world.hold.lock().unwrap() = Some(901);
        let release = Release(&env.world);
        // выгрузка 901 взяла очередь и ждёт сервер
        let theirs = s.spawn(|| env.export_to(&env.kb, &[901], &options));
        let until = Instant::now() + Duration::from_secs(10);
        while !env.world.arrived.load(SeqCst) {
            assert!(Instant::now() < until, "проверка сама: выгрузка не дошла до карточки");
            std::thread::sleep(Duration::from_millis(2));
        }
        // остановили, пока ждали очереди
        let mine = s.spawn(|| sync(&env.kb, &cards, &mut cut, &turn, &stop));
        tempt(|| rewritten(&other));
        stop.store(true, SeqCst);
        assert_eq!(mine.join().unwrap(), (0, None), "остановлен в очереди — ничего не записал");
        assert!(!rewritten(&other), "и файлов не трогал");
        // дождались
        let mine = s.spawn(|| sync(&env.kb, &cards, &mut known, &turn, &go));
        tempt(|| rewritten(&other));
        let early = rewritten(&other);
        drop(release);
        assert_eq!(theirs.join().unwrap().updated, 1);
        assert_eq!(mine.join().unwrap(), (2, None), "дождался и записал обе");
        assert!(!early, "пока пишет другая выгрузка, заметки ждут");
    });
    assert_eq!(timeless(&env.text(901)), with_notes(&env.plain(901), &[B]), "и новое слово, и заметка");
    assert!(env.text(901).contains(NEWS));
    assert!(!turn.busy(), "очередь отдана");
    assert!(cut.is_empty() && known.len() == 2, "сверены только записанные");
}

// ---------- 15. заход ----------

/// Строки `OPEN.md` о заметках.
fn note_lines(open_md: &str) -> Vec<&str> {
    open_md.lines().filter(|l| l.starts_with("  - заметка ")).collect()
}

#[test]
fn a_pass_puts_the_notes_into_the_files_and_the_last_one_into_open_md_at_once() {
    let env = Env::new(&[901, 902]);
    let mut ax = env.auto();
    let cards = [(901, Status::InProgress), (902, Status::Inbox)];
    let first = ("28.12.2026 17:40", "позвонить");
    assert_eq!(env.open(&mut ax, &env.work(&cards, &[(901, &[first, B]), (902, &[])])), "открытых обновлено 2");
    // образец — такой же заход в пустую базу, где заметок нет ни у кого
    let clean = env.twin();
    clean.open(&mut clean.auto(), &clean.work(&cards, &[(901, &[]), (902, &[])]));
    let plain = [901, 902].map(|id| timeless(&clean.text(id)));
    assert!(plain.iter().all(|t| !t.contains("Мои заметки")), "заметок нет — нет и раздела");
    assert_eq!(timeless(&env.text(901)), with_notes(&plain[0], &[first, B]), "файл новый, а заметки уже в нём");
    assert_eq!(timeless(&env.text(902)), plain[1], "у карточки без заметок раздела нет");
    assert_eq!(note_lines(&env.open_md()), ["  - заметка 29.12.2026 09:05: «перезвонила»"], "последняя — и в OPEN.md того же захода");

    let files = [env.path(901), env.path(902), env.kb.join("OPEN.md")];
    files.iter().for_each(|p| age(p));
    assert_eq!(env.open(&mut ax, &env.work(&cards, &[(901, &[first, B]), (902, &[])])), FRESH);
    assert!(files.iter().all(|p| !rewritten(p)), "ничего не изменилось — ничего не переписано");

    env.open(&mut ax, &env.work(&cards, &[(901, &[first]), (902, &[])]));
    assert_eq!(timeless(&env.text(901)), with_notes(&plain[0], &[first]), "удалили одну");
    assert_eq!(note_lines(&env.open_md()), ["  - заметка 28.12.2026 17:40: «позвонить»"]);
    env.open(&mut ax, &env.work(&cards, &[(901, &[]), (902, &[])]));
    assert_eq!(timeless(&env.text(901)), plain[0], "удалили последнюю — файл как до заметок");
    assert_eq!(note_lines(&env.open_md()), [""; 0]);
    assert!(!rewritten(&files[1]), "файл без заметок за всё это не тронут");
}

#[test]
fn a_changed_ticket_and_a_new_note_meet_in_one_file() {
    let env = Env::new(&[901]);
    let mut ax = env.auto();
    let cards = [(901, Status::InProgress)];
    env.open(&mut ax, &env.work(&cards, &[(901, &[("28.12.2026 17:40", "позвонить")])]));
    env.talk(901);
    env.edit(901, |t| t.name = "Другое название".into());
    env.open(&mut ax, &env.work(&cards, &[(901, &[("28.12.2026 17:40", "позвонить"), B])]));
    let text = env.text(901);
    assert!(text.contains(NEWS), "новое слово:\n{text}");
    assert!(text.contains(&section(&[("28.12.2026 17:40", "позвонить"), B])), "и обе заметки:\n{text}");
}

#[test]
fn notes_of_done_cards_reach_their_files_even_when_nothing_is_open() {
    let env = Env::new(&[905]);
    env.export(&[905]);
    let plain = env.text(905);
    assert_eq!(env.open(&mut env.auto(), &env.work(&[], &[(905, &[B])])), NONE);
    assert_eq!(env.text(905), with_notes(&plain, &[B]), "карточка в «Готово»: заметка в файле заявки");
    assert!(!env.open_md().contains("#905"), "а в OPEN.md её нет: он об открытых");
}

#[test]
fn the_pass_remembers_what_it_has_checked_until_the_settings_change() {
    let env = Env::new(&[901]);
    let work = env.work(&[(901, Status::InProgress)], &[(901, &[B])]);
    let mut ax = env.auto();
    env.open(&mut ax, &work);
    let noted = env.text(901);
    assert!(noted.contains(&section(&[B])), "проверка сама: заметка в файле:\n{noted}");
    let path = env.path(901);
    let plain = noted.replace(&section(&[B]), "");
    fs::write(&path, &plain).unwrap();
    age(&path);
    env.open(&mut ax, &work);
    assert!(!rewritten(&path), "те же заметки в этот запуск уже сверены");
    env.open(&mut env.auto(), &work); // настройки применили — состояние захода новое
    assert_eq!(env.text(901), noted, "сверено заново");
}

/// Файл пропал (git, антивирус, рука) и выгружен заново: «уже сверено» — о прежнем файле, а в новом заметок ещё нет.
#[test]
fn a_file_written_anew_gets_its_notes_in_the_same_pass() {
    let env = Env::new(&[901]);
    let work = env.work(&[(901, Status::InProgress)], &[(901, &[B])]);
    let mut ax = env.auto();
    env.open(&mut ax, &work);
    let path = env.path(901);
    assert!(env.text(901).contains(&section(&[B])), "проверка сама: заметка в файле");
    fs::remove_file(&path).unwrap();
    env.open(&mut ax, &work);
    assert!(env.text(901).contains(&section(&[B])), "заметка вернулась вместе с файлом:\n{}", env.text(901));
}

#[test]
fn a_note_that_cannot_be_written_is_an_error_of_the_open_part_said_once() {
    let env = Env::new(&[901]);
    // имя у самого предела: временный файл рядом уже не создать — ни на Linux, ни на Windows
    let long = format!("tickets/2026-10/905 — {}.md", "a".repeat(241));
    env.export(&[901]);
    let file = env.text(901).replace("901", "905");
    env.lay(&long, &file);
    let mut ax = env.auto();
    let work = env.work(&[(901, Status::InProgress)], &[(905, &[B]), (901, &[B])]);
    assert_eq!(env.open(&mut ax, &work), OPEN_FAILED);
    let report = ax.take_report();
    assert!(report.open.is_some_and(|p| !p.error.is_empty()), "ошибка — и в отчёте окну");
    assert_eq!(note_lines(&env.open_md()), ["  - заметка 29.12.2026 09:05: «перезвонила»"], "остальное сделано");
    assert!(env.text(901).contains(&section(&[B])));
    assert_eq!(fs::read_to_string(env.kb.join(&long)).unwrap(), file, "не записанный файл прежний");
    let log = env.log();
    assert!(log.len() == 1 && log[0].starts_with("Открытые заявки: "), "в журнале — раз: {log:?}");
    assert_eq!(env.open(&mut ax, &work), OPEN_FAILED, "не вышло снова");
    assert_eq!(env.log(), log, "та же ошибка в журнал второй раз не идёт");
    fs::rename(env.kb.join(&long), env.kb.join("tickets/2026-10/905 — Короче.md")).unwrap();
    assert_eq!(env.open(&mut ax, &work), FRESH, "мешать перестало");
    assert_eq!(fs::read_to_string(env.kb.join("tickets/2026-10/905 — Короче.md")).unwrap(), with_notes(&file, &[B]));
}

#[test]
fn a_ticket_the_server_does_not_give_does_not_hold_the_notes() {
    let env = Env::new(&[901, 902]);
    env.export(&[901, 902]);
    env.edit(901, |t| t.fails = 500);
    let mut work = env.work(&[(901, Status::InProgress), (902, Status::InProgress)], &[(901, &[B]), (902, &[B])]);
    // строк нет: карточки читает сам заход, и на первой сервер сломался — ни одной строки для выгрузки
    work.rows.clear();
    assert_eq!(env.open(&mut env.auto(), &work), OPEN_FAILED);
    assert!([901, 902].iter().all(|id| env.text(*id).contains(&section(&[B]))), "файлы лежат — заметки в них");
    let log = env.log();
    assert!(log.len() == 1 && log[0].contains("500"), "а в журнале — сбой сервера: {log:?}");
}

#[test]
fn without_open_tickets_in_the_base_notes_are_not_written() {
    let env = Env::new(&[901]);
    env.export(&[901]);
    let plain = env.text(901);
    let work = env.work(&[(901, Status::InProgress)], &[(901, &[B])]);
    // выключены открытые, а заход идёт: ради закрытых и отправки
    let settings = Settings { knowledge_open_tickets: false, auto_export_closed: true, knowledge_git_push: true, ..env.settings.clone() };
    let mut off = AutoExport::new(&settings, &env.data.0, Some(env.data.0.clone()));
    off.pass(&env.client(), now(), &AtomicBool::new(false), &fast());
    env.open(&mut off, &work);
    assert!(!env.text(901).contains("Мои заметки"), "открытые выключены");
    env.open(&mut env.auto(), &work);
    assert_eq!(env.text(901), with_notes(&plain, &[B]), "включены");
}

// ---------- 16. OPEN.md ----------

#[test]
fn the_last_note_is_read_from_the_file_as_one_line_of_plain_words() {
    let env = Env::new(&[901]);
    env.export(&[901]);
    let plain = env.text(901);
    let read = |text: &str| {
        env.lay("tickets/2026-11/901 — Заявка 901.md", text);
        InBase::read(&env.kb, 901, "tickets/2026-11/901 — Заявка 901.md".into(), "Я Сам", &env.settings.closed_names()).note
    };
    let twenty = format!("{}…", ["слово"; 20].join(" "));
    let long = "слово ".repeat(40);
    let mut wrong = Vec::new();
    for (text, words) in [
        ("позвонить Ивановой", "позвонить Ивановой"),
        ("раз\n\n  два\tтри", "раз два три"),
        ("#срочно: <b>и</b> %% $= x", "#срочно: <b>и</b> %% $= x"),
        ("---\n## Переписка\n### 01.12.2026 10:00 — Иванов", "--- ## Переписка ### 01.12.2026 10:00 — Иванов"),
        ("пароль: Qwerty12345", "пароль: [скрыт]"),
        // через пустую строку пароль в файле не распознан, а в одной строке — уже да
        ("Пароль:\n\nQwerty12345", "Пароль: [скрыт]"),
        (long.as_str(), twenty.as_str()),
    ] {
        let md = escape(&mask(text.trim()));
        let got = read(&with_notes(&plain, &[OLD, ("28.12.2026 17:40", &md)]));
        if got != Some(LastNote { when: "28.12.2026 17:40".into(), words: words.into() }) {
            wrong.push(format!("{text:?}: {got:?}"));
        }
    }
    none_of(wrong);
    assert_eq!(read(&plain), None, "раздела нет");
    assert_eq!(read(&with_notes(&plain, &[B]).replace("source: intraservice", "source: jira")), None, "файл не наш");
}

#[test]
fn open_md_shows_the_note_last_under_its_ticket_and_nowhere_else() {
    let card = |id, status| OpenCard { id, title: format!("Заявка {id}"), status, priority: Priority::Mid, unread: 0, hand: None };
    let cards = [
        card(901, Status::Inbox),
        card(902, Status::Inbox),
        card(903, Status::InProgress),
        card(904, Status::Waiting),
        card(905, Status::Waiting),
    ];
    let said = |role| {
        Word::Said(ticketboard::knowledge::Last {
            role,
            author: "Петрова А.".into(),
            when: "20.12.2026 10:00".into(),
            since: Some(when("20.12.2026 10:00")),
            words: "Когда?".into(),
        })
    };
    let note = |at: &str, words: &str| Some(LastNote { when: at.into(), words: words.into() });
    let of = |noted: bool| {
        move |id: i32| {
            let (word, note) = match id {
                901 => (said(Role::Requester), note("28.12.2026 17:40", "позвонить [Ивановой] <срочно> \\ #касса")),
                902 => (said(Role::Requester), None),
                903 => (Word::Unknown, note("02.01.2027 09:05", "ждём счёт")),
                904 => (said(Role::Me), note("29.12.2026 09:05", "напомнить")),
                _ => return None,
            };
            Some(InBase { file: format!("tickets/{id}.md"), live: true, word, note: note.filter(|_| noted), ..InBase::default() })
        }
    };
    let silent = Silent { after: 5, today: when("29.12.2026 00:00").date() };
    let text = open_index(&cards, &Columns::default(), &of(true), silent);
    let lines: Vec<&str> = text.lines().collect();
    let under = |id: i32| -> Vec<&str> {
        let at = lines.iter().position(|l| l.starts_with(&format!("- [#{id} "))).unwrap_or_else(|| panic!("нет #{id}:\n{text}"));
        lines[at + 1..].iter().take_while(|l| l.starts_with("  - ")).copied().collect()
    };
    assert_eq!(
        under(901),
        [
            "  - ход за нами: заявитель Петрова А., 20.12.2026 10:00: «Когда?»",
            "  - заметка 28.12.2026 17:40: «позвонить \\[Ивановой\\] \\<срочно> \\\\ \\#касса»"
        ],
        "после последнего слова, разметка безвредна"
    );
    assert_eq!(under(902).len(), 1, "заметок нет — нет и строки");
    assert_eq!(under(903), ["  - заметка 02.01.2027 09:05: «ждём счёт»"], "и там, где о последнем слове сказать нечего");
    assert_eq!(under(904).last(), Some(&"  - заметка 29.12.2026 09:05: «напомнить»"));
    // заметка — часть заявки: больше нигде в списке её нет
    let without: Vec<&str> = lines.iter().filter(|l| !l.starts_with("  - заметка ")).copied().collect();
    let bare = open_index(&cards, &Columns::default(), &of(false), silent);
    assert_eq!(without, bare.lines().collect::<Vec<_>>(), "остальное — как без заметок");
    let sentence = "Заметка — слова владельца базы: из карточки TicketBoard, целиком — в файле заявки.";
    let head = bare.split("\n## ").next().unwrap();
    assert!(head.contains(sentence), "что такое заметка, сказано вверху:\n{head}");
}

// ---------- 18. SCHEMA.md ----------

#[test]
fn schema_says_that_the_notes_are_a_part_of_the_ticket() {
    let schema = table::schema();
    // своей строкой: ту, что о файле заявки, сверяют с C# (`export_table`)
    let line = schema.lines().find(|l| l.starts_with("- Раздел «Мои заметки» в файле заявки ")).unwrap_or("");
    let words = "(есть, только если они написаны) — слова владельца базы к этой заявке: читайте их вместе с перепиской";
    assert!(line.contains(words), "строка о заметках: «{line}»");
}

#[test]
fn schema_says_how_an_answer_names_whose_turn_it_is() {
    let schema = table::schema();
    let line = schema.lines().find(|l| l.starts_with("- `answers/<номер>.md` — ")).unwrap_or("");
    let missing: Vec<&str> =
        ["**Ход:**", "(ДД.ММ.ГГГГ)", "«мы»", "на карточке", "`OPEN.md`"].into_iter().filter(|part| !line.contains(part)).collect();
    assert!(missing.is_empty(), "в строке о разборах нет {missing:?}: «{line}»");
}
