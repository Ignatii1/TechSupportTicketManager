//! Вышла ли новая версия (1.11.0): один вопрос GitHub без единого слова о пользователе. Показывает `app/update.rs`.
// заготовка карточки U1 (docs/PLAN.md)

use crate::intraservice::Date;

/// Последний выпуск: «1.12.0» и его страница.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// Выпуск из ответа GitHub, если он новее `current`.
pub fn newer(_body: &str, _current: &str) -> Option<Release> {
    None
}

/// Спросить `api` (боевой — `https://api.github.com`).
pub fn check(_api: &str, _current: &str) -> Result<Option<Release>, String> {
    Err(String::new())
}

/// Пора ли спрашивать: раз в сутки.
pub fn due(_last: Option<Date>, _now: Date) -> bool {
    false
}
