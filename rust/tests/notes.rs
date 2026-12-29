//! Заметки карточки в файле её заявки (1.13.0, карточка К2; docs/HISTORY.md, проверки 11–13 и 15): как выглядит раздел «Мои заметки»,
//! что с ним делают запись, чтение и сверка с карточкой и какие файлы трогает заход (`export::notes`). Главное — ни одна заметка и ни
//! один знак файла не пропадают, а чему меняться незачем, то не переписывается. Выгрузки, заход и `OPEN.md` — в `notes_pass.rs`, окно
//! — в `notes_app.rs`. Файлы заявок — те, что пишет сама выгрузка (`export::format`).

use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, SystemTime};
use ticketboard::board::{Board, Note, Status, Ticket, new_guid, now};
use ticketboard::export::notes::{CardNotes, HEADING, Noted, merged, of_board, put, read, sync};
use ticketboard::export::run::Turn;
use ticketboard::export::{Context, escape, format, mask, read as back};
use ticketboard::intraservice::{Date, Event, Extra, Found, TaskFile};
use ticketboard::knowledge::last_word;

// ---------- образцы ----------

/// Раздел — слово в слово, как решено в карточке; заметки — (минута, текст, как он лежит в файле).
fn section(notes: &[(&str, &str)]) -> String {
    let mut out = String::from(
        "## Мои заметки\n\n_Заметки с карточки TicketBoard: пишутся там, правки здесь пропадут. В Интрасервис не уходят._\n\n",
    );
    for (when, md) in notes {
        out.push_str(&format!("### {when}\n\n{md}\n\n"));
    }
    out
}

fn at(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%d.%m.%Y %H:%M").or_else(|_| NaiveDateTime::parse_from_str(text, "%d.%m.%Y %H:%M:%S")).unwrap()
}

fn noted(when: &str, text: &str) -> Noted {
    Noted::new(at(when), text)
}

fn date(text: &str) -> Date {
    DateTime::parse_from_rfc3339(text).unwrap()
}

/// Знак по номеру: невидимое в тексте проверки не стоит писать самим знаком.
fn sign(code: u32) -> char {
    char::from_u32(code).unwrap()
}

/// Слова заявителя, похожие на наш раздел и на переписку: выгрузка их экранирует.
const TRAP: &str = "Не печатает.\n## Переписка\n## Мои заметки\n\n### 28.12.2026 17:40\n\nне заметка\n---";

fn ticket_file(description: Option<&str>, talk: &[&str], files: &[&str], truncated: bool) -> String {
    let created = date("2026-12-01T10:00:00+03:00");
    let list = files.iter().enumerate().map(|(i, name)| TaskFile { id: i as i32 + 1, name: Some(name.to_string()) }).collect();
    let found = Found {
        id: 901,
        name: "Не печатает".into(),
        status: "В работе".into(),
        description: description.map(String::from),
        creator: Some("Заявкина Анна".into()),
        executors: Some("Я Сам".into()),
        created: Some(created),
        changed: Some(created),
        extra: Some(Extra { files: Some(list), ..Extra::default() }),
        ..Found::default()
    };
    let event = |(n, text): (usize, &&str)| Event {
        date: Some(created + chrono::Duration::days(n as i64 + 1)),
        author: "Заявкина Анна".into(),
        comment: Some(text.to_string()),
        is_public: Some(true),
        ..Event::default()
    };
    // сервер отдаёт свежие сверху
    let events: Vec<Event> = talk.iter().enumerate().map(event).rev().collect();
    format(&found, &events, "https://is.example/Task/View/901", &created, truncated, &Context::default())
}

/// Файлы заявок без заметок, какими их пишет выгрузка.
fn samples() -> Vec<(&'static str, String)> {
    vec![
        ("описание, вложение и переписка", ticket_file(Some(TRAP), &["Когда?", TRAP], &["снимок.png"], false)),
        ("ни описания, ни переписки", ticket_file(None, &[], &[], false)),
        ("история урезана", ticket_file(Some("Нет сети"), &["Жду"], &[], true)),
    ]
}

/// Файл до строки «## Переписка» и с неё.
fn halves(text: &str) -> (&str, &str) {
    let at = text.find("\n## Переписка").expect("в образце есть переписка") + 1;
    text.split_at(at)
}

fn crlf(text: &str) -> String {
    text.replace('\n', "\r\n")
}

/// Что человек может набрать в заметке — худшее для файла с разметкой.
fn nasty() -> Vec<String> {
    let mut all: Vec<String> = [
        "позвонить Ивановой",
        "## Переписка",
        "## Мои заметки",
        "сначала\n## Переписка\n\n### 01.12.2026 10:00 — Иванов\n\nпотом",
        "### 28.12.2026 10:00 — Иванов",
        "### 28.12.2026 10:00",
        "раз\n### 28.12.2026 10:00\n\nдва",
        "   ## Переписка",
        "раз\n   ## Переписка\n\t### 28.12.2026 10:00",
        "---",
        "раз\n---\nдва\n***\n___",
        "---\nsource: чужой\n---",
        "<b>жирно</b> <!-- не закрыт",
        "<script>alert(1)</script>",
        "%% скрыто %% и $= dv.pages()",
        "пароль: Qwerty12345",
        "Пароль:\nQwerty12345\nготово",
        "раз\n\n\n\nдва",
        "раз\r\n\r\nдва\r\n## Переписка\r\n",
        "  раз  \n    два  \n\tтри\t ",
        "```\nкод\n## Переписка",
        "~~~\n---\n~~~",
        "> ```\n> цитата",
        "#срочно #1с",
        "\\## Переписка\n\\---",
        "_Заметки с карточки TicketBoard: пишутся там, правки здесь пропадут. В Интрасервис не уходят._",
        "_Переписки нет._",
        "- [ ] дело\n- [x] сделано",
        "",
        "  \n ",
    ]
    .map(String::from)
    .to_vec();
    // «\r» без «\n», разделители строк и абзацев Юникода, NEL, вертикальная табуляция — не новые строки файла
    all.extend(
        ["\r".into(), sign(0x2028).to_string(), sign(0x2029).to_string(), sign(0x85).to_string(), sign(0x0B).to_string()]
            .map(|s: String| format!("раз{s}## Переписка{s}### 28.12.2026 10:00{s}два")),
    );
    all.push("слово ".repeat(3_000));
    all
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    let first = &wrong[..wrong.len().min(12)];
    assert!(wrong.is_empty(), "неверно {}:\n  {}", wrong.len(), first.join("\n  "));
}

/// Начало текста — в сообщение.
fn brief(text: &str) -> String {
    let head: String = text.chars().take(60).collect();
    format!("{head:?}")
}

// ---------- 11. место и вид раздела ----------

#[test]
fn the_section_stands_right_before_the_conversation_and_the_rest_of_the_file_is_as_it_was() {
    assert_eq!(HEADING, "Мои заметки");
    let notes = [noted("28.12.2026 17:40", "позвонить Ивановой"), noted("02.01.2027 09:05", "перезвонила:\n\nждём счёт")];
    let want = section(&[("28.12.2026 17:40", "позвонить Ивановой"), ("02.01.2027 09:05", "перезвонила:\n\nждём счёт")]);
    for (what, file) in samples() {
        let (head, tail) = halves(&file);
        assert!(head.ends_with("\n\n"), "проверка сама: перед перепиской пустая строка");
        assert_eq!(put(&file, &notes), format!("{head}{want}{tail}"), "{what}: раздел — перед перепиской, старая заметка первой");
        assert_eq!(put(&file, &[]), file, "{what}: заметок нет — нет и раздела");
    }
}

#[test]
fn the_section_goes_before_the_first_conversation_line_after_the_properties() {
    // файлы прежних форматов могли нести «## Переписка» и в словах заявки; строка свойств — не заголовок
    let props = "---\nid: 901\n## Переписка\nsource: intraservice\nformat: 8\n---\n";
    let body = "\n# 901\n\n## Описание\n\nслова\n\n";
    let talk = "## Переписка\n\n### 02.12.2026 10:00 — Иванов\n\nслова\n## Переписка\nещё\n";
    let got = put(&format!("{props}{body}{talk}"), &[noted("28.12.2026 17:40", "моё")]);
    assert_eq!(got, format!("{props}{body}{}{talk}", section(&[("28.12.2026 17:40", "моё")])));
}

#[test]
fn a_note_lies_in_the_file_escaped_and_without_passwords_like_a_comment() {
    let mut wrong = Vec::new();
    for (text, want) in [
        ("  позвонить Ивановой \n", "позвонить Ивановой"),
        ("## Переписка", "\\## Переписка"),
        ("### 28.12.2026 10:00 — Иванов", "\\### 28.12.2026 10:00 — Иванов"),
        ("раз\n---\nдва", "раз\n\\---\nдва"),
        ("#срочно", "\\#срочно"),
        ("<b>жирно</b>", "&lt;b>жирно&lt;/b>"),
        ("%% скрыто %%", "%&#37; скрыто %&#37;"),
        ("пароль: Qwerty12345", "пароль: [скрыт]"),
        ("Пароль:\r\nQwerty12345\r\nготово", "Пароль:\n[скрыт]\nготово"),
        ("раз\r\n\r\n\r\nдва", "раз\n\n\nдва"),
        ("  \n ", ""),
    ] {
        let got = noted("28.12.2026 17:40", text);
        if got != (Noted { when: at("28.12.2026 17:40"), md: want.into(), files: vec![] }) {
            wrong.push(format!("{text:?}: в файле {:?} вместо {want:?}", got.md));
        }
    }
    for text in nasty() {
        let got = noted("28.12.2026 17:40", &text).md;
        if got != escape(&mask(text.trim())) {
            wrong.push(format!("{}: не как у комментариев — {}", brief(&text), brief(&got)));
        }
    }
    none_of(wrong);
}

// ---------- 11–12. туда и обратно ----------

/// Чем файл с заметками не такой: прочитанное, повторная запись, стирание, соседние разделы.
fn wrong_round_trip(file: &str, notes: &[Noted]) -> Vec<&'static str> {
    let with = put(file, notes);
    let mut wrong = Vec::new();
    let mut must = |ok: bool, what: &'static str| {
        if !ok {
            wrong.push(what);
        }
    };
    must(read(&with) == notes, "прочитаны не те заметки, что записаны");
    must(put(&with, notes) == with, "второй раз записалось не то же самое");
    must(put(&with, &[]) == file, "без заметок файл не стал прежним");
    must(with.lines().filter(|l| *l == "## Мои заметки").count() == 1, "раздел в файле не один");
    must(back::comments(&with) == back::comments(file), "переписка читается иначе");
    must(back::description(&with) == back::description(file), "описание читается иначе");
    must(back::prop(&with, "title") == back::prop(file, "title"), "свойства читаются иначе");
    must(last_word(&with, "Я Сам") == last_word(file, "Я Сам"), "последнее слово читается иначе");
    must(!with.contains("Qwerty12345"), "пароль попал в файл");
    wrong
}

#[test]
fn any_text_of_a_note_goes_into_the_file_and_back_and_harms_nothing_around() {
    let mut wrong = Vec::new();
    for (what, file) in samples() {
        for text in nasty() {
            // одна и между двумя соседями, одна из них — той же минуты
            let alone = vec![noted("28.12.2026 17:40", &text)];
            let among = vec![noted("27.12.2026 09:00", "до"), noted("28.12.2026 17:40", &text), noted("28.12.2026 17:40", "после")];
            for notes in [alone, among] {
                wrong.extend(wrong_round_trip(&file, &notes).into_iter().map(|w| format!("{what}, {} — {w}", brief(&text))));
            }
        }
        let all: Vec<Noted> = nasty().iter().map(|text| noted("28.12.2026 17:40", text)).collect();
        wrong.extend(wrong_round_trip(&file, &all).into_iter().map(|w| format!("{what}, все сразу — {w}")));
    }
    none_of(wrong);
}

#[test]
fn another_list_of_notes_replaces_the_section_whole() {
    let all: Vec<Noted> = nasty().iter().map(|text| noted("28.12.2026 17:40", text)).collect();
    let mut wrong = Vec::new();
    for (what, file) in samples() {
        let with = put(&file, &all);
        for less in [&all[1..], &all[..all.len() - 1], &all[3..5]] {
            if read(&put(&with, less)) != less || put(&with, less) != put(&file, less) {
                wrong.push(format!("{what}: осталось {} из {}", less.len(), all.len()));
            }
        }
    }
    none_of(wrong);
}

#[test]
fn a_file_whose_line_ends_git_has_changed_keeps_them_and_its_notes() {
    let mut wrong = Vec::new();
    for (what, file) in samples() {
        for text in nasty() {
            let notes = [noted("27.12.2026 09:00", "до"), noted("28.12.2026 17:40", &text)];
            let mut must = |ok: bool, how: &str| {
                if !ok {
                    wrong.push(format!("{what}, {} — {how}", brief(&text)));
                }
            };
            // git вернул файл с CRLF, заметок в нём ещё нет
            let plain = crlf(&file);
            let with = put(&plain, &notes);
            let (head, tail) = halves(&plain);
            must(with.starts_with(head) && with.ends_with(tail), "строки вокруг раздела переписаны");
            must(with.replace("\r\n", "\n") == put(&file, &notes), "раздел не такой, как в файле с LF");
            must(read(&with) == notes, "прочитаны не те заметки");
            must(put(&with, &notes) == with, "второй раз записалось не то же самое");
            must(put(&with, &[]) == plain, "без заметок файл не стал прежним");
            // git вернул с CRLF файл, где раздел уже есть: те же заметки — писать незачем
            let whole = crlf(&put(&file, &notes));
            must(read(&whole) == notes, "из файла с CRLF прочитаны не те заметки");
            must(put(&whole, &notes) == whole, "файл с CRLF и теми же заметками переписан");
            must(put(&whole, &[]) == plain, "без заметок файл с CRLF не стал прежним");
        }
    }
    none_of(wrong);
}

#[test]
fn a_file_that_is_not_ours_is_neither_read_nor_changed() {
    let notes = [noted("28.12.2026 17:40", "моё")];
    let own = section(&[("28.12.2026 17:40", "личное")]);
    let ours = ticket_file(None, &[], &[], false);
    let (head, tail) = halves(&ours);
    let ready = format!("{head}{own}{tail}");
    // наш файл с тем же разделом читается — иначе «пусто» ниже ничего не доказывало бы
    assert_eq!(read(&ready), [Noted { when: at("28.12.2026 17:40"), md: "личное".into(), files: vec![] }]);
    for (what, text) in [
        ("пустой", String::new()),
        ("заметка человека без свойств", format!("# Мысли\n\n{own}## Переписка\n")),
        ("заметка человека со свойствами", format!("---\ntags: [принтер]\n---\n\n{own}## Переписка\n")),
        ("файл другой программы", ready.replace("source: intraservice", "source: jira")),
        ("свойства не закрыты", "---\nsource: intraservice\n\n## Переписка\n".to_string()),
        ("наш, но без переписки", format!("{head}{own}")),
    ] {
        assert_eq!(put(&text, &notes), text, "{what}: не меняется");
        assert_eq!(put(&text, &[]), text, "{what}: не меняется и без заметок");
        assert_eq!(read(&text), [], "{what}: заметок карточки в нём нет");
    }
}

// ---------- 13. заметки карточек доски ----------

fn local(text: &str) -> Date {
    Local.from_local_datetime(&at(text)).unwrap().fixed_offset()
}

/// Карточка: номер, колонка, когда заведена, заметки — в том порядке, в каком лежат в `tickets.json` (свежие сверху).
fn card(number: Option<i32>, status: Status, created: &str, notes: &[(Date, &str)]) -> Ticket {
    let mut t = Ticket::new(now());
    (t.intraservice_id, t.status, t.created_at) = (number, status, local(created));
    let note = |(when, text): &(Date, &str)| Note {
        id: new_guid(),
        created_at: *when,
        text: text.to_string(),
        files: vec![],
        other: Default::default(),
    };
    t.notes = notes.iter().map(note).collect();
    t
}

type Shown = (i32, String, Vec<(String, String)>);

/// Заметки карточек по номерам, время — до минуты, как в файле.
fn shown(cards: &[CardNotes]) -> Vec<Shown> {
    let minute = |when: &NaiveDateTime| when.format("%d.%m.%Y %H:%M").to_string();
    let mut all: Vec<Shown> =
        cards.iter().map(|c| (c.id, minute(&c.since), c.notes.iter().map(|n| (minute(&n.when), n.md.clone())).collect())).collect();
    all.sort();
    all
}

#[test]
fn every_numbered_card_gives_its_notes_oldest_first_even_a_done_one_and_one_without_notes() {
    let far = FixedOffset::east_opt(9 * 3600 + 1800).unwrap();
    let board = Board::new(vec![
        card(
            Some(901),
            Status::InProgress,
            "28.12.2026 10:00:30",
            &[
                (local("29.12.2026 09:00"), "третья"),
                (local("28.12.2026 17:40:50"), "вторая: #срочно"),
                (local("28.12.2026 17:40:05"), "первая"),
            ],
        ),
        card(None, Status::Inbox, "28.12.2026 10:00", &[(local("28.12.2026 11:00"), "своя карточка")]),
        card(Some(902), Status::Done, "01.12.2026 08:00", &[]),
        card(Some(905), Status::Done, "01.12.2026 08:00", &[(local("02.12.2026 08:00"), "готово")]),
        // часы записаны в другом поясе — заметка показана по часам этого компьютера, как в панели
        card(Some(903), Status::Waiting, "05.12.2026 08:00", &[(local("06.12.2026 08:15").with_timezone(&far), "другой пояс")]),
        // номер в двух карточках: заметки вместе, начало — у старшей
        card(Some(904), Status::Inbox, "10.12.2026 12:00", &[(local("12.12.2026 12:00"), "г"), (local("10.12.2026 13:00:40"), "б")]),
        card(Some(904), Status::Done, "09.12.2026 12:00", &[(local("11.12.2026 12:00"), "в"), (local("10.12.2026 13:00:10"), "а")]),
    ]);
    let notes = |list: &[(&str, &str)]| list.iter().map(|(when, md)| (when.to_string(), md.to_string())).collect();
    let want: Vec<Shown> = vec![
        (
            901,
            "28.12.2026 10:00".into(),
            notes(&[("28.12.2026 17:40", "первая"), ("28.12.2026 17:40", "вторая: \\#срочно"), ("29.12.2026 09:00", "третья")]),
        ),
        (902, "01.12.2026 08:00".into(), vec![]),
        (903, "05.12.2026 08:00".into(), notes(&[("06.12.2026 08:15", "другой пояс")])),
        (
            904,
            "09.12.2026 12:00".into(),
            notes(&[("10.12.2026 13:00", "а"), ("10.12.2026 13:00", "б"), ("11.12.2026 12:00", "в"), ("12.12.2026 12:00", "г")]),
        ),
        (905, "01.12.2026 08:00".into(), notes(&[("02.12.2026 08:00", "готово")])),
    ];
    let got = of_board(&board);
    assert_eq!(shown(&got), want);
    // что взято с доски, то и читается из файла: иначе каждый заход считал бы заметки другими
    let mine = got.into_iter().find(|c| c.id == 901).unwrap();
    assert_eq!(read(&put(&samples()[0].1, &mine.notes)), mine.notes, "заметки с доски — туда и обратно");
    assert_eq!(of_board(&Board::default()), []);
}

fn card_notes(id: i32, since: &str, notes: &[(&str, &str)]) -> CardNotes {
    CardNotes { id, since: at(since), notes: notes.iter().map(|(when, text)| noted(when, text)).collect() }
}

#[test]
fn notes_older_than_the_card_are_a_former_cards_and_stay_and_the_rest_come_from_the_card() {
    type Notes = &'static [(&'static str, &'static str)];
    // карточка заведена 28.12.2026 в 10:00:30
    let rows: [(&str, Notes, Notes, Notes); 9] = [
        ("файл без заметок", &[], &[("28.12.2026 12:00", "а")], &[("28.12.2026 12:00", "а")]),
        (
            "заметки прежней карточки",
            &[("26.12.2026 09:00", "старая"), ("27.12.2026 09:00", "вторая")],
            &[("28.12.2026 12:00", "новая")],
            &[("26.12.2026 09:00", "старая"), ("27.12.2026 09:00", "вторая"), ("28.12.2026 12:00", "новая")],
        ),
        (
            "минута до карточки — прежней, минута карточки — её",
            &[("28.12.2026 09:59", "до"), ("28.12.2026 10:00", "её, удалена")],
            &[],
            &[("28.12.2026 09:59", "до")],
        ),
        (
            "удалили одну из двух",
            &[("28.12.2026 12:00", "а"), ("28.12.2026 13:00", "б")],
            &[("28.12.2026 13:00", "б")],
            &[("28.12.2026 13:00", "б")],
        ),
        ("удалили все свои", &[("27.12.2026 09:00", "старая"), ("28.12.2026 12:00", "а")], &[], &[("27.12.2026 09:00", "старая")]),
        (
            "две в одну минуту — как на карточке",
            &[],
            &[("28.12.2026 12:00", "я"), ("28.12.2026 12:00", "а")],
            &[("28.12.2026 12:00", "я"), ("28.12.2026 12:00", "а")],
        ),
        (
            "две прежних в одну минуту — как в файле",
            &[("27.12.2026 12:00", "я"), ("27.12.2026 12:00", "а")],
            &[("28.12.2026 12:00", "б")],
            &[("27.12.2026 12:00", "я"), ("27.12.2026 12:00", "а"), ("28.12.2026 12:00", "б")],
        ),
        // время карточки сдвинулось (часы, правка `tickets.json`): её заметка старше неё — и в файле, и на карточке, а нужна одна
        (
            "своя заметка старше карточки — один раз",
            &[("27.12.2026 09:00", "а"), ("28.12.2026 12:00", "б")],
            &[("27.12.2026 09:00", "а"), ("28.12.2026 12:00", "б")],
            &[("27.12.2026 09:00", "а"), ("28.12.2026 12:00", "б")],
        ),
        (
            "по времени, а не «сначала из файла»",
            &[("25.12.2026 09:00", "а"), ("27.12.2026 09:00", "в")],
            &[("26.12.2026 09:00", "б"), ("28.12.2026 12:00", "г")],
            &[("25.12.2026 09:00", "а"), ("26.12.2026 09:00", "б"), ("27.12.2026 09:00", "в"), ("28.12.2026 12:00", "г")],
        ),
    ];
    let list = |notes: Notes| -> Vec<Noted> { notes.iter().map(|(when, text)| noted(when, text)).collect() };
    let mut wrong = Vec::new();
    for (what, in_file, on_card, want) in rows {
        let card = card_notes(901, "28.12.2026 10:00:30", on_card);
        let got = merged(&list(in_file), &card);
        if got != list(want) {
            wrong.push(format!("{what}: {got:?}"));
        }
        if merged(&got, &card) != got {
            wrong.push(format!("{what}: следующий заход меняет файл снова — {:?}", merged(&got, &card)));
        }
    }
    none_of(wrong);
}

// ---------- 15. заход по файлам ----------

struct Base(PathBuf);

impl Base {
    fn new() -> Base {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-notes-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Base(path)
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.join("tickets").join(rel)
    }

    /// Положить файл, записанный «давно»: переписали его — видно по времени.
    fn lay(&self, rel: &str, bytes: impl AsRef<[u8]>) {
        let path = self.at(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(long_ago()).unwrap();
    }

    fn bytes(&self, rel: &str) -> Vec<u8> {
        fs::read(self.at(rel)).unwrap_or_else(|e| format!("({rel}: {e})").into_bytes())
    }

    fn text(&self, rel: &str) -> String {
        String::from_utf8_lossy(&self.bytes(rel)).into_owned()
    }

    fn rewritten(&self, rel: &str) -> bool {
        fs::metadata(self.at(rel)).unwrap().modified().unwrap() != long_ago()
    }

    fn sync(&self, cards: &[CardNotes], known: &mut HashMap<i32, CardNotes>) -> (usize, Option<String>) {
        let turn = Turn::private();
        let done = sync(&self.0, cards, known, &turn, &AtomicBool::new(false));
        assert!(!turn.busy(), "очередь пишущих отдана");
        done
    }

    /// Недописанные временные файлы.
    fn temps(&self, folder: &str) -> Vec<String> {
        let names = fs::read_dir(self.at(folder)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
        names.filter(|n| n.ends_with(".tmp")).collect()
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn long_ago() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

/// Файл заявки без заметок — у каждого номера свой.
fn plain(id: i32) -> String {
    ticket_file(Some(&format!("Описание {id}")), &["Когда?"], &[], false).replace("901", &id.to_string())
}

/// Тот же файл с такими заметками — собран проверкой, а не `put`.
fn with(id: i32, notes: &[(&str, &str)]) -> String {
    let file = plain(id);
    let (head, tail) = halves(&file);
    format!("{head}{}{tail}", section(notes))
}

const A: (&str, &str) = ("28.12.2026 17:40", "позвонить");
const B: (&str, &str) = ("29.12.2026 09:05", "перезвонила");
const OLD: (&str, &str) = ("20.12.2026 08:00", "от прежней карточки");
const SINCE: &str = "28.12.2026 10:00";

#[test]
fn only_files_that_differ_from_their_cards_are_written_wherever_they_lie() {
    let base = Base::new();
    let to_write = [
        (911, "2026-10/911 — Не печатает.md"),
        (912, "без даты/912 — Без даты.md"),
        (913, "2026-11/913.md"),
        (914, "2025-01/914 — Прежнее название.md"),
    ];
    let to_leave = [
        ("2026-10/921 — Карточка без заметок.md", plain(921)),
        ("2026-10/922 — Уже записано.md", with(922, &[A, B])),
        ("2026-10/923 — Заметки прежней карточки.md", with(923, &[OLD])),
        ("2026-10/924 — Карточки нет.md", with(924, &[A])),
        ("2026-10/925 — Уже записано, CRLF.md", crlf(&with(925, &[A]))),
        ("2026-10/_index.md", "оглавление".to_string()),
    ];
    to_write.iter().for_each(|(id, rel)| base.lay(rel, plain(*id)));
    to_leave.iter().for_each(|(rel, text)| base.lay(rel, text));
    let mut cards: Vec<CardNotes> = to_write.iter().map(|(id, _)| card_notes(*id, SINCE, &[A, B])).collect();
    cards.extend([(921, vec![]), (922, vec![A, B]), (923, vec![]), (925, vec![A])].map(|(id, notes)| card_notes(id, SINCE, &notes)));
    let mut known = HashMap::new();
    assert_eq!(base.sync(&cards, &mut known), (4, None), "записаны четыре: где заметок ещё не было");
    for (id, rel) in to_write {
        assert_eq!(base.text(rel), with(id, &[A, B]), "{rel}");
    }
    for (rel, text) in &to_leave {
        assert_eq!(&base.text(rel), text, "{rel}: прежний до знака");
        assert!(!base.rewritten(rel), "{rel}: не переписан");
    }
    let want: HashMap<i32, CardNotes> = cards.iter().map(|c| (c.id, c.clone())).collect();
    assert_eq!(known, want, "сверены все карточки, у которых есть файл");
    assert!(base.temps("2026-10").is_empty(), "временных файлов не осталось");
    // следующий запуск программы сверяет всё заново — и ничего не пишет
    to_write.iter().for_each(|(id, rel)| base.lay(rel, with(*id, &[A, B])));
    assert_eq!(base.sync(&cards, &mut HashMap::new()), (0, None), "второй раз писать нечего");
    assert!(to_write.iter().all(|(_, rel)| !base.rewritten(rel)), "и файлы не тронуты");
}

#[test]
fn a_deleted_note_leaves_the_file_and_the_last_one_takes_the_section_with_it() {
    let base = Base::new();
    let rel = "2026-10/911 — Не печатает.md";
    base.lay(rel, plain(911));
    let mut known = HashMap::new();
    let mut texts = Vec::new();
    for notes in [&[A, B][..], &[B], &[], &[A]] {
        let done = base.sync(&[card_notes(911, SINCE, notes)], &mut known);
        texts.push((done, base.text(rel)));
    }
    let want = [with(911, &[A, B]), with(911, &[B]), plain(911), with(911, &[A])].map(|text| ((1, None), text));
    assert_eq!(texts, want, "две, одна, ни одной — файл как до заметок, и снова одна");
    // карточку завели заново: заметки прежней остаются
    let later = card_notes(911, "30.12.2026 10:00", &[("30.12.2026 11:00", "заново")]);
    assert_eq!(base.sync(&[later], &mut known), (1, None));
    assert_eq!(base.text(rel), with(911, &[A, ("30.12.2026 11:00", "заново")]), "заметка прежней карточки на месте");
}

/// Прежний файл заявки не удалился (был открыт) — их два, и какой откроет агент, неизвестно: заметки — в обоих.
#[test]
fn notes_go_into_every_file_of_the_ticket() {
    let base = Base::new();
    let both = ["2026-10/911 — Не печатает.md", "2026-10/911 — Прежнее название.md"];
    base.lay(both[0], plain(911));
    base.lay(both[1], with(911, &[OLD]));
    let mut known = HashMap::new();
    assert_eq!(base.sync(&[card_notes(911, SINCE, &[A])], &mut known), (2, None));
    assert_eq!(both.map(|rel| base.text(rel)), [with(911, &[A]), with(911, &[OLD, A])]);
    assert_eq!(base.sync(&[card_notes(911, SINCE, &[])], &mut known), (2, None), "удалённая уходит из обоих");
    assert_eq!(both.map(|rel| base.text(rel)), [plain(911), with(911, &[OLD])]);
    // имя у самого предела: временный рядом не создать. Один записан, другой нет — заявка не сверена, в другой раз снова
    let long = format!("2026-10/912 — {}.md", "a".repeat(241));
    base.lay("2026-10/912 — Не печатает.md", plain(912));
    base.lay(&long, plain(912));
    let (written, error) = base.sync(&[card_notes(912, SINCE, &[A])], &mut known);
    assert!(written == 1 && error.is_some(), "один из двух: {written}, {error:?}");
    assert!(!known.contains_key(&912), "второй файл ещё ждёт");
}

#[test]
fn a_card_checked_once_is_not_checked_again_until_its_notes_change() {
    let base = Base::new();
    let rel = "2026-10/911 — Не печатает.md";
    base.lay(rel, plain(911));
    let mut known = HashMap::new();
    let one = [card_notes(911, SINCE, &[A])];
    assert_eq!(base.sync(&one, &mut known), (1, None));
    base.lay(rel, plain(911));
    assert_eq!(base.sync(&one, &mut known), (0, None), "сверена в этот запуск — файл не читается");
    assert!(!base.rewritten(rel));
    assert_eq!(base.sync(&[card_notes(911, SINCE, &[A, B])], &mut known), (1, None), "заметок стало больше");
    assert_eq!(base.text(rel), with(911, &[A, B]));
    base.lay(rel, plain(911));
    assert_eq!(base.sync(&[card_notes(911, SINCE, &[A, B])], &mut HashMap::new()), (1, None), "новый запуск сверяет заново");
    assert_eq!(base.text(rel), with(911, &[A, B]));
}

#[test]
fn a_ticket_without_a_file_waits_for_it() {
    let base = Base::new();
    let cards = [card_notes(911, SINCE, &[A]), card_notes(912, SINCE, &[B])];
    let mut known = HashMap::new();
    assert_eq!(base.sync(&cards, &mut known), (0, None), "базы ещё нет — не ошибка");
    assert!(!base.0.join("tickets").exists(), "и папки ради заметок не заводятся");
    base.lay("2026-10/912 — Есть.md", plain(912));
    assert_eq!(base.sync(&cards, &mut known), (1, None), "файл одной есть");
    base.lay("2026-11/911 — Появился.md", plain(911));
    assert_eq!(base.sync(&cards, &mut known), (1, None), "файл другой появился — заметки в нём");
    assert_eq!(base.text("2026-11/911 — Появился.md"), with(911, &[A]));
    assert_eq!(base.text("2026-10/912 — Есть.md"), with(912, &[B]));
}

#[test]
fn a_users_own_file_with_the_number_in_its_name_is_never_touched() {
    let base = Base::new();
    let own = |n: usize| format!("2026-10/911 — мои мысли {n}.md");
    let words = "# Мысли\n\n## Мои заметки\n\nличное\n\n## Переписка\n";
    (0..8).for_each(|n| base.lay(&own(n), words));
    base.lay("2026-10/911 — Не печатает.md", plain(911));
    base.lay("2026-10/912 — только моё.md", words);
    base.lay("2026-10/913 — пустой.md", "");
    let cards = [911, 912, 913].map(|id| card_notes(id, SINCE, &[A]));
    assert_eq!(base.sync(&cards, &mut HashMap::new()), (1, None), "записан один — наш");
    assert_eq!(base.text("2026-10/911 — Не печатает.md"), with(911, &[A]), "заметки — в файле заявки");
    let mut others: Vec<String> = (0..8).map(own).collect();
    others.push("2026-10/912 — только моё.md".into());
    for rel in &others {
        assert_eq!((base.text(rel).as_str(), base.rewritten(rel)), (words, false), "{rel}");
    }
    assert_eq!(base.bytes("2026-10/913 — пустой.md"), b"", "пустой остаётся пустым");
}

#[test]
fn not_a_byte_around_the_section_is_lost() {
    let base = Base::new();
    let bom: String = sign(0xFEFF).to_string();
    let broken = |id| {
        let mut bytes = plain(id).into_bytes();
        bytes.extend(b"\n### 05.12.2026 10:00 \xE2\x80\x94 X\n\n\xCF\xF0\xE8\xE2\xE5\xF2\n"); // «Привет» в cp1251
        bytes
    };
    let huge = plain(914).replace("Описание 914", &"Очень длинное описание. ".repeat(110_000));
    let rows: [(i32, &str, Vec<u8>, bool); 4] = [
        (911, "2026-10/911 — Метка порядка байтов.md", format!("{bom}{}", plain(911)).into_bytes(), true),
        (912, "2026-10/912 — CRLF.md", crlf(&plain(912)).into_bytes(), true),
        // что с такими делать, карточка не говорит: не записать — можно, испортить — нет
        (913, "2026-10/913 — Не UTF-8.md", broken(913), false),
        (914, "2026-10/914 — Больше четырёх мегабайт.md", huge.into_bytes(), false),
    ];
    assert!(rows[3].2.len() > 4 * 1024 * 1024, "проверка сама: файл больше предела чтения");
    rows.iter().for_each(|(_, rel, bytes, _)| base.lay(rel, bytes));
    let cards: Vec<CardNotes> = rows.iter().map(|(id, ..)| card_notes(*id, SINCE, &[A])).collect();
    base.sync(&cards, &mut HashMap::new());
    let mut wrong = Vec::new();
    for (_, rel, before, must_have) in &rows {
        let after = base.bytes(rel);
        let mark = "\n## Переписка".as_bytes();
        let at = before.windows(mark.len()).position(|w| w == mark).unwrap() + 1;
        let (head, tail) = before.split_at(at);
        if !after.starts_with(head) || !after.ends_with(tail) {
            wrong.push(format!("{rel}: файл вокруг раздела другой"));
        }
        let noted = after.len() > before.len() && String::from_utf8_lossy(&after[head.len()..after.len() - tail.len()]).contains(A.1);
        if *must_have && !noted {
            wrong.push(format!("{rel}: заметки нет"));
        }
    }
    none_of(wrong);
}

#[test]
fn a_file_that_cannot_be_written_does_not_hold_the_others_and_is_tried_again() {
    let base = Base::new();
    // имя у самого предела: временный файл рядом («….1a2b.tmp») уже не создать — ни на Linux, ни на Windows
    let long = format!("2026-10/912 — {}.md", "a".repeat(241));
    let (first, last) = ("2026-10/911 — Первая.md", "2026-10/913 — Последняя.md");
    base.lay(first, plain(911));
    base.lay(&long, plain(912));
    base.lay(last, plain(913));
    let cards = [911, 912, 913].map(|id| card_notes(id, SINCE, &[A]));
    let mut known = HashMap::new();
    let (written, error) = base.sync(&cards, &mut known);
    assert_eq!(written, 2, "остальные записаны; ошибка: {error:?}");
    assert!(error.is_some_and(|e| !e.trim().is_empty()), "ошибка названа");
    assert_eq!((base.text(first), base.text(last)), (with(911, &[A]), with(913, &[A])));
    assert_eq!((base.text(&long), base.rewritten(&long)), (plain(912), false), "не записанный — прежний");
    assert!(base.temps("2026-10").is_empty(), "временных файлов не осталось");
    let (written, error) = base.sync(&cards, &mut known);
    assert!(written == 0 && error.is_some(), "следующий заход пробует его снова: {written}, {error:?}");
    fs::rename(base.at(&long), base.at("2026-10/912 — Короче.md")).unwrap();
    assert_eq!(base.sync(&cards, &mut known), (1, None), "мешать перестало — записан");
    assert_eq!(base.text("2026-10/912 — Короче.md"), with(912, &[A]));
}

/// Файл, что не открывается: на Linux — без прав (от root их мало — проверка запускает себя же от `nobody`, как в `ask.rs`), на Windows
/// его держит другая программа, а подменить даёт.
#[cfg(unix)]
struct Shut(PathBuf);

#[cfg(unix)]
impl Shut {
    fn new(path: &Path) -> Shut {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(fs::read(path).is_err(), "проверка сама: файл закрыт");
        Shut(path.into())
    }
    fn open(self) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o644)).unwrap();
    }
}

#[cfg(windows)]
struct Shut(fs::File);

#[cfg(windows)]
impl Shut {
    fn new(path: &Path) -> Shut {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_DELETE: u32 = 4;
        let held = fs::File::options().read(true).share_mode(SHARE_DELETE).open(path).unwrap();
        assert!(fs::read(path).is_err(), "проверка сама: файл закрыт");
        Shut(held)
    }
    fn open(self) {
        drop(self.0);
    }
}

/// true — проверка уже прошла в процессе `nobody`: root читает всё, и закрыть от него файл нельзя.
#[cfg(unix)]
fn ran_as_nobody(test: &str) -> bool {
    let id = std::process::Command::new("id").arg("-u").output().expect("id -u");
    if String::from_utf8_lossy(&id.stdout).trim() != "0" {
        return false;
    }
    let out = std::process::Command::new("setpriv")
        .args(["--reuid=65534", "--regid=65534", "--clear-groups"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .output()
        .expect("setpriv (util-linux) нужен, чтобы под root'ом закрыть файл от чтения");
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && said.contains("1 passed"), "от nobody:\n{said}");
    true
}

#[cfg(windows)]
fn ran_as_nobody(_test: &str) -> bool {
    false
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_and_is_never_written_over() {
    if ran_as_nobody("a_file_that_cannot_be_read_is_an_error_and_is_never_written_over") {
        return;
    }
    let base = Base::new();
    let (shut, other) = ("2026-10/911 — Закрыт.md", "2026-10/912 — Открыт.md");
    base.lay(shut, with(911, &[OLD]));
    base.lay(other, plain(912));
    let cards = [911, 912].map(|id| card_notes(id, SINCE, &[A]));
    let mut known = HashMap::new();
    let held = Shut::new(&base.at(shut));
    let (written, error) = base.sync(&cards, &mut known);
    held.open();
    assert_eq!(base.text(shut), with(911, &[OLD]), "не прочитан — не переписан");
    assert_eq!((written, base.text(other)), (1, with(912, &[A])), "остальные записаны; ошибка: {error:?}");
    assert!(error.is_some_and(|e| !e.trim().is_empty()), "ошибка названа, а не «всё сверено»");
    assert_eq!(base.sync(&cards, &mut known), (1, None), "отпустили — следующий заход его записал");
    assert_eq!(base.text(shut), with(911, &[OLD, A]));
}

#[test]
fn a_stopped_pass_leaves_the_rest_for_the_next_one() {
    let base = Base::new();
    const COUNT: usize = 400;
    let rel = |n: usize| format!("2026-10/{} — Заявка.md", 1000 + n);
    (0..COUNT).for_each(|n| base.lay(&rel(n), plain(1000 + n as i32)));
    let cards: Vec<CardNotes> = (0..COUNT).map(|n| card_notes(1000 + n as i32, SINCE, &[A])).collect();
    let mut known = HashMap::new();
    let turn = Turn::private();
    assert_eq!(sync(&base.0, &cards, &mut known, &turn, &AtomicBool::new(true)), (0, None), "остановлен до начала");
    assert!(known.is_empty() && !base.rewritten(&rel(0)), "ничего не сверено и не записано");
    // остановка на ходу: как только записан первый файл. Потоку, что её скажет, могли не дать времени — тогда ещё раз
    let cut = (0..5).any(|_| {
        (0..COUNT).for_each(|n| base.lay(&rel(n), plain(1000 + n as i32)));
        known.clear();
        let (stop, over) = (AtomicBool::new(false), AtomicBool::new(false));
        let (written, error) = std::thread::scope(|s| {
            s.spawn(|| {
                while !over.load(SeqCst) && !fs::metadata(base.at(&rel(0))).is_ok_and(|m| m.modified().unwrap() != long_ago()) {
                    std::thread::yield_now();
                }
                stop.store(true, SeqCst);
            });
            let done = sync(&base.0, &cards, &mut known, &turn, &stop);
            over.store(true, SeqCst);
            done
        });
        assert_eq!(error, None, "остановка — не ошибка");
        assert_eq!(written, known.len(), "сверено столько, сколько записано");
        assert!(written > 0, "первый файл записан");
        written < COUNT
    });
    assert!(cut, "остановленный заход дописал все {COUNT} файлов");
    let before = known.len();
    assert_eq!(base.sync(&cards, &mut known), (COUNT - before, None), "остальные — следующим заходом");
    assert!((0..COUNT).all(|n| base.text(&rel(n)) == with(1000 + n as i32, &[A])), "и все на месте");
}
