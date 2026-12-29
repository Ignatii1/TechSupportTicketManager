//! Меню карточки по правой кнопке — как у TicketBoard.exe (карточка Б1-6; `Views/MainWindow.xaml` ~30-43,
//! `MainWindow.xaml.cs` ~81-85, `MainViewModel.cs` ~335-339 `CopyLink`, `CardCheck.cs` ~393-394).
//! Разметка: пункты и разделители меню карточки — тексты и порядок C#, каждый вызывает свой обратный вызов. Окно: «Копировать
//! ссылку» кладёт поле «как есть» (без обрезки, без запасного адреса, без сообщения), пустое и из пробелов — ничего; правая
//! кнопка выбирает карточку и открывает панель; пункты доходят до того же кода, что панель и клавиши.
//!
//! Разметку читает `the_card_menu_markup_...` (без окна). Платформа Slint ставится один раз на процесс: окно — в одной
//! проверке, её разделы идут под `catch_unwind`, у каждого свой каталог и своё окно.
//!
//! Что понимает разбор разметки: в `ui/board.slint` ищется `ContextMenuArea`, в тексте которого есть `MenuItem` с заголовком
//! «Копировать ссылку» или «Во входящие» (где он стоит — в `Card`, в своём компоненте, в `MainWindow` — всё равно); в его
//! фигурных скобках по порядку идут `MenuItem { title: "…"; activated => { … } }` и `MenuSeparator { }`. Заголовок — строка в
//! кавычках; вызов в `activated` — `имя(аргументы)`, приставка `root.`/`self.` отбрасывается, пробелы не важны. Вызов должен
//! называться так же, как обратный вызов окна (`move-to(1)`, `open-link()`, `copy-link()`, `sync()`, `delete-card()`).

mod common;
#[path = "common/look.rs"]
mod look;

use common::window::Jobs;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, SharedString};
use std::cell::RefCell;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use ticketboard::app::App;

// ---------- разметка ----------

/// Индекс закрывающей `}` для `{` в `at` (строки в кавычках пропускаются).
fn close_of(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    assert_eq!(bytes[at], b'{');
    let (mut depth, mut i, mut in_str) = (0i32, at, false);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'{' if !in_str => depth += 1,
            b'}' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    panic!("нет закрывающей скобки");
}

/// Пункты хода (1.17.0): у C# их нет. Стоят ли они, где надо, и что делают, видно по открытому меню — `tests/turn_card.rs`.
const TURN_ITEMS: [&str; 5] = ["Мой ход", "Ждём", "Вернуться", "Снять отметку", ""];

/// Меню карточки из разметки: (заголовок, вызов в `activated`); разделитель — (`---`, ``); пунктов хода здесь нет.
fn drawn_card_menu() -> Vec<(String, String)> {
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let mut from = 0;
    let mut area = None;
    while let Some(found) = source[from..].find("ContextMenuArea") {
        let start = from + found;
        let Some(open) = source[start..].find('{').map(|o| start + o) else { break };
        let body = &source[open..=close_of(&source, open)];
        if body.contains("\"Копировать ссылку\"") || body.contains("\"Во входящие\"") {
            area = Some(body.to_string());
            break;
        }
        from = start + "ContextMenuArea".len();
    }
    let area =
        area.expect("в board.slint нет ContextMenuArea с пунктами «Во входящие» / «Копировать ссылку» — меню карточки не нарисовано");
    let mut items = Vec::new();
    let mut at = 1; // после `{` самой области
    loop {
        let next_item = area[at..].find("MenuItem").map(|o| at + o);
        let next_sep = area[at..].find("MenuSeparator").map(|o| at + o);
        match (next_item, next_sep) {
            (Some(i), s) if s.is_none_or(|s| i < s) => {
                let open = i + area[i..].find('{').expect("у MenuItem есть тело");
                let end = close_of(&area, open);
                let body = &area[open..=end];
                // «свой режим или название ? … : "обычный текст"» (1.7.0): обычный — последним в кавычках
                let title = body
                    .split_once("title:")
                    // у дней в «Вернуться» кавычек нет: подпись — из Rust
                    .and_then(|(_, t)| Some(t.split_once(';')?.0.rsplit('"').nth(1).unwrap_or_default().to_string()))
                    .expect("у пункта есть title");
                let call = body
                    .split_once("activated")
                    .map(|(_, a)| {
                        let a = &a[a.find('{').expect("у activated есть тело")..];
                        let inner = &a[1..close_of(a, 0)];
                        inner.trim().trim_end_matches(';').replace(' ', "").replace("root.", "").replace("self.", "")
                    })
                    .unwrap_or_default();
                if !TURN_ITEMS.contains(&title.as_str()) {
                    items.push((title, call));
                }
                at = end + 1;
            }
            (_, Some(s)) => {
                // пункты хода могут стоять за своей чертой: две подряд — одна
                if items.last().is_some_and(|(title, _)| title != "---") {
                    items.push(("---".to_string(), String::new()));
                }
                at = s + "MenuSeparator".len();
            }
            _ => break,
        }
    }
    items
}

/// Свои названия колонок и доска без Интрасервиса (1.7.0). Открытого меню в дереве окна нет — его пункты держит разметка: у переноса
/// — своё название той же колонки, куда он переносит; без Интрасервиса нет только «Обновить», а ссылка — просто ссылка.
#[test]
fn the_card_menu_follows_the_names_and_the_mode() {
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let menu = &source[source.find("menu := ContextMenuArea {").expect("меню карточки")..];
    let menu = &menu[..=close_of(menu, menu.find('{').unwrap())];
    for (i, usual) in ["Во входящие", "В работу", "Ждёт ответа", "Готово"].iter().enumerate() {
        let item =
            format!("MenuItem {{ title: Mode.own[{i}] != \"\" ? Mode.own[{i}] : \"{usual}\"; activated => {{ root.move-to({i}); }} }}");
        let squeezed = menu.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(squeezed.contains(&item), "в меню нет пункта: {item}\n{squeezed}");
    }
    assert!(menu.contains(r#"title: Mode.alone ? "Открыть ссылку" : "Открыть в Интрасервисе";"#));
    let hidden: Vec<&str> = menu.split("if !Mode.alone: MenuItem {").skip(1).map(|t| t.split('"').nth(1).unwrap()).collect();
    assert_eq!(hidden, ["Обновить из Интрасервиса"], "без Интрасервиса уходит только он");
}

#[test]
fn the_card_menu_markup_has_csharps_items_in_order_calling_the_right_callbacks() {
    let expected: Vec<(String, String)> = [
        ("Во входящие", "move-to(0)"),
        ("В работу", "move-to(1)"),
        ("Ждёт ответа", "move-to(2)"),
        ("Готово", "move-to(3)"),
        ("---", ""),
        ("Открыть в Интрасервисе", "open-link()"),
        ("Копировать ссылку", "copy-link()"),
        ("Обновить из Интрасервиса", "sync()"),
        ("---", ""),
        ("Удалить", "delete-card()"),
    ]
    .iter()
    .map(|(t, c)| (t.to_string(), c.to_string()))
    .collect();
    assert_eq!(drawn_card_menu(), expected, "меню карточки: пункты и разделители как в MainWindow.xaml, у каждого свой вызов");
}

// ---------- проводка: меню и кнопки строк доходят до окна ----------

fn board_source() -> String {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap()
}

/// Тело компонента: от `{` после заголовка (`component Column inherits`) до парной `}`.
fn component_body<'a>(source: &'a str, header: &str) -> &'a str {
    let at = source.find(header).unwrap_or_else(|| panic!("в board.slint нет «{header}»"));
    let open = at + source[at..].find('{').expect("у компонента есть тело");
    &source[open..=close_of(source, open)]
}

/// Блок элемента `Имя { … }` внутри тела (`for card in …: Card { … }` — перед именем «: »).
fn element<'a>(body: &'a str, name: &str) -> &'a str {
    let marker = format!(": {name} {{");
    let at = body.find(&marker).unwrap_or_else(|| panic!("нет элемента «{name}»"));
    let open = at + marker.len() - 1;
    &body[open..=close_of(body, open)]
}

/// Обработчик `имя(параметры) => { … }` в блоке: (параметры без пробелов, тело без пробелов, `root.`, конечной «;»).
fn handler(block: &str, name: &str) -> Option<(String, String)> {
    let mut from = 0;
    while let Some(i) = block[from..].find(name).map(|o| from + o) {
        from = i + name.len();
        if !block[..i].chars().last().is_some_and(char::is_whitespace) {
            continue;
        }
        let rest = &block[from..];
        let (params, after) = match rest.strip_prefix('(') {
            Some(r) => {
                let end = r.find(')')?;
                (r[..end].replace(' ', ""), &r[end + 1..])
            }
            None => (String::new(), rest),
        };
        if let Some(b) = after.trim_start().strip_prefix("=>").map(str::trim_start).filter(|b| b.starts_with('{')) {
            let call = b[1..close_of(b, 0)].trim().trim_end_matches(';').replace(' ', "").replace("root.", "");
            return Some((params, call));
        }
    }
    None
}

/// Каждый обработчик из `names` в блоке зовёт одноимённый обратный вызов с теми же параметрами; список несошедшегося.
fn forwards(block: &str, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .filter_map(|name| match handler(block, name) {
            Some((params, call)) if call == format!("{name}({params})") => None,
            Some((params, call)) => Some(format!("{name}({params}) зовёт «{call}», а должен {name}({params})")),
            None => Some(format!("{name}: обработчика нет")),
        })
        .collect()
}

#[test]
fn the_column_hands_the_card_menu_to_its_own_callbacks() {
    // Column { Card { move-to(column) => … } }: каждый пункт меню карточки доходит до одноимённого вызова колонки
    let source = board_source();
    let card = element(component_body(&source, "component Column inherits"), "Card");
    let wrong = forwards(card, &["move-to", "open-link", "copy-link", "sync", "delete-card"]);
    assert!(wrong.is_empty(), "Card в Column не доводит пункты меню до колонки: {wrong:#?}");
}

#[test]
fn the_window_hands_the_column_calls_to_its_own_callbacks() {
    // MainWindow { Column { … } }: те же пять — до одноимённых вызовов окна
    let source = board_source();
    let column = element(component_body(&source, "export component MainWindow inherits"), "Column");
    let wrong = forwards(column, &["move-to", "open-link", "copy-link", "sync", "delete-card"]);
    assert!(wrong.is_empty(), "Column в MainWindow не доводит вызовы до окна: {wrong:#?}");
}

#[test]
fn the_panel_hands_its_calls_to_the_window_by_the_same_names() {
    // MainWindow { Panel { … } }: имена и параметры вызовов панели — те же у окна (в том числе вложения)
    let source = board_source();
    let panel = element(component_body(&source, "export component MainWindow inherits"), "Panel");
    let names = [
        "edit-title",
        "edit-url",
        "edit-description",
        "move-to",
        "set-priority",
        "sync",
        "open-link",
        "add-note",
        "delete-note",
        "delete-card",
        "open-attachment",
        "save-attachment",
    ];
    let wrong = forwards(panel, &names);
    assert!(wrong.is_empty(), "Panel в MainWindow не доводит вызовы до окна: {wrong:#?}");
}

#[test]
fn the_attachment_row_buttons_call_their_own_callbacks_with_the_row_number() {
    // Panel: «Открыть: имя» → open-attachment(i), «Сохранить: имя» → save-attachment(i); i — номер строки в `for a[i] in …`
    let source = board_source();
    let panel = component_body(&source, "component Panel inherits");
    assert!(panel.contains("for a[i] in root.attachments"), "строки вложений нумеруются как i");
    for (title, call) in [("Открыть", "open-attachment(i)"), ("Сохранить", "save-attachment(i)")] {
        let at = panel.find(&format!("label: \"{title}: \" + a.name;")).unwrap_or_else(|| panic!("в панели нет кнопки «{title}»"));
        let (_, got) = handler(&panel[at..], "clicked").expect("у кнопки есть clicked");
        assert_eq!(got, call, "кнопка «{title}» в строке вложения");
    }
}

// ---------- окно ----------

const URL_A: &str = "  https://x/Task/View/5 ";

fn id(c: char) -> String {
    format!("00000000-0000-4000-8000-00000000000{c}")
}

struct Env {
    app: App,
    dir: PathBuf,
    copied: Rc<RefCell<Vec<String>>>,
}

impl Env {
    /// Доска: a — «Входящие» со ссылкой с пробелами по краям; b — «Входящие», ссылка пустая; c — «Входящие», ссылка из пробелов;
    /// d — «В работе» с обычной ссылкой.
    fn open(name: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("tb-rs-card-menu-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let card = |c: char, title: &str, status: &str, url: &str| {
            format!(r#"{{"Id": "{}", "Title": "{title}", "Status": "{status}", "Url": "{url}"}}"#, id(c))
        };
        let board = format!(
            "[{}, {}, {}, {}]",
            card('a', "Принтер", "Inbox", URL_A),
            card('b', "Без ссылки", "Inbox", ""),
            card('c', "Ссылка из пробелов", "Inbox", "   "),
            card('d', "В работе", "InProgress", "https://x/Task/View/7"),
        );
        fs::write(dir.join("tickets.json"), board).unwrap();
        let app = App::open(&dir, true).unwrap();
        let copied = Rc::new(RefCell::new(Vec::new()));
        let seen = copied.clone();
        app.use_clipboard(move |text| {
            seen.borrow_mut().push(text.to_string());
            true
        });
        app.window.window().set_size(PhysicalSize::new(1100, 720));
        app.window.show().unwrap();
        Env { app, dir, copied }
    }

    /// Середина первой карточки «Входящих» («Принтер»).
    fn first_card(&self) -> (f32, f32) {
        look::place(&self.app.window, "Принтер", look::Role::ListItem).centre()
    }

    fn column(&self, i: usize) -> Vec<String> {
        self.app.window.get_columns().row_data(i).unwrap().cards.iter().map(|c| c.key.to_string()).collect()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn press(window: &slint::Window, x: f32, y: f32, button: PointerEventButton) {
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    slint::platform::update_timers_and_animations();
}

fn key(window: &slint::Window, text: impl Into<SharedString>, ctrl: bool) {
    let text = text.into();
    if ctrl {
        window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    if ctrl {
        window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    }
    slint::platform::update_timers_and_animations();
}

fn copy_puts_the_field_as_is(_: &Jobs) {
    let env = Env::open("copy");
    env.app.window.invoke_select(id('a').into());
    env.app.window.invoke_copy_link();
    assert_eq!(*env.copied.borrow(), [URL_A], "«Копировать ссылку»: поле как есть, без обрезки пробелов");
    assert_eq!(env.app.window.get_sync_message(), "", "сообщения нет");
}

fn copy_of_an_empty_link_does_nothing(_: &Jobs) {
    let env = Env::open("copy-empty");
    env.app.window.invoke_select(id('b').into());
    env.app.window.invoke_copy_link();
    assert!(env.copied.borrow().is_empty(), "пустая ссылка — в буфер ничего: {:?}", env.copied.borrow());
    assert_eq!(env.app.window.get_sync_message(), "", "и сообщения нет");
}

fn copy_of_a_blank_link_does_nothing(_: &Jobs) {
    let env = Env::open("copy-blank");
    env.app.window.invoke_select(id('c').into());
    env.app.window.invoke_copy_link();
    assert!(env.copied.borrow().is_empty(), "ссылка из пробелов — в буфер ничего: {:?}", env.copied.borrow());
    assert_eq!(env.app.window.get_sync_message(), "", "и сообщения нет");
}

fn copy_without_a_selected_card_does_nothing(_: &Jobs) {
    let env = Env::open("copy-none");
    env.app.window.invoke_copy_link();
    assert!(env.copied.borrow().is_empty(), "карточка не выбрана — в буфер ничего: {:?}", env.copied.borrow());
}

fn the_right_press_selects_the_card_and_opens_the_panel(_: &Jobs) {
    let env = Env::open("right");
    let w = env.app.window.window();
    assert_eq!(env.app.window.get_selected_key(), "", "до нажатия ничего не выбрано");
    assert!(!env.app.window.get_panel_open());
    let (x, y) = env.first_card();
    press(w, x, y, PointerEventButton::Right);
    assert_eq!(env.app.window.get_selected_key(), id('a').as_str(), "правая кнопка выбрала карточку под указателем");
    assert!(env.app.window.get_panel_open(), "и открыла панель, как левый щелчок");
}

fn move_from_the_menu_is_the_panels_move(_: &Jobs) {
    let env = Env::open("move");
    env.app.window.invoke_select(id('b').into());
    env.app.window.invoke_move_to(1);
    assert!(env.column(1).contains(&id('b')), "move-to(1) — карточка в «В работе»: {:?}", env.column(1));
    assert!(!env.column(0).contains(&id('b')), "и ушла из «Входящих»: {:?}", env.column(0));
}

fn delete_from_the_menu_asks_the_same_as_the_key(_: &Jobs) {
    let env = Env::open("delete");
    let w = env.app.window.window();
    let (x, y) = env.first_card();
    press(w, x, y, PointerEventButton::Left); // выбрать первую карточку «Входящих» и отдать доске клавиши
    assert_eq!(env.app.window.get_selected_key(), id('a').as_str(), "карточка выбрана щелчком");
    key(w, Key::Delete, true);
    assert!(env.app.window.get_dialog_open(), "Ctrl+Delete спрашивает");
    let by_key = (env.app.window.get_dialog_heading().to_string(), env.app.window.get_dialog_text().to_string());
    assert_eq!(by_key, ("Удалить заявку с доски?".to_string(), "«Принтер»".to_string()), "вопрос клавиши — как у C#");
    env.app.window.invoke_dialog_decline();
    assert!(!env.app.window.get_dialog_open());
    env.app.window.invoke_delete_card();
    assert!(env.app.window.get_dialog_open(), "delete-card() из меню спрашивает");
    let by_menu = (env.app.window.get_dialog_heading().to_string(), env.app.window.get_dialog_text().to_string());
    assert_eq!(by_menu, by_key, "тот же вопрос, что у клавиши");
    assert!(env.column(0).contains(&id('a')), "пока не ответили — карточка цела");
}

type Section = (&'static str, fn(&Jobs));

#[test]
fn the_card_menu_in_the_board_window() {
    let (_windows, jobs) = common::window::install();
    let sections: &[Section] = &[
        ("копировать: поле как есть", copy_puts_the_field_as_is),
        ("копировать: пустая ссылка", copy_of_an_empty_link_does_nothing),
        ("копировать: ссылка из пробелов", copy_of_a_blank_link_does_nothing),
        ("копировать: нет выбранной", copy_without_a_selected_card_does_nothing),
        ("правая кнопка выбирает карточку", the_right_press_selects_the_card_and_opens_the_panel),
        ("перенос из меню", move_from_the_menu_is_the_panels_move),
        ("удалить из меню", delete_from_the_menu_asks_the_same_as_the_key),
    ];
    let mut failed = Vec::new();
    for (name, run) in sections {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
