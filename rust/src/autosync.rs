//! Автообновление доски (`ViewModels/MainViewModel.AutoSync.cs`): раз в `AutoSyncMinutes` тихо делает то же, что импорт и
//! F5, только без окон. Новые заявки на меня — во «Входящие», статусы — на карточки, о закрытых — уведомление (по щелчку —
//! вопрос F5), снова открытые — из «Готово» во «Входящие», переданные — уведомление, новые чужие комментарии — бейдж и
//! уведомление, ответ инициатора — «Ждёт ответа» снова «В работе». Сам в «Готово» не переносит и в Интрасервис не пишет.
//!
//! Заход — в три части: снимок доски (`Snapshot`, в потоке окна) → чтение с сервера (`read::fetch`, в своём потоке, доску не
//! трогает) → одно применение к доске (`apply::apply`, снова в потоке окна). Правила — `rules.rs` (слой 1), что синхронизация
//! меняет в карточке — `sync.rs`, новая карточка и закрытые — `refresh.rs`; тексты уведомлений и строка заголовка —
//! `news.rs`; список «не возвращать на доску» на диске — `skip.rs`.
//!
//! Отличия от C# (сознательные): настройки читаются один раз при запуске — «сменили учётную запись посреди захода»
//! (`StillCurrent`, исход `Dropped`) не бывает; карточки меняются одним шагом в конце захода (у C# статусы из списка — в
//! начале, жизненный цикл — в конце), поэтому заход видит доску такой, какая она в его конце: удалённую за время захода
//! карточку он просто не находит.

pub mod apply;
pub mod news;
pub mod read;
pub mod skip;

use crate::board::{Board, Date};
use crate::intraservice::{Event, LifetimePage, MyOpen, Task, User};
use crate::rules::ClosedNames;
use std::collections::{HashMap, HashSet};

/// Карточка доски с номером, какой её видит заход в начале (снимок в потоке окна).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub key: String,
    pub id: i32,
    /// В «Готово».
    pub done: bool,
    pub assigned_to_me: Option<bool>,
    pub last_sync_at: Option<Date>,
    /// `Changed` заявки, известный доске (в памяти: ставит `sync::apply`, новая карточка — из строки списка).
    pub server_changed: Option<Date>,
    pub comments_checked_for: Option<Date>,
}

/// Снимок доски для захода: карточки с номером в порядке доски и выбранная (её переписка — первой).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub cards: Vec<Card>,
    pub selected: Option<String>,
}

/// Что заход помнит между заходами — в памяти, на время запуска (поля `MainViewModel`). Пока заход идёт, память у его
/// потока (`Option::take` в окне): второй заход в это время не начинается.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    /// «Кто я» — спрашивается один раз за запуск (`_me`).
    pub me: Option<User>,
    /// Когда заход пробовал перечитать заявку (`_rechecked`): очередь — по попыткам.
    pub rechecked: HashMap<i32, Date>,
    /// Когда пробовал прочитать переписку (`_commentsTried`).
    pub comments_tried: HashMap<i32, Date>,
    /// Чей сбой перечитывания уже в логе (`_recheckFailed`).
    pub recheck_failed: HashSet<i32>,
    /// Чей сбой чтения переписки уже в логе (`_commentsFailed`).
    pub comments_failed: HashSet<i32>,
    /// Последняя ошибка захода, что уже в логе (`_autoSyncError`).
    pub last_error: String,
    /// «В списке нет Changed» уже в логе (`_noChangedLogged`).
    pub no_changed_logged: bool,
    /// Последний удачный заход (`_autoSyncAt`): «обновлено ЧЧ:ММ».
    pub synced_at: Option<Date>,
    /// Последний заход не удался: «не удалось обновить».
    pub failed: bool,
    /// Закрытые статусы последнего удачного захода (`_autoSyncClosed`) — для счётчика в заголовке.
    pub closed: ClosedNames,
}

/// Всё, что заход прочитал с сервера; доску не трогает.
#[derive(Clone, Debug, Default)]
pub struct Fetched {
    /// Мои открытые (`FetchMyOpenAsync`): строки, целый ли список, ошибка, закрытые названия, кто я.
    pub mine: MyOpen,
    /// Перечитанные по одной, в порядке очереди: номер и ответ.
    pub rechecked: Vec<(i32, Result<Task, String>)>,
    /// Прочитанная переписка: номер, `Changed`, на который её читали, и первая страница истории.
    pub lifetimes: Vec<(i32, Date, Result<LifetimePage, String>)>,
}

/// Чем кончился заход (`AutoSyncOutcome`): дошёл до конца или не удался («не удалось обновить»). «Не начинался» решает окно
/// (идёт импорт, F5 или прошлый заход), «брошен» у прототипа не бывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Failed,
}

/// Что изменилось за заход — для одного общего уведомления (`AutoSyncNews`). Карточки — ключами; комментарии — свежие
/// первыми, у ответа инициатора его ответ — первым.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    pub added: Vec<String>,
    pub closed: Vec<String>,
    pub commented: Vec<(String, Vec<Event>)>,
    pub answered: Vec<(String, Vec<Event>)>,
    pub reopened: Vec<String>,
    pub reassigned: Vec<String>,
}

impl News {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.closed.is_empty()
            && self.commented.is_empty()
            && self.answered.is_empty()
            && self.reopened.is_empty()
            && self.reassigned.is_empty()
    }
}

impl Snapshot {
    /// Карточки доски с номером, в порядке доски; `selected` — ключ выбранной карточки (пусто — никакой).
    pub fn of(board: &Board, selected: &str) -> Snapshot {
        let cards = board
            .all()
            .filter_map(|t| {
                Some(Card {
                    key: t.id.clone(),
                    id: t.intraservice_id?,
                    done: t.status == crate::board::Status::Done,
                    assigned_to_me: t.assigned_to_me,
                    last_sync_at: t.last_sync_at,
                    server_changed: t.server_changed,
                    comments_checked_for: t.comments_checked_for,
                })
            })
            .collect();
        let selected = (!selected.is_empty()).then(|| selected.to_string());
        Snapshot { cards, selected }
    }
}
