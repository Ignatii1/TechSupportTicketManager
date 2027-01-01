//! Очередь снимков, писем и таблиц (1.12.0; письма — 1.15.0, таблицы — 1.24.0): что в базе ещё не прочитано и сколько прочесть за заход.
//! Памяти между заходами нет: прочитанное — то, что записано в файлах `texts`, поэтому прерванное продолжается само. Картинка, папка или
//! файл, что не прочитались, — это «не знаю», а не «пропали»: записанное о них остаётся.

use super::files::{FILES_FOLDER, NO_DATE_FOLDER, attachment_id, is_own, is_shard};
use super::read;
use super::run::LARGE_FILE;
use super::texts::{Owner, Shot, TEXTS_FOLDER, file_of, format, is_exact, is_letter, parse};
use crate::disk::write_atomic;
use crate::mail;
use crate::ocr::{Failure, Reader};
use crate::tables::{self, is_table};
use std::cmp::Reverse;
use std::fs::{self, DirEntry, File, FileType};
use std::io::{self, ErrorKind, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Сколько в файле текстов — письмам и таблицам: в файле крупнее `read::LIMIT` программа уже ничего не прочтёт, и слова снимков пропали бы вместе с ними.
const FOR_EXACT: usize = read::LIMIT as usize - (512 << 10);

const FELL: &str = "сбой программы при чтении — подробности в errors.log";

const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "jfif", "bmp", "gif", "webp"];

/// Сколько снимков, писем, таблиц и времени — одному заходу: остальное дочитают следующие.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub pictures: usize,
    pub time: Duration,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget { pictures: 300, time: Duration::from_secs(60) }
    }
}

/// Что сделал заход и что осталось.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Снимков, писем и таблиц в базе и сколько из них разобрано (и те, где текста нет или что не читаются).
    pub total: usize,
    pub done: usize,
    /// Сколько из `total` — письма (1.15.0).
    pub letters: usize,
    /// Сколько из `total` — таблицы (1.24.0).
    pub tables: usize,
    /// Прочитано этим заходом.
    pub read: usize,
    /// Чего нет для чтения (Windows без русского распознавания) или что сломалось; пусто — всё хорошо.
    pub problem: String,
}

/// Прочесть, сколько успеем: сначала заявки доски `first`, потом свежие месяцы.
pub fn run(dir: &Path, first: &[i32], reader: &Reader, budget: Budget, stop: &dyn Fn() -> bool) -> Outcome {
    let mut out = Outcome::default();
    let mut tickets = Vec::new();
    for ticket in tickets_of(dir).into_iter().flatten() {
        out.total += ticket.pictures.len();
        out.letters += ticket.pictures.iter().filter(|p| is_letter(&p.name)).count();
        out.tables += ticket.pictures.iter().filter(|p| is_table(&p.name)).count();
        out.done += ticket.pictures.iter().filter(|p| p.done()).count();
        // готовых заявок тысячи: их тексты в памяти не держим
        if ticket.has_news() {
            tickets.push(ticket);
        }
    }
    if tickets.iter().any(|t| t.pictures.iter().any(|p| !p.done() && !p.is_exact()))
        && let Err(problem) = (reader.ready)()
    {
        out.problem = problem;
    }
    tickets.sort_by_cached_key(|t| turn(&t.owner, first));
    // срок — самому чтению: обход базы на медленном сетевом диске иначе съедал бы его каждым заходом
    let start = Instant::now();
    for ticket in &mut tickets {
        if stop() {
            break;
        }
        // распознавать нечем — остались письма и таблицы: им оно не нужно
        let eyes = out.problem.is_empty();
        if !eyes && !ticket.pictures.iter().any(|p| !p.done() && p.is_exact()) {
            continue;
        }
        // порция или время вышли — новых картинок нет, а пропавшие и переименованные в файлах остальных заявок всё равно правятся
        let more = |read: usize| out.read + read < budget.pictures && start.elapsed() < budget.time && !stop();
        let (read, went) = ticket.read(dir, reader, eyes, &more);
        let saved = ticket.save(dir);
        out.read += read;
        out.done += if saved.is_ok() { read } else { 0 };
        if let Err(problem) = saved {
            return Outcome { problem, ..out };
        }
        if let Err(problem) = went {
            out.problem = problem;
        }
    }
    out
}

/// Место заявки в очереди: по порядку доски, остальные — с новых месяцев, в месяце — с больших номеров.
fn turn(owner: &Owner, first: &[i32]) -> impl Ord + use<> {
    let on_board = first.iter().position(|id| *id == owner.id).unwrap_or(first.len());
    (on_board, owner.month == NO_DATE_FOLDER, Reverse(owner.month.clone()), Reverse(owner.id))
}

/// Картинка, письмо или таблица на диске и что о них записано. Запись другого размера — о прежней картинке: лежит, пока не прочитана новая.
struct Picture {
    file: i32,
    name: String,
    size: u64,
    shot: Option<Shot>,
}

impl Picture {
    /// Распознавать нечего: слова в самом файле.
    fn is_exact(&self) -> bool {
        is_exact(&self.name)
    }

    fn done(&self) -> bool {
        self.shot.as_ref().is_some_and(|shot| shot.size == self.size)
    }

    /// Найти свою запись: переименованную — по номеру и размеру, изменившуюся — по имени. Номер бывает и у двух файлов
    /// («5 — a — копия.png» Проводника), поэтому из подходящих по размеру — та, где и имя то же. У файлов заметок номера нет: свою — только
    /// по имени.
    fn recall(&mut self, shots: &[Shot]) {
        let same = |shot: &Shot| (shot.file, shot.size) == (self.file, self.size) && (self.file != 0 || shot.name == self.name);
        let known = shots.iter().filter(|s| same(s) || s.name == self.name).max_by_key(|s| (same(s), s.name == self.name));
        self.shot = known.map(|shot| Shot { name: self.name.clone(), ..shot.clone() });
    }
}

/// Заявка: её картинки и письма по порядку номеров и что лежит в её файле. Новости видны по снимкам, а не по тексту: собрать тексты всей
/// базы заново — в десять раз дольше, чем их прочесть.
struct Ticket {
    owner: Owner,
    pictures: Vec<Picture>,
    written: Vec<Shot>,
}

impl Ticket {
    /// None — на месте файла чужой или он не прочитался: ни его, ни картинок заявки не трогаем.
    fn of(dir: &Path, owner: Owner, mut pictures: Vec<Picture>) -> Option<Ticket> {
        let written = match read::checked_text(dir, &file_of(&owner)) {
            Ok(Some(text)) if text.is_empty() => Vec::new(), // пуст после сбоя
            Ok(text) => parse(&text?)?,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Vec::new(),
            Err(_) => return None,
        };
        pictures.iter_mut().for_each(|p| p.recall(&written));
        Some(Ticket { owner, pictures, written })
    }

    fn has_news(&self) -> bool {
        self.pictures.iter().any(|p| !p.done()) || !self.shots().eq(&self.written)
    }

    /// Прочесть непрочитанное, пока `more` от числа прочитанных здесь говорит «ещё»: сколько прочитано; ошибка — сломалось само чтение
    /// снимков. Без него (`eyes`) — только письма и таблицы.
    fn read(&mut self, dir: &Path, reader: &Reader, eyes: bool, more: &dyn Fn(usize) -> bool) -> (usize, Result<(), String>) {
        let folder = folder_of(dir, &self.owner);
        let (mut read, mut went) = (0, Ok(()));
        let owner = &self.owner;
        let room = |shot: &Shot| format(owner, std::slice::from_ref(shot)).len();
        let mut taken: usize = self.pictures.iter().filter(|p| p.is_exact()).filter_map(|p| p.shot.as_ref()).map(room).sum();
        for picture in self.pictures.iter_mut().filter(|p| !p.done()) {
            let exact = picture.is_exact();
            if !exact && (!eyes || went.is_err()) {
                continue;
            }
            if !more(read) {
                break;
            }
            let path = folder.join(&picture.name);
            let lines = if exact {
                // не прочитался сам файл (держит Outlook или Excel) — это не «битое»: прочтётся следующим заходом
                let Ok(bytes) = bytes_of(&path) else { continue };
                let words = if is_letter(&picture.name) { mail::words } else { tables::words };
                // файл от чужих людей: упало его чтение — он и записан непрочитанным, а остальные за ним читаются; что случилось — в журнале
                let lines = catch_unwind(AssertUnwindSafe(|| words(&picture.name, &bytes))).unwrap_or_else(|_| Err(FELL.into()));
                let shot = Shot { file: picture.file, name: picture.name.clone(), size: picture.size, lines };
                let size = room(&shot);
                if taken + size > FOR_EXACT {
                    Err("слова не поместились: писем и таблиц у заявки слишком много".into())
                } else {
                    taken += size;
                    shot.lines
                }
            } else {
                match (reader.read)(&path) {
                    Ok(lines) => Ok(lines),
                    // пропала или занята другой программой: снимок ни при чём, прочтётся следующим заходом
                    Err(_) if File::open(&path).is_err() => continue,
                    Err(Failure::Picture(why)) => Err(why),
                    Err(Failure::Reader(why)) => {
                        went = Err(why);
                        continue;
                    }
                }
            };
            picture.shot = Some(Shot { file: picture.file, name: picture.name.clone(), size: picture.size, lines });
            read += 1;
        }
        (read, went)
    }

    fn shots(&self) -> impl Iterator<Item = &Shot> {
        self.pictures.iter().filter_map(|p| p.shot.as_ref())
    }

    /// Записать файл, если в нём должно быть другое; ошибка — с путём.
    fn save(&self, dir: &Path) -> Result<(), String> {
        if self.shots().eq(&self.written) {
            return Ok(());
        }
        let path = dir.join(file_of(&self.owner));
        let text = format(&self.owner, &self.shots().cloned().collect::<Vec<_>>());
        let folder = path.parent().unwrap_or(dir);
        fs::create_dir_all(folder).and_then(|()| write_atomic(&path, &text)).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// Заявки с папкой в `files` и те, чьей папки больше нет, а файл текстов остался. Нет самой `files` или она не читается — ошибка, а не
/// «все картинки пропали».
fn tickets_of(dir: &Path) -> io::Result<impl Iterator<Item = Ticket>> {
    let there = owners(&dir.join(FILES_FOLDER), FileType::is_dir, "")?;
    let left = owners(&dir.join(TEXTS_FOLDER), FileType::is_file, ".md").unwrap_or_default();
    // ссылка на месте папки или месяц, что не читается, — не «папки нет»; нет всего месяца — освободили место, а не сняли вложения с заявок
    let gone = |owner: &Owner| {
        let folder = folder_of(dir, owner);
        folder.parent().is_some_and(Path::is_dir) && fs::symlink_metadata(folder).is_err_and(|e| e.kind() == ErrorKind::NotFound)
    };
    let there = there.into_iter().filter_map(|owner| Some((pictures(&folder_of(dir, &owner)).ok()?, owner)));
    let left = left.into_iter().filter(gone).map(|owner| (Vec::new(), owner));
    Ok(there.chain(left).filter_map(|(pictures, owner)| Ticket::of(dir, owner, pictures)))
}

fn folder_of(dir: &Path, owner: &Owner) -> PathBuf {
    dir.join(FILES_FOLDER).join(&owner.month).join(owner.id.to_string())
}

/// Заявки по именам «<номер><end>» в папках месяцев; месяц не прочитался — его заявок нет.
fn owners(root: &Path, kind: fn(&FileType) -> bool, end: &str) -> io::Result<Vec<Owner>> {
    // номер — одни цифры: «+5» и «05» — чужие
    let number = |name: &str| name.strip_suffix(end)?.parse::<i32>().ok().filter(|id| *id > 0 && format!("{id}{end}") == name);
    let mut found = Vec::new();
    for (month, folder) in entries(root, FileType::is_dir)?.into_iter().filter(|(month, _)| is_shard(month)) {
        let names = entries(&folder.path(), kind).unwrap_or_default();
        found.extend(names.iter().filter_map(|(name, _)| number(name)).map(|id| Owner { id, month: month.clone() }));
    }
    Ok(found)
}

/// Байты письма или таблицы; крупнее, чем бывают в `files`, — только начало: их чтение скажет, что такое не читает.
fn bytes_of(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(LARGE_FILE + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Картинки, письма и таблицы папки заявки: вложения — по порядку номеров, за ними файлы заметок — по имени.
fn pictures(folder: &Path) -> io::Result<Vec<Picture>> {
    let is_picture = |name: &str| Path::new(name).extension().is_some_and(|e| PICTURES.iter().any(|p| e.eq_ignore_ascii_case(p)));
    let mut found = Vec::new();
    for (name, entry) in entries(folder, FileType::is_file)?.into_iter().filter(|(name, _)| is_picture(name) || is_exact(name)) {
        let file = if is_own(&name) { Some(0) } else { attachment_id(&name) };
        // пропала между обходом и размером — её и нет
        if let (Some(file), Ok(about)) = (file, entry.metadata()) {
            found.push(Picture { file, name, size: about.len(), shot: None });
        }
    }
    found.sort_by(|a, b| (a.file == 0, a.file, &a.name).cmp(&(b.file == 0, b.file, &b.name)));
    Ok(found)
}

/// Папки или файлы (`kind`) в папке; ссылки — ни то, ни другое. Обход оборвался — ошибка: полсписка выглядело бы пропажей.
fn entries(folder: &Path, kind: fn(&FileType) -> bool) -> io::Result<Vec<(String, DirEntry)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if kind(&entry.file_type()?) {
            found.push((entry.file_name().to_string_lossy().into_owned(), entry));
        }
    }
    Ok(found)
}
