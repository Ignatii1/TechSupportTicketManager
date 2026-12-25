//! База знаний для проверок указателя и окна (1.8.0): файлы заявок пишет сама выгрузка (`export::format`).

use chrono::DateTime;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};
use ticketboard::export::files::TICKETS_FOLDER;
use ticketboard::export::texts::{self, Owner, Shot};
use ticketboard::export::{Context, format};
use ticketboard::intraservice::{Date, Event, Extra, Found};

/// Временная папка; удаляется сама.
pub struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-index-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }

    pub fn put(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn date(text: &str) -> Date {
    DateTime::parse_from_rfc3339(text).unwrap()
}

/// Полдень по Москве — день не меняется ни в каком поясе рядом.
pub fn day(text: &str) -> Date {
    date(&format!("{text}T12:00:00+03:00"))
}

/// Заявка: номер, название, описание; создана 2026-10-01.
pub fn ticket(id: i32, title: &str, description: &str) -> Found {
    Found {
        id,
        name: title.into(),
        status: "Открыта".into(),
        description: (!description.is_empty()).then(|| description.to_string()),
        created: Some(day("2026-10-01")),
        extra: Some(Extra::default()),
        ..Found::default()
    }
}

/// Комментарий истории.
pub fn comment(author: &str, text: &str) -> Event {
    Event { date: Some(day("2026-10-02")), author: author.into(), comment: Some(text.into()), is_public: Some(true), ..Event::default() }
}

pub fn url_of(id: i32) -> String {
    format!("https://is.example/Task/View/{id}")
}

/// Файл заявки, как его пишет выгрузка.
pub fn file_of(found: &Found, events: &[Event], url: &str) -> String {
    format(found, events, url, &day("2026-12-01"), false, &Context::default())
}

/// Путь заявки от корня базы: «tickets/2026-10/5.md».
pub fn rel(id: i32) -> String {
    format!("{TICKETS_FOLDER}/2026-10/{id}.md")
}

/// Положить заявку в базу по пути `rel(id)`.
pub fn put(base: &Tmp, found: &Found, events: &[Event]) -> PathBuf {
    base.put(&rel(found.id), file_of(found, events, &url_of(found.id)).as_bytes())
}

pub fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

pub fn set_modified(path: &Path, time: SystemTime) {
    fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
}

/// Переписать файл другим содержимым и назначить ему время «прежнее плюс `shift` секунд».
pub fn rewrite(path: &Path, bytes: &[u8], shift: i64) {
    let was = modified(path);
    fs::write(path, bytes).unwrap();
    let by = Duration::from_secs(shift.unsigned_abs());
    set_modified(path, if shift < 0 { was - by } else { was + by });
}

/// Снимок с прочитанными строками (1.12.0).
pub fn shot(file: i32, lines: &[&str]) -> Shot {
    let lines = Ok(lines.iter().map(|l| l.to_string()).collect());
    Shot { file, name: format!("{file} — снимок.png"), size: 100, lines }
}

/// Текст файла со снимками заявки, как его пишет программа.
pub fn texts_of(month: &str, id: i32, shots: &[Shot]) -> String {
    texts::format(&Owner { id, month: month.into() }, shots)
}

/// Путь файла со снимками заявки: «texts/2026-10/5.md».
pub fn texts_rel(month: &str, id: i32) -> String {
    texts::file_of(&Owner { id, month: month.into() })
}

/// Положить в папку базы `base` текст снимков заявки `id` месяца `month`.
pub fn put_texts(base: &Path, month: &str, id: i32, shots: &[Shot]) -> PathBuf {
    let path = base.join(texts_rel(month, id));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, texts_of(month, id, shots)).unwrap();
    path
}
