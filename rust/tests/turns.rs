//! Доска по ходу (1.17.0, docs/HISTORY.md «1.17.0», решения 2–6 и 9, проверки 1–6): в какой колонке карточка, что говорит отметка, в каком
//! порядке карточки стоят и что значит положить карточку в другую колонку. Четыре источника: последнее слово в файле заявки, строка «Ход» разбора,
//! ход, названный рукой, и слова, что услышало окно. Имена и заявки придуманы.

use chrono::{FixedOffset, NaiveDate, NaiveDateTime};
use serde_json::Map;
use std::collections::HashMap;
use std::fmt::Debug;
use ticketboard::board::{Board, Date, Filter, HandTurn, Priority, Rules, Status, Ticket};
use ticketboard::export::{Context, format};
use ticketboard::intraservice::{Event, Found};
use ticketboard::knowledge::{Heard, InBase, Mark, Named, in_text};
use ticketboard::pages::Turn;
use ticketboard::rules::ClosedNames;
use ticketboard::turns::{Act, Place, Side, act, columns, place, stepped};

const ME: &str = "Мастеров Олег Ильич";
/// Второй исполнитель.
const MATE: &str = "Сидоров Семён";
const EXECUTORS: &str = "Мастеров Олег Ильич, Сидоров Семён";
const ASKER: &str = "Заявкина Анна Петровна";
/// Не заявитель и не исполнитель.
const THIRD: &str = "Травина Тамара Андреевна";

/// Все строки таблицы, где вышло не то, — разом: первая не прячет остальных.
#[track_caller]
fn check<T: PartialEq + Debug>(rows: impl IntoIterator<Item = (String, T, T)>) {
    let rows: Vec<_> = rows.into_iter().collect();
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

/// То же время с поясом +03:00: часы самой записи, а не этого компьютера.
fn moment(text: &str) -> Date {
    at(text).and_local_timezone(FixedOffset::east_opt(3 * 3600).unwrap()).unwrap()
}

fn closed() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string(), "Ожидание ответа с автозакрытием".to_string()])
}

/// Что с заявкой в базе.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    /// Файл свежий, заявка открыта, исполнитель — я.
    Usual,
    /// Файла в базе нет.
    NoFile,
    /// Файл есть, но не от выгрузки.
    Alien,
    /// Файл отстал от заявки.
    Outdated,
    Closed,
    /// Исполнитель — другой.
    Handed,
}

/// Случай: переписка в файле (кто, когда; «~» перед именем — внутренняя запись), строка «Ход» разбора («мы» или имя, когда записан), ход рукой.
#[derive(Clone, Copy)]
struct Case<'a> {
    state: State,
    talk: &'a [(&'a str, &'a str)],
    answer: Option<(&'a str, &'a str)>,
    hand: Option<Hand<'a>>,
    today: &'a str,
}

/// Наш ли, когда назван, до какого дня ждём (пусто — без дня).
type Hand<'a> = (bool, &'a str, &'a str);

const BARE: Case = Case { state: State::Usual, talk: &[], answer: None, hand: None, today: "28.12.2026" };

fn mine(when: &str) -> Option<Hand<'_>> {
    Some((true, when, ""))
}

fn waits(when: &str) -> Option<Hand<'_>> {
    Some((false, when, ""))
}

fn until<'a>(when: &'a str, day: &'a str) -> Option<Hand<'a>> {
    Some((false, when, day))
}

fn hand((ours, when, until): Hand) -> HandTurn {
    HandTurn { ours, at: moment(when), until: (!until.is_empty()).then(|| day(until)), other: Map::new() }
}

fn named((who, written): (&str, &str)) -> Named {
    Named::of(Turn { who: who.into(), words: format!("{who}, дело"), ours: who == "мы", date: None }, at(written))
}

/// Что программа знает о заявке из её файла и разбора: файл — такой, как пишет выгрузка; подана 01.12.2026 в 10:00.
fn base_by(creator: &str, c: &Case) -> InBase {
    let found = Found {
        id: 702180,
        name: "Не печатает".into(),
        status: if c.state == State::Closed { "Закрыта" } else { "В работе" }.into(),
        creator: Some(creator.into()),
        executors: Some(if c.state == State::Handed { MATE } else { EXECUTORS }.into()),
        created: Some(moment("01.12.2026 10:00")),
        ..Found::default()
    };
    let event = |&(who, when): &(&str, &str)| Event {
        date: (when != "без даты").then(|| moment(when)),
        author: who.trim_start_matches('~').into(),
        comment: Some("Что решили?".into()),
        is_public: Some(!who.starts_with('~')),
        ..Event::default()
    };
    let events: Vec<Event> = c.talk.iter().map(event).collect();
    let text = format(&found, &events, "https://is.example", &moment("30.12.2026 10:00"), false, &Context::default());
    let text = if c.state == State::Alien { "# Мои записи\n" } else { text.as_str() };
    let base = in_text(text, ME, &closed());
    InBase { file: "t/702180.md".into(), outdated: c.state == State::Outdated, ..base }.with_named(c.answer.map(named))
}

fn base(c: &Case) -> InBase {
    base_by(ASKER, c)
}

/// Карточка во «Входящих», статус в Интрасервисе — «В работе»: сами по себе они говорят «Мой ход».
fn card(c: &Case) -> Ticket {
    let mut t = Ticket::new(moment("01.12.2026 10:00"));
    t.title = "Не печатает".into();
    t.intraservice_id = Some(702180);
    t.external_status = Some("В работе".into());
    t.hand_turn = c.hand.map(hand);
    t
}

/// «колонка | отметка | разряд | с каких пор»; у отметки с датой порядок — по дню.
fn shown(p: &Place) -> String {
    let mark = p.mark.as_ref().map_or_else(String::new, Mark::text);
    let dated = matches!(p.mark, Some(Mark::Due | Mark::Waits { until: Some(_), .. }));
    let format = if dated { "%d.%m.%Y" } else { "%d.%m.%Y %H:%M" };
    let since = p.order.1.map_or("—".to_string(), |d| d.format(format).to_string());
    format!("{:?} | {mark} | {} | {since}", p.side, p.order.0)
}

fn placed(c: &Case, base: &InBase) -> String {
    let base = (c.state != State::NoFile).then_some(base);
    shown(&place(&card(c), base, &closed(), day(c.today), 5))
}

#[track_caller]
fn check_places<const N: usize>(rows: [(&str, Case, &str); N]) {
    check(rows.map(|(what, c, want)| (what.to_string(), placed(&c, &base(&c)), want.to_string())));
}

/// Ничего не известно: по карточке — «Мой ход» (она во «Входящих»), без отметки.
const UNKNOWN: &str = "Mine |  | 3 | —";

// ---------- 1. чей ход по последнему слову ----------

#[test]
fn the_last_word_says_whose_turn_it_is() {
    let talk = |talk| Case { talk, ..BARE };
    check_places([
        ("заявитель", talk(&[(ME, "26.12.2026 10:00"), (ASKER, "27.12.2026 10:00")]), "Mine | ваш ход | 1 | 27.12.2026 10:00"),
        ("заявитель, давно: ждут нас, а не мы", talk(&[(ASKER, "02.12.2026 10:00")]), "Mine | ваш ход | 1 | 02.12.2026 10:00"),
        ("заявитель, без даты", talk(&[(ASKER, "без даты")]), "Mine | ваш ход | 1 | —"),
        ("никто ещё не ответил — с подачи", talk(&[]), "Mine | ваш ход | 1 | 01.12.2026 10:00"),
        (
            "третий: прочесть больше некому",
            talk(&[(ME, "26.12.2026 10:00"), (THIRD, "27.12.2026 10:00")]),
            "Mine | пишет: Травина Т.А. | 2 | 27.12.2026 10:00",
        ),
        ("третий, давно: это не «молчат»", talk(&[(THIRD, "02.12.2026 10:00")]), "Mine | пишет: Травина Т.А. | 2 | 02.12.2026 10:00"),
        ("третий, без даты", talk(&[(THIRD, "без даты")]), "Mine | пишет: Травина Т.А. | 2 | —"),
        ("я, вчера", talk(&[(ASKER, "26.12.2026 10:00"), (ME, "27.12.2026 10:00")]), "Waiting |  | 0 | 27.12.2026 10:00"),
        ("я, день до порога", talk(&[(ME, "24.12.2026 00:01")]), "Waiting |  | 0 | 24.12.2026 00:01"),
        ("я, ровно порог", talk(&[(ME, "23.12.2026 23:59")]), "Silent | молчат 5 д | 0 | 23.12.2026 23:59"),
        ("я, завтрашним числом: часы сервера спешат", talk(&[(ME, "29.12.2026 10:00")]), "Waiting |  | 0 | 29.12.2026 10:00"),
        ("другой исполнитель, вчера", talk(&[(MATE, "27.12.2026 10:00")]), "Waiting |  | 0 | 27.12.2026 10:00"),
        ("другой исполнитель, давно", talk(&[(MATE, "16.12.2026 10:00")]), "Silent | молчат 12 д | 0 | 16.12.2026 10:00"),
        (
            "внутренняя запись после слова заявителя — не слово",
            talk(&[(ASKER, "20.12.2026 10:00"), ("~Травина Тамара Андреевна", "27.12.2026 10:00")]),
            "Mine | ваш ход | 1 | 20.12.2026 10:00",
        ),
    ]);
}

#[test]
fn my_word_without_a_date_still_means_we_wait() {
    // стоит она во «Входящих»: сама карточка сказала бы «Мой ход»
    let c = Case { talk: &[(ME, "без даты")], ..BARE };
    let p = place(&card(&c), Some(&base(&c)), &closed(), day(c.today), 5);
    assert_eq!((p.side, p.mark), (Side::Waiting, None), "дней не сосчитать, а ход не наш");
}

#[test]
fn a_ticket_nobody_wrote_in_and_filed_by_us_goes_by_the_card() {
    // подал её я сам или другой исполнитель: ни нас не ждут, ни мы
    check([ME, MATE].map(|creator| (creator.to_string(), placed(&BARE, &base_by(creator, &BARE)), UNKNOWN.to_string())));
}

#[test]
fn a_named_turn_of_the_answer_decides_the_place() {
    let asked: &[(&str, &str)] = &[(ASKER, "20.12.2026 10:00")];
    let third: &[(&str, &str)] = &[(THIRD, "20.12.2026 10:00")];
    let my: &[(&str, &str)] = &[(ME, "01.12.2026 10:00")];
    let with = |talk, answer| Case { talk, answer: Some(answer), ..BARE };
    check_places([
        ("ждём названного", with(asked, ("Петрова", "26.12.2026 10:00")), "Waiting | ждём: Петрова | 0 | 26.12.2026 10:00"),
        ("ждём названного, порог", with(asked, ("Петрова", "23.12.2026 23:59")), "Silent | ждём 5 д: Петрова | 0 | 23.12.2026 23:59"),
        ("наш, хотя последним писал я", with(my, ("мы", "20.12.2026 10:00")), "Mine | ваш ход | 1 | 20.12.2026 10:00"),
        ("назван — третий уже не «пишет»", with(third, ("мы", "21.12.2026 10:00")), "Mine | ваш ход | 1 | 21.12.2026 10:00"),
        ("третий написал после", with(third, ("мы", "19.12.2026 10:00")), "Mine | пишет: Травина Т.А. | 2 | 20.12.2026 10:00"),
    ]);
}

// ---------- 2. ничего не известно: по статусу и колонке ----------

#[test]
fn a_ticket_nothing_is_known_about_goes_by_its_column_and_status() {
    // во всех файлах, где он есть, последним писал заявитель: в свежем это «ваш ход», а здесь верить нечему
    let c = Case { talk: &[(ASKER, "20.12.2026 10:00")], ..BARE };
    let bases = [State::NoFile, State::Alien, State::Outdated, State::Closed, State::Handed].map(|state| Case { state, ..c });
    let waiting = "Waiting |  | 1 | —";
    let cards = [
        (Status::Inbox, None, UNKNOWN),
        (Status::InProgress, None, UNKNOWN),
        (Status::Waiting, None, waiting),
        (Status::Waiting, Some("В процессе"), waiting),
        (Status::Inbox, Some("В процессе"), UNKNOWN),
        (Status::Inbox, Some("Ожидание"), UNKNOWN),
        (Status::Inbox, Some("Нужно ожидание ответа"), UNKNOWN),
        (Status::Inbox, Some("Ожидание ответа пользователя"), waiting),
        (Status::InProgress, Some("ожидание ОТВЕТА от поставщика"), waiting),
        // закрытый статус начинается с тех же слов — но ждать в закрытой некого
        (Status::Inbox, Some("Ожидание ответа с автозакрытием"), UNKNOWN),
    ];
    let mut rows = Vec::new();
    for c in &bases {
        for (status, external, want) in cards {
            let t = Ticket { status, external_status: external.map(String::from), ..card(c) };
            let base = (c.state != State::NoFile).then(|| base(c));
            let got = shown(&place(&t, base.as_ref(), &closed(), day(c.today), 5));
            rows.push((format!("{:?}, {status:?}, {external:?}", c.state), got, want.to_string()));
        }
    }
    check(rows);
}

#[test]
fn the_same_status_waits_when_the_settings_do_not_call_it_closed() {
    let t = Ticket { external_status: Some("Ожидание ответа с автозакрытием".into()), ..card(&BARE) };
    let got = shown(&place(&t, None, &ClosedNames::new(&["Закрыта".to_string()]), day("28.12.2026"), 5));
    assert_eq!(got, "Waiting |  | 1 | —", "закрытый ли статус, говорят настройки");
}

#[test]
fn a_known_turn_does_not_look_at_the_column_or_the_status() {
    let places = |status, external: &str, talk| {
        let c = Case { talk, ..BARE };
        let t = Ticket { status, external_status: Some(external.into()), ..card(&c) };
        shown(&place(&t, Some(&base(&c)), &closed(), day(c.today), 5))
    };
    let (asked, answered) = (&[(ASKER, "27.12.2026 10:00")], &[(ME, "27.12.2026 10:00")]);
    check([
        (
            "«Ждёт ответа», а заявитель ответил".to_string(),
            places(Status::Waiting, "Ожидание ответа пользователя", asked),
            "Mine | ваш ход | 1 | 27.12.2026 10:00".to_string(),
        ),
        ("«В работе», а ответил я".into(), places(Status::InProgress, "В процессе", answered), "Waiting |  | 0 | 27.12.2026 10:00".into()),
    ]);
}

#[test]
fn a_card_without_a_number_goes_by_its_column() {
    let own = |status| Ticket { status, intraservice_id: None, external_status: None, ..card(&BARE) };
    check(
        [(Status::Inbox, UNKNOWN), (Status::InProgress, UNKNOWN), (Status::Waiting, "Waiting |  | 1 | —")]
            .map(|(status, want)| (format!("{status:?}"), shown(&place(&own(status), None, &closed(), day("28.12.2026"), 5)), want.into())),
    );
}

#[test]
fn a_done_card_stands_in_done_whatever_is_known() {
    let c = Case { talk: &[(ASKER, "27.12.2026 10:00")], answer: Some(("мы", "27.12.2026 11:00")), ..BARE };
    let done = |hand_turn| {
        let t = Ticket { status: Status::Done, hand_turn, ..card(&c) };
        let p = place(&t, Some(&base(&c)), &closed(), day(c.today), 5);
        (p.side, p.mark)
    };
    let hands = [None, mine("27.12.2026 12:00"), waits("27.12.2026 12:00"), until("27.12.2026 12:00", "28.12.2026")];
    // карточка не в «Готово» — для сравнения: что известно, то на месте
    let open = place(&card(&c), Some(&base(&c)), &closed(), day(c.today), 5);
    assert_eq!((open.side, open.mark), (Side::Mine, Some(Mark::Ours)));
    check(hands.map(|h| (format!("рукой: {h:?}"), done(h.map(hand)), (Side::Done, None))));
}

// ---------- 4. ход, названный рукой ----------

#[test]
fn a_hand_turn_needs_neither_a_file_nor_a_number() {
    let with = |hand| Case { state: State::NoFile, hand, ..BARE };
    let rows = [
        ("мой ход", with(mine("26.12.2026 10:00")), "Mine | ваш ход | 1 | 26.12.2026 10:00"),
        ("мой ход, давно", with(mine("01.12.2026 10:00")), "Mine | ваш ход | 1 | 01.12.2026 10:00"),
        ("ждём", with(waits("26.12.2026 10:00")), "Waiting | ждём | 0 | 26.12.2026 10:00"),
        ("ждём, день до порога", with(waits("24.12.2026 00:01")), "Waiting | ждём | 0 | 24.12.2026 00:01"),
        ("ждём, порог", with(waits("23.12.2026 23:59")), "Silent | ждём 5 д | 0 | 23.12.2026 23:59"),
        ("ждём до дня", with(until("26.12.2026 10:00", "12.01.2027")), "Waiting | ждём до 12.01 | 2 | 12.01.2027"),
        ("день настал", with(until("20.12.2026 10:00", "28.12.2026")), "Mine | пора вернуться | 0 | 28.12.2026"),
    ];
    check_places(rows);
    // и без номера — то же
    check(rows.map(|(what, c, want)| {
        let t = Ticket { intraservice_id: None, external_status: None, ..card(&c) };
        (format!("без номера: {what}"), shown(&place(&t, None, &closed(), day(c.today), 5)), want.to_string())
    }));
}

#[test]
fn a_hand_turn_stands_until_somebody_else_writes() {
    // назван 26.12 в 10:00:30; в файле — минуты
    let (my, they) = (mine("26.12.2026 10:00:30"), waits("26.12.2026 10:00:30"));
    let with = |talk, hand| Case { talk, hand, ..BARE };
    let (ours, theirs) = ("Mine | ваш ход | 1 | 26.12.2026 10:00", "Waiting | ждём | 0 | 26.12.2026 10:00");
    check_places([
        ("заявитель писал до «ждём»", with(&[(ASKER, "25.12.2026 10:00")], they), theirs),
        ("никто не ответил, а сказано «ждём»", with(&[], they), theirs),
        ("третий писал до «ждём»", with(&[(THIRD, "25.12.2026 10:00")], they), theirs),
        ("третий писал до «мой ход»", with(&[(THIRD, "25.12.2026 10:00")], my), ours),
        ("я писал до «мой ход»", with(&[(ME, "25.12.2026 10:00")], my), ours),
        // минута та же — не новее, следующая — новее
        ("заявитель, та же минута, «ждём»", with(&[(ASKER, "26.12.2026 10:00")], they), theirs),
        ("третий, та же минута, «мой ход»", with(&[(THIRD, "26.12.2026 10:00")], my), ours),
        ("заявитель, следующая минута, «ждём»", with(&[(ASKER, "26.12.2026 10:01")], they), "Mine | ваш ход | 1 | 26.12.2026 10:01"),
        ("третий после «ждём»", with(&[(THIRD, "26.12.2026 10:01")], they), "Mine | пишет: Травина Т.А. | 2 | 26.12.2026 10:01"),
        ("третий после «мой ход»", with(&[(THIRD, "26.12.2026 10:01")], my), "Mine | пишет: Травина Т.А. | 2 | 26.12.2026 10:01"),
        ("другой исполнитель после «ждём»", with(&[(MATE, "26.12.2026 10:01")], they), "Waiting |  | 0 | 26.12.2026 10:01"),
        ("другой исполнитель после «мой ход»", with(&[(MATE, "26.12.2026 10:01")], my), "Waiting |  | 0 | 26.12.2026 10:01"),
        ("внутренняя запись после — не слово", with(&[("~Травина Тамара Андреевна", "27.12.2026 10:00")], they), theirs),
        (
            "ответили, и я сказал спасибо: ждать уже нечего",
            with(&[(ASKER, "27.12.2026 10:00"), (ME, "27.12.2026 11:00")], they),
            "Waiting |  | 0 | 27.12.2026 11:00",
        ),
    ]);
}

#[test]
fn my_own_word_ends_my_turn_and_moves_the_days_of_waiting() {
    let with = |talk, hand| Case { talk, hand, ..BARE };
    check_places([
        (
            "«мой ход», и я ответил",
            with(&[(ASKER, "20.12.2026 10:00"), (ME, "26.12.2026 10:01")], mine("26.12.2026 10:00:30")),
            "Waiting |  | 0 | 26.12.2026 10:01",
        ),
        (
            "ответил в ту же минуту — ещё мой",
            with(&[(ME, "26.12.2026 10:00")], mine("26.12.2026 10:00:30")),
            "Mine | ваш ход | 1 | 26.12.2026 10:00",
        ),
        (
            "«ждём», и я напомнил: дни — с напоминания",
            with(&[(ME, "26.12.2026 10:00")], waits("10.12.2026 10:00")),
            "Waiting | ждём | 0 | 26.12.2026 10:00",
        ),
        (
            "напомнил, и снова молчат",
            with(&[(ME, "20.12.2026 10:00")], waits("10.12.2026 10:00")),
            "Silent | ждём 8 д | 0 | 20.12.2026 10:00",
        ),
        (
            "сказал «ждём» позже своего слова: дни — с хода",
            with(&[(ME, "10.12.2026 10:00")], waits("26.12.2026 10:00")),
            "Waiting | ждём | 0 | 26.12.2026 10:00",
        ),
    ]);
}

#[test]
fn a_hand_turn_counts_for_an_outdated_or_foreign_ticket_but_not_for_a_closed_one() {
    let with = |state, talk, hand| Case { state, talk, hand, ..BARE };
    let asked: &[(&str, &str)] = &[(ASKER, "20.12.2026 10:00")];
    let (my, they, dated) = (mine("26.12.2026 10:00"), waits("26.12.2026 10:00"), until("26.12.2026 10:00", "28.12.2026"));
    let (ours, theirs) = ("Mine | ваш ход | 1 | 26.12.2026 10:00", "Waiting | ждём | 0 | 26.12.2026 10:00");
    check_places([
        ("файл отстал, мой ход", with(State::Outdated, asked, my), ours),
        ("файл отстал, ждём", with(State::Outdated, asked, they), theirs),
        ("файл отстал, а в нём слово новее хода", with(State::Outdated, &[(ASKER, "27.12.2026 10:00")], they), UNKNOWN),
        ("исполнитель другой, мой ход", with(State::Handed, asked, my), ours),
        ("исполнитель другой, ждём", with(State::Handed, asked, they), theirs),
        ("исполнитель другой, заявитель написал после", with(State::Handed, &[(ASKER, "27.12.2026 10:00")], they), UNKNOWN),
        ("файл не от выгрузки", with(State::Alien, asked, my), ours),
        ("закрыта, мой ход", with(State::Closed, asked, my), UNKNOWN),
        ("закрыта, ждём", with(State::Closed, asked, they), UNKNOWN),
        ("закрыта, а день настал", with(State::Closed, asked, dated), UNKNOWN),
    ]);
}

#[test]
fn of_the_hand_and_the_answer_the_later_one_counts() {
    let asked: &[(&str, &str)] = &[(ASKER, "02.12.2026 10:00")];
    let with = |answer, hand| Case { talk: asked, answer: Some(answer), hand, ..BARE };
    let theirs = "Waiting | ждём: Петрова | 0 | 26.12.2026 11:00";
    let ours = "Mine | ваш ход | 1 | 26.12.2026 11:00";
    check_places([
        ("рука позже: мой ход", with(("Петрова", "26.12.2026 10:00"), mine("26.12.2026 11:00")), ours),
        ("разбор позже: ждём", with(("Петрова", "26.12.2026 11:00"), mine("26.12.2026 10:00")), theirs),
        ("разбор позже: мой ход", with(("мы", "26.12.2026 11:00"), waits("26.12.2026 10:00")), ours),
        // секунды не в счёт: у файла их нет
        ("та же минута — рука", with(("Петрова", "26.12.2026 11:00:50"), mine("26.12.2026 11:00:10")), ours),
        ("следующая минута — разбор", with(("Петрова", "26.12.2026 11:00:00"), mine("26.12.2026 10:59:59")), theirs),
        ("разбор позже — дата руки снята", with(("Петрова", "26.12.2026 11:00"), until("26.12.2026 10:00", "12.01.2027")), theirs),
        // «ждём» рукой: кого — помнит разбор
        ("ждём рукой после «ждём» разбора — имя остаётся", with(("Петрова", "26.12.2026 10:00"), waits("26.12.2026 11:00")), theirs),
        (
            "ждём рукой после «мы» разбора — имени нет",
            with(("мы", "26.12.2026 10:00"), waits("26.12.2026 11:00")),
            "Waiting | ждём | 0 | 26.12.2026 11:00",
        ),
        (
            "дни — от руки, имя — из разбора",
            with(("Петрова", "10.12.2026 10:00"), waits("20.12.2026 11:00")),
            "Silent | ждём 8 д: Петрова | 0 | 20.12.2026 11:00",
        ),
        (
            "ждём до дня — с именем",
            with(("Петрова", "26.12.2026 10:00"), until("26.12.2026 11:00", "12.01.2027")),
            "Waiting | ждём до 12.01: Петрова | 2 | 12.01.2027",
        ),
    ]);
}

#[test]
fn words_after_both_turns_are_judged_against_the_later_one() {
    // разбор, рука и слово идут одно за другим 26.12: своё слово сдвигает «ждём» разбора, но разбор от этого не становится позже руки
    let with = |talk, answer, hand| Case { talk, answer: Some(answer), hand, ..BARE };
    let my: &[(&str, &str)] = &[(ASKER, "20.12.2026 10:00"), (ME, "26.12.2026 12:00")];
    check_places([
        (
            "ждём Петрову, рукой «мой ход», я ответил: ход сделан",
            with(my, ("Петрова", "26.12.2026 10:00"), mine("26.12.2026 11:00")),
            "Waiting |  | 0 | 26.12.2026 12:00",
        ),
        (
            "ждём Петрову, рукой «ждём до», я напомнил: дата на месте",
            with(my, ("Петрова", "26.12.2026 10:00"), until("26.12.2026 11:00", "12.01.2027")),
            "Waiting | ждём до 12.01: Петрова | 2 | 12.01.2027",
        ),
        (
            "рукой «ждём до», разбор позже, я напомнил: по разбору",
            with(my, ("Петрова", "26.12.2026 11:00"), until("26.12.2026 10:00", "12.01.2027")),
            "Waiting | ждём: Петрова | 0 | 26.12.2026 12:00",
        ),
        (
            "рукой «ждём», разбор позже — «мы», я ответил: ход сделан, а прежнее «ждём» не вернулось",
            with(my, ("мы", "26.12.2026 11:00"), waits("26.12.2026 10:00")),
            "Waiting |  | 0 | 26.12.2026 12:00",
        ),
        (
            "ждали Петрову, она написала, рукой «ждём»: кого — уже не сказать",
            with(&[("Петрова", "26.12.2026 10:30")], ("Петрова", "26.12.2026 10:00"), waits("26.12.2026 11:00")),
            "Waiting | ждём | 0 | 26.12.2026 11:00",
        ),
        (
            "заявитель написал после обоих",
            with(&[(ASKER, "26.12.2026 12:00")], ("Петрова", "26.12.2026 10:00"), waits("26.12.2026 11:00")),
            "Mine | ваш ход | 1 | 26.12.2026 12:00",
        ),
    ]);
}

#[test]
fn a_hand_turn_is_one_more_named_turn_by_its_own_clock() {
    // 23:40 по часам карточки: в другом поясе это был бы и другой день
    let turn = |h| InBase::default().with_hand(Some(&hand(h))).named.map(|n| (n.ours, n.since, n.until, n.hand, n.who));
    let since = at("26.12.2026 23:40");
    check([
        ("мой ход".to_string(), turn((true, "26.12.2026 23:40", "")), Some((true, since, None, true, String::new()))),
        ("ждём".into(), turn((false, "26.12.2026 23:40", "")), Some((false, since, None, true, String::new()))),
        (
            "ждём до дня".into(),
            turn((false, "26.12.2026 23:40", "12.01.2027")),
            Some((false, since, Some(day("12.01.2027")), true, String::new())),
        ),
    ]);
    let known = base(&Case { talk: &[(ASKER, "20.12.2026 10:00")], answer: Some(("Петрова", "26.12.2026 10:00")), ..BARE });
    assert!(known.named.as_ref().is_some_and(|n| !n.hand), "ход из разбора — не рукой");
    assert_eq!(known.clone().with_hand(None), known, "рукой не назван — всё как было");
}

// ---------- 5. «ждём» до дня ----------

/// Назван 26.12 в 10:00: ждём до 12.01.
fn back<'a>(today: &'a str, talk: &'a [(&'a str, &'a str)]) -> Case<'a> {
    Case { talk, hand: until("26.12.2026 10:00", "12.01.2027"), today, ..BARE }
}

const AHEAD: &str = "Waiting | ждём до 12.01 | 2 | 12.01.2027";
const DUE: &str = "Mine | пора вернуться | 0 | 12.01.2027";

#[test]
fn a_ticket_put_off_waits_till_its_day_and_then_comes_back() {
    check_places([
        ("в тот же вечер", back("26.12.2026", &[]), AHEAD),
        ("через пять дней — не «молчат»", back("31.12.2026", &[]), AHEAD),
        ("канун", back("11.01.2027", &[]), AHEAD),
        ("этот день", back("12.01.2027", &[]), DUE),
        ("назавтра — всё ещё пора", back("13.01.2027", &[]), DUE),
        ("и через месяц", back("12.02.2027", &[]), DUE),
        ("вопрос заявителя был раньше", back("28.12.2026", &[(ASKER, "20.12.2026 10:00")]), AHEAD),
        ("вопрос заявителя был раньше, день настал", back("12.01.2027", &[(ASKER, "20.12.2026 10:00")]), DUE),
    ]);
}

#[test]
fn somebody_elses_word_takes_the_day_off() {
    let asked = "Mine | ваш ход | 1 | 28.12.2026 10:00";
    check_places([
        ("заявитель до дня", back("28.12.2026", &[(ASKER, "28.12.2026 10:00")]), asked),
        ("и в сам день ход просто наш", back("12.01.2027", &[(ASKER, "28.12.2026 10:00")]), asked),
        ("заявитель в сам день", back("12.01.2027", &[(ASKER, "12.01.2027 09:00")]), "Mine | ваш ход | 1 | 12.01.2027 09:00"),
        ("третий", back("28.12.2026", &[(THIRD, "28.12.2026 10:00")]), "Mine | пишет: Травина Т.А. | 2 | 28.12.2026 10:00"),
        ("другой исполнитель", back("12.01.2027", &[(MATE, "11.01.2027 10:00")]), "Waiting |  | 0 | 11.01.2027 10:00"),
        (
            "заявитель, а за ним я — до дня",
            back("12.01.2027", &[(ASKER, "28.12.2026 10:00"), (ME, "10.01.2027 10:00")]),
            "Waiting |  | 0 | 10.01.2027 10:00",
        ),
    ]);
}

#[test]
fn my_own_word_before_the_day_keeps_it_and_on_the_day_ends_it() {
    let my = |when| [(ME, when)];
    let (early, eve, midnight, morning, later) =
        (my("28.12.2026 10:00"), my("11.01.2027 23:59"), my("12.01.2027 00:00"), my("12.01.2027 09:00"), my("15.01.2027 09:00"));
    check_places([
        ("напомнил до дня", back("28.12.2026", &early), AHEAD),
        ("напомнил давно, день впереди — не «молчат»", back("08.01.2027", &early), AHEAD),
        ("напомнил до дня, день настал", back("12.01.2027", &early), DUE),
        ("напомнил накануне в 23:59", back("12.01.2027", &eve), DUE),
        ("написал в сам день, в полночь", back("12.01.2027", &midnight), "Waiting | ждём | 0 | 12.01.2027 00:00"),
        ("написал в сам день", back("12.01.2027", &morning), "Waiting | ждём | 0 | 12.01.2027 09:00"),
        ("написал позже", back("15.01.2027", &later), "Waiting | ждём | 0 | 15.01.2027 09:00"),
        ("написал в сам день, день до порога", back("16.01.2027", &morning), "Waiting | ждём | 0 | 12.01.2027 09:00"),
        ("написал в сам день, и снова молчат", back("17.01.2027", &morning), "Silent | ждём 5 д | 0 | 12.01.2027 09:00"),
    ]);
}

#[test]
fn a_day_that_is_already_here_when_it_is_named() {
    let named = |talk, day| Case { talk, hand: until("12.01.2027 10:00", day), today: "12.01.2027", ..BARE };
    check_places([
        ("сегодня", named(&[], "12.01.2027"), DUE),
        ("завтра", named(&[], "13.01.2027"), "Waiting | ждём до 13.01 | 2 | 13.01.2027"),
        ("вчера", named(&[], "11.01.2027"), "Mine | пора вернуться | 0 | 11.01.2027"),
        // слово того же дня, но сказано до того, как назвали день, — не ответ на него
        ("писал утром, назвал днём", named(&[(ME, "12.01.2027 09:00")], "12.01.2027"), DUE),
        ("писал в ту же минуту", named(&[(ME, "12.01.2027 10:00")], "12.01.2027"), DUE),
        ("писал минутой позже", named(&[(ME, "12.01.2027 10:01")], "12.01.2027"), "Waiting | ждём | 0 | 12.01.2027 10:01"),
    ]);
}

#[test]
fn the_name_of_the_answer_stays_when_the_day_is_over() {
    let c = |today, talk| Case { answer: Some(("Петрова", "25.12.2026 10:00")), ..back(today, talk) };
    check_places([
        ("день впереди", c("28.12.2026", &[]), "Waiting | ждём до 12.01: Петрова | 2 | 12.01.2027"),
        ("день настал", c("12.01.2027", &[]), DUE),
        ("в этот день я напомнил", c("12.01.2027", &[(ME, "12.01.2027 09:00")]), "Waiting | ждём: Петрова | 0 | 12.01.2027 09:00"),
    ]);
}

#[test]
fn only_the_silent_column_counts_as_silent() {
    // по отметке считает и отбирает кнопка «Молчат · N»: в ней — те же карточки, что в колонке «Молчат»
    let long_ago: &[(&str, &str)] = &[(ME, "01.12.2026 10:00")];
    let with = |hand, today| Case { talk: long_ago, hand, today, ..BARE };
    let rows = [
        ("ждём до дня, шестнадцать дней", with(until("26.12.2026 10:00", "12.01.2027"), "11.01.2027"), (Side::Waiting, false)),
        ("день настал", with(until("20.12.2026 10:00", "12.01.2027"), "12.01.2027"), (Side::Mine, false)),
        ("ждём, порог", with(waits("23.12.2026 10:00"), "28.12.2026"), (Side::Silent, true)),
        ("молчат", with(None, "28.12.2026"), (Side::Silent, true)),
        ("ждём, день до порога", with(waits("24.12.2026 10:00"), "28.12.2026"), (Side::Waiting, false)),
    ];
    check(rows.map(|(what, c, want)| {
        let p = place(&card(&c), Some(&base(&c)), &closed(), day(c.today), 5);
        (what.to_string(), (p.side, p.mark.is_some_and(|mark| mark.silent())), want)
    }));
}

// ---------- 3. услышанное окном ----------

/// Случай, что известно, слова (кто, когда), где должна стоять карточка.
type HeardRow<'a> = (&'a str, Case<'a>, &'a [(&'a str, &'a str)], &'a str);

/// Место карточки, когда окно услышало эти слова — (кто, когда). Порядок слов ни на что не влияет: второй раз — задом наперёд.
#[track_caller]
fn check_heard<const N: usize>(rows: [HeardRow; N]) {
    let mut out = Vec::new();
    for (what, c, words, want) in rows {
        let mut words: Vec<Heard> = words.iter().map(|&(who, when)| Heard { at: at(when), author: who.into() }).collect();
        for order in ["", ", слова в обратном порядке"] {
            out.push((format!("{what}{order}"), placed(&c, &base(&c).with_heard(&words, ME, ASKER, EXECUTORS)), want.to_string()));
            words.reverse();
        }
    }
    check(out);
}

#[test]
fn a_word_the_window_heard_becomes_the_last_one() {
    let my = Case { talk: &[(ME, "26.12.2026 10:00")], ..BARE };
    let asked = Case { talk: &[(ASKER, "26.12.2026 10:00")], ..BARE };
    let waiting = "Waiting |  | 0 | 26.12.2026 10:00";
    check_heard([
        ("заявитель", my, &[(ASKER, "27.12.2026 10:00")], "Mine | ваш ход | 1 | 27.12.2026 10:00"),
        ("третий", my, &[(THIRD, "27.12.2026 10:00")], "Mine | пишет: Травина Т.А. | 2 | 27.12.2026 10:00"),
        ("другой исполнитель", asked, &[(MATE, "27.12.2026 10:00")], "Waiting |  | 0 | 27.12.2026 10:00"),
        ("я", asked, &[(ME, "27.12.2026 10:00")], "Waiting |  | 0 | 27.12.2026 10:00"),
        ("я, давно", asked, &[(ME, "26.12.2026 10:01")], "Waiting |  | 0 | 26.12.2026 10:01"),
        ("имя написано иначе", my, &[("заявкина  АННА Петровна", "27.12.2026 10:00")], "Mine | ваш ход | 1 | 27.12.2026 10:00"),
        ("исполнитель написан иначе", asked, &[(" сидоров семён ", "27.12.2026 10:00")], "Waiting |  | 0 | 27.12.2026 10:00"),
        // минута та же — это то же слово; следующая — новое
        ("та же минута", my, &[(ASKER, "26.12.2026 10:00:45")], waiting),
        ("следующая минута", my, &[(ASKER, "26.12.2026 10:01:00")], "Mine | ваш ход | 1 | 26.12.2026 10:01"),
        ("старое слово", my, &[(ASKER, "25.12.2026 10:00")], waiting),
        ("ничего не слышали", my, &[], waiting),
        (
            "из всех — самое новое",
            my,
            &[(THIRD, "27.12.2026 11:00"), (ASKER, "27.12.2026 12:00"), (MATE, "27.12.2026 10:00")],
            "Mine | ваш ход | 1 | 27.12.2026 12:00",
        ),
        ("заявитель, а за ним я", my, &[(ASKER, "27.12.2026 10:00"), (ME, "27.12.2026 11:00")], "Waiting |  | 0 | 27.12.2026 11:00"),
        ("я, а за мной заявитель", my, &[(ME, "27.12.2026 10:00"), (ASKER, "27.12.2026 11:00")], "Mine | ваш ход | 1 | 27.12.2026 11:00"),
    ]);
}

#[test]
fn a_file_without_a_dated_word_gives_way_to_anything_heard() {
    let undated = |who| [(who, "без даты")];
    let (asker, me) = (undated(ASKER), undated(ME));
    check_heard([
        ("заявитель без даты", Case { talk: &asker, ..BARE }, &[(ME, "02.12.2026 10:00")], "Silent | молчат 26 д | 0 | 02.12.2026 10:00"),
        ("я без даты", Case { talk: &me, ..BARE }, &[(ASKER, "02.12.2026 10:00")], "Mine | ваш ход | 1 | 02.12.2026 10:00"),
        ("в файле слов нет", BARE, &[(MATE, "27.12.2026 10:00")], "Waiting |  | 0 | 27.12.2026 10:00"),
        ("в файле слов нет, написал третий", BARE, &[(THIRD, "27.12.2026 10:00")], "Mine | пишет: Травина Т.А. | 2 | 27.12.2026 10:00"),
    ]);
}

#[test]
fn the_role_of_a_heard_person_is_found_in_the_order_of_the_file() {
    // (кто подал, исполнители, кто написал): я — раньше исполнителя, исполнитель — раньше заявителя
    let known = base(&Case { talk: &[(ME, "20.12.2026 10:00")], answer: Some(("Петрова", "26.12.2026 10:00")), ..BARE });
    let after = |creator: &str, executors: &str, who: &str| {
        let words = [Heard { at: at("27.12.2026 10:00"), author: who.into() }];
        placed(&BARE, &known.clone().with_heard(&words, ME, creator, executors))
    };
    // моё слово сдвигает «ждём» разбора, чужое — отменяет
    let my = "Waiting | ждём: Петрова | 0 | 27.12.2026 10:00";
    let mate = "Waiting |  | 0 | 27.12.2026 10:00";
    check(
        [
            ("я — и исполнитель", ASKER, EXECUTORS, ME, my),
            ("я — и заявитель", ME, MATE, ME, my),
            ("я — не исполнитель", ASKER, MATE, ME, my),
            ("исполнителей нет", ASKER, "", ME, my),
            ("исполнитель — он же заявитель", MATE, EXECUTORS, MATE, mate),
            ("исполнитель — второй в списке", ASKER, EXECUTORS, MATE, mate),
            ("исполнитель — единственный", ASKER, MATE, MATE, mate),
            ("заявитель", ASKER, EXECUTORS, ASKER, "Mine | ваш ход | 1 | 27.12.2026 10:00"),
            ("имя — часть имени исполнителя", ASKER, EXECUTORS, "Сидоров", "Mine | пишет: Сидоров | 2 | 27.12.2026 10:00"),
        ]
        .map(|(what, creator, executors, who, want)| (what.to_string(), after(creator, executors, who), want.to_string())),
    );
}

#[test]
fn a_heard_word_judges_the_named_turn_again() {
    // разбор и рука — 26.12 в 11:00, файл кончается словом заявителя 25.12
    let asked: &[(&str, &str)] = &[(ASKER, "25.12.2026 10:00")];
    let answer = |who| Case { talk: asked, answer: Some((who, "26.12.2026 11:00")), ..BARE };
    let by_hand = |hand| Case { talk: asked, hand, ..BARE };
    let (my, they) = (by_hand(mine("26.12.2026 11:00")), by_hand(waits("26.12.2026 11:00")));
    let dated = Case { today: "12.01.2027", ..by_hand(until("26.12.2026 11:00", "12.01.2027")) };
    let (asker, me): (&[_], &[_]) = (&[(ASKER, "27.12.2026 10:00")], &[(ME, "27.12.2026 10:00")]);
    let (ours, done) = ("Mine | ваш ход | 1 | 27.12.2026 10:00", "Waiting |  | 0 | 27.12.2026 10:00");
    check_heard([
        ("разбор «ждём», написал заявитель", answer("Петрова"), asker, ours),
        ("разбор «ждём», я напомнил", answer("Петрова"), me, "Waiting | ждём: Петрова | 0 | 27.12.2026 10:00"),
        ("разбор «мы», я ответил", answer("мы"), me, done),
        (
            "разбор «ждём», заявитель написал, и я ответил",
            answer("Петрова"),
            &[(ASKER, "27.12.2026 09:00"), (ME, "27.12.2026 10:00")],
            done,
        ),
        (
            "разбор «ждём», заявитель писал до него, а я после",
            answer("Петрова"),
            &[(ASKER, "26.12.2026 10:30"), (ME, "27.12.2026 10:00")],
            "Waiting | ждём: Петрова | 0 | 27.12.2026 10:00",
        ),
        (
            "слышали то, что было до разбора",
            answer("Петрова"),
            &[(THIRD, "26.12.2026 10:30")],
            "Waiting | ждём: Петрова | 0 | 26.12.2026 11:00",
        ),
        ("рукой «ждём», написал заявитель", they, asker, ours),
        ("рукой «ждём», я напомнил", they, me, "Waiting | ждём | 0 | 27.12.2026 10:00"),
        ("рукой «мой ход», я ответил", my, me, done),
        ("рукой «мой ход», написал третий", my, &[(THIRD, "27.12.2026 10:00")], "Mine | пишет: Травина Т.А. | 2 | 27.12.2026 10:00"),
        ("рукой «мой ход» после слова третьего", my, &[(THIRD, "26.12.2026 10:30")], "Mine | ваш ход | 1 | 26.12.2026 11:00"),
        ("рукой «ждём», та же минута", they, &[(ASKER, "26.12.2026 11:00:40")], "Waiting | ждём | 0 | 26.12.2026 11:00"),
        ("ждём до дня: написал заявитель", dated, asker, ours),
        ("ждём до дня: я напомнил раньше", dated, me, DUE),
        ("ждём до дня: я написал в сам день", dated, &[(ME, "12.01.2027 09:00")], "Waiting | ждём | 0 | 12.01.2027 09:00"),
        (
            "ждём до дня: заявитель, а за ним я — в сам день",
            dated,
            &[(ASKER, "12.01.2027 08:00"), (ME, "12.01.2027 09:00")],
            "Waiting |  | 0 | 12.01.2027 09:00",
        ),
        ("файл отстал, рукой «ждём», написал заявитель", Case { state: State::Outdated, ..they }, asker, UNKNOWN),
        ("исполнитель другой, рукой «ждём», написал заявитель", Case { state: State::Handed, ..they }, asker, UNKNOWN),
        ("закрыта: слово её не открывает", Case { state: State::Closed, ..they }, asker, UNKNOWN),
    ]);
}

#[test]
fn a_heard_word_cancels_a_hand_turn_without_a_file() {
    // файла в базе нет, а переписку окно видело
    let words = [Heard { at: at("27.12.2026 10:00"), author: ASKER.into() }];
    let base = InBase::default().with_heard(&words, ME, ASKER, EXECUTORS);
    let after = |hand| shown(&place(&card(&Case { hand, ..BARE }), Some(&base), &closed(), day("28.12.2026"), 5));
    let (old, new) = (after(waits("26.12.2026 10:00")), after(waits("27.12.2026 11:00")));
    assert!(!old.contains("ждём"), "заявитель написал после «ждём» — ждать нечего: {old}");
    assert_eq!(new, "Waiting | ждём | 0 | 27.12.2026 11:00", "а «ждём» после его слова — в силе");
}

#[test]
fn words_that_are_not_newer_change_nothing() {
    let known = base(&Case {
        talk: &[(ASKER, "25.12.2026 10:00"), (ME, "26.12.2026 10:00")],
        answer: Some(("Петрова", "25.12.2026 12:00")),
        ..BARE
    });
    let heard = |words: &[(&str, &str)]| {
        let words: Vec<Heard> = words.iter().map(|&(who, when)| Heard { at: at(when), author: who.into() }).collect();
        known.clone().with_heard(&words, ME, ASKER, EXECUTORS)
    };
    check([
        ("слов нет".to_string(), heard(&[]), known.clone()),
        ("то же самое, с секундами".into(), heard(&[(ASKER, "25.12.2026 10:00:20"), (ME, "26.12.2026 10:00:20")]), known.clone()),
        ("старые".into(), heard(&[(THIRD, "02.12.2026 10:00")]), known.clone()),
    ]);
    let news = heard(&[(THIRD, "26.12.2026 10:01")]);
    assert_ne!(news, known, "для сравнения: новое слово меняет");
}

// ---------- 6. колонки и порядок ----------

fn rules() -> Rules {
    Rules { overdue_days: 3, hide_done_days: 7, wip_limit: 5 }
}

fn numbers(columns: [Vec<&Ticket>; 4]) -> [Vec<i32>; 4] {
    columns.map(|c| c.iter().filter_map(|t| t.intraservice_id).collect())
}

/// Доска из карточек (номер, колонка, случай) — сверху вниз, и что известно о каждой; сегодня 28.12.2026.
struct Sample {
    board: Board,
    known: HashMap<i32, InBase>,
}

impl Sample {
    fn new(cards: &[(i32, Status, Case)]) -> Sample {
        let one = |&(id, status, ref c): &(i32, Status, Case)| Ticket { intraservice_id: Some(id), status, ..card(c) };
        let known = cards.iter().filter(|(_, _, c)| c.state != State::NoFile).map(|(id, _, c)| (*id, base(c))).collect();
        Sample { board: Board::new(cards.iter().map(one).collect()), known }
    }

    fn columns(&self, filter: &Filter) -> [Vec<i32>; 4] {
        let place = |t: &Ticket| place(t, t.intraservice_id.and_then(|id| self.known.get(&id)), &closed(), day("28.12.2026"), 5);
        numbers(columns(&self.board, moment("28.12.2026 12:00"), rules(), filter, &place))
    }
}

/// Доска, где есть все виды; в каждой своей колонке карточки лежат не в том порядке, в каком встанут по ходу.
fn everything() -> Sample {
    use Status::{Done, InProgress, Inbox, Waiting};
    let unknown = Case { state: State::NoFile, ..BARE };
    let by_hand = |hand| Case { hand, ..unknown };
    let talk = |talk| Case { talk, ..BARE };
    let answer = |answer| Case { answer: Some(answer), ..BARE };
    Sample::new(&[
        (109, Inbox, unknown),
        (107, Inbox, talk(&[(THIRD, "05.12.2026 10:00")])),
        (106, Inbox, talk(&[(ASKER, "без даты")])),
        (104, Inbox, by_hand(mine("15.12.2026 10:00"))),
        (102, Inbox, by_hand(until("01.12.2026 10:00", "25.12.2026"))),
        (203, Inbox, by_hand(waits("27.12.2026 10:00"))),
        (207, Inbox, by_hand(until("01.12.2026 10:00", "15.01.2027"))),
        (301, Inbox, talk(&[(ME, "20.12.2026 10:00")])),
        (110, InProgress, unknown),
        (103, InProgress, talk(&[(ASKER, "10.12.2026 10:00")])),
        (101, InProgress, by_hand(until("19.12.2026 10:00", "20.12.2026"))),
        (201, InProgress, talk(&[(ME, "26.12.2026 10:00")])),
        (208, InProgress, by_hand(until("27.12.2026 10:00", "05.01.2027"))),
        (304, InProgress, talk(&[(MATE, "20.12.2026 10:00")])),
        (303, InProgress, talk(&[(MATE, "15.12.2026 10:00")])),
        (205, Waiting, unknown),
        (108, Waiting, talk(&[(THIRD, "02.12.2026 10:00")])),
        // никто не ответил: ждут с подачи, 01.12.2026
        (105, Waiting, BARE),
        (202, Waiting, talk(&[(ME, "25.12.2026 10:00")])),
        (204, Waiting, answer(("Петрова", "24.12.2026 10:00"))),
        (206, Waiting, unknown),
        (302, Waiting, answer(("Петрова", "10.12.2026 10:00"))),
        (402, Done, talk(&[(ASKER, "27.12.2026 10:00")])),
        (401, Done, by_hand(mine("27.12.2026 10:00"))),
        (403, Done, by_hand(waits("01.12.2026 10:00"))),
    ])
}

#[test]
fn in_every_column_the_longest_waiting_stands_first() {
    let [mine, waiting, silent, done] = everything().columns(&Filter::default());
    check([
        // пора вернуться (по дню), ваш ход (без даты — последней), пишет третий, ничего не известно (как на доске)
        ("Мой ход".to_string(), mine, vec![101, 102, 105, 103, 104, 106, 108, 107, 109, 110]),
        // ждём; ничего не известно; с датой — по дню
        ("Ждём".into(), waiting, vec![204, 202, 201, 203, 205, 206, 208, 207]),
        // поровну — как на доске
        ("Молчат".into(), silent, vec![302, 303, 301, 304]),
        ("Готово — как на доске".into(), done, vec![402, 401, 403]),
    ]);
}

#[test]
fn the_order_goes_by_the_rank_then_by_the_date_then_by_the_board() {
    // место названо прямо: номер → колонка, разряд, с каких пор
    let places = [
        (1, Side::Mine, 2, Some("01.12.2026 10:00")),
        (2, Side::Mine, 1, None),
        (3, Side::Mine, 1, Some("20.12.2026 10:01")),
        (4, Side::Mine, 1, Some("20.12.2026 10:00")),
        (5, Side::Mine, 1, None),
        (6, Side::Mine, 0, Some("27.12.2026 10:00")),
        (7, Side::Silent, 0, Some("20.12.2026 10:00")),
        (8, Side::Silent, 0, Some("20.12.2026 10:00")),
        (9, Side::Silent, 0, Some("19.12.2026 10:00")),
        (10, Side::Waiting, 1, None),
        (11, Side::Waiting, 0, None),
    ];
    let cards: Vec<_> = places.iter().map(|p| (p.0, Status::Inbox, BARE)).collect();
    let board = Sample::new(&cards).board;
    let place = |t: &Ticket| {
        let (_, side, rank, since) = places.iter().find(|p| Some(p.0) == t.intraservice_id).copied().unwrap();
        Place { side, mark: None, order: (rank, since.map(at)) }
    };
    let got = numbers(columns(&board, moment("28.12.2026 12:00"), rules(), &Filter::default(), &place));
    assert_eq!(got, [vec![6, 4, 3, 2, 5, 1], vec![11, 10], vec![9, 7, 8], vec![]]);
}

#[test]
fn the_board_filter_narrows_the_columns_of_the_turn_too() {
    let mut sample = everything();
    for (id, change) in [
        (103, (|t| t.title = "Сканер".into()) as fn(&mut Ticket)),
        (302, |t| t.description = "рядом сканер".into()),
        (201, |t| t.priority = Priority::High),
        (401, |t| t.priority = Priority::High),
        // выполнена месяц назад: старые «Готово» скрыты
        (402, |t| t.completed_at = Some(moment("28.11.2026 10:00"))),
        (403, |t| t.completed_at = Some(moment("27.12.2026 10:00"))),
    ] {
        let key = sample.board.all().find(|t| t.intraservice_id == Some(id)).unwrap().id.clone();
        change(sample.board.find_mut(&key).unwrap());
    }
    // отбирают сами карточки: ждать можно и по карточке без номера
    let only = |ids: &[i32]| {
        let picked = sample.board.all().filter(|t| t.intraservice_id.is_some_and(|id| ids.contains(&id)));
        Some(picked.map(|t| t.id.clone()).collect())
    };
    let bare = Filter::default;
    check([
        ("слово".to_string(), sample.columns(&Filter { text: "сканер".into(), ..bare() }), [vec![103], vec![], vec![302], vec![]]),
        ("приоритет".into(), sample.columns(&Filter { priority: Some(Priority::High), ..bare() }), [vec![], vec![201], vec![], vec![401]]),
        (
            "«Молчат»".into(),
            sample.columns(&Filter { silent: only(&[301, 302, 103]), ..bare() }),
            [vec![103], vec![], vec![302, 301], vec![]],
        ),
        ("«Мой ход»".into(), sample.columns(&Filter { mine: only(&[104, 105]), ..bare() }), [vec![105, 104], vec![], vec![], vec![]]),
        (
            "старые «Готово» скрыты".into(),
            sample.columns(&Filter { text: "#40".into(), ..bare() }),
            [vec![], vec![], vec![], vec![401, 403]],
        ),
        (
            "старые «Готово» показаны".into(),
            sample.columns(&Filter { text: "#40".into(), hide_old_done: false, ..bare() }),
            [vec![], vec![], vec![], vec![402, 401, 403]],
        ),
    ]);
}

// ---------- колонки по ходу, перенос и стрелки ----------

#[test]
fn the_columns_of_the_turn_have_names_and_places() {
    let names = ["Мой ход", "Ждём", "Молчат", "Готово"];
    check(
        Side::ALL
            .iter()
            .enumerate()
            .map(|(i, side)| (format!("{side:?}"), (side.index(), Side::from_index(i), side.title()), (i, Some(*side), names[i]))),
    );
    assert_eq!(Side::from_index(4), None, "пятой колонки нет");
}

#[test]
fn dropping_a_card_says_what_it_means() {
    use Side::{Done, Mine, Silent, Waiting};
    let name = |ours| Some(Act::Name { ours });
    let rows = [
        (Mine, [None, name(false), None, Some(Act::Finish)]),
        (Waiting, [name(true), None, None, Some(Act::Finish)]),
        (Silent, [name(true), name(false), None, Some(Act::Finish)]),
        (
            Done,
            [Some(Act::Reopen { to: Status::InProgress, ours: true }), Some(Act::Reopen { to: Status::Waiting, ours: false }), None, None],
        ),
    ];
    check(rows.into_iter().flat_map(|(from, wants)| {
        Side::ALL.into_iter().zip(wants).map(move |(to, want)| (format!("{from:?} → {to:?}"), act(from, to), want))
    }));
}

#[test]
fn an_arrow_steps_over_the_silent_column() {
    use Side::{Done, Mine, Silent, Waiting};
    let rows = [
        (Mine, 1, Some(Waiting)),
        (Waiting, 1, Some(Done)),
        (Silent, 1, Some(Done)),
        (Done, 1, None),
        (Mine, -1, None),
        (Waiting, -1, Some(Mine)),
        (Silent, -1, Some(Mine)),
        (Done, -1, Some(Waiting)),
    ];
    check(rows.map(|(from, delta, want)| (format!("{from:?}, {delta:+}"), stepped(from, delta), want)));
}
