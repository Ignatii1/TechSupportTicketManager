//! Запросы для консоли 1С (1.21.0): шаблоны лежат в базе (`queries/*.md`) — имён объектов 1С в программе нет. Карточка подставляет в шаблон номера
//! заявки, человек выполняет запрос в консоли, а её ответ возвращается заметкой. Сама программа в 1С не ходит.

use crate::board::plural;
use crate::export::{cut_at_word, one_line, read};
use crate::marking::{self, Number};
use crate::pages::{fence, page, stem};
use crate::rules::fold;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

/// Папка шаблонов в базе.
pub const FOLDER: &str = "queries";

// ---------- номера заявки ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Orders,
    Packages,
    Codes,
    Documents,
}

impl Kind {
    const ALL: [Kind; 4] = [Kind::Orders, Kind::Packages, Kind::Codes, Kind::Documents];

    /// Как вид назван в подстановке: «{коды}».
    fn word(self) -> &'static str {
        match self {
            Kind::Orders => "заказы",
            Kind::Packages => "упаковки",
            Kind::Codes => "коды",
            Kind::Documents => "документы",
        }
    }

    /// «3 кода».
    pub fn counted(self, n: usize) -> String {
        let (one, few, many) = match self {
            Kind::Orders => ("заказ", "заказа", "заказов"),
            Kind::Packages => ("упаковка", "упаковки", "упаковок"),
            Kind::Codes => ("код", "кода", "кодов"),
            Kind::Documents => ("документ", "документа", "документов"),
        };
        format!("{n} {}", plural(n as i64, one, few, many))
    }

    /// Чего нет в карточке: «номера документа».
    pub fn missing(self) -> &'static str {
        match self {
            Kind::Orders => "номера заказа",
            Kind::Packages => "упаковки",
            Kind::Codes => "кода маркировки",
            Kind::Documents => "номера документа",
        }
    }
}

/// Больше номеров одного вида в запрос не идёт: в приложенных таблицах их бывают тысячи, а консоль такого не выполнит.
pub const MOST_NUMBERS: usize = 200;

/// Номера карточки, каждый вид — по порядку и без повторов.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    orders: Vec<String>,
    packages: Vec<String>,
    codes: Vec<String>,
    documents: Vec<String>,
}

impl Numbers {
    pub fn of(text: &str) -> Numbers {
        let mut found = Numbers { documents: documents(text), ..Numbers::default() };
        for number in marking::numbers(text) {
            match number {
                Number::Order(order) => found.orders.push(order),
                Number::Package(package) => found.packages.push(package),
                Number::Code(code) => found.codes.push(code),
            }
        }
        found
    }

    fn all(&self, kind: Kind) -> &[String] {
        match kind {
            Kind::Orders => &self.orders,
            Kind::Packages => &self.packages,
            Kind::Codes => &self.codes,
            Kind::Documents => &self.documents,
        }
    }

    /// Первые `MOST_NUMBERS`.
    pub fn of_kind(&self, kind: Kind) -> &[String] {
        let all = self.all(kind);
        &all[..all.len().min(MOST_NUMBERS)]
    }

    /// «3 кода»; взяты не все — «первые 200 кодов».
    pub fn counted(&self, kind: Kind) -> String {
        let first = if self.all(kind).len() > MOST_NUMBERS { "первые " } else { "" };
        first.to_string() + &kind.counted(self.of_kind(kind).len())
    }

    /// Номера строками, каждого вида — на один больше, чем пойдёт в запрос: по лишнему видно, что взяты не все. Прочитанное снова — то же.
    pub fn sample(&self) -> String {
        let first = |kind| self.all(kind).iter().take(MOST_NUMBERS + 1).map(String::as_str);
        Kind::ALL.into_iter().flat_map(first).collect::<Vec<_>>().join("\n")
    }
}

/// Номера документов 1С в тексте: 9–11 цифр с нулём впереди или 2–4 заглавные буквы и 6–9 цифр («ХИ123456», «ХИПМ-0220291»). Не они — заказы,
/// упаковки и коды (их знает `marking`) и номера контейнеров.
// ponytail: БИК и ИНН с нулём впереди сойдут за документ — запрос просто ничего по ним не найдёт
pub fn documents(text: &str) -> Vec<String> {
    let text: Vec<char> = text.chars().collect();
    let (mut found, mut seen, mut at) = (Vec::new(), HashSet::new(), 0);
    while at < text.len() {
        if let Some((_, end)) = marking::number_at(&text, at) {
            at = end;
        } else if let Some((number, end)) = document_at(&text, at) {
            if seen.insert(number.clone()) {
                found.push(number);
            }
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

fn document_at(text: &[char], at: usize) -> Option<(String, usize)> {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    if at > 0 && (part(text[at - 1]) || text[at - 1] == '-') {
        return None;
    }
    // доля числа: «0.012345678»; а «000198814,000198815» — два номера
    let before = text[..at].iter().rev().skip(1).take_while(|c| c.is_ascii_digit()).count();
    if (1..=3).contains(&before) && matches!(text[at - 1], '.' | ',') {
        return None;
    }
    let letters = marking::run(text, at, |c| c.is_uppercase());
    let from = at + letters + usize::from(text.get(at + letters) == Some(&'-'));
    let digits = marking::run(text, from, |c| c.is_ascii_digit());
    let end = from + digits;
    let fits = match letters {
        0 => (9..=11).contains(&digits) && text[at] == '0',
        2..=4 => (6..=9).contains(&digits),
        _ => false,
    };
    let container = letters == 4 && digits == 7 && text[at..at + 4].iter().all(char::is_ascii_uppercase);
    let goes_on = text.get(end).is_some_and(|&c| part(c) || c == '-' && text.get(end + 1).is_some_and(|&c| part(c)));
    if !fits || container || goes_on || marking::run(text, from, |c| c == '0') == digits {
        return None;
    }
    let mut number = text[at..end].to_vec();
    // латинская буква среди кириллицы — раскладка не та
    if number.iter().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        number.iter_mut().for_each(|c| *c = marking::cyrillic(*c));
    }
    Some((number.into_iter().collect(), end))
}

// ---------- шаблон ----------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// Путь от корня базы.
    pub file: String,
    /// Запрос только для этой заявки: её номером начинается имя файла.
    pub ticket: Option<i32>,
    pub title: String,
    /// Слова перед запросом — одной строкой.
    pub about: String,
    pub text: String,
}

/// Сколько знаков названия и слов видно в карточке.
const TITLE: usize = 120;
const ABOUT: usize = 300;

/// Шаблон из файла: заголовок, слова и первый огороженный код; кода нет — это не шаблон.
pub fn query(file: &str, text: &str) -> Option<Query> {
    let mut lines = text.lines();
    let before: Vec<&str> = lines.by_ref().take_while(|line| !fence(line)).collect();
    let code: Vec<&str> = lines.take_while(|line| !fence(line)).collect();
    let code = code.join("\n").trim_matches('\n').to_string();
    if code.trim().is_empty() {
        return None;
    }
    let page = page(file, &before.join("\n"));
    let short = |text: &str, most: usize| cut_at_word(&one_line(text), most);
    let about: Vec<&str> = page.sections.iter().flat_map(|s| [s.head.as_str(), s.text.as_str()]).filter(|part| !part.is_empty()).collect();
    Some(Query {
        file: file.to_string(),
        ticket: ticket_of(stem(file)),
        title: short(&page.title, TITLE),
        about: short(&about.join(" "), ABOUT),
        text: code,
    })
}

/// Номер заявки, которым начинается имя; короче пяти цифр — порядковый номер файла, длиннее семи — дата.
fn ticket_of(name: &str) -> Option<i32> {
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    let goes_on = name[digits..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    ((5..=7).contains(&digits) && !goes_on).then(|| name[..digits].parse().ok())?
}

/// Длиннее подстановок не бывает: незакрытая скобка не заставит читать дальше.
const PLACEHOLDER: usize = 200;

/// Кусок запроса.
enum Piece<'a> {
    Text(&'a str),
    /// «{коды}» — список строк для `В (…)`.
    List(Kind),
    /// «{коды ПОДОБНО Поле}» — поле начинается с одного из номеров.
    Begins(Kind, &'a str),
}

/// Запрос по кускам. Фигурные скобки с другими словами — текст: у запросов для СКД они свои.
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let (mut pieces, mut rest, mut from) = (Vec::new(), text, 0);
    while let Some(open) = rest[from..].find('{').map(|i| from + i) {
        let close = rest[open..].char_indices().take(PLACEHOLDER).find(|(_, c)| *c == '}').map(|(i, _)| open + i);
        let known = close.and_then(|close| Some((placeholder(&rest[open + 1..close])?, close + 1)));
        match known {
            Some((piece, end)) => {
                pieces.extend([Piece::Text(&rest[..open]), piece]);
                (rest, from) = (&rest[end..], 0);
            }
            None => from = open + 1,
        }
    }
    pieces.push(Piece::Text(rest));
    pieces
}

fn placeholder(inner: &str) -> Option<Piece<'_>> {
    let inner = inner.trim();
    let word = inner.split_whitespace().next()?;
    let kind = Kind::ALL.into_iter().find(|kind| kind.word() == word.to_lowercase())?;
    let rest = inner[word.len()..].trim_start();
    if rest.is_empty() {
        return Some(Piece::List(kind));
    }
    let like = rest.split_whitespace().next().filter(|word| word.to_uppercase() == "ПОДОБНО")?;
    let field = rest[like.len()..].trim();
    (!field.is_empty() && !field.contains(char::is_whitespace)).then_some(Piece::Begins(kind, field))
}

/// Строка языка запросов.
fn literal(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// «Поле начинается с этого номера»: знаки образца в нём — просто знаки.
fn begins(field: &str, number: &str) -> String {
    let mut pattern = String::new();
    for c in number.chars() {
        if "%_[]^~".contains(c) {
            pattern.push('~');
        }
        pattern.push(c);
    }
    format!("{field} ПОДОБНО {} СПЕЦСИМВОЛ \"~\"", literal(&(pattern + "%")))
}

impl Query {
    /// Какие номера нужны запросу.
    pub fn kinds(&self) -> Vec<Kind> {
        let mut kinds = Vec::new();
        for piece in pieces(&self.text) {
            if let Piece::List(kind) | Piece::Begins(kind, _) = piece
                && !kinds.contains(&kind)
            {
                kinds.push(kind);
            }
        }
        kinds
    }

    fn lacks(&self, numbers: &Numbers) -> Vec<Kind> {
        self.kinds().into_iter().filter(|kind| numbers.of_kind(*kind).is_empty()).collect()
    }

    /// Запрос с номерами; Err — каких в карточке нет.
    // ponytail: сколько номеров, столько и строк в списке; тысячи кодов в одной заявке не встречались
    pub fn filled(&self, numbers: &Numbers) -> Result<String, Vec<Kind>> {
        let lacks = self.lacks(numbers);
        if !lacks.is_empty() {
            return Err(lacks);
        }
        let joined =
            |kind: Kind, one: &dyn Fn(&String) -> String, by: &str| numbers.of_kind(kind).iter().map(one).collect::<Vec<_>>().join(by);
        let filled = pieces(&self.text).into_iter().map(|piece| match piece {
            Piece::Text(text) => text.to_string(),
            Piece::List(kind) => joined(kind, &|n| literal(n), ", "),
            Piece::Begins(kind, field) => format!("({})", joined(kind, &|n| begins(field, n), " ИЛИ ")),
        });
        Ok(filled.collect())
    }
}

/// Запросы к карточке: свои, этой заявки, — раньше и всегда; общие — если все их номера в ней есть.
pub fn fitting<'a>(queries: &'a [Query], ticket: Option<i32>, numbers: &Numbers) -> Vec<&'a Query> {
    let common = |q: &Query| q.ticket.is_none() && !q.kinds().is_empty() && q.lacks(numbers).is_empty();
    let own = |q: &Query| q.ticket.is_some() && q.ticket == ticket;
    let mut fitting: Vec<&Query> = queries.iter().filter(|q| own(q) || common(q)).collect();
    fitting.sort_by_cached_key(|q| (!own(q), fold(&q.title), q.file.clone()));
    fitting
}

// ---------- папка базы ----------

/// Больше — не запрос: файлы приезжают по git, а читаются к каждой карточке.
const MOST_BYTES: u64 = 64 * 1024;

/// Файлы шаблонов: имя и сведения о файле. На «_» и «.» — служебные.
fn files(dir: &Path) -> Vec<(String, fs::Metadata)> {
    let ours = |name: &str| name.ends_with(".md") && !name.starts_with(['_', '.']);
    let mut files: Vec<(String, fs::Metadata)> = fs::read_dir(dir.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.file_name().to_string_lossy().into_owned(), entry.metadata().ok()?)))
        .filter(|(name, meta)| ours(name) && meta.is_file() && meta.len() <= MOST_BYTES)
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

pub fn look(dir: &Path) -> Vec<Query> {
    let read = |(name, _): (String, fs::Metadata)| {
        let file = format!("{FOLDER}/{name}");
        query(&file, &read::text(dir, &file)?)
    };
    files(dir).into_iter().filter_map(read).collect()
}

/// Каковы файлы шаблонов сейчас: сменится — их пора прочесть снова.
pub type State = Vec<(String, u64, Option<SystemTime>)>;

pub fn state(dir: &Path) -> State {
    files(dir).into_iter().map(|(name, meta)| (name, meta.len(), meta.modified().ok())).collect()
}

// ---------- ответ консоли ----------

/// Чем начинается заметка с ответом.
pub const ANSWER: &str = "Ответ 1С";

/// Сколько строк и знаков ответа уходит в заметку: она живёт в tickets.json.
const MOST_ROWS: usize = 200;
const MOST_CHARS: usize = 20_000;

/// Заметка из ответа, скопированного в консоли: ячейки — через « | », коды — без криптохвоста (`marking::without_tails`). Строк нет — None.
pub fn answer(title: &str, text: &str) -> Option<String> {
    let row = |line: &str| marking::without_tails(line).trim_end().split('\t').map(str::trim).collect::<Vec<_>>().join(" | ");
    let rows: Vec<String> = text.lines().filter(|line| !line.trim().is_empty()).map(row).collect();
    let (mut said, mut size) = (Vec::new(), 0);
    for row in rows.iter().take(MOST_ROWS) {
        size += row.chars().count();
        if size > MOST_CHARS {
            break;
        }
        said.push(row.clone());
    }
    if said.is_empty() {
        // одна строка длиннее предела — её начало
        said.push(rows.first()?.chars().take(MOST_CHARS).chain(['…']).collect());
    }
    if let more @ 1.. = rows.len() - said.len() {
        let (rows, went) = (plural(more as i64, "строка", "строки", "строк"), plural(more as i64, "вошла", "вошли", "вошло"));
        said.push(format!("…и ещё {more} {rows} не {went} — сузьте запрос"));
    }
    let head = if title.is_empty() { ANSWER.to_string() } else { format!("{ANSWER}: {title}") };
    Some(format!("{head}\n{}", said.join("\n")))
}

/// В буфере ещё сам запрос, а не ответ: первая строка не из комментариев начинается с «ВЫБРАТЬ». С табуляцией внутри — это уже ячейки.
pub fn is_query(text: &str) -> bool {
    let first = text.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with("//")).unwrap_or_default();
    let word = first.split_whitespace().next().unwrap_or_default().to_uppercase();
    !first.contains('\t') && (word == "ВЫБРАТЬ" || word == "SELECT")
}
