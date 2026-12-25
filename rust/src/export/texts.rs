//! Текст со снимков заявки (1.12.0): файл `texts/<месяц>/<номер>.md` в базе — что написано на каждой картинке. Пишет его программа, читают
//! `Ctrl+K` и агент базы.
// заготовка карточки O2 (docs/PLAN.md)

use std::path::Path;

pub const TEXTS_FOLDER: &str = "texts";

/// Снимок, который читали.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    /// Номер файла в Интрасервисе — начало имени.
    pub file: i32,
    /// Имя на диске: «98765 — снимок.png».
    pub name: String,
    /// Размер в байтах: сменился — читать снова.
    pub size: u64,
    /// Строки сверху вниз (пусто — текста нет) или почему не прочитался.
    pub lines: Result<Vec<String>, String>,
}

/// Чьи это снимки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub id: i32,
    /// Папка месяца: «2026-12» или «без даты».
    pub month: String,
}

/// Путь файла от корня базы: `texts/2026-12/702180.md`.
pub fn file_of(_owner: &Owner) -> String {
    String::new()
}

/// Текст файла.
pub fn format(_owner: &Owner, _shots: &[Shot]) -> String {
    String::new()
}

/// Снимки из текста файла; не наш файл — None.
pub fn parse(_text: &str) -> Option<Vec<Shot>> {
    None
}

/// Слова со снимков заявки `id` этого месяца — для поиска и показа; нет файла — None.
pub fn words_of(_dir: &Path, _owner: &Owner) -> Option<String> {
    None
}
