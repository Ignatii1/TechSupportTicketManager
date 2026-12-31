//! Сбой фоновой работы доски, окон «База знаний» и «Настройки» (1.19.0): заходы, импорт и F5, отправка, проверки подключения, маркировка,
//! быстрое добавление, новая версия. Доска над поддельным Интрасервисом — `common/centre_kit.rs`; один `#[test]` на файл.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/marking_server.rs"]
mod marks;
#[path = "common/work_kit.rs"]
mod work_kit;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use common::{Reply, serve_paths};
use kit::{Rig, Setup, boot, card, closed_row, loaded, open, put_ticket, said, value};
use marks::{LOGIN, Marks, ORDER, PASSWORD, locked, maker};
use serde_json::json;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use ticketboard::board::now;
use work_kit::{At, CRASHED, Job, Scenario, Suite, crash, fell, only, retire_earlier, says, scenarios, settles, turn, until};
use world::{Env, card_key, row, run};

fn start(name: &str, jobs: &Jobs, settings: serde_json::Value) -> Env {
    let e = boot(name, jobs, Setup { settings, ..Setup::default() });
    e.app.use_panel_pause(Duration::from_secs(1_000_000));
    retire_earlier(&e.app.window);
    e
}

/// Первая колонка — названия карточек всех колонок.
fn titles(e: &Env) -> Vec<String> {
    (0..4).flat_map(|i| e.column(i)).collect()
}

fn dialog(e: &Env) -> String {
    let w = &e.app.window;
    if w.get_dialog_open() { format!("{}\n{}", w.get_dialog_heading(), w.get_dialog_text()) } else { String::new() }
}

// ---------- заходы ----------

fn closed() -> serde_json::Value {
    json!({"AutoExportClosed": true})
}

fn auto_export(jobs: &Jobs) {
    let e = start("wb-export", jobs, closed());
    e.world.rows.lock().unwrap().push(closed_row(701));
    let crashed = crash(Job::AutoExport, At::Start);
    e.app.auto_export_now();
    let want = format!("выгрузка: {CRASHED}");
    says(jobs, "строка в подсказке трея", &want, || e.app.tray_tip());
    fell(jobs, crashed);
    open(&e);
    says(jobs, "журнал окна «База знаний»", &want, || said(&e).join("\n"));
    until(jobs, "«занято» снято", || !e.app.auto_export_running() && !e.app.centre.get_busy());
    assert!(e.app.auto_export_now(), "следующий заход начинается");
    until(jobs, "и выгружает", || e.base_files().iter().any(|f| f.contains("701")) && !e.app.auto_export_running());
}

fn a_crash_after_the_auto_export_leaves_it_working(jobs: &Jobs) {
    let e = start("wb-export-end", jobs, closed());
    e.world.rows.lock().unwrap().push(closed_row(701));
    let crashed = crash(Job::AutoExport, At::End);
    assert!(e.app.auto_export_now(), "заход начался");
    fell(jobs, crashed);
    until(jobs, "«занято» снято, выгруженное на месте", || {
        !e.app.auto_export_running() && !e.base_files().is_empty()
    });
    e.world.rows.lock().unwrap().push(closed_row(702));
    assert!(e.app.auto_export_now(), "следующий заход начинается");
    until(jobs, "и выгружает новое", || e.base_files().iter().any(|f| f.contains("702")) && !e.app.auto_export_running());
}

fn auto_sync(jobs: &Jobs) {
    let e = start("wb-sync", jobs, json!({}));
    let w = &e.app.window;
    let crashed = crash(Job::AutoSync, At::Start);
    assert!(e.app.auto_sync_now(), "заход начался");
    until(jobs, "сбой захода или его итог", || crashed.over() || !w.get_sync_state().is_empty());
    fell(jobs, crashed);
    until(jobs, "заход не «идёт»", || !e.app.auto_sync_running());
    assert!(e.app.auto_sync_now(), "следующий заход начинается: память — новая, как после запуска");
    until(jobs, "и кончается итогом в заголовке", || {
        !e.app.auto_sync_running() && !w.get_sync_state().is_empty()
    });
}

/// Автовыгрузка, что шла следом за заходом, всё равно идёт.
fn the_export_after_a_crashed_pass(jobs: &Jobs) {
    let e = start("wb-sync-export", jobs, json!({}));
    let crashed = crash(Job::AutoSync, At::Start);
    e.app.auto_tick();
    until(jobs, "сбой захода или база записана", || crashed.over() || e.base.join("OPEN.md").exists());
    fell(jobs, crashed);
    until(jobs, "выгрузка после упавшего захода прошла", || {
        e.base.join("OPEN.md").exists() && !e.app.auto_export_running()
    });
}

// ---------- импорт и F5 ----------

fn import(jobs: &Jobs) {
    let e = start("wb-import", jobs, json!({}));
    e.world.rows.lock().unwrap().push(row(910));
    let w = &e.app.window;
    let crashed = crash(Job::Import, At::Start);
    w.invoke_import_mine();
    says(jobs, "окно итога импорта называет сбой", CRASHED, || dialog(&e));
    fell(jobs, crashed);
    assert!(!w.get_importing(), "кнопка снова работает");
    assert!(!titles(&e).contains(&"Заявка 910".to_string()), "ничего не добавлено: {:?}", titles(&e));
    w.invoke_dialog_close();
    w.invoke_import_mine();
    until(jobs, "повтор добавил заявку", || titles(&e).contains(&"Заявка 910".to_string()) && !w.get_importing());
}

fn refresh(jobs: &Jobs) {
    let e = start("wb-f5", jobs, json!({}));
    let w = &e.app.window;
    let crashed = crash(Job::Refresh, At::Start);
    w.invoke_refresh_all();
    says(jobs, "окно итога F5 называет сбой", CRASHED, || dialog(&e));
    fell(jobs, crashed);
    assert!(!w.get_refreshing(), "F5 снова работает");
    w.invoke_dialog_close();
    let was = e.count("/api/task/901?");
    w.invoke_refresh_all();
    until(jobs, "повтор прочитал карточку и сказал итог", || {
        e.count("/api/task/901?") > was && !w.get_refreshing() && w.get_dialog_open()
    });
    assert!(!dialog(&e).contains(CRASHED), "итог без сбоя: {}", dialog(&e));
}

// ---------- окно «База знаний» ----------

fn the_look_at_the_folder(jobs: &Jobs) {
    let e = start("wb-look", jobs, json!({}));
    put_ticket(&e.base, 1);
    open(&e);
    loaded(&e);
    assert_eq!(value(&e, 0), "1", "проверка сама: в базе одна заявка");
    look::key(e.app.centre.window(), Key::Escape, false);
    put_ticket(&e.base, 2);
    let crashed = crash(Job::CentreLook, At::Start);
    open(&e);
    until(jobs, "сбой взгляда или новые числа", || crashed.over() || value(&e, 0) == "2");
    fell(jobs, crashed);
    assert_eq!(value(&e, 0), "1", "числа — какими были");
    look::key(e.app.centre.window(), Key::Escape, false);
    open(&e);
    until(jobs, "открыли снова — прочитано", || value(&e, 0) == "2");
}

fn pushing(jobs: &Jobs) {
    let e = start("wb-push", jobs, json!({}));
    let rig = Rig::new(&e);
    rig.change("два");
    open(&e);
    loaded(&e);
    until(jobs, "можно отправлять", || e.app.centre.get_can_push());
    let crashed = crash(Job::Push, At::Start);
    e.app.centre.invoke_push();
    says(jobs, "журнал называет сбой отправки", &format!("отправка: {CRASHED}"), || said(&e).join("\n"));
    fell(jobs, crashed);
    assert!(!e.app.centre.get_busy(), "«занято» снято");
    assert_eq!(rig.remote_seed(), "одна", "ничего не ушло");
    until(jobs, "кнопка снова работает", || e.app.centre.get_can_push());
    e.app.centre.invoke_push();
    until(jobs, "повтор отправил", || !e.app.centre.get_busy() && rig.remote_seed() == "два");
}

// ---------- настройки ----------

fn the_connection_check(jobs: &Jobs) {
    let e = start("wb-conn", jobs, json!({}));
    e.app.window.invoke_open_settings();
    let s = &e.app.settings;
    let result = || s.get_check_result().to_string();
    let crashed = crash(Job::CheckConnection, At::Start);
    s.invoke_check_connection();
    says(jobs, "строка проверки подключения", CRASHED, result);
    fell(jobs, crashed);
    assert!(result().starts_with("Не удалось: ") && !s.get_checking(), "кнопка снова работает: {}", result());
    s.invoke_check_connection();
    says(jobs, "повтор проверил", "Подключение есть", result);
}

fn marking_settings(marks: &Marks) -> serde_json::Value {
    json!({"KnowledgeOpenTickets": false, "MarkingUrl": marks.url, "MarkingLogin": LOGIN, "MarkingPasswordProtected": locked(PASSWORD)})
}

fn the_marking_check(jobs: &Jobs) {
    let marks = Marks::new();
    let e = start("wb-mcheck", jobs, marking_settings(&marks));
    e.app.use_marking(maker);
    e.app.window.invoke_open_settings();
    let s = &e.app.settings;
    let result = || s.get_marking_check_result().to_string();
    let crashed = crash(Job::CheckMarking, At::Start);
    s.invoke_check_marking();
    says(jobs, "строка проверки маркировки", &format!("Не удалось: {CRASHED}"), result);
    fell(jobs, crashed);
    assert!(!s.get_marking_checking(), "кнопка снова работает");
    assert_eq!(marks.requests().len(), 0, "сама программа запрос не повторяет");
    s.invoke_check_marking();
    says(jobs, "повтор проверил", "Адрес и пароль верны", result);
    assert_eq!(marks.requests().len(), 1, "один запрос на одно нажатие");
}

fn marking(jobs: &Jobs) {
    let marks = Marks::new();
    let mut with_number = card(901, "InProgress");
    with_number["Description"] = format!("Не приходит {ORDER}").into();
    let e = boot("wb-marking", jobs, Setup { cards: vec![with_number], settings: marking_settings(&marks), owner: true });
    e.app.use_panel_pause(Duration::from_secs(1_000_000));
    retire_earlier(&e.app.window);
    e.app.use_marking(maker);
    let w = &e.app.window;
    w.invoke_select(card_key(901).into());
    let answer = || w.get_marking_rows().row_data(0).map(|r| r.answer.to_string()).unwrap_or_default();
    until(jobs, "номер в разделе", || w.get_marking_rows().row_count() == 1);
    let crashed = crash(Job::Marking, At::Start);
    w.invoke_ask_marking(ORDER.into());
    says(jobs, "под номером — что не удалось", &format!("Не удалось: {CRASHED}"), answer);
    fell(jobs, crashed);
    // раздел держит кнопки ещё миг после ответа
    ticketboard::clock::advance(Duration::from_secs(2));
    until(jobs, "кнопки свободны", || !w.get_marking_busy());
    assert_eq!(marks.requests().len(), 0, "вопрос не повторяется сам");
    w.invoke_ask_marking(ORDER.into());
    until(jobs, "повтор спросил и получил ответ", || {
        marks.requests().len() == 1 && !answer().is_empty() && !answer().contains(CRASHED)
    });
}

// ---------- название и версия ----------

fn the_title_of_a_captured_ticket(jobs: &Jobs) {
    let e = start("wb-title", jobs, json!({}));
    e.world.cards.lock().unwrap().push(row(7010));
    let c = &e.app.capture;
    let preview = || c.get_preview().to_string();
    e.app.show_capture();
    let crashed = crash(Job::Title, At::Start);
    c.invoke_edited("7010".into());
    until(jobs, "сбой или название", || crashed.over() || preview().contains("Заявка 7010"));
    fell(jobs, crashed);
    let shown = preview();
    assert!(shown != ticketboard::capture::LOOKING && !shown.contains("Заявка 7010"), "не «ищу…» и названия нет: «{shown}»");
    assert!(shown.is_empty() || shown.contains(CRASHED), "молчит, как при неудачном запросе: «{shown}»");
    e.app.show_capture();
    c.invoke_edited("7010".into());
    says(jobs, "повтор: название", "Заявка 7010", preview);
}

fn the_update_check(jobs: &Jobs) {
    let (url, seen) = serve_paths(|_| {
        Reply::json(r#"{"tag_name":"v999.0.0","html_url":"https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v999.0.0"}"#)
    });
    let e = start("wb-update", jobs, json!({}));
    e.app.use_update_api(url.trim_end_matches('/'));
    let w = &e.app.window;
    let crashed = crash(Job::Update, At::Start);
    e.app.ask_updates_at(now());
    until(jobs, "сбой или полоса о версии", || crashed.over() || !w.get_update_version().is_empty());
    fell(jobs, crashed);
    assert!(w.get_update_version().is_empty() && !w.get_dialog_open(), "ничего не сказано");
    assert!(seen.lock().unwrap().is_empty(), "запрос не повторяется тут же");
    e.app.ask_updates_at(now() + chrono::Duration::days(2));
    assert!(settles(jobs, || w.get_update_version() == "999.0.0"), "через день спросили снова — как после неудачного запроса");
    turn(jobs);
}

/// Ответ GitHub, в котором есть и файл выпуска — слово «bye».
fn with_a_file() -> Reply {
    let site = "https://github.com/Ignatii1/TechSupportTicketManager/releases";
    let sum = "b49f425a7e1f9cff3856329ada223f2f9d368f15a00cf48df16ca95986137fe8";
    Reply::json(&format!(
        r#"{{"tag_name":"v999.0.0","html_url":"{site}/tag/v999.0.0","assets":[{{"name":"TicketBoard.exe","size":3,"digest":"sha256:{sum}","browser_download_url":"{site}/download/v999.0.0/TicketBoard.exe"}}]}}"#
    ))
}

fn installing(jobs: &Jobs) {
    let (url, _seen) =
        serve_paths(|path| if path.contains("/download/") { Reply::new(200, "application/octet-stream", "bye") } else { with_a_file() });
    let url = url.trim_end_matches('/');
    let e = start("wb-install", jobs, json!({}));
    let exe = e.dir.join("TicketBoard.exe");
    std::fs::write(&exe, "прежняя").unwrap();
    e.app.use_update_api(url);
    e.app.use_update_site(url, &exe);
    let w = &e.app.window;
    e.app.ask_updates_at(now());
    until(jobs, "полоса о версии", || w.get_update_action() == "Обновить");
    let crashed = crash(Job::Install, At::Start);
    w.invoke_update_go();
    until(jobs, "сбой или итог", || crashed.over() || !w.get_update_loading());
    fell(jobs, crashed);
    assert!(w.get_update_words().contains(CRASHED) && w.get_update_action() == "Обновить", "{}", w.get_update_words());
    assert_eq!(std::fs::read(&exe).unwrap(), "прежняя".as_bytes());
    w.invoke_update_go();
    until(jobs, "со второго раза встала", || w.get_update_ready());
    assert_eq!(std::fs::read(&exe).unwrap(), b"bye");
}

// ---------- упало после ответа: сказанное и сделанное остаются, второго ответа нет ----------

fn import_answered(jobs: &Jobs) {
    let e = start("ze-import", jobs, json!({}));
    e.world.rows.lock().unwrap().push(row(910));
    let w = &e.app.window;
    let c = crash(Job::Import, At::End);
    w.invoke_import_mine();
    fell(jobs, c);
    until(jobs, "добавлена", || titles(&e).contains(&"Заявка 910".to_string()) && !w.get_importing());
    assert!(dialog(&e).contains("Добавлено") && !dialog(&e).contains(CRASHED), "{}", dialog(&e));
    w.invoke_dialog_close();
    assert!(!w.get_dialog_open(), "второго окна нет: {}", dialog(&e));
}

fn refresh_answered(jobs: &Jobs) {
    let e = start("ze-f5", jobs, json!({}));
    let w = &e.app.window;
    let c = crash(Job::Refresh, At::End);
    w.invoke_refresh_all();
    fell(jobs, c);
    until(jobs, "итог", || !w.get_refreshing() && w.get_dialog_open());
    assert!(!dialog(&e).contains(CRASHED), "{}", dialog(&e));
    w.invoke_dialog_close();
    assert!(!w.get_dialog_open(), "второго окна нет: {}", dialog(&e));
}

fn auto_sync_answered(jobs: &Jobs) {
    let e = start("ze-sync", jobs, json!({}));
    let w = &e.app.window;
    let c = crash(Job::AutoSync, At::End);
    assert!(e.app.auto_sync_now());
    fell(jobs, c);
    until(jobs, "кончен", || !e.app.auto_sync_running());
    assert!(w.get_sync_state().starts_with("обновлено"), "{}", w.get_sync_state());
}

fn the_look_answered(jobs: &Jobs) {
    let e = start("ze-look", jobs, json!({}));
    put_ticket(&e.base, 1);
    let c = crash(Job::CentreLook, At::End);
    open(&e);
    fell(jobs, c);
    loaded(&e);
    assert_eq!(value(&e, 0), "1");
}

fn the_push_answered(jobs: &Jobs) {
    let e = start("ze-push", jobs, json!({}));
    let rig = Rig::new(&e);
    rig.change("два");
    open(&e);
    loaded(&e);
    until(jobs, "можно", || e.app.centre.get_can_push());
    let c = crash(Job::Push, At::End);
    e.app.centre.invoke_push();
    fell(jobs, c);
    until(jobs, "отправлено", || !e.app.centre.get_busy() && rig.remote_seed() == "два");
    let all = said(&e).join("\n");
    assert!(!all.contains(CRASHED) && all.contains("Отправлено в GitHub"), "{all}");
}

fn the_connection_checked(jobs: &Jobs) {
    let e = start("ze-conn", jobs, json!({}));
    e.app.window.invoke_open_settings();
    let s = &e.app.settings;
    let c = crash(Job::CheckConnection, At::End);
    s.invoke_check_connection();
    fell(jobs, c);
    assert_eq!(s.get_check_result(), "Подключение есть");
}

fn the_marking_checked(jobs: &Jobs) {
    let marks = Marks::new();
    let e = start("ze-mcheck", jobs, marking_settings(&marks));
    e.app.use_marking(maker);
    e.app.window.invoke_open_settings();
    let s = &e.app.settings;
    let c = crash(Job::CheckMarking, At::End);
    s.invoke_check_marking();
    fell(jobs, c);
    assert!(s.get_marking_check_result().contains("Адрес и пароль верны"), "{}", s.get_marking_check_result());
}

fn the_marking_answered(jobs: &Jobs) {
    let marks = Marks::new();
    let mut with_number = card(901, "InProgress");
    with_number["Description"] = format!("Не приходит {ORDER}").into();
    let e = boot("ze-marking", jobs, Setup { cards: vec![with_number], settings: marking_settings(&marks), owner: true });
    e.app.use_panel_pause(Duration::from_secs(1_000_000));
    retire_earlier(&e.app.window);
    e.app.use_marking(maker);
    let w = &e.app.window;
    w.invoke_select(card_key(901).into());
    until(jobs, "номер", || w.get_marking_rows().row_count() == 1);
    let c = crash(Job::Marking, At::End);
    w.invoke_ask_marking(ORDER.into());
    fell(jobs, c);
    let a = w.get_marking_rows().row_data(0).unwrap().answer.to_string();
    assert!(!a.is_empty() && !a.contains(CRASHED), "{a}");
}

fn the_title_read(jobs: &Jobs) {
    let e = start("ze-title", jobs, json!({}));
    e.world.cards.lock().unwrap().push(row(7010));
    let c = &e.app.capture;
    e.app.show_capture();
    let cr = crash(Job::Title, At::End);
    c.invoke_edited("7010".into());
    fell(jobs, cr);
    assert!(c.get_preview().contains("Заявка 7010"), "{}", c.get_preview());
}

fn the_version_asked(jobs: &Jobs) {
    let (url, _seen) = serve_paths(|_| {
        Reply::json(r#"{"tag_name":"v999.0.0","html_url":"https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v999.0.0"}"#)
    });
    let e = start("ze-update", jobs, json!({}));
    e.app.use_update_api(url.trim_end_matches('/'));
    let c = crash(Job::Update, At::End);
    e.app.ask_updates_at(now());
    fell(jobs, c);
    assert_eq!(e.app.window.get_update_version(), "999.0.0");
    let log = std::fs::read_to_string(e.dir.join("errors.log")).unwrap_or_default();
    assert!(!log.contains("Не спросить"), "{log}");
}

fn the_export_said(jobs: &Jobs) {
    let e = start("ze-export", jobs, closed());
    e.world.rows.lock().unwrap().push(closed_row(701));
    let c = crash(Job::AutoExport, At::End);
    assert!(e.app.auto_export_now());
    fell(jobs, c);
    until(jobs, "кончен", || !e.app.auto_export_running());
    turn(jobs);
    open(&e);
    let all = format!("{}\n{}", e.app.tray_tip(), said(&e).join("\n"));
    assert!(!all.contains(CRASHED), "{all}");
}

fn after_the_answer() -> Vec<Scenario> {
    vec![
        ("после ответа: импорт", import_answered),
        ("после ответа: F5", refresh_answered),
        ("после ответа: автообновление", auto_sync_answered),
        ("после ответа: взгляд на папку базы", the_look_answered),
        ("после ответа: отправка в GitHub", the_push_answered),
        ("после ответа: «Проверить подключение»", the_connection_checked),
        ("после ответа: «Проверить» маркировку", the_marking_checked),
        ("после ответа: «Спросить» о маркировке", the_marking_answered),
        ("после ответа: название заявки", the_title_read),
        ("после ответа: новая версия", the_version_asked),
        ("после ответа: автовыгрузка", the_export_said),
    ]
}

fn of(job: Job) -> Vec<Scenario> {
    match job {
        Job::AutoExport => vec![
            ("автовыгрузка: упала — сказано, следующий заход идёт", auto_export),
            ("автовыгрузка: упала после захода", a_crash_after_the_auto_export_leaves_it_working),
        ],
        Job::AutoSync => vec![
            ("автообновление: следующий заход идёт", auto_sync),
            ("автообновление: выгрузка следом всё равно идёт", the_export_after_a_crashed_pass),
        ],
        Job::Import => vec![("импорт моих", import)],
        Job::Refresh => vec![("F5", refresh)],
        Job::CentreLook => vec![("«База знаний»: взгляд на папку", the_look_at_the_folder)],
        Job::Push => vec![("«Отправить в GitHub»", pushing)],
        Job::CheckConnection => vec![("настройки: подключение", the_connection_check)],
        Job::CheckMarking => vec![("настройки: маркировка", the_marking_check)],
        Job::Marking => vec![("маркировка: «Спросить»", marking)],
        Job::Title => vec![("быстрое добавление: название", the_title_of_a_captured_ticket)],
        Job::Update => vec![("новая версия", the_update_check)],
        Job::Install => vec![("«Обновить»", installing)],
        _ => Vec::new(),
    }
}

#[test]
fn work_board() {
    run(&[scenarios(Suite::Board, of), only(after_the_answer())].concat());
}
