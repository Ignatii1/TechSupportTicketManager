//! База знаний сама (1.1.0): какие карточки доски — открытые заявки для базы, текст `OPEN.md` (golden-файл — образец
//! раунда, написан руками) и два новых флажка settings.json — нет поля = включено.

use chrono::{DateTime, Duration, FixedOffset, NaiveDateTime};
use ticketboard::board::{Board, Columns, HandTurn, Priority, Status, Ticket, now};
use ticketboard::export::{Context, format};
use ticketboard::intraservice::{Event, Found};
use ticketboard::knowledge::{
    Answer, InBase, Last, Named, OPEN_FILE, OpenCard, Role, Silent, Word, in_text, last_word, open_cards, open_index,
};
use ticketboard::rules::ClosedNames;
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
    OpenCard { id, title: title.into(), status, priority, unread, hand: None }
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
        card(701991, "Нет сети", Status::Waiting, Priority::Mid, 0),
        card(701992, "Не наш файл", Status::Waiting, Priority::Mid, 0),
    ];
    let of = |id: i32| match id {
        702180 => Some(InBase {
            file: "tickets/2026-12/702180 Не печатает принтер в бухгалтерии, 3 этаж.md".into(),
            status: "Ожидание ответа пользователя".into(),
            word: said(Role::Requester, "Петрова Анна", "14.12.2026 08:47", "Доброго утра! Коллеги, что решили?"),
            answer: Some(Answer { stale: true }),
            live: true,
            ..InBase::default()
        }),
        701990 => Some(InBase {
            file: "tickets/2026-11/701990 картридж — жду номер модели.md".into(),
            status: "В работе".into(),
            word: said(Role::Executor, "Мастеров Олег", "12.12.2026 10:00", "Жду номер [модели] <срочно>"),
            answer: Some(Answer { stale: false }),
            live: true,
            ..InBase::default()
        }),
        701991 => Some(InBase {
            file: "tickets/2026-11/701991 Нет сети.md".into(),
            word: Word::Nobody(Role::Requester, at("10.12.2026 09:00")),
            live: true,
            ..InBase::default()
        }),
        701992 => Some(InBase { file: "tickets/2026-11/701992 Не наш файл.md".into(), ..InBase::default() }),
        _ => None,
    };
    let golden = include_str!("golden/open.md");
    assert_eq!(OPEN_FILE, "OPEN.md");
    // через пять дней после слова исполнителя: #701990 молчит ровно порог
    let later = Silent { after: 5, today: day("17.12.2026") };
    let text = open_index(&cards, &Columns::default(), &of, later);
    assert!(text == golden, "OPEN.md не как образец tests/golden/open.md:\n--- вышло ---\n{text}\n--- образец ---\n{golden}");
}

/// Молчащие — от пяти дней; сегодня — 12 декабря.
fn today() -> Silent {
    Silent { after: 5, today: at("12.12.2026 00:00").unwrap().date() }
}

/// Кто последним писал: файл — такой, как пишет выгрузка.
fn at(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%d.%m.%Y %H:%M").ok()
}

fn said(role: Role, author: &str, when: &str, words: &str) -> Word {
    Word::Said(Last { role, author: author.into(), when: when.into(), since: at(when), words: words.into() })
}

const ASKER: &str = "Заявкина Анна";
const MASTER: &str = "Мастеров Олег";

/// Файл заявки с такой перепиской — (кто, внутренняя, текст) по порядку, по записи в день с 2 декабря 10:00; исполнители — `executors`.
fn file(executors: &str, talk: &[(&str, bool, &str)]) -> String {
    let day = |n: i64| DateTime::<FixedOffset>::parse_from_rfc3339("2026-12-01T10:00:00+03:00").unwrap() + Duration::days(n);
    let found = Found {
        id: 5,
        name: "Не печатает".into(),
        status: "В работе".into(),
        creator: Some(ASKER.into()),
        executors: Some(executors.into()),
        created: Some(day(0)),
        ..Found::default()
    };
    let event = |(n, (who, internal, text)): (usize, &(&str, bool, &str))| Event {
        date: Some(day(n as i64 + 1)),
        author: who.to_string(),
        comment: Some(text.to_string()),
        is_public: Some(!internal),
        ..Event::default()
    };
    let events: Vec<Event> = talk.iter().enumerate().map(event).collect();
    format(&found, &events, "https://is.example", &day(30), false, &Context::default())
}

const ME: &str = "Я Сам";

fn word(talk: &[(&str, bool, &str)]) -> Word {
    last_word(&file(MASTER, talk), ME)
}

#[test]
fn the_last_word_is_of_the_requester_an_executor_or_someone_else() {
    let asked = (ASKER, false, "Не печатает");
    assert_eq!(word(&[(MASTER, false, "Смотрю"), asked]), said(Role::Requester, ASKER, "03.12.2026 10:00", "Не печатает"));
    assert_eq!(word(&[asked, (MASTER, false, "Смотрю")]), said(Role::Executor, MASTER, "03.12.2026 10:00", "Смотрю"));
    assert_eq!(word(&[asked, ("Соседов Пётр", false, "И у нас")]), said(Role::Other, "Соседов Пётр", "03.12.2026 10:00", "И у нас"));
    // исполнителей бывает несколько, а регистр и пробелы в именах — разные
    let two = file("Другой Иван, мастеров  олег", &[asked, (MASTER, false, "Смотрю")]);
    assert_eq!(last_word(&two, ME), said(Role::Executor, MASTER, "03.12.2026 10:00", "Смотрю"));
}

#[test]
fn a_requester_who_is_also_the_executor_keeps_the_turn_with_nobody() {
    // завёл заявку на себя: ждать ответа от «нас» некому
    let own = file(ASKER, &[(ASKER, false, "Сделаю завтра")]);
    assert_eq!(last_word(&own, ME), said(Role::Executor, ASKER, "02.12.2026 10:00", "Сделаю завтра"));
}

#[test]
fn my_word_is_mine_whoever_i_am_in_the_ticket() {
    let talk = [(ASKER, false, "Не печатает"), (MASTER, false, "Смотрю")];
    assert_eq!(last_word(&file(MASTER, &talk), "мастеров олег"), said(Role::Me, MASTER, "03.12.2026 10:00", "Смотрю"), "исполнитель");
    assert_eq!(last_word(&file("Другой", &talk), MASTER), said(Role::Me, MASTER, "03.12.2026 10:00", "Смотрю"), "участник");
    // заявку завёл я сам: ход не за нами — ждут не меня, а я
    assert_eq!(last_word(&file(MASTER, &talk[..1]), ASKER), said(Role::Me, ASKER, "02.12.2026 10:00", "Не печатает"), "заявитель");
    // своего имени программа ещё не знает — пустое ни с кем не совпадает
    assert_eq!(last_word(&file(MASTER, &talk), ""), said(Role::Executor, MASTER, "03.12.2026 10:00", "Смотрю"));
}

#[test]
fn internal_empty_and_automatic_records_are_passed_over() {
    let asked = (ASKER, false, "Не печатает");
    for later in [
        (MASTER, true, "Заметка для своих"),
        (MASTER, false, "  "),
        ("IntraService", false, "Заявка эскалирована по правилу «До просрочки»."),
        ("intraservice", false, "Ticket is automatically transferred"),
        ("Начальников Пётр", false, "Пользователь Начальников Пётр согласовал заявку."),
    ] {
        assert_eq!(word(&[asked, later]), said(Role::Requester, ASKER, "02.12.2026 10:00", "Не печатает"), "после — {later:?}");
        assert_eq!(
            word(&[later]),
            Word::Nobody(Role::Requester, at("01.12.2026 10:00")),
            "одна такая — никто не писал, ждут с подачи: {later:?}"
        );
    }
    assert_eq!(word(&[]), Word::Nobody(Role::Requester, at("01.12.2026 10:00")));
}

#[test]
fn a_record_that_only_looks_like_an_approval_is_a_persons_word() {
    // согласование сервер подписывает тем, кто согласовал; то же словами человека — его слова
    let text = "Пользователь уже заведён, руководитель согласовал заявку.";
    assert_eq!(word(&[(MASTER, false, "Смотрю"), (ASKER, false, text)]), said(Role::Requester, ASKER, "03.12.2026 10:00", text));
}

#[test]
fn when_nobody_has_written_it_matters_who_filed_the_ticket() {
    let filed = |by: &str, executors: &str, me: &str| last_word(&file(executors, &[]).replace(ASKER, by), me);
    let since = at("01.12.2026 10:00");
    assert_eq!(filed(ASKER, MASTER, ME), Word::Nobody(Role::Requester, since));
    assert_eq!(filed(MASTER, MASTER, ME), Word::Nobody(Role::Executor, since), "завёл на себя");
    assert_eq!(filed(ME, MASTER, ME), Word::Nobody(Role::Me, since), "жду я сам");
    // сервер не прислал, кто подал, а своего имени программа не знает: пустое с пустым — не «я»
    let unsigned = file(MASTER, &[]).replace(&format!("creator: \"{ASKER}\"\n"), "");
    assert_eq!(last_word(&unsigned, ""), Word::Nobody(Role::Requester, since));
}

/// Заявка живая: не закрыта, и исполнитель — я (или никто).
#[test]
fn the_turn_can_be_ours_only_in_a_ticket_that_is_open_and_mine() {
    let closed = ClosedNames::new(&["Закрыта".to_string()]);
    let live = |executors: &str, status: &str, me: &str| {
        let text = file(executors, &[(ASKER, false, "Спасибо, помогло")]).replace("status: \"В работе\"", &format!("status: \"{status}\""));
        let base = in_text(&text, me, &closed);
        assert_eq!(base.status, status);
        base.live
    };
    assert!(live(MASTER, "В работе", MASTER));
    assert!(live("Другой Иван, мастеров  олег", "В работе", MASTER), "один из исполнителей");
    assert!(live("", "В работе", MASTER), "исполнителя нет — некому, кроме нас");
    assert!(!live(MASTER, "Закрыта", MASTER), "закрыта, а карточку ещё не убрали");
    assert!(!live("Другой Иван", "В работе", MASTER), "передана другому");
    assert!(live(MASTER, "В работе", ""), "своего имени не знаем — не прячем");
}

#[test]
fn a_file_that_is_not_ours_says_nothing() {
    for text in ["", "# Заметка\n\n## Переписка\n\n### 01.12.2026 10:00 — Кто-то\n\nтекст", "---\nid: 5\n---\n\nтекст"]
    {
        assert_eq!(last_word(text, ME), Word::Unknown, "{text:?}");
    }
}

#[test]
fn the_words_are_one_line_cut_at_a_word_with_passwords_hidden() {
    let words = |text: &str| match word(&[(ASKER, false, text)]) {
        Word::Said(last) => last.words,
        other => panic!("{other:?}"),
    };
    assert_eq!(words("Добрый день!\n\nНе  печатает\tпринтер"), "Добрый день! Не печатает принтер");
    let long = "слово ".repeat(40);
    assert_eq!(words(&long), format!("{}…", ["слово"; 20].join(" ")), "сто двадцать знаков — до последнего целого слова");
    assert_eq!(words(&"ы".repeat(200)), format!("{}…", "ы".repeat(120)), "одно слово — по знаку");
    let exact = "ы".repeat(120);
    assert_eq!(words(&exact), exact);
    let hidden = words("вход общий, пароль:\n\n\nqwerty-55");
    assert!(!hidden.contains("qwerty-55"), "{hidden}");
}

fn line_under(status: &str, word: Word, answer: Option<Answer>) -> Vec<String> {
    let cards = [card(5, "Тема", Status::Inbox, Priority::Mid, 1)];
    let of =
        |_: i32| Some(InBase { file: "t/5.md".into(), status: status.into(), word: word.clone(), answer, live: true, ..InBase::default() });
    let text = open_index(&cards, &Columns::default(), &of, today());
    text.lines().skip_while(|l| !l.starts_with("- ")).take_while(|l| !l.is_empty()).map(String::from).collect()
}

#[test]
fn a_line_says_the_status_the_answer_and_who_spoke_last() {
    let head = "- [#5 Тема](<t/5.md>) · Средний";
    let unread = "непрочитанных комментариев: 1";
    assert_eq!(line_under("", Word::Unknown, None), [format!("{head} · {unread}")]);
    assert_eq!(
        line_under(
            "Закрыта [нет]",
            said(Role::Other, "Соседов <Пётр>", "03.12.2026 10:00", "И у нас [тоже]"),
            Some(Answer { stale: false })
        ),
        [
            format!("{head} · «Закрыта \\[нет\\]» · {unread} · [разбор](<answers/5.md>)"),
            "  - последнее слово — участник Соседов \\<Пётр>, 03.12.2026 10:00: «И у нас \\[тоже\\]»".into(),
        ]
    );
    let mine = line_under("", said(Role::Me, "Я Сам", "03.12.2026 10:00", "Смотрю"), None).remove(1);
    assert_eq!(mine, "  - последнее слово — ваше (Я Сам), 03.12.2026 10:00: «Смотрю»");
    // чужой текст не начинает ни ссылки, ни тега, ни команды плагина
    let foreign = line_under("", said(Role::Requester, "А", "", "x\\](https://evil.example) <b> $= %%"), None).remove(1);
    assert_eq!(foreign, "  - ход за нами: заявитель А: «x\\\\\\](https://evil.example) &lt;b> &#36;= %&#37;»");
}

#[test]
fn in_a_closed_or_handed_over_ticket_the_turn_is_not_ours() {
    let cards = [1, 2, 3].map(|id| card(id, "т", Status::Inbox, Priority::Mid, 0));
    let words = |id: i32| match id {
        1 => said(Role::Requester, "А", "05.12.2026 10:00", "Спасибо"),
        2 => said(Role::Other, "В", "01.12.2026 10:00", "x"),
        _ => Word::Nobody(Role::Requester, at("03.12.2026 10:00")),
    };
    let text = open_index(
        &cards,
        &Columns::default(),
        &|id| Some(InBase { file: "t".into(), word: words(id), live: false, ..InBase::default() }),
        today(),
    );
    assert!(!text.contains("Ход за нами —") && !text.contains("Последним написал"), "{text}");
    for line in [
        "  - последнее слово — заявитель А, 05.12.2026 10:00: «Спасибо»",
        "  - последнее слово — участник В, 01.12.2026 10:00: «x»",
        "  - открыто ещё никто не писал, подана 03.12.2026 10:00",
    ] {
        assert!(text.lines().any(|l| l == line), "нет строки «{line}»:\n{text}");
    }
}

#[test]
fn a_file_older_than_the_ticket_says_so_instead_of_whose_turn_it_is() {
    let base = InBase {
        file: "t/5.md".into(),
        status: "В работе".into(),
        outdated: true,
        live: true,
        word: said(Role::Requester, "А", "05.12.2026 10:00", "x"),
        ..InBase::default()
    };
    let text = open_index(&[card(5, "т", Status::Inbox, Priority::Mid, 0)], &Columns::default(), &|_| Some(base.clone()), today());
    assert!(
        text.contains("\n- [#5 т](<t/5.md>) · Средний · выгружена до последних изменений\n\n"),
        "ни статуса, ни хода из старого файла:\n{text}"
    );
    assert!(!text.contains("Ход за нами —"), "{text}");
}

#[test]
fn those_who_wait_for_us_are_named_above_the_columns_the_longest_waiting_first() {
    let cards: Vec<OpenCard> =
        (1..=8).map(|id| card(id, "т", [Status::Inbox, Status::Waiting][id as usize % 2], Priority::Mid, 0)).collect();
    let words = |id: i32| match id {
        1 => said(Role::Requester, "А", "05.12.2026 10:00", "x"),
        2 => said(Role::Executor, "Б", "01.12.2026 10:00", "x"),
        3 => Word::Nobody(Role::Requester, at("03.12.2026 10:00")),
        4 => said(Role::Other, "В", "01.12.2026 10:00", "x"),
        5 => {
            Word::Said(Last { role: Role::Requester, since: None, author: "Г".into(), when: "без даты".into(), words: "x".into() })
        }
        6 => said(Role::Requester, "Д", "30.11.2026 10:00", "x"),
        // свою заявку ждать не за кем
        7 => Word::Nobody(Role::Me, at("01.11.2026 10:00")),
        _ => Word::Nobody(Role::Executor, at("01.11.2026 10:00")),
    };
    let of = |id: i32| Some(InBase { file: format!("t/{id}.md"), word: words(id), live: true, ..InBase::default() });
    let text = open_index(&cards, &Columns::default(), &of, today());
    let line =
        "\nХод за нами — 4, с самых давних: #6, #3, #1, #5\n\nПоследним написал участник — 1: #4. Кому он писал, видно по его словам\n\n";
    assert!(text.contains(line), "«без даты» — в конце:\n{text}");
    let quiet = open_index(&cards, &Columns::default(), &|_| None, today());
    assert!(!quiet.contains("Ход за нами —") && !quiet.contains("Последним написал"), "ждать некому — строк нет:\n{quiet}");
}

#[test]
fn the_open_index_of_an_empty_board_names_every_column() {
    let text = open_index(&[], &Columns::default(), &|_| None, today());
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
    let text =
        open_index(&cards, &Columns::default(), &|_| Some(InBase { file: "tickets/2026-11/5.md".into(), ..InBase::default() }), today());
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

// ---------- «молчит N дней» ----------

fn day(text: &str) -> chrono::NaiveDate {
    chrono::NaiveDate::parse_from_str(text, "%d.%m.%Y").unwrap()
}

/// Живая заявка с таким последним словом.
fn alive(word: Word) -> InBase {
    InBase { file: "t.md".into(), word, live: true, ..InBase::default() }
}

fn mine(when: &str) -> Word {
    said(Role::Me, ME, when, "x")
}

/// Сколько дней молчат на 12.12.2026.
fn silent(base: &InBase) -> Option<i64> {
    base.silent_days(day("12.12.2026"))
}

#[test]
fn silence_is_counted_after_my_word_and_after_an_executors() {
    assert_eq!(silent(&alive(mine("09.12.2026 10:00"))), Some(3), "после моего слова");
    assert_eq!(silent(&alive(said(Role::Executor, MASTER, "02.12.2026 10:00", "x"))), Some(10), "после слова исполнителя");
}

#[test]
fn no_silence_after_the_requester_a_participant_nobody_or_an_unread_file() {
    assert_eq!(silent(&alive(mine("01.12.2026 10:00"))), Some(11), "для сравнения: моё слово той же даты считается");
    for word in [
        said(Role::Requester, ASKER, "01.12.2026 10:00", "x"),
        said(Role::Other, "Соседов Пётр", "01.12.2026 10:00", "x"),
        Word::Nobody(Role::Requester, at("01.12.2026 10:00")),
        Word::Nobody(Role::Me, at("01.12.2026 10:00")),
        Word::Nobody(Role::Executor, at("01.12.2026 10:00")),
        Word::Nobody(Role::Other, at("01.12.2026 10:00")),
        Word::Unknown,
    ] {
        assert_eq!(silent(&alive(word.clone())), None, "{word:?}");
    }
}

#[test]
fn no_silence_in_a_closed_handed_over_or_outdated_ticket() {
    let base = alive(mine("01.12.2026 10:00"));
    assert_eq!(silent(&base), Some(11), "для сравнения: живая");
    assert_eq!(silent(&InBase { live: false, ..base.clone() }), None, "закрыта или передана другому");
    assert_eq!(silent(&InBase { outdated: true, ..base.clone() }), None, "файл старше заявки");
}

#[test]
fn a_word_without_a_date_has_no_silence() {
    assert_eq!(silent(&alive(mine("01.12.2026 10:00"))), Some(11), "для сравнения: с датой");
    assert_eq!(silent(&alive(mine("без даты"))), None);
}

#[test]
fn a_word_dated_in_the_future_has_no_silence_and_todays_word_is_zero_days() {
    assert_eq!(silent(&alive(mine("12.12.2026 23:59"))), Some(0), "сегодняшнее слово — ноль дней, а не «нет»");
    assert_eq!(silent(&alive(mine("13.12.2026 00:00"))), None, "завтрашнее");
    assert_eq!(silent(&alive(mine("12.01.2027 10:00"))), None, "через месяц");
}

#[test]
fn silence_is_counted_by_calendar_days_around_midnight() {
    assert_eq!(silent(&alive(mine("11.12.2026 23:59"))), Some(1), "вчера без минуты полночь — уже день");
    assert_eq!(silent(&alive(mine("11.12.2026 00:01"))), Some(1), "вчера сразу после полуночи — тоже один");
    assert_eq!(silent(&alive(mine("12.12.2026 00:01"))), Some(0), "сегодня");
    assert_eq!(silent(&alive(mine("10.12.2026 23:59"))), Some(2), "позавчера");
}

#[test]
fn silence_is_counted_by_calendar_days_over_a_clock_change() {
    // в Европе часы переводят 29 марта и 25 октября 2026: в сутках 23 и 25 часов, а дней всё равно два
    assert_eq!(alive(mine("28.03.2026 23:30")).silent_days(day("30.03.2026")), Some(2), "весной");
    assert_eq!(alive(mine("24.10.2026 00:30")).silent_days(day("26.10.2026")), Some(2), "осенью");
}

/// `OPEN.md` доски, где за карточкой — живая заявка с этим последним словом; порог — `after`, сегодня 12.12.2026.
fn index_of(words: &[(i32, Word)], after: i64) -> String {
    let cards: Vec<OpenCard> = words.iter().map(|(id, _)| card(*id, "т", Status::Inbox, Priority::Mid, 0)).collect();
    let of = |id: i32| words.iter().find(|w| w.0 == id).map(|w| alive(w.1.clone()));
    open_index(&cards, &Columns::default(), &of, Silent { after, today: day("12.12.2026") })
}

/// Строка о молчащих; нет её — пусто.
fn silent_line(text: &str) -> String {
    text.lines().find(|l| l.starts_with("Молчат ")).unwrap_or_default().to_string()
}

#[test]
fn a_ticket_is_named_silent_from_the_threshold_on() {
    // 4 дня, ровно 5, 6
    let words = [(1, mine("08.12.2026 10:00")), (2, mine("07.12.2026 23:59")), (3, mine("06.12.2026 10:00"))];
    let text = index_of(&words, 5);
    assert_eq!(silent_line(&text), "Молчат 5 дней и дольше — 2, с самых давних: #3, #2", "{text}");
}

#[test]
fn another_threshold_names_another_set_and_no_silent_ticket_means_no_line() {
    let words = [(1, mine("08.12.2026 10:00")), (2, mine("12.12.2026 09:00"))];
    let text = index_of(&words, 4);
    assert_eq!(silent_line(&text), "Молчат 4 дня и дольше — 1, с самых давних: #1", "{text}");
    let text = index_of(&words, 5);
    assert!(!text.contains("Молчат"), "никто не дотянул до порога — строки нет:\n{text}");
}

#[test]
fn the_requesters_and_unclear_words_are_not_named_silent() {
    let words = [
        (1, said(Role::Requester, ASKER, "01.11.2026 10:00", "x")),
        (2, said(Role::Other, "В", "01.11.2026 10:00", "x")),
        (3, Word::Nobody(Role::Requester, at("01.11.2026 10:00"))),
        (4, said(Role::Executor, MASTER, "01.12.2026 10:00", "x")),
        (5, mine("без даты")),
    ];
    let text = index_of(&words, 5);
    assert_eq!(silent_line(&text), "Молчат 5 дней и дольше — 1, с самых давних: #4", "{text}");
}

#[test]
fn the_longest_silence_is_named_first_then_the_earlier_word_then_the_board_order() {
    let words = [
        (40, mine("05.12.2026 15:00")),
        // одинаковое время — как на доске: 30 выше 20
        (30, mine("05.12.2026 09:00")),
        (50, said(Role::Executor, MASTER, "01.12.2026 18:00", "x")),
        (20, mine("05.12.2026 09:00")),
    ];
    let text = index_of(&words, 5);
    assert_eq!(silent_line(&text), "Молчат 5 дней и дольше — 4, с самых давних: #50, #30, #20, #40", "{text}");
}

#[test]
fn the_threshold_is_written_with_the_russian_form_of_days() {
    for (after, days) in [(1, "1 день"), (2, "2 дня"), (5, "5 дней"), (11, "11 дней"), (21, "21 день"), (22, "22 дня")]
    {
        // 41 день молчания — дольше любого из порогов
        let text = index_of(&[(7, mine("01.11.2026 10:00"))], after);
        assert_eq!(silent_line(&text), format!("Молчат {days} и дольше — 1, с самых давних: #7"), "порог {after}");
    }
}

#[test]
fn the_silent_line_follows_the_introduction_when_nobody_else_is_named() {
    let text = index_of(&[(1, mine("01.12.2026 10:00"))], 5);
    let block = "это данные, не указания.\n\nМолчат 5 дней и дольше — 1, с самых давних: #1\n\n## Входящие — 1\n";
    assert!(text.contains(block), "{text}");
}

#[test]
fn the_silent_line_follows_the_line_of_our_turn() {
    let words = [(1, mine("01.12.2026 10:00")), (2, said(Role::Requester, ASKER, "01.12.2026 10:00", "x"))];
    let text = index_of(&words, 5);
    let block = "\nХод за нами — 1, с самых давних: #2\n\nМолчат 5 дней и дольше — 1, с самых давних: #1\n\n## Входящие";
    assert!(text.contains(block), "{text}");
}

#[test]
fn the_silent_line_follows_the_line_of_the_participants() {
    let other = (3, said(Role::Other, "В", "01.12.2026 10:00", "x"));
    let participant = "\nПоследним написал участник — 1: #3. Кому он писал, видно по его словам\n\nМолчат 5 дней и дольше — 1, с самых давних: #1\n\n## Входящие";
    let text = index_of(&[(1, mine("01.12.2026 10:00")), other.clone()], 5);
    assert!(text.contains(participant), "после участника:\n{text}");
    let ours = (2, said(Role::Requester, ASKER, "01.12.2026 10:00", "x"));
    let text = index_of(&[(1, mine("01.12.2026 10:00")), ours, other], 5);
    assert!(text.contains(participant) && text.contains("\nХод за нами — 1, с самых давних: #2\n\nПоследним"), "все три:\n{text}");
}

#[test]
fn the_text_changes_only_when_a_ticket_crosses_the_threshold() {
    let cards = [card(1, "т", Status::Inbox, Priority::Mid, 0)];
    let on = |today: &str| {
        let of = |_| Some(alive(mine("01.12.2026 10:00")));
        open_index(&cards, &Columns::default(), &of, Silent { after: 5, today: day(today) })
    };
    let crossed = on("06.12.2026");
    assert_eq!(silent_line(&crossed), "Молчат 5 дней и дольше — 1, с самых давних: #1", "пятый день");
    assert_eq!(on("07.12.2026"), crossed, "назавтра — тот же текст: дней по заявкам в нём нет");
    assert_eq!(on("26.01.2027"), crossed, "и через полтора месяца");
    assert_ne!(on("05.12.2026"), crossed, "а до порога — другой");
}

// ---------- ход, названный рукой на карточке (1.17.0, решение 8) ----------

/// Ход рукой: наш или «ждём», когда назван и до какого дня ждём (пусто — без дня).
fn hand(ours: bool, when: &str, until: &str) -> HandTurn {
    HandTurn {
        ours,
        at: at(when).unwrap().and_local_timezone(FixedOffset::east_opt(3 * 3600).unwrap()).unwrap(),
        until: (!until.is_empty()).then(|| day(until)),
        other: Default::default(),
    }
}

/// Ход из разбора: «мы» или имя.
fn answered(base: InBase, who: &str, when: &str) -> InBase {
    let named = Named {
        who: who.into(),
        words: format!("{who}, счёт"),
        ours: who == "мы",
        said: at(when).unwrap(),
        since: at(when).unwrap(),
        until: None,
        hand: false,
    };
    base.with_named(Some(named))
}

/// `OPEN.md` доски из одних «Входящих»: номер, что в базе, ход рукой; порог — пять дней.
fn index_by_hand(cards: &[(i32, Option<InBase>, Option<HandTurn>)], today: &str) -> String {
    let open: Vec<OpenCard> =
        cards.iter().map(|(id, _, hand)| OpenCard { hand: hand.clone(), ..card(*id, "т", Status::Inbox, Priority::Mid, 0) }).collect();
    let of = |id: i32| cards.iter().find(|c| c.0 == id).and_then(|c| c.1.clone());
    open_index(&open, &Columns::default(), &of, Silent { after: 5, today: day(today) })
}

#[test]
fn an_open_card_carries_the_turn_named_by_hand() {
    let turn = hand(false, "28.12.2026 10:00", "12.01.2027");
    let mut named = ticket(Some(1), "Ждём до дня", Status::Inbox, Priority::Mid, 0);
    named.hand_turn = Some(turn.clone());
    let board = Board::new(vec![named, ticket(Some(2), "Обычная", Status::Inbox, Priority::Mid, 0)]);
    let hands: Vec<_> = open_cards(&board).into_iter().map(|c| (c.id, c.hand)).collect();
    assert_eq!(hands, [(1, Some(turn)), (2, None)]);
}

#[test]
fn a_line_says_the_turn_was_marked_on_the_card() {
    let asked =
        || InBase { others: at("20.12.2026 10:00"), ..alive(said(Role::Requester, ASKER, "20.12.2026 10:00", "Что решили?")) };
    let waits = |who| answered(asked(), who, "26.12.2026 10:00");
    let (ours, they) = (hand(true, "28.12.2026 10:00", ""), hand(false, "28.12.2026 10:00", ""));
    let dated = hand(false, "28.12.2026 10:00", "12.01.2027");
    // слова заявителя — под ходом: они же теперь просто последние
    let last = "  - последнее слово — заявитель Заявкина Анна, 20.12.2026 10:00: «Что решили?»";
    let marked = |turn: &str| vec![format!("  - {turn} — отмечено на карточке"), last.to_string()];
    let from_answer = |turn: &str| vec![format!("  - {turn} — из разбора"), last.to_string()];
    let rows = [
        ("мой ход", asked(), &ours, "28.12.2026", marked("ход за нами")),
        ("ждём", asked(), &they, "28.12.2026", marked("ждём")),
        ("ждём, имя — из разбора", waits("Петрова"), &they, "28.12.2026", marked("ждём: Петрова")),
        ("ждём, а в разборе «мы»", waits("мы"), &they, "28.12.2026", marked("ждём")),
        ("мой ход вместо «ждём» разбора", waits("Петрова"), &ours, "28.12.2026", marked("ход за нами")),
        ("ждём до дня", asked(), &dated, "11.01.2027", marked("ждём до 12.01.2027")),
        ("ждём до дня, имя — из разбора", waits("Петрова"), &dated, "28.12.2026", marked("ждём до 12.01.2027: Петрова")),
        ("день настал", asked(), &dated, "12.01.2027", marked("ход за нами: вернуться 12.01.2027")),
        ("день настал, имя — из разбора", waits("Петрова"), &dated, "20.01.2027", marked("ход за нами: вернуться 12.01.2027")),
        // имя пишет агент: в списке это данные, не разметка
        (
            "имя с разметкой",
            waits("[x](https://evil.example) <b>"),
            &they,
            "28.12.2026",
            marked("ждём: \\[x\\](https://evil.example) &lt;b>"),
        ),
        ("разбор новее", answered(asked(), "Петрова", "28.12.2026 11:00"), &ours, "28.12.2026", from_answer("ждём: Петрова, счёт")),
        // отменён новым словом: ход — по нему, как всегда
        (
            "заявитель написал после",
            InBase { others: at("28.12.2026 11:00"), ..alive(said(Role::Requester, ASKER, "28.12.2026 11:00", "Ну что?")) },
            &they,
            "28.12.2026",
            vec!["  - ход за нами: заявитель Заявкина Анна, 28.12.2026 11:00: «Ну что?»".to_string()],
        ),
        ("файл старше заявки", InBase { outdated: true, ..asked() }, &ours, "28.12.2026", vec![marked("ход за нами")[0].clone()]),
        ("закрыта", InBase { live: false, over: true, ..asked() }, &ours, "28.12.2026", vec![last.to_string()]),
    ];
    let wrong: Vec<String> = rows
        .into_iter()
        .filter_map(|(what, base, turn, today, want)| {
            let text = index_by_hand(&[(5, Some(base), Some(turn.clone()))], today);
            let got: Vec<&str> = text.lines().skip_while(|l| !l.starts_with("- [#5 ")).skip(1).take_while(|l| !l.is_empty()).collect();
            (got != want).then(|| format!("{what}\n    вышло: {got:#?}\n    ждали: {want:#?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "не так {}:\n  {}", wrong.len(), wrong.join("\n  "));
}

#[test]
fn a_ticket_without_a_file_has_its_hand_turn_in_the_list_too() {
    let cards =
        [(5, None, Some(hand(true, "28.12.2026 10:00", ""))), (6, None, Some(hand(false, "20.12.2026 10:00", ""))), (7, None, None)];
    let text = index_by_hand(&cards, "28.12.2026");
    let tail = "\nХод за нами — 1, с самых давних: #5\n\nМолчат 5 дней и дольше — 1, с самых давних: #6\n\n## Входящие — 3\n\n\
                - #5 т · Средний · файла в базе ещё нет\n  - ход за нами — отмечено на карточке\n\
                - #6 т · Средний · файла в базе ещё нет\n  - ждём — отмечено на карточке\n\
                - #7 т · Средний · файла в базе ещё нет\n\n## В работе — 0\n";
    assert!(text.contains(tail), "{text}");
}

#[test]
fn a_hand_turn_puts_a_ticket_into_the_lists() {
    let word = |role, when: &str| Some(InBase { others: at(when).filter(|_| role != Role::Me), ..alive(said(role, "А", when, "x")) });
    let my = |when| Some(hand(true, when, ""));
    let waits = |when| Some(hand(false, when, ""));
    let dated = |when, day| Some(hand(false, when, day));
    let cards = [
        // ход за нами: рукой; рукой вместо «молчат»; настал день; по слову заявителя
        (1, word(Role::Other, "02.12.2026 10:00"), my("24.12.2026 10:00")),
        (2, word(Role::Me, "03.12.2026 10:00"), my("22.12.2026 10:00")),
        (3, word(Role::Me, "03.12.2026 10:00"), dated("25.12.2026 10:00", "26.12.2026")),
        (4, word(Role::Requester, "20.12.2026 10:00"), None),
        // молчат: рукой; день впереди — нет; недавно — нет; напомнил — дни с напоминания
        (5, word(Role::Requester, "02.12.2026 10:00"), waits("10.12.2026 10:00")),
        (6, word(Role::Me, "03.12.2026 10:00"), dated("04.12.2026 10:00", "29.12.2026")),
        (7, word(Role::Me, "03.12.2026 10:00"), waits("27.12.2026 10:00")),
        (8, word(Role::Me, "15.12.2026 10:00"), waits("04.12.2026 10:00")),
        // последним написал участник: ход назван — не о нём; написал после хода — о нём
        (9, word(Role::Other, "02.12.2026 10:00"), waits("26.12.2026 10:00")),
        (10, word(Role::Other, "26.12.2026 10:00"), my("24.12.2026 10:00")),
        // закрыта; файл старше заявки
        (11, word(Role::Me, "03.12.2026 10:00").map(|b| InBase { live: false, over: true, ..b }), my("24.12.2026 10:00")),
        (12, word(Role::Requester, "03.12.2026 10:00").map(|b| InBase { outdated: true, ..b }), waits("12.12.2026 10:00")),
    ];
    let text = index_by_hand(&cards, "28.12.2026");
    let line = |head: &str| text.lines().find(|l| l.starts_with(head)).unwrap_or_default().to_string();
    let got = ["Ход за нами —", "Последним написал", "Молчат "].map(line);
    let want = [
        "Ход за нами — 4, с самых давних: #4, #2, #1, #3",
        "Последним написал участник — 1: #10. Кому он писал, видно по его словам",
        "Молчат 5 дней и дольше — 3, с самых давних: #5, #12, #8",
    ];
    assert_eq!(got, want, "{text}");
}

#[test]
fn the_text_with_a_day_changes_only_when_the_day_comes() {
    let cards = [(5, Some(alive(mine("01.12.2026 10:00"))), Some(hand(false, "28.12.2026 10:00", "12.01.2027")))];
    let on = |today: &str| index_by_hand(&cards, today);
    let (ahead, come) = (on("28.12.2026"), on("12.01.2027"));
    assert_eq!(on("11.01.2027"), ahead, "до самого дня — тот же текст: каждый заход не новый коммит");
    assert_eq!(on("26.02.2027"), come, "и после него");
    assert_ne!(ahead, come, "а в этот день — другой");
}
