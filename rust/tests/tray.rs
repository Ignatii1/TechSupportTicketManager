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
        autostart::value(Path::new(r"C:\Program Files\Заявки\ticketboard-rs.exe")),
        r#""C:\Program Files\Заявки\ticketboard-rs.exe" --minimized"#
    );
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
    let menu = tray::menu("Ctrl+Alt+Space", false, false, false);
    assert_eq!(
        texts(&menu),
        [
            "Открыть",
            "Быстрое добавление\tCtrl+Alt+Space",
            "Импорт моих заявок",
            "Обновить статусы\tF5",
            "Поиск заявок и выгрузка…",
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
    let menu = tray::menu("Ctrl+Alt+Space", false, false, false);
    let actions: Vec<_> = menu.iter().map(|i| i.action).collect();
    assert_eq!(
        actions,
        [
            Some(TrayAction::Open),
            Some(TrayAction::Capture),
            Some(TrayAction::Import),
            Some(TrayAction::Refresh),
            Some(TrayAction::Search),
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
    let menu = tray::menu("Ctrl+Alt+Space", false, false, false);
    assert_eq!(menu.len(), 11, "в меню 11 строк");
    assert!(rows(&menu).iter().all(|r| r.1), "ничего не идёт — все пункты доступны: {:?}", rows(&menu));
}

#[test]
fn import_is_grey_only_while_importing() {
    let menu = tray::menu("Ctrl+Alt+Space", true, false, false);
    let grey: Vec<_> = rows(&menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert_eq!(grey, ["Импорт моих заявок"], "серый — только свой пункт");
}

#[test]
fn refresh_is_grey_only_while_refreshing() {
    let menu = tray::menu("Ctrl+Alt+Space", false, true, false);
    let grey: Vec<_> = rows(&menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert_eq!(grey, ["Обновить статусы\tF5"], "серый — только свой пункт");
}

#[test]
fn both_are_grey_when_both_are_running() {
    let menu = tray::menu("Ctrl+Alt+Space", true, true, false);
    let grey: Vec<_> = rows(&menu).into_iter().filter(|r| !r.1).map(|r| r.0).collect();
    assert_eq!(grey, ["Импорт моих заявок", "Обновить статусы\tF5"]);
}

#[test]
fn the_capture_label_carries_the_hotkey_as_typed() {
    let menu = tray::menu("Win+Shift+D1", false, false, false);
    assert_eq!(item(&menu, 1).text, "Быстрое добавление\tWin+Shift+D1");
}

#[test]
fn only_the_autostart_item_has_a_check_mark_and_it_follows_the_registry() {
    let off = tray::menu("Ctrl+Alt+Space", false, false, false);
    let on = tray::menu("Ctrl+Alt+Space", false, false, true);
    let marks = |m: &[TrayItem]| m.iter().map(|i| i.checked).collect::<Vec<_>>();
    let mut want = vec![None; 11];
    want[6] = Some(false);
    assert_eq!(marks(&off), want, "выключен — пункт с пустой галочкой, у остальных галочки нет");
    want[6] = Some(true);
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
    assert_eq!(menu.len(), 11, "в меню 11 строк (с двумя разделителями): {menu:?}");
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
    assert_eq!(item(&app.tray_menu(true), 6).checked, Some(true));
    assert_eq!(item(&app.tray_menu(false), 6).checked, Some(false));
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
    for line in tray.lines().map(str::trim) {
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
    let model = menu("Ctrl+Alt+Space", false, false, false);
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
    let want_greyable: Vec<bool> = model.iter().zip(menu("x", true, true, false)).map(|(a, b)| a.enabled != b.enabled).collect();
    assert_eq!(greyable, want_greyable, "серыми разметка делает те же пункты, что модель");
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
