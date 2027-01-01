//! Таблицы словами: `.csv`, списки `.txt` и то, что под именем `.xls` отдают другие программы, — страница и разметка «Таблица XML 2003».

use super::xlsx::{Piece, attribute, pieces, said};
use super::{BROKEN, Book, COLUMNS, Cell, SHEETS, Sheet};
use crate::intraservice::{charset, html::html_to_text};
use std::borrow::Cow;

pub(super) fn read(ending: &str, bytes: &[u8]) -> Result<Book, String> {
    let marked = [&[0xEF, 0xBB, 0xBF][..], &[0xFF, 0xFE], &[0xFE, 0xFF]].iter().any(|bom| bytes.starts_with(bom));
    // «Юникод» Блокнота без метки: нули — только вторые половины знаков, управляющих среди них нет
    let sign = |pair: &[u8]| pair[0] != 0 && (pair[1] != 0 || pair[0] >= b' ' || b"\t\r\n".contains(&pair[0]));
    let bare = !marked && bytes.contains(&0) && bytes.len().is_multiple_of(2) && bytes.chunks_exact(2).all(sign);
    // иначе ноль в тексте без метки — не текст: очень старая таблица или чужой файл под этим именем
    if !marked && !bare && bytes.contains(&0) {
        return Err(if ending == "xls" {
            "таблица Excel 95 или старше — не читается"
        } else {
            "это не текст и не таблица"
        }
        .into());
    }
    // UTF-8 или по метке, иначе — русская Windows
    let page = match bare {
        true => "utf-16le",
        false if marked || std::str::from_utf8(bytes).is_ok() => "utf-8",
        false => "windows-1251",
    };
    let text = charset::decode(bytes, Some(page));
    if text.trim_start().starts_with('<') {
        if text.contains("<Workbook") || text.contains(":Workbook") {
            return Ok(Book { sheets: book_2003(&text), whole: true });
        }
        let mut sheet = Sheet::default();
        html_to_text(&text).ok_or(BROKEN)?.lines().for_each(|line| sheet.add([(0, line.into())]));
        return Ok(Book { sheets: vec![sheet], whole: true });
    }
    let mut sheet = Sheet::default();
    if ending == "txt" {
        text.lines().for_each(|line| sheet.add(line.split('\t').map(Cow::Borrowed).enumerate()));
    } else {
        rows(&text, &mut sheet);
    }
    Ok(Book { sheets: vec![sheet], whole: true })
}

/// Строки csv: разделитель — чем делится первая строка, кавычки внутри значения удвоены, а перевод строки в них — часть значения.
fn rows(text: &str, sheet: &mut Sheet) {
    let first = text.lines().next().unwrap_or_default();
    let by = [';', '\t', ','].into_iter().max_by_key(|by| (first.matches(*by).count(), *by == ';')).unwrap_or(';');
    let (mut row, mut cell, mut quoted): (Vec<String>, String, bool) = (Vec::new(), String::new(), false);
    let mut signs = text.chars().peekable();
    while let Some(c) = signs.next() {
        match c {
            '"' if quoted && signs.peek() == Some(&'"') => cell.extend(signs.next()),
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            c if !quoted && c == by => row.push(std::mem::take(&mut cell)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                sheet.add(row.drain(..).map(Cow::Owned).enumerate());
            }
            c => cell.push(c), // кавычку не закрыли — до конца файла одна ячейка
        }
    }
    row.push(cell);
    sheet.add(row.into_iter().map(Cow::Owned).enumerate());
}

/// «Таблица XML 2003»: листы, строки и ячейки названы словами, пропущенные ячейки — номером следующей.
fn book_2003(xml: &str) -> Vec<Sheet> {
    let (mut sheets, mut row): (Vec<Sheet>, Vec<Cell>) = (Vec::new(), Vec::new());
    let (mut column, mut value, mut note) = (0usize, String::new(), false);
    for piece in pieces(xml) {
        match piece {
            Piece::Open("Worksheet", _) if sheets.len() == SHEETS => break,
            Piece::Open("Worksheet", tag) => sheets.push(Sheet::named(&attribute(tag, "Name").unwrap_or_default())),
            Piece::Open("Row", _) => column = 0,
            Piece::Close("Row") => sheets.iter_mut().last().into_iter().for_each(|sheet| sheet.add(row.drain(..))),
            Piece::Open("Cell", tag) => {
                column = attribute(tag, "Index").and_then(|at| at.parse::<usize>().ok()).map_or(column, |at| at.saturating_sub(1));
                value.clear();
            }
            Piece::Close("Cell") => {
                if row.len() < COLUMNS {
                    row.push((column, Cow::Owned(std::mem::take(&mut value))));
                }
                column = column.saturating_add(1);
            }
            // примечание к ячейке лежит внутри неё
            Piece::Open("Comment", _) => note = true,
            Piece::Close("Comment") => note = false,
            Piece::Text(text) if !note => value.push_str(&said(text)),
            _ => {}
        }
    }
    sheets
}
