//! Что заход меняет на доске (`AutoSyncAsync` после запросов, `CheckCommentsAsync` после ответа, `LogRecheckFailures`,
//! `AutoSyncSkip`, `AutoSyncFailed`): одним шагом, в потоке окна, по доске такой, какая она в конце захода.

use super::{Fetched, Memory, News, Outcome};
use crate::board::{Board, Date, Status, Ticket};
use crate::intraservice::parse::is_resolved_status;
use crate::intraservice::{Event, Found, LifetimePage, Task};
use crate::rules::{self, Lifecycle};
use crate::settings::Settings;
use crate::{refresh, sync};
use std::collections::{HashMap, HashSet};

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
    let mine = &fetched.mine;
    let mut out = Applied {
        outcome: Outcome::Done,
        news: News::default(),
        log: Vec::new(),
        skip: None,
        changed: Vec::new(),
        moved: false,
        lifetimes: Vec::new(),
    };
    if mine.rows.is_empty() && !mine.error.is_empty() {
        fail(memory, &mut out, &mine.error);
        return out;
    }
    let now = ctx.now;
    // повтор номера в списке — первая строка; порядок — как пришли
    let mut listed: HashMap<i32, &Found> = HashMap::new();
    let mut listed_ids = Vec::new();
    for f in &mine.rows {
        if let std::collections::hash_map::Entry::Vacant(e) = listed.entry(f.id) {
            e.insert(f);
            listed_ids.push(f.id);
        }
    }
    let cards: Vec<(String, i32)> = board.all().filter_map(|t| Some((t.id.clone(), t.intraservice_id?))).collect();
    let mut lifecycle: Vec<(String, Option<bool>, Lifecycle)> = Vec::new();

    // мои открытые, что уже на доске: общее правило синхронизации; жизненный цикл только считаем — применим в конце
    for (key, id) in &cards {
        let Some(row) = listed.get(id) else { continue };
        let Some(t) = board.find_mut(key) else { continue };
        sync::apply(t, *id, &as_task(row), now);
        let (assigned, event) = rules::track(t.assigned_to_me, true, mine.complete, t.status == Status::Done, None);
        lifecycle.push((key.clone(), assigned, event));
        note_changed(&mut out.changed, key);
    }
    if !memory.no_changed_logged && !mine.rows.is_empty() && mine.rows.iter().all(|f| f.changed.is_none()) {
        memory.no_changed_logged = true;
        out.log.push("Автообновление: в списке заявок нет поля Changed — новые комментарии не отслеживаются".into());
    }

    // новые — во «Входящие» сверху, кроме удалённых с доски и открытых до первого автообновления
    let on_board = board.numbers();
    let (skip, persist) = rules::skip(ctx.saved_skip, &listed_ids, &on_board, mine.complete);
    if persist && ctx.saved_skip.is_none_or(|saved| skip != saved.iter().copied().collect::<HashSet<i32>>()) {
        let mut sorted: Vec<i32> = skip.iter().copied().collect();
        sorted.sort_unstable();
        out.skip = Some(sorted);
    }
    for id in rules::to_add(&listed_ids, &on_board, &skip) {
        let t = refresh::new_card(listed[&id], ctx.settings, now);
        out.news.added.push(t.id.clone());
        board.insert(t);
    }
    out.moved = !out.news.added.is_empty();

    // выпавшие из моих открытых перечитаны по одной
    let before: HashMap<String, String> =
        cards.iter().filter_map(|(k, _)| Some((k.clone(), board.find(k)?.external_status.clone().unwrap_or_default()))).collect();
    let fresh = apply_rereads(board, &fetched, memory, &mut out, now);
    if !ctx.refreshing {
        out.news.closed = refresh::closed_to_move(board, &fresh, &mine.closed)
            .into_iter()
            .filter(|k| !before.get(k).is_some_and(|st| mine.closed.contains(st)))
            .collect();
    }
    for (key, _) in cards.iter().filter(|(_, id)| !listed.contains_key(id)) {
        let Some(t) = board.find(key) else { continue };
        let closed = (fresh.contains(key) && t.external_status.as_deref().is_some_and(is_resolved_status))
            .then(|| mine.closed.contains(t.external_status.as_deref().unwrap_or_default()));
        let (assigned, event) = rules::track(t.assigned_to_me, false, mine.complete, t.status == Status::Done, closed);
        lifecycle.push((key.clone(), assigned, event));
    }

    let fresh_comments = apply_comments(board, &cards, &fetched, memory, &mut out);
    apply_lifecycle(board, &lifecycle, ctx, &mut out);
    apply_answers(board, fresh_comments, &listed, ctx, &mut out);

    if !mine.error.is_empty() {
        fail(memory, &mut out, &mine.error); // пришли не все страницы — что пришло, уже разобрано
        return out;
    }
    memory.last_error.clear();
    memory.synced_at = Some(now);
    memory.failed = false;
    memory.closed = mine.closed.clone();
    out
}

/// Заход не удался (`AutoSyncFailed`): «не удалось обновить»; в лог — раз, пока ошибка та же.
fn fail(memory: &mut Memory, out: &mut Applied, error: &str) {
    out.outcome = Outcome::Failed;
    memory.failed = true;
    memory.synced_at = None;
    if memory.last_error != error {
        memory.last_error = error.to_string();
        out.log.push(format!("Автообновление: {error}"));
    }
}

fn note_changed(changed: &mut Vec<String>, key: &str) {
    if !changed.iter().any(|k| k == key) {
        changed.push(key.to_string());
    }
}

/// Строка списка как заявка (`AsTask`): полей карточки и вложений она не несёт.
fn as_task(f: &Found) -> Task {
    Task {
        id: f.id,
        name: f.name.clone(),
        status: f.status.clone(),
        description: f.description.clone(),
        creator: f.creator.clone(),
        executors: f.executors.clone(),
        executor_group: f.executor_group.clone(),
        changed: f.changed,
        creator_phone: f.creator_phone.clone(),
        creator_email: f.creator_email.clone(),
        cut_description: f.cut_description.clone(),
        ..Task::default()
    }
}

/// Перечитанные: ответ — на каждую карточку с этим номером (их ключи — результат), сбой — в лог по разу на заявку, пока она
/// снова не перечитается (`LogRecheckFailures`).
fn apply_rereads(board: &mut Board, fetched: &Fetched, memory: &mut Memory, out: &mut Applied, now: Date) -> Vec<String> {
    let mut fresh = Vec::new();
    let mut first = Vec::new();
    for (id, result) in &fetched.rechecked {
        match result {
            Ok(task) => {
                memory.recheck_failed.remove(id);
                let keys: Vec<String> = board.all().filter(|t| t.intraservice_id == Some(*id)).map(|t| t.id.clone()).collect();
                for key in keys {
                    if let Some(t) = board.find_mut(&key) {
                        sync::apply(t, *id, task, now);
                    }
                    note_changed(&mut out.changed, &key);
                    fresh.push(key);
                }
            }
            Err(error) => {
                if memory.recheck_failed.insert(*id) {
                    first.push(format!("#{id}: {error}"));
                }
            }
        }
    }
    if !first.is_empty() {
        out.log.push(format!("Автообновление: не удалось перечитать\n{}", first.join("\n")));
    }
    fresh
}

/// Переписка (`CheckCommentsAsync` после ответа): отсчёт при первой встрече, потом прочитанные — бейдж по `rules::unread`,
/// сбой — в лог по разу на заявку. Ответ — карточки, где чужих комментариев прибавилось, со свежими (свежие первыми).
fn apply_comments(
    board: &mut Board,
    cards: &[(String, i32)],
    fetched: &Fetched,
    memory: &mut Memory,
    out: &mut Applied,
) -> Vec<(String, Vec<Event>)> {
    for (key, _) in cards {
        let Some(t) = board.find_mut(key) else { continue };
        let Some(changed) = t.server_changed else { continue };
        if t.comments_checked_for.is_none() {
            // всё, что было до этого Changed, — прочитано
            t.comments_seen_at.get_or_insert_with(|| rules::seen_from(changed));
            t.comments_checked_for = Some(changed);
            note_changed(&mut out.changed, key);
        }
    }
    let mut fresh = Vec::new();
    for (id, changed, result) in &fetched.lifetimes {
        let keys: Vec<&String> = cards.iter().filter(|(_, n)| n == id).map(|(k, _)| k).collect();
        if keys.is_empty() {
            continue; // карточку удалили, пока шли запросы
        }
        let page = match result {
            Ok(page) => page,
            Err(error) => {
                // comments_checked_for прежний — в следующий заход попробуем снова; в лог — раз, пока не пройдёт
                if memory.comments_failed.insert(*id) {
                    out.log.push(format!("Автообновление: не удалось прочитать переписку #{id}: {error}"));
                }
                continue;
            }
        };
        memory.comments_failed.remove(id);
        for key in keys {
            let Some(t) = board.find_mut(key) else { continue };
            let before = t.unread_comments.max(0); // правили tickets.json руками — меньше нуля как ноль
            let u = rules::unread(&page.events, t.comments_seen_at, fetched.mine.me.as_ref());
            (t.comments_seen_at, t.unread_comments, t.comments_checked_for) = (u.seen, u.count as i32, Some(*changed));
            if u.count as i32 > before {
                fresh.push((key.clone(), u.unread.into_iter().take(u.count - before as usize).collect()));
            }
            out.lifetimes.push((key.clone(), page.clone()));
            note_changed(&mut out.changed, key);
        }
    }
    fresh
}

/// Жизненный цикл — на конец захода: «моя» по новому значению; снова открытая из «Готово» — во «Входящие» сверху (уже
/// вынули сами — не трогаем); переданная — новость, кроме той, что убрали в «Готово».
fn apply_lifecycle(board: &mut Board, lifecycle: &[(String, Option<bool>, Lifecycle)], ctx: &Context, out: &mut Applied) {
    let mut reopened = Vec::new();
    for (key, assigned, event) in lifecycle {
        let Some(t) = board.find_mut(key) else { continue };
        if t.assigned_to_me != *assigned {
            t.assigned_to_me = *assigned;
            note_changed(&mut out.changed, key);
        }
        // колонку `rules::track` уже видел ту, что в конце захода (заход меняет доску одним шагом): «снова открыта» бывает
        // только у карточки в «Готово», «больше не на вас» — только не в «Готово» (у C# — проверка после запросов)
        match event {
            Lifecycle::Reopened => reopened.push(key.clone()),
            Lifecycle::Reassigned => out.news.reassigned.push(key.clone()),
            Lifecycle::None => {}
        }
    }
    for key in &reopened {
        board.move_card(key, Status::Inbox, ctx.now);
    }
    out.moved |= !reopened.is_empty();
    out.news.reopened = reopened;
}

/// Ответ инициатора карточке в «Ждёт ответа» из списка этого захода — «В работе» (ответ — первым в новости); остальное —
/// просто новый комментарий. Колонка — на конец захода.
fn apply_answers(board: &mut Board, fresh: Vec<(String, Vec<Event>)>, listed: &HashMap<i32, &Found>, ctx: &Context, out: &mut Applied) {
    let mut answered = Vec::new();
    for (key, comments) in fresh {
        let Some(t) = board.find(&key) else { continue };
        let reply = (t.status == Status::Waiting && t.intraservice_id.is_some_and(|id| listed.contains_key(&id)))
            .then(|| rules::requester_reply(&comments, t.creator.as_deref()))
            .flatten()
            .and_then(|r| comments.iter().position(|e| std::ptr::eq(e, r)));
        match reply {
            Some(i) => {
                let mut comments = comments;
                let reply = comments.remove(i);
                comments.insert(0, reply);
                answered.push((key, comments));
            }
            None => out.news.commented.push((key, comments)),
        }
    }
    for (key, _) in &answered {
        board.move_card(key, Status::InProgress, ctx.now);
    }
    out.moved |= !answered.is_empty();
    out.news.answered = answered;
}

/// Самая свежая дата среди записей истории с комментарием (`MarkCommentsSeen`: `Max` по тем, у кого `Text` не null); записей
/// с комментарием нет, или у них нет даты, — None.
pub fn newest_comment(page: &LifetimePage) -> Option<Date> {
    page.events.iter().filter(|e| e.comment.as_deref().is_some_and(|c| !c.trim().is_empty())).filter_map(|e| e.date).max()
}

/// «Прочитано» одной карточки (`MarkCommentsSeen`): «прочитано до» — не раньше `newest` (нет его или он не новее — как было),
/// бейдж всегда гаснет.
pub fn mark_seen(t: &mut Ticket, newest: Option<Date>) {
    t.comments_seen_at = newest.max(t.comments_seen_at); // равные — прежняя (как `>` у C#)
    t.unread_comments = 0;
}
