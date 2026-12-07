//! ЗАГЛУШКИ карточки Б1-1 (тестер): правила имён вложений панели — настоящие пишет строитель.

use std::path::{Path, PathBuf};

/// Имя для окна «Сохранить» (`Attachments.SaveName`).
pub fn save_name(_file_id: i32, _name: &str) -> String {
    String::new()
}

/// Путь вложения в папке временных панели (`Attachments.CachePath`).
pub fn cache_path(_folder: &Path, _file_id: i32, _name: &str) -> PathBuf {
    PathBuf::new()
}

/// Запустит ли Windows такое вложение (`Attachments.Runs`).
pub fn runs(_name: &str) -> bool {
    false
}

/// Папка вложений заявки под кэшем: `{cache_root}/{ключ сервера}/{ticket}`.
pub fn files_folder(_cache_root: &Path, _server: &str, _ticket: i32) -> PathBuf {
    PathBuf::new()
}
