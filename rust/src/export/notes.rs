//! Заметки карточки — раздел «Мои заметки» файла заявки (1.13.0): по нему их видит агент. Пишет раздел заход (`sync`), а выгрузка,
//! переписывая файл, переносит его из прежнего.

use super::files::{self, Known, TICKETS_FOLDER};
use super::run::{Turn, folders};
use super::{escape, mask, read as back};
use crate::board::{Board, Note, Ticket};
use crate::disk;
use chrono::{DurationRound, Local, NaiveDateTime, TimeDelta};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Раздел — перед «## Переписка».
pub const HEADING: &str = "Мои заметки";
/// Первая строка раздела: чьи это слова.
const WHOSE: &str = "_Заметки с карточки TicketBoard: пишутся там, правки здесь пропадут. В Интрасервис не уходят._";
/// Время заметки в её заголовке — как у записей переписки.
pub(crate) const WHEN: &str = "%d.%m.%Y %H:%M";

/// Заметка в файле: минута и текст — уже так, как лежит в файле (экранирован, пароли скрыты).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noted {
    pub when: NaiveDateTime,
    pub md: String,
    /// Имена файлов заметки с карточки (1.15.0). У заметки из файла заявки пусто: строки о них — уже в `md`.
    pub files: Vec<String>,
}

impl Noted {
    /// Заметка со словами человека.
    pub fn new(when: NaiveDateTime, text: &str) -> Noted {
        Noted { when: minute(when), md: escape(&mask(text.trim())), files: Vec::new() }
    }
}

/// Файл хранит минуты.
fn minute(at: NaiveDateTime) -> NaiveDateTime {
    at.duration_trunc(TimeDelta::minutes(1)).unwrap_or(at)
}

/// Заметки одной карточки доски, старые — первыми.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardNotes {
    pub id: i32,
    /// Когда завели карточку: заметки в файле старше неё — от прежней карточки этой заявки.
    pub since: NaiveDateTime,
    pub notes: Vec<Noted>,
}

/// Все карточки с номером — и из «Готово», и без заметок: последнюю заметку могли удалить.
pub fn of_board(board: &Board) -> Vec<CardNotes> {
    let local = |at: &crate::board::Date| at.with_timezone(&Local).naive_local();
    // номер в двух карточках (файл правили руками), а заявка одна: заметки — вместе
    let mut tickets: BTreeMap<i32, Vec<&Ticket>> = BTreeMap::new();
    for t in board.all() {
        if let Some(id) = t.intraservice_id {
            tickets.entry(id).or_default().push(t);
        }
    }
    let card = |(id, cards): (i32, Vec<&Ticket>)| {
        let mut notes: Vec<&Note> = cards.iter().flat_map(|t| &t.notes).collect();
        notes.sort_by_key(|n| n.created_at); // до секунд: в файле их уже нет
        Some(CardNotes {
            id,
            since: local(&cards.iter().map(|t| t.created_at).min()?),
            notes: notes.iter().map(|n| Noted::new(local(&n.created_at), &n.text)).collect(),
        })
    };
    tickets.into_iter().filter_map(card).collect()
}

/// Где в файле раздел; его нет — пустое место перед перепиской. None — файл не наш или без переписки. Свой «## » в словах людей экранирован.
fn place(text: &str) -> Option<Range<usize>> {
    if !back::ours(text) {
        return None;
    }
    let mut at = 0;
    let mut lines = text.split_inclusive('\n').map(|line| {
        at += line.len();
        (at - line.len(), line.trim_end_matches(['\r', '\n']))
    });
    lines.next();
    lines.find(|(_, line)| *line == "---")?; // конец свойств
    let own = format!("## {HEADING}");
    let mut heads = lines.filter(|(_, line)| line.starts_with("## "));
    let (start, head) = heads.find(|(_, line)| *line == own || *line == "## Переписка")?;
    let end = if head == own { heads.next()?.0 } else { start };
    Some(start..end)
}

/// Заметки из раздела файла заявки; раздела нет или файл не наш — пусто.
pub fn read(text: &str) -> Vec<Noted> {
    let mut notes: Vec<(NaiveDateTime, Vec<&str>)> = Vec::new();
    for line in place(text).map_or("", |place| &text[place]).lines() {
        let when = line.strip_prefix("### ").and_then(|when| NaiveDateTime::parse_from_str(when, WHEN).ok());
        if let Some(when) = when {
            notes.push((when, Vec::new()));
        } else if let Some((_, body)) = notes.last_mut() {
            body.push(line);
        }
    }
    notes.into_iter().map(|(when, body)| Noted { when, md: body.join("\n").trim_matches('\n').to_string(), files: Vec::new() }).collect()
}

/// Файл заявки с такими заметками; пусто — без раздела. Не наш файл — как был. Остальное в файле — до знака прежнее.
pub fn put(text: &str, notes: &[Noted]) -> String {
    let Some(place) = place(text) else { return text.to_string() };
    let mut section = String::new();
    if !notes.is_empty() {
        let _ = write!(section, "## {HEADING}\n\n{WHOSE}\n\n");
    }
    for note in notes {
        let _ = write!(section, "### {}\n\n{}\n\n", note.when.format(WHEN), note.md);
    }
    // git мог вернуть файл с CRLF: сама выгрузка «\r» не пишет
    if text.contains("\r\n") {
        section = section.replace('\n', "\r\n");
    }
    [&text[..place.start], &section, &text[place.end..]].concat()
}

/// Что должно лежать в файле: заметки старше карточки — как в нём, остальные — с карточки; по времени.
pub fn merged(in_file: &[Noted], card: &CardNotes) -> Vec<Noted> {
    let since = minute(card.since);
    // своя заметка тоже бывает старше карточки (часы, правка руками): она — с карточки
    let former = in_file.iter().filter(|n| n.when < since && !card.notes.contains(n));
    let mut all: Vec<Noted> = former.chain(&card.notes).cloned().collect();
    all.sort_by_key(|n| n.when);
    all
}

/// Привести файлы заявок к заметкам карточек. `known` — что уже сверено в этот запуск: такую карточку файл не читает. Файла в базе ещё нет — в
/// другой раз. Пишет в очередь с выгрузками (`turn`). Сколько файлов записано; первая ошибка — остальные карточки идут дальше.
pub fn sync(
    dir: &Path,
    cards: &[CardNotes],
    known: &mut HashMap<i32, CardNotes>,
    turn: &Turn,
    stop: &AtomicBool,
) -> (usize, Option<String>) {
    let cards: Vec<&CardNotes> = cards.iter().filter(|c| known.get(&c.id) != Some(c)).collect();
    if cards.is_empty() {
        return (0, None);
    }
    let Some(_held) = turn.wait(stop) else { return (0, None) };
    let tickets = dir.join(TICKETS_FOLDER);
    let Ok(files) = files::scan_names_checked(&tickets, &cards.iter().map(|c| c.id).collect(), &folders(&tickets)) else {
        return (0, Some(format!("{}: папка не читается", tickets.display())));
    };
    let (mut written, mut first_error) = (0, None);
    for card in cards {
        if stop.load(SeqCst) {
            break;
        }
        let Some(Known { rel, others }) = files.get(&card.id) else { continue };
        let (mut ours, mut failed) = (false, false);
        // файлов у заявки бывает и два (прежний не удалился): заметки — в каждом
        for path in rel.iter().chain(others).map(|rel| tickets.join(rel)) {
            match put_into(&path, card) {
                Ok(None) => {}
                Ok(Some(wrote)) => {
                    ours = true;
                    written += usize::from(wrote);
                }
                Err(e) => {
                    failed = true;
                    first_error.get_or_insert_with(|| format!("{}: {e}", path.display()));
                }
            }
        }
        if ours && !failed {
            known.insert(card.id, card.clone());
        }
    }
    (written, first_error)
}

/// Заметки карточки — в этот файл: записан ли он (не отличается — незачем); None — это не файл заявки.
fn put_into(path: &Path, card: &CardNotes) -> io::Result<Option<bool>> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    if !back::ours(&text) {
        return Ok(None);
    }
    let new = put(&text, &merged(&read(&text), card));
    if new == text {
        return Ok(Some(false));
    }
    // знаки, что не разобрались, запись потеряла бы
    if let Cow::Owned(_) = text {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "файл не в UTF-8"));
    }
    disk::write_atomic(path, &new).map(|()| Some(true))
}

/// Что приложить к заметке (1.15.0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteFile {
    /// Картинка из буфера обмена: байты PNG.
    Picture(Vec<u8>),
    /// Файл с диска: в базу идёт копия, сам он остаётся на месте.
    File(PathBuf),
}

/// Положить файл заметки к вложениям заявки, `files/<month>/<ticket>/`: под каким именем лёг или почему не вышло. `at` — когда приложен, по
/// часам этого компьютера: это время — в имени.
// ponytail: заготовка — ничего не кладёт
pub fn store(dir: &Path, ticket: i32, month: &str, at: NaiveDateTime, source: &NoteFile) -> Result<String, String> {
    let _ = (dir, ticket, month, at, source);
    Ok(String::new())
}

/// Убрать из базы файлы удалённой заметки: `names` — её, `still_named` — тех, что остались на доске. Первая ошибка — остальные убраны.
// ponytail: заготовка — ничего не убирает
pub fn drop_files(dir: &Path, ticket: i32, month: &str, names: &[String], still_named: &[String]) -> Result<(), String> {
    let _ = (dir, ticket, month, names, still_named);
    Ok(())
}
