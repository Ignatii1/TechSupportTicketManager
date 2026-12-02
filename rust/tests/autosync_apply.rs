//! Что заход автообновления меняет на доске (`MainViewModel.AutoSync.cs`: `AutoSyncAsync` после запросов,
//! `CheckCommentsAsync` после ответа, `LogRecheckFailures`, `AutoSyncSkip`, `AutoSyncFailed`; `MarkCommentsSeen`) — карточка
//! 5-2. Почти везде прочитанное (`Fetched`) собрано руками: что пришло с сервера, здесь известно; два захода целиком —
//! снимок, `fetch` против поддельного сервера и `apply`, как `Pass()` в `BoardCheck`. Тексты уведомлений и строка
//! заголовка — карточка 5-3: здесь только то, о чём уведомляют (`News`), лог, исход и память захода.

mod common;

use chrono::Duration as Span;
use common::{Reply, route};
use std::time::Duration;
use ticketboard::autosync::apply::{Applied, Context, apply, mark_seen, newest_comment};
use ticketboard::autosync::read::fetch;
use ticketboard::autosync::{Fetched, Memory, News, Outcome, Snapshot};
use ticketboard::board::{Board, Date, Status, Ticket};
use ticketboard::intraservice::{Client, Event, Extra, Found, LifetimePage, MyOpen, Task, User, parse};
use ticketboard::rules::ClosedNames;
use ticketboard::settings::Settings;

const REQUESTER: &str = "Петрова А.";
const COLLEAGUE: &str = "Сидоров С.";
const NO_CHANGED: &str = "Автообновление: в списке заявок нет поля Changed — новые комментарии не отслеживаются";
const SAVED_EMPTY: Option<&[i32]> = Some(&[]);

fn at(s: &str) -> Date {
    chrono::DateTime::parse_from_rfc3339(s).unwrap()
}

/// Дата захода и ряд дат сервера — в одном часовом поясе: правила сравнивают их между собой.
fn t(minutes: i64) -> Date {
    at("2026-10-01T09:00:00+03:00") + Span::minutes(minutes)
}

fn now() -> Date {
    t(1000)
}

fn me() -> User {
    User { id: 40800, name: "Иванов Иван Иванович".into() }
}

fn closed() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string()])
}

fn settings() -> Settings {
    Settings { base_url: "https://hd".into(), ..Settings::default() }
}

fn card(id: i32, status: Status) -> Ticket {
    let mut c = Ticket::new(t(0));
    c.intraservice_id = Some(id);
    c.title = format!("Карточка {id}");
    c.status = status;
    c.external_status = Some("Открыта".into());
    c
}

/// Карточка, у которой переписка уже читана до `t(150)`: сдвинется `Changed` — будет что читать.
fn watched(id: i32, status: Status) -> Ticket {
    let mut c = card(id, status);
    c.creator = Some(REQUESTER.into());
    c.server_changed = Some(t(150));
    c.comments_checked_for = Some(t(150));
    c.comments_seen_at = Some(t(150));
    c.assigned_to_me = Some(true);
    c
}

fn card_of(board: &Board, id: i32) -> &Ticket {
    board.all().find(|c| c.intraservice_id == Some(id)).unwrap_or_else(|| panic!("на доске нет #{id}"))
}

fn key(board: &Board, id: i32) -> String {
    card_of(board, id).id.clone()
}

fn column(board: &Board, status: Status) -> Vec<i32> {
    board.all().filter(|c| c.status == status).filter_map(|c| c.intraservice_id).collect()
}

fn row(id: i32, changed: Option<Date>) -> Found {
    Found { id, name: format!("Моя {id}"), status: "Открыта".into(), changed, ..Default::default() }
}

/// Целый список моих открытых.
fn list(rows: Vec<Found>) -> Fetched {
    Fetched {
        mine: MyOpen { total: rows.len() as i32, rows, complete: true, me: Some(me()), closed: closed(), ..Default::default() },
        ..Default::default()
    }
}

/// Список пришёл не весь: что пришло — есть, потом ошибка.
fn cut(rows: Vec<Found>, error: &str) -> Fetched {
    let mut f = list(rows);
    f.mine.complete = false;
    f.mine.error = error.into();
    f
}

/// Список не пришёл совсем.
fn broken(error: &str) -> Fetched {
    cut(vec![], error)
}

fn task(id: i32, status: &str) -> Task {
    Task { id, name: format!("Моя {id}"), status: status.into(), ..Default::default() }
}

fn reread(id: i32, status: &str) -> (i32, Result<Task, String>) {
    (id, Ok(task(id, status)))
}

fn comment(author: &str, author_id: Option<i32>, at: Date, text: &str) -> Event {
    Event { date: Some(at), author: author.into(), comment: Some(text.into()), author_id, ..Default::default() }
}

fn colleague(at: Date, text: &str) -> Event {
    comment(COLLEAGUE, Some(9), at, text)
}

fn page(events: Vec<Event>) -> LifetimePage {
    LifetimePage { events, ..Default::default() }
}

fn run_with(board: &mut Board, fetched: Fetched, memory: &mut Memory, saved: Option<&[i32]>, refreshing: bool) -> Applied {
    let settings = settings();
    apply(board, fetched, memory, &Context { settings: &settings, saved_skip: saved, refreshing, now: now() })
}

fn run(board: &mut Board, fetched: Fetched, memory: &mut Memory, saved: Option<&[i32]>) -> Applied {
    run_with(board, fetched, memory, saved, false)
}

// ---------- список не пришёл ----------

#[test]
fn failed_list_stops_the_pass_and_leaves_the_board() {
    let mut open = card(1, Status::InProgress);
    open.assigned_to_me = Some(true);
    open.last_sync_at = Some(t(5));
    let mut done = card(2, Status::Done);
    done.assigned_to_me = Some(true);
    let mut board = Board::new(vec![open, done]);
    let mut memory = Memory { synced_at: Some(t(5)), ..Memory::default() };
    let r = run(&mut board, broken("HTTP 503"), &mut memory, SAVED_EMPTY);
    assert_eq!(r.outcome, Outcome::Failed, "списка нет — заход не удался");
    assert!(memory.failed && memory.synced_at.is_none(), "в заголовке «не удалось обновить»: {:?}", memory);
    assert_eq!(r.log, ["Автообновление: HTTP 503"]);
    assert_eq!((card_of(&board, 1).assigned_to_me, card_of(&board, 1).last_sync_at), (Some(true), Some(t(5))), "доска не тронута");
    assert_eq!(card_of(&board, 2).assigned_to_me, Some(true), "«выпавшей» из «Готово» тоже ничего не решаем без списка");
    assert!(r.news == News::default() && r.skip.is_none() && r.changed.is_empty() && !r.moved, "ни новостей, ни пропусков, ни перерисовки");
}

#[test]
fn the_same_list_error_is_logged_once() {
    let mut board = Board::new(vec![]);
    let mut memory = Memory::default();
    let first = run(&mut board, broken("HTTP 503"), &mut memory, SAVED_EMPTY);
    assert_eq!((first.outcome, first.log), (Outcome::Failed, vec!["Автообновление: HTTP 503".to_string()]));
    assert_eq!(memory.last_error, "HTTP 503", "что уже в логе — помнит память");
    let again = run(&mut board, broken("HTTP 503"), &mut memory, SAVED_EMPTY);
    assert_eq!((again.outcome, again.log.is_empty()), (Outcome::Failed, true), "сервер лежит — одна запись, а не каждый заход");
    let other = run(&mut board, broken("HTTP 500"), &mut memory, SAVED_EMPTY);
    assert_eq!(other.log, ["Автообновление: HTTP 500"], "другая ошибка — новая запись");
}

#[test]
fn a_good_pass_records_the_time_the_closed_names_and_forgets_the_error() {
    let mut board = Board::new(vec![]);
    let mut memory = Memory { failed: true, last_error: "HTTP 503".into(), ..Memory::default() };
    let r = run(&mut board, list(vec![]), &mut memory, SAVED_EMPTY);
    assert_eq!(r.outcome, Outcome::Done);
    assert!(!memory.failed && memory.last_error.is_empty(), "удачный заход снимает «не удалось»: {:?}", memory);
    assert_eq!(memory.synced_at, Some(now()), "«обновлено» — когда пришёл этот заход");
    assert_eq!(memory.closed, closed(), "закрытые названия захода — для счётчика в заголовке");
    let broken_again = run(&mut board, broken("HTTP 503"), &mut memory, SAVED_EMPTY);
    assert_eq!(broken_again.log, ["Автообновление: HTTP 503"], "та же ошибка после удачного захода — снова в лог");
}

// ---------- мои открытые на доске ----------

#[test]
fn a_list_row_updates_status_and_people_but_not_the_card_fields() {
    let mut c = card(101, Status::InProgress);
    c.executors = Some("Я Сам".into());
    c.creator_company = Some("ООО Ромашка".into());
    let mut board = Board::new(vec![c]);
    let found = Found {
        status: "Ожидание".into(),
        executors: Some("Я Сам, Сидоров С.".into()),
        executor_group: Some("Вторая линия".into()),
        creator: Some(REQUESTER.into()),
        // строка списка полей карточки не несёт: AsTask `Extra` не передаёт
        extra: Some(Extra { company: Some("Чужая".into()), ..Default::default() }),
        ..row(101, Some(t(10)))
    };
    let mut memory = Memory::default();
    let r = run(&mut board, list(vec![found]), &mut memory, SAVED_EMPTY);
    let c = card_of(&board, 101);
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(c.external_status.as_deref(), Some("Ожидание"), "статус Интрасервиса");
    assert_eq!(
        (c.executors.as_deref(), c.executor_group.as_deref(), c.creator.as_deref()),
        (Some("Я Сам, Сидоров С."), Some("Вторая линия"), Some(REQUESTER))
    );
    assert_eq!(c.last_sync_at, Some(now()));
    assert_eq!(c.server_changed, Some(t(10)), "Changed строки — доске в память");
    assert_eq!(c.assigned_to_me, Some(true), "в моих открытых — «моя»");
    assert_eq!(
        (c.creator_company.as_deref(), c.status, c.title.as_str()),
        (Some("ООО Ромашка"), Status::InProgress, "Карточка 101"),
        "поля карточки, колонка и название — как были"
    );
    assert_eq!(r.changed, std::slice::from_ref(&c.id), "применили к одной карточке");
    assert!(r.news == News::default() && !r.moved, "статус сам по себе — не новость");
}

#[test]
fn a_list_row_names_an_untitled_card_and_brings_the_requester_contacts() {
    // `AsTask`: название (пока у карточки автоматическое «Заявка #N»), телефон и почта инициатора — из строки
    let mut c = card(101, Status::Inbox);
    c.title = ticketboard::intraservice::auto_title(101);
    let mut board = Board::new(vec![c]);
    let found =
        Found { creator_phone: Some("+7 900 000-00-00".into()), creator_email: Some("petrova@example.ru".into()), ..row(101, Some(t(10))) };
    run(&mut board, list(vec![found]), &mut Memory::default(), SAVED_EMPTY);
    let c = card_of(&board, 101);
    assert_eq!(c.title, "Моя 101");
    assert_eq!((c.creator_phone.as_deref(), c.creator_email.as_deref()), (Some("+7 900 000-00-00"), Some("petrova@example.ru")));
}

#[test]
fn a_cut_description_is_repaired_from_the_list_row() {
    let mut c = card(102, Status::InProgress);
    c.description = "Заказостаток  10".into(); // что оставил разбор до 0.15.1
    let mut board = Board::new(vec![c]);
    let found = Found {
        description: Some("Заказ\nостаток < 5 шт, заказ > 10".into()),
        cut_description: Some("Заказостаток  10".into()),
        ..row(102, None)
    };
    let r = run(&mut board, list(vec![found]), &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 102).description, "Заказ\nостаток < 5 шт, заказ > 10", "сырой текст — в строке списка");
    assert!(r.news == News::default(), "правка описания — не новость");
}

#[test]
fn a_repeated_id_in_the_list_takes_the_first_row_and_every_card_of_that_id() {
    let mut board = Board::new(vec![card(101, Status::Inbox), card(101, Status::Waiting)]);
    let rows = vec![Found { status: "Первая".into(), ..row(101, None) }, Found { status: "Вторая".into(), ..row(101, None) }];
    let r = run(&mut board, list(rows), &mut Memory::default(), SAVED_EMPTY);
    let statuses: Vec<_> = board.all().map(|c| c.external_status.clone().unwrap()).collect();
    assert_eq!(statuses, ["Первая", "Первая"], "первая строка номера, обе карточки с этим номером");
    assert_eq!(r.changed.len(), 2);
}

#[test]
fn cards_the_pass_did_not_apply_anything_to_are_not_reported_changed() {
    let mut done = card(2, Status::Done);
    done.assigned_to_me = Some(false);
    let numberless = Ticket::new(t(0));
    let mut board = Board::new(vec![card(1, Status::Inbox), done, numberless]);
    let r = run(&mut board, list(vec![row(1, None)]), &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(r.changed, [key(&board, 1)], "применили только к той, что в списке");
    assert_eq!(card_of(&board, 2).last_sync_at, None);
}

// ---------- новые заявки и список «не возвращать» ----------

#[test]
fn the_first_pass_counts_open_tickets_off_the_board_as_past() {
    let mut board = Board::new(vec![card(101, Status::Inbox)]);
    let rows = vec![row(106, None), row(101, None), row(105, None)];
    let r = run(&mut board, list(rows), &mut Memory::default(), None);
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(r.skip, Some(vec![105, 106]), "их приносит импорт, а не заход: в пропуски, по возрастанию");
    assert!(r.news.added.is_empty() && board.len() == 1 && !r.moved, "на доску не попали");
}

#[test]
fn the_first_pass_over_a_cut_list_adds_nothing_and_saves_nothing() {
    let mut board = Board::new(vec![]);
    let r = run(&mut board, cut(vec![row(105, None), row(106, None)], "HTTP 503"), &mut Memory::default(), None);
    assert_eq!(r.outcome, Outcome::Failed);
    assert!(board.is_empty() && r.news.added.is_empty(), "всё пришедшее — прошлое");
    assert_eq!(r.skip, None, "по неполному списку пропуски не пишем");
}

#[test]
fn a_later_pass_puts_new_tickets_on_top_of_inbox_in_list_order() {
    let mut board = Board::new(vec![card(101, Status::Inbox), card(102, Status::InProgress)]);
    let rows = vec![row(105, None), row(106, None), row(101, None), row(107, None), row(102, None)];
    let r = run(&mut board, list(rows), &mut Memory::default(), Some(&[105]));
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(column(&board, Status::Inbox), [107, 106, 101], "каждая — наверх, значит, последняя пришедшая — первой; 105 в пропусках");
    assert_eq!(r.news.added, [key(&board, 106), key(&board, 107)], "новости — в порядке списка");
    let c = card_of(&board, 106);
    assert_eq!(
        (c.title.as_str(), c.status, c.assigned_to_me, c.url.as_str()),
        ("Моя 106", Status::Inbox, Some(true), "https://hd/Task/View/106")
    );
    assert_eq!((c.external_status.as_deref(), c.last_sync_at), (Some("Открыта"), Some(now())), "карточка — из строки списка");
    assert!(r.moved, "добавили — перерисовать всю доску");
    assert_eq!(r.skip, None, "пропуски те же — писать нечего");
}

#[test]
fn the_skip_list_forgets_tickets_that_are_no_longer_open() {
    let mut board = Board::new(vec![]);
    let r = run(&mut board, list(vec![row(105, None)]), &mut Memory::default(), Some(&[105, 200]));
    assert_eq!(r.skip, Some(vec![105]), "200 закрыта или не моя — забыта");
    assert!(board.is_empty(), "105 удалили с доски — не возвращаем");
}

#[test]
fn a_cut_list_adds_new_tickets_but_keeps_the_skip_list_and_fails() {
    let mut board = Board::new(vec![]);
    let mut memory = Memory::default();
    // строки с Changed, как у живого сервера: без него в лог ушла бы ещё и строка «нет поля Changed» (её C# пишет и по
    // неполному списку)
    let rows = vec![row(105, Some(t(1))), row(106, Some(t(2)))];
    let r = run(&mut board, cut(rows.clone(), "HTTP 503"), &mut memory, Some(&[105, 200]));
    assert_eq!(column(&board, Status::Inbox), [106], "новая добавлена, пропущенная — нет");
    assert_eq!(r.news.added, [key(&board, 106)], "новости стоят");
    assert_eq!(r.skip, None, "200 по неполному списку не забывается, ничего не пишется");
    assert_eq!(r.outcome, Outcome::Failed);
    assert!(memory.failed && memory.synced_at.is_none());
    assert_eq!(r.log, ["Автообновление: HTTP 503"]);
    let again = run(&mut board, cut(rows, "HTTP 503"), &mut memory, Some(&[105, 200]));
    assert_eq!((again.outcome, again.log.is_empty()), (Outcome::Failed, true), "та же ошибка — в лог не повторяется");
}

#[test]
fn missing_changed_in_the_whole_list_is_logged_once_per_run() {
    let mut board = Board::new(vec![]);
    let mut memory = Memory::default();
    let rows = || vec![row(1, None), row(2, None)];
    let first = run(&mut board, list(rows()), &mut memory, Some(&[1, 2]));
    assert_eq!(first.log, [NO_CHANGED]);
    assert!(memory.no_changed_logged);
    let second = run(&mut board, list(rows()), &mut memory, Some(&[1, 2]));
    assert_eq!((second.outcome, second.log.is_empty()), (Outcome::Done, true), "раз за запуск");
}

#[test]
fn changed_in_some_row_or_an_empty_list_is_not_a_missing_field() {
    let mut board = Board::new(vec![]);
    let mut memory = Memory::default();
    let some = run(&mut board, list(vec![row(1, None), row(2, Some(t(5)))]), &mut memory, Some(&[1, 2]));
    assert_eq!((some.outcome, some.log.is_empty(), memory.no_changed_logged), (Outcome::Done, true, false), "у одной строки есть");
    assert_eq!(memory.synced_at, Some(now()), "заход дошёл до конца");
    let empty = run(&mut board, list(vec![]), &mut memory, SAVED_EMPTY);
    assert_eq!(
        (empty.outcome, empty.log.is_empty(), memory.no_changed_logged),
        (Outcome::Done, true, false),
        "строк нет — поле не пропало"
    );
}

// ---------- перечитанные по одной ----------

#[test]
fn a_reread_ticket_gets_the_whole_card() {
    let mut board = Board::new(vec![card(1, Status::InProgress)]);
    let mut fresh = task(1, "Ожидание");
    fresh.changed = Some(t(20));
    fresh.extra = Some(Extra { company: Some("ООО Ромашка".into()), ..Default::default() });
    let mut f = list(vec![]);
    f.rechecked = vec![(1, Ok(fresh))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    let c = card_of(&board, 1);
    assert_eq!(c.external_status.as_deref(), Some("Ожидание"));
    assert_eq!(
        (c.creator_company.as_deref(), c.last_sync_at, c.server_changed),
        (Some("ООО Ромашка"), Some(now()), Some(t(20))),
        "ответ карточки — целиком, как sync::apply"
    );
    assert_eq!(r.changed, std::slice::from_ref(&c.id));
}

#[test]
fn reread_failures_are_logged_once_per_ticket_in_one_entry() {
    let mut board = Board::new(vec![card(1, Status::InProgress), card(2, Status::InProgress), card(3, Status::InProgress)]);
    let mut memory = Memory::default();
    let head = "Автообновление: не удалось перечитать";
    let mut pass = |board: &mut Board, rechecked: Vec<(i32, Result<Task, String>)>| {
        let mut f = list(vec![]);
        f.rechecked = rechecked;
        run(board, f, &mut memory, SAVED_EMPTY)
    };
    let first = pass(&mut board, vec![(1, Err("заявка не найдена".into())), (2, Err("HTTP 500".into()))]);
    assert_eq!(first.log, [format!("{head}\n#1: заявка не найдена\n#2: HTTP 500")], "одна запись за заход, по строке на заявку");
    assert_eq!(
        (card_of(&board, 1).last_sync_at, card_of(&board, 1).external_status.as_deref()),
        (None, Some("Открыта")),
        "сбойная не тронута"
    );
    let again = pass(&mut board, vec![(1, Err("заявка не найдена".into())), (2, Err("HTTP 500".into()))]);
    assert_eq!((again.outcome, again.log.is_empty()), (Outcome::Done, true), "по разу на заявку, пока не перечитается");
    let third = pass(&mut board, vec![(1, Ok(task(1, "Открыта"))), (2, Err("HTTP 500".into())), (3, Err("сбой".into()))]);
    assert_eq!(third.log, [format!("{head}\n#3: сбой")], "в записи — только вновь сбойные");
    let fourth = pass(&mut board, vec![(1, Err("снова".into()))]);
    assert_eq!(fourth.log, [format!("{head}\n#1: снова")], "перечиталась — вышла из списка сбойных, сбой снова — в лог");
    let mut now_failed: Vec<i32> = memory.recheck_failed.iter().copied().collect();
    now_failed.sort();
    assert_eq!(now_failed, [1, 2, 3]);
}

// ---------- закрытые ----------

#[test]
fn a_ticket_closed_on_the_server_is_news_once_and_the_card_stays() {
    let mut board = Board::new(vec![card(102, Status::InProgress)]);
    let mut memory = Memory::default();
    let mut f = list(vec![]);
    f.rechecked = vec![reread(102, "Закрыта")];
    let r = run(&mut board, f, &mut memory, SAVED_EMPTY);
    assert_eq!(r.news.closed, [key(&board, 102)]);
    let c = card_of(&board, 102);
    assert_eq!((c.status, c.external_status.as_deref()), (Status::InProgress, Some("Закрыта")), "сама не переносится");
    let mut again = list(vec![]);
    again.rechecked = vec![reread(102, "Закрыта")];
    let r2 = run(&mut board, again, &mut memory, SAVED_EMPTY);
    assert_eq!((r2.outcome, r2.news.closed.is_empty()), (Outcome::Done, true), "о закрытой — один раз, а не каждый заход");
}

#[test]
fn no_closed_news_while_f5_runs() {
    let mut board = Board::new(vec![card(102, Status::InProgress)]);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(102, "Закрыта")];
    let r = run_with(&mut board, f, &mut Memory::default(), SAVED_EMPTY, true);
    assert_eq!(card_of(&board, 102).external_status.as_deref(), Some("Закрыта"), "статус всё равно обновлён");
    assert!(r.news.closed.is_empty(), "F5 спросит о закрытых сам");
}

#[test]
fn closed_news_skips_kept_open_done_and_not_closed_ones() {
    let mut kept = card(1, Status::Inbox);
    kept.kept_open_status = Some("Закрыта".into());
    let mut board = Board::new(vec![kept, card(2, Status::Done), card(3, Status::Inbox)]);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(1, "Закрыта"), reread(2, "Закрыта"), reread(3, "Передана")];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 3).external_status.as_deref(), Some("Передана"));
    assert_eq!(card_of(&board, 1).external_status.as_deref(), Some("Закрыта"));
    assert!(r.news.closed.is_empty(), "оставленная с этим статусом, в «Готово» и не закрытая — не новость: {:?}", r.news.closed);
}

#[test]
fn closed_news_follows_the_board_order() {
    let mut board = Board::new(vec![card(1, Status::InProgress), card(2, Status::InProgress)]);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(2, "Закрыта"), reread(1, "Закрыта")];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(r.news.closed, [key(&board, 1), key(&board, 2)], "список в вопросе от раза к разу тот же");
}

// ---------- снова открытые и переданные ----------

#[test]
fn a_reopened_ticket_goes_from_done_to_the_top_of_inbox() {
    let mut a = card(102, Status::Done);
    a.assigned_to_me = Some(false);
    a.completed_at = Some(t(50));
    let mut b = card(103, Status::Done);
    b.assigned_to_me = Some(false);
    let mut still_mine = card(104, Status::Done);
    still_mine.assigned_to_me = Some(true); // перенесена руками, а заявка и не покидала моих
    let mut unseen = card(105, Status::Done);
    unseen.assigned_to_me = None; // первый раз видим: только отсчёт
    let mut board = Board::new(vec![card(101, Status::Inbox), a, b, still_mine, unseen]);
    let rows = vec![row(101, None), row(102, None), row(103, None), row(104, None), row(105, None)];
    let r = run(&mut board, list(rows), &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(column(&board, Status::Inbox), [103, 102, 101], "каждая — наверх, как новое назначение");
    assert_eq!(column(&board, Status::Done), [104, 105], "остальные в «Готово» остаются");
    assert_eq!(r.news.reopened, [key(&board, 102), key(&board, 103)]);
    let c = card_of(&board, 102);
    assert_eq!((c.assigned_to_me, c.completed_at), (Some(true), None), "«моя» снова, отметка о завершении снята");
    assert!(r.moved);
}

#[test]
fn a_ticket_that_left_my_list_and_is_open_is_reported_once_and_the_card_stays() {
    let mut a = card(105, Status::Inbox);
    a.assigned_to_me = Some(true);
    let mut board = Board::new(vec![a]);
    let mut memory = Memory::default();
    let mut f = list(vec![]);
    f.rechecked = vec![reread(105, "Открыта")];
    let r = run(&mut board, f, &mut memory, SAVED_EMPTY);
    assert_eq!(r.news.reassigned, [key(&board, 105)]);
    assert_eq!(
        (card_of(&board, 105).assigned_to_me, card_of(&board, 105).status),
        (Some(false), Status::Inbox),
        "карточка на месте, «не моя»"
    );
    let mut again = list(vec![]);
    again.rechecked = vec![reread(105, "Открыта")];
    let r2 = run(&mut board, again, &mut memory, SAVED_EMPTY);
    assert_eq!((r2.outcome, r2.news.reassigned.is_empty()), (Outcome::Done, true), "о передаче — один раз");
}

#[test]
fn a_cut_list_never_declares_a_handover() {
    let mut a = card(105, Status::Inbox);
    a.assigned_to_me = Some(true);
    let mut board = Board::new(vec![a]);
    let mut f = cut(vec![row(9, None)], "HTTP 503");
    f.rechecked = vec![reread(105, "Открыта")];
    let r = run(&mut board, f, &mut Memory::default(), Some(&[9]));
    assert_eq!(r.outcome, Outcome::Failed);
    assert_eq!(card_of(&board, 105).last_sync_at, Some(now()), "перечитанная применена");
    assert_eq!(card_of(&board, 105).assigned_to_me, Some(true), "по неполному списку «моя» не снимается");
    assert!(r.news.reassigned.is_empty());
}

#[test]
fn an_unreadable_status_or_a_failed_reread_decides_nothing() {
    let mut a = card(1, Status::Inbox);
    a.assigned_to_me = Some(true);
    let mut b = card(2, Status::Inbox);
    b.assigned_to_me = Some(true);
    let mut board = Board::new(vec![a, b]);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(1, "статус 77"), (2, Err("HTTP 500".into()))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 1).external_status.as_deref(), Some("статус 77"), "перечитана");
    assert_eq!(r.log, ["Автообновление: не удалось перечитать\n#2: HTTP 500"]);
    assert_eq!(
        (card_of(&board, 1).assigned_to_me, card_of(&board, 2).assigned_to_me),
        (Some(true), Some(true)),
        "заглушка статуса и сбой ничего не решают"
    );
    assert!(r.news.reassigned.is_empty() && r.news.closed.is_empty());
}

#[test]
fn a_closed_ticket_is_not_a_handover_and_neither_is_a_done_card() {
    let mut a = card(1, Status::Inbox);
    a.assigned_to_me = Some(true);
    let mut b = card(2, Status::Done);
    b.assigned_to_me = Some(true);
    let mut board = Board::new(vec![a, b]);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(1, "Закрыта")];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(r.news.closed, [key(&board, 1)], "закрытая — своя новость");
    assert!(r.news.reassigned.is_empty(), "…а не передача");
    assert_eq!((card_of(&board, 1).assigned_to_me, card_of(&board, 2).assigned_to_me), (Some(false), Some(false)), "обе больше не «мои»");
}

// ---------- переписка и бейдж ----------

#[test]
fn first_sight_of_a_ticket_sets_the_baseline_without_news() {
    let mut b = card(2, Status::Inbox);
    b.server_changed = Some(t(20));
    b.comments_seen_at = Some(t(5)); // «прочитано до» уже есть — не трогаем
    let c = card(3, Status::Inbox); // Changed нигде нет
    let mut e = card(5, Status::Inbox);
    e.server_changed = Some(t(40));
    e.comments_checked_for = Some(t(40));
    let mut board = Board::new(vec![card(1, Status::Inbox), b, c, card(4, Status::Inbox), e]);
    let mut f = list(vec![row(1, Some(t(10)))]);
    let mut d = task(4, "Открыта");
    d.changed = Some(t(30));
    f.rechecked = vec![(4, Ok(d))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    let marks = |id| (card_of(&board, id).comments_checked_for, card_of(&board, id).comments_seen_at);
    assert_eq!(marks(1), (Some(t(10)), Some(t(10) + Span::seconds(1))), "из строки списка: всё до Changed прочитано, с запасом секунду");
    assert_eq!(marks(2), (Some(t(20)), Some(t(5))), "из памяти доски; «прочитано до» уже было — не сдвигаем");
    assert_eq!(marks(3), (None, None), "Changed нигде нет — нечего отсчитывать");
    assert_eq!(marks(4), (Some(t(30)), Some(t(30) + Span::seconds(1))), "из перечитанной");
    assert_eq!(marks(5), (Some(t(40)), None), "отсчёт есть — не трогаем");
    assert!(r.news == News::default() && r.lifetimes.is_empty(), "первая встреча — без новостей и без запроса");
}

#[test]
fn a_foreign_comment_lights_the_badge_and_is_news() {
    let mut board = Board::new(vec![watched(106, Status::Inbox)]);
    let e = colleague(t(180), "Проверил, роутер в порядке");
    let mut f = list(vec![row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![e.clone()])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    let c = card_of(&board, 106);
    assert_eq!(c.unread_comments, 1, "бейдж");
    assert_eq!(
        (c.comments_checked_for, c.comments_seen_at),
        (Some(t(200)), Some(t(150))),
        "отсчёт — Changed, на который читали; «прочитано до» не сдвинулось"
    );
    assert_eq!(r.news.commented, [(c.id.clone(), vec![e.clone()])]);
    assert_eq!(r.lifetimes.len(), 1, "прочитанная переписка — для панели и кэша");
    assert_eq!((r.lifetimes[0].0.as_str(), r.lifetimes[0].1.events.clone()), (c.id.as_str(), vec![e]));
}

#[test]
fn my_own_reply_puts_out_the_badge_without_news() {
    let mut w = watched(106, Status::Inbox);
    w.unread_comments = 2;
    let mut board = Board::new(vec![w]);
    let mut f = list(vec![row(106, Some(t(200)))]);
    let events = vec![comment("Иванов Иван Иванович", Some(me().id), t(170), "Перезагрузите роутер"), colleague(t(160), "Проверил")];
    f.lifetimes = vec![(106, t(200), Ok(page(events)))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    let c = card_of(&board, 106);
    assert_eq!(
        (c.unread_comments, c.comments_seen_at, c.comments_checked_for),
        (0, Some(t(170)), Some(t(200))),
        "ответил — значит, прочитал всё до него"
    );
    assert!(r.news.commented.is_empty() && r.news.answered.is_empty());
}

#[test]
fn the_news_carries_only_the_comments_that_are_new_to_the_badge() {
    let mut w = watched(106, Status::Inbox);
    w.unread_comments = 1;
    let mut board = Board::new(vec![w]);
    let (older, newer) = (colleague(t(160), "Первый"), colleague(t(170), "Второй"));
    let mut f = list(vec![row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![newer.clone(), older])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 106).unread_comments, 2);
    assert_eq!(r.news.commented, [(key(&board, 106), vec![newer])], "прибавилось одно — самое свежее");
}

#[test]
fn a_badge_that_did_not_grow_is_not_news() {
    let mut w = watched(106, Status::Inbox);
    w.unread_comments = 2;
    let mut board = Board::new(vec![w]);
    let mut f = list(vec![row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![colleague(t(160), "Один")])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 106).unread_comments, 1, "бейдж пересчитан");
    assert!(r.news.commented.is_empty(), "число не выросло — тихо");
}

#[test]
fn a_badge_that_stayed_the_same_is_not_news() {
    let mut w = watched(106, Status::Inbox);
    w.unread_comments = 1;
    let mut board = Board::new(vec![w]);
    let mut f = list(vec![row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![colleague(t(160), "Один")])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 106).unread_comments, 1);
    assert_eq!(r.news.commented, [], "столько же, сколько было, — не новость");
}

#[test]
fn a_negative_badge_from_the_file_counts_as_none() {
    // `UnreadComments` в tickets.json правили руками: меньше нуля — как ноль (у C# `Skip` с отрицательным — все)
    let pass = |events: Vec<Event>| {
        let mut w = watched(106, Status::Inbox);
        w.unread_comments = -3;
        let mut board = Board::new(vec![w]);
        let mut f = list(vec![row(106, Some(t(200)))]);
        f.lifetimes = vec![(106, t(200), Ok(page(events)))];
        let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
        (card_of(&board, 106).unread_comments, r.news.commented)
    };
    let e = colleague(t(160), "Один");
    let (count, news) = pass(vec![e.clone()]);
    assert_eq!((count, news.len()), (1, 1));
    assert_eq!(news[0].1, [e], "новость — этот комментарий");
    assert_eq!(pass(vec![]), (0, vec![]), "комментариев нет — бейдж ноль, тихо");
}

#[test]
fn an_unreadable_history_is_logged_once_per_ticket_and_the_count_stays() {
    let mut board = Board::new(vec![watched(7, Status::Inbox)]);
    let mut memory = Memory::default();
    let line = "Автообновление: не удалось прочитать переписку #7: HTTP 500";
    let mut pass = |board: &mut Board, answer: Result<LifetimePage, String>| {
        let mut f = list(vec![row(7, Some(t(200)))]);
        f.lifetimes = vec![(7, t(200), answer)];
        run(board, f, &mut memory, SAVED_EMPTY)
    };
    let first = pass(&mut board, Err("HTTP 500".into()));
    assert_eq!(first.log, [line]);
    assert_eq!(card_of(&board, 7).comments_checked_for, Some(t(150)), "отсчёт прежний — в следующий заход попробуем снова");
    assert!(first.lifetimes.is_empty() && first.news == News::default());
    let again = pass(&mut board, Err("HTTP 500".into()));
    assert_eq!((again.outcome, again.log.is_empty()), (Outcome::Done, true), "по разу на заявку");
    let good = pass(&mut board, Ok(page(vec![])));
    assert_eq!(card_of(&board, 7).comments_checked_for, Some(t(200)), "прочиталась — отсчёт сдвинут");
    assert!(good.log.is_empty());
    let broken_again = pass(&mut board, Err("HTTP 500".into()));
    assert_eq!(broken_again.log, [line], "после удачного чтения сбой снова в лог");
}

// ---------- ответ инициатора ----------

#[test]
fn the_requesters_reply_returns_a_waiting_card_to_in_progress() {
    let mut board = Board::new(vec![card(101, Status::InProgress), watched(106, Status::Waiting)]);
    let reply = comment(REQUESTER, Some(5), t(170), "Всё равно не работает");
    let other = colleague(t(180), "Жду логи");
    let mut f = list(vec![row(101, None), row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![other.clone(), reply.clone()])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(column(&board, Status::InProgress), [106, 101], "«В работе», наверх");
    assert_eq!(r.news.answered, [(key(&board, 106), vec![reply, other])], "ответ инициатора — первым");
    assert!(r.news.commented.is_empty(), "в комментариях этой заявки нет");
    assert_eq!(card_of(&board, 106).unread_comments, 2);
    assert!(r.moved);
}

#[test]
fn a_colleagues_comment_leaves_a_waiting_card_alone() {
    let mut board = Board::new(vec![watched(106, Status::Waiting)]);
    let e = colleague(t(180), "Жду логи");
    let mut f = list(vec![row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![e.clone()])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 106).unread_comments, 1);
    assert_eq!(
        (card_of(&board, 106).status, r.news.commented, r.news.answered.is_empty(), r.moved),
        (Status::Waiting, vec![(key(&board, 106), vec![e])], true, false)
    );
}

#[test]
fn a_requesters_reply_outside_waiting_is_only_a_comment() {
    let mut board = Board::new(vec![watched(102, Status::Inbox)]);
    let reply = comment(REQUESTER, Some(5), t(170), "Спасибо, доступ появился");
    let mut f = list(vec![row(102, Some(t(200)))]);
    f.lifetimes = vec![(102, t(200), Ok(page(vec![reply.clone()])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(r.news.commented, [(key(&board, 102), vec![reply])]);
    assert_eq!((card_of(&board, 102).status, r.news.answered.is_empty()), (Status::Inbox, true));
}

#[test]
fn a_requesters_reply_in_a_ticket_not_in_this_list_is_only_a_comment() {
    // заявка ушла из моих (закрывать собираются): «Ждёт ответа» её не возвращает в работу
    let mut board = Board::new(vec![watched(105, Status::Waiting)]);
    let reply = comment(REQUESTER, Some(5), t(170), "Можно закрывать");
    let mut f = list(vec![]);
    f.lifetimes = vec![(105, t(200), Ok(page(vec![reply.clone()])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(r.news.commented, [(key(&board, 105), vec![reply])]);
    assert_eq!((card_of(&board, 105).status, r.news.answered.is_empty()), (Status::Waiting, true));
}

// ---------- доска меняется за время захода ----------

#[test]
fn a_card_deleted_during_the_pass_is_simply_not_found() {
    let mut board = Board::new(vec![card(100, Status::Inbox)]);
    let mut f = list(vec![row(100, Some(t(300))), row(101, Some(t(10)))]);
    f.rechecked = vec![reread(102, "Закрыта")];
    f.lifetimes = vec![(103, t(200), Ok(page(vec![colleague(t(180), "Привет")])))];
    // окно уже внесло удалённую (101) в пропуски
    let r = run(&mut board, f, &mut Memory::default(), Some(&[101]));
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(card_of(&board, 100).last_sync_at, Some(now()), "оставшаяся карточка обновлена");
    assert_eq!(board.len(), 1, "удалённую не вернули");
    assert!(r.news == News::default() && r.lifetimes.is_empty(), "ни новостей, ни переписки о том, чего нет: {:?}", r.news);
    assert_eq!(r.skip, None);
}

#[test]
fn a_card_taken_out_of_done_by_hand_during_the_pass_is_not_moved_again() {
    let mut a = card(102, Status::Done);
    a.assigned_to_me = Some(false);
    let mut board = Board::new(vec![a]);
    let k = key(&board, 102);
    let f = list(vec![row(102, None)]); // прочитано, когда карточка была в «Готово»
    board.move_card(&k, Status::InProgress, t(900)); // …а пока шли запросы, её вынули сами
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    let c = card_of(&board, 102);
    assert_eq!((c.status, c.assigned_to_me), (Status::InProgress, Some(true)), "на месте, «моя»");
    assert!(r.news.reopened.is_empty() && !r.moved);
}

#[test]
fn a_card_moved_to_done_during_the_pass_is_not_reported_as_reassigned() {
    let mut a = card(105, Status::InProgress);
    a.assigned_to_me = Some(true);
    let mut board = Board::new(vec![a]);
    let k = key(&board, 105);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(105, "Ожидание")];
    board.move_card(&k, Status::Done, t(900));
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 105).external_status.as_deref(), Some("Ожидание"));
    assert!(r.news.reassigned.is_empty(), "«больше не на вас» о том, что убрали в «Готово», — лишнее");
    assert_eq!((card_of(&board, 105).assigned_to_me, card_of(&board, 105).status), (Some(false), Status::Done));
}

#[test]
fn a_card_taken_out_of_waiting_during_the_pass_is_only_a_comment() {
    let mut board = Board::new(vec![watched(106, Status::Waiting)]);
    let k = key(&board, 106);
    let reply = comment(REQUESTER, Some(5), t(170), "Всё равно не работает");
    let mut f = list(vec![row(106, Some(t(200)))]);
    f.lifetimes = vec![(106, t(200), Ok(page(vec![reply.clone()])))];
    board.move_card(&k, Status::Inbox, t(900)); // перенесли руками, пока шли запросы
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(r.news.commented, [(k, vec![reply])]);
    assert_eq!((card_of(&board, 106).status, r.news.answered.is_empty()), (Status::Inbox, true), "колонка — на конец захода");
}

#[test]
fn a_closed_card_moved_to_done_during_the_pass_is_not_closed_news() {
    let mut board = Board::new(vec![card(102, Status::InProgress)]);
    let k = key(&board, 102);
    let mut f = list(vec![]);
    f.rechecked = vec![reread(102, "Закрыта")];
    board.move_card(&k, Status::Done, t(900));
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 102).external_status.as_deref(), Some("Закрыта"));
    assert!(r.news.closed.is_empty(), "уже в «Готово» — переносить нечего");
}

// ---------- заход целиком против поддельного сервера ----------

const USER: &str = r#"{"Id":40800,"Name":"Иванов Иван Иванович"}"#;
const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
const LIFE: &str = r#"{"TaskLifetimes":[{"Date":"2026-10-06T10:00:00","Editor":"Сидоров С.","EditorId":9,"Comments":"Комментарий"}],"Paginator":{"Page":1,"PageCount":1}}"#;

/// Дата так, как её читает разбор ответов сервера.
fn server_date(s: &str) -> Date {
    parse::task(&format!(r#"{{"Id":1,"Name":"n","Changed":"{s}"}}"#), 1).unwrap().changed.unwrap()
}

fn list_of(rows: &[(i32, &str)]) -> String {
    let items: Vec<String> =
        rows.iter().map(|(id, ch)| format!(r#"{{"Id":{id},"Name":"Моя {id}","StatusName":"Открыта","Changed":"{ch}"}}"#)).collect();
    format!(r#"{{"Tasks":[{}],"Paginator":{{"Count":{n},"Page":1,"PageCount":1}}}}"#, items.join(","), n = rows.len())
}

/// Один заход: снимок → чтение → (правка доски, что случилась за это время) → применение.
fn pass(board: &mut Board, rows: &[(i32, &str)], memory: &mut Memory, meanwhile: impl FnOnce(&mut Board)) -> Applied {
    let body = list_of(rows);
    let (url, _seen) = route(move |path| match path {
        "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
        "/api/taskstatus" => Reply::json(STATUSES),
        p if p.starts_with("/api/task?") => Reply::json(&body),
        p if p.starts_with("/api/tasklifetime") => Reply::json(LIFE),
        _ => Reply::new(404, "text/plain", ""),
    });
    let client = Client::new(&url, "me", "p", Duration::from_secs(10));
    let settings = settings();
    let fetched = fetch(&client, &Snapshot::of(board, ""), &settings.closed_names(), memory, now());
    meanwhile(board);
    apply(board, fetched, memory, &Context { settings: &settings, saved_skip: SAVED_EMPTY, refreshing: false, now: now() })
}

#[test]
fn a_whole_pass_adds_the_new_ticket_and_lights_the_badge() {
    let seen = server_date("2026-10-05T10:00:00");
    let mut old = card(101, Status::InProgress);
    old.assigned_to_me = Some(true);
    (old.server_changed, old.comments_checked_for, old.comments_seen_at) = (Some(seen), Some(seen), Some(seen));
    let mut board = Board::new(vec![old]);
    let mut memory = Memory::default();
    let r = pass(&mut board, &[(101, "2026-10-07T10:00:00"), (106, "2026-10-07T11:00:00")], &mut memory, |_| {});
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!(column(&board, Status::Inbox), [106], "новая — во «Входящие»");
    assert_eq!(r.news.added, [key(&board, 106)]);
    let c = card_of(&board, 101);
    assert_eq!((c.unread_comments, c.comments_checked_for), (1, Some(server_date("2026-10-07T10:00:00"))));
    assert_eq!(r.news.commented.len(), 1);
    let (k, events) = &r.news.commented[0];
    assert_eq!((k, events.len(), events[0].author.as_str(), events[0].comment.as_deref()), (&c.id, 1, COLLEAGUE, Some("Комментарий")));
    assert_eq!((memory.synced_at, memory.me.clone()), (Some(now()), Some(me())), "«обновлено» и «кто я» — в памяти");
}

#[test]
fn a_whole_pass_does_not_reopen_what_was_taken_out_of_done_meanwhile() {
    let mut a = card(102, Status::Done);
    a.assigned_to_me = Some(false);
    let mut board = Board::new(vec![a]);
    let k = key(&board, 102);
    let r = pass(&mut board, &[(102, "2026-10-07T10:00:00")], &mut Memory::default(), |b| {
        b.move_card(&k, Status::InProgress, t(900));
    });
    assert_eq!(r.outcome, Outcome::Done);
    assert_eq!((card_of(&board, 102).status, card_of(&board, 102).assigned_to_me), (Status::InProgress, Some(true)));
    assert!(r.news.reopened.is_empty() && !r.moved, "вынули сами — не трогаем");
}

// ---------- что заход записывает: `Applied.changed` ----------

#[test]
fn a_cards_first_sight_baseline_alone_counts_as_changed() {
    // не в списке, не перечитана, статус и «моя» не меняются: единственная перемена — отметки первой встречи
    let mut c = card(104, Status::Done);
    c.assigned_to_me = Some(false);
    c.server_changed = Some(t(150));
    let mut board = Board::new(vec![c]);
    let r = run(&mut board, list(vec![]), &mut Memory::default(), SAVED_EMPTY);
    let k = key(&board, 104);
    assert_eq!(card_of(&board, 104).comments_checked_for, Some(t(150)), "отсчёт поставлен");
    assert!(card_of(&board, 104).comments_seen_at.is_some(), "и «прочитано до» тоже");
    assert_eq!(r.changed, [k], "отметки менялись — карточку надо записать и перерисовать");
}

#[test]
fn a_cards_assigned_flag_alone_counts_as_changed() {
    // выпавшая из моих «Готово» на целом списке: не перечитывается, ничего не читается — меняется только «моя»
    let mut c = card(105, Status::Done);
    c.assigned_to_me = Some(true);
    let mut board = Board::new(vec![c]);
    let r = run(&mut board, list(vec![]), &mut Memory::default(), SAVED_EMPTY);
    let k = key(&board, 105);
    assert_eq!(card_of(&board, 105).assigned_to_me, Some(false), "«моя» снята");
    assert_eq!(r.changed, [k], "перемена только в «моя» — тоже записывается");
}

#[test]
fn a_card_changed_only_by_a_history_read_counts_as_changed() {
    // не в списке, не перечитана; единственная перемена — бейдж от прочитанной истории
    let mut board = Board::new(vec![watched(105, Status::Waiting)]);
    let reply = comment(REQUESTER, Some(5), t(170), "Можно закрывать");
    let mut f = list(vec![]);
    f.lifetimes = vec![(105, t(200), Ok(page(vec![reply])))];
    let r = run(&mut board, f, &mut Memory::default(), SAVED_EMPTY);
    assert_eq!(card_of(&board, 105).unread_comments, 1);
    assert_eq!(r.changed, [key(&board, 105)], "бейдж изменился — карточка в списке перемен");
}

// ---------- «прочитано» ----------

#[test]
fn newest_comment_is_the_latest_date_among_events_with_a_comment() {
    let status_change = Event { date: Some(t(50)), author: COLLEAGUE.into(), status: "Закрыта".into(), ..Default::default() };
    let undated = Event { date: None, comment: Some("без даты".into()), ..Default::default() };
    let p = page(vec![colleague(t(10), "а"), status_change.clone(), colleague(t(30), "б"), undated]);
    assert_eq!(newest_comment(&p), Some(t(30)), "смена статуса без комментария и запись без даты не в счёт");
    assert_eq!(newest_comment(&page(vec![status_change])), None, "комментариев нет");
    assert_eq!(newest_comment(&page(vec![])), None, "история пуста");
}

#[test]
fn newest_comment_ignores_events_whose_comment_is_empty_or_blank() {
    // `ToRows`: `Text = IsNullOrWhiteSpace(e.Comment) ? null : …` — «прочитано до» только по комментариям с текстом
    let blank = |at: Date, text: &str| Event { date: Some(at), author: COLLEAGUE.into(), comment: Some(text.into()), ..Default::default() };
    for empty in ["", "  \n", "\t"] {
        let p = page(vec![blank(t(40), empty), colleague(t(10), "текст")]);
        assert_eq!(newest_comment(&p), Some(t(10)), "позже — запись с комментарием {empty:?} (картинка без текста): не в счёт");
    }
    assert_eq!(newest_comment(&page(vec![blank(t(40), ""), blank(t(50), "   ")])), None, "текста нет нигде — None");
}

#[test]
fn mark_seen_moves_the_seen_mark_forward_only() {
    let mut c = card(1, Status::Inbox);
    c.unread_comments = 3;
    mark_seen(&mut c, Some(t(10)));
    assert_eq!(c.comments_seen_at, Some(t(10)), "отметки не было — ставится");
    mark_seen(&mut c, Some(t(20)));
    assert_eq!(c.comments_seen_at, Some(t(20)), "новее — сдвигается");
    mark_seen(&mut c, Some(t(15)));
    assert_eq!(c.comments_seen_at, Some(t(20)), "старее — назад не идёт");
    mark_seen(&mut c, None);
    assert_eq!(c.comments_seen_at, Some(t(20)), "комментариев нет — как было");
}

#[test]
fn mark_seen_always_puts_out_the_badge() {
    let mut c = card(1, Status::Inbox);
    c.comments_seen_at = Some(t(20));
    for newest in [Some(t(30)), Some(t(20)), Some(t(5)), None] {
        c.unread_comments = 2;
        mark_seen(&mut c, newest);
        assert_eq!(c.unread_comments, 0, "бейдж гаснет при newest = {newest:?}");
    }
}
