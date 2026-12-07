//! «Спросить базу знаний»: запрос агенту и где файл заявки в базе (`KnowledgeAsk`, `KnowledgeExport.FileInBase`).

use crate::intraservice::Found;
use std::path::Path;

/// Сколько знаков текста заявки кладётся в запрос (`MaxTicketChars`).
pub const MAX_TICKET_CHARS: usize = 60_000;

/// Файл заявки в базе: есть, устарел, нет, проверить не удалось (`KnowledgeAsk.BaseFile`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Present,
    Stale,
    Missing,
    Unknown,
}

// заглушки карточки Б2-1: пусто и «не удалось проверить»
pub fn request(_id: i32, _title: &str, _url: &str, _file: &str, _place: Place, _ticket: &str) -> String {
    String::new()
}

pub fn cut(_text: &str, _max: usize, _whole: &str) -> String {
    String::new()
}

pub fn whole(_place: Place, _url: &str) -> String {
    String::new()
}

pub fn file_in_base(_dir: &Path, _row: &Found) -> (String, Place) {
    (String::new(), Place::Unknown)
}
