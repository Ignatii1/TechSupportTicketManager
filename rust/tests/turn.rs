//! Чей ход, как его назвал разбор (1.13.0, docs/HISTORY.md «1.13.0», решения 1–2; проверки 1–10): строка «**Ход:** кто (дата)» в
//! `answers/<номер>.md`, до каких пор она верна, отметка для карточки и строки `OPEN.md`. Имена и заявки придуманы.

use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveDateTime};
use std::fmt::Debug;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticketboard::board::{Columns, Priority, Status};
use ticketboard::export::{Context, format};
use ticketboard::intraservice::{Event, Found};
use ticketboard::knowledge::{Answer, InBase, Last, Mark, Named, OpenCard, Role, Silent, Word, in_text, open_index, short_name};
use ticketboard::pages::{Turn, turn};
use ticketboard::rules::ClosedNames;

/// Строка таблицы: что за случай, что вышло, чего ждали.
type Row<T> = (String, T, T);

/// Все строки таблицы, где вышло не то, — разом: первая не прячет остальных.
#[track_caller]
fn check<T: PartialEq + Debug>(rows: impl IntoIterator<Item = Row<T>>) {
    let rows: Vec<Row<T>> = rows.into_iter().collect();
    let wrong: Vec<String> = rows
        .iter()
        .filter(|(_, got, want)| got != want)
        .map(|(what, got, want)| format!("{what}\n    вышло: {got:?}\n    ждали: {want:?}"))
        .collect();
    assert!(wrong.is_empty(), "не так {} из {}:\n  {}", wrong.len(), rows.len(), wrong.join("\n  "));
}

/// «28.12.2026 10:00» или с секундами.
fn at(text: &str) -> NaiveDateTime {
    let seconds = if text.len() > 16 { "" } else { ":00" };
    NaiveDateTime::parse_from_str(&format!("{text}{seconds}"), "%d.%m.%Y %H:%M:%S").unwrap_or_else(|e| panic!("«{text}»: {e}"))
}

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%d.%m.%Y").unwrap()
}

// ---------- строка разбора ----------

/// Имя из последней строки «Ход»; строки нет — пусто.
fn who(text: &str) -> String {
    turn(text, "").map_or_else(String::new, |t| t.who)
}

#[test]
fn the_turn_is_the_last_marked_line_wherever_it_starts() {
    let rows = [
        ("**Ход:** Петрова", "Петрова"),
        ("**Ход**: Петрова", "Петрова"),
        ("# 702180 — Принтер\n\n**Суть.** Нужен номер. **Ход:** Петрова\n\n## Что сделать\nЖдать.\n", "Петрова"),
        ("- **Ход:** Петрова", "Петрова"),
        ("> **Ход:** Петрова", "Петрова"),
        ("**Ход:** Иванов И.И.\n\nтекст\n\n**Ход:** Петрова\n\nещё текст", "Петрова"),
        // последняя — по месту, а не по тому, где стоит двоеточие
        ("**Ход**: Иванов И.И.\n**Ход:** Петрова", "Петрова"),
        ("**Ход:** Иванов И.И.\n**Ход**: Петрова", "Петрова"),
        // не отметка: без выделения, без двоеточия, другое слово
        ("**Ход:** Петрова\nХод: Иванов И.И.\n**Ход** Иванов И.И.\n**Исход:** Иванов И.И.", "Петрова"),
        ("Ход: Иванов И.И.", ""),
        ("# 702180\n\nтекст", ""),
        ("", ""),
    ];
    check(rows.map(|(text, want)| (format!("{text:?}"), who(text), want.to_string())));
}

#[test]
fn a_line_in_a_code_block_or_in_the_properties_is_not_the_turn() {
    let rows = [
        ("**Ход:** Петрова\n\n```\n**Ход:** Иванов И.И.\n```\n", "Петрова"),
        ("**Ход:** Петрова\n\n```text\n**Ход:** Иванов И.И.\n```\n", "Петрова"),
        ("**Ход:** Петрова\n\n1. Шаг\n   ```\n   **Ход:** Иванов И.И.\n   ```\n", "Петрова"),
        ("```\n**Ход:** Иванов И.И.\n```\n", ""),
        // после ограды — снова текст
        ("```\nкоманда\n```\n**Ход:** Петрова", "Петрова"),
        // «```команда```» одной строкой — не ограда
        ("```net stop spooler```\n**Ход:** Петрова", "Петрова"),
        ("---\nтип: разбор\nитог: **Ход:** Иванов И.И.\n---\n\nтекст", ""),
        ("---\nтип: разбор\n---\n\n**Ход:** Петрова", "Петрова"),
        // пример в строке кода — не отметка
        ("Последней строкой пиши `**Ход:** Иванов И.И.`", ""),
        ("Команда `net stop`. **Ход:** Петрова", "Петрова"),
        // черта посреди текста — не свойства
        ("# 702180\n\n---\n\n**Ход:** Петрова\n\n---\n\nтекст", "Петрова"),
    ];
    check(rows.map(|(text, want)| (format!("{text:?}"), who(text), want.to_string())));
}

#[test]
fn an_empty_last_line_means_the_agent_cleared_the_turn() {
    let after = |last: &str| turn(&format!("**Ход:** Иванов И.И. (27.12.2026)\n\n{last}\n"), "").map(|t| t.who);
    let cleared = [
        "**Ход:**",
        "**Ход**:",
        "**Ход:** ",
        "**Ход:** .",
        "**Ход:** . .",
        "**Ход:** (28.12.2026)",
        "**Ход:** , ждём",
        "**Ход:** —",
        "**Ход:** никто",
        "**Ход:** нет.",
        "**Ход:** Никого не ждём (28.12.2026)",
    ];
    let named = |last: &str, want: &str| (last.to_string(), after(last), Some(want.to_string()));
    check(cleared.map(|last| (last.to_string(), after(last), None)).into_iter().chain([
        named("текст", "Иванов И.И."),
        named("**Ход:** Петрова", "Петрова"),
        named("**Ход:** Никитин", "Никитин"),
        named("**Ход:** Нетребко, счёт", "Нетребко"),
    ]));
}

#[test]
fn the_name_for_the_card_ends_at_the_first_mark_and_keeps_the_dot_of_an_initial() {
    let rows = [
        ("Иванов И.И., звонок в отдел (28.12.2026)", "Иванов И.И."),
        ("Петрова: счёт, потом почта", "Петрова"),
        ("Петрова; счёт", "Петрова"),
        ("Петрова/Иванов И.И.", "Петрова"),
        ("Петрова Анна (28.12.2026)", "Петрова Анна"),
        ("Петрова (склад), звонок", "Петрова"),
        ("Петрова — счёт", "Петрова"),
        ("Петрова - счёт", "Петрова"),
        ("Петрова , счёт", "Петрова"),
        // дефис в фамилии — не тире
        ("Бок-Полевая", "Бок-Полевая"),
        ("Бок-Полевая - счёт", "Бок-Полевая"),
        ("Бок-Полевая.", "Бок-Полевая"),
        ("Петрова.", "Петрова"),
        ("Отдел закупок.", "Отдел закупок"),
        ("Иванов И.И.", "Иванов И.И."),
        ("Иванов И. И.", "Иванов И. И."),
        ("Иванов И.И. (28.12.2026).", "Иванов И.И."),
        // конец предложения — тоже конец имени
        ("Петрова. Ждём счёт.", "Петрова"),
        ("Отдел закупок. Счёт, потом почта", "Отдел закупок"),
        // точка внутри числа — не конец
        ("Отдел 4.2, счёт", "Отдел 4.2"),
        ("Петрова<br>счёт", "Петрова"),
    ];
    check(rows.map(|(line, want)| (line.to_string(), who(&format!("**Ход:** {line}")), want.to_string())));
}

#[test]
fn the_words_are_the_whole_line_without_markup() {
    let rows = [
        ("Иванов И.И., звонок в отдел (28.12.2026)", "Иванов И.И.", "Иванов И.И., звонок в отдел (28.12.2026)"),
        ("Петрова.  ", "Петрова", "Петрова."),
        ("**Петрова Анна**, *счёт* по `ERP`", "Петрова Анна", "Петрова Анна, счёт по ERP"),
        ("[[Петрова Анна]], [счёт](https://is.example/5)", "Петрова Анна", "Петрова Анна, счёт"),
        ("[[люди/Петрова|Петрова А.]], счёт", "Петрова А.", "Петрова А., счёт"),
        // карточка и OPEN.md — одна строка
        ("Петрова<br>счёт", "Петрова", "Петрова счёт"),
    ];
    check(rows.map(|(line, who, words)| {
        let got = turn(&format!("Нужен счёт. **Ход:** {line}\nдальше"), "").map(|t| (t.who, t.words));
        (line.to_string(), got, Some((who.to_string(), words.to_string())))
    }));
}

#[test]
fn the_date_is_the_last_one_in_brackets_and_an_impossible_one_is_none() {
    let rows = [
        ("**Ход:** Петрова (28.12.2026)", Some("28.12.2026")),
        ("**Ход:** Петрова (01.12.2026), напомнили (28.12.2026)", Some("28.12.2026")),
        ("**Ход:** Петрова (28.12.2026), счёт (срочно)", Some("28.12.2026")),
        ("**Ход:** Петрова (29.02.2028)", Some("29.02.2028")),
        ("**Ход:** Петрова (29.02.2027)", None),
        ("**Ход:** Петрова (01.12.2026), напомнили (31.02.2026)", None),
        ("**Ход:** Петрова", None),
        ("**Ход:** Петрова, до 28.12.2026", None),
        // дата до отметки — о другом
        ("Проверено (01.12.2026). **Ход:** Петрова", None),
    ];
    // «Петрова» — чтобы «даты нет» не спутать с «хода нет»
    check(rows.map(|(text, want)| {
        let got = turn(text, "").map(|t| (t.who, t.date));
        (text.to_string(), got, Some(("Петрова".to_string(), want.map(day))))
    }));
}

#[test]
fn the_turn_is_ours_by_a_word_or_by_my_surname() {
    const IVANOV: &str = "Иванов Иван Иванович";
    let rows = [
        ("мы", "", true),
        ("Мы, позвонить (28.12.2026)", "", true),
        ("я", "", true),
        // точка тут — конец строки, а не инициал
        ("Я.", "", true),
        ("мой", "", true),
        ("наш", "", true),
        ("за мной", "", true),
        ("За нами: ответить", "", true),
        ("ВЛАДЕЛЕЦ", "", true),
        ("мы", IVANOV, true),
        ("Иванов И.И., перезвонить", IVANOV, true),
        ("иванов", IVANOV, true),
        ("Иванов.", IVANOV, true),
        // похожие начала — чужие
        ("Яковлев", "", false),
        ("Мышкин", "", false),
        ("Нашивкин И.И.", "", false),
        ("мой коллега Петров", "", false),
        ("Иванова А.А.", IVANOV, false),
        ("Ивановский", IVANOV, false),
        // фамилия — первое слово
        ("Петров Иван", IVANOV, false),
        ("Петрова", IVANOV, false),
        // своего имени не знаем — только слова
        ("Иванов И.И.", "", false),
    ];
    check(
        rows.map(|(line, me, want)| (format!("«{line}», я — «{me}»"), turn(&format!("**Ход:** {line}"), me).map(|t| t.ours), Some(want))),
    );
}

#[test]
fn a_file_with_windows_line_ends_reads_the_same() {
    let text = "---\nитог: **Ход:** Сидоров\n---\n\n# 702180\n\nНужен номер. **Ход:** Петрова Анна, счёт (28.12.2026)\n\n```\n**Ход:** Иванов\n```\n";
    let want =
        Turn {
            who: "Петрова Анна".into(), words: "Петрова Анна, счёт (28.12.2026)".into(), ours: false, date: Some(day("28.12.2026"))
        };
    let cleared = "**Ход:** Петрова\n\n**Ход:**\n";
    check([
        ("«\\n»".to_string(), turn(text, ""), Some(want.clone())),
        ("«\\r\\n»".to_string(), turn(&text.replace('\n', "\r\n"), ""), Some(want)),
        ("«\\r\\n», ход снят".to_string(), turn(&cleared.replace('\n', "\r\n"), ""), None),
    ]);
}

// ---------- с какой минуты и до каких пор ----------

#[test]
fn the_turn_stands_since_the_file_was_written_but_not_after_the_named_day() {
    let rows = [
        ("названный день — тот же", Some("28.12.2026"), "28.12.2026 10:15", "28.12.2026 10:15"),
        ("файл приехал из git через два дня", Some("26.12.2026"), "28.12.2026 10:15", "26.12.2026 23:59:59"),
        ("сразу после полуночи", Some("27.12.2026"), "28.12.2026 00:00", "27.12.2026 23:59:59"),
        ("день ещё не настал", Some("30.12.2026"), "28.12.2026 10:15", "28.12.2026 10:15"),
        ("дня нет", None, "28.12.2026 10:15", "28.12.2026 10:15"),
    ];
    check(rows.map(|(what, date, written, since)| {
        let turn = Turn { who: "Петрова".into(), words: "Петрова, счёт".into(), ours: true, date: date.map(day) };
        let want = Named {
            who: "Петрова".into(),
            words: "Петрова, счёт".into(),
            ours: true,
            said: at(since),
            since: at(since),
            until: None,
            hand: false,
        };
        (what.to_string(), Named::of(turn, at(written)), want)
    }));
}

/// Слово этого человека в эту минуту; «без даты» — без неё.
fn said(role: Role, when: &str) -> Word {
    let since = (when != "без даты").then(|| at(when));
    Word::Said(Last { role, author: "Заявкина Анна".into(), when: when.into(), since, words: "Что решили?".into() })
}

/// Живая заявка: не закрыта, исполнитель — я.
fn alive(word: Word) -> InBase {
    InBase { file: "t/5.md".into(), word, live: true, ..InBase::default() }
}

/// Ход назван разбором: ждём Петрову.
fn waits(since: &str) -> Named {
    Named {
        who: "Петрова Анна".into(),
        words: "Петрова Анна, счёт".into(),
        ours: false,
        said: at(since),
        since: at(since),
        until: None,
        hand: false,
    }
}

/// Он же, назван 28.12 в 10:00:30, а дни считаются с моего слова.
fn moved(since: &str) -> Named {
    Named { said: at("28.12.2026 10:00:30"), ..waits(since) }
}

/// Ход назван разбором: наш.
fn ours(since: &str) -> Named {
    Named {
        who: "мы".into(), words: "мы, позвонить".into(), ours: true, said: at(since), since: at(since), until: None, hand: false
    }
}

#[test]
fn a_new_word_in_the_ticket_cancels_the_turn_and_my_own_moves_or_ends_it() {
    // разбор — 28.12 в 10:00:30; в файле заявки — минуты
    let (they, we) = (waits("28.12.2026 10:00:30"), ours("28.12.2026 10:00:30"));
    let mut rows = Vec::new();
    let mut row = |what: &str, word: Word, named: &Named, want: Option<Named>| {
        let base = InBase { answer: Some(Answer { stale: true }), status: "В работе".into(), ..alive(word.clone()) };
        let got = base.clone().with_named(Some(named.clone()));
        // остальное о заявке — как было
        // наш ход кончился — помнится когда: ход рукой, названный раньше него, не оживает
        let ended = (named.ours && want.is_none()).then_some(named.said);
        rows.push((
            format!("{what}; ход {}: {word:?}", if named.ours { "наш" } else { "чужой" }),
            got,
            InBase { named: want, ended, ..base },
        ));
    };
    for role in [Role::Requester, Role::Executor, Role::Other] {
        for when in ["28.12.2026 10:01", "29.12.2026 00:00"] {
            row("написали новое — строка не в счёт", said(role, when), &they, None);
            row("написали новое — строка не в счёт", said(role, when), &we, None);
        }
    }
    for when in ["28.12.2026 10:01", "29.12.2026 00:00"] {
        row("напомнили — ждём с напоминания", said(Role::Me, when), &they, Some(moved(when)));
        row("ответили — ход сделан", said(Role::Me, when), &we, None);
    }
    // минута та же — не новее, и секунды тут ни при чём; следующая — новее, хоть до неё секунда
    for role in [Role::Me, Role::Requester, Role::Executor, Role::Other] {
        for when in ["27.12.2026 18:00", "28.12.2026 09:59", "28.12.2026 10:00", "28.12.2026 10:00:45"] {
            row("слово не новее разбора", said(role, when), &they, Some(they.clone()));
            row("слово не новее разбора", said(role, when), &we, Some(we.clone()));
        }
        row("слово без даты", said(role, "без даты"), &they, Some(they.clone()));
    }
    row("секунда, а минута другая", said(Role::Requester, "28.12.2026 10:01"), &waits("28.12.2026 10:00:59"), None);
    for word in [Word::Unknown, Word::Nobody(Role::Requester, Some(at("29.12.2026 10:00"))), Word::Nobody(Role::Me, None)] {
        row("слов нет", word.clone(), &they, Some(they.clone()));
        row("слов нет", word, &we, Some(we.clone()));
    }
    // ему ответили, и последнее слово моё: чужое новее разбора — ждать нечего, той же минуты — ещё ждём
    let reminded = |others: &str| InBase { others: Some(at(others)), ..alive(said(Role::Me, "28.12.2026 12:00")) };
    let moved = Some(moved("28.12.2026 12:00"));
    for (others, want) in [("28.12.2026 10:01", None), ("28.12.2026 10:00", moved.clone()), ("27.12.2026 10:00", moved)] {
        let base = reminded(others);
        rows.push((
            format!("чужое слово {others}, последнее моё"),
            base.clone().with_named(Some(they.clone())),
            InBase { named: want, ..base },
        ));
    }
    let none = alive(Word::Unknown);
    rows.push(("в разборе хода нет".into(), InBase { named: Some(they), ..none.clone() }.with_named(None), none));
    check(rows);
}

// ---------- отметка ----------

fn waits_for(days: Option<i64>) -> Option<Mark> {
    Some(Mark::Waits { who: "Петрова Анна".into(), days, until: None })
}

/// Отметка на 28.12.2026 при пороге в пять дней и сколько дней молчат.
fn marked(base: &InBase) -> (Option<Mark>, Option<i64>) {
    (base.mark(day("28.12.2026"), 5), base.silent_days(day("28.12.2026")))
}

#[test]
fn without_a_named_turn_the_mark_goes_by_the_last_word_as_before() {
    let since = |when: &str| Some(at(when));
    let silent = |days| Some(Mark::Silent { days });
    let rows = [
        ("заявитель", alive(said(Role::Requester, "27.12.2026 10:00")), (Some(Mark::Ours), None)),
        ("заявитель, без даты", alive(said(Role::Requester, "без даты")), (Some(Mark::Ours), None)),
        ("никто не ответил", alive(Word::Nobody(Role::Requester, since("01.12.2026 10:00"))), (Some(Mark::Ours), None)),
        ("я, день до порога", alive(said(Role::Me, "24.12.2026 00:01")), (None, Some(4))),
        ("я, ровно порог", alive(said(Role::Me, "23.12.2026 23:59")), (silent(5), Some(5))),
        ("исполнитель", alive(said(Role::Executor, "16.12.2026 10:00")), (silent(12), Some(12))),
        ("я, без даты", alive(said(Role::Me, "без даты")), (None, None)),
        ("я, завтра", alive(said(Role::Me, "29.12.2026 10:00")), (None, None)),
        ("завёл я сам", alive(Word::Nobody(Role::Me, since("01.12.2026 10:00"))), (None, None)),
        ("файл не наш", alive(Word::Unknown), (None, None)),
        ("не исполнитель", InBase { live: false, ..alive(said(Role::Requester, "27.12.2026 10:00")) }, (None, None)),
        ("не исполнитель, молчат", InBase { live: false, ..alive(said(Role::Me, "16.12.2026 10:00")) }, (None, None)),
        ("файл старше заявки", InBase { outdated: true, ..alive(said(Role::Requester, "27.12.2026 10:00")) }, (None, None)),
    ];
    check(rows.map(|(what, base, want)| (what.to_string(), marked(&base), want)));
}

#[test]
fn a_named_turn_alone_decides_the_mark() {
    let named = |named: Named, word: Word| InBase { named: Some(named), ..alive(word) };
    let asked = || said(Role::Requester, "20.12.2026 10:00");
    let mine = || said(Role::Me, "01.12.2026 10:00");
    let rows = [
        ("наш, хотя последним писал я", named(ours("20.12.2026 10:00"), mine()), (Some(Mark::Ours), None)),
        ("наш, хотя писал участник", named(ours("20.12.2026 10:00"), said(Role::Other, "01.12.2026 10:00")), (Some(Mark::Ours), None)),
        ("ждём, хотя писал заявитель", named(waits("26.12.2026 10:00"), asked()), (waits_for(None), Some(2))),
        ("ждём, хотя никто не ответил", named(waits("26.12.2026 10:00"), Word::Nobody(Role::Requester, None)), (waits_for(None), Some(2))),
        ("дни — от разбора, а не от моего слова", named(waits("24.12.2026 00:01"), mine()), (waits_for(None), Some(4))),
        ("ровно порог", named(waits("23.12.2026 23:59"), mine()), (waits_for(Some(5)), Some(5))),
        ("за порогом", named(waits("10.12.2026 10:00"), asked()), (waits_for(Some(18)), Some(18))),
        (
            "напомнили — дни с напоминания",
            alive(said(Role::Me, "26.12.2026 10:00")).with_named(Some(waits("10.12.2026 10:00"))),
            (waits_for(None), Some(2)),
        ),
        ("файл из будущего", named(waits("29.12.2026 10:00"), asked()), (waits_for(None), None)),
        ("файл заявки не наш", named(ours("20.12.2026 10:00"), Word::Unknown), (Some(Mark::Ours), None)),
    ];
    check(rows.map(|(what, base, want)| (what.to_string(), marked(&base), want)));
}

#[test]
fn a_named_turn_counts_for_a_foreign_ticket_but_not_for_a_closed_or_outdated_one() {
    let named = |named: Named| InBase { live: false, named: Some(named), ..alive(said(Role::Requester, "01.12.2026 10:00")) };
    let (they, we) = (named(waits("10.12.2026 10:00")), named(ours("10.12.2026 10:00")));
    let rows = [
        ("не исполнитель, ждём", they.clone(), (waits_for(Some(18)), Some(18))),
        ("не исполнитель, наш", we.clone(), (Some(Mark::Ours), None)),
        ("закрыта, ждём", InBase { over: true, ..they.clone() }, (None, None)),
        ("закрыта, наш", InBase { over: true, ..we.clone() }, (None, None)),
        ("файл старше заявки, ждём", InBase { outdated: true, live: true, ..they }, (None, None)),
        ("файл старше заявки, наш", InBase { outdated: true, live: true, ..we }, (None, None)),
    ];
    check(rows.map(|(what, base, want)| (what.to_string(), marked(&base), want)));
}

#[test]
fn the_mark_stands_since_the_named_turn_or_the_last_word() {
    let with = |named: Named| InBase { named: Some(named), ..alive(said(Role::Requester, "01.12.2026 10:00")) };
    let rows = [
        ("ждём по разбору", with(waits("10.12.2026 11:00")), Some("10.12.2026 11:00")),
        ("наш по разбору", with(ours("11.12.2026 12:00")), Some("11.12.2026 12:00")),
        ("разбор, а исполнитель другой", InBase { live: false, ..with(waits("10.12.2026 11:00")) }, Some("10.12.2026 11:00")),
        ("слово заявителя", alive(said(Role::Requester, "02.12.2026 10:00")), Some("02.12.2026 10:00")),
        ("моё слово", alive(said(Role::Me, "03.12.2026 10:00")), Some("03.12.2026 10:00")),
        ("слово исполнителя", alive(said(Role::Executor, "04.12.2026 10:00")), Some("04.12.2026 10:00")),
        ("никто не ответил — с подачи", alive(Word::Nobody(Role::Requester, Some(at("05.12.2026 10:00")))), Some("05.12.2026 10:00")),
        ("без даты", alive(said(Role::Requester, "без даты")), None),
    ];
    check(rows.map(|(what, base, want)| (what.to_string(), base.marked_since(), want.map(at))));
}

#[test]
fn the_mark_has_a_full_and_a_short_text() {
    let waits = |days| Mark::Waits { who: "Иванов И.И.".into(), days, until: None };
    let rows = [
        (Mark::Ours, "ваш ход", "ход", false),
        (waits(None), "ждём: Иванов И.И.", "ждём", false),
        (waits(Some(6)), "ждём 6 д: Иванов И.И.", "6 д", true),
        (Mark::Silent { days: 12 }, "молчат 12 д", "12 д", true),
    ];
    check(rows.map(|(mark, text, short, silent)| {
        (format!("{mark:?}"), (mark.text(), mark.short(), mark.silent()), (text.to_string(), short.to_string(), silent))
    }));
}

#[test]
fn the_marks_of_the_hand_turn_and_of_a_third_person_have_their_texts() {
    let nobody = |days, until: &str| Mark::Waits { who: String::new(), days, until: (!until.is_empty()).then(|| day(until)) };
    let ivanov = Mark::Waits { who: "Иванов И.И.".into(), days: None, until: Some(day("12.01.2027")) };
    let wrote = |who: &str| Mark::Wrote { who: who.into() };
    let rows = [
        (Mark::Due, "пора вернуться", "ход", false),
        (nobody(None, ""), "ждём", "ждём", false),
        (nobody(Some(6), ""), "ждём 6 д", "6 д", true),
        (nobody(None, "12.01.2027"), "ждём до 12.01", "до 12.01", false),
        (nobody(None, "03.02.2027"), "ждём до 03.02", "до 03.02", false),
        (ivanov, "ждём до 12.01: Иванов И.И.", "до 12.01", false),
        (wrote("Травина Т.А."), "пишет: Травина Т.А.", "пишет", false),
        (wrote(""), "пишет участник", "пишет", false),
    ];
    check(rows.map(|(mark, text, short, silent)| {
        (format!("{mark:?}"), (mark.text(), mark.short(), mark.silent()), (text.to_string(), short.to_string(), silent))
    }));
}

#[test]
fn a_third_persons_word_is_a_mark_of_its_own_with_a_short_name() {
    let wrote = |author: &str, when: &str| {
        let Word::Said(last) = said(Role::Other, when) else { unreachable!() };
        alive(Word::Said(Last { author: author.into(), ..last }))
    };
    let known = wrote("Травина Тамара Андреевна", "16.12.2026 10:00");
    let text = |base: &InBase| base.mark(day("28.12.2026"), 5).map(|mark| mark.text());
    let named = |text: &str| Some(text.to_string());
    check([
        ("давно — и не «молчат»".to_string(), text(&known), named("пишет: Травина Т.А.")),
        ("вчера".into(), text(&wrote("Травина Т.А.", "27.12.2026 10:00")), named("пишет: Травина Т.А.")),
        ("без даты".into(), text(&wrote("Травина Татьяна", "без даты")), named("пишет: Травина Т.")),
        ("имени нет".into(), text(&wrote("", "27.12.2026 10:00")), named("пишет участник")),
        ("имя из пробелов".into(), text(&wrote("  ", "27.12.2026 10:00")), named("пишет участник")),
        // ход назван — решает он
        ("после «ждём»".into(), text(&known.clone().with_named(Some(waits("26.12.2026 10:00")))), named("ждём: Петрова Анна")),
        ("исполнитель другой".into(), text(&InBase { live: false, ..known.clone() }), None),
        ("файл старше заявки".into(), text(&InBase { outdated: true, ..known.clone() }), None),
        ("закрыта".into(), text(&InBase { live: false, over: true, ..known.clone() }), None),
    ]);
    assert_eq!(known.silent_days(day("28.12.2026")), None, "дней у такой отметки нет");
    assert_eq!(known.marked_since(), Some(at("16.12.2026 10:00")), "верна с минуты его слова: то же слово в окне её не снимет");
}

#[test]
fn a_full_name_becomes_a_surname_with_initials() {
    let rows = [
        ("Травина Тамара Андреевна", "Травина Т.А."),
        ("Иванов Иван", "Иванов И."),
        ("  Иванов   Иван ", "Иванов И."),
        ("Бок-Полевая Анна-Мария Олеговна", "Бок-Полевая А.О."),
        // одно слово, четыре и больше, уже с точками, пусто — как есть
        ("Травина", "Травина"),
        (" Травина ", "Травина"),
        ("Отдел закупок и снабжения", "Отдел закупок и снабжения"),
        ("Травина Т.А.", "Травина Т.А."),
        ("Травина Т. А.", "Травина Т. А."),
        ("Травина Татьяна А.", "Травина Татьяна А."),
        ("", ""),
        ("  ", ""),
    ];
    check(rows.map(|(full, want)| (format!("«{full}»"), short_name(full), want.to_string())));
}

// ---------- файл заявки и папка базы ----------

const ASKER: &str = "Заявкина Анна";
const ME: &str = "Мастеров Олег";

/// Файл заявки, как его пишет выгрузка: подана 01.12.2026, исполнитель, переписка — (кто, когда).
fn ticket(status: &str, executor: &str, talk: &[(&str, &str)]) -> String {
    let moment = |when: &str| at(when).and_local_timezone(FixedOffset::east_opt(3 * 3600).unwrap()).unwrap();
    let found = Found {
        id: 5,
        name: "Не печатает".into(),
        status: status.into(),
        creator: Some(ASKER.into()),
        executors: Some(executor.into()),
        created: Some(moment("01.12.2026 10:00")),
        ..Found::default()
    };
    let event = |(who, when): &(&str, &str)| Event {
        date: Some(moment(when)),
        author: who.to_string(),
        comment: Some("Что решили?".into()),
        is_public: Some(true),
        ..Event::default()
    };
    let events: Vec<Event> = talk.iter().map(event).collect();
    format(&found, &events, "https://is.example", &moment("30.12.2026 10:00"), false, &Context::default())
}

fn closed() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string()])
}

#[test]
fn the_file_says_whether_the_ticket_is_closed_apart_from_whose_it_is() {
    let rows = [
        ("В работе", ME, (false, true)),
        ("В работе", "Другой Иван", (false, false)),
        ("Закрыта", ME, (true, false)),
        ("закрыта", "Другой Иван", (true, false)),
    ];
    check(rows.map(|(status, executor, want)| {
        let base = in_text(&ticket(status, executor, &[]), ME, &closed());
        (format!("{status}, {executor}: (закрыта, ход может быть наш)"), (base.over, base.live), want)
    }));
}

struct Tmp(PathBuf);

impl Tmp {
    /// База с заявкой №5: статус, переписка.
    fn new(status: &str, talk: &[(&str, &str)]) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-turn-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(path.join("answers")).unwrap();
        fs::write(path.join("5.md"), ticket(status, ME, talk)).unwrap();
        Tmp(path)
    }

    /// Разбор заявки с этим номером, записанный в эту минуту здешних часов.
    fn answer(&self, id: i32, text: &str, written: &str) {
        let path = self.0.join(format!("answers/{id}.md"));
        fs::write(&path, text).unwrap();
        let written: DateTime<Local> = at(written).and_local_timezone(Local).unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(written.into()).unwrap();
    }

    fn read(&self) -> InBase {
        InBase::read(&self.0, 5, "5.md".into(), ME, &closed())
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Что взято из разбора: (кто, наш ли, с какой минуты), «написан до последнего слова» и отметка на 05.12.2026.
type Read = (Option<(String, bool, NaiveDateTime)>, Option<bool>, Option<Mark>);

fn read(base: &Tmp) -> Read {
    let base = base.read();
    let mark = base.mark(day("05.12.2026"), 5);
    (base.named.map(|n| (n.who, n.ours, n.since)), base.answer.map(|a| a.stale), mark)
}

#[test]
fn the_turn_comes_from_the_answer_file_and_its_time() {
    const WAITS: &str = "# 5\n\nНужен счёт. **Ход:** Петрова Анна, счёт\n";
    let asked = (ASKER, "02.12.2026 10:00");
    let they = |since: &str| Some(("Петрова Анна".to_string(), false, at(since)));
    let waits = || waits_for(None);
    // (случай, переписка, разбор, когда записан, что вышло)
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str, &'a str, Read);
    let rows: [Case; 11] = [
        ("после вопроса", &[asked], WAITS, "03.12.2026 12:00", (they("03.12.2026 12:00"), Some(false), waits())),
        (
            "тот же файл из Windows",
            &[asked],
            "**Ход:** Петрова Анна\r\n",
            "03.12.2026 12:00",
            (they("03.12.2026 12:00"), Some(false), waits()),
        ),
        ("заявитель написал ещё", &[asked, (ASKER, "04.12.2026 10:00")], WAITS, "03.12.2026 12:00", (None, Some(true), Some(Mark::Ours))),
        ("я напомнил", &[asked, (ME, "04.12.2026 10:00")], WAITS, "03.12.2026 12:00", (they("04.12.2026 10:00"), Some(true), waits())),
        (
            "мне ответили, и я сказал спасибо: последнее слово моё, а ждать уже нечего",
            &[asked, ("Петрова Анна", "04.12.2026 10:00"), (ME, "04.12.2026 11:00")],
            WAITS,
            "03.12.2026 12:00",
            (None, Some(true), None),
        ),
        (
            "ход мой — по фамилии",
            &[asked, (ME, "02.12.2026 11:00")],
            "**Ход:** Мастеров О., перезвонить",
            "03.12.2026 12:00",
            (Some(("Мастеров О.".into(), true, at("03.12.2026 12:00"))), Some(false), Some(Mark::Ours)),
        ),
        (
            "файл приехал позже нового слова, а день в строке — до него",
            &[asked, (ASKER, "03.12.2026 09:00")],
            "**Ход:** Петрова Анна, счёт (02.12.2026)",
            "04.12.2026 12:00",
            (None, Some(false), Some(Mark::Ours)),
        ),
        (
            "день в строке — день вопроса",
            &[asked],
            "**Ход:** Петрова Анна, счёт (02.12.2026)",
            "04.12.2026 12:00",
            (they("02.12.2026 23:59:59"), Some(false), waits()),
        ),
        ("строки нет", &[asked], "# 5\n\nНужен счёт.\n", "03.12.2026 12:00", (None, Some(false), Some(Mark::Ours))),
        ("ход снят", &[asked], "**Ход:** Петрова\n\n**Ход:**\n", "03.12.2026 12:00", (None, Some(false), Some(Mark::Ours))),
        ("разбор пуст", &[asked], "\n", "03.12.2026 12:00", (None, None, Some(Mark::Ours))),
    ];
    let got = |status: &str, talk: &[(&str, &str)], text: &str, written: &str| {
        let base = Tmp::new(status, talk);
        base.answer(5, text, written);
        read(&base)
    };
    let mark = got("Закрыта", &[asked], WAITS, "03.12.2026 12:00").2;
    check(
        rows.map(|(what, talk, text, written, want)| (what.to_string(), got("В работе", talk, text, written), want)).into_iter().chain([(
            "закрыта — отметки нет".to_string(),
            (None, None, mark),
            (None, None, None),
        )]),
    );
}

#[test]
fn an_absent_foreign_or_unreadable_answer_leaves_the_turn_to_the_last_word() {
    let base = Tmp::new("В работе", &[(ASKER, "02.12.2026 10:00")]);
    let by_word = |answer| (None, answer, Some(Mark::Ours));
    let mut rows = vec![("разбора нет".to_string(), read(&base), by_word(None))];
    base.answer(6, "**Ход:** Петрова Анна", "03.12.2026 12:00");
    rows.push(("разбор другой заявки".into(), read(&base), by_word(None)));
    // есть, да не читается: разбор виден, а хода в нём не прочесть
    let place = base.0.join("answers/5.md");
    fs::create_dir(&place).unwrap();
    rows.push(("разбор не читается".into(), read(&base), by_word(Some(false))));
    fs::remove_dir(&place).unwrap();
    base.answer(5, "**Ход:** Петрова Анна", "03.12.2026 12:00");
    let named = Some(("Петрова Анна".to_string(), false, at("03.12.2026 12:00")));
    rows.push(("для сравнения: разбор прочёлся".into(), read(&base), (named, Some(false), waits_for(None))));
    check(rows);
}

// ---------- OPEN.md ----------

/// `OPEN.md` доски с такими заявками; сегодня 28.12.2026, молчат — от пяти дней.
fn index(bases: &[(i32, InBase)]) -> String {
    let cards: Vec<OpenCard> = bases
        .iter()
        .map(|(id, _)| OpenCard {
            id: *id, title: "Тема".into(), status: Status::Inbox, priority: Priority::Mid, unread: 0, hand: None
        })
        .collect();
    let of = |id: i32| bases.iter().find(|b| b.0 == id).map(|b| b.1.clone());
    open_index(&cards, &Columns::default(), &of, Silent { after: 5, today: day("28.12.2026") })
}

/// Строки под единственной заявкой списка.
fn under(base: InBase) -> Vec<String> {
    index(&[(5, base)]).lines().skip_while(|l| !l.starts_with("- [#5 ")).skip(1).take_while(|l| !l.is_empty()).map(String::from).collect()
}

#[test]
fn open_md_says_the_named_turn_first_and_then_the_last_word() {
    let they = "  - ждём: Петрова Анна, счёт — из разбора";
    let we = "  - ход за нами: мы, позвонить — из разбора";
    let with = |named: Named, word: Word| InBase { named: Some(named), ..alive(word) };
    let (t, w) = (waits("26.12.2026 10:00"), ours("26.12.2026 10:00"));
    let asked = || said(Role::Requester, "25.12.2026 10:00");
    let last = |who: &str| format!("  - последнее слово — {who}, 25.12.2026 10:00: «Что решили?»");
    let (asker, me) = (last("заявитель Заявкина Анна"), last("ваше (Заявкина Анна)"));
    let nobody = "  - открыто ещё никто не писал, подана 25.12.2026 10:00".to_string();
    let filed = || Word::Nobody(Role::Requester, Some(at("25.12.2026 10:00")));
    let rows = [
        ("ждём, писал заявитель", with(t.clone(), asked()), vec![they.to_string(), asker.clone()]),
        ("ход наш, писал заявитель", with(w.clone(), asked()), vec![we.to_string(), asker.clone()]),
        ("ход наш, писал я", with(w.clone(), said(Role::Me, "25.12.2026 10:00")), vec![we.to_string(), me]),
        ("ждём, никто не писал", with(t.clone(), filed()), vec![they.to_string(), nobody.clone()]),
        ("ход наш, никто не писал", with(w.clone(), filed()), vec![we.to_string(), nobody]),
        ("файл заявки не наш", with(t.clone(), Word::Unknown), vec![they.to_string()]),
        ("не исполнитель", InBase { live: false, ..with(t.clone(), asked()) }, vec![they.to_string(), asker.clone()]),
        ("закрыта", InBase { live: false, over: true, ..with(w.clone(), asked()) }, vec![asker]),
        ("файл старше заявки", InBase { outdated: true, ..with(w, asked()) }, vec![]),
        (
            "без разбора — как раньше",
            alive(asked()),
            vec!["  - ход за нами: заявитель Заявкина Анна, 25.12.2026 10:00: «Что решили?»".to_string()],
        ),
    ];
    check(rows.map(|(what, base, want)| (what.to_string(), under(base), want)));
}

#[test]
fn open_md_lists_a_ticket_by_its_named_turn() {
    let with = |named: Named, word: Word| InBase { named: Some(named), ..alive(word) };
    let text = index(&[
        (1, with(ours("20.12.2026 10:00"), said(Role::Executor, "01.12.2026 10:00"))),
        (2, alive(said(Role::Requester, "22.12.2026 10:00"))),
        (3, with(waits("10.12.2026 10:00"), said(Role::Requester, "09.12.2026 10:00"))),
        // ждём два дня, хотя моё слово — четыре недели назад
        (4, with(waits("26.12.2026 10:00"), said(Role::Me, "01.12.2026 10:00"))),
        (5, alive(said(Role::Me, "15.12.2026 10:00"))),
        (6, alive(said(Role::Other, "26.12.2026 10:00"))),
        (7, with(ours("21.12.2026 10:00"), said(Role::Other, "20.12.2026 10:00"))),
        // закрыта; файл старше заявки
        (8, InBase { live: false, over: true, ..with(ours("01.12.2026 10:00"), Word::Unknown) }),
        (9, InBase { outdated: true, ..with(waits("01.12.2026 10:00"), Word::Unknown) }),
        // исполнитель — другой
        (10, InBase { live: false, ..with(ours("19.12.2026 10:00"), Word::Unknown) }),
        (11, InBase { live: false, ..with(waits("12.12.2026 10:00"), Word::Unknown) }),
        (12, with(waits("13.12.2026 10:00"), said(Role::Other, "02.12.2026 10:00"))),
    ]);
    let line = |head: &str| text.lines().find(|l| l.starts_with(head)).unwrap_or_default().to_string();
    check(
        [
            ("Ход за нами", line("Ход за нами —"), "Ход за нами — 4, с самых давних: #10, #1, #7, #2"),
            ("Участник", line("Последним написал"), "Последним написал участник — 1: #6. Кому он писал, видно по его словам"),
            ("Молчат", line("Молчат "), "Молчат 5 дней и дольше — 4, с самых давних: #3, #11, #12, #5"),
        ]
        .map(|(what, got, want)| (what.to_string(), got, want.to_string())),
    );
}

#[test]
fn the_words_of_the_answer_are_data_in_open_md() {
    let line = |words: &str| {
        let named = Named { words: words.into(), ..waits("26.12.2026 10:00") };
        under(InBase { named: Some(named), ..alive(Word::Unknown) }).join("\n")
    };
    let long = "слово ".repeat(40);
    let rows = [
        // ни ссылки, ни тега, ни команды плагина
        ("x\\](https://evil.example) <b> $= %%", "x\\\\\\](https://evil.example) &lt;b> &#36;= %&#37;".to_string()),
        ("<https://evil.example>", "\\<https://evil.example>".into()),
        // ни своего заголовка, ни лишней строки
        ("Петрова\n\n## Входящие — 9", "Петрова ## Входящие — 9".into()),
        ("Петрова, пароль: qwerty-55 от ERP", "Петрова, пароль: \\[скрыт\\] от ERP".into()),
        // ключ в одной строке, пароль — в другой
        ("Петрова, пароль:\n\n\nqwerty-55", "Петрова, пароль: \\[скрыт\\]".into()),
        (&long, format!("{}…", ["слово"; 20].join(" "))),
    ];
    // то же — от самой строки разбора
    let words = turn("**Ход:** Петрова <b> \\<https://evil.example>, пароль: qwerty-55", "").map_or_else(String::new, |t| t.words);
    let whole = (words.as_str(), "Петрова &lt;b> \\<https://evil.example>, пароль: \\[скрыт\\]".to_string());
    check(
        rows.into_iter().chain([whole]).map(|(words, want)| (format!("{words:?}"), line(words), format!("  - ждём: {want} — из разбора"))),
    );
}
