//! `.xlsx`: архив zip и в нём разметка — общие строки, стили и листы. Распакованное ограничено: маленький архив бывает и в гигабайты.

use super::{BROKEN, Book, COLUMNS, LOCKED, Look, SHEETS, Sheet, number};
use crate::compound::number as u32_at;
use crate::intraservice::charset;
use crate::intraservice::html::decode_entities;
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;

/// Столько из архива распаковывается за всё чтение: на один и тот же файл в нём могут ссылаться все листы.
const UNPACKED: usize = 128 << 20;
/// Файлов архива и общих строк — не больше.
const FILES: usize = 10_000;
const STRINGS: usize = 1_000_000;

pub(super) fn read(bytes: &[u8]) -> Result<Book, String> {
    let zip = Zip::open(bytes).ok_or(BROKEN)?;
    let book = zip.text("xl/workbook.xml")?.ok_or("это не таблица Excel")?;
    let shared = zip.text("xl/sharedStrings.xml")?.map_or(Vec::new(), |xml| strings(&xml));
    let looks = zip.text("xl/styles.xml")?.map_or(Vec::new(), |xml| looks(&xml));
    let links = zip.text("xl/_rels/workbook.xml.rels")?.map_or(HashMap::new(), |xml| links(&xml));
    let from_1904 = pieces(&book).any(|p| matches!(p, Piece::Open("workbookPr", tag) if is_on(attribute(tag, "date1904"))));
    let mut sheets = Vec::new();
    for piece in pieces(&book) {
        let Piece::Open("sheet", tag) = piece else { continue };
        if sheets.len() == SHEETS {
            break;
        }
        let target = attribute(tag, "id").and_then(|id| links.get(&id).cloned());
        let path = target.unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", sheets.len() + 1));
        let mut found = Sheet::named(&attribute(tag, "name").unwrap_or_default());
        // диаграмма или макрос на месте листа — без строк
        if path.contains("worksheets/")
            && let Some(xml) = zip.text(&path)?
        {
            fill(&mut found, &xml, &shared, &looks, from_1904);
        }
        sheets.push(found);
    }
    Ok(Book { sheets, whole: !zip.cut.get() })
}

// ---------- архив ----------

/// Файл архива: имя, сжат ли, закрыт ли паролем, сжатые байты.
struct Entry<'a> {
    name: String,
    method: u16,
    locked: bool,
    data: &'a [u8],
}

struct Zip<'a> {
    files: Vec<Entry<'a>>,
    /// Сколько ещё можно распаковать и было ли что-то прочитано не целиком.
    left: Cell<usize>,
    cut: Cell<bool>,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at.checked_add(2)?)?.try_into().ok().map(u16::from_le_bytes)
}

fn u64_at(bytes: &[u8], at: usize) -> Option<usize> {
    let value = bytes.get(at..at.checked_add(8)?)?.try_into().ok().map(u64::from_le_bytes)?;
    usize::try_from(value).ok()
}

/// Где оглавление и сколько в нём файлов. В больших архивах (zip64) числа не поместились — они в своей записи, место которой стоит перед концом.
fn directory(bytes: &[u8]) -> Option<(usize, usize)> {
    let last = bytes.len().checked_sub(22)?;
    let end = (last.saturating_sub(0xFFFF)..=last).rev().find(|&at| bytes[at..].starts_with(b"PK\x05\x06"))?;
    let (count, at) = (u16_at(bytes, end + 10)?, u32_at(bytes, end + 16)?);
    if count != u16::MAX && at != u32::MAX {
        return Some((at as usize, usize::from(count)));
    }
    let locator = end.checked_sub(20).filter(|&at| bytes[at..].starts_with(b"PK\x06\x07"));
    let Some(locator) = locator else { return Some((at as usize, usize::from(count))) };
    let big = u64_at(bytes, locator + 8)?;
    bytes.get(big..)?.strip_prefix(b"PK\x06\x06")?;
    Some((u64_at(bytes, big.checked_add(48)?)?, u64_at(bytes, big.checked_add(32)?)?))
}

/// Размер и место файла; «не поместилось» — в дополнительном поле zip64: там подряд только те числа, которых в записи нет.
fn place(bytes: &[u8], head: usize, extra: usize, length: usize) -> Option<(usize, usize)> {
    let (whole, packed, local) = (u32_at(bytes, head + 24)?, u32_at(bytes, head + 20)?, u32_at(bytes, head + 42)?);
    let (mut packed_at, mut local_at) = (packed as usize, local as usize);
    if ![whole, packed, local].contains(&u32::MAX) {
        return Some((packed_at, local_at));
    }
    let (mut at, end) = (extra, extra + length);
    while at + 4 <= end {
        let (id, size) = (u16_at(bytes, at)?, usize::from(u16_at(bytes, at + 2)?));
        if id == 1 {
            let mut next = at + 4 + if whole == u32::MAX { 8 } else { 0 };
            if packed == u32::MAX {
                packed_at = u64_at(bytes, next)?;
                next += 8;
            }
            if local == u32::MAX {
                local_at = u64_at(bytes, next)?;
            }
        }
        at += 4 + size;
    }
    Some((packed_at, local_at))
}

impl<'a> Zip<'a> {
    /// По оглавлению в конце файла: местные заголовки размеров могут и не знать.
    fn open(bytes: &'a [u8]) -> Option<Self> {
        let (mut at, count) = directory(bytes)?;
        let mut files = Vec::new();
        for _ in 0..count.min(FILES) {
            let head = bytes.get(at..)?.strip_prefix(b"PK\x01\x02").map(|_| at)?;
            let length = |at: usize| u16_at(bytes, head + at).map(usize::from);
            let (name_length, extra, note) = (length(28)?, length(30)?, length(32)?);
            let name = bytes.get(head + 46..head + 46 + name_length)?;
            let (packed, local) = place(bytes, head, head + 46 + name_length, extra)?;
            bytes.get(local..)?.strip_prefix(b"PK\x03\x04")?;
            let start = local + 30 + usize::from(u16_at(bytes, local + 26)?) + usize::from(u16_at(bytes, local + 28)?);
            files.push(Entry {
                name: String::from_utf8_lossy(name).replace('\\', "/"),
                method: u16_at(bytes, head + 10)?,
                locked: u16_at(bytes, head + 8)? & 1 != 0,
                data: bytes.get(start..start.checked_add(packed)?)?,
            });
            at = head + 46 + name_length + extra + note;
        }
        Some(Zip { files, left: Cell::new(UNPACKED), cut: Cell::new(false) })
    }

    /// Файл архива словами; такого нет — None. Не поместился или испорчен посреди — что успело, и `cut`.
    fn text(&self, name: &str) -> Result<Option<String>, String> {
        let Some(entry) = self.files.iter().find(|entry| entry.name.eq_ignore_ascii_case(name)) else { return Ok(None) };
        if entry.locked {
            return Err(LOCKED.into());
        }
        let left = self.left.get();
        let bytes = match entry.method {
            0 => entry.data[..entry.data.len().min(left)].to_vec(),
            8 => decompress_to_vec_with_limit(entry.data, left).unwrap_or_else(|e| {
                self.cut.set(true);
                e.output
            }),
            _ => return Err("таблица сжата способом, которого программа не знает".into()),
        };
        self.left.set(left.saturating_sub(bytes.len()));
        Ok(Some(charset::decode_owned(bytes, Some("utf-8"))))
    }
}

// ---------- разметка ----------

pub(super) enum Piece<'x> {
    /// Тег: имя без приставки и всё, что в скобках.
    Open(&'x str, &'x str),
    /// Закрыт; у пустого («<c/>») — сразу за открытием.
    Close(&'x str),
    Text(&'x str),
}

pub(super) struct Pieces<'x> {
    rest: &'x str,
    closing: Option<&'x str>,
}

pub(super) fn pieces(xml: &str) -> Pieces<'_> {
    Pieces { rest: xml, closing: None }
}

/// Где кончается тег: «>» в кавычках — не конец.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(at),
            None => {}
        }
    }
    None
}

impl<'x> Iterator for Pieces<'x> {
    type Item = Piece<'x>;

    fn next(&mut self) -> Option<Piece<'x>> {
        if let Some(name) = self.closing.take() {
            return Some(Piece::Close(name));
        }
        loop {
            let open = self.rest.find('<').unwrap_or(self.rest.len());
            if open > 0 {
                let (text, rest) = self.rest.split_at(open);
                self.rest = rest;
                return Some(Piece::Text(text));
            }
            if let Some(rest) = self.rest.strip_prefix("<!--") {
                self.rest = rest.split_once("-->").map_or("", |(_, rest)| rest);
                continue;
            }
            if let Some(rest) = self.rest.strip_prefix("<![CDATA[") {
                let (text, rest) = rest.split_once("]]>").unwrap_or((rest, ""));
                self.rest = rest;
                return Some(Piece::Text(text));
            }
            let inside = self.rest.strip_prefix('<')?;
            let end = tag_end(inside)?;
            let tag = &inside[..end];
            self.rest = &inside[end + 1..];
            if tag.starts_with(['?', '!']) {
                continue;
            }
            let name = |tag: &'x str| {
                let name = tag.split(|c: char| c.is_ascii_whitespace() || c == '/').next().unwrap_or_default();
                name.rsplit(':').next().unwrap_or_default()
            };
            if let Some(closed) = tag.strip_prefix('/') {
                return Some(Piece::Close(name(closed)));
            }
            if tag.ends_with('/') {
                self.closing = Some(name(tag));
            }
            return Some(Piece::Open(name(tag), tag));
        }
    }
}

/// Значение атрибута; приставка имени («r:id») не важна.
pub(super) fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    while let Some((before, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = after[1..].split_once(quote)?;
        let found = before.trim_end().rsplit(|c: char| c.is_ascii_whitespace() || c == ':').next();
        if found == Some(name) {
            return Some(decode_entities(value));
        }
        rest = next;
    }
    None
}

fn is_on(value: Option<String>) -> bool {
    value.is_some_and(|value| value == "1" || value == "true")
}

/// Текст разметки. Управляющие знаки Excel пишет словом: «_x001D_» — разделитель в коде маркировки, за ним криптохвост.
pub(super) fn said(text: &str) -> String {
    let text = decode_entities(text);
    let mut parts = text.split("_x");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let code = part.get(..4).filter(|code| part[4..].starts_with('_') && code.bytes().all(|b| b.is_ascii_hexdigit()));
        match code.and_then(|code| u32::from_str_radix(code, 16).ok()).and_then(char::from_u32) {
            Some(sign) => {
                out.push(sign);
                out.push_str(&part[5..]);
            }
            None => {
                out.push_str("_x");
                out.push_str(part);
            }
        }
    }
    out
}

/// Общие строки; подсказки чтения иероглифов (`rPh`) — не слова.
fn strings(xml: &str) -> Vec<String> {
    let (mut found, mut now, mut inside, mut hint) = (Vec::new(), String::new(), false, false);
    for piece in pieces(xml) {
        match piece {
            Piece::Close("si") if found.len() == STRINGS => break,
            Piece::Close("si") => found.push(std::mem::take(&mut now)),
            Piece::Open("rPh", _) => hint = true,
            Piece::Close("rPh") => hint = false,
            Piece::Open("t", _) => inside = true,
            Piece::Close("t") => inside = false,
            Piece::Text(text) if inside && !hint => now.push_str(&said(text)),
            _ => {}
        }
    }
    found
}

/// Вид числа по номеру стиля ячейки.
fn looks(xml: &str) -> Vec<Look> {
    let (mut own, mut found, mut cells): (HashMap<u16, Look>, _, _) = (HashMap::new(), Vec::new(), false);
    for piece in pieces(xml) {
        match piece {
            Piece::Open("numFmt", tag) => {
                let id = attribute(tag, "numFmtId").and_then(|id| id.parse().ok());
                own.extend(id.zip(attribute(tag, "formatCode")).map(|(id, code)| (id, Look::of(&code))));
            }
            Piece::Open("cellXfs", _) => cells = true,
            Piece::Open("xf", tag) if cells => {
                let id = attribute(tag, "numFmtId").and_then(|id| id.parse().ok()).unwrap_or(0);
                found.push(own.get(&id).copied().unwrap_or_else(|| Look::built_in(id)));
            }
            _ => {}
        }
    }
    found
}

/// Номер связи → путь файла в архиве.
fn links(xml: &str) -> HashMap<String, String> {
    let path = |target: String| match target.strip_prefix('/') {
        Some(whole) => whole.to_string(),
        None => format!("xl/{target}"),
    };
    let link = |piece| match piece {
        Piece::Open("Relationship", tag) => attribute(tag, "Id").zip(attribute(tag, "Target").map(path)),
        _ => None,
    };
    pieces(xml).filter_map(link).collect()
}

/// Номер столбца по адресу ячейки: «C12» — 2.
fn column(address: &str) -> Option<usize> {
    let letters = address.bytes().take_while(u8::is_ascii_alphabetic);
    let number = letters.take(4).fold(0, |sum, letter| sum * 26 + usize::from(letter.to_ascii_uppercase() - b'A') + 1);
    number.checked_sub(1)
}

/// Строки листа. Общие строки не копируются: на одну длинную могут ссылаться все ячейки.
fn fill(found: &mut Sheet, xml: &str, shared: &[String], looks: &[Look], from_1904: bool) {
    let (mut row, mut next): (Vec<(usize, Cow<str>)>, usize) = (Vec::new(), 0);
    let (mut kind, mut style, mut value, mut inside) = (String::new(), 0usize, String::new(), false);
    for piece in pieces(xml) {
        match piece {
            Piece::Open("row", _) => next = 0,
            Piece::Close("row") => found.add(row.drain(..)),
            Piece::Open("c", tag) => {
                kind = attribute(tag, "t").unwrap_or_default();
                style = attribute(tag, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                next = attribute(tag, "r").and_then(|r| column(&r)).unwrap_or(next);
                value.clear();
            }
            Piece::Open("v" | "t", _) => inside = true,
            Piece::Close("v" | "t") => inside = false,
            Piece::Text(text) if inside => value.push_str(&said(text)),
            Piece::Close("c") => {
                let at = next;
                next = next.saturating_add(1);
                // строк уже достаточно: они только считаются, и хватает одной непустой ячейки
                if value.trim().is_empty() || row.len() >= if found.full() { 1 } else { COLUMNS } {
                    continue;
                }
                row.push((at, shown(&kind, &mut value, shared, || looks.get(style).copied().unwrap_or_default(), from_1904)));
            }
            _ => {}
        }
    }
}

/// Слова ячейки по её виду.
fn shown<'s>(kind: &str, value: &mut String, shared: &'s [String], look: impl Fn() -> Look, from_1904: bool) -> Cow<'s, str> {
    match kind {
        // общей строки с таким номером нет: файл повреждён, и «пусто» было бы неправдой
        "s" => value.trim().parse::<usize>().ok().and_then(|at| shared.get(at)).map_or("?".into(), |text| text.as_str().into()),
        "b" => if value.trim() == "1" { "да" } else { "нет" }.into(),
        "str" | "inlineStr" | "e" | "d" => std::mem::take(value).into(),
        _ => match value.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => number(n, look(), from_1904).into(),
            _ => std::mem::take(value).into(),
        },
    }
}
