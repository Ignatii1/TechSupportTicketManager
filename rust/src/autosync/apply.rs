//! Что заход меняет на доске (`AutoSyncAsync` после запросов, `CheckCommentsAsync` после ответа, `LogRecheckFailures`,
//! `AutoSyncSkip`, `AutoSyncFailed`): одним шагом, в потоке окна, по доске такой, какая она в конце захода.

use super::{Fetched, Memory, News, Outcome};
use crate::board::{Board, Date, Ticket};
use crate::intraservice::LifetimePage;
use crate::settings::Settings;

/// С чем применяется заход: настройки (адрес ссылки новой карточки), сохранённый список «не возвращать на доску»
/// (`AutoSyncSkipIds`; None — автообновление ещё не запускалось), идёт ли F5 (тогда о закрытых не уведомляем — он спросит
/// сам) и «сейчас».
pub struct Context<'a> {
    pub settings: &'a Settings,
    pub saved_skip: Option<&'a [i32]>,
    pub refreshing: bool,
    pub now: Date,
}

/// Итог применения.
#[derive(Clone, Debug)]
pub struct Applied {
    pub outcome: Outcome,
    pub news: News,
    /// Строки для errors.log, уже целиком («Автообновление: …»), по порядку.
    pub log: Vec<String>,
    /// Новый список «не возвращать на доску» (по возрастанию), если его надо записать (`SaveSkip`); None — писать нечего.
    pub skip: Option<Vec<i32>>,
    /// Карточки, к которым заход что-то применил (перерисовать, записать доску).
    pub changed: Vec<String>,
    /// Заход добавил или перенёс карточки — перерисовать всю доску.
    pub moved: bool,
    /// Прочитанная без ошибки переписка: ключ карточки и страница — для панели (выбранная) и кэша переписки.
    pub lifetimes: Vec<(String, LifetimePage)>,
}

/// Применить прочитанное (`AutoSyncAsync`): список не пришёл совсем — «не удалось», доска не тронута. Иначе: мои открытые,
/// что на доске, — `sync::apply` и жизненный цикл (`rules::track`); новые — во «Входящие» сверху (`refresh::new_card`),
/// кроме пропусков (`rules::skip`/`to_add`); перечитанные — `sync::apply`, сбои — в лог по разу на заявку; о закрытых —
/// только тех, что стали закрытыми сейчас, и не во время F5; выпавшие — жизненный цикл по перечитанным (статус-заглушка
/// ничего не решает); переписка — отсчёт при первой встрече, бейдж по `rules::unread`, сбои — в лог по разу; снова
/// открытые — из «Готово» во «Входящие», переданные — новость; ответ инициатора карточке в «Ждёт ответа» из этого списка —
/// «В работе». Список пришёл не весь — новости есть, исход «не удалось». Память — `memory` (лог по разу, «обновлено»,
/// закрытые для заголовка).
pub fn apply(board: &mut Board, fetched: Fetched, memory: &mut Memory, ctx: &Context) -> Applied {
    let _ = (board, fetched, memory, ctx);
    // заглушка карточки 5-2: заведомо неверный итог — код пишет строитель
    Applied {
        outcome: Outcome::Done,
        news: News::default(),
        log: Vec::new(),
        skip: None,
        changed: Vec::new(),
        moved: false,
        lifetimes: Vec::new(),
    }
}

/// Самая свежая дата среди записей истории с комментарием (`MarkCommentsSeen`: `Max` по тем, у кого `Text` не null); записей
/// с комментарием нет, или у них нет даты, — None.
pub fn newest_comment(page: &LifetimePage) -> Option<Date> {
    let _ = page;
    None // заглушка карточки 5-2
}

/// «Прочитано» одной карточки (`MarkCommentsSeen`): «прочитано до» — не раньше `newest` (нет его или он не новее — как было),
/// бейдж всегда гаснет.
pub fn mark_seen(t: &mut Ticket, newest: Option<Date>) {
    let _ = (t, newest); // заглушка карточки 5-2
}
