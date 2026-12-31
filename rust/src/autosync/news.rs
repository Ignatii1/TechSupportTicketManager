//! Что автообновление говорит человеку (`NotifyChanges`, `Lines`, `Titles`, `Handovers`, `WhoNow`, `CommentLines`,
//! `OneLine`, `ShowAutoSyncState`): одно уведомление на заход и строка в заголовке доски.

use super::{Memory, News};
use crate::board::{Board, Columns, Status, Ticket};
use crate::intraservice::{Event, User};
use crate::refresh::waits_to_move;
use crate::rules::{ClosedNames, same_name};

/// Что сделать по щелчку на уведомлении: спросить, как F5, о закрытых (ключи и закрытые названия того захода) или
/// показать карточку (выбрать, открыть панель).
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    MoveClosed(Vec<String>, ClosedNames),
    Reveal(String),
}

/// Уведомление: заголовок, текст и действие по щелчку.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub title: String,
    pub text: String,
    pub click: Option<Click>,
}

/// Одно уведомление на заход (`NotifyChanges`): разделы по важности щелчка — закрытые, ответы инициаторов, новые
/// комментарии, снова открытые, переданные, новые; один раздел — его заголовок (для одной заявки — свой), несколько —
/// «Заявки — …» из кратких; щелчок — первое действие по порядку разделов. Новостей нет — None. Карточку, которой уже нет
/// на доске, пропускает. `closed` — закрытые названия захода (для щелчка по закрытым); `me` — себя в «кто теперь» не называем.
pub fn note(news: &News, board: &Board, closed: &ClosedNames, me: Option<&User>, columns: &Columns) -> Option<Note> {
    let sections = sections(news, board, closed, me, columns);
    if sections.is_empty() {
        return None;
    }

    let title = if sections.len() == 1 {
        let s = &sections[0];
        if s.count == 1 { s.one.clone() } else { s.many.clone() }
    } else {
        format!("Заявки — {}", sections.iter().map(|s| s.short.as_str()).collect::<Vec<_>>().join(" · "))
    };
    let text = sections.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
    let click = sections.into_iter().find_map(|s| s.click);
    Some(Note { title, text, click })
}

/// Раздел уведомления: сколько в нём, заголовок для одной заявки и для нескольких, кратко — в общий заголовок, текст и щелчок.
struct Section {
    count: usize,
    one: String,
    many: String,
    short: String,
    text: String,
    click: Option<Click>,
}

/// Разделы по важности щелчка; пустых нет.
fn sections(news: &News, board: &Board, closed: &ClosedNames, me: Option<&User>, columns: &Columns) -> Vec<Section> {
    let found = |keys: &[String]| -> Vec<&Ticket> { keys.iter().filter_map(|k| board.find(k)).collect() };
    let with_comments = |list| with_comments(board, list);
    let mut sections: Vec<Section> = Vec::new();

    let list = found(&news.closed);
    if !list.is_empty() {
        let n = list.len();
        let keys = list.iter().map(|t| t.id.clone()).collect();
        sections.push(Section {
            count: n,
            one: "Заявка закрыта в Интрасервисе".into(),
            many: format!("Закрыты в Интрасервисе: {n}"),
            short: format!("закрыты: {n}"),
            text: format!("Щёлкните, чтобы перенести в «{}»:\n{}", columns.title(Status::Done), titles(&list)),
            click: Some(Click::MoveClosed(keys, closed.clone())),
        });
    }
    let list = with_comments(&news.answered);
    if !list.is_empty() {
        let n = list.len();
        sections.push(Section {
            count: n,
            one: format!("Ответ инициатора в {}", list[0].0.number()),
            many: format!("Ответили инициаторы: {n}"),
            short: format!("ответили: {n}"),
            text: format!("Снова {}:\n{}", columns.within(Status::InProgress, "«В работе»"), comment_lines(&list)),
            click: Some(Click::Reveal(list[0].0.id.clone())),
        });
    }
    let list = with_comments(&news.commented);
    if !list.is_empty() {
        let n = list.len();
        sections.push(Section {
            count: n,
            one: format!("Новый комментарий в {}", list[0].0.number()),
            many: format!("Новые комментарии в заявках: {n}"),
            short: format!("с комментариями: {n}"),
            text: comment_lines(&list),
            click: Some(Click::Reveal(list[0].0.id.clone())),
        });
    }
    let list = found(&news.reopened);
    if !list.is_empty() {
        let n = list.len();
        sections.push(Section {
            count: n,
            one: "Заявку открыли снова".into(),
            many: format!("Открыты снова: {n}"),
            short: format!("открыты снова: {n}"),
            text: format!("Снова {}:\n{}", columns.within(Status::Inbox, "во «Входящих»"), titles(&list)),
            click: Some(Click::Reveal(list[0].id.clone())),
        });
    }
    let list = found(&news.reassigned);
    if !list.is_empty() {
        let n = list.len();
        sections.push(Section {
            count: n,
            one: "Заявка больше не на вас".into(),
            many: format!("Больше не на вас: {n}"),
            short: format!("не на вас: {n}"),
            text: lines(&list, |t| {
                format!(
                    "{} {} → теперь: {}",
                    t.number(),
                    one_line(&t.title, 40),
                    who_now(t.executors.as_deref(), t.executor_group.as_deref(), me)
                )
            }),
            click: Some(Click::Reveal(list[0].id.clone())),
        });
    }
    let list = found(&news.added);
    if !list.is_empty() {
        let n = list.len();
        let prefix = if sections.is_empty() { "" } else { "Новые: " };
        sections.push(Section {
            count: n,
            one: "Новая заявка на вас".into(),
            many: format!("Новые заявки на вас: {n}"),
            short: format!("новые: {n}"),
            text: format!("{prefix}{}", titles(&list)),
            click: (n == 1).then(|| Click::Reveal(list[0].id.clone())),
        });
    }
    sections
}

/// Карточки с их самым свежим комментарием; пропавших с доски и без комментариев нет.
fn with_comments<'a>(board: &'a Board, list: &'a [(String, Vec<Event>)]) -> Vec<(&'a Ticket, &'a Event)> {
    list.iter().filter_map(|(k, evs)| Some((board.find(k)?, evs.first()?))).collect()
}

/// «#123 Название».
fn titles(list: &[&Ticket]) -> String {
    lines(list, |t| format!("{} {}", t.number(), one_line(&t.title, 60)))
}

/// «#123 Автор: первый комментарий» — самый свежий новый комментарий каждой заявки.
fn comment_lines(list: &[(&Ticket, &Event)]) -> String {
    lines(list, |(t, e)| format!("{} {}: {}", t.number(), e.author, one_line(e.comment.as_deref().unwrap_or(""), 80)))
}

/// До трёх строк и «…и ещё N» (`Lines`): у Windows под весь текст уведомления 255 знаков.
pub fn lines<T>(list: &[T], line: impl Fn(&T) -> String) -> String {
    let shown: Vec<String> = list.iter().take(3).map(&line).collect();
    let more = if list.len() > 3 { format!("\n…и ещё {}", list.len() - 3) } else { String::new() };
    shown.join("\n") + &more
}

/// Кто теперь на заявке (`WhoNow`): исполнители (и группа в скобках), а без них — группа; себя не называем; никого — «—».
pub fn who_now(executors: Option<&str>, group: Option<&str>, me: Option<&User>) -> String {
    let others: Vec<&str> =
        executors.unwrap_or("").split(',').map(str::trim).filter(|n| !n.is_empty() && me.is_none_or(|m| !same_name(n, &m.name))).collect();
    let group = group.filter(|g| !g.trim().is_empty()).map(|g| format!("группа «{g}»"));
    match (others.is_empty(), group) {
        (false, Some(g)) => format!("{} ({g})", others.join(", ")),
        (false, None) => others.join(", "),
        (true, Some(g)) => g,
        (true, None) => "—".into(),
    }
}

/// Текст одной строкой, не длиннее `max` (`OneLine`): пробелы и переводы строк подряд — один пробел; длиннее — первые `max`
/// единиц UTF-16 и «…». Знак, что не влезает целиком, уходит весь (у C# половина пары — отличие сознательное).
pub fn one_line(s: &str, max: usize) -> String {
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.encode_utf16().count() <= max {
        return line;
    }
    let mut used = 0;
    let mut cut = String::new();
    for c in line.chars() {
        used += c.len_utf16();
        if used > max {
            break;
        }
        cut.push(c);
    }
    cut + "…"
}

/// Строка в заголовке доски (`ShowAutoSyncState`): «обновлено ЧЧ:ММ» и, если карточки закрыты в Интрасервисе и не в
/// «Готово» (`refresh::closed_to_move` по закрытым названиям захода), « · закрыты в Интрасервисе: N — F5»; последний заход
/// не удался — «не удалось обновить»; заходов ещё не было — пусто.
pub fn state_line(memory: &Memory, board: &Board) -> String {
    if memory.failed {
        return "не удалось обновить".into();
    }
    let Some(at) = memory.synced_at else { return String::new() };
    let waiting = board.all().filter(|t| t.intraservice_id.is_some() && waits_to_move(t, &memory.closed)).count();
    let tail = if waiting > 0 { format!(" · закрыты в Интрасервисе: {waiting} — F5") } else { String::new() };
    format!("обновлено {}{tail}", at.format("%H:%M"))
}
