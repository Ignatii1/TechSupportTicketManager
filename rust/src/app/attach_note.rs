//! Скриншот, файл, письмо — заметкой на открытую карточку (1.15.0): вставка и перетаскивание. Сами файлы кладёт в базу `export/notes.rs`.

use std::path::{Path, PathBuf};

/// Как файл заметки назван человеку: «скриншот 14:05» или своё имя, без «заметка … — ».
// ponytail: заготовка — пусто
pub fn shown_name(name: &str) -> String {
    let _ = name;
    String::new()
}

/// Файлы, что тащат из Проводника: winit говорит о каждом отдельно, а бросок — один.
// ponytail: заготовка — ничего не помнит
#[derive(Debug, Default)]
pub struct Drag {}

impl Drag {
    /// Файл над окном (`HoveredFile`).
    pub fn hover(&mut self, file: &Path) {
        let _ = file;
    }

    /// Унесли (`HoveredFileCancelled`) — или мышь ходит уже без файлов.
    pub fn leave(&mut self) {}

    /// Файл отпустили над окном (`DroppedFile`).
    pub fn drop(&mut self, file: PathBuf) {
        let _ = file;
    }

    /// Сколько файлов сейчас над окном; 0 — подсказки нет.
    pub fn over(&self) -> usize {
        0
    }

    /// Всё, что отпустили, — один раз.
    pub fn take(&mut self) -> Vec<PathBuf> {
        Vec::new()
    }
}
