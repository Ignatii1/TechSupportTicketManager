//! Автозапуск, запуск в трее, меню трея и уведомления у значка — как у TicketBoard.exe (карточка А2-4; `App.xaml.cs` ~110-160,
//! 308-320, 335-345, 440-448; `Services/AutostartService.cs`). Чистые части проверяются без Windows: текст значения «Run»,
//! правило `--minimized`, модель меню (тексты, порядок, серые пункты, подпись клавиши после настроек) и тексты уведомлений.
//! Запись в реестр, всплывающее сообщение и сам значок на Linux не проверить — их проверяет пользователь на Windows.
//!
//! Платформа Slint ставится один раз на процесс: окно — в одной проверке, её разделы идут под `catch_unwind`.

mod common;

use common::window::Jobs;
use common::{Reply, route_parallel};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::autostart;
use ticketboard::board::Columns;
use ticketboard::intraservice::Client;
use ticketboard::settings::read_settings;
use ticketboard::startup::minimized;
use ticketboard::tray::{self, TrayAction, TrayItem};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

// ---------- автозапуск и `--minimized` ----------

#[test]
fn the_run_value_is_the_quoted_path_and_minimized() {
    assert_eq!(
        autostart::value(Path::new(r"C:\Tools\TicketBoard\TicketBoard.exe")),
        r#""C:\Tools\TicketBoard\TicketBoard.exe" --minimized"#
    );
}

#[test]
fn the_run_value_quotes_a_path_with_spaces_and_keeps_it_as_is() {
    assert_eq!(
        autostart::value(Path::new(r"C:\Program Files\Заявки\TicketBoard.exe")),
        r#""C:\Program Files\Заявки\TicketBoard.exe" --minimized"#
    );
}

#[test]
fn autostart_is_repointed_to_this_exe_only_from_another_exe_of_the_same_folder() {
    // 1.0 кладётся рядом с прежним exe (та же папка — та же доска): запись, оставленная пре-релизом или C#-версией под
    // другим именем, переходит на этот exe; копия в другой папке (попробовать из «Загрузок») чужую запись не трогает
    let this = r"C:\Tools\TicketBoard\TicketBoard.exe";
    assert!(autostart::repoint(r#""C:\Tools\TicketBoard\ticketboard-rs.exe" --minimized"#, this), "пре-релиз рядом");
    assert!(autostart::repoint(r#""C:\Tools\TicketBoard\TicketBoard-cs.exe" --minimized"#, this), "C# под новым именем");
    assert!(!autostart::repoint(r#""C:\Tools\TicketBoard\TicketBoard.exe" --minimized"#, this), "уже этот exe");
    assert!(!autostart::repoint(r#""c:\tools\ticketboard\TICKETBOARD.EXE" --minimized"#, this), "регистр в путях Windows не важен");
    assert!(!autostart::repoint(r#""C:\Users\me\Downloads\TicketBoard.exe" --minimized"#, this), "другая папка — не трогать");
    assert!(
        !autostart::repoint(r#""C:\Tools\TicketBoard\TicketBoard.exe" --minimized"#, r"C:\Users\me\Downloads\TicketBoard.exe"),
        "запуск из другой папки не уводит запись"
    );
    assert!(!autostart::repoint("", this), "пустая запись");
}

#[test]
fn the_autostart_entry_is_named_like_csharps() {
    // одно приложение за раз: запись C# переносится на этот exe, а не живёт рядом с ней
    assert_eq!(autostart::RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    assert_eq!(autostart::VALUE_NAME, "TicketBoard");
}

#[test]
fn minimized_is_the_exact_argument_anywhere_in_the_list() {
    assert!(minimized(&args(&["--minimized"])), "один аргумент");
    assert!(minimized(&args(&["x", "--minimized"])), "не первый");
    assert!(minimized(&args(&["--minimized", "x", "y"])), "первый из многих");
    assert!(minimized(&args(&["a", "--minimized", "b"])), "посередине");
}

#[test]
fn minimized_is_not_a_prefix_a_case_variant_or_a_part() {
    assert!(!minimized(&args(&[])), "аргументов нет — окно");
    assert!(!minimized(&args(&["--Minimized"])), "регистр важен");
    assert!(!minimized(&args(&["--MINIMIZED"])), "регистр важен");
    assert!(!minimized(&args(&["-minimized"])), "один дефис");
    assert!(!minimized(&args(&["--minimized "])), "с пробелом на конце");
    assert!(!minimized(&args(&["--minimized=1"])), "с добавкой");
    assert!(!minimized(&args(&["minimized"])), "без дефисов");
    assert!(!minimized(&args(&["--minimize"])), "обрезок");
    assert!(!minimized(&args(&["a --minimized"])), "часть одного аргумента");
}

// ---------- меню трея ----------

fn rows(menu: &[TrayItem]) -> Vec<(String, bool)> {
    menu.iter().map(|i| (if i.action.is_none() { "---".to_string() } else { i.text.clone() }, i.enabled)).collect()
}

fn texts(menu: &[TrayItem]) -> Vec<String> {
    rows(menu).into_iter().map(|r| r.0).collect()
}

#[test]
fn the_tray_menu_has_csharps_items_in_csharps_order() {
    let menu = tray::menu("Ctrl+Alt+Space", true, false, false, false);
    assert_eq!(
        texts(&menu),
        [
            "Открыть",
            "Быстрое добавление\tCtrl+Alt+Space",
            "Импорт моих заявок",
            "Обновить статусы\tF5",
            "Поиск заявок и выгрузка…",
            "База знаний…",
            "---",
            "Запускать вместе с Windows",
            "Открыть папку с данными",
            "Настройки…",
            "---",
            "Выход",
        ]
    );
}

#[test]
fn the_tray_items_do_what_their_texts_say() {
    let menu = tray::menu("Ctrl+Alt+Space", true, false, false, false);
    let actions: Vec<_> = menu.iter().map(|i| i.action).collect();
    assert_eq!(
        actions,
        [
            Some(TrayAction::Open),
            Some(TrayAction::Capture),
            Some(TrayAction::Import),
            Some(TrayAction::Refresh),
            Some(TrayAction::Search),
            Some(TrayAction::Centre),
            None,
            Some(TrayAction::Autostart),
            Some(TrayAction::DataFolder),
            Some(TrayAction::Settings),
            None,
            Some(TrayAction::Quit),
        ]
    );
}

#[test]
fn everything_is_enabled_when_nothing_is_running() {
    let menu = tray::menu("Ctrl+Alt+Space", true, false, false, false);
    assert_eq!(menu.len(), 12, "в меню 12 строк");
    assert!(rows(&menu).iter().all(|r| r.1), "ничего не идёт — все пункты доступны: {:?}", rows(&menu));
}

#[test]
fn import_is_grey_only_while_importing() {
    let menu = tray::menu("Ctrl+Alt+Space", true, true, false, false);
    let grey: Vec<_> = rows(&menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert_eq!(grey, ["Импорт моих заявок"], "серый — только свой пункт");
}

#[test]
fn refresh_is_grey_only_while_refreshing() {
    let menu = tray::menu("Ctrl+Alt+Space", true, false, true, false);
    let grey: Vec<_> = rows(&menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert_eq!(grey, ["Обновить статусы\tF5"], "серый — только свой пункт");
}

#[test]
fn both_are_grey_when_both_are_running() {
    let menu = tray::menu("Ctrl+Alt+Space", true, true, true, false);
    let grey: Vec<_> = rows(&menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert_eq!(grey, ["Импорт моих заявок", "Обновить статусы\tF5"]);
}

#[test]
fn the_capture_label_carries_the_hotkey_as_typed() {
    let menu = tray::menu("Win+Shift+D1", true, false, false, false);
    assert_eq!(item(&menu, 1).text, "Быстрое добавление\tWin+Shift+D1");
}

#[test]
fn only_the_autostart_item_has_a_check_mark_and_it_follows_the_registry() {
    let off = tray::menu("Ctrl+Alt+Space", true, false, false, false);
    let on = tray::menu("Ctrl+Alt+Space", true, false, false, true);
    let marks = |m: &[TrayItem]| m.iter().map(|i| i.checked).collect::<Vec<_>>();
    let mut want = vec![None; 12];
    want[7] = Some(false);
    assert_eq!(marks(&off), want, "выключен — пункт с пустой галочкой, у остальных галочки нет");
    want[7] = Some(true);
    assert_eq!(marks(&on), want, "включён — галочка стоит");
}

// ---------- уведомления ----------

#[test]
fn a_settings_problem_is_a_notification_with_the_problem_as_text() {
    let text = "settings.json испорчен — настройки сброшены, старый файл: settings.json.corrupt-20261206-101500. Unexpected end";
    assert_eq!(tray::settings_problem_note(text), Some(("Настройки не прочитаны".to_string(), text.to_string())));
}

#[test]
fn no_settings_problem_is_no_notification() {
    assert_eq!(tray::settings_problem_note(""), None);
}

#[test]
fn a_hotkey_failure_is_two_lines_error_then_advice() {
    assert_eq!(
        tray::hotkey_failure_note("Ctrl+Alt+Space уже занят другой программой"),
        ("Хоткей не работает".to_string(), "Ctrl+Alt+Space уже занят другой программой\nПоменяй хоткей в настройках".to_string())
    );
}

#[test]
fn the_http_warning_needs_a_client_and_an_http_address() {
    let note = Some(("Интрасервис по http".to_string(), "Пароль передаётся открытым текстом. Лучше адрес https://".to_string()));
    assert_eq!(tray::http_note(true, "http://helpdesk.example/"), note, "клиент есть, адрес http");
    assert_eq!(tray::http_note(true, "  HTTP://helpdesk.example  "), note, "пробелы и регистр, как `IsHttp` у C#");
}

#[test]
fn no_http_warning_for_https_for_no_client_or_for_an_empty_address() {
    assert_eq!(tray::http_note(true, "https://helpdesk.example/"), None, "https");
    assert_eq!(tray::http_note(false, "http://helpdesk.example/"), None, "клиента нет (нет пароля)");
    assert_eq!(tray::http_note(true, ""), None, "адреса нет");
    assert_eq!(tray::http_note(true, "helpdesk.example"), None, "схемы нет");
    assert_eq!(tray::http_note(true, "ftp://http://x"), None, "http:// не в начале");
}

// ---------- меню от состояния приложения (окно без экрана) ----------

const USER: &str = r#"{"Id":40800,"Name":"Иванов Иван Иванович"}"#;
const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
const EMPTY_LIST: &str = r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#;

fn dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tb-tray-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Подпись или галочка пункта по номеру: меню короче — это провал проверки, а не паника индекса.
#[track_caller]
fn item(menu: &[TrayItem], n: usize) -> &TrayItem {
    assert_eq!(menu.len(), 12, "в меню 12 строк (с двумя разделителями): {menu:?}");
    &menu[n]
}

/// Сервер, который держит каждый ответ, пока `release` не поднят: идущий импорт или F5 виден в состоянии приложения.
fn held_server(release: Arc<AtomicBool>) -> String {
    let (url, _seen) = route_parallel(move |path| {
        let asked = Instant::now();
        while !release.load(SeqCst) && asked.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
        match path {
            "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
            "/api/taskstatus" => Reply::json(STATUSES),
            p if p.starts_with("/api/task/") => Reply::json(r#"{"Task":{"Id":101,"Name":"Заявка","StatusName":"Открыта"}}"#),
            _ => Reply::json(EMPTY_LIST),
        }
    });
    url
}

fn grey(menu: &[TrayItem]) -> Vec<String> {
    rows(menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect()
}

fn open(tag: &str, settings: &str, tickets: &str) -> (App, std::path::PathBuf) {
    let d = dir(tag);
    fs::write(d.join("settings.json"), settings).unwrap();
    fs::write(d.join("tickets.json"), tickets).unwrap();
    (App::open(&d, true).unwrap(), d)
}

fn the_menu_shows_the_hotkey_of_the_settings_and_follows_an_apply(_: &Jobs) {
    let (app, d) = open("hotkey", r#"{"Hotkey":"Ctrl+Alt+Q"}"#, "[]");
    assert_eq!(item(&app.tray_menu(false), 1).text, "Быстрое добавление\tCtrl+Alt+Q", "при запуске — клавиша из настроек");
    let mut s = read_settings(&d).0;
    s.hotkey = "Ctrl+Shift+F9".to_string();
    s.clone().save(&d).unwrap();
    app.apply_settings(s);
    assert_eq!(item(&app.tray_menu(false), 1).text, "Быстрое добавление\tCtrl+Shift+F9", "после «Настройки» — новая клавиша сразу");
}

fn an_import_in_progress_greys_only_the_import_item(jobs: &Jobs) {
    let release = Arc::new(AtomicBool::new(false));
    let url = held_server(release.clone());
    let (app, _d) = open("import", "{}", "[]");
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    assert!(grey(&app.tray_menu(false)).is_empty(), "до импорта все пункты доступны");
    app.window.invoke_import_mine();
    assert!(app.window.get_importing(), "импорт пошёл");
    assert_eq!(grey(&app.tray_menu(false)), ["Импорт моих заявок"], "во время импорта серый только он");
    release.store(true, SeqCst);
    common::window::wait_for(jobs, "конец импорта", Duration::from_secs(10), || !app.window.get_importing());
    assert!(grey(&app.tray_menu(false)).is_empty(), "импорт кончился — пункт снова доступен");
}

fn a_refresh_in_progress_greys_only_the_refresh_item(jobs: &Jobs) {
    let release = Arc::new(AtomicBool::new(false));
    let url = held_server(release.clone());
    let card = r#"[{"Id":"00000000-0000-4000-8000-000000000101","Title":"Заявка","Status":"Inbox","IntraserviceId":101}]"#;
    let (app, _d) = open("refresh", "{}", card);
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    app.window.invoke_refresh_all();
    assert!(app.window.get_refreshing(), "обновление пошло");
    assert_eq!(grey(&app.tray_menu(false)), ["Обновить статусы\tF5"], "во время F5 серый только он");
    release.store(true, SeqCst);
    common::window::wait_for(jobs, "конец обновления", Duration::from_secs(10), || !app.window.get_refreshing());
    assert!(grey(&app.tray_menu(false)).is_empty(), "обновление кончилось — пункт снова доступен");
}

fn the_menu_passes_the_autostart_mark_through(_: &Jobs) {
    let (app, _d) = open("mark", "{}", "[]");
    assert_eq!(item(&app.tray_menu(true), 7).checked, Some(true));
    assert_eq!(item(&app.tray_menu(false), 7).checked, Some(false));
}

fn a_broken_settings_file_gives_the_problem_text_for_the_notification(_: &Jobs) {
    let (app, _d) = open("problem", "{ not json", "[]");
    let got = app.settings_problem();
    assert!(got.contains("settings.json"), "проблема названа текстом `load_settings` («settings.json …»), а не пусто: «{got}»");
    let (ok, _d2) = open("fine", "{}", "[]");
    assert_eq!(ok.settings_problem(), "", "целый файл — проблемы нет, уведомления нет");
}

/// Тот же сервер без придержки: все ответы сразу; заявка 101 на сервере — «Закрыта» (F5 спросит «перенести закрытые?»).
fn quick_server() -> String {
    let (url, _seen) = route_parallel(move |path| match path {
        "/api/user?getcurrentuserinfo=true" => Reply::json(USER),
        "/api/taskstatus" => Reply::json(STATUSES),
        p if p.starts_with("/api/task/") => Reply::json(r#"{"Task":{"Id":101,"Name":"Заявка","StatusName":"Закрыта"}}"#),
        _ => Reply::json(EMPTY_LIST),
    });
    url
}

fn board_is_shown(app: &App) -> bool {
    use slint::ComponentHandle;
    app.window.window().is_visible()
}

fn a_tray_import_with_the_board_hidden_shows_the_board_and_its_report(jobs: &Jobs) {
    use slint::ComponentHandle;
    let (app, _d) = open("import-hidden", "{}", "[]");
    app.use_client(Some(Client::new(&quick_server(), "me", "p", Duration::from_secs(10))));
    app.window.show().unwrap();
    app.window.hide().unwrap();
    assert!(!board_is_shown(&app), "исходное состояние: доска скрыта (в трее)");
    app.window.invoke_import_mine(); // то, что зовёт пункт трея «Импорт…»
    common::window::wait_for(jobs, "конец импорта", Duration::from_secs(10), || !app.window.get_importing());
    assert!(app.window.get_dialog_open(), "итог импорта — окно поверх доски открыто");
    assert!(!app.window.get_dialog_text().is_empty(), "в окне итог импорта, а не пусто");
    assert!(board_is_shown(&app), "доска была скрыта — окно итога показывает доску, иначе итога никто не увидит (у C# своё окно)");
}

fn a_tray_refresh_with_the_board_hidden_shows_the_board_and_its_question(jobs: &Jobs) {
    use slint::ComponentHandle;
    let card = r#"[{"Id":"00000000-0000-4000-8000-000000000101","Title":"Заявка","Status":"Inbox","IntraserviceId":101}]"#;
    let (app, _d) = open("refresh-hidden", "{}", card);
    app.use_client(Some(Client::new(&quick_server(), "me", "p", Duration::from_secs(10))));
    app.window.show().unwrap();
    app.window.hide().unwrap();
    assert!(!board_is_shown(&app), "исходное состояние: доска скрыта (в трее)");
    app.window.invoke_refresh_all(); // то, что зовёт пункт трея «Обновить статусы»
    common::window::wait_for(jobs, "конец обновления", Duration::from_secs(10), || !app.window.get_refreshing());
    assert!(app.window.get_dialog_open(), "итог F5 — окно поверх доски открыто");
    assert_eq!(app.window.get_dialog_action().as_str(), "Перенести", "закрытая на сервере заявка — вопрос «перенести закрытые?»");
    assert!(board_is_shown(&app), "доска была скрыта — вопрос показывает доску, иначе он висит невидимым и держит очередь окон");
}

fn a_visible_board_stays_as_it_was_when_a_result_comes(jobs: &Jobs) {
    use slint::ComponentHandle;
    let (app, _d) = open("import-visible", "{}", "[]");
    app.use_client(Some(Client::new(&quick_server(), "me", "p", Duration::from_secs(10))));
    app.window.show().unwrap();
    assert!(board_is_shown(&app), "исходное состояние: доска на экране");
    app.window.invoke_import_mine();
    common::window::wait_for(jobs, "конец импорта", Duration::from_secs(10), || !app.window.get_importing());
    assert!(app.window.get_dialog_open(), "итог импорта показан");
    assert!(board_is_shown(&app), "доска на экране осталась на экране (показ не переключает её в скрытую)");
}

#[test]
fn the_tray_menu_follows_the_state_of_the_app() {
    let (_windows, jobs) = common::window::install();
    type Check = fn(&Jobs);
    let sections: &[(&str, Check)] = &[
        ("клавиша в подписи пункта", the_menu_shows_the_hotkey_of_the_settings_and_follows_an_apply),
        ("импорт идёт", an_import_in_progress_greys_only_the_import_item),
        ("F5 идёт", a_refresh_in_progress_greys_only_the_refresh_item),
        ("галочка автозапуска", the_menu_passes_the_autostart_mark_through),
        ("проблема настроек", a_broken_settings_file_gives_the_problem_text_for_the_notification),
        ("импорт из трея при скрытой доске", a_tray_import_with_the_board_hidden_shows_the_board_and_its_report),
        ("F5 из трея при скрытой доске", a_tray_refresh_with_the_board_hidden_shows_the_board_and_its_question),
        ("видимая доска остаётся видимой", a_visible_board_stays_as_it_was_when_a_result_comes),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}

/// Меню значка, как оно нарисовано в `ui/board.slint` (компонент `Tray`): по порядку — текст пункта (`None` — разделитель),
/// `checkable`, и привязан ли `enabled` к свойству. Читается из текста файла: значок на Linux не создать, а ручная правка
/// разметки не должна разойтись с моделью `tray::menu`, по которой её проверяют.
fn slint_tray_menu() -> Vec<(Option<String>, bool, bool)> {
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let tray = &source[source.find("export component Tray").expect("в board.slint есть Tray")..];
    // подпись быстрого добавления — свойство с умолчанием: в меню оно «подпись\tклавиша», подставляет main.rs
    let capture_default = tray
        .lines()
        .find_map(|l| l.trim().strip_prefix("in property <string> capture-title:"))
        .and_then(|v| v.trim().trim_end_matches(';').trim().strip_prefix('"')?.strip_suffix('"').map(str::to_string))
        .expect("у Tray есть capture-title с умолчанием");
    let text_of = |raw: &str| -> String {
        let quoted = raw.trim().trim_end_matches(';').trim();
        if quoted == "root.capture-title" {
            return capture_default.clone();
        }
        quoted.strip_prefix('"').and_then(|q| q.strip_suffix('"')).expect("заголовок — строка в кавычках").replace("\\u{9}", "\t")
    };
    let mut items: Vec<(Option<String>, bool, bool)> = Vec::new();
    for line in tray.lines().map(|l| l.trim().trim_start_matches("if !root.alone: ")) {
        if line.starts_with("MenuSeparator") {
            items.push((None, false, false));
        } else if line.starts_with("MenuItem") {
            items.push((Some(String::new()), false, false));
        } else if let (Some(raw), Some(last)) = (line.strip_prefix("title:"), items.last_mut())
            && last.0.as_deref() == Some("")
        {
            last.0 = Some(text_of(raw));
        } else if line.starts_with("checkable: true") {
            items.last_mut().unwrap().1 = true;
        } else if line.starts_with("enabled:") {
            items.last_mut().unwrap().2 = true;
        }
    }
    items
}

#[test]
fn the_tray_markup_lists_the_items_of_the_model_in_order() {
    use ticketboard::tray::menu;
    let model = menu("Ctrl+Alt+Space", true, false, false, false);
    let drawn = slint_tray_menu();
    // текст «Быстрое добавление» в модели — с клавишей через табуляцию; в разметке — его начало
    let model_texts: Vec<Option<String>> = model.iter().map(|i| i.action.map(|_| i.text.split('\t').next().unwrap().to_string())).collect();
    let drawn_texts: Vec<Option<String>> = drawn.iter().map(|d| d.0.as_ref().map(|t| t.split('\t').next().unwrap().to_string())).collect();
    assert_eq!(drawn_texts, model_texts, "пункты и разделители значка в board.slint — как в tray::menu, по порядку");
    // табуляция и клавиша в подписи «Обновить статусы»: целиком, а не до табуляции
    let full: Vec<String> = drawn.iter().filter_map(|d| d.0.clone()).filter(|t| t.contains('\t') && t.starts_with("Обновить")).collect();
    assert_eq!(full, vec!["Обновить статусы\tF5".to_string()], "клавиша F5 у «Обновить статусы»");
    // галочка — только у «Запускать вместе с Windows»; серыми бывают только импорт и «Обновить статусы»
    let checkable: Vec<bool> = drawn.iter().map(|d| d.1).collect();
    let want_checkable: Vec<bool> = model.iter().map(|i| i.checked.is_some()).collect();
    assert_eq!(checkable, want_checkable, "галочка — у пунктов, у которых её даёт модель");
    let greyable: Vec<bool> = drawn.iter().map(|d| d.2).collect();
    let want_greyable: Vec<bool> = model.iter().zip(menu("x", true, true, true, false)).map(|(a, b)| a.enabled != b.enabled).collect();
    assert_eq!(greyable, want_greyable, "серыми разметка делает те же пункты, что модель");
}

/// Интрасервис выключен (1.7.0): в разметке под условием — ровно те пункты, которых тогда нет в модели.
#[test]
fn the_tray_markup_hides_what_the_model_hides_without_intraservice() {
    let texts = |on: bool| -> Vec<String> { tray::menu("x", on, false, false, false).into_iter().map(|i| i.text).collect() };
    let left = texts(false);
    let gone: Vec<String> = texts(true).into_iter().filter(|t| !left.contains(t)).collect();
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let tray = &source[source.find("export component Tray").expect("в board.slint есть Tray")..];
    let hidden: Vec<String> = tray
        .split("if !root.alone: MenuItem {")
        .skip(1)
        .map(|body| body.split('"').nth(1).expect("title пункта").replace("\\u{9}", "\t"))
        .collect();
    assert_eq!(hidden, gone, "под условием — те же пункты, что убирает tray::menu");
}

/// Меню и разметка проверены порознь, а соединяет их main.rs, которого на Linux не запустить: строка на месте.
#[test]
fn the_tray_is_told_that_intraservice_is_off() {
    let main = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs")).unwrap();
    assert!(main.contains("t.set_alone(import.is_none());"), "значок трея узнаёт режим по пунктам модели");
}

#[test]
fn the_autostart_item_mark_is_bound_two_way_to_the_registry_property() {
    // Slint переключает `checked` пункта сам при щелчке; у односторонней привязки это её снимает — и запись реестра («галочка встаёт
    // по реестру», `set_autostart` в main.rs) пункта больше не достигает: при сбое записи галочка осталась бы новой. Двусторонняя
    // привязка к `in-out` свойству держит пункт и реестр вместе. Значок на Linux не создать — проверяется разметка.
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let tray = &source[source.find("export component Tray").expect("в board.slint есть Tray")..];
    let lines: Vec<&str> = tray.lines().map(str::trim).collect();
    let declared = lines.iter().find(|l| l.contains("property <bool> autostart")).expect("у Tray есть свойство autostart");
    assert!(declared.starts_with("in-out property"), "autostart — in-out (пункт пишет в него при щелчке): «{declared}»");
    let at = lines.iter().position(|l| l.starts_with("title: \"Запускать вместе с Windows\"")).expect("в Tray есть пункт автозапуска");
    let end = lines[at..].iter().position(|l| l.starts_with("MenuItem") || l.starts_with("MenuSeparator")).map_or(lines.len(), |n| at + n);
    let checked = lines[at..end].iter().find(|l| l.starts_with("checked")).expect("у пункта автозапуска есть checked");
    assert_eq!(*checked, "checked <=> root.autostart;", "галочка пункта привязана двусторонне к свойству");
}

#[test]
fn the_knowledge_base_item_follows_the_search_and_is_never_grey() {
    for (importing, refreshing) in [(false, false), (true, true)] {
        let menu = tray::menu("Ctrl+Alt+Space", true, importing, refreshing, false);
        let at = menu.iter().position(|i| i.action == Some(TrayAction::Search)).expect("пункт поиска есть");
        let next = &menu[at + 1];
        assert_eq!((next.action, next.text.as_str()), (Some(TrayAction::Centre), "База знаний…"), "сразу после поиска");
        assert!(next.enabled && next.checked.is_none(), "«База знаний…» доступна всегда: {next:?}");
    }
    // и в нарисованном меню значка
    let drawn: Vec<String> = slint_tray_menu().into_iter().filter_map(|d| d.0).collect();
    let at = drawn.iter().position(|t| t == "Поиск заявок и выгрузка…").expect("пункт поиска нарисован");
    assert_eq!(drawn.get(at + 1).map(String::as_str), Some("База знаний…"), "в board.slint — там же: {drawn:?}");
}

/// Каждый пункт зовёт своё: текст — из модели, а действие — в разметке, и перепутанное не видно ни по тексту, ни по порядку.
#[test]
fn every_tray_item_calls_its_own_callback() {
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let tray = &source[source.find("export component Tray").expect("в board.slint есть Tray")..];
    let mut calls: Vec<(String, String)> = Vec::new();
    for line in tray.lines().map(str::trim) {
        if let Some(title) = line.strip_prefix("title:") {
            calls.push((title.trim().trim_end_matches(';').trim_matches('"').to_string(), String::new()));
        } else if let (Some(call), Some(last)) = (line.strip_prefix("root.").and_then(|l| l.split('(').next()), calls.last_mut())
            && last.1.is_empty()
        {
            last.1 = call.to_string();
        }
    }
    let calls: Vec<(&str, &str)> = calls.iter().map(|(t, c)| (t.split("\\u").next().unwrap(), c.as_str())).collect();
    assert_eq!(
        calls,
        [
            ("Открыть", "open"),
            ("root.capture-title", "capture"),
            ("Импорт моих заявок", "import-mine"),
            ("Обновить статусы", "refresh-all"),
            ("Поиск заявок и выгрузка…", "open-search"),
            ("База знаний…", "open-centre"),
            ("Запускать вместе с Windows", "toggle-autostart"),
            ("Открыть папку с данными", "data-folder"),
            ("Настройки…", "open-settings"),
            ("Выход", "quit"),
        ]
    );
}

// ---------- подсказка значка (карточка В1-1; `App.xaml.cs` 206-209) ----------

fn badge(inbox: usize, overloaded: bool) -> tray::Badge {
    tray::Badge { inbox, overloaded }
}

fn units(s: &str) -> usize {
    s.encode_utf16().count()
}

#[test]
fn the_tip_says_how_many_are_in_the_inbox() {
    assert_eq!(tray::tip(badge(0, false), "", &Columns::default()), "Заявки — входящих нет", "пусто — «входящих нет»");
    assert_eq!(tray::tip(badge(1, false), "", &Columns::default()), "Заявки — входящих: 1");
    assert_eq!(tray::tip(badge(12, false), "", &Columns::default()), "Заявки — входящих: 12", "число не обрезается до «9+»");
}

#[test]
fn the_tip_adds_the_overload_line_under_the_count() {
    assert_eq!(tray::tip(badge(0, true), "", &Columns::default()), "Заявки — входящих нет\n«В работе» больше лимита");
    assert_eq!(tray::tip(badge(12, true), "", &Columns::default()), "Заявки — входящих: 12\n«В работе» больше лимита");
}

#[test]
fn the_tip_adds_the_export_line_last_and_only_when_there_is_one() {
    let line = "база знаний: 12:05, выгружено 3";
    assert_eq!(tray::tip(badge(1, false), line, &Columns::default()), format!("Заявки — входящих: 1\n{line}"));
    assert_eq!(
        tray::tip(badge(12, true), line, &Columns::default()),
        format!("Заявки — входящих: 12\n«В работе» больше лимита\n{line}"),
        "порядок: входящие, перегруз, выгрузка"
    );
    assert_eq!(tray::tip(badge(1, false), "", &Columns::default()), "Заявки — входящих: 1", "пустая строка выгрузки — без «\\n» на конце");
}

#[test]
fn the_tip_keeps_exactly_127_utf16_units() {
    let head = "Заявки — входящих нет";
    let export = "я".repeat(127 - units(head) - 1);
    let tip = tray::tip(badge(0, false), &export, &Columns::default());
    assert_eq!(units(&tip), 127, "собрано ровно 127 единиц");
    assert_eq!(tip, format!("{head}\n{export}"), "127 — не режется");
}

#[test]
fn the_tip_cuts_128_units_to_126_and_an_ellipsis() {
    let head = "Заявки — входящих нет";
    let export = "я".repeat(128 - units(head) - 1);
    let tip = tray::tip(badge(0, false), &export, &Columns::default());
    let kept = "я".repeat(126 - units(head) - 1);
    assert_eq!(tip, format!("{head}\n{kept}…"), "128 → первые 126 и «…»");
    assert_eq!(units(&tip), 127);
}

#[test]
fn the_tip_counts_utf16_units_not_characters() {
    // «𝟘» — две единицы UTF-16, один знак: считать знаками — не обрезать то, что Windows уже не покажет
    let head = "Заявки — входящих нет";
    let pairs = (126 - units(head) - 1) / 2;
    let export = format!("{}яя", "𝟘".repeat(pairs));
    assert_eq!(units(head) + 1 + 2 * pairs, 126, "условие проверки: разрез падает между знаками");
    assert_eq!(tray::tip(badge(0, false), &export, &Columns::default()), format!("{head}\n{}…", "𝟘".repeat(pairs)));
}

// ---------- рисунок значка ----------

type Rgba = [u8; 4];

const SIZES: [u32; 4] = [16, 20, 24, 32];
const ACCENT: [Rgba; 2] = [[0x00, 0x67, 0xc0, 255], [0x4c, 0xc2, 0xff, 255]]; // [светлое, тёмное] окно
const ON_ACCENT: [Rgba; 2] = [[255, 255, 255, 255], [0, 0, 0, 255]];
const CAUTION: [Rgba; 2] = [[0x9d, 0x5d, 0x00, 255], [0xfc, 0xe1, 0x00, 255]];

fn at(img: &[u8], px: u32, x: u32, y: u32) -> Rgba {
    let i = ((y * px + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2], img[i + 3]]
}

/// Цвет совпал, пиксель почти непрозрачный (край у сглаживания может быть чуть светлее — это не его проверка).
fn is(p: Rgba, c: Rgba) -> bool {
    p[..3] == c[..3] && p[3] >= 230
}

fn drawn(px: u32, taskbar_dark: bool, window_dark: bool, b: tray::Badge) -> Vec<u8> {
    let img = tray::icon(px, taskbar_dark, window_dark, b);
    assert_eq!(img.len(), (px * px * 4) as usize, "RGBA8, px*px*4 байт (px = {px})");
    img
}

/// Кадр .ico из C# (`TicketBoard/Assets/tray-*.ico`: PNG-кадры 16 и 32 px) — как у C#, до наложения бейджа и точки.
/// Читается из копий в `tests/parity/` (оракул, как .tsv): копия `rust/` у прогона мутантов не видит папку C#.
fn ico_frame(taskbar_dark: bool, size: u32) -> Vec<u8> {
    let name = if taskbar_dark { "tray-dark.ico" } else { "tray-light.ico" };
    let data = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/parity").join(name)).unwrap();
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    for n in 0..count {
        let e = &data[6 + 16 * n..22 + 16 * n];
        let (w, len, off) = (
            e[0] as u32,
            u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize,
            u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize,
        );
        if w == size {
            let png = image::load_from_memory_with_format(&data[off..off + len], image::ImageFormat::Png).unwrap();
            return png.to_rgba8().into_raw();
        }
    }
    panic!("в {name} нет кадра {size}");
}

/// Копии .ico в `tests/parity/` — те же байты, что у C#. Пропускается только там, где папки C# нет (копия `rust/` у прогона
/// мутантов); в репозитории она есть, и расхождение копий — провал.
#[test]
fn the_ico_copies_are_byte_identical_to_the_csharp_assets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let assets = root.join("../TicketBoard/Assets");
    if !assets.exists() {
        return;
    }
    for name in ["tray-dark.ico", "tray-light.ico"] {
        let (copy, original) = (fs::read(root.join("tests/parity").join(name)).unwrap(), fs::read(assets.join(name)).unwrap());
        assert!(copy == original, "копия tests/parity/{name} не совпала с TicketBoard/Assets/{name} — оракул разошёлся с C#");
    }
}

/// Невидимое не сравниваем: цвет прозрачного пикселя ничего не значит.
fn visible(img: &[u8]) -> Vec<u8> {
    img.chunks(4).flat_map(|p| if p[3] == 0 { [0, 0, 0, 0] } else { [p[0], p[1], p[2], p[3]] }).collect()
}

fn geometry(px: u32) -> (f64, u32) {
    let k = px as f64 / 16.0;
    (k, (12.0 * k).round() as u32)
}

/// Самый левый пиксель цвета `c` у бейджа (там глифу такого цвета взяться неоткуда).
fn badge_left(img: &[u8], px: u32, h: u32, c: Rgba) -> Option<u32> {
    (px - h..px).flat_map(|y| (0..px).map(move |x| (x, y))).filter(|&(x, y)| is(at(img, px, x, y), c)).map(|(x, _)| x).min()
}

#[test]
fn the_icon_is_px_by_px_rgba() {
    for px in SIZES {
        for b in [badge(0, false), badge(3, false), badge(12, true)] {
            drawn(px, true, false, b);
            drawn(px, false, true, b);
        }
    }
}

#[test]
fn with_nothing_to_show_the_icon_is_the_bare_glyph_of_the_csharp_ico() {
    for taskbar_dark in [true, false] {
        for px in [16, 32] {
            let want = visible(&ico_frame(taskbar_dark, px));
            for window_dark in [true, false] {
                let got = visible(&drawn(px, taskbar_dark, window_dark, badge(0, false)));
                let first = got.iter().zip(&want).position(|(a, b)| a != b);
                assert!(
                    got == want,
                    "px {px}, панель задач тёмная: {taskbar_dark}, окно тёмное: {window_dark} — кадр .ico как есть; первое расхождение в байте {first:?}"
                );
            }
        }
    }
}

#[test]
fn a_size_between_the_frames_still_draws_the_glyph() {
    for px in [20, 24] {
        for taskbar_dark in [true, false] {
            let img = drawn(px, taskbar_dark, false, badge(0, false));
            let opaque = img.chunks(4).filter(|p| p[3] > 200).count();
            assert!(opaque > 10, "px {px}: глиф масштабирован до размера значка, а не пусто (непрозрачных точек {opaque})");
        }
    }
}

#[test]
fn the_glyph_follows_the_taskbar_not_the_window() {
    let dark = drawn(16, true, false, badge(0, false));
    let light = drawn(16, false, false, badge(0, false));
    assert_ne!(visible(&dark), visible(&light), "белый глиф для тёмной панели задач и тёмный — для светлой");
    assert_eq!(visible(&drawn(16, true, true, badge(0, false))), visible(&dark), "тема окна глиф не меняет");
}

#[test]
fn nothing_to_show_means_no_accent_and_no_caution_pixel() {
    for px in SIZES {
        for (taskbar_dark, window_dark) in [(true, true), (true, false), (false, true), (false, false)] {
            let img = drawn(px, taskbar_dark, window_dark, badge(0, false));
            for y in 0..px {
                for x in 0..px {
                    let p = at(&img, px, x, y);
                    for c in ACCENT.iter().chain(CAUTION.iter()) {
                        assert!(
                            p[..3] != c[..3] || p[3] == 0,
                            "px {px}: пиксель ({x},{y}) цвета бейджа или точки, а показывать нечего: {p:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_badge_of_one_digit_is_a_circle_in_the_bottom_right_corner() {
    for px in SIZES {
        let (_, h) = geometry(px);
        let y = px - h / 2;
        for window_dark in [false, true] {
            let img = drawn(px, true, window_dark, badge(3, false));
            let w = window_dark as usize;
            for x in px - h..px {
                let p = at(&img, px, x, y);
                assert!(
                    is(p, ACCENT[w]) || is(p, ON_ACCENT[w]),
                    "px {px}, окно тёмное: {window_dark}: ({x},{y}) бейджа — цвет плашки или цифры, а не {p:?}"
                );
            }
            assert!(
                !is(at(&img, px, px - h - 1, y), ACCENT[w]),
                "px {px}: левее бейджа ({}, {y}) плашки нет — он не шире круга",
                px - h - 1
            );
            assert!(!is(at(&img, px, px - 1, 0), ACCENT[w]), "px {px}: плашка — внизу, а не в правом верхнем углу");
        }
    }
}

#[test]
fn every_digit_is_drawn_in_on_accent_and_each_looks_its_own() {
    for px in SIZES {
        let (_, h) = geometry(px);
        for window_dark in [false, true] {
            let w = window_dark as usize;
            let mut all = Vec::new();
            for n in 1..=9 {
                let img = drawn(px, true, window_dark, badge(n, false));
                // середина круга: квадрат со стороной h/3 вокруг центра целиком внутри плашки
                let (c, r) = (px - h / 2, h / 3);
                let ink = (c - r..c + r)
                    .flat_map(|y| (c - r..c + r).map(move |x| (x, y)))
                    .filter(|&(x, y)| is(at(&img, px, x, y), ON_ACCENT[w]))
                    .count();
                assert!(
                    ink >= 3,
                    "px {px}, цифра {n}, окно тёмное: {window_dark}: цифры цвета on-accent в середине бейджа нет ({ink} точек)"
                );
                assert!(!all.contains(&img), "px {px}: цифра {n} нарисована как одна из прежних");
                all.push(img);
            }
        }
    }
}

#[test]
fn above_nine_the_badge_says_9_plus_and_is_wider_but_within_the_icon() {
    for px in SIZES {
        let (_, h) = geometry(px);
        for window_dark in [false, true] {
            let w = window_dark as usize;
            let nine = drawn(px, true, window_dark, badge(9, false));
            let ten = drawn(px, true, window_dark, badge(10, false));
            assert_eq!(ten, drawn(px, true, window_dark, badge(12, false)), "px {px}: 10 и 12 — один и тот же «9+»");
            assert_eq!(ten, drawn(px, true, window_dark, badge(999, false)), "px {px}: 10 и 999 — один и тот же «9+»");
            assert_ne!(ten, nine, "px {px}: «9+» не то же, что «9»");
            let (l9, l10) = (badge_left(&nine, px, h, ACCENT[w]).unwrap(), badge_left(&ten, px, h, ACCENT[w]).expect("у «9+» есть плашка"));
            assert!(l10 < l9, "px {px}: плашка «9+» (с x = {l10}) шире плашки одной цифры (с x = {l9})");
            let y = px - h / 2;
            for x in l10..px {
                let p = at(&ten, px, x, y);
                assert!(is(p, ACCENT[w]) || is(p, ON_ACCENT[w]), "px {px}: ({x},{y}) внутри плашки «9+» — не её цвет: {p:?}");
            }
        }
    }
}

#[test]
fn the_badge_takes_the_accent_of_the_window_theme_not_of_the_taskbar() {
    for taskbar_dark in [true, false] {
        let (_, h) = geometry(16);
        let light = drawn(16, taskbar_dark, false, badge(3, false));
        let dark = drawn(16, taskbar_dark, true, badge(3, false));
        assert!(is(at(&light, 16, 16 - h, 10), ACCENT[0]), "окно светлое — #0067c0 (панель задач тёмная: {taskbar_dark})");
        assert!(is(at(&dark, 16, 16 - h, 10), ACCENT[1]), "окно тёмное — #4cc2ff (панель задач тёмная: {taskbar_dark})");
    }
}

#[test]
fn an_overload_dot_sits_in_the_top_right_corner_in_caution_fg() {
    for px in SIZES {
        let (k, _) = geometry(px);
        let (cx, cy) = (px as f64 - 3.5 * k, 3.5 * k);
        for window_dark in [false, true] {
            for count in [0, 3] {
                let img = drawn(px, true, window_dark, badge(count, true));
                let p = at(&img, px, cx as u32, cy as u32);
                assert!(
                    is(p, CAUTION[window_dark as usize]),
                    "px {px}, входящих {count}, окно тёмное: {window_dark}: в центре точки ({},{}) — caution-fg, а не {p:?}",
                    cx as u32,
                    cy as u32
                );
                let calm = drawn(px, true, window_dark, badge(count, false));
                assert!(!is(at(&calm, px, cx as u32, cy as u32), CAUTION[window_dark as usize]), "px {px}: без перегруза точки нет");
            }
        }
    }
}

#[test]
fn the_dot_has_a_transparent_ring_cut_out_of_the_glyph_and_the_badge() {
    for px in SIZES {
        let (k, _) = geometry(px);
        let (r, cx, cy) = (3.5 * k, px as f64 - 3.5 * k, 3.5 * k);
        // пиксели, чьи центры лежат в середине кольца шириной k вокруг точки
        let ring: Vec<(u32, u32)> = (0..px)
            .flat_map(|y| (0..px).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let d = ((x as f64 + 0.5 - cx).powi(2) + (y as f64 + 0.5 - cy).powi(2)).sqrt();
                d >= r + 0.3 * k && d <= r + 0.7 * k
            })
            .collect();
        for count in [0, 3] {
            let calm = drawn(px, true, false, badge(count, false));
            let over = drawn(px, true, false, badge(count, true));
            let covered: Vec<_> = ring.iter().filter(|&&(x, y)| at(&calm, px, x, y)[3] >= 200).collect();
            if count == 3 {
                assert!(!covered.is_empty(), "px {px}: условие проверки — без перегруза кольцо чем-то закрыто (глиф и бейдж)");
            }
            for &&(x, y) in &covered {
                let a = at(&over, px, x, y)[3];
                assert!(a <= 80, "px {px}, входящих {count}: ({x},{y}) в зазоре вокруг точки должен быть прозрачным, а альфа {a}");
            }
        }
    }
}

// ---------- кольцо вокруг точки перегруза и выбор кадра (карточка В1-4) ----------

/// Расстояние от центра пикселя до центра точки.
fn dot_distance(px: u32, x: u32, y: u32) -> f64 {
    let (k, _) = geometry(px);
    ((x as f64 + 0.5 - (px as f64 - 3.5 * k)).powi(2) + (y as f64 + 0.5 - 3.5 * k).powi(2)).sqrt()
}

/// У C# кольцо вокруг точки шириной ровно `k` (`dotR + k`, App.xaml.cs:226-232): за пределами r + k (и пикселя на сглаживание)
/// перегруз ничего не меняет — ни у глифа, ни у плашки, ни у цифры.
#[test]
fn outside_the_ring_the_overload_changes_nothing() {
    for px in SIZES {
        let (k, _) = geometry(px);
        let r = 3.5 * k;
        let calm = drawn(px, true, false, badge(7, false));
        let over = drawn(px, true, false, badge(7, true));
        for y in 0..px {
            for x in 0..px {
                if dot_distance(px, x, y) > r + k + 0.5 {
                    assert_eq!(
                        at(&calm, px, x, y),
                        at(&over, px, x, y),
                        "px {px}: ({x},{y}) дальше r + k + 0.5 от точки — перегруз его трогать не должен"
                    );
                }
            }
        }
    }
}

/// Кольцо k, а не k + 0.5: у «7» перегруз стирает цифру только там, куда кольцо достаёт — точки цифры, чей центр дальше
/// r + k + 0.5 от точки, остаются (сегодня кольцо шире на полпикселя и съедает «верх» семёрки: «7» читается как «/»).
#[test]
fn the_overload_ring_leaves_the_digit_pixels_outside_it() {
    for px in SIZES {
        let (k, _) = geometry(px);
        for window_dark in [false, true] {
            // глиф панели задач берём того же оттенка, что плашка, чтобы цвет цифры не совпал с цветом глифа
            let ink = ON_ACCENT[window_dark as usize];
            let calm = drawn(px, window_dark, window_dark, badge(7, false));
            let over = drawn(px, window_dark, window_dark, badge(7, true));
            let all: Vec<(u32, u32)> =
                (0..px).flat_map(|y| (0..px).map(move |x| (x, y))).filter(|&(x, y)| is(at(&calm, px, x, y), ink)).collect();
            assert!(!all.is_empty(), "px {px}: условие проверки — цифра нарисована");
            let outside: Vec<_> = all.iter().filter(|&&(x, y)| dot_distance(px, x, y) >= 3.5 * k + k + 0.5).collect();
            assert!(!outside.is_empty(), "px {px}: условие проверки — у цифры есть точки за кольцом");
            for &&(x, y) in &outside {
                assert!(
                    is(at(&over, px, x, y), ink),
                    "px {px}, окно тёмное: {window_dark}: точка цифры ({x},{y}) за кольцом шириной k стёрта перегрузом"
                );
            }
        }
    }
}

/// Кадр между 16 и 32 берётся 32-й (C#: наименьший кадр не меньше px): глиф на 20 и 24 px — это 32, сжатый билинейно по
/// премноженному цвету, а не 16, растянутый вверх. Эталон считается здесь же из байт .ico.
fn reference_glyph(px: u32, src_size: u32, src: &[u8]) -> Vec<f64> {
    let ratio = src_size as f64 / px as f64;
    let pre = |x: i64, y: i64| -> [f64; 4] {
        let (x, y) = (x.clamp(0, src_size as i64 - 1) as u32, y.clamp(0, src_size as i64 - 1) as u32);
        let p = at(src, src_size, x, y);
        let a = p[3] as f64 / 255.0;
        [p[0] as f64 * a, p[1] as f64 * a, p[2] as f64 * a, p[3] as f64]
    };
    let mut out = Vec::new();
    for y in 0..px {
        for x in 0..px {
            let (fx, fy) = ((x as f64 + 0.5) * ratio - 0.5, (y as f64 + 0.5) * ratio - 0.5);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (tx, ty) = (fx - x0, fy - y0);
            let mut sum = [0.0; 4];
            for (dx, dy, w) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
                let p = pre(x0 as i64 + dx, y0 as i64 + dy);
                for c in 0..4 {
                    sum[c] += p[c] * w;
                }
            }
            out.extend_from_slice(&sum);
        }
    }
    out
}

fn premultiplied_distance(img: &[u8], reference: &[f64]) -> f64 {
    let mut total = 0.0;
    for (n, p) in img.chunks(4).enumerate() {
        let a = p[3] as f64 / 255.0;
        let mine = [p[0] as f64 * a, p[1] as f64 * a, p[2] as f64 * a, p[3] as f64];
        for c in 0..4 {
            total += (mine[c] - reference[n * 4 + c]).abs();
        }
    }
    total / reference.len() as f64
}

#[test]
fn a_size_between_the_frames_takes_the_32_frame() {
    for px in [20, 24] {
        for taskbar_dark in [true, false] {
            let img = drawn(px, taskbar_dark, false, badge(0, false));
            let from_32 = premultiplied_distance(&img, &reference_glyph(px, 32, &ico_frame(taskbar_dark, 32)));
            let from_16 = premultiplied_distance(&img, &reference_glyph(px, 16, &ico_frame(taskbar_dark, 16)));
            assert!(
                from_32 < from_16 && from_32 < 2.0,
                "px {px}, панель задач тёмная: {taskbar_dark}: глиф должен идти от кадра 32 (среднее расхождение {from_32:.2}), а не от 16 ({from_16:.2})"
            );
        }
    }
}
