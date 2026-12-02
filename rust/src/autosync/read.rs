//! Что заход читает с сервера (`AutoSyncAsync` до применения, `RecheckAsync`, начало `CheckCommentsAsync`): мои открытые,
//! выпавшие из них карточки — по одной, переписку заявок, чей `Changed` сдвинулся. Доску не трогает: работает со снимком.

use super::{Fetched, Memory, Snapshot};
use crate::board::Date;
use crate::intraservice::{Client, MyOpen, Task};
use crate::rules::ClosedNames;

/// ponytail: выпавшие из моих открытых перечитываются по одной — не больше стольких за заход, по кругу попыток
/// (`AutoSyncRecheckLimit`). Чужих заявок на доске станут десятки — перейти на один список по номерам.
pub const RECHECK_LIMIT: usize = 20;

/// ponytail: переписку — только у заявок, чей `Changed` сдвинулся, не больше стольких за заход (`AutoSyncCommentLimit`).
pub const COMMENT_LIMIT: usize = 10;

/// Сколько запросов одновременно (у C# — `SemaphoreSlim(4)`).
pub const PARALLEL: usize = 4;

/// Кого перечитать (`recheck` в `AutoSyncAsync`): карточки не в «Готово», которых нет в списке моих открытых, — сначала те,
/// кого дольше не пробовали (`memory.rechecked`; ни разу — раньше всех), среди равных — только что выпавшие из моих (список
/// целый — `mine.complete` — и карточка была моей), потом — давно не обновлявшиеся (`last_sync_at`, нет его — раньше всех); не больше
/// `RECHECK_LIMIT`. Отмечает попытку (`memory.rechecked[id] = now`). Номера — в порядке очереди.
pub fn recheck_queue(snap: &Snapshot, mine: &MyOpen, memory: &mut Memory, now: Date) -> Vec<i32> {
    let _ = (snap, mine, memory, now);
    todo!("карточка 5-1")
}

/// Чью переписку прочитать (`CheckCommentsAsync`, до запросов): карточки, чей `Changed` — из строки списка, из перечитанной
/// сейчас или известный доске (`server_changed`) — есть и не равен `comments_checked_for`; первая встреча
/// (`comments_checked_for` нет) — без запроса (отсчёт ставит `apply`). Выбранная — первой, потом — кого дольше не пробовали
/// (`memory.comments_tried`), среди равных — порядок доски; не больше `COMMENT_LIMIT`. Отмечает попытку. Ответ — номер и
/// `Changed`, на который читаем.
pub fn comments_due(
    snap: &Snapshot,
    mine: &MyOpen,
    rechecked: &[(i32, Result<Task, String>)],
    memory: &mut Memory,
    now: Date,
) -> Vec<(i32, Date)> {
    let _ = (snap, mine, rechecked, memory, now);
    todo!("карточка 5-1")
}

/// Весь заход по сети: мои открытые (`Client::my_open_as` — «кто я» из памяти, нет его — спросить и запомнить), затем
/// перечитывание (`recheck_queue`) и переписка (`comments_due`, первая страница истории) — по `PARALLEL` разом. Список не
/// пришёл совсем (строк нет, есть ошибка) — дальше не идёт. `closed` — закрытые названия из настроек.
pub fn fetch(client: &Client, snap: &Snapshot, closed: &ClosedNames, memory: &mut Memory, now: Date) -> Fetched {
    let _ = (client, snap, closed, memory, now);
    todo!("карточка 5-1")
}
