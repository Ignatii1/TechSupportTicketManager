//! Файл заявки из базы — обратно в слова человека: описание и комментарии, разметка снята (`export::escape` наоборот).

use std::path::Path;

/// Запись переписки из файла заявки.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comment {
    /// Как в файле: «12.10.2026 09:42» или «без даты».
    pub when: String,
    pub author: String,
    pub internal: bool,
    /// Новый статус, если он на этой записи сменился.
    pub status: String,
    pub text: String,
}

/// Текст файла заявки по пути от корня базы; путь вон из базы, нет файла, не прочитать — None.
pub fn text(_dir: &Path, _file: &str) -> Option<String> {
    None
}

/// Без разметки, что добавила выгрузка.
pub fn plain(text: &str) -> String {
    text.to_string()
}

/// Раздел «Описание»; описания нет — пусто.
pub fn description(_text: &str) -> String {
    String::new()
}

/// Раздел «Переписка» по порядку файла.
pub fn comments(_text: &str) -> Vec<Comment> {
    Vec::new()
}
