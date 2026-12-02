//! Что заход читает с сервера (`AutoSyncAsync` до применения, `RecheckAsync`, начало `CheckCommentsAsync`): мои открытые,
//! выпавшие из них карточки — по одной, переписку заявок, чей `Changed` сдвинулся. Доску не трогает: работает со снимком.

use super::{Fetched, Memory, Snapshot};
use crate::board::Date;
use crate::intraservice::{Client, MyOpen, Task};
use crate::rules::ClosedNames;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::sync::Mutex;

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
    let listed: HashSet<i32> = mine.rows.iter().map(|r| r.id).collect();
    let mut cards: Vec<_> = snap.cards.iter().filter(|c| !c.done && !listed.contains(&c.id)).collect();
    // сортировка устойчивая: равные остаются в порядке доски; None («ни разу») меньше любой даты
    cards.sort_by_key(|c| (memory.rechecked.get(&c.id).copied(), Reverse(mine.complete && c.assigned_to_me == Some(true)), c.last_sync_at));
    let ids: Vec<i32> = cards.iter().take(RECHECK_LIMIT).map(|c| c.id).collect();
    for id in &ids {
        memory.rechecked.insert(*id, now);
    }
    ids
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
    let changed_of = |id: i32, known: Option<Date>| {
        let listed = mine.rows.iter().find(|r| r.id == id).and_then(|r| r.changed);
        let reread = rechecked.iter().find(|(n, _)| *n == id).and_then(|(_, r)| r.as_ref().ok()?.changed);
        listed.or(reread).or(known)
    };
    let mut due: Vec<_> = snap
        .cards
        .iter()
        .filter_map(|c| {
            let changed = changed_of(c.id, c.server_changed)?;
            (c.comments_checked_for? != changed).then_some((c, changed))
        })
        .collect();
    due.sort_by_key(|(c, _)| (snap.selected.as_deref() != Some(c.key.as_str()), memory.comments_tried.get(&c.id).copied()));
    due.truncate(COMMENT_LIMIT);
    for (c, _) in &due {
        memory.comments_tried.insert(c.id, now);
    }
    due.into_iter().map(|(c, changed)| (c.id, changed)).collect()
}

/// Читает `items` по `PARALLEL` разом; ответы — в порядке `items`.
fn read_parallel<T: Copy + Sync, R: Send>(items: &[T], read: impl Fn(T) -> R + Sync) -> Vec<R> {
    let queue = Mutex::new(items.iter().copied().enumerate());
    let results = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..PARALLEL {
            s.spawn(|| {
                loop {
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some((i, item)) = next else { break };
                    let r = read(item);
                    results.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    results.sort_by_key(|r| r.0);
    results.into_iter().map(|r| r.1).collect()
}

/// Весь заход по сети: мои открытые (`Client::my_open_as` — «кто я» из памяти, нет его — спросить и запомнить), затем
/// перечитывание (`recheck_queue`) и переписка (`comments_due`, первая страница истории) — по `PARALLEL` разом. Список не
/// пришёл совсем (строк нет, есть ошибка) — дальше не идёт. `closed` — закрытые названия из настроек.
pub fn fetch(client: &Client, snap: &Snapshot, closed: &ClosedNames, memory: &mut Memory, now: Date) -> Fetched {
    let mine = client.my_open_as(memory.me.as_ref(), closed);
    if mine.me.is_some() {
        memory.me.clone_from(&mine.me);
    }
    if mine.rows.is_empty() && !mine.error.is_empty() {
        return Fetched { mine, ..Fetched::default() };
    }
    let queue = recheck_queue(snap, &mine, memory, now);
    let rechecked: Vec<_> = queue.iter().copied().zip(read_parallel(&queue, |id| client.get_task(id))).collect();
    let due = comments_due(snap, &mine, &rechecked, memory, now);
    let pages = read_parallel(&due, |(id, _)| client.get_lifetime_page(id, 1));
    let lifetimes = due.into_iter().zip(pages).map(|((id, changed), page)| (id, changed, page)).collect();
    Fetched { mine, rechecked, lifetimes }
}
