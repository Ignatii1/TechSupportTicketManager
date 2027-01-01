//! Слова таблиц (1.24.0): `.xlsx`, `.xlsm`, старый `.xls`, `.csv` и `.txt` — строками, как их видит человек: лист, строка таблицы, ячейки через « | ».
//! Своё чтение, без пакета для Excel: нужны только слова и числа. Файл приходит от чужих людей и читается сам, поэтому каждая граница проверена, а
//! память берётся под то, что пойдёт в слова, а не под то, что файл обещает: битый файл — ошибка словами, не паника и не конец памяти.

mod text;
mod xls;
mod xlsx;

use crate::export::{HIDDEN, mask, one_line, visible};
use crate::marking::without_tails;
use chrono::{Days, NaiveDate};
use std::borrow::Cow;
use std::collections::BTreeSet;

/// Файл больше не читается.
const LIMIT: usize = 50 << 20;
/// Столько строк листа и столько байт слов файла берётся: дальше — перечни в тысячи кодов, и по ним таблицу всё равно не читают, а открывают.
const ROWS: usize = 500;
const SIZE: usize = 60 << 10;
/// Пределы самого Excel: столбцов в строке, знаков в ячейке, листов здесь.
const COLUMNS: usize = 16_384;
const CELL: usize = 32_767;
const SHEETS: usize = 50;

const BROKEN: &str = "файл таблицы повреждён";
const LOCKED: &str = "таблица закрыта паролем";

/// Ячейка: столбец и слова.
type Cell<'a> = (usize, Cow<'a, str>);

/// Лист: первые строки ячейками и сколько непустых строк всего.
#[derive(Debug, Default)]
struct Sheet {
    name: String,
    rows: Vec<Vec<(usize, String)>>,
    size: usize,
    total: usize,
    /// Столбцы, в первой строке которых написано «Пароль».
    secret: Vec<usize>,
}

impl Sheet {
    fn named(name: &str) -> Sheet {
        Sheet { name: without_tails(&clean(name)), ..Sheet::default() }
    }

    /// Дальше строки только считаются.
    fn full(&self) -> bool {
        self.rows.len() >= ROWS || self.size >= SIZE
    }

    /// Строка таблицы; пустая — не строка.
    fn add<'c>(&mut self, cells: impl IntoIterator<Item = Cell<'c>>) {
        let mut cells = cells.into_iter().filter(|(column, text)| *column < COLUMNS && !text.trim().is_empty()).peekable();
        if cells.peek().is_none() {
            return;
        }
        if self.full() {
            self.total += 1;
            return;
        }
        let (mut row, mut label): (Vec<(usize, String)>, bool) = (Vec::new(), false);
        for (column, text) in cells {
            if self.size >= SIZE {
                break;
            }
            let text = clean(&text);
            if text.is_empty() {
                continue;
            }
            // пароль стоит и в соседней ячейке, и под названием столбца
            let secret = label || self.secret.contains(&column);
            label = is_password(&text);
            if label && self.total == 0 {
                self.secret.push(column);
            }
            let text = if secret { HIDDEN.to_string() } else { text };
            self.size += text.len();
            row.push((column, text));
        }
        if !row.is_empty() {
            self.total += 1;
            self.rows.push(row);
        }
    }

    /// Строки словами, пока помещаются: ячейка — под своим столбцом, пустые между ними остаются, столбцы, пустые во всём листе, — нет.
    fn lines(&self, room: &mut usize) -> Vec<String> {
        let used: Vec<usize> = self.rows.iter().flatten().map(|(column, _)| *column).collect::<BTreeSet<_>>().into_iter().collect();
        let mut said = Vec::new();
        for row in &self.rows {
            let (mut line, mut cells) = (String::new(), row.iter().peekable());
            for column in &used {
                let Some((next, text)) = cells.peek() else { break };
                if next == column {
                    line.push_str(text);
                    cells.next();
                }
                if cells.peek().is_some() {
                    line.push_str(" | ");
                }
                if line.len() > *room {
                    return said;
                }
            }
            *room -= line.len();
            said.push(one_line(&without_tails(&line)));
        }
        said
    }
}

/// Слова ячейки: без невидимых и управляющих знаков, одной строкой; разделитель кода маркировки, как бы его ни написали, — им самим: по нему
/// срезается криптохвост.
fn clean(text: &str) -> String {
    const WRITTEN: [&str; 9] = ["<GS>", "{GS}", "[GS]", "^]", "\\x1d", "\\x1D", "\\u001d", "\u{241D}", "_x001D_"];
    let end = text.char_indices().nth(CELL).map_or(text.len(), |(at, _)| at);
    let mut text = visible(&text[..end]);
    for written in WRITTEN {
        if text.contains(written) {
            text = text.replace(written, GS);
        }
    }
    let text: String = text.chars().map(|c| if c.is_control() && c != '\u{1D}' { ' ' } else { c }).collect();
    one_line(&text)
}

const GS: &str = "\u{1D}";

/// Ячейка — название пароля, а сам он рядом: «Пароль», «Пароль:».
fn is_password(text: &str) -> bool {
    let name = text.trim_end_matches([':', '=', ' ']);
    mask(&format!("{name}: x")).ends_with(HIDDEN)
}

/// Таблица ли это — по окончанию имени.
pub fn is_table(name: &str) -> bool {
    ["xlsx", "xlsm", "xls", "csv", "txt"].contains(&ending(name).as_str())
}

fn ending(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, end)| end.to_ascii_lowercase())
}

/// Прочитанный файл: листы и всё ли в нём прочлось.
struct Book {
    sheets: Vec<Sheet>,
    whole: bool,
}

/// Строки таблицы. Что это за файл, говорит его начало, а не имя: `.xls` бывает и новым, и страницей.
pub fn words(name: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() > LIMIT {
        return Err("таблица больше 50 МБ — не читается".into());
    }
    let book = if bytes.starts_with(b"PK\x03\x04") {
        xlsx::read(bytes)?
    } else if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        xls::read(bytes)?
    } else if ["xlsx", "xlsm"].contains(&ending(name).as_str()) {
        return Err(BROKEN.into());
    } else {
        text::read(&ending(name), bytes)?
    };
    Ok(lines(&book))
}

/// Листы строками; название листа — когда их несколько. Не поместилось — сколько ещё.
fn lines(book: &Book) -> Vec<String> {
    let filled: Vec<&Sheet> = book.sheets.iter().filter(|sheet| sheet.total > 0).collect();
    let (mut said, mut room, mut left) = (Vec::new(), SIZE, 0);
    for sheet in &filled {
        if filled.len() > 1 {
            said.push(format!("Лист «{}»", one_line(&sheet.name)));
        }
        let rows = sheet.lines(&mut room);
        left += sheet.total - rows.len();
        said.extend(rows);
    }
    if left > 0 {
        said.push(format!("… ещё строк: {left} — они в самом файле"));
    }
    if !book.whole {
        said.push("… файл прочитан не целиком: он повреждён или слишком велик".into());
    }
    said
}

// ---------- числа ----------

/// Как показать число ячейки: вид выбирает её формат.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Look {
    #[default]
    Number,
    /// Дата, время или то и другое.
    Date,
    /// Сколько прошло: «[h]:mm» — часов бывает и больше суток.
    Elapsed,
    /// Формат из одних нулей: номер дополнен ими до стольких знаков.
    Padded(usize),
}

/// Нулей в формате номера — не больше: номера документов короче.
const ZEROS: usize = 30;

impl Look {
    /// Встроенный формат по номеру.
    fn built_in(id: u16) -> Look {
        match id {
            14..=22 | 45 | 47 => Look::Date,
            46 => Look::Elapsed,
            _ => Look::Number,
        }
    }

    /// Свой формат по записи: «dd.mm.yyyy», «000000000». Слова в кавычках, в скобках и знак за «\» — не формат.
    fn of(code: &str) -> Look {
        let (mut bare, mut signs) = (String::new(), code.chars());
        while let Some(c) = signs.next() {
            match c {
                '"' => drop(signs.by_ref().find(|c| *c == '"')),
                '[' => {
                    let inside: String = signs.by_ref().take_while(|c| *c != ']').collect::<String>().to_ascii_lowercase();
                    if !inside.is_empty() && (["h", "m", "s"].iter().any(|unit| inside.replace(unit, "").is_empty())) {
                        return Look::Elapsed;
                    }
                }
                '\\' | '_' | '*' => drop(signs.next()),
                ';' => break, // дальше — как показать отрицательное
                c => bare.push(c.to_ascii_lowercase()),
            }
        }
        if (2..=ZEROS).contains(&bare.len()) && bare.chars().all(|c| c == '0') {
            return Look::Padded(bare.len());
        }
        if bare.contains(['d', 'm', 'y', 'h', 's']) { Look::Date } else { Look::Number }
    }
}

/// Число так, как его видят в таблице. Целые от 10¹⁵ Excel хранит без последних цифр: они остаются в записи с порядком, чтобы не сойти за номер.
fn number(value: f64, look: Look, from_1904: bool) -> String {
    match look {
        Look::Date => date(value, from_1904).unwrap_or_else(|| number(value, Look::Number, from_1904)),
        // часов столько, сколько их в самом большом дне Excel
        Look::Elapsed if (0.0..2_958_466.0).contains(&value) => time((value * 86_400.0).round() as i64),
        Look::Padded(width) if value >= 0.0 && value.fract() == 0.0 && value < 1e15 => format!("{value:0width$}"),
        _ if value.abs() >= 1e15 => format!("{value:e}"),
        _ => format!("{value}"),
    }
}

/// «09:05», с секундами — если они есть.
fn time(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if s == 0 { format!("{h:02}:{m:02}") } else { format!("{h:02}:{m:02}:{s:02}") }
}

/// Число Excel — дни с начала его счёта и доля дня.
fn date(value: f64, from_1904: bool) -> Option<String> {
    // 31.12.9999
    if !(0.0..2_958_466.0).contains(&value) {
        return None;
    }
    let seconds = (value * 86_400.0).round() as i64;
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    if days == 0 {
        return Some(time(rest));
    }
    // в счёте Excel есть 29.02.1900, которого не было: до него даты на день позже
    let first = match (from_1904, days < 60) {
        (true, _) => NaiveDate::from_ymd_opt(1904, 1, 1)?,
        (false, true) => NaiveDate::from_ymd_opt(1899, 12, 31)?,
        (false, false) => NaiveDate::from_ymd_opt(1899, 12, 30)?,
    };
    let day = first.checked_add_days(Days::new(days as u64))?;
    let shown = day.format("%d.%m.%Y").to_string();
    Some(if rest == 0 { shown } else { format!("{shown} {}", time(rest)) })
}
