//! Окно «Поиск заявок»: клавиши и фокус настоящими событиями (1.2.0, находки рецензий): Backspace и фишки, Esc по очереди,
//! «Запомнить», панель «Всё найденное», и что после любого щелчка окно слышит клавиши. Поле, на котором стоял фокус, может уйти
//! из окна (список опустел, панель закрылась) — фокус тогда не у кого, и окно не слышит даже Esc.

mod common;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, clipboard};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, SharedString};
use std::time::Duration;
use ticketboard::intraservice::Client;
use world::{Env, Opts, run};

fn env(name: &str, jobs: &Jobs) -> Env {
    let e = Env::new(name, jobs, Opts::default());
    e.app.finder.window().set_size(PhysicalSize::new(1200, 700));
    layout(&e);
    e
}

/// Без отрисовки новые части окна появляются с первым событием мыши.
fn layout(e: &Env) {
    e.app.finder.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(1.0, 1.0) });
    slint::platform::update_timers_and_animations();
}

fn press(e: &Env, text: impl Into<SharedString>) {
    let (w, text) = (e.app.finder.window(), text.into());
    w.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    w.dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

fn ctrl(e: &Env, letter: &str) {
    let w = e.app.finder.window();
    w.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    press(e, letter);
    w.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
}

fn click(e: &Env, x: f32, y: f32) {
    let (w, position) = (e.app.finder.window(), LogicalPosition::new(x, y));
    w.dispatch_event(WindowEvent::PointerMoved { position });
    w.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    w.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
    slint::platform::update_timers_and_animations();
}

/// Окно слышит клавиши: Esc его прячет (раскрытого поверх нет).
#[track_caller]
fn hears_keys(e: &Env, after: &str) {
    assert!(e.app.finder.window().is_visible(), "проверка сама: окно показано");
    press(e, Key::Escape);
    assert!(!e.app.finder.window().is_visible(), "{after}: Esc прячет окно — клавиши слышны");
    e.app.window.invoke_open_search();
}

fn backspace_removes_a_chip_only_from_an_empty_line(jobs: &Jobs) {
    let e = env("k-back", jobs);
    e.listed("принтер исп: Петров статус: закрытые", 5);
    let f = &e.app.finder;
    f.invoke_focus_words();
    press(&e, "я"); // слово заменено одной буквой
    let (chips, lists) = (e.chips(), e.lists().len());
    press(&e, Key::Backspace);
    assert_eq!((f.get_words().as_str(), e.chips()), ("", chips), "Backspace стёр букву, фишки целы");
    // строка пуста, а клавишу всё держат: удержание стирало слова и фишек не трогает
    f.window().dispatch_event(WindowEvent::KeyPressRepeated { text: Key::Backspace.into() });
    assert_eq!((e.chips().len(), e.lists().len()), (2, lists), "удержание фишек не убирает: {:?}", e.chips());
    press(&e, Key::Backspace);
    e.done();
    assert_eq!(e.chips(), ["Исполнитель: Петров"], "нажатие в пустой строке — последняя фишка");
    assert_eq!(e.lists().len(), lists + 1, "и новый поиск");
}

fn esc_closes_what_is_open_first(jobs: &Jobs) {
    let e = env("k-esc", jobs);
    e.listed("принтер", 5);
    let f = &e.app.finder;
    for (what, open) in [("панель «Условия»", 0), ("панель «Всё найденное»", 1), ("имя поиска", 2)]
    {
        match open {
            0 => f.set_form_open(true),
            1 => f.set_found_open(true),
            _ => f.set_naming(true),
        }
        layout(&e);
        press(&e, Key::Escape);
        assert!(!f.get_form_open() && !f.get_found_open() && !f.get_naming(), "{what}: Esc закрыл её");
        assert!(f.window().is_visible(), "{what}: а не окно");
        press(&e, "q");
        assert!(f.get_words().contains('q'), "{what}: дальше печатается в строке: {}", f.get_words());
    }
    hears_keys(&e, "ничего не раскрыто");
}

fn enter_in_the_name_field_saves_the_search(jobs: &Jobs) {
    let e = env("k-name", jobs);
    e.listed("принтер", 5);
    let f = &e.app.finder;
    f.set_naming(true);
    layout(&e);
    press(&e, "М"); // предложенное имя выделено — набранное его заменяет
    press(&e, "ой");
    press(&e, Key::Return);
    assert_eq!(e.settings()["SearchPresets"][0]["Name"], "Мой", "{}", e.settings());
    assert!(!f.get_naming(), "поле закрылось");
    press(&e, "q");
    assert!(f.get_words().contains('q'), "фокус — снова в строке: {}", f.get_words());
}

/// Панель «Всё найденное»: фокус в поле предела (Enter — «Выгрузить», а не новый поиск за панелью); отказ — причина в самой панели;
/// началось или спрашивает — панель закрыта, и окно слышит клавиши.
fn the_panel_of_everything_found(jobs: &Jobs) {
    let e = env("k-found", jobs);
    e.listed("принтер", 5);
    let f = &e.app.finder;
    let lists = e.lists().len();
    f.set_found_open(true);
    layout(&e);
    press(&e, "х");
    assert_eq!(f.get_limit(), "х", "набранное заменило предел");
    press(&e, Key::Return);
    assert!(f.get_found_open() && f.get_found_refused(), "отказ — панель осталась и говорит почему: {}", f.get_work_message());
    assert!(!f.get_work_message().is_empty());
    assert_eq!(e.lists().len(), lists, "Enter не искал за панелью");
    press(&e, Key::Backspace);
    press(&e, "2");
    press(&e, Key::Return);
    assert!(!f.get_found_open(), "началось — панель закрыта");
    let said = e.worked();
    assert!(said.contains("По отбору"), "{said}");
    layout(&e);
    hears_keys(&e, "после выгрузки");

    // найдено много — сначала вопрос: панель под ним не остаётся
    *e.world.total.lock().unwrap() = Some(1000);
    e.find("принтер");
    f.set_limit("0".into());
    f.set_found_open(true);
    layout(&e);
    press(&e, Key::Return);
    assert!(f.get_asking() && !f.get_found_open(), "вопрос, а панель закрыта");
    layout(&e);
    press(&e, Key::Escape);
    assert!(!f.get_asking(), "Esc — «Отмена»");
    layout(&e);
    hears_keys(&e, "после вопроса");
}

/// Порядок сменили — список опустел, а с ним ушло и поле порядка.
fn after_the_order_changes_keys_are_heard(jobs: &Jobs) {
    let e = env("k-sort", jobs);
    e.listed("принтер", 5);
    let f = &e.app.finder;
    layout(&e);
    f.invoke_focus_words();
    for _ in 0..12 {
        press(&e, Key::Tab);
        press(&e, Key::DownArrow); // в поле порядка ↓ — следующий; прочим частям окна она безвредна
        if f.get_sort_index() != 0 {
            break;
        }
        f.invoke_pick(0, false, false);
    }
    assert_eq!(f.get_sort_index(), 1, "проверка сама: порядок сменён с клавиатуры");
    e.done();
    layout(&e);
    hears_keys(&e, "после смены порядка");
}

/// Фокус в тексте просмотра (щёлкнули, чтобы скопировать), а потом вкладка или готовый поиск: текст ушёл — клавиши слышны.
fn after_the_preview_goes_keys_are_heard(jobs: &Jobs) {
    let e = env("k-preview", jobs);
    e.listed("принтер", 5);
    let f = &e.app.finder;
    // точки ищутся щупом заранее: щелчки щупа сами двигают фокус. Описание — где щелчок, Ctrl+A и Ctrl+C кладут его в буфер
    let text_x = f.get_list_left() + 1200.0 * 0.62;
    let in_text = |e: &Env, y: f32| {
        common::window::set_clipboard("");
        click(e, text_x, y);
        ctrl(e, "a");
        ctrl(e, "c");
        clipboard().is_some_and(|t| t.starts_with("Описание заявки"))
    };
    f.invoke_pick(0, false, false);
    e.previewed();
    layout(&e);
    let text_y = (0..60).map(|i| f.get_list_top() + i as f32 * 5.0).find(|&y| in_text(&e, y)).expect("описание в просмотре не нашли");
    // вкладки — над описанием: ряд, где щелчок меняет вкладку
    let tab_x = f.get_list_left() + 1200.0 * 0.58 + 170.0;
    let tab_y = (0..60).map(|i| f.get_list_top() - 40.0 + i as f32 * 4.0).find(|&y| {
        click(&e, tab_x, y);
        f.get_preview_tab() == 1
    });
    f.set_preview_tab(0);
    layout(&e);
    assert!(in_text(&e, text_y), "проверка сама: фокус в описании");
    click(&e, tab_x, tab_y.expect("вкладку не нашли"));
    assert_eq!(f.get_preview_tab(), 1, "проверка сама: вкладка сменилась");
    layout(&e);
    hears_keys(&e, "после смены вкладки");

    // готовые поиски — между строкой и списком
    let ready_y = (0..40).map(|i| 90.0 + i as f32 * 3.0).find(|&y| {
        click(&e, 60.0, y);
        f.get_busy()
    });
    e.done();
    f.set_preview_tab(0);
    f.invoke_pick(0, false, false);
    e.previewed();
    layout(&e);
    assert!(in_text(&e, text_y), "проверка сама: фокус снова в описании");
    click(&e, 60.0, ready_y.expect("готовый поиск не нашли"));
    assert!(f.get_busy(), "проверка сама: готовый поиск нажат");
    e.done();
    layout(&e);
    hears_keys(&e, "после готового поиска");
}

/// «Убрать» и «+ На доску» с клавиатуры: кнопка ушла вместе с фокусом.
fn after_a_button_goes_keys_are_heard(jobs: &Jobs) {
    let e = env("k-buttons", jobs);
    let f = &e.app.finder;
    // дойти до «+ На доску» и нажать: признак — заявка на доске. Каждый раз с начала: Enter на прочих кнопках делает своё
    let added = (3..30).any(|tabs| {
        e.listed("принтер", 5);
        f.invoke_pick(0, false, false);
        e.previewed();
        f.set_form_open(false);
        f.set_found_open(false);
        layout(&e);
        f.invoke_focus_words();
        for _ in 0..tabs {
            press(&e, Key::Tab);
        }
        press(&e, Key::Return);
        !e.column(0).is_empty()
    });
    assert!(added, "до «+ На доску» по Tab не дошли");
    layout(&e);
    hears_keys(&e, "после «+ На доску»");
}

/// Сменили учётную запись: просмотр (и вопрос) опустел вместе с фокусом.
fn after_another_account_keys_are_heard(jobs: &Jobs) {
    let e = env("k-account", jobs);
    let f = &e.app.finder;
    let other = || e.app.use_client(Some(Client::new(&e.url, "other", "p", Duration::from_secs(20))));
    e.listed("принтер", 5);
    f.invoke_pick(0, false, false);
    e.previewed();
    layout(&e);
    let in_text = (0..60).any(|i| {
        common::window::set_clipboard("");
        click(&e, f.get_list_left() + 1200.0 * 0.62, f.get_list_top() + i as f32 * 5.0);
        ctrl(&e, "a");
        ctrl(&e, "c");
        clipboard().is_some_and(|t| t.starts_with("Описание заявки"))
    });
    assert!(in_text, "проверка сама: фокус в описании");
    other();
    layout(&e);
    hears_keys(&e, "просмотр опустел");

    *e.world.total.lock().unwrap() = Some(1000);
    e.find("принтер");
    f.set_limit("0".into());
    f.invoke_export_found();
    layout(&e);
    assert!(f.get_asking(), "проверка сама: вопрос на экране");
    other();
    layout(&e);
    assert!(!f.get_asking(), "вопрос был о прежнем списке");
    hears_keys(&e, "вопрос ушёл");
}

#[test]
fn finder_keys() {
    run(&[
        ("Backspace и фишки", backspace_removes_a_chip_only_from_an_empty_line),
        ("Esc по очереди", esc_closes_what_is_open_first),
        ("имя поиска", enter_in_the_name_field_saves_the_search),
        ("«Всё найденное»", the_panel_of_everything_found),
        ("фокус после смены порядка", after_the_order_changes_keys_are_heard),
        ("фокус после просмотра", after_the_preview_goes_keys_are_heard),
        ("фокус после кнопки", after_a_button_goes_keys_are_heard),
        ("фокус после смены учётной записи", after_another_account_keys_are_heard),
    ]);
}
