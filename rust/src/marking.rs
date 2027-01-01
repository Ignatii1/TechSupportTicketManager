//! Маркировка (1.16.0): номера заказов, упаковок и кодов в тексте заявки, один вопрос системе маркировки и сводка её ответа.

use crate::intraservice::{self as is, charset, html::page_text, redact};
use crate::search::thousands;
use base64::Engine;
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::time::Duration;

// ---------------------------------------------------------------------------------------------------------------------
// Номера в тексте
// ---------------------------------------------------------------------------------------------------------------------

/// Номер из заявки, уже приведённый к виду, в котором его знает сервер.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Number {
    Order(String),
    Package(String),
    Code(String),
}

/// Номера в тексте — по порядку, без повторов.
pub fn numbers(text: &str) -> Vec<Number> {
    let text: Vec<char> = text.chars().collect();
    let (mut found, mut seen, mut at) = (Vec::new(), HashSet::new(), 0);
    while at < text.len() {
        match number_at(&text, at) {
            Some((number, end)) => {
                if seen.insert(number.clone()) {
                    found.push(number);
                }
                at = end;
            }
            None => at += 1,
        }
    }
    found
}

/// Номер, который начинается здесь, и где он кончился.
pub(crate) fn number_at(text: &[char], at: usize) -> Option<(Number, usize)> {
    code_at(text, at).or_else(|| package_at(text, at)).or_else(|| order_at(text, at))
}

/// Сколько знаков подряд с `at` подходят.
pub(crate) fn run(text: &[char], at: usize, fits: impl Fn(char) -> bool) -> usize {
    text[at.min(text.len())..].iter().take_while(|&&c| fits(c)).count()
}

/// Серийный номер в коде — 20 знаков, изредка 13.
const SERIAL: usize = 20;
const SHORT_SERIAL: usize = 13;
/// Код без серийного номера: «01», GTIN, «21».
const HEAD: usize = 18;

/// Начало кода: «01», GTIN с верной контрольной цифрой и «21»; «(01)…(21)» — то же. GTIN и где начинается серийный номер.
fn head_at(text: &[char], at: usize) -> Option<(String, usize)> {
    let brackets = text.get(at) == Some(&'(');
    let mark = |mark: &str, at: usize| {
        let mark = if brackets { format!("({mark})") } else { mark.to_string() };
        text.get(at..)?.iter().copied().take(mark.len()).eq(mark.chars()).then_some(at + mark.len())
    };
    // в скобках пишут для человека — и с пробелами между полями
    let skip = |at: usize| if brackets { at + run(text, at, |c| c == ' ') } else { at };
    let from = skip(mark("01", at)?);
    let gtin = text.get(from..from + 14).filter(|part| part.iter().all(char::is_ascii_digit))?;
    let serial = skip(mark("21", skip(from + 14))?);
    let digit = |i: usize| gtin[i] as u32 - '0' as u32;
    let sum: u32 = (0..13).map(|i| digit(i) * if i % 2 == 0 { 3 } else { 1 }).sum();
    (digit(13) == (10 - sum % 10) % 10).then(|| (gtin.iter().collect(), serial))
}

/// Код и где он кончился. За ним вплотную пишут кавычки, запятые и следующий код, а в нём самом бывают любые печатные знаки — поэтому длина
/// серийного номера известна заранее, а не ищется.
fn code_at(text: &[char], at: usize) -> Option<(Number, usize)> {
    let (gtin, from) = head_at(text, at)?;
    let signs = run(&text[..text.len().min(from + SERIAL)], from, |c| c.is_ascii_graphic());
    let len = match signs {
        SERIAL if !(SHORT_SERIAL..SERIAL).any(|k| head_at(text, from + k).is_some()) => SERIAL,
        SHORT_SERIAL.. => SHORT_SERIAL,
        _ => return None,
    };
    let serial: String = text[from..from + len].iter().collect();
    Some((Number::Code(format!("01{gtin}21{serial}")), from + len))
}

/// Код из ответа — таким, каким его пишут в заявке: без разделителя впереди (GS) и без криптохвоста.
fn bare(sent: &str) -> &str {
    let code = sent.trim_start_matches(GS);
    let start: Vec<char> = code.chars().take(HEAD).collect();
    if head_at(&start, 0) != Some((start.iter().skip(2).take(14).collect(), HEAD)) {
        return sent;
    }
    match code.split(GS).next() {
        Some(part) if part.len() >= HEAD + SHORT_SERIAL => part.char_indices().nth(HEAD + SERIAL).map_or(part, |(end, _)| &part[..end]),
        _ => sent,
    }
}

/// Строка, где у каждого кода остались GTIN и серийный номер, а криптохвост срезан: код целиком — уже секрет. Где код ни стоял бы — в кавычках, в
/// скобках GS1, после слов — и с разделителем, и без него.
// ponytail: серийный номер короче 20 знаков, а разделитель буфер потерял — начало хвоста сойдёт за номер (до 20 знаков); целым код не будет и так
pub(crate) fn without_tails(line: &str) -> String {
    let text: Vec<char> = line.chars().collect();
    let tail = |c: char| c.is_ascii_alphanumeric() || "+/=()".contains(c);
    let (mut said, mut at) = (String::new(), 0);
    while at < text.len() {
        let Some((_, from)) = head_at(&text, at) else {
            said.extend(Some(text[at]).filter(|c| *c != GS));
            at += 1;
            continue;
        };
        let end = from + run(&text[..text.len().min(from + SERIAL)], from, |c| c.is_ascii_graphic());
        said.extend(&text[at..end]);
        // вплотную бывает и следующий код
        let stop = (end..text.len()).find(|&i| parts(text[i]) || head_at(&text, i).is_some()).unwrap_or(text.len());
        // есть разделитель — всё до конца слова хвост, какие бы знаки в нём ни были
        at = if text[end..stop].contains(&GS) { stop } else { end + run(&text[..stop], end, tail) };
        while let Some((gap, field)) = field_at(&text, at) {
            said.extend(text[at..gap].iter().filter(|c| **c != GS));
            at = field;
        }
    }
    said
}

/// Чем кончается слово: пробел, кавычка, знак между значениями.
fn parts(c: char) -> bool {
    c.is_whitespace() || "\"'«»;,|".contains(c)
}

/// Поле хвоста, что стоит за кодом отдельно — через пробел или в соседней ячейке: «91EE06», «(92) подпись». Где кончается промежуток и где — поле.
fn field_at(text: &[char], at: usize) -> Option<(usize, usize)> {
    let gap = |at: usize| at + run(text, at, |c| c == ' ' || c == '|' || c == GS);
    let word = |at: usize| at + run(text, at, |c| !parts(c) && c != GS);
    let (from, to) = (gap(at), word(gap(at)));
    let bare: String = text[from..to].iter().filter(|c| !"()".contains(**c)).collect();
    let signs = bare.chars().all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c));
    match (bare.get(..2)?, bare.len()) {
        // номер поля отдельно, значение — следующим словом
        ("91" | "92" | "93", 2) if text[from] == '(' => Some((from, word(gap(to)))),
        ("91" | "93", 6) | ("92", 20..) if signs => Some((from, to)),
        _ => None,
    }
}

/// Разделитель полей GS1.
const GS: char = '\u{1d}';

/// Упаковка: «00», ещё 20 цифр и 2–3 латинские буквы или цифры; регистр — как написан.
fn package_at(text: &[char], at: usize) -> Option<(Number, usize)> {
    let latin = |c: char| c.is_ascii_alphanumeric();
    if !text[at..].starts_with(&['0', '0']) || at > 0 && latin(text[at - 1]) {
        return None;
    }
    // дальше 26 не смотрим: длиннее 25 — уже не она
    let len = run(&text[..text.len().min(at + 26)], at, latin);
    // одни нули — образец, а не упаковка; так же и заказ ниже
    let whole = matches!(len, 24 | 25) && run(text, at, |c| c.is_ascii_digit()) >= 22 && run(text, at, |c| c == '0') < 22;
    whole.then(|| (Number::Package(text[at..at + len].iter().collect()), at + len))
}

/// Заказ «буквы+цифры-ВИД-год» или «WMS+цифры»: не часть слова или числа длиннее.
fn order_at(text: &[char], at: usize) -> Option<(Number, usize)> {
    let glued = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    if at > 0 && glued(text[at - 1]) {
        return None;
    }
    let letter = |c: char| matches!(c, 'А'..='я' | 'Ё' | 'ё') || c.is_ascii_alphabetic();
    let digit = |c: char| c.is_ascii_digit();
    let ends = |end: usize| !text.get(end).is_some_and(|&c| glued(c));
    let letters = run(text, at, letter);
    let digits = run(text, at + letters, digit);
    let head = at + letters + digits;
    if run(text, at + letters, |c| c == '0') == digits {
        return None;
    }

    let warehouse = letters == 3 && text[at..at + 3].iter().map(char::to_ascii_uppercase).eq("WMS".chars());
    if warehouse && (8..=12).contains(&digits) && ends(head) {
        return Some((Number::Order(format!("WMS{}", text[at + 3..head].iter().collect::<String>())), head));
    }
    if letters > 4 || !(5..=11).contains(&digits) {
        return None;
    }
    // тире с пробелами вокруг; перевод строки — не пробел
    let dash = |from: usize| {
        let space = |c: char| matches!(c, ' ' | '\t' | '\u{A0}');
        let dash = from + run(text, from, space);
        matches!(text.get(dash), Some('-' | '–' | '—')).then(|| dash + 1 + run(text, dash + 1, space))
    };
    let kind = dash(head)?;
    let kinds = run(text, kind, letter);
    let year = dash(kind + kinds)?;
    let end = year + 2;
    if !(3..=8).contains(&kinds) || run(text, year, digit) != 2 || !ends(end) {
        return None;
    }
    let part = |from: usize, to: usize| text[from..to].iter().flat_map(|c| c.to_uppercase()).map(cyrillic).collect::<String>();
    let number = format!("{}-{}-{}", part(at, head), part(kind, kind + kinds), part(year, end));
    Some((Number::Order(number), end))
}

/// Латинская буква, что на вид кириллическая, — кириллицей: раскладка не та, а сервер знает только одну.
pub(crate) fn cyrillic(c: char) -> char {
    "ABCEHKMOPTX".chars().zip("АВСЕНКМОРТХ".chars()).find(|(latin, _)| *latin == c).map_or(c, |(_, cyrillic)| cyrillic)
}

// ---------------------------------------------------------------------------------------------------------------------
// Ответ и сводка
// ---------------------------------------------------------------------------------------------------------------------

/// Глубже вложенный ответ не читаем.
const DEPTH: usize = 64;
/// Сколько знаков слов сервера показываем и из скольких байт ответа их берём.
const SAID: usize = 500;
const SAID_FROM: usize = 256 * 1024;

/// Сколько упаковок и кодов внутри упаковки, на любой глубине.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    pub packages: usize,
    pub codes: usize,
}

/// Ответ системы маркировки, посчитанный.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// Слова сервера, если он ответил ими, а не данными: одна строка, не больше 500 знаков.
    pub said: String,
    pub order: Option<String>,
    pub date: Option<String>,
    pub goods: usize,
    pub packages: HashMap<String, Inside>,
    pub codes: HashSet<String>,
    /// Коды, которые не прочитались: в счёт идут, искать в них нечего.
    pub unread: usize,
}

/// Json с полями в том порядке, в каком их прислали (`Value` без лишней зависимости их сортирует): слова — по порядку.
enum Node {
    Text(String),
    List(Vec<Node>),
    Object(Vec<(String, Node)>),
    Other,
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Node, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Node;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("json")
            }
            fn visit_str<E>(self, text: &str) -> Result<Node, E> {
                Ok(Node::Text(text.into()))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_unit<E>(self) -> Result<Node, E> {
                Ok(Node::Other)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Node, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = seq.next_element()? {
                    list.push(item);
                }
                Ok(Node::List(list))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Node::Object(fields))
            }
        }
        from.deserialize_any(Any)
    }
}

/// Обход дерева: считает в `answer`, по пути собирает слова на случай, если данных не окажется.
#[derive(Default)]
struct Walk {
    answer: Answer,
    data: bool,
    words: Vec<String>,
    /// Сколько упаковок и кодов пройдено: разность до и после объекта — что у него внутри.
    passed: Inside,
}

impl Walk {
    fn node(&mut self, node: Node, depth: usize) -> Result<(), String> {
        if depth > DEPTH && matches!(node, Node::List(_) | Node::Object(_)) {
            return Err(too_deep());
        }
        match node {
            Node::Text(text) if !text.trim().is_empty() => self.words.push(text),
            Node::Text(_) | Node::Other => {}
            Node::List(list) => {
                for item in list {
                    self.node(item, depth + 1)?;
                }
            }
            Node::Object(fields) => {
                let (before, mut number) = (self.passed, None);
                for (name, value) in fields {
                    match (name.as_str(), value) {
                        ("PckgNo", Node::Text(text)) if !text.trim().is_empty() => number = Some(text),
                        ("OrderNo", Node::Text(text)) if depth == 1 => (self.answer.order, self.data) = (Some(text), true),
                        ("Date", Node::Text(text)) if depth == 1 => self.answer.date = Some(text),
                        ("goods", Node::List(list)) => {
                            (self.answer.goods, self.data) = (self.answer.goods + list.len(), true);
                            self.node(Node::List(list), depth + 1)?;
                        }
                        ("markingCodes", Node::List(list)) => {
                            self.data = true;
                            // коды — строки списка; остальное в нём обходим как всё дерево
                            if depth >= DEPTH {
                                return Err(too_deep());
                            }
                            for item in list {
                                match item {
                                    Node::Text(sent) => self.code(&sent),
                                    other => self.node(other, depth + 2)?,
                                }
                            }
                        }
                        (_, value) => self.node(value, depth + 1)?,
                    }
                }
                if let Some(number) = number {
                    let inside = self.answer.packages.entry(number).or_default();
                    inside.packages += self.passed.packages - before.packages;
                    inside.codes += self.passed.codes - before.codes;
                    self.passed.packages += 1;
                    self.data = true;
                }
            }
        }
        Ok(())
    }

    fn code(&mut self, sent: &str) {
        self.passed.codes += 1;
        let read = base64::engine::general_purpose::STANDARD.decode(sent).ok().and_then(|bytes| String::from_utf8(bytes).ok());
        match read {
            Some(code) => drop(self.answer.codes.insert(bare(&code).to_string())),
            None => self.answer.unread += 1,
        }
    }
}

fn too_deep() -> String {
    format!("ответ вложен глубже {DEPTH} уровней — не читаю")
}

/// Разобрать ответ.
pub fn answer(bytes: &[u8]) -> Result<Answer, String> {
    read(&charset::decode(bytes, None), &str::to_string)
}

/// `hide` прячет секреты в словах сервера — до того, как они обрезаны: начало пароля — тоже пароль.
fn read(text: &str, hide: &dyn Fn(&str) -> String) -> Result<Answer, String> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let node = match serde_json::from_str::<Node>(text) {
        Ok(node) => node,
        // свой предел serde (128) — тоже «слишком глубоко», а не слова сервера
        Err(e) if e.to_string().starts_with("recursion limit") => return Err(too_deep()),
        Err(_) => return Ok(Answer { said: said(text, hide), ..Answer::default() }),
    };
    let nothing = match &node {
        Node::Text(s) => s.trim().is_empty(),
        Node::List(list) => list.is_empty(),
        Node::Object(fields) => fields.is_empty(),
        Node::Other => serde_json::from_str::<Option<IgnoredAny>>(text).is_ok_and(|v| v.is_none()),
    };
    let mut walk = Walk::default();
    walk.node(node, 1)?;
    if !walk.data {
        let words = if walk.words.is_empty() && !nothing { text.to_string() } else { walk.words.join("; ") };
        walk.answer.said = said(&words, hide);
    }
    Ok(walk.answer)
}

/// Слова сервера: у страницы — видимый текст, одна строка, не больше `SAID` знаков.
fn said(text: &str, hide: &dyn Fn(&str) -> String) -> String {
    let text = &text.trim()[..text.trim().floor_char_boundary(SAID_FROM)];
    let lower = text.to_ascii_lowercase();
    let page = lower.starts_with('<') && ["<html", "<!doctype", "<body", "</"].iter().any(|mark| lower.contains(mark));
    let text = hide(&if page { page_text(text) } else { text.to_string() });
    let line = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let line = hide(&line);
    match line.char_indices().nth(SAID) {
        _ if line.is_empty() => "пустой ответ".into(),
        Some(_) => line.chars().take(SAID - 1).chain(['…']).collect(),
        None => line,
    }
}

/// Что с упаковкой или кодом заявки в ответе.
#[derive(Clone, Copy, PartialEq)]
enum Here {
    Yes,
    /// Начинается так же, а целиком не совпал: за кодом в заявке стояли чужие знаки — или это соседний код.
    Similar,
    No,
}

/// Сводка: что в ответе и есть ли в нём упаковки и коды заявки.
pub fn summary(asked: &Number, answer: &Answer, ticket: &[Number]) -> String {
    let count = |n: usize| thousands(i32::try_from(n).unwrap_or(i32::MAX));
    let inside = |i: Inside| format!("упаковок {}, кодов {}", count(i.packages), count(i.codes));
    let name = match asked {
        Number::Order(number) => number.clone(),
        Number::Package(number) => format!("Упаковка {number}"),
        Number::Code(number) => short(number),
    };
    if !answer.said.is_empty() {
        return format!("{name}: {}", answer.said);
    }
    let all = Inside { packages: answer.packages.len(), codes: answer.codes.len() + answer.unread };
    let first = match asked {
        Number::Package(number) => format!("{name}: {}", inside(answer.packages.get(number).copied().unwrap_or(all))),
        _ => format!("{name}: артикулов {}, {}", count(answer.goods), inside(all)),
    };
    // сперва упаковки, потом коды, внутри — как в заявке
    let packages = ticket.iter().filter_map(|number| match number {
        Number::Package(p) if number != asked => Some(match answer.packages.get(p) {
            Some(&i) => (Here::Yes, format!("Упаковка {p} — есть, внутри {}", inside(i))),
            None => (Here::No, format!("Упаковка {p} — нет")),
        }),
        _ => None,
    });
    // ложное «нет» хуже всего: по нему пойдут искать пропажу. Код в заявке бывает и не целиком — тогда хватает начала
    let start = |code: &str| code.get(..HEAD + SHORT_SERIAL).unwrap_or(code).to_string();
    let starts: HashSet<String> = answer.codes.iter().map(|code| start(code)).collect();
    let codes = ticket.iter().filter_map(|number| match number {
        Number::Code(c) => {
            let whole = answer.codes.contains(c) || answer.codes.contains(&start(c));
            let (here, word) = match starts.contains(&start(c)) {
                true if whole || c.len() == HEAD + SHORT_SERIAL => (Here::Yes, "есть"),
                true => (Here::Similar, "похожий есть, сверьте"),
                false => (Here::No, "нет"),
            };
            Some((here, format!("{} — {word}", short(c))))
        }
        _ => None,
    });
    let looked: Vec<(Here, String)> = packages.chain(codes).collect();
    let (named, rest) = looked.split_at(looked.len().min(20));
    let mut lines = vec![first];
    lines.extend(named.iter().map(|(_, line)| line.clone()));
    if !rest.is_empty() {
        let of = |what: Here| rest.iter().filter(|(here, _)| *here == what).count();
        let similar = Some(of(Here::Similar)).filter(|&n| n > 0).map_or(String::new(), |n| format!("похожих {}, ", count(n)));
        lines.push(format!("и ещё {}: есть {}, {similar}нет {}", count(rest.len()), count(of(Here::Yes)), count(of(Here::No))));
    }
    lines.join("\n")
}

/// Код коротко: GTIN и четыре последних знака.
fn short(code: &str) -> String {
    match (code.get(2..16), code.len().checked_sub(4).and_then(|end| code.get(end..))) {
        (Some(gtin), Some(end)) => format!("Код {gtin}…{end}"),
        _ => format!("Код {code}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Запрос
// ---------------------------------------------------------------------------------------------------------------------

/// Сколько ждём ответ целиком: от соединения до последнего байта.
pub const TIMEOUT: Duration = Duration::from_secs(90);
/// Больший ответ не читаем.
const MOST: u64 = 32 << 20;

/// Тело запроса; `test` всегда true — так ходят руками, это уговор с хозяевами системы.
#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct Question<'a> {
    pallet_number: &'a str,
    order_no: &'a str,
    quantity: u8,
    #[serde(rename = "test")]
    test: bool,
}

/// Кто спрашивает систему маркировки.
pub struct Client {
    url: String,
    auth: String,
    /// Чему не место в сообщении: пароль, каким он бывает в ответе, и base64 «логин:пароль».
    secrets: Vec<String>,
    timeout: Duration,
}

impl Client {
    pub fn new(url: &str, login: &str, password: &str) -> Client {
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{}:{password}", login.trim()));
        Client {
            url: url.trim().to_string(),
            auth: format!("Basic {token}"),
            secrets: vec![password.to_string(), token, is::in_html(password), is::in_json(password)],
            timeout: TIMEOUT,
        }
    }

    /// Только проверки сокращают срок.
    pub fn with_timeout(mut self, timeout: Duration) -> Client {
        self.timeout = timeout;
        self
    }

    /// Спросить о заказе или упаковке: байты ответа.
    pub fn ask(&self, number: &Number) -> Result<Vec<u8>, String> {
        let (pallet, order) = match number {
            Number::Package(pallet) => (pallet.as_str(), ""),
            Number::Order(order) => ("", order.as_str()),
            Number::Code(_) => return Err("по коду система маркировки не отвечает — спросите о заказе или упаковке".into()),
        };
        let (code, bytes) = self.send(pallet, order)?;
        // 4xx со словами — так сервер и говорит «нет такого»; 404 без слов или со страницей — нет самого адреса
        let answered = match code {
            200..=299 => true,
            400 | 409 | 422 => !bytes.is_empty(),
            404 => !bytes.is_empty() && !bytes.trim_ascii_start().starts_with(b"<"),
            _ => false,
        };
        if !answered {
            return Err(self.refusal(code, &bytes));
        }
        // ponytail: ответ разбирается здесь и ещё раз у того, кто считает, — 32 МБ это выдерживают
        let text = charset::decode_owned(bytes, None);
        let said = answer(text.as_bytes())?.said;
        let clean = read(&text, &|words| self.hide(words))?.said;
        // данные — как пришли; слова с паролем — только вычищенными
        Ok(if said == clean { text } else { clean }.into_bytes())
    }

    /// Тот же запрос без номеров: верны ли адрес и пароль; возвращает слова сервера.
    pub fn check(&self) -> Result<String, String> {
        let (code, bytes) = self.send("", "")?;
        if !matches!(code, 200..=299 | 400..=499) || matches!(code, 401 | 403..=405) {
            return Err(self.refusal(code, &bytes));
        }
        let said = read(&charset::decode(&bytes, None), &|words| self.hide(words))?.said;
        Ok(if said.is_empty() { "сервер ответил данными".into() } else { said })
    }

    /// Один запрос, без повтора: код ответа и тело в UTF-8.
    fn send(&self, pallet_number: &str, order_no: &str) -> Result<(u16, Vec<u8>), String> {
        let question = Question { pallet_number, order_no, quantity: 0, test: true };
        let body = serde_json::to_string(&question).map_err(|e| format!("запрос не собран: {e}"))?;
        // без пула: запрос на протухшем соединении ureq не повторит, а человек увидит обрыв
        let agent = is::agent(self.timeout, false);
        let request = agent.post(&self.url).header("Authorization", &self.auth).header("Connection", "close");
        let mut resp = match request.header("Content-Type", "application/json; charset=utf-8").send(&body) {
            Ok(resp) => resp,
            Err(e) if is::timed_out(&e) => return Err(is::no_answer(self.timeout)),
            Err(e @ (ureq::Error::BadUri(_) | ureq::Error::Http(_))) => {
                return Err(format!("адрес системы маркировки в настройках не годится: {}", self.hide(&e.to_string())));
            }
            Err(e) => return Err(format!("сервер недоступен:\n{}", self.hide(&e.to_string()))),
        };
        let code = resp.status().as_u16();
        let charset = is::charset_of(resp.headers().get("content-type").and_then(|v| v.to_str().ok()));
        if !(200..300).contains(&code) {
            // начала отказа хватает; замолчал посреди него — код и слова уже известны
            let (text, _) = is::head_text(resp.body_mut(), charset.as_deref());
            return Ok((code, text.trim().as_bytes().to_vec()));
        }
        let mut bytes = Vec::new();
        match resp.body_mut().as_reader().take(MOST + 1).read_to_end(&mut bytes) {
            Ok(_) if bytes.len() as u64 > MOST => Err(format!("ответ сервера больше {} МБ — не читаю", MOST >> 20)),
            Ok(_) => Ok((code, charset::decode_owned(bytes, charset.as_deref()).into_bytes())),
            Err(e) if is::is_timeout(&e) || e.kind() == std::io::ErrorKind::TimedOut => Err(is::no_answer(self.timeout)),
            Err(e) => Err(format!("соединение оборвалось:\n{}", self.hide(&e.to_string()))),
        }
    }

    /// Отказ словами: первая строка — фраза с кодом. Куда переадресуют, не называем: в том адресе может быть что угодно.
    fn refusal(&self, code: u16, body: &[u8]) -> String {
        let what = match code {
            300..=399 => return format!("сервер переадресовал запрос (HTTP {code}) — проверьте адрес"),
            401 | 403 => return format!("логин или пароль не подошли (HTTP {code})"),
            404 | 405 => "по этому адресу нет такого запроса",
            400..=499 => "сервер не принял запрос",
            _ => "ошибка сервера",
        };
        match read(&String::from_utf8_lossy(body), &|words| self.hide(words)) {
            Ok(got) if !body.is_empty() && !got.said.is_empty() => format!("{what} (HTTP {code}):\n{}", got.said),
            _ => format!("{what} (HTTP {code})"),
        }
    }

    /// Пароль звёздочками — и тот, что записан в ответе кодами (json, html): тогда показываем текст уже без экранирования.
    fn hide(&self, text: &str) -> String {
        let mut secrets: Vec<String> = self.secrets.clone();
        let masked = redact(text, &secrets.iter().map(String::as_str).collect::<Vec<_>>());
        secrets.extend(self.secrets.iter().map(|s| is::plain(s)));
        let bare = is::plain(&masked);
        let hidden = redact(&bare, &secrets.iter().map(String::as_str).collect::<Vec<_>>());
        if hidden == bare { masked } else { hidden }
    }
}
