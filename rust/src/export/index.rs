//! Указатель базы знаний (1.8.0): строка на заявку в одном файле рядом с данными программы — по нему `Ctrl+K` ищет во всём, что выгружено,
//! не держа базу в памяти и не открывая тысячи файлов.

use std::path::Path;

/// Файл указателя — в папке данных программы, не в базе: он выводится из неё и в GitHub не нужен.
pub const INDEX_FILE: &str = "base-index.tsv";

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

/// Привести указатель `index` к папке базы `dir`: прочесть новые и изменившиеся файлы, забыть исчезнувшие.
pub fn refresh(_dir: &Path, _index: &Path, _told: &mut dyn FnMut(Progress), _stop: &dyn Fn() -> bool) -> Refreshed {
    Refreshed::Same
}

/// Заявки со всеми словами строки, первые `limit`; `number` — заявка с этим номером первой. None — указателя этой базы ещё нет.
pub fn find(_dir: &Path, _index: &Path, _line: &str, _number: Option<i32>, _limit: usize) -> Option<Found> {
    None
}
