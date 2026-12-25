//! Указатель базы знаний (1.8.0): строка на заявку в одном файле рядом с данными программы — по нему `Ctrl+K` ищет во всём, что выгружено,
//! не держа базу в памяти и не открывая тысячи файлов.
//!
//! Первая строка файла — чья это база и какой версии указатель; дальше строка на файл заявки, по порядку путей; поля через табуляцию:
//! путь, отметка (время и размер файла заявки и, через «+», файла с текстом её снимков), номер, дата, статус, название, ссылка,
//! слова заявки, слова со снимков (1.12.0; порознь — чтобы видеть, чем нашлась). Номер 0 — файл не наш: искать в нём
//! нечего, а помнить о нём надо, чтобы не читать снова. Последняя строка — сколько их: нет её — файл обрезан, это не указатель.

use super::ask::listable;
use super::files::{self, TICKETS_FOLDER, is_shard, is_ticket_name, ours_props, prop};
use super::texts::{self, Owner, TEXTS_FOLDER};
use super::{read, table};
use crate::disk;
use crate::words::{SLASHES, beginnings, code, pairs, shorten, tokens};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::time::UNIX_EPOCH;

/// Файл указателя — в папке данных программы, не в базе: он выводится из неё и в GitHub не нужен.
pub const INDEX_FILE: &str = "base-index.tsv";
/// Сменилось, что и как записано в строке, — указатель собирается заново.
const VERSION: u32 = 2;
/// Файлов за раз: после каждой пачки — ход и «не остановить ли».
const BATCH: usize = 200;
/// Сколько файлов читается разом: первая сборка большой базы упирается в диск и антивирус.
const READERS: usize = 4;

/// Заявка базы, найденная по словам.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hit {
    pub id: i32,
    pub title: String,
    pub status: String,
    /// `гггг-мм-дд` — закрыта, нет — решена, нет — менялась, нет — создана; может быть пусто.
    pub date: String,
    pub url: String,
    /// Путь от корня базы через «/».
    pub file: String,
    /// Без слов на снимках не нашлась бы (1.12.0).
    pub by_picture: bool,
}

/// Что нашлось: сколько всего и первые по порядку.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub total: usize,
    pub hits: Vec<Hit>,
}

/// Сколько файлов прочитано из тех, что надо прочесть.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub read: usize,
    pub of: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refreshed {
    Same,
    Changed,
    /// Папки `tickets` в базе нет.
    NoBase,
    Stopped,
    Failed(String),
}

/// Строка указателя.
struct Line<'a> {
    file: &'a str,
    stamp: &'a str,
    id: i32,
    date: &'a str,
    status: &'a str,
    title: &'a str,
    url: &'a str,
    /// Через пробел, с пробелом впереди: слово ищется началом — « карт».
    words: &'a str,
    /// Так же — слова со снимков.
    pictures: &'a str,
}

impl<'a> Line<'a> {
    fn of(text: &'a str) -> Option<Line<'a>> {
        let fields: Vec<&str> = text.split('\t').collect();
        let [file, stamp, id, date, status, title, url, words, pictures] = fields[..] else { return None };
        Some(Line { file, stamp, id: id.parse().ok()?, date, status, title, url, words, pictures })
    }
}

fn head(dir: &Path) -> String {
    format!("TicketBoard\t{VERSION}\t{}", super::one_line(&dir.to_string_lossy()))
}

/// Начало последней строки.
const END: &str = "end\t";

/// Строки указателя по порядку; дошли до последней и число сошлось — `whole`.
struct Lines {
    lines: io::Lines<BufReader<File>>,
    count: usize,
    whole: bool,
}

impl Lines {
    /// None — указателя нет, он другой базы или другой версии.
    fn of(dir: &Path, index: &Path) -> Option<Lines> {
        let mut lines = BufReader::with_capacity(256 * 1024, File::open(index).ok()?).lines();
        (lines.next()?.ok()? == head(dir)).then_some(Lines { lines, count: 0, whole: false })
    }
}

impl Iterator for Lines {
    type Item = String;

    fn next(&mut self) -> Option<String> {
        let line = self.lines.next()?.ok()?; // не UTF-8 — дальше не читаем: файл испорчен
        if let Some(count) = line.strip_prefix(END) {
            self.whole = count == self.count.to_string();
            return None;
        }
        self.count += 1;
        Some(line)
    }
}

/// Время и размер файла.
fn stamp_of(about: &fs::Metadata) -> String {
    let time = about.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos());
    format!("{time}:{}", about.len())
}

/// Номер в начале имени файла заявки: по нему у неё файл с текстом снимков.
fn number_in(file: &str) -> Option<i32> {
    let name = file.rsplit('/').next()?;
    name[..name.bytes().take_while(u8::is_ascii_digit).count()].parse().ok()
}

/// Файлы заявок базы по порядку путей: путь от корня и отметка.
fn on_disk(dir: &Path) -> io::Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    for month in fs::read_dir(dir.join(TICKETS_FOLDER))? {
        let month = month?;
        let name = month.file_name().to_string_lossy().into_owned();
        if !is_shard(&name) || !month.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        // тексты снимков месяца — одним обходом, а не вопросом о файле на каждую заявку; папки нет — их нет
        let pictured: HashMap<String, String> = fs::read_dir(dir.join(TEXTS_FOLDER).join(&name))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| Some((f.file_name().into_string().ok()?, stamp_of(&f.metadata().ok().filter(|m| m.is_file())?))))
            .collect();
        for file in fs::read_dir(month.path())? {
            let file = file?;
            let title = file.file_name().to_string_lossy().into_owned();
            // пропал между обходом и датой — в следующий раз его и не будет
            let Ok(about) = file.metadata() else { continue };
            if about.is_file() && is_ticket_name(&title) {
                let mut stamp = stamp_of(&about);
                if let Some(texts) = number_in(&title).and_then(|id| pictured.get(&format!("{id}.md"))) {
                    stamp = format!("{stamp}+{texts}");
                }
                found.push((format!("{TICKETS_FOLDER}/{name}/{title}"), stamp));
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

/// Строка указателя по файлу заявки; чужой файл — с номером 0, чтобы не читать его каждый раз. None — не прочитался (сеть моргнула, файл
/// занят): строки о нём нет, и в следующий раз он читается снова.
fn line_of(dir: &Path, file: &str, stamp: &str) -> Option<String> {
    let empty = || Some(format!("{file}\t{stamp}\t0\t\t\t\t\t\t"));
    let Some(text) = read::checked_text(dir, file).ok()? else { return empty() };
    let Some(props) = files::props_of(&text).filter(|p| ours_props(p)) else { return empty() };
    let value = |key| read::unentity(prop(&props, key).unwrap_or(""));
    let Some(id) = value("id").parse::<i32>().ok().filter(|id| *id > 0) else { return empty() };
    let date = ["closed", "resolved", "changed", "created"].iter().find_map(|key| table::read_date(&value(key)));
    let title = value("title");
    let mut said = [title.clone(), read::description(&text)].join("\n");
    for key in ["service", "company", "creator", "executors", "participants"] {
        said.push('\n');
        said.push_str(&value(key));
    }
    for comment in read::comments(&text) {
        said.push_str(&format!("\n{}\n{}", comment.author, comment.text));
    }
    let (mut stamp, mut pictured) = (stamp, String::new());
    if let Some((own, _)) = stamp.split_once('+').filter(|_| number_in(file) == Some(id)) {
        let owner = Owner { id, month: file.split('/').nth(1)?.to_string() };
        match texts::words_of(dir, &owner) {
            Some(words) => pictured = words,
            // не прочитался — заявка находится своим текстом, а отметка без него: в следующий раз прочтётся снова
            None if read::checked_text(dir, &texts::file_of(&owner)).is_err() => stamp = own,
            None => {}
        }
    }
    let field = super::one_line;
    let day = date.map_or(String::new(), |d| d.chars().take(10).collect());
    let mut line = format!("{file}\t{stamp}\t{id}\t{day}\t{}\t{}\t{}\t", field(&value("status")), field(&title), field(&value("url")));
    let add = |line: &mut String, text: &str| {
        let words: BTreeSet<String> = beginnings(text).into_iter().collect();
        words.iter().for_each(|word| line.extend([" ", word]));
    };
    add(&mut line, &said);
    line.push('\t');
    add(&mut line, &pictured);
    Some(line)
}

/// Недописанный указатель закрытой посреди чтения программы: «base-index.tsv.xxxx.tmp».
fn is_unfinished(name: &str) -> bool {
    disk::temp_base(name).is_some_and(|base| base == INDEX_FILE)
}

/// Привести указатель `index` к папке базы `dir`: прочесть новые и изменившиеся файлы, забыть исчезнувшие. Прежний указатель читается
/// потоком и рядом пишется новый: в памяти — только пути и отметки.
pub fn refresh(dir: &Path, index: &Path, told: &mut dyn FnMut(Progress), stop: &dyn Fn() -> bool) -> Refreshed {
    if !dir.join(TICKETS_FOLDER).is_dir() {
        // сетевой диск не подключён — это не «базы нет»: прежний указатель о ней ещё знает
        return if listable(dir) { Refreshed::NoBase } else { Refreshed::Failed("папка недоступна".into()) };
    }
    if let Some(data) = index.parent() {
        disk::sweep_with(data, is_unfinished);
        // не вышло — не беда: указатель работает и так, а строку допишет следующий раз
        files::ignore_in_git(data, &format!("{INDEX_FILE}*"));
    }
    let files = match on_disk(dir) {
        Ok(files) => files,
        Err(e) => return Refreshed::Failed(e.to_string()),
    };
    let known = Lines::of(dir, index).and_then(|mut all| {
        let stamps: HashMap<String, String> =
            all.by_ref().filter_map(|l| Line::of(&l).map(|l| (l.file.to_string(), l.stamp.to_string()))).collect();
        all.whole.then_some(stamps)
    });
    let of = files.iter().filter(|(file, stamp)| known.as_ref().and_then(|k| k.get(file)) != Some(stamp)).count();
    if of == 0 && known.as_ref().is_some_and(|k| k.len() == files.len()) {
        return Refreshed::Same;
    }
    let mut build = |to: &Path| -> io::Result<()> {
        let mut out = BufWriter::new(File::create(to)?);
        writeln!(out, "{}", head(dir))?;
        let mut old = known.as_ref().and_then(|_| Lines::of(dir, index)).into_iter().flatten().peekable();
        let (mut read, mut count) = (0, 0);
        for batch in files.chunks(BATCH) {
            // прежняя строка или None — читать файл; строки прежнего идут в том же порядке, что пути
            let mut ready: Vec<Option<String>> = Vec::with_capacity(batch.len());
            for (file, stamp) in batch {
                let path = |line: &String| line.split('\t').next().unwrap_or("").to_string();
                while old.next_if(|line| path(line) < *file).is_some() {}
                let same = |line: &String| Line::of(line).is_some_and(|l| l.file == file && l.stamp == stamp);
                ready.push(old.next_if(same));
            }
            let todo: Vec<usize> = (0..batch.len()).filter(|&i| ready[i].is_none()).collect();
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let fresh = std::thread::scope(|s| {
                let part = todo.len().div_ceil(READERS).max(1);
                let threads: Vec<_> = todo
                    .chunks(part)
                    .map(|some| s.spawn(move || some.iter().map(|&i| (i, line_of(dir, &batch[i].0, &batch[i].1))).collect::<Vec<_>>()))
                    .collect();
                threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect::<Vec<_>>()
            });
            fresh.into_iter().for_each(|(i, line)| ready[i] = line);
            for line in ready.into_iter().flatten() {
                writeln!(out, "{line}")?;
                count += 1;
            }
            if !todo.is_empty() {
                read += todo.len();
                told(Progress { read, of });
            }
        }
        writeln!(out, "{END}{count}")?;
        out.flush()
    };
    match disk::write_atomic_with(index, &[], |tmp, _| build(tmp), |from, to| fs::rename(from, to), &disk::WRITE_RETRY) {
        Ok(()) => Refreshed::Changed,
        Err(e) if e.kind() == io::ErrorKind::Interrupted => Refreshed::Stopped,
        Err(e) => Refreshed::Failed(e.to_string()),
    }
}

/// Что искать по одному слову строки: началом слова заявки.
enum Needle {
    /// Как сравнивается и как написано: набранное наполовину бывает длиннее основы.
    Word(String, String),
    /// Адрес, версия, номер, путь — как написано; а «1с-бухгалтерия», «hp-1020» и путь из середины другого — и по кускам, в любом порядке.
    Code(String, Vec<Needle>),
}

impl Needle {
    fn all(token: &str) -> Vec<Needle> {
        let as_words = |text: &str| pairs(text).into_iter().map(|(w, typed)| Needle::Word(format!(" {w}"), format!(" {typed}"))).collect();
        let Some(code) = code(token) else { return as_words(token) };
        // путь — по именам в нём: «srv-01\обмен» — это «srv-01» и «обмен»; остальное — по буквам и цифрам подряд
        let path = code.contains(SLASHES);
        // (сама строка, а не код: в нём латинские двойники уже русские, и «HP» с «hp» разошлись бы)
        let pieces: Vec<Vec<Needle>> = token
            .split(|c: char| if path { SLASHES.contains(&c) } else { !c.is_alphanumeric() })
            .filter(|piece| !piece.is_empty())
            .map(|piece| if path { Needle::all(piece) } else { as_words(piece) })
            .collect();
        // кусок потерян («10», «01») или кроме чисел ничего нет — по кускам нашлось бы не то
        let named = pieces.iter().all(|p| !p.is_empty())
            && pieces.iter().flatten().any(|n| matches!(n, Needle::Word(w, _) if w.trim().chars().all(char::is_alphabetic)));
        vec![Needle::Code(format!(" {}", shorten(&code)), if named { pieces.into_iter().flatten().collect() } else { Vec::new() })]
    }

    fn is_in(&self, words: &str) -> bool {
        match self {
            Needle::Word(w, typed) => words.contains(w) || words.contains(typed),
            Needle::Code(code, parts) => words.contains(code) || !parts.is_empty() && parts.iter().all(|p| p.is_in(words)),
        }
    }
}

/// Место в списке, больший — выше: спрошенная по номеру, слов в названии, своим текстом, дата, номер.
type Rank = (bool, usize, bool, String, i32);

/// Заявки со всеми словами строки, первые `limit`; `number` — заявка с этим номером первой. None — указателя этой базы ещё нет.
pub fn find(dir: &Path, index: &Path, line: &str, number: Option<i32>, limit: usize) -> Option<Found> {
    let mut all = Lines::of(dir, index)?;
    let needles: Vec<Needle> = tokens(line).flat_map(Needle::all).collect();
    let mut found = Found::default();
    if needles.is_empty() && number.is_none() {
        return Some(found);
    }
    // порядок: сама заявка с этим номером, слова в названии, своим текстом раньше, чем по снимкам, новее, больший номер
    let mut best: Vec<(Rank, Hit)> = Vec::new();
    let mut seen = HashSet::new();
    for text in all.by_ref() {
        let Some(l) = Line::of(&text) else { continue };
        // второй файл той же заявки (слияние git оставило оба): заявка — по последнему в порядке месяцев, прежний не в счёт
        if seen.remove(&l.id) {
            found.total -= 1;
            best.retain(|(_, hit)| hit.id != l.id);
        }
        let mine = number == Some(l.id);
        let by_picture = !mine && !needles.iter().all(|n| n.is_in(l.words));
        if !mine && (needles.is_empty() || by_picture && !needles.iter().all(|n| n.is_in(l.words) || n.is_in(l.pictures))) {
            continue;
        }
        seen.insert(l.id);
        found.total += 1;
        let title = beginnings(l.title).into_iter().fold(String::new(), |all, w| all + " " + &w);
        let rank = (mine, needles.iter().filter(|n| n.is_in(&title)).count(), !by_picture, l.date.to_string(), l.id);
        // хуже худшего из набранных — не нужна
        if best.len() == limit && best.last().is_some_and(|(worst, _)| *worst >= rank) {
            continue;
        }
        let at = best.partition_point(|(r, _)| *r > rank);
        let own = str::to_string;
        best.insert(
            at,
            (
                rank,
                Hit {
                    id: l.id,
                    title: own(l.title),
                    status: own(l.status),
                    date: own(l.date),
                    url: own(l.url),
                    file: own(l.file),
                    by_picture,
                },
            ),
        );
        best.truncate(limit);
    }
    if !all.whole {
        return None; // обрезан: соберётся заново
    }
    found.hits = best.into_iter().map(|(_, hit)| hit).collect();
    Some(found)
}
