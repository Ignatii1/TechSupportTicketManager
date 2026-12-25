//! Очередь снимков (1.12.0): что в базе ещё не прочитано и сколько прочесть за заход.
// заготовка карточки O3 (docs/PLAN.md)

use crate::ocr::Reader;
use std::path::Path;
use std::time::Duration;

/// Сколько снимков и времени — одному заходу: остальное дочитают следующие.
#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub pictures: usize,
    pub time: Duration,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget { pictures: 300, time: Duration::from_secs(60) }
    }
}

/// Что сделал заход и что осталось.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Снимков в базе и сколько из них разобрано (и те, где текста нет или что не читаются).
    pub total: usize,
    pub done: usize,
    /// Прочитано этим заходом.
    pub read: usize,
    /// Чего нет для чтения (Windows без русского распознавания) или что сломалось; пусто — всё хорошо.
    pub problem: String,
}

/// Прочесть, сколько успеем: сначала заявки доски `first`, потом свежие месяцы.
pub fn run(_dir: &Path, _first: &[i32], _reader: &Reader, _budget: Budget, _stop: &dyn Fn() -> bool) -> Outcome {
    Outcome::default()
}
