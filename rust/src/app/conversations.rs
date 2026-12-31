//! Переписка карточек в окне (`_commentCache`, `ShowComments`, `_commentsShownFor`): что прочитано и лежит в памяти,
//! и что сейчас показано в панели. Правило свежести и «в память и, если выбрана, в панель» — здесь, в одном месте.

use super::autosync::COMMENT_CACHE;
use super::work::Runs;
use crate::autosync::apply;
use crate::board::Date;
use crate::intraservice::LifetimePage;
use std::collections::HashMap;
use std::time::Instant;

/// Что показано в панели: чья переписка и что прочиталось (строки выводятся из страницы при каждом показе — глаз их
/// меняет); `newest` — самый новый комментарий для «прочитано», только если переписка прочиталась (ошибка — `None`:
/// «прочитано» не ставится).
struct Shown {
    key: String,
    life: Result<LifetimePage, String>,
    newest: Option<Option<Date>>,
}

#[derive(Default)]
pub(super) struct Conversations {
    /// Ключ карточки → когда прочитана и страница; живёт `COMMENT_CACHE`.
    cache: HashMap<String, (Instant, LifetimePage)>,
    shown: Option<Shown>,
    /// Тихие чтения и «Обновить переписку», на которые ещё не ответили.
    pub reads: Runs,
}

impl Conversations {
    /// Страница в памяти, если ей меньше `COMMENT_CACHE`.
    pub fn fresh(&self, key: &str) -> Option<&LifetimePage> {
        self.cache.get(key).filter(|(at, _)| at.elapsed() < COMMENT_CACHE).map(|(_, page)| page)
    }

    /// Страницу положили в память после `asked`: та, что была спрошена раньше, уже не новее.
    pub fn newer_than(&self, key: &str, asked: Instant) -> bool {
        self.cache.get(key).is_some_and(|(at, _)| *at > asked)
    }

    /// F5: статусы сменились — переписка, скорее всего, тоже (`_commentCache.Clear()`); панель остаётся как была.
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// В заявку написали мы: прочитанное раньше уже не то; панель остаётся как была, пока не придёт новое.
    pub fn forget(&mut self, key: &str) {
        self.cache.remove(key);
    }

    /// Ответ по переписке: прочиталась — в память; карточка выбрана — ещё и в панель.
    pub fn take(&mut self, key: &str, life: &Result<LifetimePage, String>, selected: bool) {
        if let Ok(page) = life {
            self.cache.insert(key.to_string(), (crate::clock::instant(), page.clone()));
        }
        if selected {
            self.show(key, life);
        }
    }

    /// В панель: чья переписка и что (`ShowComments`).
    pub fn show(&mut self, key: &str, life: &Result<LifetimePage, String>) {
        let newest = life.as_ref().ok().map(apply::newest_comment);
        self.shown = Some(Shown { key: key.to_string(), life: life.clone(), newest });
    }

    /// Чужая и устаревшая переписка с экрана уходит, пока не придёт новая (`LoadComments`).
    pub fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// Выбрали карточку: её переписка из памяти, если свежая; нет — панель пуста, пока тихое чтение не принесёт новую.
    pub fn select(&mut self, key: &str) {
        match self.fresh(key).cloned() {
            Some(page) => self.show(key, &Ok(page)),
            None => self.forget_shown(),
        }
    }

    /// Что прочиталось и показано у этой карточки; `None` — переписка ещё грузится (или показана другая).
    pub fn life_of(&self, key: &str) -> Option<&Result<LifetimePage, String>> {
        self.shown.as_ref().filter(|s| s.key == key).map(|s| &s.life)
    }

    /// Её переписка сейчас на экране — F5 перечитает её заодно.
    pub fn is_shown(&self, key: &str) -> bool {
        self.shown.as_ref().is_some_and(|s| s.key == key)
    }

    /// Самый новый показанный комментарий карточки; `None` — её переписка не показана или не прочиталась.
    pub fn newest_shown(&self, key: &str) -> Option<Option<Date>> {
        self.shown.as_ref().filter(|s| s.key == key).and_then(|s| s.newest)
    }
}
