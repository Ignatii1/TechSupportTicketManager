//! «Похожие решённые» (1.6.0) для проверок `similar_*.rs`: папка базы, какую пишет сама программа (файлы заявок и `tickets.csv`), строки
//! раздела по доступным именам и «придержанный» файл (FIFO). Подключается `#[path = "common/similar_kit.rs"] mod similar_kit;` рядом с
//! `mod common;` и `mod look;`.

#![allow(dead_code)]

use crate::look::{Rect, Role, rect};
use chrono::DateTime;
use i_slint_backend_testing::{ElementHandle, ElementQuery, ElementRoot};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ticketboard::export::files::{TICKETS_FOLDER, months_on_disk};
use ticketboard::export::{Context, format, table};
use ticketboard::intraservice::{Event, Extra, Found};
use ticketboard::rules::ClosedNames;
use ticketboard::similar::{Question, look};

pub const HEAD: &str = "Похожие решённые";
pub const NONE: &str = "в базе знаний похожих нет";

/// Статус открытой: у такой в базе нет ни даты закрытия, ни ответа, которым закрыли.
pub const OPEN: &str = "В работе";

/// Запись переписки в файле заявки.
#[derive(Clone)]
pub struct Said {
    /// День и время: «2026-03-10T10:00».
    pub at: &'static str,
    pub author: &'static str,
    pub text: String,
    pub internal: bool,
}

pub fn said(at: &'static str, text: &str) -> Said {
    Said { at, author: "Мастер", text: text.into(), internal: false }
}

/// Заявка базы знаний.
#[derive(Clone)]
pub struct Tk {
    pub id: i32,
    pub title: String,
    pub service: String,
    pub status: String,
    /// День закрытия: «2026-03-15».
    pub day: &'static str,
    /// Чем закрыли; пусто — закрыта без ответа.
    pub solution: String,
    /// Адрес Интрасервиса, из которого выгрузка собирает ссылку.
    pub site: &'static str,
    pub more: Vec<Said>,
}

pub fn tk(id: i32, title: &str) -> Tk {
    Tk {
        id,
        title: title.into(),
        service: String::new(),
        status: "Закрыта".into(),
        day: "2026-03-15",
        solution: format!("Починили {id}"),
        site: "https://is.example",
        more: Vec::new(),
    }
}

fn date(text: &str) -> DateTime<chrono::FixedOffset> {
    DateTime::parse_from_rfc3339(text).unwrap()
}

pub fn file_of(base: &Path, id: i32) -> PathBuf {
    fn walk(dir: &Path, start: &str) -> Option<PathBuf> {
        fs::read_dir(dir).ok()?.flatten().find_map(|e| {
            let path = e.path();
            if path.is_dir() { walk(&path, start) } else { e.file_name().to_string_lossy().starts_with(start).then_some(path) }
        })
    }
    walk(&base.join(TICKETS_FOLDER), &format!("{id} — ")).unwrap_or_else(|| panic!("файла заявки {id} в базе нет"))
}

/// Только файл заявки, как его пишет выгрузка; таблица не трогается.
pub fn put_file(base: &Path, t: &Tk) {
    let closed = date(&format!("{}T12:00:00+03:00", t.day));
    let open = t.status == OPEN;
    let found = Found {
        id: t.id,
        name: t.title.clone(),
        status: t.status.clone(),
        description: Some("описание".into()),
        created: Some(date("2026-01-02T09:00:00+03:00")),
        creator: Some("Заявитель".into()),
        extra: Some(Extra { closed: (!open).then_some(closed), service: Some(t.service.clone()), ..Extra::default() }),
        ..Found::default()
    };
    let mut events: Vec<Event> = t
        .more
        .iter()
        .map(|s| Event {
            date: Some(date(&format!("{}:00+03:00", s.at))),
            author: s.author.into(),
            comment: (!s.text.is_empty()).then(|| s.text.clone()),
            is_public: Some(!s.internal),
            ..Event::default()
        })
        .collect();
    events.push(Event {
        date: Some(closed),
        author: "Мастер".into(),
        status: t.status.clone(),
        comment: (!t.solution.is_empty()).then(|| t.solution.clone()),
        is_public: Some(true),
        is_final: !open,
        ..Event::default()
    });
    // как с сервера: свежие сверху
    events.sort_by_key(|e| std::cmp::Reverse(e.date));
    let url = format!("{}/Task/View/{}", t.site, t.id);
    let text = format(&found, &events, &url, &date("2026-12-01T10:00:00+03:00"), false, &Context::default());
    let month = base.join(TICKETS_FOLDER).join(&t.day[..7]);
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join(format!("{} — t.md", t.id)), text).unwrap();
}

/// База в папке: файлы заявок и таблица по ним, обе — функциями программы.
pub fn write_base(base: &Path, tickets: &[Tk]) {
    let _ = fs::remove_dir_all(base.join(TICKETS_FOLDER));
    let _ = fs::remove_file(base.join("tickets.csv"));
    tickets.iter().for_each(|t| put_file(base, t));
    let months = months_on_disk(&base.join(TICKETS_FOLDER)).unwrap();
    assert_eq!(table::write(base, &[], &months, &|| false, &|_| {}).unwrap(), "", "проверка сама: таблица записана");
}

/// Проверка сама: правила по этой базе дают для такого названия именно эти номера — красное потом говорит об окне, а не об образце.
#[track_caller]
pub fn rules_give(base: &Path, title: &str, closed: &[&str], ids: &[i32]) {
    let closed: Vec<String> = closed.iter().map(|s| s.to_string()).collect();
    let question = Question { title: title.into(), ..Question::default() };
    let rows = table::read(base).expect("проверка сама: база читается");
    let got = look(base, &rows, &question, &ClosedNames::new(&closed));
    assert_eq!(got.iter().map(|s| s.id).collect::<Vec<_>>(), ids, "проверка сама: правила для «{title}»");
}

// ---------- что на экране ----------

/// Все видимые элементы: подпись и значение с местом.
pub fn shown_texts(root: &impl ElementRoot) -> Vec<(String, Rect)> {
    let mut out: Vec<(String, Rect)> = Vec::new();
    for e in ElementQuery::from_root(root).match_predicate(|_| true).find_all() {
        let r = rect(&e);
        if r.w <= 0.0 || r.h <= 0.0 {
            continue;
        }
        for t in [e.accessible_label(), e.accessible_value()].into_iter().flatten() {
            let pair = (t.to_string(), r);
            if !t.is_empty() && !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

/// Есть на экране элемент, в тексте которого это.
pub fn sees(root: &impl ElementRoot, part: &str) -> bool {
    shown_texts(root).iter().any(|(t, _)| t.contains(part))
}

#[track_caller]
pub fn where_is(root: &impl ElementRoot, part: &str) -> Rect {
    shown_texts(root).into_iter().find(|(t, _)| t.contains(part)).unwrap_or_else(|| panic!("на экране нет «{part}»")).1
}

/// Строки раздела — кнопки с подписью «#номер тема», сверху вниз.
pub fn row_elements(root: &impl ElementRoot) -> Vec<ElementHandle> {
    let mut out: Vec<ElementHandle> = Vec::new();
    for e in ElementQuery::from_root(root).match_accessible_role(Role::Button).find_all() {
        let r = rect(&e);
        let row = e.accessible_label().is_some_and(|l| l.starts_with('#'));
        if row && r.w > 0.0 && r.h > 0.0 && !out.iter().any(|o| rect(o) == r) {
            out.push(e);
        }
    }
    out.sort_by(|a, b| rect(a).y.total_cmp(&rect(b).y));
    out
}

pub fn rows(root: &impl ElementRoot) -> Vec<String> {
    row_elements(root).iter().map(|e| e.accessible_label().unwrap_or_default().to_string()).collect()
}

/// Подписи раскрытых строк.
pub fn open_rows(root: &impl ElementRoot) -> Vec<String> {
    let open = row_elements(root).into_iter().filter(|e| e.accessible_expanded() == Some(true));
    open.map(|e| e.accessible_label().unwrap_or_default().to_string()).collect()
}

#[track_caller]
pub fn row_place(root: &impl ElementRoot, label: &str) -> Rect {
    let found = row_elements(root).into_iter().find(|e| e.accessible_label().is_some_and(|l| l == label));
    rect(&found.unwrap_or_else(|| panic!("нет строки «{label}», есть {:?}", rows(root))))
}

/// Всё написанное внутри строки (без её собственной подписи), одной строкой слева направо и сверху вниз.
pub fn inside_row(root: &impl ElementRoot, label: &str) -> Vec<String> {
    let place = row_place(root, label);
    let mut found: Vec<(String, Rect)> = shown_texts(root)
        .into_iter()
        .filter(|(t, r)| t != label && place.holds(r.centre().0, r.centre().1) && r.h <= place.h && r.w <= place.w)
        .collect();
    found.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.1.x.total_cmp(&b.1.x)));
    found.into_iter().map(|f| f.0).collect()
}

// ---------- придержанный файл ----------

/// Вместо файла — FIFO: кто его читает, ждёт, пока проверка не отдаст содержимое. Чтение видно: пока читателя нет, FIFO на запись
/// не открыть.
#[cfg(target_os = "linux")]
pub struct Gate {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

#[cfg(target_os = "linux")]
impl Gate {
    pub fn new(path: &Path) -> Gate {
        let bytes = fs::read(path).unwrap();
        fs::remove_file(path).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(path).status().unwrap().success(), "mkfifo");
        Gate { path: path.to_path_buf(), bytes }
    }

    /// Читатель уже ждёт — его конец на запись; нет — None.
    pub fn reader(&self) -> Option<fs::File> {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().write(true).custom_flags(0o4000).open(&self.path).ok()
    }

    /// Вернуть на место обычный файл (следующие чтения идут к нему; ждущий по-прежнему ждёт).
    pub fn restore(&self, bytes: &[u8]) {
        let next = self.path.with_extension("next");
        fs::write(&next, bytes).unwrap();
        fs::rename(&next, &self.path).unwrap();
    }
}

#[cfg(target_os = "linux")]
pub fn give(mut reader: fs::File, bytes: &[u8]) {
    use std::io::Write;
    reader.write_all(bytes).unwrap();
}

#[cfg(target_os = "linux")]
impl Drop for Gate {
    // проверка упала раньше — ждущий поток не остаётся висеть
    fn drop(&mut self) {
        let until = Instant::now() + Duration::from_millis(100);
        while Instant::now() < until {
            drop(self.reader());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Дождаться читателя придержанного файла (ответы потоков при этом выполняются).
#[cfg(target_os = "linux")]
#[track_caller]
pub fn asked_for(jobs: &crate::common::window::Jobs, gate: &Gate, what: &str) -> fs::File {
    let found = std::cell::RefCell::new(None);
    crate::common::window::wait_for(jobs, what, Duration::from_secs(5), || {
        *found.borrow_mut() = gate.reader();
        found.borrow().is_some()
    });
    found.into_inner().unwrap()
}

/// Выполнять ответы потоков, пока строки раздела не станут такими; не стали за 5 с — упасть, показав, какие они.
#[track_caller]
pub fn expect_rows(jobs: &crate::common::window::Jobs, root: &impl ElementRoot, expected: &[&str], what: &str) {
    until(jobs, || rows(root) == expected);
    assert_eq!(rows(root), expected, "{what}");
}

/// Выполнять ответы потоков до условия, не падая: true — дождались.
pub fn until(jobs: &crate::common::window::Jobs, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let pending = std::mem::take(&mut *jobs.lock().unwrap());
        pending.into_iter().for_each(|job| job());
        if done() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
    }
}
