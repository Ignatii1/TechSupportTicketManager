//! Окно «Поиск заявок»: просмотр с тремя вкладками, вложения, «Открыть на доске», закрыть итог действия (1.2.0, правила
//! P1–P6 карточки 1.2.0-3; docs/HISTORY.md 2026-12-22, решение 7).

mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use serde_json::json;
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::shell::Shell;
use world::{Env, Opts, run};

/// Заявка 900 — с перепиской и двумя вложениями.
fn fill(e: &Env) {
    let life = json!({"TaskLifetimes": [
            {"Date": "2026-10-03T10:00:00", "EditorId": 2, "Editor": "Сидоров С.", "Comments": "Внутренняя заметка", "IsPublic": false, "StatusId": 38},
            {"Date": "2026-10-02T10:00:00", "EditorId": 1, "Editor": "Петрова Анна", "Comments": "Не печатает", "IsPublic": true, "StatusId": 31}],
        "Statuses": [{"Id": 31, "Name": "Открыта"}, {"Id": 38, "Name": "Ожидание ответа пользователя"}],
        "Paginator": {"Count": 2, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(900, life.to_string());
    let files =
        vec![(5001, "акт.txt".to_string(), "первый".as_bytes().to_vec()), (5002, "скан.txt".to_string(), "второй".as_bytes().to_vec())];
    e.world.files.lock().unwrap().insert(900, files);
}

/// Что записала поддельная оболочка Windows.
#[derive(Default)]
struct Rec {
    opened: RefCell<Vec<PathBuf>>,
    open_error: RefCell<Option<String>>,
    /// Адрес заявки в пометке «из интернета».
    marked: RefCell<Vec<String>>,
}

fn shell(e: &Env) -> Rc<Rec> {
    let rec = Rc::new(Rec::default());
    let (r1, r2, dir) = (rec.clone(), rec.clone(), e.dir.clone());
    e.app.use_shell(Shell {
        open: Rc::new(move |p| {
            r1.opened.borrow_mut().push(p.to_path_buf());
            r1.open_error.borrow().clone().map_or(Ok(()), Err)
        }),
        show_in_folder: Rc::new(|_| {}),
        is_dangerous: Rc::new(|_| false),
        ask_save_path: Rc::new(move |name| Some(dir.join(format!("сохранено-{name}")))),
        mark: Rc::new(move |_, page, _| {
            r2.marked.borrow_mut().push(page.to_string());
            true
        }),
        is_marked: Rc::new(|_| true),
        marks_matter: false,
        cache_root: e.dir.join("temp-files"),
        retry_delays: vec![Duration::ZERO; 3],
        move_file: |from, to| std::fs::rename(from, to),
    });
    rec
}

fn files(e: &Env) -> Vec<String> {
    e.app.finder.get_preview_files().iter().map(|f| f.name.to_string()).collect()
}

fn env(name: &str, jobs: &Jobs, o: Opts) -> Env {
    let e = Env::new(name, jobs, o);
    fill(&e);
    e.listed("принтер", 5);
    e
}

fn shown(name: &str, jobs: &Jobs, o: Opts) -> Env {
    let e = env(name, jobs, o);
    e.app.finder.invoke_pick(0, false, false);
    e.previewed();
    e
}

fn one_read_fills_all_three_tabs(jobs: &Jobs) {
    let e = shown("p1", jobs, Opts::default());
    let f = &e.app.finder;
    assert_eq!((e.count("/api/task/900"), e.count("/api/tasklifetime?")), (1, 1), "карточка и история — по разу");
    let meta = f.get_preview_meta().to_string();
    for part in ["Открыта", "Печать", "Петрова Анна", "14.10.2026"] {
        assert!(meta.contains(part), "в сведениях «{part}»: {meta}");
    }
    assert_eq!(f.get_preview_description(), "Описание заявки 900.");
    let comments: Vec<_> = f.get_preview_comments().iter().collect();
    let got: Vec<(String, String, bool, String)> =
        comments.iter().map(|c| (c.author.to_string(), c.text.to_string(), c.internal, c.status.to_string())).collect();
    let want = vec![
        ("Сидоров С.".to_string(), "Внутренняя заметка".to_string(), true, "Ожидание ответа пользователя".to_string()),
        ("Петрова Анна".to_string(), "Не печатает".to_string(), false, "Открыта".to_string()),
    ];
    assert_eq!(got, want, "свежие сверху, внутренние помечены, смены статуса");
    assert_eq!(comments[0].when, "03.10.2026 10:00", "дата с годом: находятся и давние заявки");
    let text = f.get_preview_text().to_string();
    assert!(text.contains("Описание заявки 900.") && text.contains("Внутренняя заметка"), "текст агента: {text}");
    assert_eq!(files(&e), ["акт.txt", "скан.txt"]);
    assert!(!f.get_preview_failed());
}

/// Пока показана та же заявка, строки переписки не пересоздаются: иначе окно теряет прокрутку и выделенный текст.
fn the_conversation_stays_as_it_was(jobs: &Jobs) {
    let e = shown("p1-same", jobs, Opts { board: vec![(901, "Inbox")], ..Opts::default() });
    let f = &e.app.finder;
    let before = f.get_preview_comments();
    assert!(before.row_count() > 0);
    f.invoke_toggle(1, false);
    f.invoke_toggle(2, false);
    f.invoke_add_picked(); // окно показано заново целиком
    assert!(f.get_work_message().contains("На доску"), "{}", f.get_work_message());
    assert!(f.get_preview_comments() == before, "те же строки, а не такие же");
}

fn an_unreadable_ticket_says_why(jobs: &Jobs) {
    let e = shown("p2", jobs, Opts::default());
    let f = &e.app.finder;
    e.world.errors.lock().unwrap().insert(901, 500);
    f.invoke_pick(1, false, false);
    e.wait("ошибка в просмотре", || f.get_preview_failed() && !f.get_preview_busy());
    assert!(f.get_preview_text().contains("500"), "причина: {}", f.get_preview_text());
    assert_eq!((f.get_preview_comments().row_count(), files(&e).len()), (0, 0), "переписки и вложений нет");
    f.invoke_pick(2, false, false);
    e.wait("следующая прочитана", || {
        !f.get_preview_busy() && !f.get_preview_failed() && f.get_preview_text().contains("заявки 902")
    });
}

fn another_row_clears_the_old_one_at_once(jobs: &Jobs) {
    let e = shown("p3", jobs, Opts::default());
    let f = &e.app.finder;
    assert!(f.get_preview_comments().row_count() > 0 && !files(&e).is_empty());
    e.world.holds.lock().unwrap().push("/api/task/901".into());
    f.invoke_pick(1, false, false);
    assert!(f.get_preview_busy(), "новая ещё читается");
    assert_eq!((f.get_preview_comments().row_count(), files(&e).len()), (0, 0), "прежних переписки и вложений уже нет");
    assert_eq!(f.get_preview_description(), "");
}

fn opening_and_saving_an_attachment(jobs: &Jobs) {
    let e = shown("p4", jobs, Opts::default());
    let rec = shell(&e);
    let f = &e.app.finder;
    f.invoke_open_file(0);
    e.wait("вложение открыто", || !rec.opened.borrow().is_empty());
    assert_eq!(e.count("/api/taskfile/5001"), 1, "скачано с сервера");
    assert_eq!(std::fs::read(&rec.opened.borrow()[0]).unwrap(), "первый".as_bytes(), "открыт тот файл");
    let page = format!("{}/Task/View/900", e.url.trim_end_matches('/'));
    assert_eq!(*rec.marked.borrow(), [page], "пометка «из интернета» — с адресом заявки, хоть её и нет на доске");
    assert_eq!(e.column(0), Vec::<String>::new(), "заявка на доску не попала");

    *rec.open_error.borrow_mut() = Some("нет программы".into());
    f.invoke_open_file(1);
    e.wait("итог в строке вложения", || f.get_preview_files().row_data(1).unwrap().status.contains("нет программы"));

    f.invoke_save_file(0);
    let target = e.dir.join("сохранено-акт.txt");
    e.wait("вложение сохранено", || {
        target.exists() && f.get_preview_files().row_data(0).unwrap().status.contains("сохранено")
    });
    assert_eq!(std::fs::read(&target).unwrap(), "первый".as_bytes());
}

fn a_read_only_board_refuses_in_the_row(jobs: &Jobs) {
    let e = shown("p4-ro", jobs, Opts { owner: false, ..Opts::default() });
    let rec = shell(&e);
    let f = &e.app.finder;
    f.invoke_open_file(0);
    let status = f.get_preview_files().row_data(0).unwrap().status.to_string();
    assert!(status.contains("чтения"), "отказ в строке вложения: {status:?}");
    e.fence();
    assert_eq!((e.count("/api/taskfile/"), rec.opened.borrow().len()), (0, 0), "ничего не качалось и не открывалось");
}

fn a_ticket_on_the_board_opens_there(jobs: &Jobs) {
    let e = shown("p5", jobs, Opts { board: vec![(998, "Inbox"), (900, "InProgress"), (999, "Inbox")], ..Opts::default() });
    let f = &e.app.finder;
    assert!(f.get_preview_on_board(), "показанная — на доске");
    assert_eq!(e.app.window.get_selected_key(), "");
    e.app.window.hide().unwrap(); // доска в трее
    f.invoke_open_on_board();
    assert!(e.app.window.window().is_visible(), "окно доски показано");
    assert_eq!(e.app.window.get_selected_key(), world::card_key(900).as_str(), "её карточка выбрана");
    assert!(e.app.window.get_panel_open(), "панель открыта");
    f.invoke_pick(1, false, false);
    assert!(!f.get_preview_on_board(), "другая — не на доске");
}

/// Карточка — внизу длинной колонки: «Открыть на доске» подводит её под глаза, а не только выбирает.
fn a_deep_card_is_brought_into_view(jobs: &Jobs) {
    let mut board: Vec<(i32, &'static str)> = (801..=830).map(|n| (n, "Inbox")).collect();
    board.push((900, "Inbox"));
    let e = shown("p5-deep", jobs, Opts { board, ..Opts::default() });
    let w = &e.app.window;
    w.window().set_size(slint::LogicalSize::new(1100.0, 700.0));
    slint::platform::update_timers_and_animations();
    assert!(in_column(w, 801) && !in_column(w, 900), "проверка сама: карточка ниже видимого");
    e.app.finder.invoke_open_on_board();
    let until = std::time::Instant::now() + Duration::from_secs(2);
    while !in_column(w, 900) && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
        slint::platform::update_timers_and_animations();
    }
    assert!(in_column(w, 900), "карточка на виду");
}

/// Доска свёрнута — высоты у колонок нет (Windows сообщает размер 0×0): место считается, когда окно развернётся, а не по нулю.
fn a_minimized_board_scrolls_when_it_is_restored(jobs: &Jobs) {
    let mut board: Vec<(i32, &'static str)> = vec![(900, "Inbox")];
    board.extend((801..=830).map(|n| (n, "Inbox")));
    let e = shown("p5-min", jobs, Opts { board, ..Opts::default() });
    let w = &e.app.window;
    let wait = |ms: u64| {
        let until = std::time::Instant::now() + Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        }
    };
    w.window().set_size(slint::LogicalSize::new(1100.0, 700.0));
    wait(20);
    assert!(in_column(w, 900), "проверка сама: карточка первая");
    w.window().set_size(slint::PhysicalSize::new(0, 0));
    wait(20);
    e.app.finder.invoke_open_on_board();
    wait(50);
    w.window().set_size(slint::LogicalSize::new(1100.0, 700.0));
    wait(100);
    assert!(in_column(w, 900), "карточка на виду и после развёртывания");
}

/// Карточка с этим номером видна в колонке целиком (уехавшую за край поиск по именам не отдаёт).
fn in_column(w: &ticketboard::MainWindow, n: i32) -> bool {
    let col = look::place(w, "Входящие", look::Role::List);
    look::find(w, &format!("#{n} Карточка {n}"), look::Role::ListItem)
        .iter()
        .map(look::rect)
        .any(|c| c.y >= col.y + 24.0 && c.bottom() <= col.bottom() + 0.5)
}

fn the_work_line_can_be_dismissed(jobs: &Jobs) {
    let e = shown("p6", jobs, Opts::default());
    let f = &e.app.finder;
    f.invoke_copy();
    let said = e.worked();
    assert!(said.contains("буфере"), "{said}");
    f.invoke_dismiss_work();
    assert_eq!(f.get_work_message(), "", "строка убрана");
}

#[test]
fn finder_preview() {
    run(&[
        ("P1 три вкладки из одного чтения", one_read_fills_all_three_tabs),
        ("P2 не прочиталась", an_unreadable_ticket_says_why),
        ("P3 другая строка", another_row_clears_the_old_one_at_once),
        ("P4 вложения", opening_and_saving_an_attachment),
        ("P4 только чтение", a_read_only_board_refuses_in_the_row),
        ("P1 переписка на месте", the_conversation_stays_as_it_was),
        ("P5 на доске", a_ticket_on_the_board_opens_there),
        ("P5 внизу колонки", a_deep_card_is_brought_into_view),
        ("P5 свёрнутая доска", a_minimized_board_scrolls_when_it_is_restored),
        ("P6 убрать итог", the_work_line_can_be_dismissed),
    ]);
}
