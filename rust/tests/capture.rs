//! Быстрое добавление — случаи `CardCheck` (разделы 1 и 2): что видно в окне, что спросить у сервера и какая карточка
//! получится.

mod common;

use chrono::{DateTime, FixedOffset};
use common::window::Jobs;
use slint::ComponentHandle;
use std::panic::{AssertUnwindSafe, catch_unwind};
use ticketboard::app::App;
use ticketboard::board::{Priority, Status};
use ticketboard::capture::*;
use ticketboard::link::{DEFAULT_ID_PATTERN, LinkParser};
use ticketboard::settings::Settings;

fn at(s: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(s).unwrap()
}

fn settings() -> Settings {
    Settings { base_url: "https://hd/".into(), ..Settings::default() }
}

#[test]
fn a_card_from_what_was_typed() {
    let p = LinkParser::new(DEFAULT_ID_PATTERN);
    let now = at("2026-10-10T12:00:00+03:00");
    let add = |input: &str, priority| add_from_capture(input, priority, &p, &settings(), now);
    let c1 = add("https://hd/Task/View/70112 — не печатает на 3 этаже", Priority::High);
    assert_eq!(
        (c1.intraservice_id, c1.title.as_str(), c1.url.as_str(), c1.priority, c1.status),
        (Some(70112), "не печатает на 3 этаже", "https://hd/Task/View/70112", Priority::High, Status::Inbox),
        "ссылка с текстом: номер и ссылка — из ссылки, название — из текста"
    );
    assert_eq!((c1.created_at, c1.status_changed_at), (now, now));
    let c2 = add("70114", Priority::Mid);
    assert_eq!((c2.intraservice_id, c2.title.as_str(), c2.url.as_str()), (Some(70114), "Заявка #70114", "https://hd/Task/View/70114"));
    let c3 = add("Купить картридж", Priority::Low);
    assert_eq!((c3.intraservice_id, c3.title.as_str(), c3.url.as_str()), (None, "Купить картридж", ""), "без номера — без ссылки");
    let c4 = add("№ 70115", Priority::Mid);
    assert_eq!((c4.intraservice_id, c4.title.as_str()), (Some(70115), "Заявка #70115"), "«№ 70115» — только номер");
    let c5 = add("#70116", Priority::Mid);
    assert_eq!(c5.title, "Заявка #70116");
    let c6 = add("https://hd/Task/View/70117", Priority::Mid);
    assert_eq!((c6.title.as_str(), c6.url.as_str()), ("Заявка #70117", "https://hd/Task/View/70117"));
    let c7 = add("https://example.ru/page", Priority::Mid);
    assert_eq!((c7.intraservice_id, c7.title.as_str()), (None, "Заявка"), "ссылка без номера и без текста");
    // адреса Интрасервиса в настройках нет — голому номеру ссылку не собрать
    let bare = add_from_capture("70118", Priority::Mid, &p, &Settings::default(), now);
    assert_eq!((bare.intraservice_id, bare.url.as_str()), (Some(70118), ""));
    // текст с номером внутри — название целиком, номер — из ссылки нет, из текста нет
    let text = add("заменить картридж 12345", Priority::Mid);
    assert_eq!((text.intraservice_id, text.title.as_str()), (None, "заменить картридж 12345"));
}

#[test]
fn what_the_window_shows_and_asks() {
    let p = LinkParser::new(DEFAULT_ID_PATTERN);
    let mut c = Capture::default();
    assert_eq!((c.hint.as_str(), c.preview.as_str(), c.priority), (EMPTY_HINT, "", Priority::Mid), "с самого начала");
    // набирают номер: пока цифр меньше четырёх — номера нет; дальше каждый новый номер — свой запрос, прежний не в счёт
    assert_eq!(c.set_text("70", &p, true), None);
    assert_eq!((c.number_text(), c.hint.as_str()), (String::new(), TYPED_HINT));
    assert_eq!(c.set_text("701", &p, true), None);
    let first = c.set_text("7011", &p, true).expect("номер — спросить");
    assert_eq!(first.id, 7011);
    let last = c.set_text("70112", &p, true).expect("другой номер — спросить");
    assert_eq!((last.id, c.number_text(), c.preview.as_str()), (70112, "#70112".to_string(), LOOKING));
    assert!(!c.current(first.generation) && c.current(last.generation), "прежний запрос не в счёт");
    assert!(!c.digits_set_priority(), "номер, не ссылка: цифры — текст");
    c.answer(first.generation, Ok("чужое".into()));
    assert_eq!(c.preview, LOOKING, "ответ на прежний ввод — мимо");
    c.answer(last.generation, Ok("Принтер не печатает".into()));
    assert_eq!(c.preview, "Принтер не печатает");
    // тот же номер — второй раз не спрашиваем
    assert_eq!(c.set_text("70112 ", &p, true), None);
    assert_eq!(c.preview, "Принтер не печатает");
    // ссылка — цифры 1/2/3 меняют приоритет; нет такой заявки — одной строкой
    let link = c.set_text("https://hd/Task/View/70113", &p, true).unwrap();
    assert!(c.digits_set_priority());
    assert_eq!(c.number_text(), "#70113");
    c.answer(link.generation, Err("заявка не найдена (HTTP 404):\n{\"Message\":\"нет\"}".into()));
    assert!(c.preview.starts_with("заявка не найдена") && !c.preview.contains('\n'), "{}", c.preview);
    // сброс: пусто, «средний», подсказка
    c.priority = Priority::High;
    c.reset(&p);
    assert_eq!((c.text.as_str(), c.priority, c.number, c.preview.as_str(), c.hint.as_str()), ("", Priority::Mid, None, "", EMPTY_HINT));
    assert!(!c.digits_set_priority());
    // без API — не спрашиваем; API настроили (`forget_lookup`) — тот же номер спрашиваем заново
    let mut off = Capture::default();
    assert_eq!(off.set_text("70112", &p, false), None);
    assert_eq!(off.preview, "");
    assert_eq!(off.set_text("70112 ", &p, true), None, "тот же номер");
    off.forget_lookup();
    assert!(off.set_text("70112", &p, true).is_some(), "после смены настроек — заново");
    assert_eq!(PAUSE.as_millis(), 400);
}

// ---------- окно: хоткей переключает окно добавления ----------
// `App.xaml.cs:311` + `QuickCaptureWindow.xaml.cs:44-47` (`ToggleCapture`): окно видно — спрятать, иначе показать как всегда
// (пустое поле). N на доске и пункт трея только показывают. Платформа Slint ставится один раз на процесс: проверка одна,
// разделы — под `catch_unwind`, у каждого свой каталог и своё окно.

/// Интрасервис выключен (1.7.0): номер даёт только ссылка на заявку; число в словах, «#702180» и число в чужой ссылке — просто текст.
#[test]
fn a_task_from_what_was_typed_without_intraservice() {
    let parser = LinkParser::new(DEFAULT_ID_PATTERN);
    let alone = Settings { use_intraservice: false, ..settings() };
    let link = "https://hd.example.ru/Task/View/702180";
    for (typed, title, url, id) in [
        ("702180", "702180", "", None),
        ("#702180", "#702180", "", None),
        ("Позвонить № 702180", "Позвонить № 702180", "", None),
        (link, "Заявка #702180", link, Some(702180)),
        ("Проверить https://hd.example.ru/Task/View/702180", "Проверить", link, Some(702180)),
        ("https://shop.example.ru/item/55512", "https://shop.example.ru/item/55512", "https://shop.example.ru/item/55512", None),
        ("Купить https://shop.example.ru/item/55512", "Купить", "https://shop.example.ru/item/55512", None),
        ("—", "Задача", "", None),
    ] {
        let t = add_from_capture(typed, Priority::Mid, &parser, &alone, at("2026-12-24T10:00:00+03:00"));
        assert_eq!((t.title.as_str(), t.url.as_str(), t.intraservice_id), (title, url, id), "набрано «{typed}»");
    }
}

/// Выключили, пока спрашивали название: ответ, что придёт потом, не показывается; то, что набрано, понимается по-новому, и обратно.
#[test]
fn the_switch_rereads_what_is_typed() {
    let parser = LinkParser::new(DEFAULT_ID_PATTERN);
    let mut c = Capture::default();
    let link = "https://hd.example.ru/Task/View/702180";
    let asked = c.set_text(link, &parser, true).expect("название спрашивают");
    assert_eq!(c.preview, LOOKING);
    c.set_alone(true, &parser);
    assert_eq!((c.preview.as_str(), c.number, c.hint.as_str()), ("", Some(702180), OWN_TYPED_HINT));
    assert!(!c.current(asked.generation), "прежний вопрос не в счёт");
    c.answer(asked.generation, Ok("Поздний ответ".into()));
    assert_eq!(c.preview, "", "поздний ответ не показывается");
    c.set_text("702180", &parser, false);
    assert_eq!(c.number, None, "число — просто текст");
    c.set_alone(false, &parser);
    assert_eq!((c.number, c.hint.as_str()), (Some(702180), TYPED_HINT), "включили — снова номер");
    c.reset(&parser);
    assert_eq!(c.hint, EMPTY_HINT);
    c.set_alone(true, &parser);
    assert_eq!(c.hint, OWN_EMPTY_HINT);
}

fn open_window(name: &str, settings: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tb-rs-capture-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), "[]").unwrap();
    std::fs::write(dir.join("settings.json"), settings).unwrap();
    (App::open(&dir, true).unwrap(), dir)
}

fn toggle_hides_a_visible_window(_: &Jobs) {
    let (app, dir) = open_window("hide", "{}");
    app.show_capture();
    assert!(app.capture.window().is_visible(), "проверка сама: окно показано");
    app.toggle_capture();
    assert!(!app.capture.window().is_visible(), "хоткей при видимом окне — спрятать");
    let _ = std::fs::remove_dir_all(dir);
}

fn toggle_shows_a_hidden_window_empty(_: &Jobs) {
    let (app, dir) = open_window("show", "{}");
    assert!(!app.capture.window().is_visible(), "проверка сама: окно спрятано");
    app.show_capture();
    app.capture.set_text("недописанное".into());
    app.capture.invoke_edited("недописанное".into());
    app.capture.invoke_cancel();
    assert!(!app.capture.window().is_visible(), "проверка сама: Esc спрятал окно");
    app.toggle_capture();
    assert!(app.capture.window().is_visible(), "хоткей при спрятанном окне — показать");
    assert_eq!(app.capture.get_text(), "", "показано заново — поле пустое, как при N");
    let _ = std::fs::remove_dir_all(dir);
}

fn toggle_twice_returns(_: &Jobs) {
    let (app, dir) = open_window("twice", "{}");
    let seen: Vec<bool> = (0..3)
        .map(|_| {
            app.toggle_capture();
            app.capture.window().is_visible()
        })
        .collect();
    assert_eq!(seen, [true, false, true], "с самого начала: показать, спрятать, показать");
    let _ = std::fs::remove_dir_all(dir);
}

fn board_n_only_shows(_: &Jobs) {
    let (app, dir) = open_window("n", "{}");
    app.window.invoke_new_ticket();
    assert!(app.capture.window().is_visible(), "N — показать");
    app.window.invoke_new_ticket();
    assert!(app.capture.window().is_visible(), "N при видимом окне — не прячет (прячет только хоткей)");
    let _ = std::fs::remove_dir_all(dir);
}

fn footer_hotkey_follows_the_settings(_: &Jobs) {
    let (app, dir) = open_window("footer", r#"{"Hotkey":"Ctrl+Alt+Q"}"#);
    assert_eq!(app.capture.get_hotkey_text(), "Ctrl+Alt+Q", "в подвале — клавиша из настроек, как там набрана");
    app.apply_settings(ticketboard::settings::Settings { hotkey: "Ctrl+Shift+K".into(), ..Default::default() });
    assert_eq!(app.capture.get_hotkey_text(), "Ctrl+Shift+K", "после сохранения настроек — новая клавиша");
    let _ = std::fs::remove_dir_all(dir);
}

fn footer_hotkey_default(_: &Jobs) {
    let (app, dir) = open_window("footer-default", "{}");
    assert_eq!(app.capture.get_hotkey_text(), "Ctrl+Alt+Space", "настроек нет — клавиша по умолчанию, как у C#");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_capture_window_toggles_on_the_hotkey() {
    let (_windows, jobs) = common::window::install();
    type Section = (&'static str, fn(&Jobs));
    let sections: &[Section] = &[
        ("хоткей прячет видимое окно", toggle_hides_a_visible_window),
        ("хоткей показывает спрятанное пустым", toggle_shows_a_hidden_window_empty),
        ("хоткей туда и обратно", toggle_twice_returns),
        ("N на доске только показывает", board_n_only_shows),
        ("подвал: клавиша из настроек и после сохранения", footer_hotkey_follows_the_settings),
        ("подвал: клавиша по умолчанию", footer_hotkey_default),
    ];
    let mut failed = Vec::new();
    for (name, run) in sections {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
