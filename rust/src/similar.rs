//! Похожие решённые заявки из базы знаний: по словам названия, описания и ответа, которым заявку закрыли. Без сервера и без ИИ.

use crate::export::table::{self, Row};
use crate::rules::ClosedNames;
use std::collections::HashSet;
use std::path::Path;

/// О какой карточке спрашивают.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Question {
    /// Номер в Интрасервисе; своя задача — без номера.
    pub id: Option<i32>,
    pub title: String,
    pub description: String,
    pub service: String,
    /// Что сейчас открыто на доске: в базе такая заявка могла остаться закрытой.
    pub open: HashSet<i32>,
}

/// Похожая решённая.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Similar {
    pub id: i32,
    pub title: String,
    /// Когда закрыта, «дд.мм.гггг»; не известно — пусто.
    pub closed: String,
    /// Чем закрыли: последний публичный ответ; не было — пусто.
    pub solution: String,
    pub url: String,
    /// Файл заявки — путь от корня базы.
    pub file: String,
    /// Сколько ещё решённых с таким же по словам названием.
    pub repeats: usize,
}

/// Не больше пяти похожих, лучшая первой. `text_of` — текст файла заявки по пути от корня базы: спрашивается только у лучших по таблице.
pub fn similar(_question: &Question, _table: &[Row], _closed: &ClosedNames, _text_of: &dyn Fn(&str) -> Option<String>) -> Vec<Similar> {
    Vec::new()
}

/// Похожие из базы в папке; None — базы там нет (нет таблицы, она чужая или испорчена).
pub fn look(dir: &Path, question: &Question, closed: &ClosedNames) -> Option<Vec<Similar>> {
    let rows = table::read(dir)?;
    Some(similar(question, &rows, closed, &|file| crate::export::read::text(dir, file)))
}
