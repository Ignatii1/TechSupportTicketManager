//! База знаний сама (1.1.0): какие карточки доски — открытые заявки для базы, текст `OPEN.md` (golden-файл — образец
//! раунда, написан руками) и два новых флажка settings.json — нет поля = включено.

use ticketboard::board::{Board, Columns, Priority, Status, Ticket, now};
use ticketboard::knowledge::{OPEN_FILE, OpenCard, open_cards, open_index};
use ticketboard::settings::{Settings, parse_settings, settings_json};

fn ticket(id: Option<i32>, title: &str, status: Status, priority: Priority, unread: i32) -> Ticket {
    let mut t = Ticket::new(now());
    t.intraservice_id = id;
    t.title = title.into();
    t.status = status;
    t.priority = priority;
    t.unread_comments = unread;
    t
}

fn card(id: i32, title: &str, status: Status, priority: Priority, unread: i32) -> OpenCard {
    OpenCard { id, title: title.into(), status, priority, unread }
}

#[test]
fn open_cards_are_the_numbered_ones_outside_done_in_board_order() {
    let board = Board::new(vec![
        ticket(Some(5), "Ждёт", Status::Waiting, Priority::Low, 0),
        ticket(Some(1), "Входящая", Status::Inbox, Priority::High, 3),
        ticket(None, "Своя заметка без номера", Status::Inbox, Priority::Mid, 0),
        ticket(Some(9), "Готова", Status::Done, Priority::Mid, 0),
        ticket(Some(2), "Вторая входящая", Status::Inbox, Priority::Mid, 0),
        ticket(Some(4), "В работе", Status::InProgress, Priority::Mid, 1),
    ]);
    assert_eq!(
        open_cards(&board),
        vec![
            card(1, "Входящая", Status::Inbox, Priority::High, 3),
            card(2, "Вторая входящая", Status::Inbox, Priority::Mid, 0),
            card(4, "В работе", Status::InProgress, Priority::Mid, 1),
            card(5, "Ждёт", Status::Waiting, Priority::Low, 0),
        ],
        "без «Готово» и без номера; колонки слева направо, в колонке — сверху вниз"
    );
    assert!(open_cards(&Board::default()).is_empty());
}

#[test]
fn the_open_index_is_the_golden_file() {
    let cards = [
        card(702180, "Не печатает принтер в бухгалтерии, 3 этаж", Status::Inbox, Priority::High, 2),
        card(702191, "[срочно]  Новый   сотрудник:\nучётная запись", Status::Inbox, Priority::Mid, 0),
        card(701990, "#картридж — жду номер модели", Status::Waiting, Priority::Low, 0),
    ];
    let path_of = |id: i32| match id {
        702180 => Some("tickets/2026-12/702180 Не печатает принтер в бухгалтерии, 3 этаж.md".to_string()),
        701990 => Some("tickets/2026-11/701990 картридж — жду номер модели.md".to_string()),
        _ => None,
    };
    let golden = include_str!("golden/open.md");
    assert_eq!(OPEN_FILE, "OPEN.md");
    let text = open_index(&cards, &Columns::default(), &path_of);
    assert!(text == golden, "OPEN.md не как образец tests/golden/open.md:\n--- вышло ---\n{text}\n--- образец ---\n{golden}");
}

#[test]
fn the_open_index_of_an_empty_board_names_every_column() {
    let text = open_index(&[], &Columns::default(), &|_| None);
    for header in ["## Входящие — 0", "## В работе — 0", "## Ждёт ответа — 0"] {
        assert!(text.contains(header), "нет «{header}»:\n{text}");
    }
    assert!(!text.contains("Готово —"), "«Готово» в списке открытых не бывает:\n{text}");
}

#[test]
fn the_new_switches_are_on_when_settings_json_has_no_fields_for_them() {
    let s = parse_settings(r#"{"IntraserviceBaseUrl": "https://hd.example.ru"}"#).unwrap();
    assert!(s.knowledge_open_tickets, "нет поля KnowledgeOpenTickets — открытые в базу включены");
    assert!(s.knowledge_git_push, "нет поля KnowledgeGitPush — отправка в GitHub включена");
    assert!(Settings::default().knowledge_open_tickets && Settings::default().knowledge_git_push, "по умолчанию — включены");
    let null = parse_settings(r#"{"KnowledgeOpenTickets": null, "KnowledgeGitPush": null}"#).unwrap();
    assert!(null.knowledge_open_tickets && null.knowledge_git_push, "null — как нет поля: включено");
}

#[test]
fn the_new_switches_are_read_and_written_after_the_csharp_fields() {
    let s = parse_settings(r#"{"KnowledgeOpenTickets": false, "KnowledgeGitPush": false, "Чужое": 7}"#).unwrap();
    assert!(!s.knowledge_open_tickets && !s.knowledge_git_push, "false читается как false");
    assert!(!s.kept.contains_key("KnowledgeOpenTickets") && !s.kept.contains_key("KnowledgeGitPush"), "свои поля — не «чужие»");
    let json = settings_json(&s);
    // порядок — по тексту: `serde_json::Value` ключи сортирует
    let at = |k: &str| json.find(&format!("\"{k}\":")).unwrap_or_else(|| panic!("нет поля {k} в {json}"));
    assert!(at("StatusOnMove") < at("KnowledgeOpenTickets"), "свои поля — после полей C#: {json}");
    assert!(at("KnowledgeOpenTickets") < at("KnowledgeGitPush"), "{json}");
    assert!(at("KnowledgeGitPush") < at("Чужое"), "незнакомые — в конце, как были: {json}");
    assert_eq!(json.matches("\"KnowledgeGitPush\":").count(), 1, "поле не записано дважды: {json}");
    let back = parse_settings(&json).unwrap();
    assert!(!back.knowledge_open_tickets && !back.knowledge_git_push, "выключенные пишутся и читаются выключенными");
    assert_eq!(back.kept.get("Чужое"), Some(&serde_json::json!(7)), "незнакомое поле не потеряно");
    let on = parse_settings(&settings_json(&Settings::default())).unwrap();
    assert!(on.knowledge_open_tickets && on.knowledge_git_push, "включённые пишутся и читаются включёнными");
}

/// Строка `OPEN.md` одной карточки с этим названием: путь файла — всегда `tickets/2026-11/5.md`.
fn line_of(title: &str) -> String {
    let cards = vec![card(5, title, Status::Inbox, Priority::Mid, 0)];
    let text = open_index(&cards, &Columns::default(), &|_| Some("tickets/2026-11/5.md".into()));
    text.lines().find(|l| l.starts_with("- ")).unwrap_or_default().to_string()
}

#[test]
fn a_title_with_a_backslash_cannot_close_the_link_and_open_a_foreign_one() {
    // F P1: тема пишется заявителем. «\]» читается как буква «\» и закрывающая скобка — ссылка кончалась на теме, а дальше шёл
    // чужой адрес. Обратная косая экранируется первой: «\» → «\\», «]» → «\]»; назначение у строки одно — файл заявки.
    assert_eq!(
        line_of("x\\](https://evil.example)"),
        "- [#5 x\\\\\\](https://evil.example)](<tickets/2026-11/5.md>) · Средний",
        "в строке одно назначение ссылки — файл заявки; чужой адрес — экранированным текстом"
    );
}

#[test]
fn a_title_in_angle_brackets_is_not_an_autolink() {
    // F P1: «<https://…>» в теме — автоссылка на чужой адрес; «<» экранируется
    assert_eq!(
        line_of("<https://evil.example>"),
        "- [#5 \\<https://evil.example>](<tickets/2026-11/5.md>) · Средний",
        "«<» экранирована — автоссылки нет"
    );
}
