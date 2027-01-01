//! `.xls` (BIFF8, Excel 97–2003): поток записей внутри составного файла. Читаются строки, числа и итоги формул — сами формулы нет.

use super::{BROKEN, LOCKED, Look, ROWS, SHEETS, Sheet, number};
use crate::compound::{Compound, number as u32_at, utf16};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Больше столбцов в старом листе не бывает.
const COLUMNS: u16 = 256;

pub(super) fn read(bytes: &[u8]) -> Result<super::Book, String> {
    let file = Compound::open(bytes).ok_or(BROKEN)?;
    let root = file.unseen().and_then(|mut seen| file.folder(0, &mut seen)).ok_or(BROKEN)?;
    let find = |name: &str| root.iter().find(|(own, _)| own.eq_ignore_ascii_case(name)).map(|(_, id)| *id);
    // так закрытым паролем лежит и новый .xlsx
    if find("EncryptedPackage").is_some() {
        return Err(LOCKED.into());
    }
    if find("Workbook").is_none() && find("Book").is_some() {
        return Err("таблица Excel 95 или старше — не читается".into());
    }
    let stream = find("Workbook").ok_or("это не таблица Excel").map(|id| file.stream(id))?.ok_or(BROKEN)?;
    let book = Book::read(&stream)?;
    let all = book.sheets.iter().take(SHEETS);
    let sheets = all.map(|(name, at)| book.sheet(name, stream.get(*at..).unwrap_or_default())).collect();
    Ok(super::Book { sheets, whole: book.whole })
}

/// Запись: что это и её байты.
type Record<'a> = (u16, &'a [u8]);

/// Записи подряд; оборванная — конец.
fn records(mut stream: &[u8]) -> impl Iterator<Item = Record<'_>> {
    std::iter::from_fn(move || {
        let (id, length) = (u16_at(stream, 0)?, usize::from(u16_at(stream, 2)?));
        let data = stream.get(4..4 + length)?;
        stream = &stream[4 + length..];
        Some((id, data))
    })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at.checked_add(2)?)?.try_into().ok().map(u16::from_le_bytes)
}

fn f64_at(bytes: &[u8], at: usize) -> Option<f64> {
    bytes.get(at..at.checked_add(8)?)?.try_into().ok().map(f64::from_le_bytes)
}

/// Число, сжатое в четыре байта: целое или старшая половина дробного, иногда — умноженное на сто.
fn rk(raw: u32) -> f64 {
    let value = if raw & 2 != 0 { f64::from(raw as i32 >> 2) } else { f64::from_bits(u64::from(raw & !3) << 32) };
    if raw & 1 != 0 { value / 100.0 } else { value }
}

/// Знаки строки: по два байта или по одному — младшие половины.
fn letters(bytes: &[u8], wide: bool) -> String {
    if wide { utf16(bytes) } else { bytes.iter().map(|b| char::from(*b)).collect() }
}

/// Строка записи: длина, признак ширины, знаки.
fn string(data: &[u8], long: bool) -> Option<String> {
    let (count, at) = if long { (usize::from(u16_at(data, 0)?), 2) } else { (usize::from(*data.first()?), 1) };
    let wide = data.get(at)? & 1 != 0;
    let size = if wide { count * 2 } else { count };
    Some(letters(data.get(at + 1..at + 1 + size)?, wide))
}

#[derive(Default)]
struct Book {
    shared: Vec<String>,
    looks: Vec<Look>,
    from_1904: bool,
    /// Имя листа и где он в потоке.
    sheets: Vec<(String, usize)>,
    /// Общие строки прочлись все.
    whole: bool,
}

/// Слова ячейки: общие не копируются — на одну длинную могут ссылаться все ячейки.
type Text<'a> = Cow<'a, str>;

/// Первые строки листа, сколько бы их ни было и в каком бы порядке они ни шли.
#[derive(Default)]
struct Rows<'a> {
    first: BTreeMap<u16, BTreeMap<u16, Text<'a>>>,
    seen: HashSet<u16>,
}

impl<'a> Rows<'a> {
    fn put(&mut self, row: u16, column: u16, text: Option<Text<'a>>) {
        let Some(text) = text.filter(|text| !text.trim().is_empty() && column < COLUMNS) else { return };
        self.seen.insert(row);
        let late = self.first.len() >= ROWS && self.first.last_key_value().is_some_and(|(last, _)| row > *last);
        if late {
            return;
        }
        self.first.entry(row).or_default().insert(column, text);
        if self.first.len() > ROWS {
            self.first.pop_last();
        }
    }
}

impl Book {
    fn read(stream: &[u8]) -> Result<Book, String> {
        let (mut book, mut own, mut formats) = (Book::default(), HashMap::new(), Vec::new());
        // общие строки: запись и её продолжения
        let (mut parts, mut going): (Vec<&[u8]>, _) = (Vec::new(), false);
        for (id, data) in records(stream) {
            going &= id == 0x3C;
            match id {
                0x0A => break,
                0x2F => return Err(LOCKED.into()),
                0x22 => book.from_1904 = u16_at(data, 0) == Some(1),
                0x41E => own
                    .extend(u16_at(data, 0).zip(data.get(2..).and_then(|rest| string(rest, true))).map(|(id, code)| (id, Look::of(&code)))),
                0xE0 => formats.push(u16_at(data, 2).unwrap_or(0)),
                // листы с диаграммами и макросами — не таблицы
                0x85 if data.get(5) == Some(&0) => {
                    let name = data.get(6..).and_then(|rest| string(rest, false)).unwrap_or_default();
                    book.sheets.extend(u32_at(data, 0).map(|at| (name, at as usize)));
                }
                0xFC => (parts, going) = (vec![data], true),
                0x3C if going => parts.push(data),
                _ => {}
            }
        }
        let look = |id: &u16| own.get(id).copied().unwrap_or_else(|| Look::built_in(*id));
        book.looks = formats.iter().map(look).collect();
        (book.shared, book.whole) = shared(&parts);
        Ok(book)
    }

    /// Строки листа: его записи от начала до конца; вложенные диаграммы — мимо.
    fn sheet(&self, name: &str, stream: &[u8]) -> Sheet {
        let mut rows = Rows::default();
        let (mut depth, mut formula) = (0, None);
        for (id, data) in records(stream) {
            match id {
                0x809 => depth += 1,
                0x0A if depth <= 1 => break,
                0x0A => depth -= 1,
                _ if depth == 1 => self.cell(&mut rows, &mut formula, id, data),
                _ => {}
            }
        }
        let mut found = Sheet::named(name);
        for cells in rows.first.into_values() {
            found.add(cells.into_iter().map(|(column, text)| (usize::from(column), text)));
        }
        found.total = found.total.max(rows.seen.len());
        found
    }

    /// Запись ячейки; `formula` — где стоит формула, чей итог-строка идёт следом.
    fn cell<'s>(&'s self, rows: &mut Rows<'s>, formula: &mut Option<(u16, u16)>, id: u16, data: &[u8]) {
        let (Some(row), Some(column)) = (u16_at(data, 0), u16_at(data, 2)) else { return };
        let look = |at: usize| u16_at(data, at).and_then(|style| self.looks.get(usize::from(style))).copied().unwrap_or_default();
        let shown = |value: f64, at: usize| value.is_finite().then(|| Cow::Owned(number(value, look(at), self.from_1904)));
        let sure = |on: bool| Some(Cow::Borrowed(if on { "да" } else { "нет" }));
        match id {
            // общей строки с таким номером нет: файл повреждён, и «пусто» было бы неправдой
            0xFD => rows.put(
                row,
                column,
                u32_at(data, 6).map(|at| self.shared.get(at as usize).map_or("?".into(), |text| text.as_str().into())),
            ),
            0x204 => rows.put(row, column, data.get(6..).and_then(|rest| string(rest, true)).map(Cow::Owned)),
            0x203 => rows.put(row, column, f64_at(data, 6).and_then(|value| shown(value, 4))),
            0x27E => rows.put(row, column, u32_at(data, 6).and_then(|raw| shown(rk(raw), 4))),
            0xBD => {
                for (k, cell) in data.get(4..data.len() - 2).unwrap_or_default().chunks_exact(6).enumerate() {
                    rows.put(row, column.saturating_add(k as u16), u32_at(cell, 2).and_then(|raw| shown(rk(raw), 4 + k * 6)));
                }
            }
            0x205 if data.get(7) == Some(&0) => rows.put(row, column, sure(data[6] == 1)),
            0x06 => match (data.get(6), data.get(12..14)) {
                // итог — строка: она в следующей записи
                (Some(0), Some([0xFF, 0xFF])) => *formula = Some((row, column)),
                (Some(1), Some([0xFF, 0xFF])) => rows.put(row, column, sure(data.get(8) == Some(&1))),
                // ошибка и «пусто» записаны не числом — их `shown` и не покажет
                _ => rows.put(row, column, f64_at(data, 6).and_then(|value| shown(value, 4))),
            },
            0x207 => {
                if let Some((row, column)) = formula.take() {
                    rows.put(row, column, string(data, true).map(Cow::Owned));
                }
            }
            _ => {}
        }
    }
}

/// Байты записи вместе с продолжениями: строка рвётся где угодно, и у её продолжения — свой признак ширины.
struct Parts<'a> {
    parts: &'a [&'a [u8]],
    at: usize,
}

impl Parts<'_> {
    /// Что осталось в этой части; кончилась — следующая. None — всё.
    fn turn(&mut self) -> Option<bool> {
        let mut turned = false;
        while self.at >= self.parts.first()?.len() {
            self.at = 0;
            self.parts = &self.parts[1..];
            turned = true;
        }
        Some(turned)
    }

    fn byte(&mut self) -> Option<u8> {
        self.turn()?;
        let byte = self.parts.first()?[self.at];
        self.at += 1;
        Some(byte)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from(self.u16()?) | u32::from(self.u16()?) << 16)
    }

    fn skip(&mut self, mut count: usize) -> Option<()> {
        while count > 0 {
            self.turn()?;
            let step = count.min(self.parts.first()?.len() - self.at);
            self.at += step;
            count -= step;
        }
        Some(())
    }

    fn string(&mut self) -> Option<String> {
        let (mut left, flags) = (usize::from(self.u16()?), self.byte()?);
        let runs = if flags & 8 != 0 { usize::from(self.u16()?) } else { 0 };
        let extra = if flags & 4 != 0 { self.u32()? as usize } else { 0 };
        let (mut wide, mut text) = (flags & 1 != 0, String::new());
        while left > 0 {
            if self.turn()? {
                wide = self.byte()? & 1 != 0;
                continue;
            }
            let (part, unit) = (*self.parts.first()?, if wide { 2 } else { 1 });
            let take = left.min((part.len() - self.at) / unit);
            if take == 0 {
                return None; // знак разорван пополам — так не пишут
            }
            text.push_str(&letters(&part[self.at..self.at + take * unit], wide));
            self.at += take * unit;
            left -= take;
        }
        self.skip(runs * 4)?;
        self.skip(extra)?;
        Some(text)
    }
}

/// Общие строки и все ли они прочлись: на повреждённой чтение кончается.
fn shared(parts: &[&[u8]]) -> (Vec<String>, bool) {
    let mut rest = Parts { parts, at: 8 };
    let count = parts.first().and_then(|first| u32_at(first, 4)).unwrap_or(0) as usize;
    let found: Vec<String> = std::iter::from_fn(|| rest.string()).take(count).collect();
    let whole = found.len() == count;
    (found, whole)
}
