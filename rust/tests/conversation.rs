//! Переписка в панели (карточка Б2-1): события истории → строки (`MainViewModel.ToRows`) — таблица сверки, ответы пишет код
//! C#: порядок (свежие сверху, устойчиво, без даты — в конец), чип статуса только при смене, автор «—», внутренняя запись,
//! пустой и пробельный комментарий — не текст.

mod common;

use chrono::DateTime;
use ticketboard::conversation::{Row, to_rows};
use ticketboard::intraservice::Event;

const EVENT: char = '\u{1E}';
const FIELD: char = '\u{1F}';

/// Входы таблицы: записи через U+001E, поля через U+001F (дата ISO с поясом или пусто, автор, статус, комментарий (пусто —
/// нет), публичный true/false/пусто); «-» — записей нет.
fn events_of(cell: &str) -> Vec<Event> {
    if cell == "-" {
        return Vec::new();
    }
    cell.split(EVENT)
        .map(|e| {
            let f: Vec<&str> = e.split(FIELD).collect();
            assert_eq!(f.len(), 5, "запись таблицы: {e:?}");
            Event {
                date: (!f[0].is_empty()).then(|| DateTime::parse_from_rfc3339(f[0]).expect(f[0])),
                author: f[1].to_string(),
                status: f[2].to_string(),
                comment: (!f[3].is_empty()).then(|| f[3].to_string()),
                is_public: (!f[4].is_empty()).then(|| f[4] == "true"),
                ..Event::default()
            }
        })
        .collect()
}

/// Строки в том же виде: автор, дата ISO (пояс записи, без долей секунды) или пусто, текст или пусто, внутренняя, чип.
fn show(rows: &[Row]) -> String {
    rows.iter()
        .map(|r| {
            [
                r.author.clone(),
                r.date.map_or(String::new(), |d| d.format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
                r.text.clone().unwrap_or_default(),
                r.internal.to_string(),
                r.status.clone().unwrap_or_default(),
            ]
            .join(&FIELD.to_string())
        })
        .collect::<Vec<_>>()
        .join(&EVENT.to_string())
}

#[test]
fn conversation_rows_agree_with_csharp_on_every_table_row() {
    let wrong = common::parity_mismatches("conversation-rows", |c| show(&to_rows(&events_of(&c[0]))));
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn the_table_keeps_the_hard_cases() {
    // страж таблицы: строки, на которых ломается самый простой перенос, не пропали (равные даты, без даты, пробельные знаки)
    let rows = common::parity("conversation-rows");
    let any = |f: &dyn Fn(&str) -> bool| rows.iter().any(|(_, c)| f(&c[0]));
    assert!(any(&|c| c == "-"), "пустая лента");
    assert!(any(&|c| c.contains(&format!("{EVENT}{FIELD}")) || c.starts_with(FIELD)), "запись без даты");
    assert!(any(&|c| c.contains('\u{A0}')) && any(&|c| c.contains('\u{200B}')), "пробельные и непробельные знаки в комментарии");
    assert!(rows.len() >= 20, "строк в таблице: {}", rows.len());
}
