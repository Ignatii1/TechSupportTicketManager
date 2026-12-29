//! Снимки базы на каждом заходе автовыгрузки (1.12.0, карточка O3, правила 11–12): после открытых заявок, `OPEN.md` и отправки
//! в GitHub заход читает порцию картинок (`texts_queue::run`), строка трея и errors.log об этом молчат, а итог — в `Report.texts`.
//! Что именно читает очередь — `tests/texts_queue.rs`. Сервер поддельный, git настоящий, распознавание отвечает содержимым файла.

mod common;

use chrono::TimeZone;
use common::{Reply, serve_paths};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticketboard::autoexport::{AutoExport, OpenWork, Report};
use ticketboard::board::{Priority, Status};
use ticketboard::export::AttachmentScope;
use ticketboard::export::run::{Options, Turn};
use ticketboard::export::texts::{Owner, Shot, file_of, format};
use ticketboard::export::texts_queue::{Budget, Outcome};
use ticketboard::intraservice::{Client, Date};
use ticketboard::knowledge::{OPEN_FILE, OpenCard};
use ticketboard::ocr::{Failure, Reader};
use ticketboard::settings::Settings;

// ---------- стенд ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-autotexts-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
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

fn now() -> Date {
    chrono::Local.with_ymd_and_hms(2026, 12, 21, 12, 0, 0).single().unwrap().fixed_offset()
}

/// Месяц заявок доски (их создали тогда) и месяц закрытой заявки, что уже лежит в базе.
const BOARD_MONTH: &str = "2026-11";
const CLOSED_MONTH: &str = "2026-12";
/// Закрытая заявка со снимками в базе; на доске её нет.
const CLOSED: i32 = 900;

/// Ответы сервера: у открытой заявки N одно вложение №N0 «экран.png» с текстом «Снимок N0». `down` — карточки не отдаются (503).
fn answer(path: &str, down: bool) -> Reply {
    let number = |rest: &str| rest.split('?').next().and_then(|n| n.parse::<i32>().ok()).unwrap_or(0);
    if path.starts_with("/api/user?") {
        return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
    }
    if let Some(rest) = path.strip_prefix("/api/taskfile/") {
        return Reply::new(200, "application/octet-stream", format!("Снимок {}", number(rest)));
    }
    if path.starts_with("/api/tasklifetime?") {
        return Reply::json(r#"{"TaskLifetimes":[],"Statuses":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#);
    }
    match path.strip_prefix("/api/task/").map(number) {
        Some(_) if down => Reply::new(503, "application/json", ""),
        Some(id) => Reply::json(
            &serde_json::json!({"Task": {
                "Id": id, "Name": format!("Заявка {id}"), "StatusName": "В работе", "StatusId": 32, "Creator": "Петрова А.",
                "Created": "2026-11-10T09:00:00", "Changed": "2026-11-25T10:00:00", "Executors": "Я Сам",
                "FileIds": format!("{id}0"), "FileNames": "экран.png",
            }})
            .to_string(),
        ),
        None => Reply::new(404, "application/json", r#"{"Message":"not found"}"#),
    }
}

/// Папка данных с базой `kb`, в базе — закрытая заявка с двумя снимками; сервер; настройки: открытые заявки в базу — да,
/// закрытые и отправка — нет, тексты снимков — как по умолчанию.
struct Env {
    data: Tmp,
    kb: PathBuf,
    settings: Settings,
}

impl Env {
    fn new() -> Env {
        Env::served(|path| answer(path, false))
    }

    fn served(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Env {
        let (url, _) = serve_paths(answer);
        let data = Tmp::new();
        let kb = data.0.join("kb");
        let settings = Settings {
            base_url: url,
            login: "me".into(),
            auto_sync_minutes: 5,
            auto_export_closed: false,
            knowledge_open_tickets: true,
            knowledge_git_push: false,
            knowledge_attachments: AttachmentScope::All,
            knowledge_dir: kb.display().to_string(),
            ..Settings::default()
        };
        let env = Env { data, kb, settings };
        env.closed_pictures();
        env
    }

    fn closed_pictures(&self) {
        for name in ["1 — первый.png", "2 — второй.png"] {
            let path = self.kb.join(picture(CLOSED_MONTH, CLOSED, name));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("Экран «{name}»")).unwrap();
        }
    }

    fn export(&self) -> AutoExport {
        AutoExport::new(&self.settings, &self.data.0, Some(self.data.0.clone()))
    }

    /// Заход: хвост строки трея и отчёт.
    fn pass(&self, ax: &mut AutoExport, board: &[i32], eyes: &Eyes) -> (Option<String>, Report) {
        self.pass_until(ax, board, eyes, &AtomicBool::new(false))
    }

    fn pass_until(&self, ax: &mut AutoExport, board: &[i32], eyes: &Eyes, stop: &AtomicBool) -> (Option<String>, Report) {
        let card = |id: &i32| OpenCard {
            id: *id,
            title: format!("Заявка {id}"),
            status: Status::InProgress,
            priority: Priority::Mid,
            unread: 0,
            hand: None,
        };
        let work = OpenWork { cards: board.iter().map(card).collect(), rows: vec![], ..OpenWork::default() };
        let client = Client::new(&self.settings.base_url, "u", "p", Duration::from_secs(10));
        let options = Options {
            retry_delays: vec![Duration::ZERO; 3],
            vanish_wait: Duration::ZERO,
            turn: Turn::private(),
            reader: eyes.reader.clone(),
            texts: eyes.budget,
            ..Options::default()
        };
        let line = ax.open_pass(&client, &work, now(), stop, &options);
        (line, ax.take_report())
    }

    fn log(&self) -> String {
        fs::read_to_string(self.data.0.join("errors.log")).unwrap_or_default()
    }

    fn texts(&self, month: &str, id: i32) -> Option<String> {
        fs::read_to_string(self.kb.join(file_of(&Owner { id, month: month.into() }))).ok()
    }
}

fn picture(month: &str, ticket: i32, name: &str) -> String {
    format!("files/{month}/{ticket}/{name}")
}

/// Файл текстов: на каждой картинке написано это.
fn file(month: &str, id: i32, pictures: &[(&str, &str)]) -> Option<String> {
    let shot = |(name, text): &(&str, &str)| Shot {
        file: name.split(' ').next().unwrap().parse().unwrap(),
        name: name.to_string(),
        size: text.len() as u64,
        lines: Ok(vec![text.to_string()]),
    };
    Some(format(&Owner { id, month: month.into() }, &pictures.iter().map(shot).collect::<Vec<_>>()))
}

fn went(total: usize, done: usize, read: usize) -> Outcome {
    Outcome { total, done, read, ..Outcome::default() }
}

/// Распознавание стенда: отвечает содержимым файла и помнит, что просили.
struct Eyes {
    asked: Arc<Mutex<Vec<String>>>,
    reader: Reader,
    budget: Budget,
}

impl Eyes {
    fn new(env: &Env) -> Eyes {
        Eyes::with(env, || Ok(()))
    }

    /// `before` — что случается перед каждым чтением; ошибка — распознавание сломалось.
    fn with(env: &Env, before: impl Fn() -> Result<(), String> + Send + Sync + 'static) -> Eyes {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (seen, root) = (asked.clone(), env.kb.clone());
        let read = move |path: &Path| {
            seen.lock().unwrap().push(path.strip_prefix(&root).unwrap_or(path).to_string_lossy().replace('\\', "/"));
            before().map_err(Failure::Reader)?;
            let text = fs::read_to_string(path).map_err(|e| Failure::Picture(e.to_string()))?;
            Ok(text.lines().map(String::from).collect())
        };
        let budget = Budget { pictures: 1000, time: Duration::from_secs(3600) };
        Eyes { asked, reader: Reader { ready: Arc::new(|| Ok(())), read: Arc::new(read) }, budget }
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

const UPDATED: &str = "открытых обновлено 2";
const PUSHED: &str = "в GitHub ✓";

// ---------- что читает заход ----------

#[test]
fn a_pass_reads_the_pictures_of_the_board_first_and_then_of_the_base() {
    let env = Env::new();
    let eyes = Eyes::new(&env);
    let mut ax = env.export();
    let (line, report) = env.pass(&mut ax, &[4, 6], &eyes);
    assert_eq!(line.as_deref(), Some(UPDATED));
    assert_eq!(report.texts, Some(went(4, 4, 4)));
    let order = [
        picture(BOARD_MONTH, 4, "40 — экран.png"),
        picture(BOARD_MONTH, 6, "60 — экран.png"),
        picture(CLOSED_MONTH, CLOSED, "1 — первый.png"),
        picture(CLOSED_MONTH, CLOSED, "2 — второй.png"),
    ];
    assert_eq!(eyes.asked(), order, "вложения, что скачал этот же заход, — первыми, по порядку доски");
    assert_eq!(env.texts(BOARD_MONTH, 4), file(BOARD_MONTH, 4, &[("40 — экран.png", "Снимок 40")]));
    // второй заход: ничего нового
    let (_, report) = env.pass(&mut ax, &[4, 6], &eyes);
    assert_eq!(report.texts, Some(went(4, 4, 0)));
    assert_eq!(eyes.asked(), Vec::<String>::new());
}

#[test]
fn a_pass_takes_no_more_than_its_portion() {
    let env = Env::new();
    let mut eyes = Eyes::new(&env);
    eyes.budget.pictures = 1;
    let mut ax = env.export();
    assert_eq!(env.pass(&mut ax, &[], &eyes).1.texts, Some(went(2, 1, 1)));
    assert_eq!(env.pass(&mut ax, &[], &eyes).1.texts, Some(went(2, 2, 1)), "остальное — следующий");
    assert_eq!(eyes.asked().len(), 2);
}

#[test]
fn with_the_switch_off_nothing_is_read_or_written() {
    let mut env = Env::new();
    let eyes = Eyes::new(&env);
    env.settings.knowledge_image_text = false;
    let (line, report) = env.pass(&mut env.export(), &[4, 6], &eyes);
    assert_eq!((line.as_deref(), report.texts), (Some(UPDATED), None));
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert!(!env.kb.join("texts").exists());
    // включили — та же база читается
    env.settings.knowledge_image_text = true;
    let (_, report) = env.pass(&mut env.export(), &[4, 6], &eyes);
    assert_eq!(report.texts, Some(went(4, 4, 4)));
}

/// Открытые в базу и отправка выключены, автовыгрузка закрытых включена: заход идёт — снимки читаются, а сказать трею нечего.
#[test]
fn pictures_are_read_when_only_the_closed_tickets_are_exported() {
    let mut env = Env::new();
    env.settings.knowledge_open_tickets = false;
    env.settings.auto_export_closed = true;
    let eyes = Eyes::new(&env);
    let (line, report) = env.pass(&mut env.export(), &[4, 6], &eyes);
    assert_eq!(line, None);
    assert_eq!(report.texts, Some(went(2, 2, 2)));
    assert_eq!(env.log(), "");
}

/// Доска только для чтения: программа не пишет ничего и нигде.
#[test]
fn a_read_only_board_reads_no_pictures() {
    let mut env = Env::new();
    env.settings.auto_export_closed = true;
    let eyes = Eyes::new(&env);
    let mut ax = AutoExport::new(&env.settings, &env.data.0, None);
    let (line, report) = env.pass(&mut ax, &[], &eyes);
    assert_eq!((line, report.texts), (None, None));
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert!(!env.kb.join("texts").exists());
    // для сравнения: та же база у доски, что пишется
    assert_eq!(env.pass(&mut env.export(), &[], &eyes).1.texts, Some(went(2, 2, 2)));
}

#[test]
fn a_server_that_is_down_does_not_keep_the_pictures_waiting() {
    let env = Env::served(|path| answer(path, true));
    let eyes = Eyes::new(&env);
    let (line, report) = env.pass(&mut env.export(), &[4], &eyes);
    assert_eq!(line.as_deref(), Some("открытые: не удалось — подробности в errors.log"));
    assert_eq!(report.texts, Some(went(2, 2, 2)), "картинки уже на диске — сервер им не нужен");
}

// ---------- трей и лог ----------

/// Итог чтения — в отчёте, а строка трея и errors.log — как без снимков.
fn only_the_report_tells(eyes: impl Fn(&Env) -> Eyes, want: Outcome) {
    let env = Env::new();
    let (line, report) = env.pass(&mut env.export(), &[4, 6], &eyes(&env));
    assert_eq!(report.texts, Some(want));
    assert_eq!(line.as_deref(), Some(UPDATED), "строка трея");
    assert_eq!(env.log(), "", "errors.log");
}

#[test]
fn the_tray_line_and_the_log_do_not_tell_how_many_pictures_were_read() {
    only_the_report_tells(Eyes::new, went(4, 4, 4));
}

#[test]
fn the_tray_line_and_the_log_do_not_tell_that_the_reader_broke() {
    let problem = "распознавание не отвечает";
    only_the_report_tells(|env| Eyes::with(env, || Err(problem.into())), Outcome { problem: problem.into(), ..went(4, 0, 0) });
}

#[test]
fn the_tray_line_and_the_log_do_not_tell_that_there_is_no_recognition() {
    let problem = "нет русского распознавания";
    let absent = |env: &Env| {
        let mut eyes = Eyes::new(env);
        eyes.reader.ready = Arc::new(|| Err(problem.into()));
        eyes
    };
    only_the_report_tells(absent, Outcome { problem: problem.into(), ..went(4, 0, 0) });
}

// ---------- порядок и остановка ----------

#[test]
fn open_md_does_not_wait_for_the_pictures() {
    let env = Env::new();
    let (lying, path) = (Arc::new(Mutex::new(Vec::new())), env.kb.join(OPEN_FILE));
    let seen = lying.clone();
    let eyes = Eyes::with(&env, move || {
        seen.lock().unwrap().push(path.exists());
        Ok(())
    });
    env.pass(&mut env.export(), &[4], &eyes);
    assert_eq!(*lying.lock().unwrap(), [true; 3], "OPEN.md лежит уже к первой картинке");
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git запускается");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Прочитанное уйдёт в GitHub следующим заходом: отправка этого — до чтения, чтобы `OPEN.md` не ждал снимков.
#[test]
fn the_push_goes_before_the_pictures() {
    let mut env = Env::new();
    let (root, kb) = (env.data.0.clone(), env.kb.clone());
    git(&root, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    git(&kb, &["init", "-q", "-b", "main"]);
    git(&kb, &["config", "user.name", "Тест"]);
    git(&kb, &["config", "user.email", "test@example.invalid"]);
    git(&kb, &["config", "core.autocrlf", "false"]);
    git(&kb, &["remote", "add", "origin", root.join("remote.git").to_str().unwrap()]);
    git(&kb, &["add", "-A"]);
    git(&kb, &["commit", "-q", "-m", "init"]);
    git(&kb, &["push", "-q", "-u", "origin", "main"]);
    env.settings.knowledge_git_push = true;
    // сколько коммитов в «GitHub» к каждой картинке
    let (counts, remote) = (Arc::new(Mutex::new(Vec::new())), root.join("remote.git"));
    let seen = counts.clone();
    let eyes = Eyes::with(&env, move || {
        seen.lock().unwrap().push(git(&remote, &["rev-list", "--count", "main"]));
        Ok(())
    });
    let (line, report) = env.pass(&mut env.export(), &[4, 6], &eyes);
    assert_eq!(line, Some(format!("{UPDATED}, {PUSHED}")));
    assert_eq!(report.texts, Some(went(4, 4, 4)));
    assert_eq!(*counts.lock().unwrap(), ["2"; 4], "открытые заявки и OPEN.md уже отправлены");
}

#[test]
fn a_pass_stopped_in_the_open_part_reads_no_pictures() {
    // сервер поднимает флаг, когда у него просят карточку: остановили посреди открытой части
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let env = Env::served(move |path| {
        flag.fetch_or(path.starts_with("/api/task/"), SeqCst);
        answer(path, false)
    });
    let eyes = Eyes::new(&env);
    let (line, report) = env.pass_until(&mut env.export(), &[4], &eyes, &stop);
    assert!(stop.load(SeqCst), "остановили");
    assert_eq!((line, report.texts), (None, None));
    assert_eq!(eyes.asked(), Vec::<String>::new());
    // для сравнения: тот же заход без остановки читает
    assert_eq!(env.pass(&mut env.export(), &[4], &eyes).1.texts, Some(went(3, 3, 3)));
}

/// Выход из программы посреди чтения: дочитывается одна картинка, прочитанное записано и не читается снова.
#[test]
fn a_stop_during_the_pictures_ends_the_reading_and_keeps_what_was_read() {
    let env = Env::new();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let eyes = Eyes::with(&env, move || {
        flag.store(true, SeqCst);
        Ok(())
    });
    let mut ax = env.export();
    let (_, report) = env.pass_until(&mut ax, &[], &eyes, &stop);
    assert_eq!(report.texts, Some(went(2, 1, 1)));
    let first = ("1 — первый.png", "Экран «1 — первый.png»");
    assert_eq!(env.texts(CLOSED_MONTH, CLOSED), file(CLOSED_MONTH, CLOSED, &[first]));
    let (_, report) = env.pass(&mut ax, &[], &eyes);
    assert_eq!(report.texts, Some(went(2, 2, 1)));
    let asked = ["1 — первый.png", "2 — второй.png"].map(|name| picture(CLOSED_MONTH, CLOSED, name));
    assert_eq!(eyes.asked(), asked, "каждая — один раз");
}
