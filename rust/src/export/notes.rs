//! Заметки карточки — раздел «Мои заметки» файла заявки (1.13.0): по нему их видит агент. Пишет раздел заход (`sync`), а выгрузка,
//! переписывая файл, переносит его из прежнего.

use super::run::Turn;
use crate::board::Board;
use chrono::NaiveDateTime;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// Раздел — перед «## Переписка».
pub const HEADING: &str = "Мои заметки";

/// Заметка в файле: минута и текст — уже так, как лежит в файле (экранирован, пароли скрыты).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Noted {
    pub when: NaiveDateTime,
    pub md: String,
}

impl Noted {
    /// Заметка со словами человека.
    pub fn new(when: NaiveDateTime, text: &str) -> Noted {
        Noted { when, md: text.to_string() } // заготовка К2
    }
}

/// Заметки одной карточки доски, старые — первыми.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardNotes {
    pub id: i32,
    /// Когда завели карточку: заметки в файле старше неё — от прежней карточки этой заявки.
    pub since: NaiveDateTime,
    pub notes: Vec<Noted>,
}

/// Все карточки с номером — и из «Готово», и без заметок: последнюю заметку могли удалить.
pub fn of_board(_board: &Board) -> Vec<CardNotes> {
    Vec::new() // заготовка К2
}

/// Заметки из раздела файла заявки; раздела нет или файл не наш — пусто.
pub fn read(_text: &str) -> Vec<Noted> {
    Vec::new() // заготовка К2
}

/// Файл заявки с такими заметками; пусто — без раздела. Не наш файл — как был. Остальное в файле — до знака прежнее.
pub fn put(text: &str, _notes: &[Noted]) -> String {
    text.to_string() // заготовка К2
}

/// Что должно лежать в файле: заметки старше карточки — как в нём, остальные — с карточки; по времени.
pub fn merged(_in_file: &[Noted], card: &CardNotes) -> Vec<Noted> {
    card.notes.clone() // заготовка К2
}

/// Привести файлы заявок к заметкам карточек. `known` — что уже сверено в этот запуск: такую карточку файл не читает. Файла в базе ещё нет — в
/// другой раз. Пишет в очередь с выгрузками (`turn`). Сколько файлов записано; первая ошибка — остальные карточки идут дальше.
pub fn sync(
    _dir: &Path,
    _cards: &[CardNotes],
    _known: &mut HashMap<i32, CardNotes>,
    _turn: &Turn,
    _stop: &AtomicBool,
) -> (usize, Option<String>) {
    (0, None) // заготовка К2
}
