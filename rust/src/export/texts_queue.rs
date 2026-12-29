//! Очередь снимков (1.12.0): что в базе ещё не прочитано и сколько прочесть за заход.
//! Памяти между заходами нет: прочитанное — то, что записано в файлах `texts`, поэтому прерванное продолжается само. Картинка, папка или
//! файл, что не прочитались, — это «не знаю», а не «пропали»: записанное о них остаётся.

use super::files::{FILES_FOLDER, NO_DATE_FOLDER, attachment_id, is_shard};
use super::read;
use super::texts::{Owner, Shot, TEXTS_FOLDER, file_of, format, parse};
use crate::disk::write_atomic;
use crate::ocr::{Failure, Reader};
use std::cmp::Reverse;
use std::fs::{self, DirEntry, File, FileType};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "jfif", "bmp", "gif", "webp"];

/// Сколько снимков и времени — одному заходу: остальное дочитают следующие.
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
    /// Снимков в базе и сколько из них разобрано (и те, где текста нет или что не читаются).
    pub total: usize,
    pub done: usize,
    /// Сколько из `total` — письма (1.15.0).
    // ponytail: заготовка — всегда ноль
    pub letters: usize,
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
        out.done += ticket.pictures.iter().filter(|p| p.done()).count();
        // готовых заявок тысячи: их тексты в памяти не держим
        if ticket.has_news() {
            tickets.push(ticket);
        }
    }
    if out.done < out.total
        && let Err(problem) = (reader.ready)()
    {
        return Outcome { problem, ..out };
    }
    tickets.sort_by_cached_key(|t| turn(&t.owner, first));
    // срок — самому чтению: обход базы на медленном сетевом диске иначе съедал бы его каждым заходом
    let start = Instant::now();
    for ticket in &mut tickets {
        if stop() {
            break;
        }
        // порция или время вышли — новых картинок нет, а пропавшие и переименованные в файлах остальных заявок всё равно правятся
        let more = |read: usize| out.read + read < budget.pictures && start.elapsed() < budget.time && !stop();
        let (read, went) = ticket.read(dir, reader, &more);
        let saved = ticket.save(dir);
        out.read += read;
        out.done += if saved.is_ok() { read } else { 0 };
        if let Err(problem) = saved.and(went) {
            return Outcome { problem, ..out };
        }
    }
    out
}

/// Место заявки в очереди: по порядку доски, остальные — с новых месяцев, в месяце — с больших номеров.
fn turn(owner: &Owner, first: &[i32]) -> impl Ord + use<> {
    let on_board = first.iter().position(|id| *id == owner.id).unwrap_or(first.len());
    (on_board, owner.month == NO_DATE_FOLDER, Reverse(owner.month.clone()), Reverse(owner.id))
}

/// Картинка на диске и что о ней записано. Запись другого размера — о прежней картинке: лежит, пока не прочитана новая.
struct Picture {
    file: i32,
    name: String,
    size: u64,
    shot: Option<Shot>,
}

impl Picture {
    fn done(&self) -> bool {
        self.shot.as_ref().is_some_and(|shot| shot.size == self.size)
    }

    /// Найти свою запись: переименованную — по номеру и размеру, изменившуюся — по имени. Номер бывает и у двух файлов
    /// («5 — a — копия.png» Проводника), поэтому из подходящих по размеру — та, где и имя то же.
    fn recall(&mut self, shots: &[Shot]) {
        let same = |shot: &Shot| (shot.file, shot.size) == (self.file, self.size);
        let known = shots.iter().filter(|s| same(s) || s.name == self.name).max_by_key(|s| (same(s), s.name == self.name));
        self.shot = known.map(|shot| Shot { name: self.name.clone(), ..shot.clone() });
    }
}

/// Заявка: её картинки по порядку номеров и что лежит в её файле. Новости видны по снимкам, а не по тексту: собрать тексты всей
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

    /// Прочесть непрочитанное, пока `more` от числа прочитанных здесь говорит «ещё»: сколько прочитано; ошибка — сломалось само чтение.
    fn read(&mut self, dir: &Path, reader: &Reader, more: &dyn Fn(usize) -> bool) -> (usize, Result<(), String>) {
        let folder = folder_of(dir, &self.owner);
        let mut read = 0;
        for picture in self.pictures.iter_mut().filter(|p| !p.done()) {
            if !more(read) {
                break;
            }
            let path = folder.join(&picture.name);
            let lines = match (reader.read)(&path) {
                Ok(lines) => Ok(lines),
                // пропала или занята другой программой: снимок ни при чём, прочтётся следующим заходом
                Err(_) if File::open(&path).is_err() => continue,
                Err(Failure::Picture(why)) => Err(why),
                Err(Failure::Reader(why)) => return (read, Err(why)),
            };
            picture.shot = Some(Shot { file: picture.file, name: picture.name.clone(), size: picture.size, lines });
            read += 1;
        }
        (read, Ok(()))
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

/// Картинки папки заявки по порядку номеров.
fn pictures(folder: &Path) -> io::Result<Vec<Picture>> {
    let is_picture = |name: &str| Path::new(name).extension().is_some_and(|e| PICTURES.iter().any(|p| e.eq_ignore_ascii_case(p)));
    let mut found = Vec::new();
    for (name, entry) in entries(folder, FileType::is_file)?.into_iter().filter(|(name, _)| is_picture(name)) {
        // пропала между обходом и размером — её и нет
        if let (Some(file), Ok(about)) = (attachment_id(&name), entry.metadata()) {
            found.push(Picture { file, name, size: about.len(), shot: None });
        }
    }
    found.sort_by(|a, b| (a.file, &a.name).cmp(&(b.file, &b.name)));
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
