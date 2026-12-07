//! Переписка выбранной заявки в панели: события истории → строки (`MainViewModel.ToRows`, `CommentRow`).

use crate::intraservice::{Date, Event};

/// Строка переписки: комментарий и/или смена статуса (`CommentRow`). `text` — None у простой смены статуса; `status` —
/// название нового статуса, только там, где он поменялся.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub author: String,
    pub date: Option<Date>,
    pub text: Option<String>,
    pub internal: bool,
    pub status: Option<String>,
}

/// События API → строки панели: свежие сверху, чип статуса — только там, где статус отличается от следующей (более старой)
/// записи; сортировка устойчивая (`ToRows`).
pub fn to_rows(_events: &[Event]) -> Vec<Row> {
    // заглушка карточки Б2-1: строк нет
    Vec::new()
}
