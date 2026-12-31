//! Заметки карточки — раздел «Мои заметки» файла заявки (1.13.0): по нему их видит агент. Пишет раздел заход (`sync`), а выгрузка,
//! переписывая файл, переносит его из прежнего. Файлы заметок (1.15.0) кладёт рядом с вложениями заявки `store`, убирает `drop_files`.

use super::files::{self, FILES_FOLDER, Known, TICKETS_FOLDER};
use super::run::{LARGE_FILE, Turn, folders};
use super::{escape, mask, one_line, read as back, visible};
use crate::board::{Board, Note, Ticket};
use crate::disk;
use crate::intraservice::parse;
use crate::rules::fold;
use chrono::{DurationRound, Local, NaiveDateTime, TimeDelta};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Раздел — перед «## Переписка».
pub const HEADING: &str = "Мои заметки";
/// Первая строка раздела: чьи это слова.
const WHOSE: &str = "_Заметки с карточки TicketBoard: пишутся там, правки здесь пропадут. В Интрасервис не уходят._";
/// Время заметки в её заголовке — как у записей переписки.
pub(crate) const WHEN: &str = "%d.%m.%Y %H:%M";
/// Чем кончается строка о файле, которого в базе нет.
const NO_FILE: &str = " — файла нет";
/// Знаков имени — в запас на « (2)», если оно занято.
const FOR_NUMBER: usize = 6;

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

    /// Какой ей лежать в файле заявки: под словами — по строке на файл. Вторым — все ли файлы на месте.
    fn in_file(&self, dir: &Path, month: &str, ticket: i32) -> (Noted, bool) {
        let folder = files::file_dirs(dir, month, ticket).0;
        let (mut lines, mut whole) = (Vec::new(), true);
        for name in &self.files {
            let path = folder.join(name);
            // ponytail: имя со знаками, что рвут ссылку, бывает только от правки tickets.json руками — такого файла «нет», даже если лежит
            if files::is_clean(name) && path.is_file() {
                lines.push(files::link(&files::in_base(dir, &path)));
            } else {
                whole = false;
                lines.push(format!("{}{NO_FILE}", escape(&mask(&one_line(&visible(name))))));
            }
        }
        // без пустой строки ссылка стала бы продолжением таблицы или цитаты, которой кончаются слова
        let gap = if self.md.is_empty() || lines.is_empty() { "" } else { "\n\n" };
        (Noted { when: self.when, md: format!("{}{gap}{}", self.md, lines.join("\n")), files: Vec::new() }, whole)
    }

    /// Слова заметки из файла заявки, без строк о файлах; слов нет — имена файлов.
    pub fn told(&self) -> String {
        match parts(&self.md) {
            ("", names) => names.join(", "),
            (words, _) => back::plain(words),
        }
    }
}

/// Слова заметки и имена её файлов: строки о них — последний абзац, и других строк в нём нет.
fn parts(md: &str) -> (&str, Vec<String>) {
    let (words, last) = md.rsplit_once("\n\n").unwrap_or(("", md));
    match last.lines().map(file_in).collect::<Option<Vec<_>>>() {
        Some(names) => (words, names),
        None => (md, Vec::new()),
    }
}

/// Имя файла из строки о нём; None — это слова. «Договор — файла нет» человек пишет и сам, поэтому без ссылки — только имя, что дали мы.
fn file_in(line: &str) -> Option<String> {
    if let Some(name) = line.strip_suffix(NO_FILE) {
        return Some(back::plain(name)).filter(|name| files::is_own(name));
    }
    let path = line.strip_prefix('!').unwrap_or(line).strip_prefix("[[")?.strip_suffix("]]")?;
    let name = path.strip_prefix(FILES_FOLDER)?.strip_prefix('/')?.rsplit('/').next()?;
    (!path.contains("]]")).then(|| name.to_string())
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
            notes: notes.iter().map(|n| Noted { files: n.files.clone(), ..Noted::new(local(&n.created_at), &n.text) }).collect(),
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
    // своя заметка тоже бывает старше карточки (часы, правка руками): она — с карточки. Файл её мог пропасть или вернуться: строка о нём
    // другая, а заметка та же
    let own = |n: &Noted| card.notes.iter().any(|c| c.when == n.when && parts(&c.md) == parts(&n.md));
    let former = in_file.iter().filter(|n| n.when < since && !own(n));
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
        let (mut ours, mut again) = (false, false);
        // файлов у заявки бывает и два (прежний не удалился): заметки — в каждом
        for path in rel.iter().chain(others).map(|rel| tickets.join(rel)) {
            match put_into(dir, &path, card) {
                Ok(None) => {}
                Ok(Some((wrote, whole))) => {
                    ours = true;
                    again |= !whole; // файл заметки ещё приедет — строка о нём станет ссылкой
                    written += usize::from(wrote);
                }
                Err(e) => {
                    again = true;
                    first_error.get_or_insert_with(|| format!("{}: {e}", path.display()));
                }
            }
        }
        if ours && !again {
            known.insert(card.id, card.clone());
        }
    }
    (written, first_error)
}

/// Заметки карточки — в этот файл: записан ли он (не отличается — незачем) и все ли файлы заметок на месте; None — это не файл заявки.
fn put_into(dir: &Path, path: &Path, card: &CardNotes) -> io::Result<Option<(bool, bool)>> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    if !back::ours(&text) {
        return Ok(None);
    }
    let month = created_in(&text);
    let (notes, there): (Vec<Noted>, Vec<bool>) = card.notes.iter().map(|n| n.in_file(dir, &month, card.id)).unzip();
    let whole = !there.contains(&false);
    let new = put(&text, &merged(&read(&text), &CardNotes { notes, ..*card }));
    if new == text {
        return Ok(Some((false, whole)));
    }
    // знаки, что не разобрались, запись потеряла бы
    if let Cow::Owned(_) = text {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "файл не в UTF-8"));
    }
    disk::write_atomic(path, &new).map(|()| Some((true, whole)))
}

/// Вложения заявки лежат по месяцу её создания — и когда сам файл не в папке месяца.
fn created_in(text: &str) -> String {
    files::shard_of(parse::date(&back::prop(text, "created")).as_ref())
}

/// Месяц, в папке которого лежат вложения заявки, — по её файлу в базе. None — файла заявки в базе нет.
pub fn month_of(dir: &Path, ticket: i32) -> Option<String> {
    let tickets = dir.join(TICKETS_FOLDER);
    let known = files::scan_names(&tickets, &HashSet::from([ticket]), &folders(&tickets)).remove(&ticket)?;
    known.rel.iter().chain(&known.others).find_map(|rel| {
        let bytes = fs::read(tickets.join(rel)).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        back::ours(&text).then(|| created_in(&text))
    })
}

/// Имя файла заметки по частям: когда приложен и что после времени («.png», « — письмо.msg»). None — такого имени программа не давала.
pub fn stamped(name: &str) -> Option<(NaiveDateTime, &str)> {
    NaiveDateTime::parse_and_remainder(name, files::OWN_STAMP).ok().filter(|_| files::is_own(name))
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
pub fn store(dir: &Path, ticket: i32, month: &str, at: NaiveDateTime, source: &NoteFile) -> Result<String, String> {
    // диск не подключён — не заводить на его месте папку ради файла
    if !dir.is_dir() {
        return Err(format!("{}: папки базы знаний нет", dir.display()));
    }
    let (folder, large) = files::file_dirs(dir, month, ticket);
    let stamp = at.format(files::OWN_STAMP).to_string();
    let (title, name, size, mut from): (String, String, u64, Box<dyn Read + '_>) = match source {
        NoteFile::Picture(png) => ("картинка".into(), format!("{stamp}.png"), png.len() as u64, Box::new(png.as_slice())),
        NoteFile::File(path) => {
            let title = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
            let (size, file) = open(path).map_err(|e| format!("{title}: {e}"))?;
            let name = files::titled(&stamp, &title, files::name_room(&large).saturating_sub(FOR_NUMBER));
            (title, name, size, Box::new(file))
        }
    };
    if size > LARGE_FILE {
        return Err(format!("{title}: больше {} — в базу не кладу", files::size(LARGE_FILE)));
    }
    copy_beside(&mut from, &folder, &name).map_err(|e| format!("{title}: в базу не лёг: {e}"))
}

/// Файл человека и сколько в нём байт; папку и устройство не открываем: читались бы без конца или не читались бы.
fn open(path: &Path) -> io::Result<(u64, File)> {
    let about = fs::metadata(path)?;
    if !about.is_file() {
        return Err(io::Error::other("это не файл"));
    }
    Ok((about.len(), File::open(path)?))
}

/// Через временный — в папку под именем `name`, занято — « (2)»: под каким лёг.
fn copy_beside(from: &mut dyn Read, folder: &Path, name: &str) -> io::Result<String> {
    fs::create_dir_all(folder)?;
    let (tmp, mut to) = loop {
        let tmp = disk::file_temp(&folder.join(name));
        match File::create_new(&tmp) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {} // те же четыре знака выпали соседнему потоку
            made => break (tmp, made?),
        }
    };
    let copied = io::copy(from, &mut to);
    drop(to);
    let placed = copied.and_then(|_| place_free(&tmp, folder, name));
    if placed.is_err() {
        // временный уберёт `sweep_temps`; важна ошибка копирования
        let _ = fs::remove_file(&tmp);
    }
    placed
}

/// Подмена заменила бы и чужой файл, что лёг на это место миг назад, — поэтому место сначала занимается пустым своим.
fn place_free(tmp: &Path, folder: &Path, name: &str) -> io::Result<String> {
    let mut n = 1;
    let name = loop {
        let name = numbered(name, n);
        match File::create_new(folder.join(&name)).map(drop) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => n += 1,
            made => break made.map(|()| name)?,
        }
    };
    let target = folder.join(&name);
    let moved = disk::move_into_place(tmp, &target, |from, to| fs::rename(from, to), &|| false);
    if moved.is_err() {
        // место было занято под файл; важна ошибка переноса
        let _ = fs::remove_file(&target);
    }
    moved.map(|()| name)
}

/// «имя (2).pdf»; первое — как есть.
fn numbered(name: &str, n: usize) -> String {
    let (stem, ext) = files::split_ext(name);
    if n == 1 { name.to_string() } else { format!("{} ({n}){ext}", stem.trim_end()) }
}

/// Убрать из базы файлы удалённой заметки: `names` — её, `still_named` — тех, что остались на доске. Первая ошибка — остальные убраны.
pub fn drop_files(dir: &Path, ticket: i32, month: &str, names: &[String], still_named: &[String]) -> Result<(), String> {
    let folder = files::file_dirs(dir, month, ticket).0;
    let still: HashSet<String> = still_named.iter().map(|name| fold(name)).collect();
    let mut first_error = Ok(());
    for path in names.iter().filter(|name| files::is_own(name) && !still.contains(&fold(name))).map(|name| folder.join(name)) {
        match fs::remove_file(&path) {
            Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                first_error = first_error.and(Err(format!("{}: {e}", path.display())));
            }
            _ => {}
        }
    }
    let _ = fs::remove_dir(&folder); // не пуста — останется
    first_error
}
