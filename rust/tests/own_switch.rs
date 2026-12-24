//! Интрасервис выключили посреди работы, начатой человеком или программой (1.7.0, находки последней проверки): выгрузка в базу, запрос
//! агенту, вложения, зеркало. Оборванное не выдаёт себя за сбой диска или сервера, ничего не портит в базе и не оставляет следов, когда
//! Интрасервис включат снова. Окно без экрана, сценарии под `catch_unwind`.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/own_kit.rs"]
mod own;
#[path = "common/palette_kit.rs"]
mod pal;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::{Setup, boot, card, settle};
use own::{top, turn};
use serde_json::{Value, json};
use slint::Model;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::shell::Shell;
use world::{Env, card_key, run};

const FILES: &str = "/api/taskfile/";

fn with_file(n: i32) -> Value {
    let mut c = card(n, "InProgress");
    c["Files"] = json!([{"Id": 1, "Name": "снимок.png"}]);
    // отсчёт новых комментариев уже начат
    c["CommentsCheckedFor"] = "2026-10-01T10:00:00+00:00".into();
    c["CommentsSeenAt"] = "2026-10-01T10:00:00+00:00".into();
    c
}

/// Карточка 901 с вложением, которое есть и на сервере; закрытые и отправка выключены, открытые — не выгружаются сами.
#[track_caller]
fn ready(name: &str, jobs: &Jobs) -> Env {
    let settings = json!({"KnowledgeOpenTickets": false, "KnowledgeAttachments": "All"});
    let e = boot(name, jobs, Setup { cards: vec![with_file(901), card(902, "InProgress")], settings, ..Setup::default() });
    e.world.files.lock().unwrap().insert(901, vec![(1, "снимок.png".into(), vec![7; 5000])]);
    e
}

#[track_caller]
fn started(name: &str, jobs: &Jobs) -> Env {
    let e = ready(name, jobs);
    show(&e);
    e
}

fn show(e: &Env) {
    e.app.window.invoke_select(card_key(901).into());
    slint::platform::update_timers_and_animations();
}

/// Придержать ответы на `prefix`, начать, выключить, отпустить, дождаться конца.
#[track_caller]
fn cut(e: &Env, prefix: &str, start: impl FnOnce(), ended: impl Fn() -> bool) {
    let before = e.count(prefix);
    e.world.holds.lock().unwrap().push(prefix.into());
    start();
    e.wait("запрос дошёл до сервера", || e.count(prefix) > before);
    turn(e, false);
    e.world.holds.lock().unwrap().clear();
    e.wait("работа кончилась", &ended);
    settle(&e.jobs, Duration::from_millis(400), || false);
}

/// Включили снова: под ⟳ ничего о прежнем режиме.
#[track_caller]
fn no_trace_when_on(e: &Env) {
    turn(e, true);
    assert_eq!(e.app.window.get_sync_message().as_str(), "", "под ⟳ — ничего от оборванного");
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for entry in fs::read_dir(d).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() { dirs.push(path) } else { found.push(path.strip_prefix(dir).unwrap().display().to_string()) }
        }
    }
    found.sort();
    found
}

fn the_journal_has_no_trouble(e: &Env) {
    kit::opened(e);
    let red: Vec<_> = kit::journal(e).into_iter().filter(|j| j.1 == 3).collect();
    assert!(red.is_empty(), "в журнале окна «База знаний» нет бед: {red:?}");
}

fn an_export_cut_at_the_attachment_writes_nothing(jobs: &Jobs) {
    let e = started("sw-export", jobs);
    e.wait("размер вложения узнан", || {
        e.count(FILES) >= 1 && !e.app.window.get_attachments().row_data(0).unwrap().size.is_empty()
    });
    cut(&e, FILES, || e.app.window.invoke_export_to_base(), || !e.app.window.get_exporting_to_base());
    let tickets: Vec<String> = files_in(&e.base).into_iter().filter(|f| f.contains("901")).collect();
    assert!(tickets.is_empty(), "файл заявки без вложения, помеченного сбойным, не записан: {tickets:?}");
    the_journal_has_no_trouble(&e);
    no_trace_when_on(&e);
}

fn an_agent_request_cut_does_not_touch_the_clipboard(jobs: &Jobs) {
    let e = started("sw-ask", jobs);
    e.wait("тихое чтение прошло", || e.count("/api/tasklifetime?") >= 1);
    cut(&e, "/api/tasklifetime?", || e.app.window.invoke_ask_base(), || !e.app.window.get_asking_base());
    assert!(e.clip.borrow().is_empty(), "в буфер ничего не легло: {:?}", e.clip.borrow());
    no_trace_when_on(&e);
}

fn an_export_cut_at_the_card_says_nothing(jobs: &Jobs) {
    let e = started("sw-export-card", jobs);
    e.wait("тихое чтение прошло", || e.count("/api/tasklifetime?") >= 1);
    cut(&e, "/api/task/901", || e.app.window.invoke_export_to_base(), || !e.app.window.get_exporting_to_base());
    the_journal_has_no_trouble(&e);
    no_trace_when_on(&e);
}

fn the_quick_search_command_cut_says_nothing(jobs: &Jobs) {
    let e = started("sw-palette", jobs);
    e.wait("тихое чтение прошло", || e.count("/api/tasklifetime?") >= 1);
    pal::open(&e);
    pal::paste(&e, "Заявка 902");
    e.wait("карточка выбрана", || pal::selected(&e) >= 0);
    settle(&e.jobs, Duration::from_millis(300), || false);
    let start = || pal::ctrl(&e, slint::platform::Key::Return);
    cut(&e, "/api/tasklifetime?", start, || true);
    settle(&e.jobs, Duration::from_millis(600), || false);
    assert!(e.clip.borrow().is_empty(), "в буфер ничего не легло");
    turn(&e, true);
    assert_eq!(e.app.window.get_palette().said.as_str(), "", "в быстром поиске ни «готовлю…», ни «выключен»");
    pal::ctrl(&e, slint::platform::Key::Return);
    e.wait("команда начинается снова", || !e.clip.borrow().is_empty());
}

fn a_download_cut_is_not_a_disk_error(jobs: &Jobs) {
    let e = started("sw-save", jobs);
    let target = e.dir.join("сохранено.png");
    let to = target.clone();
    e.app.use_shell(Shell { ask_save_path: Rc::new(move |_| Some(to.clone())), cache_root: e.dir.join("temp"), ..Shell::default() });
    e.wait("размер вложения узнан", || !e.app.window.get_attachments().row_data(0).unwrap().size.is_empty());
    let row = || e.app.window.get_attachments().row_data(0).unwrap();
    cut(&e, FILES, || e.app.window.invoke_save_attachment(0), || !row().busy);
    assert_eq!(row().status.as_str(), "", "под вложением — ни «не сохранилось», ни хода");
    assert!(!target.exists(), "и обрывка на диске нет");
    let left: Vec<String> = files_in(&e.dir).into_iter().filter(|f| f.contains("сохранено") || f.ends_with(".tmp")).collect();
    assert!(left.is_empty(), "временных файлов нет: {left:?}");
}

fn the_size_is_asked_again(jobs: &Jobs) {
    let e = ready("sw-size", jobs);
    cut(&e, FILES, || show(&e), || true);
    let size = || e.app.window.get_attachments().row_data(0).unwrap().size.to_string();
    assert_eq!(size(), "", "проверка сама: размер не узнан");
    turn(&e, true);
    e.wait("размер спросили снова", || !size().is_empty());
}

/// Новые комментарии, что ещё не видели: без Интрасервиса любая клавиша на доске не делает их прочитанными.
fn unseen_comments_stay_unseen(jobs: &Jobs) {
    let e = started("sw-unread", jobs);
    e.wait("переписка показана", || e.app.window.get_comments_message() == "только смены статуса");
    let life = json!({"TaskLifetimes": [{"Date": "2026-10-20T14:00:48", "EditorId": 9, "Editor": "Сидоров", "Comments": "Новый вопрос"}],
        "Statuses": [], "Paginator": {"Count": 1, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(901, life.to_string());
    e.world.rows.lock().unwrap().push(world::Row { changed: "2026-10-20T14:00:48".into(), ..world::row(901) });
    assert!(e.app.auto_sync_now(), "проверка сама: заход");
    e.wait("новый комментарий замечен", || top(&e, 1).unread == 1);
    e.wait("заход кончился", || !e.app.auto_sync_running());
    settle(&e.jobs, Duration::from_millis(400), || false);
    turn(&e, false);
    e.app.window.invoke_acted();
    turn(&e, true);
    assert_eq!(top(&e, 1).unread, 1, "включили — число на месте");
}

/// Заход автовыгрузки и выгрузка из окна поиска остановлены, а не «сломались»: в errors.log нет ни слова.
#[track_caller]
fn the_log_is_silent(e: &Env) {
    let log = fs::read_to_string(e.dir.join("errors.log")).unwrap_or_default();
    assert!(!log.contains("выключен") && !log.contains("ыгрузк"), "errors.log: {log}");
}

fn a_pass_cut_is_a_stop(jobs: &Jobs) {
    let many = (901..925).map(|n| card(n, "InProgress")).collect();
    let e = boot("sw-pass", jobs, Setup { cards: many, ..Setup::default() });
    cut(&e, "/api/task/", || assert!(e.app.auto_export_now()), || !e.app.auto_export_running());
    the_log_is_silent(&e);
    the_journal_has_no_trouble(&e);
}

fn a_mass_export_cut_is_a_stop(jobs: &Jobs) {
    let e = started("sw-mass", jobs);
    e.world.rows.lock().unwrap().extend((950..970).map(world::row));
    e.app.window.invoke_open_search();
    e.listed("заявка", 20);
    e.app.finder.invoke_toggle_all();
    cut(&e, "/api/task/", || e.app.finder.invoke_export_selected(), || !e.app.finder.get_working());
    let said = e.app.finder.get_work_message().to_string();
    assert!(said.starts_with("Остановлено"), "итог — остановка: «{said}»");
    the_log_is_silent(&e);
}

#[test]
fn own_switch() {
    run(&[
        ("выгрузка в базу: вложение", an_export_cut_at_the_attachment_writes_nothing),
        ("выгрузка в базу: карточка", an_export_cut_at_the_card_says_nothing),
        ("запрос агенту", an_agent_request_cut_does_not_touch_the_clipboard),
        ("запрос агенту из Ctrl+K", the_quick_search_command_cut_says_nothing),
        ("сохранение вложения", a_download_cut_is_not_a_disk_error),
        ("размер вложения", the_size_is_asked_again),
        ("новые комментарии", unseen_comments_stay_unseen),
        ("заход автовыгрузки", a_pass_cut_is_a_stop),
        ("выгрузка из окна поиска", a_mass_export_cut_is_a_stop),
    ]);
}
