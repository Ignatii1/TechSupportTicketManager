//! Что заход автообновления читает с сервера (`MainViewModel.AutoSync.cs`: `AutoSyncAsync` до применения, очередь
//! перечитывания; `CheckCommentsAsync` до запросов) — карточка 5-1. Очереди — чистые функции над снимком доски; `fetch` —
//! настоящий клиент против поддельного сервера; три захода `BoardCheck.LimitsAsync` — один к одному (уведомления, лог и бейдж
//! того сценария — карточки 5-2 и 5-3). Сколько запросов идёт разом (не больше 4), поддельный сервер, отвечающий по одному
//! соединению, не покажет — это остаётся ревью.

mod common;

use chrono::Duration as Span;
use common::{Reply, route};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticketboard::autosync::read::{COMMENT_LIMIT, RECHECK_LIMIT, comments_due, fetch, recheck_queue};
use ticketboard::autosync::{Card, Memory, Snapshot};
use ticketboard::board::{Board, Date, Ticket};
use ticketboard::intraservice::{Client, Found, MyOpen, Task, User, parse};
use ticketboard::rules::ClosedNames;

/// Дата так, как её читает разбор ответов сервера.
fn date(s: &str) -> Date {
    parse::task(&format!(r#"{{"Id":1,"Name":"n","Changed":"{s}"}}"#), 1).unwrap().changed.unwrap()
}

fn base() -> Date {
    date("2026-10-01T09:00:00")
}

fn t(minutes: i64) -> Date {
    base() + Span::minutes(minutes)
}

fn card(id: i32) -> Card {
    Card {
        key: format!("k{id}"),
        id,
        done: false,
        assigned_to_me: None,
        last_sync_at: None,
        server_changed: None,
        comments_checked_for: None,
    }
}

/// Карточка, у которой есть что читать: `Changed` доски сдвинулся с отсчёта.
fn due_card(id: i32) -> Card {
    Card { server_changed: Some(t(100)), comments_checked_for: Some(t(50)), ..card(id) }
}

fn snap(cards: Vec<Card>) -> Snapshot {
    Snapshot { cards, selected: None }
}

fn row(id: i32, changed: Option<Date>) -> Found {
    Found { id, name: format!("Заявка {id}"), status: "Открыта".into(), changed, ..Default::default() }
}

fn mine(rows: Vec<Found>, complete: bool) -> MyOpen {
    MyOpen { total: rows.len() as i32, rows, complete, ..Default::default() }
}

fn task(id: i32, changed: Option<Date>) -> Task {
    Task { id, name: format!("Заявка {id}"), status: "Открыта".into(), changed, ..Default::default() }
}

fn ids(due: &[(i32, Date)]) -> Vec<i32> {
    due.iter().map(|d| d.0).collect()
}

// ---------- очередь перечитывания ----------

#[test]
fn recheck_takes_cards_that_dropped_out_and_are_not_done() {
    let cards = vec![card(1), Card { done: true, ..card(2) }, card(3), card(4)];
    let listed = mine(vec![row(3, None)], true);
    let mut memory = Memory::default();
    let now = t(500);
    assert_eq!(recheck_queue(&snap(cards), &listed, &mut memory, now), [1, 4], "в «Готово» и в списке моих — не перечитываем");
    let mut tried: Vec<_> = memory.rechecked.iter().map(|(k, v)| (*k, *v)).collect();
    tried.sort();
    assert_eq!(tried, [(1, now), (4, now)], "попытка отмечена у взятых, и только у них");
}

#[test]
fn recheck_nothing_to_read() {
    let mut memory = Memory::default();
    assert!(recheck_queue(&Snapshot::default(), &mine(vec![], true), &mut memory, t(1)).is_empty(), "доска пуста");
    let listed = mine(vec![row(1, None), row(2, None)], true);
    assert!(recheck_queue(&snap(vec![card(1), card(2)]), &listed, &mut memory, t(1)).is_empty(), "все в списке");
    assert!(memory.rechecked.is_empty(), "нечего брать — нечего отмечать");
}

#[test]
fn recheck_goes_by_attempts_never_tried_first() {
    let cards: Vec<Card> = (1..=4).map(card).collect();
    let mut memory = Memory::default();
    memory.rechecked.insert(1, t(5));
    memory.rechecked.insert(2, t(1));
    memory.rechecked.insert(4, t(3));
    // 3-ю не пробовали ни разу — первая; потом — кого дольше не пробовали
    assert_eq!(recheck_queue(&snap(cards), &mine(vec![], true), &mut memory, t(9)), [3, 2, 4, 1]);
}

#[test]
fn recheck_ties_just_dropped_mine_first_then_the_longest_unsynced() {
    let cards = vec![
        Card { assigned_to_me: Some(true), last_sync_at: Some(t(90)), ..card(1) }, // была моей, синхронизирована позже всех
        Card { assigned_to_me: None, last_sync_at: Some(t(30)), ..card(2) },
        Card { assigned_to_me: Some(false), last_sync_at: Some(t(10)), ..card(3) },
        Card { assigned_to_me: None, last_sync_at: None, ..card(4) },
    ];
    let mut memory = Memory::default();
    assert_eq!(
        recheck_queue(&snap(cards.clone()), &mine(vec![], true), &mut memory, t(500)),
        [1, 4, 3, 2],
        "целый список: бывшая моя — первой (хоть и свежее всех), потом давние, без отметки — раньше всех"
    );
    // список неполон — «выпала» ничего не значит: только давность
    let mut memory = Memory::default();
    assert_eq!(recheck_queue(&snap(cards), &mine(vec![], false), &mut memory, t(500)), [4, 3, 2, 1], "неполный список");
}

#[test]
fn recheck_equal_cards_keep_board_order() {
    let mut memory = Memory::default();
    let cards = vec![card(3), card(1), card(2)];
    assert_eq!(recheck_queue(&snap(cards), &mine(vec![], true), &mut memory, t(1)), [3, 1, 2]);
}

#[test]
fn recheck_is_limited_and_rotates() {
    let cards: Vec<Card> = (1..=25).map(|id| Card { last_sync_at: Some(t(id as i64)), ..card(id) }).collect();
    let mut memory = Memory::default();
    let first = recheck_queue(&snap(cards.clone()), &mine(vec![], true), &mut memory, t(100));
    assert_eq!(RECHECK_LIMIT, 20);
    assert_eq!(first, (1..=20).collect::<Vec<_>>(), "не больше 20 за заход, самые давние");
    assert_eq!(memory.rechecked.len(), 20, "отмечены только взятые");
    // следующий заход: сначала те, до кого не дошли, — не снова те же
    let second = recheck_queue(&snap(cards), &mine(vec![], true), &mut memory, t(200));
    assert_eq!(second, [21, 22, 23, 24, 25, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15]);
}

// ---------- очередь переписки ----------

#[test]
fn comments_changed_comes_from_row_then_reread_then_board() {
    let (x_row, x_task, y_board) = (t(300), t(310), t(320));
    let cards = vec![
        Card { server_changed: Some(y_board), comments_checked_for: Some(t(1)), ..card(1) }, // в списке: строка важнее доски
        Card { server_changed: Some(y_board), comments_checked_for: Some(t(1)), ..card(2) }, // перечитана: ответ важнее доски
        Card { server_changed: Some(y_board), comments_checked_for: Some(t(1)), ..card(3) }, // перечитана сбоем — доска
        Card { server_changed: Some(y_board), comments_checked_for: Some(t(1)), ..card(4) }, // перечитана, Changed нет — доска
        Card { server_changed: Some(y_board), comments_checked_for: Some(t(1)), ..card(5) }, // в списке без Changed — доска
        Card { server_changed: None, comments_checked_for: Some(t(1)), ..card(6) },          // перечитана, Changed в ответе
        Card { server_changed: None, comments_checked_for: Some(t(1)), ..card(7) },          // нигде нет Changed — нечего читать
    ];
    let listed = mine(vec![row(1, Some(x_row)), row(5, None)], true);
    let rechecked = vec![
        (2, Ok(task(2, Some(x_task)))),
        (3, Err("заявка не найдена".to_string())),
        (4, Ok(task(4, None))),
        (6, Ok(task(6, Some(x_task)))),
    ];
    let mut memory = Memory::default();
    let due = comments_due(&snap(cards), &listed, &rechecked, &mut memory, t(500));
    assert_eq!(due, [(1, x_row), (2, x_task), (3, y_board), (4, y_board), (5, y_board), (6, x_task)]);
}

#[test]
fn comments_first_sight_and_unchanged_are_not_read() {
    let cards = vec![
        Card { server_changed: Some(t(100)), comments_checked_for: None, ..card(1) }, // первая встреча — отсчёт, без запроса
        Card { server_changed: Some(t(100)), comments_checked_for: Some(t(100)), ..card(2) }, // не сдвинулся
        Card { server_changed: None, comments_checked_for: Some(t(100)), ..card(3) }, // Changed нигде нет
        Card { server_changed: Some(t(900)), comments_checked_for: Some(t(100)), ..card(4) }, // строка: равен — не сдвинулся
        Card { server_changed: Some(t(100)), comments_checked_for: Some(t(100)), ..card(5) }, // строка: сдвинулся
        due_card(6),
    ];
    let listed = mine(vec![row(4, Some(t(100))), row(5, Some(t(200)))], true);
    let mut memory = Memory::default();
    let due = comments_due(&snap(cards), &listed, &[], &mut memory, t(500));
    assert_eq!(due, [(5, t(200)), (6, t(100))], "Changed сверяется с отсчётом по той же строке, по которой он выбран");
}

#[test]
fn comments_done_cards_are_read_too() {
    let cards = vec![Card { done: true, ..due_card(1) }];
    let mut memory = Memory::default();
    assert_eq!(comments_due(&snap(cards), &mine(vec![], true), &[], &mut memory, t(500)), [(1, t(100))], "в «Готово» тоже, как у C#");
}

#[test]
fn comments_selected_first_then_by_attempts_then_board_order() {
    let cards: Vec<Card> = (1..=5).map(due_card).collect();
    let mut memory = Memory::default();
    memory.comments_tried.insert(1, t(5));
    memory.comments_tried.insert(2, t(1));
    memory.comments_tried.insert(4, t(1));
    // 3 и 5 — не пробовали ни разу, среди равных — порядок доски
    let due = comments_due(&snap(cards.clone()), &mine(vec![], true), &[], &mut memory, t(9));
    assert_eq!(ids(&due), [3, 5, 2, 4, 1]);
    // выбранная — первой, даже у кого свежая попытка
    let mut memory = Memory::default();
    memory.comments_tried.insert(1, t(5));
    let selected = Snapshot { cards, selected: Some("k1".into()) };
    assert_eq!(ids(&comments_due(&selected, &mine(vec![], true), &[], &mut memory, t(9))), [1, 2, 3, 4, 5]);
}

#[test]
fn comments_limited_marked_and_rotating() {
    let cards: Vec<Card> = (1..=12).map(due_card).collect();
    let mut memory = Memory::default();
    let first = comments_due(&snap(cards.clone()), &mine(vec![], true), &[], &mut memory, t(200));
    assert_eq!(COMMENT_LIMIT, 10);
    assert_eq!(ids(&first), (1..=10).collect::<Vec<_>>(), "не больше 10 за заход");
    assert_eq!(memory.comments_tried.len(), 10);
    assert!(memory.comments_tried.values().all(|v| *v == t(200)), "попытка отмечена временем захода");
    assert!(!memory.comments_tried.contains_key(&11), "не взятые не отмечены");
    let second = comments_due(&snap(cards), &mine(vec![], true), &[], &mut memory, t(300));
    assert_eq!(ids(&second), [11, 12, 1, 2, 3, 4, 5, 6, 7, 8], "в следующий заход — те, до кого не дошли");
}

// ---------- fetch ----------

fn client(url: &str) -> Client {
    Client::new(url, "me", "p", Duration::from_secs(10))
}

fn paths(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().iter().map(|h| h.split(' ').nth(1).unwrap_or("").to_string()).collect()
}

fn count(seen: &Arc<Mutex<Vec<String>>>, prefix: &str) -> usize {
    paths(seen).iter().filter(|p| p.starts_with(prefix)).count()
}

fn rechecks(seen: &Arc<Mutex<Vec<String>>>, id: i32) -> usize {
    count(seen, &format!("/api/task/{id}?"))
}

fn lifetimes(seen: &Arc<Mutex<Vec<String>>>, id: i32) -> usize {
    count(seen, &format!("/api/tasklifetime?taskid={id}&"))
}

const USER: &str = r#"{"Id":40800,"Name":"Иванов Иван Иванович"}"#;
const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
const LIFE: &str = r#"{"TaskLifetimes":[{"Date":"2026-10-06T10:00:00","Editor":"Сидоров С.","EditorId":9,"Comments":"Комментарий"}],"Paginator":{"Page":1,"PageCount":1}}"#;

fn me() -> User {
    User { id: 40800, name: "Иванов Иван Иванович".into() }
}

fn list_of(rows: &[(i32, &str)]) -> String {
    let items: Vec<String> =
        rows.iter().map(|(id, ch)| format!(r#"{{"Id":{id},"Name":"Моя {id}","StatusName":"Открыта","Changed":"{ch}"}}"#)).collect();
    format!(r#"{{"Tasks":[{}],"Paginator":{{"Count":{n},"Page":1,"PageCount":1}}}}"#, items.join(","), n = rows.len())
}

/// Правка карточек доски по номерам Интрасервиса — то, что между заходами делает применение (карточка 5-2).
fn edit(board: &mut Board, ids: &[i32], change: impl Fn(&mut Ticket)) {
    let keys: Vec<String> = board.all().filter(|x| x.intraservice_id.is_some_and(|id| ids.contains(&id))).map(|x| x.id.clone()).collect();
    for key in keys {
        change(board.find_mut(&key).unwrap());
    }
}

fn id_after(path: &str, marker: &str) -> i32 {
    let rest = path.split(marker).nth(1).unwrap_or("");
    rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

#[test]
fn known_user_is_not_asked_again() {
    let (url, seen) = route(|path| match path {
        "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
        "/api/taskstatus" => Reply::json(STATUSES),
        p if p.starts_with("/api/task?") => Reply::json(&list_of(&[(1, "2026-10-05T10:00:00")])),
        _ => Reply::new(404, "text/plain", ""),
    });
    let c = client(&url);
    let mut memory = Memory { me: Some(me()), ..Memory::default() };
    let got = fetch(&c, &Snapshot::default(), &ClosedNames::default(), &mut memory, t(1));
    assert_eq!(count(&seen, "/api/user"), 0, "«кто я» известен — сервер о нём не спрашивают");
    assert_eq!((got.mine.rows.iter().map(|f| f.id).collect::<Vec<_>>(), got.mine.me), (vec![1], Some(me())));
    assert!(paths(&seen).iter().any(|p| p.starts_with("/api/task?ExecutorIds=40800&")), "список — по номеру из памяти");
}

#[test]
fn unknown_user_is_asked_once_per_run() {
    let (url, seen) = route(|path| match path {
        "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
        "/api/taskstatus" => Reply::json(STATUSES),
        p if p.starts_with("/api/task?") => Reply::json(&list_of(&[(1, "2026-10-05T10:00:00")])),
        _ => Reply::new(404, "text/plain", ""),
    });
    let c = client(&url);
    let mut memory = Memory::default();
    let first = fetch(&c, &Snapshot::default(), &ClosedNames::default(), &mut memory, t(1));
    assert_eq!((count(&seen, "/api/user"), first.mine.me, memory.me.clone()), (1, Some(me()), Some(me())), "спросили и запомнили");
    fetch(&c, &Snapshot::default(), &ClosedNames::default(), &mut memory, t(2));
    assert_eq!(count(&seen, "/api/user"), 1, "второй заход — из памяти");
}

#[test]
fn failed_list_stops_the_pass() {
    // карточки есть и перечитывались бы, и переписка сдвинулась бы — но списка нет, дальше заход не идёт
    let cards = vec![card(1), due_card(2)];
    let board = snap(cards);
    for broken in ["user", "list"] {
        let (url, seen) = route(move |path| match path {
            "/api/user?getcurrentuserinfo=true" if broken == "user" => Reply::new(500, "application/json", r#"{"Message":"сбой"}"#),
            "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
            "/api/taskstatus" => Reply::json(STATUSES),
            p if p.starts_with("/api/task?") => Reply::new(500, "application/json", r#"{"Message":"сбой"}"#),
            _ => Reply::json(LIFE),
        });
        let mut memory = Memory::default();
        let got = fetch(&client(&url), &board, &ClosedNames::default(), &mut memory, t(1));
        assert!(got.mine.rows.is_empty() && !got.mine.error.is_empty(), "[{broken}] ошибка списка отдана заходу: {:?}", got.mine);
        assert!(got.rechecked.is_empty() && got.lifetimes.is_empty(), "[{broken}] ничего не перечитано");
        assert_eq!(
            (count(&seen, "/api/task/"), count(&seen, "/api/tasklifetime")),
            (0, 0),
            "[{broken}] после неудачного списка — ни запроса: {:?}",
            paths(&seen)
        );
        assert!(memory.rechecked.is_empty() && memory.comments_tried.is_empty(), "[{broken}] очереди не отмечены");
    }
}

#[test]
fn a_pass_reads_the_first_history_page_of_changed_tickets_only() {
    // 1 — в списке, Changed сдвинулся; 2 — в списке, не сдвинулся (раздел 3 BoardCheck: заход без перемен историю не читает);
    // 3 — выпала из списка, перечитана, её Changed в ответе сдвинулся
    let changed = "2026-10-05T10:00:00";
    let (url, seen) = route(move |path| match path {
        "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
        "/api/taskstatus" => Reply::json(STATUSES),
        p if p.starts_with("/api/task?") => Reply::json(&list_of(&[(1, changed), (2, changed)])),
        "/api/task/3?include=status" => {
            Reply::json(r#"{"Task":{"Id":3,"Name":"Чужая","StatusName":"Открыта","Changed":"2026-10-06T10:00:00"}}"#)
        }
        p if p.starts_with("/api/tasklifetime?") => Reply::json(LIFE),
        _ => Reply::new(404, "text/plain", ""),
    });
    let seen_by = Some(date("2026-10-01T10:00:00"));
    let cards = vec![
        Card { comments_checked_for: seen_by, ..card(1) },
        Card { comments_checked_for: Some(date(changed)), ..card(2) },
        Card { comments_checked_for: seen_by, ..card(3) },
    ];
    let mut memory = Memory::default();
    let got = fetch(&client(&url), &snap(cards), &ClosedNames::default(), &mut memory, t(1));
    assert_eq!(got.rechecked.iter().map(|r| (r.0, r.1.is_ok())).collect::<Vec<_>>(), [(3, true)], "перечитана одна, выпавшая");
    assert_eq!(
        got.lifetimes.iter().map(|l| (l.0, l.1)).collect::<Vec<_>>(),
        [(1, date(changed)), (3, date("2026-10-06T10:00:00"))],
        "история — у сдвинувшихся, с тем Changed, на который читали"
    );
    assert!(got.lifetimes.iter().all(|l| l.2.as_ref().is_ok_and(|p| p.events.len() == 1)), "первая страница истории");
    assert_eq!((lifetimes(&seen, 1), lifetimes(&seen, 2), lifetimes(&seen, 3)), (1, 0, 1));
    assert!(
        paths(&seen).contains(&"/api/tasklifetime?taskid=1&include=status&lastcommentsontop=true&pagesize=50".to_string()),
        "первая страница — без page: {:?}",
        paths(&seen)
    );
    assert_eq!(memory.comments_tried.keys().copied().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>(), [1, 3]);
    // заход без перемен: теперь отсчёт у всех равен Changed — истории нет вовсе
    let calm = vec![
        Card { comments_checked_for: Some(date(changed)), server_changed: Some(date(changed)), ..card(1) },
        Card { comments_checked_for: Some(date(changed)), ..card(2) },
    ];
    let before = count(&seen, "/api/tasklifetime");
    let got = fetch(&client(&url), &snap(calm), &ClosedNames::default(), &mut Memory::default(), t(2));
    assert!(got.lifetimes.is_empty() && count(&seen, "/api/tasklifetime") == before, "заход без перемен историю не читает");
}

/// `BoardCheck.LimitsAsync`: 1–20 удалены на сервере (404), 21–25 чужие, 26 — была моей, передали; у всех на доске давний
/// `last_sync_at`, у 26-й самый свежий. 41–53 мои с новым `Changed`; историю 41–50 не дают (403), 51–53 — читается.
#[test]
fn limits_three_passes() {
    let epoch = Arc::new(AtomicUsize::new(0));
    let served = epoch.clone();
    let (url, seen) = route(move |path| {
        let changed = if served.load(SeqCst) < 2 { "2026-10-05T10:00:00" } else { "2026-10-07T10:00:00" };
        match path {
            "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
            "/api/taskstatus" => Reply::json(STATUSES),
            p if p.starts_with("/api/task?") => {
                let rows: Vec<(i32, &str)> = (41..=53).map(|id| (id, changed)).collect();
                Reply::json(&list_of(&rows))
            }
            p if p.starts_with("/api/task/") => match id_after(p, "/api/task/") {
                id if id <= 20 => Reply::new(404, "application/json", r#"{"Message":"нет такой"}"#),
                id => Reply::json(&format!(r#"{{"Task":{{"Id":{id},"Name":"Чужая {id}","StatusName":"Открыта"}}}}"#)),
            },
            p if p.starts_with("/api/tasklifetime?") => match id_after(p, "taskid=") {
                id if id <= 50 => Reply::new(403, "application/json", r#"{"Message":"запрещено"}"#),
                _ => Reply::json(LIFE),
            },
            _ => Reply::new(404, "text/plain", ""),
        }
    });
    let synced = date("2026-09-01T09:00:00");
    let checked = date("2026-09-30T09:00:00");
    let mut tickets = Vec::new();
    for id in 41..=53 {
        let mut x = Ticket::new(base());
        x.intraservice_id = Some(id);
        x.assigned_to_me = Some(true);
        x.comments_checked_for = Some(checked);
        tickets.push(x);
    }
    for id in 1..=26 {
        let mut x = Ticket::new(base());
        x.intraservice_id = Some(id);
        x.assigned_to_me = Some(id == 26);
        x.last_sync_at = Some(synced + Span::minutes(if id == 26 { 100 } else { id as i64 }));
        tickets.push(x);
    }
    let mut board = Board::new(tickets);
    let c = client(&url);
    let closed = ClosedNames::default();
    let mut memory = Memory::default();
    let ids_of = |from: i32, to: i32| (from..=to).collect::<Vec<_>>();
    let rechecks_of = |from: i32, to: i32| ids_of(from, to).iter().map(|id| rechecks(&seen, *id)).collect::<Vec<_>>();
    let lifetimes_of = |from: i32, to: i32| ids_of(from, to).iter().map(|id| lifetimes(&seen, *id)).collect::<Vec<_>>();
    let (now1, now2, now3) = (date("2026-10-06T08:00:00"), date("2026-10-06T08:05:00"), date("2026-10-06T08:10:00"));

    // заход 1
    let first = fetch(&c, &Snapshot::of(&board, ""), &closed, &mut memory, now1);
    assert_eq!(rechecks(&seen, 26), 1, "только что переданная — в первом же заходе, хоть и обновлялась позже всех");
    assert_eq!(rechecks_of(1, 19), vec![1; 19], "самые давние перечитаны");
    assert_eq!(rechecks_of(20, 25), vec![0; 6], "перечитано 20: до этих не дошли");
    assert_eq!(lifetimes_of(41, 50), vec![1; 10], "переписка — 10 за заход");
    assert_eq!(lifetimes_of(51, 53), vec![0; 3], "…остальные потом");
    assert_eq!(first.rechecked.len(), 20);
    assert_eq!(first.rechecked[0].0, 26, "в очереди она первая");
    assert!(first.rechecked.iter().filter(|r| r.0 <= 19).all(|r| r.1.is_err()) && first.rechecked[0].1.is_ok(), "ответы с номерами");
    assert!(first.lifetimes.iter().all(|l| l.2.is_err()), "403 отдан заходу, не потерян");

    // между заходами доска применила ответы 5-2: 26-я перечитана (не моя, обновлена сейчас), история 51–53 ещё не читалась
    edit(&mut board, &[26], |x| {
        x.assigned_to_me = Some(false);
        x.last_sync_at = Some(now1);
    });
    // заход 2: сначала те, до кого не дошли, — а не снова сбойные
    fetch(&c, &Snapshot::of(&board, ""), &closed, &mut memory, now2);
    assert_eq!(rechecks_of(20, 25), vec![1; 6], "перечитаны те, до кого не дошли");
    assert_eq!(rechecks(&seen, 26), 1, "26-я, только что обновлённая, во второй раз не нужна (как у C#: всего один раз)");
    assert_eq!(lifetimes_of(51, 53), vec![1; 3], "переписку прочитали у тех, до кого не дошли, — сбойные не загораживают");
    assert_eq!(lifetimes_of(41, 47), vec![2; 7], "…а из сбойных — первые семь (10 за заход)");
    assert_eq!(lifetimes_of(48, 50), vec![1; 3]);

    // заход 3: у всех тринадцати опять новое; открытая в панели (53-я) — первой, 47-я, 51-я и 52-я ждут
    epoch.store(2, SeqCst);
    // отсчёт после чтения во втором заходе
    edit(&mut board, &[51, 52, 53], |x| x.comments_checked_for = Some(date("2026-10-05T10:00:00")));
    let selected = board.all().find(|x| x.intraservice_id == Some(53)).unwrap().id.clone();
    let before: Vec<usize> = lifetimes_of(41, 53);
    let third = fetch(&c, &Snapshot::of(&board, &selected), &closed, &mut memory, now3);
    let after: Vec<usize> = lifetimes_of(41, 53);
    let read: Vec<i32> = (41..=53).filter(|id| after[(*id - 41) as usize] > before[(*id - 41) as usize]).collect();
    assert_eq!(read, [41, 42, 43, 44, 45, 46, 48, 49, 50, 53], "открытая в панели — первой: 47, 51 и 52 ждут");
    assert_eq!(third.lifetimes[0].0, 53, "и в порядке чтения она первая");
    assert_eq!(third.lifetimes[0].1, date("2026-10-07T10:00:00"), "читают на новый Changed");
}
