//! Что делают поля, списки и цвета доски (раунд 1.3.0, по рецензии проверок): мутанты подкладывают ошибки только в Rust, а здесь —
//! разметка: набранное в панели доходит до `tickets.json`, списки выбирают своё, строка панели показывает своё поле, цвета — по
//! правилам карточки, место переноса — по линии. Один `#[test]`, разделы — как в `board_look.rs`.

mod common;
#[path = "common/board_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::{Jobs, clipboard, set_clipboard};
use kit::{Kit, Section, card, folder, id, json, launch, open, run_sections};
use look::{Rect, Role, button, click, click_at, find, input_asking, input_with, inputs, key, move_to, one, place, rect};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel};
use std::time::Duration;
use ticketboard::CommentData;
use ticketboard::board::{Ticket, parse_tickets};

const URL: &str = "https://hd.example/Task/View/702180";
const ACCENT: (u8, u8, u8) = (0x00, 0x67, 0xc0);

/// Карточка с номером, ссылкой и описанием во «Входящих».
fn full(extra: &str) -> String {
    card(1, "Принтер", "Inbox", &format!(r#", "IntraserviceId": 702180, "Url": "{URL}", "Description": "Не печатает с утра"{extra}"#))
}

fn saved_card(k: &Kit) -> Ticket {
    k.app.save_now();
    let all = parse_tickets(&std::fs::read_to_string(k.dir.join("tickets.json")).unwrap()).unwrap();
    all.into_iter().find(|t| t.id == id(1)).expect("карточка на месте")
}

/// Подождать, пока цикл событий сделает своё (таймер прокрутки к карточке).
fn settle() {
    std::thread::sleep(Duration::from_millis(20));
    slint::platform::update_timers_and_animations();
}

// ---------- поля панели ----------

fn typed_text_goes_to_its_own_field_and_is_saved(_: &Jobs) {
    for (name, value) in [("title", "Принтер"), ("url", URL), ("text", "Не печатает с утра")] {
        let k = open(&format!("type-{name}"), &json(&[full("")]), None);
        k.select(&id(1));
        let (x, y) = input_with(&k.app.window, value).centre();
        click_at(k.w(), x, y);
        k.key("щ");
        let t = saved_card(&k);
        let changed = [("title", &t.title, "Принтер"), ("url", &t.url, URL), ("text", &t.description, "Не печатает с утра")];
        for (field, now, before) in changed {
            assert_eq!(now.contains('щ'), field == name, "набрали в «{name}», а {field}: {now:?}");
            assert_eq!(now.replace('щ', ""), before, "остальное в {field} на месте");
        }
    }
}

fn a_note_is_added_by_enter_and_the_box_is_empty_again(_: &Jobs) {
    let k = open("note", &json(&[full("")]), None);
    k.select(&id(1));
    let hint = "Что сделано — Enter добавит запись";
    let (x, y) = input_asking(&k.app.window, hint).centre();
    click_at(k.w(), x, y);
    for c in ["п", "о", "з", "в"] {
        k.key(c);
    }
    k.key(Key::Return);
    let t = saved_card(&k);
    assert_eq!(t.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["позв"]);
    k.key("щ");
    k.key(Key::Return);
    assert_eq!(saved_card(&k).notes[0].text, "щ", "поле было пусто: вторая заметка — только новое");
}

/// Щелчок по списку, «вниз» — следующий пункт: подпись списка и дело одно и то же.
fn the_status_list_moves_the_card_to_the_named_column(_: &Jobs) {
    let k = open("status-list", &json(&[full("")]), None);
    k.select(&id(1));
    let list = || one(&k.app.window, "Колонка карточки", Role::Combobox);
    assert_eq!(list().accessible_value().unwrap(), "Входящие");
    for (i, title) in [(1, "В работе"), (2, "Ждёт ответа"), (3, "Готово")] {
        let (x, y) = rect(&list()).centre();
        click_at(k.w(), x, y);
        k.key(Key::DownArrow);
        k.key(Key::Return);
        assert_eq!(list().accessible_value().unwrap(), title);
        let column = k.app.window.get_columns().row_data(i).unwrap();
        assert_eq!((column.title.as_str(), k.column(i)), (title, vec![id(1)]), "карточка — в выбранной колонке");
    }
}

fn the_priority_list_shows_the_named_priority(_: &Jobs) {
    let cards = [
        card(1, "Высокая", "Inbox", r#", "Priority": "High""#),
        card(2, "Средняя", "Inbox", r#", "Priority": "Mid""#),
        card(3, "Низкая", "Inbox", r#", "Priority": "Low""#),
    ];
    let k = open("priority-list", &json(&cards), None);
    let list = || one(&k.app.window, "Приоритет на доске", Role::Combobox);
    assert_eq!((list().accessible_value().unwrap().as_str(), k.column(0).len()), ("Все приоритеты", 3));
    for (n, title) in [(1, "Высокий"), (2, "Средний"), (3, "Низкий")] {
        let (x, y) = rect(&list()).centre();
        click_at(k.w(), x, y);
        k.key(Key::DownArrow);
        k.key(Key::Return);
        assert_eq!(list().accessible_value().unwrap(), title);
        assert_eq!(k.column(0), [id(n)], "«{title}» — только такие");
    }
}

// ---------- строки панели ----------

/// Значения строки с этой подписью: выделяемые тексты справа от неё, сверху вниз, до следующей подписи.
fn values(k: &Kit, label: &str, next: f32) -> Vec<String> {
    let l = place(&k.app.window, label, Role::Text);
    let mut found: Vec<(String, Rect)> =
        inputs(&k.app.window).into_iter().filter(|(_, r)| r.x >= l.right() - 1.0 && r.y >= l.y - 6.0 && r.y < next - 6.0).collect();
    found.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    found.into_iter().map(|(v, _)| v).collect()
}

const SERVER: [(&str, &str, &str); 4] = [
    ("Инициатор", r#", "Creator": "Петрова А.""#, "Петрова А."),
    ("Сервис", r#", "Service": "Печать""#, "Печать"),
    ("Категории", r#", "Categories": "Принтеры""#, "Принтеры"),
    ("Оборудование", r#", "Assets": "МФУ-12""#, "МФУ-12"),
];

fn every_row_shows_its_own_field(_: &Jobs) {
    let extra: String = SERVER.iter().map(|(_, json, _)| *json).collect();
    let extra = format!(
        r#"{extra}, "CreatorPosition": "бухгалтер", "CreatorCompany": "ООО Ромашка", "CreatorPhone": "12-34", "CreatorEmail": "p@example.ru", "Executors": "Иванов И.", "ExecutorGroup": "Первая линия", "ExternalStatus": "В работе", "CreatedAt": "2026-11-02T10:00:00+03:00", "StatusChangedAt": "{}""#,
        (ticketboard::clock::now() - chrono::Duration::days(2)).to_rfc3339()
    );
    let k = open("rows", &json(&[full(&extra)]), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let labels = ["Добавлена", "В колонке", "Интрасервис", "Инициатор", "Исполнители", "Сервис", "Категории", "Оборудование"];
    let top = |label: &str| place(&k.app.window, label, Role::Text).y;
    let rows: Vec<Vec<String>> =
        labels.iter().enumerate().map(|(i, l)| values(&k, l, labels.get(i + 1).map_or(top(l) + 24.0, |n| top(n)))).collect();
    let p = k.app.window.get_panel();
    assert_eq!(rows[0], ["02.11.2026"], "Добавлена");
    assert_eq!(rows[1], [p.age.as_str()], "В колонке");
    assert!(rows[1][0].contains("2 д"), "сколько дней в колонке: {:?}", rows[1]);
    assert_eq!(rows[2], ["В работе", p.synced.as_str()], "Интрасервис: статус и когда обновлялся");
    assert_eq!(rows[3][0], "Петрова А.");
    assert!(rows[3][1].contains("ООО Ромашка") && rows[3][2].contains("12-34"), "кто он и как связаться: {:?}", rows[3]);
    assert_eq!(rows[4], ["Иванов И.", "группа: Первая линия"]);
    assert_eq!((&rows[5][0], &rows[6][0], &rows[7][0]), (&"Печать".to_string(), &"Принтеры".to_string(), &"МФУ-12".to_string()));
}

/// Есть одно поле — есть одна строка: у каждой своё условие.
fn a_row_appears_only_for_its_own_field(_: &Jobs) {
    for (label, extra, value) in SERVER {
        let k = open("row-one", &json(&[full(extra)]), None);
        k.select(&id(1));
        for (other, _, _) in SERVER {
            assert_eq!(find(&k.app.window, other, Role::Text).len(), usize::from(other == label), "есть только «{label}», а «{other}»");
        }
        assert!(inputs(&k.app.window).iter().any(|(v, _)| v == value), "и значение: {value}");
    }
}

fn only_an_internal_comment_is_marked(_: &Jobs) {
    let k = open("internal", &json(&[full("")]), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let row = |author: &str, internal: bool, status: &str| CommentData {
        when: "06.11 09:40".into(),
        author: author.into(),
        text: format!("слова: {author}").into(),
        internal,
        status: status.into(),
    };
    k.app.window.set_comments(ModelRc::new(VecModel::from(vec![row("Петрова", false, "Открыта"), row("Иванов", true, "")])));
    move_to(k.w(), 500.0, 600.0);
    let same_line = |chip: &str, author: &str| {
        let (c, a) = (place(&k.app.window, chip, Role::Text), place(&k.app.window, author, Role::Text));
        assert!((c.centre().1 - a.centre().1).abs() < 4.0, "«{chip}» — в строке {author}: {c:?} и {a:?}");
    };
    same_line("внутр.", "Иванов");
    same_line("Открыта", "Петрова");
}

// ---------- поиск и фокус ----------

fn the_cross_clears_the_search_and_brings_the_cards_back(_: &Jobs) {
    let k = open("clear", &json(&[card(1, "Принтер", "Inbox", ""), card(2, "Папка", "Inbox", "")]), None);
    click(k.w(), &k.app.window, "Поиск по доске", Role::TextInput);
    k.key("и");
    k.key("н");
    assert_eq!(k.column(0), [id(1)], "проверка сама: отбор действует");
    click(k.w(), &k.app.window, "Очистить поиск", Role::Button);
    assert_eq!((k.app.window.get_search_text().as_str(), k.column(0)), ("", vec![id(1), id(2)]), "и поле, и отбор пусты");
    assert!(find(&k.app.window, "Очистить поиск", Role::Button).is_empty(), "очищать больше нечего");
    k.key("п");
    k.key("а");
    k.key("п");
    assert_eq!(k.column(0), [id(2)], "фокус остался в поиске");
}

/// Всё поле — вход в поиск: и лупа, и место у клавиши «/» (набранное мимо него ушло бы клавишами доски).
fn the_whole_search_box_takes_the_click(_: &Jobs) {
    for (name, dx) in [("лупа", -14.0f32), ("место «/»", 1000.0)] {
        let k = open("search-edges", &json(&[full("")]), None);
        k.select(&id(1));
        let input = place(&k.app.window, "Поиск по доске", Role::TextInput);
        let combo = place(&k.app.window, "Приоритет на доске", Role::Combobox);
        let x = if dx < 0.0 { input.x + dx } else { combo.x - 8.0 - 14.0 };
        click_at(k.w(), x, input.centre().1);
        k.key("1");
        assert_eq!(k.app.window.get_search_text(), "1", "{name}: набранное — в поиске");
        assert_eq!(k.app.window.get_panel().priority_level, 1, "{name}: а не приоритетом карточки");
    }
}

/// Сразу после запуска, без единого щелчка: стрелка выбирает первую карточку.
fn the_board_hears_keys_from_the_start(_: &Jobs) {
    let k = open("fresh", &json(&[full("")]), None);
    k.key(Key::DownArrow);
    assert_eq!(k.selected(), id(1));
}

/// Выделяемый текст (заметка) в фокусе, а карточку перерисовали — фокус и клавиши на месте; строка заметки та же.
fn a_redrawn_panel_keeps_the_text_in_focus(_: &Jobs) {
    let note = format!(r#", "Notes": [{{"Id": "{}", "Text": "позвонить в среду"}}]"#, id(77));
    let k = open("redraw", &json(&[full(&note)]), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let (x, y) = input_with(&k.app.window, "позвонить в среду").centre();
    click_at(k.w(), x, y);
    click(k.w(), &k.app.window, "Высокий", Role::RadioButton);
    assert_eq!(k.app.window.get_panel().priority_level, 2, "проверка сама: панель показана заново");
    k.key(Key::Escape); // из текста — на доску
    k.key("n");
    assert!(k.app.capture.window().is_visible(), "клавиши доски слышны");
}

/// Выделили слово в заметке, а карточку сменил не щелчок по доске («Открыть на доске», уведомление): у другой — ни выделения, ни своих
/// слов в буфере.
fn another_card_does_not_inherit_the_selection(_: &Jobs) {
    let note = |n: u32, text: &str| format!(r#", "Notes": [{{"Id": "{}", "Text": "{text}"}}]"#, id(n));
    let cards = [card(1, "Первая", "Inbox", &note(77, "позвонить в среду")), card(2, "Вторая", "Inbox", &note(78, "заказать картридж"))];
    let k = open("inherit", &json(&cards), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let at = input_with(&k.app.window, "позвонить в среду").centre();
    let r = input_with(&k.app.window, "позвонить в среду");
    look::double_click(k.w(), r.x + 10.0, at.1);
    set_clipboard("");
    key(k.w(), "c", true);
    assert_eq!(clipboard().as_deref(), Some("позвонить"), "проверка сама: слово выделено");
    k.select(&id(2));
    input_with(&k.app.window, "заказать картридж");
    set_clipboard("");
    key(k.w(), "c", true);
    assert_eq!(clipboard().as_deref(), Some(""), "у другой карточки ничего не выделено");
}

/// Ту же карточку показали не щелчком (уведомление, окно поиска), пока человек пишет заметку: фокус остаётся в поле.
fn the_same_card_shown_again_does_not_take_the_keys(_: &Jobs) {
    let k = open("busy", &json(&[full("")]), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let (x, y) = input_asking(&k.app.window, "Что сделано — Enter добавит запись").centre();
    click_at(k.w(), x, y);
    k.key("щ");
    k.select(&id(1));
    k.key("щ");
    k.key(Key::Return);
    assert_eq!(saved_card(&k).notes[0].text, "щщ", "пишут дальше в то же поле");
}

/// Панель одной карточки прокрутили вниз, перешли к другой: у неё видно начало. А правка той же карточки прокрутку не трогает.
fn another_card_is_shown_from_its_top(_: &Jobs) {
    let notes = |n: u32, about: &str| {
        let all: Vec<String> = (1..=30).map(|i| format!(r#"{{"Id": "{}", "Text": "запись {n}-{i}"}}"#, id(n * 100 + i))).collect();
        format!(r#", "Description": "{about}", "Notes": [{}]"#, all.join(","))
    };
    let lines = |n: u32| format!(r#", "Description": "Начало {n}{}""#, "\\nещё строка описания".repeat(60));
    let mut wrong = Vec::new();
    for (what, extra) in [
        ("заметки", [notes(1, "Начало 1"), notes(2, "Начало 2")]),
        ("заметки, описания одинаковы", [notes(1, "Начало"), notes(2, "Начало")]),
        ("описание", [lines(1), lines(2)]),
    ] {
        let k = open("top", &json(&[card(1, "Первая", "Inbox", &extra[0]), card(2, "Вторая", "Inbox", &extra[1])]), None);
        k.size(1100, 700);
        k.focus_board();
        k.select(&id(1));
        let p = k.panel();
        // верх описания на виду
        let at_top = || inputs(&k.app.window).iter().any(|(t, r)| t.starts_with("Начало") && r.y >= p.y + 20.0 && r.y <= p.bottom());
        assert!(at_top(), "проверка сама: описание вверху панели");
        for _ in 0..6 {
            k.w().dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(p.x + p.w / 2.0, p.y + p.h / 2.0),
                delta_x: 0.0,
                delta_y: -120.0,
            });
            settle();
        }
        assert!(!at_top(), "проверка сама: панель прокручена");
        k.app.window.invoke_set_priority(2);
        settle();
        assert_eq!(k.app.window.get_panel().priority_level, 2, "проверка сама: панель показана заново");
        assert!(!at_top(), "{what}: та же карточка — место в панели прежнее");
        k.focus_board();
        k.key(Key::DownArrow);
        assert_eq!(k.selected(), id(2), "проверка сама: выбрана вторая");
        settle();
        if !at_top() {
            wrong.push(what);
        }
    }
    assert!(wrong.is_empty(), "у другой карточки начала не видно, длинное — {wrong:?}");
}

/// Щелчок по пустому месту панели — из поля на доску, как щелчок по самой доске.
fn a_click_on_the_empty_panel_leaves_the_field(_: &Jobs) {
    let k = open("blank", &json(&[full("")]), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let (x, y) = input_with(&k.app.window, "Не печатает с утра").centre();
    click_at(k.w(), x, y);
    let p = k.panel();
    click_at(k.w(), p.x + p.w / 2.0, p.bottom() - 120.0);
    k.key("n");
    assert!(k.app.capture.window().is_visible(), "N — быстрое добавление, а не буква в описании");
}

/// Кнопка нажата с клавиатуры и ушла вместе со строкой — клавиши доски живы; так же и после «Удалить» под вопросом.
fn keys_live_on_after_the_pressed_button_is_gone(_: &Jobs) {
    let note = format!(r#", "Notes": [{{"Id": "{}", "Text": "позвонить"}}]"#, id(77));
    let k = open("note-gone", &json(&[full(&note)]), None);
    k.size(1100, 1200);
    k.select(&id(1));
    let (x, y) = input_with(&k.app.window, "позвонить").centre();
    click_at(k.w(), x, y);
    k.key(Key::Tab);
    k.key(Key::Return);
    assert!(saved_card(&k).notes.is_empty(), "проверка сама: Tab — на крестик, Enter удалил заметку");
    k.key("n");
    assert!(k.app.capture.window().is_visible(), "N после удаления заметки");

    let k = open("card-gone", &json(&[full("")]), None);
    k.select(&id(1));
    let (x, y) = input_with(&k.app.window, "Не печатает с утра").centre();
    click_at(k.w(), x, y);
    k.app.window.invoke_delete_card();
    click(k.w(), &k.app.window, "Удалить", Role::Button);
    assert_eq!(k.column(0).len(), 0, "проверка сама: карточка удалена");
    settle();
    k.key("n");
    assert!(k.app.capture.window().is_visible(), "N после удаления карточки");
}

/// Вопрос: Enter — «Удалить» (как `IsDefault` у C#), Esc — «Отмена».
fn enter_and_esc_answer_the_question(_: &Jobs) {
    for (press, left) in [(Key::Escape, 1), (Key::Return, 0)] {
        let k = open("answer", &json(&[full("")]), None);
        k.select(&id(1));
        k.focus_board();
        k.app.window.invoke_delete_card();
        assert!(k.app.window.get_dialog_open(), "проверка сама: вопрос задан");
        k.key(press);
        assert!(!k.app.window.get_dialog_open());
        assert_eq!(k.column(0).len(), left);
    }
}

/// Под вопросом поле, где был курсор, букв не получает; «Отмена» с клавиатуры — и доска снова слышит клавиши.
fn a_question_takes_the_keys_and_gives_them_back(_: &Jobs) {
    let k = open("under", &json(&[full("")]), None);
    k.select(&id(1));
    let (x, y) = input_with(&k.app.window, "Не печатает с утра").centre();
    click_at(k.w(), x, y);
    k.app.window.invoke_delete_card();
    settle();
    k.key("щ");
    assert_eq!(k.app.window.get_description_text(), "Не печатает с утра", "под вопросом в поле не печатается");
    let cancel = || find(&k.app.window, "Отмена", Role::Button);
    assert_eq!(cancel().len(), 1, "проверка сама: вопрос на экране");
    // Tab ходит по кнопкам вопроса: Enter — ответ на вопрос
    k.key(Key::Tab);
    k.key(Key::Tab);
    k.key(Key::Return);
    settle();
    assert!(!k.app.window.get_dialog_open(), "кнопка с клавиатуры нажата");
    k.key("n");
    assert!(k.app.capture.window().is_visible(), "N после ответа с клавиатуры");
}

/// ↗ на карточке — для мыши: Tab из панели кнопок не идёт через сотню карточек.
fn tab_does_not_walk_through_the_cards(_: &Jobs) {
    let cards: Vec<String> = (1..=5).map(|n| card(n, &format!("Заявка {n}"), "Inbox", &format!(r#", "Url": "{URL}""#))).collect();
    let k = open("tab-cards", &json(&cards), None);
    let opened = std::rc::Rc::new(std::cell::RefCell::new(0));
    let sink = opened.clone();
    k.app.use_opener(move |_| *sink.borrow_mut() += 1);
    click(k.w(), &k.app.window, "Поиск по доске", Role::TextInput);
    for n in 1..=12 {
        k.key(Key::Tab);
        // первые восемь — панель кнопок («Настройки» — восьмая), дальше Enter нажал бы ↗ карточки, стой на ней фокус
        if n > 8 {
            k.key(Key::Return);
        }
    }
    assert_eq!(*opened.borrow(), 0, "Tab не останавливается на ↗ карточек");
}

/// Длинная ссылка обрезается своим полем: ни на ↗, ни правее неё ничего не нарисовано.
fn a_long_link_stays_in_its_field(_: &Jobs) {
    let shot = |name: &str, tail: &str| {
        let url = format!("https://hd.example/{tail}");
        let k = open(
            &format!("long-{name}"),
            &json(&[card(1, "Принтер", "Inbox", &format!(r#", "IntraserviceId": 702180, "Url": "{url}""#))]),
            None,
        );
        k.select(&id(1));
        let r = place(&k.app.window, "Открыть заявку в браузере", Role::Button);
        (r, k.screen(), k.panel())
    };
    let ((r, short, panel), (at, long, _)) = (shot("short", "1"), shot("long", &"x".repeat(90)));
    assert_eq!(r, at, "проверка сама: кнопка на том же месте");
    for y in r.y as usize..r.bottom() as usize {
        for x in r.x as usize..panel.right() as usize {
            assert_eq!(short.at(x as f32, y as f32), long.at(x as f32, y as f32), "точка {x}, {y}: ссылка вышла за поле");
        }
    }
}

/// Панель ушла вместе с полем, где был фокус, — клавиши доски живы: N открывает быстрое добавление.
fn keys_live_on_after_the_panel_is_gone(_: &Jobs) {
    let closed = |name: &str, width: u32, close: &dyn Fn(&Kit)| {
        let k = open(name, &json(&[full("")]), None);
        k.size(width, 720);
        k.select(&id(1));
        let (x, y) = input_with(&k.app.window, "Не печатает с утра").centre();
        click_at(k.w(), x, y);
        close(&k);
        assert!(!k.app.window.get_panel_open(), "{name}: панель закрыта");
        k.key("n");
        assert!(k.app.capture.window().is_visible(), "{name}: N после закрытия панели");
    };
    closed("focus-cross", 1100, &|k| click(k.w(), &k.app.window, "Закрыть панель", Role::Button));
    closed("focus-scrim", 1000, &|k| click_at(k.w(), 200.0, 600.0));
    closed("focus-esc", 1100, &|k| {
        k.key(Key::Escape);
        k.key(Key::Escape);
    });
}

/// В узкой колонке подпись «Готово» — глаз: он показывает старые так же, как подпись.
fn the_eye_of_a_narrow_column_shows_the_old_ones(_: &Jobs) {
    let old = card(9, "Старое", "Done", r#", "CompletedAt": "2025-01-01T00:00:00+03:00""#);
    let k = open("eye", &json(&[full(""), old]), None);
    k.select(&id(1));
    assert!(k.col("Готово").w < 200.0, "проверка сама: колонка узкая");
    assert_eq!(k.column(3).len(), 0);
    click(k.w(), &k.app.window, "скрыты >7 д", Role::Button);
    assert_eq!(k.column(3), [id(9)], "старые показаны");
    click(k.w(), &k.app.window, "видны все", Role::Button);
    assert_eq!(k.column(3).len(), 0, "и снова скрыты");
}

/// ↑ к карточке выше видимого подводит её, а дальше колонку крутит человек: колесо никто не возвращает.
fn the_column_follows_an_arrow_once(_: &Jobs) {
    let cards: Vec<String> = (1..=30).map(|n| card(n, &format!("Заявка {n}"), "Inbox", "")).collect();
    let k = open("reveal", &json(&cards), None);
    let seen = |n: u32| !find(&k.app.window, &format!("Заявка {n}"), Role::ListItem).is_empty();
    let whole = |n: u32| {
        let col = k.col("Входящие");
        find(&k.app.window, &format!("Заявка {n}"), Role::ListItem)
            .iter()
            .map(rect)
            .any(|c| c.y >= col.y + 24.0 && c.bottom() <= col.bottom())
    };
    k.select(&id(1));
    k.focus_board();
    k.select(&id(1));
    k.key(Key::End);
    settle();
    assert!(whole(30) && !seen(14), "проверка сама: колонка внизу");
    k.select(&id(15));
    k.key(Key::UpArrow);
    settle();
    assert_eq!(k.selected(), id(14));
    assert!(whole(14), "карточка выше видимого подведена целиком");
    let c = k.col("Входящие");
    let position = LogicalPosition::new(c.x + 50.0, c.y + 300.0);
    move_to(k.w(), position.x, position.y);
    k.w().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: 5000.0 });
    settle();
    settle();
    assert!(whole(1) && !seen(14), "колесо увело колонку от выбранной, и она там и осталась");
}

// ---------- цвета ----------

fn ago(days: i64) -> String {
    format!(r#", "StatusChangedAt": "{}""#, (ticketboard::clock::now() - chrono::Duration::days(days)).to_rfc3339())
}

/// Цвет заливки пилюли: слева от её текста.
fn pill(k: &Kit, text: &str, inside: Rect) -> (u8, u8, u8) {
    let r = find(&k.app.window, text, Role::Text)
        .iter()
        .map(rect)
        .find(|r| inside.holds(r.x, r.y))
        .unwrap_or_else(|| panic!("нет «{text}» в {inside:?}"));
    k.screen().at(r.x - 3.0, r.centre().1)
}

fn close_to(a: (u8, u8, u8), b: (u8, u8, u8)) -> bool {
    a.0.abs_diff(b.0) < 6 && a.1.abs_diff(b.1) < 6 && a.2.abs_diff(b.2) < 6
}

const YELLOW: (u8, u8, u8) = (0xff, 0xf4, 0xce);
const PINK: (u8, u8, u8) = (0xfd, 0xe7, 0xe9);

/// Порог 3 дня: два — жёлтый бейдж, три и больше — красный и красная рамка; «Готово» не подсвечивается.
fn age_and_priority_have_their_colours(_: &Jobs) {
    let cards = [
        card(1, "Новая", "Inbox", &format!(r#", "Priority": "Low"{}"#, ago(0))),
        card(2, "Вчерашняя", "InProgress", &format!(r#", "Priority": "Mid"{}"#, ago(2))),
        card(3, "Застряла", "Waiting", &format!(r#", "Priority": "High"{}"#, ago(4))),
        card(
            4,
            "Сделана",
            "Done",
            &format!(r#", "Priority": "Low", "CompletedAt": "{}"{}"#, ticketboard::clock::now().to_rfc3339(), ago(4)),
        ),
    ];
    let k = open("colours", &json(&cards), None);
    let red = |c: (u8, u8, u8)| c.0 > 170 && c.1 < 90 && c.2 < 90;
    for (title, age, priority, age_fill, priority_fill, stuck) in [
        ("Новая", "сегодня", "Низкий", None, None, false),
        ("Вчерашняя", "2 д", "Средний", Some(YELLOW), Some(YELLOW), false),
        ("Застряла", "4 д", "Высокий", Some(PINK), Some(PINK), true),
        ("Сделана", "4 д", "Низкий", None, None, false),
    ] {
        let r = k.card(title);
        let frame = k.screen().at(r.x, r.centre().1);
        assert_eq!(red(frame), stuck, "«{title}»: рамка {frame:?}");
        for (text, fill) in [(age, age_fill), (priority, priority_fill)] {
            let got = pill(&k, text, r);
            match fill {
                Some(want) => assert!(close_to(got, want), "«{title}», «{text}»: {got:?} вместо {want:?}"),
                None => assert!(!close_to(got, YELLOW) && !close_to(got, PINK), "«{title}», «{text}» — нейтральный: {got:?}"),
            }
        }
    }
    // выбранная — рамкой акцента, и «застряла» тоже
    k.select(&id(3));
    let r = k.card("Застряла");
    let frame = k.screen().at(r.x + r.w / 2.0, r.y);
    assert!(close_to(frame, ACCENT), "у выбранной рамка — акцент: {frame:?}");
}

fn only_an_overloaded_column_is_yellow_and_says_so(_: &Jobs) {
    let cards: Vec<String> = (1..=8).map(|n| card(n, &format!("Заявка {n}"), if n <= 3 { "InProgress" } else { "Inbox" }, "")).collect();
    for (limit, over) in [(3, false), (2, true)] {
        let k = open(&format!("overload-{limit}"), &json(&cards), Some(&format!(r#"{{"WipLimit": {limit}}}"#)));
        let (work, inbox) = (k.col("В работе"), k.col("Входящие"));
        let got = pill(&k, "3", work);
        assert_eq!(close_to(got, YELLOW), over, "лимит {limit}: счётчик {got:?}");
        assert!(!close_to(pill(&k, "5", inbox), YELLOW), "«Входящие» без лимита");
        let said = look::named(&k.app.window, "перегруз");
        assert_eq!(!said.is_empty(), over, "лимит {limit}: «перегруз»");
        assert!(said.iter().map(rect).all(|r| work.holds(r.x, r.y)), "и только в «В работе»");
    }
}

// ---------- перенос мышью ----------

/// Нести карточку `from` в точку, не отпуская.
fn carry(k: &Kit, from: &str, to: (f32, f32)) {
    let f = k.card(from).centre();
    move_to(k.w(), f.0, f.1);
    button(k.w(), f.0, f.1, PointerEventButton::Left, true);
    for p in [(f.0 + 10.0, f.1 + 5.0), ((f.0 + to.0) / 2.0, (f.1 + to.1) / 2.0), to, to] {
        move_to(k.w(), p.0, p.1);
    }
}

fn drop_at(k: &Kit, (x, y): (f32, f32)) {
    button(k.w(), x, y, PointerEventButton::Left, false);
}

fn three() -> String {
    json(&[card(1, "a", "Inbox", ""), card(2, "b", "InProgress", ""), card(3, "c", "InProgress", "")])
}

/// Линия — там, куда карточка встанет: над второй — перед ней, под второй — за ней; подсвечена вся колонка под мышью и только она.
fn the_line_shows_where_the_card_will_stand(_: &Jobs) {
    for (share, dy, expected) in [(0.25, -4.0, [2, 1, 3]), (0.8, 4.0, [2, 3, 1])] {
        let k = open("line", &three(), None);
        let (c, other) = (k.card("c"), k.col("Ждёт ответа"));
        let to = (c.right() - 10.0, c.y + c.h * share);
        let quiet = k.screen();
        carry(&k, "a", to);
        let screen = k.screen();
        let y = if dy < 0.0 { c.y + dy } else { c.bottom() + dy };
        assert!(close_to(screen.at(c.x + 12.0, y), ACCENT), "линия у края карточки: {:?}", screen.at(c.x + 12.0, y));
        let opposite = if dy < 0.0 { c.bottom() + 4.0 } else { c.y - 4.0 };
        assert!(!close_to(screen.at(c.x + 12.0, opposite), ACCENT), "и только у этого края");
        let low = |r: Rect| (r.x + 20.0, r.bottom() - 20.0);
        let work = low(k.col("В работе"));
        assert_ne!(screen.at(work.0, work.1), quiet.at(work.0, work.1), "колонка под мышью подсвечена");
        let still = low(other);
        assert_eq!(screen.at(still.0, still.1), quiet.at(still.0, still.1), "соседняя — нет");
        drop_at(&k, to);
        assert_eq!(k.column(1), expected.map(id), "и встала туда же");
        let after = k.screen();
        assert_eq!(after.at(work.0, work.1), quiet.at(work.0, work.1), "после переноса подсветки нет");
    }
}

/// Перед первой карточкой линия тоже видна — у верхнего края списка её ничто не срезает.
fn the_line_above_the_first_card_is_seen(_: &Jobs) {
    let k = open("line-first", &three(), None);
    let b = k.card("b");
    carry(&k, "a", (b.right() - 10.0, b.y + b.h * 0.2));
    assert!(close_to(k.screen().at(b.x + 12.0, b.y - 4.0), ACCENT), "линия над первой: {:?}", k.screen().at(b.x + 12.0, b.y - 4.0));
}

/// У края длинной колонки карточку держат — список едет сам, как у C#; место под ней — то, что приехало.
fn a_long_column_scrolls_under_a_carried_card(_: &Jobs) {
    let mut cards: Vec<String> = (1..=14).map(|n| card(n, &format!("Заявка {n}"), "InProgress", "")).collect();
    cards.push(card(40, "Новая", "Inbox", ""));
    let k = open("edge", &json(&cards), None);
    let col = k.col("В работе");
    let seen = |n: u32| !find(&k.app.window, &format!("Заявка {n}"), Role::ListItem).is_empty();
    assert!(!seen(14), "проверка сама: конец колонки не виден");
    let edge = (col.right() - 10.0, col.bottom() - 6.0);
    carry(&k, "Новая", edge);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !seen(14) && std::time::Instant::now() < until {
        settle();
    }
    assert!(seen(14), "внизу колонки список доехал до последней");
    let top = (edge.0, col.y + 40.0);
    move_to(k.w(), top.0, top.1);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !seen(1) && std::time::Instant::now() < until {
        settle();
    }
    assert!(seen(1), "вверху — до первой");
    drop_at(&k, top);
    assert!(k.column(1).iter().position(|i| *i == id(40)).is_some_and(|i| i < 2), "и карточка встала наверху: {:?}", &k.column(1)[..3]);
}

/// Колесо над затемнением и над панелью доску под ними не крутит.
fn the_wheel_over_the_scrim_does_not_move_the_board(_: &Jobs) {
    let cards: Vec<String> = (1..=30).map(|n| card(n, &format!("Заявка {n}"), "Inbox", "")).collect();
    let k = open("wheel", &json(&cards), None);
    k.size(1000, 720);
    k.select(&id(1));
    let before = k.card("Заявка 2");
    for (x, y) in [(150.0, 400.0), (k.panel().x + 40.0, k.panel().y + 20.0)] {
        move_to(k.w(), x, y);
        k.w().dispatch_event(WindowEvent::PointerScrolled { position: LogicalPosition::new(x, y), delta_x: 0.0, delta_y: -120.0 });
        settle();
        assert_eq!(k.card("Заявка 2"), before, "колесо в {x}, {y}");
    }
}

fn a_drop_between_cards_or_on_the_header_finds_its_place(_: &Jobs) {
    let k = open("gap", &three(), None);
    let (b, c) = (k.card("b"), k.card("c"));
    assert!(c.y - b.bottom() > 5.0, "проверка сама: между карточками просвет");
    let gap = (c.right() - 10.0, (b.bottom() + c.y) / 2.0);
    carry(&k, "a", gap);
    drop_at(&k, gap);
    assert_eq!(k.column(1), [2, 1, 3].map(id), "в просвет — между ними");
    let k = open("header", &three(), None);
    let col = k.col("В работе");
    let header = (col.right() - 10.0, col.y + 10.0);
    carry(&k, "a", header);
    drop_at(&k, header);
    assert_eq!(k.column(1), [1, 2, 3].map(id), "на шапку — первой");
}

// ---------- доска только для чтения и клавиатура ----------

fn a_read_only_board_disables_what_would_write(_: &Jobs) {
    let dir = folder("ro-controls");
    std::fs::write(dir.join("tickets.json"), json(&[full("")])).unwrap();
    let k = launch(&dir, false, 1100, 1000);
    k.select(&id(1));
    for name in ["Новая заявка", "Импорт моих заявок", "Обновить статусы (F5)", "Удалить с доски"]
    {
        assert_eq!(one(&k.app.window, name, Role::Button).accessible_enabled(), Some(false), "«{name}»");
    }
    for name in ["Низкий", "Средний", "Высокий"] {
        assert_eq!(one(&k.app.window, name, Role::RadioButton).accessible_enabled(), Some(false), "«{name}»");
    }
    assert_eq!(one(&k.app.window, "Колонка карточки", Role::Combobox).accessible_enabled(), Some(false));
    for name in ["Поиск заявок", "Настройки", "Закрыть панель"] {
        assert_eq!(one(&k.app.window, name, Role::Button).accessible_enabled(), Some(true), "«{name}» — и без записи");
    }
    let (x, y) = input_with(&k.app.window, "Не печатает с утра").centre();
    click_at(k.w(), x, y);
    k.key("щ");
    assert_eq!(k.app.window.get_description_text(), "Не печатает с утра", "в описание не печатается");
}

/// Tab ходит и по кнопкам-значкам, пробел и Enter нажимают: из поиска — Tab до «Настроек».
fn icon_buttons_work_from_the_keyboard(_: &Jobs) {
    for press in [Key::Space, Key::Return] {
        let k = open("tab", &json(&[full("")]), None);
        click(k.w(), &k.app.window, "Поиск по доске", Role::TextInput);
        for _ in 0..9 {
            key(k.w(), Key::Tab, false);
        }
        assert!(!k.app.settings.window().is_visible());
        k.key(press);
        assert!(
            k.app.settings.window().is_visible(),
            "поиск → приоритет → «Найти везде» → «+ Заявка» → «Поиск заявок» → импорт → F5 → «База знаний» → «Настройки»"
        );
    }
}

#[test]
fn what_the_board_and_its_panel_do() {
    let sections: &[Section] = &[
        ("поля панели: набранное — в своё поле и в файл", typed_text_goes_to_its_own_field_and_is_saved),
        ("заметка по Enter", a_note_is_added_by_enter_and_the_box_is_empty_again),
        ("список колонок", the_status_list_moves_the_card_to_the_named_column),
        ("список приоритетов", the_priority_list_shows_the_named_priority),
        ("строка — своё поле", every_row_shows_its_own_field),
        ("строка — только при своём поле", a_row_appears_only_for_its_own_field),
        ("«внутр.» — у внутреннего", only_an_internal_comment_is_marked),
        ("крестик поиска", the_cross_clears_the_search_and_brings_the_cards_back),
        ("поиск: щелчок куда угодно в поле", the_whole_search_box_takes_the_click),
        ("клавиши сразу после запуска", the_board_hears_keys_from_the_start),
        ("фокус переживает перерисовку панели", a_redrawn_panel_keeps_the_text_in_focus),
        ("щелчок по пустому месту панели", a_click_on_the_empty_panel_leaves_the_field),
        ("клавиши после ушедшей кнопки", keys_live_on_after_the_pressed_button_is_gone),
        ("Enter и Esc под вопросом", enter_and_esc_answer_the_question),
        ("другая карточка без чужого выделения", another_card_does_not_inherit_the_selection),
        ("другая карточка — с начала", another_card_is_shown_from_its_top),
        ("та же карточка клавиш не отбирает", the_same_card_shown_again_does_not_take_the_keys),
        ("вопрос берёт и возвращает клавиши", a_question_takes_the_keys_and_gives_them_back),
        ("Tab мимо карточек", tab_does_not_walk_through_the_cards),
        ("длинная ссылка", a_long_link_stays_in_its_field),
        ("клавиши после закрытия панели", keys_live_on_after_the_panel_is_gone),
        ("глаз узкой колонки", the_eye_of_a_narrow_column_shows_the_old_ones),
        ("колонка идёт за стрелкой один раз", the_column_follows_an_arrow_once),
        ("цвета возраста и приоритета", age_and_priority_have_their_colours),
        ("перегруз", only_an_overloaded_column_is_yellow_and_says_so),
        ("линия вставки", the_line_shows_where_the_card_will_stand),
        ("линия над первой", the_line_above_the_first_card_is_seen),
        ("колонка едет под карточкой", a_long_column_scrolls_under_a_carried_card),
        ("колесо над затемнением", the_wheel_over_the_scrim_does_not_move_the_board),
        ("в просвет и на шапку", a_drop_between_cards_or_on_the_header_finds_its_place),
        ("только чтение", a_read_only_board_disables_what_would_write),
        ("кнопки с клавиатуры", icon_buttons_work_from_the_keyboard),
    ];
    run_sections(sections);
}
