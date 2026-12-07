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

/// 0001-01-01 00:00 UTC — `DateTimeOffset.MinValue`.
const MIN_TIMESTAMP: i64 = -62_135_596_800;

/// События API → строки панели: свежие сверху, чип статуса — только там, где статус отличается от следующей (более старой)
/// записи; сортировка устойчивая (`ToRows`).
pub fn to_rows(events: &[Event]) -> Vec<Row> {
    // без даты — как DateTimeOffset.MinValue: в конец; sort_by_key устойчива
    let mut sorted: Vec<&Event> = events.iter().collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.date.map_or((MIN_TIMESTAMP, 0), |d| (d.timestamp(), d.timestamp_subsec_nanos()))));
    sorted
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let changed = !e.status.is_empty() && sorted.get(i + 1).is_none_or(|next| next.status != e.status);
            Row {
                author: if e.author.is_empty() { "—".into() } else { e.author.clone() },
                date: e.date,
                text: e.comment.clone().filter(|c| !c.trim().is_empty()),
                internal: e.is_public == Some(false),
                status: changed.then(|| e.status.clone()),
            }
        })
        .collect()
}
