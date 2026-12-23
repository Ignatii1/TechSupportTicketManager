//! Что автообновление говорит человеку (`MainViewModel.AutoSync.cs`: `NotifyChanges`, `Lines`, `Titles`, `Handovers`,
//! `WhoNow`, `CommentLines`, `OneLine`, `ShowAutoSyncState`) — карточка 5-3. Тексты — те, что `BoardCheck` проверяет у C#
//! (разделы 4, 6–10, 12б, `LimitsAsync`); `OneLine` и `WhoNow` — ещё и таблицами сверки.

mod common;

use chrono::{DateTime, Duration as Span};
use ticketboard::autosync::news::{Click, Note, lines, note, one_line, state_line, who_now};
use ticketboard::autosync::{Memory, News};
use ticketboard::board::{Board, Columns, Date, Status, Ticket};
use ticketboard::intraservice::{Event, User};
use ticketboard::rules::ClosedNames;

fn at(s: &str) -> Date {
    DateTime::parse_from_rfc3339(s).unwrap()
}

fn closed() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string()])
}

fn me() -> User {
    User { id: 40800, name: "Иванов Иван Иванович".into() }
}

/// Карточка с номером; ключ — «k<номер>».
fn card(id: i32, title: &str) -> Ticket {
    let mut c = Ticket::new(at("2026-10-01T09:00:00+03:00"));
    c.id = format!("k{id}");
    c.intraservice_id = Some(id);
    c.title = title.into();
    c
}

fn board(cards: Vec<Ticket>) -> Board {
    Board::new(cards)
}

fn keys(ids: &[i32]) -> Vec<String> {
    ids.iter().map(|id| format!("k{id}")).collect()
}

fn said(text: &str, author: &str) -> Event {
    Event { author: author.into(), comment: Some(text.into()), ..Default::default() }
}

fn commented(id: i32, author: &str, text: &str) -> (String, Vec<Event>) {
    (format!("k{id}"), vec![said(text, author)])
}

/// Одно уведомление: заголовок, текст и что сделает щелчок.
fn say(news: &News, board: &Board) -> Note {
    note(news, board, &closed(), Some(&me()), &Columns::default()).expect("новости есть — уведомление есть")
}

fn reveal(id: i32) -> Option<Click> {
    Some(Click::Reveal(format!("k{id}")))
}

// ---------- один раздел ----------

#[test]
fn a_new_ticket_is_one_notice_and_the_click_shows_it() {
    // BoardCheck 4: «Новая заявка на вас» / «#106 Не работает VPN», щелчок — показать
    let b = board(vec![card(106, "Не работает VPN")]);
    let n = say(&News { added: keys(&[106]), ..Default::default() }, &b);
    assert_eq!(n, Note { title: "Новая заявка на вас".into(), text: "#106 Не работает VPN".into(), click: reveal(106) });
}

#[test]
fn several_new_tickets_have_a_count_title_and_no_click() {
    // у C#: щелчок только когда новая одна (`n.Added.Count == 1`)
    let b = board(vec![card(106, "Не работает VPN"), card(107, "Нет звука")]);
    let n = say(&News { added: keys(&[106, 107]), ..Default::default() }, &b);
    assert_eq!(n.title, "Новые заявки на вас: 2");
    assert_eq!(n.text, "#106 Не работает VPN\n#107 Нет звука");
    assert_eq!(n.click, None, "что показывать при двух — неизвестно");
}

#[test]
fn a_closed_ticket_asks_the_f5_question_on_click() {
    // BoardCheck 6
    let b = board(vec![card(102, "Нет доступа к 1С")]);
    let n = say(&News { closed: keys(&[102]), ..Default::default() }, &b);
    assert_eq!(n.title, "Заявка закрыта в Интрасервисе");
    assert_eq!(n.text, "Щёлкните, чтобы перенести в «Готово»:\n#102 Нет доступа к 1С");
    assert_eq!(n.click, Some(Click::MoveClosed(keys(&[102]), closed())), "вопрос F5 — о тех же карточках и с теми же закрытыми названиями");
}

#[test]
fn several_closed_tickets_say_how_many() {
    let b = board(vec![card(1, "Первая"), card(2, "Вторая")]);
    let n = say(&News { closed: keys(&[1, 2]), ..Default::default() }, &b);
    assert_eq!(n.title, "Закрыты в Интрасервисе: 2");
    assert_eq!(n.text, "Щёлкните, чтобы перенести в «Готово»:\n#1 Первая\n#2 Вторая");
    assert_eq!(n.click, Some(Click::MoveClosed(keys(&[1, 2]), closed())));
}

#[test]
fn a_reopened_ticket_goes_back_to_inbox_in_the_words() {
    // BoardCheck 7
    let b = board(vec![card(102, "Нет доступа к 1С"), card(103, "Второй")]);
    let n = say(&News { reopened: keys(&[102]), ..Default::default() }, &b);
    assert_eq!(
        n,
        Note {
            title: "Заявку открыли снова".into(), text: "Снова во «Входящих»:\n#102 Нет доступа к 1С".into(), click: reveal(102)
        }
    );
    let n = say(&News { reopened: keys(&[103, 102]), ..Default::default() }, &b);
    assert_eq!(n.title, "Открыты снова: 2");
    assert_eq!(n.text, "Снова во «Входящих»:\n#103 Второй\n#102 Нет доступа к 1С");
    assert_eq!(n.click, reveal(103), "щелчок — на первой");
}

#[test]
fn a_handed_over_ticket_says_who_has_it_now() {
    // BoardCheck 8: исполнитель и группа; я — «Иванов Иван Иванович», он «Иванов И.» — не я
    let mut t = card(105, "Заявка до автообновления");
    t.executors = Some("Иванов И.".into());
    t.executor_group = Some("Вторая линия".into());
    let b = board(vec![t]);
    let n = say(&News { reassigned: keys(&[105]), ..Default::default() }, &b);
    assert_eq!(n.title, "Заявка больше не на вас");
    assert_eq!(n.text, "#105 Заявка до автообновления → теперь: Иванов И. (группа «Вторая линия»)");
    assert_eq!(n.click, reveal(105));
}

#[test]
fn handed_over_tickets_are_counted_and_do_not_name_me() {
    // я в исполнителях — только не освежённое поле: меня не называем; никого не осталось — группа, а нет и её — «—»
    let mut a = card(1, "Первая");
    a.executors = Some("Иванов Иван Иванович, Кузнецов К.".into());
    let mut b2 = card(2, "Вторая");
    b2.executor_group = Some("Вторая линия".into());
    let c = card(3, "Третья");
    let b = board(vec![a, b2, c]);
    let n = say(&News { reassigned: keys(&[1, 2, 3]), ..Default::default() }, &b);
    assert_eq!(n.title, "Больше не на вас: 3");
    assert_eq!(n.text, "#1 Первая → теперь: Кузнецов К.\n#2 Вторая → теперь: группа «Вторая линия»\n#3 Третья → теперь: —");
    // «кто я» неизвестно — исполнители называются все
    let n = note(&News { reassigned: keys(&[1]), ..Default::default() }, &b, &closed(), None, &Columns::default()).unwrap();
    assert_eq!(n.text, "#1 Первая → теперь: Иванов Иван Иванович, Кузнецов К.");
}

#[test]
fn a_new_comment_shows_its_author_and_the_first_words() {
    // BoardCheck 9
    let b = board(vec![card(106, "Не работает VPN")]);
    let n = say(
        &News {
            commented: vec![commented(106, "Сидоров С.", "Проверил, роутер в порядке")], ..Default::default()
        },
        &b,
    );
    assert_eq!(
        n,
        Note {
            title: "Новый комментарий в #106".into(), text: "#106 Сидоров С.: Проверил, роутер в порядке".into(), click: reveal(106)
        }
    );
}

#[test]
fn only_the_freshest_comment_of_a_ticket_is_quoted_in_one_line() {
    // свежий — первым; перевод строки и лишние пробелы — один пробел
    let b = board(vec![card(106, "VPN")]);
    let news = News {
        commented: vec![("k106".into(), vec![said("Второй,\n\n  свежий", "Сидоров С."), said("Первый", "Сидоров С.")])],
        ..Default::default()
    };
    assert_eq!(say(&news, &b).text, "#106 Сидоров С.: Второй, свежий");
}

#[test]
fn a_long_comment_and_a_long_title_are_cut_where_c_cuts_them() {
    // комментарий — 80 знаков, название в списках — 60, в «кто теперь» — 40; обрезанное — с «…»
    let long = "я".repeat(100);
    let b = board(vec![card(1, &long)]);
    let n = say(&News { commented: vec![commented(1, "А.", &long)], ..Default::default() }, &b);
    assert_eq!(n.text, format!("#1 А.: {}…", "я".repeat(80)));
    let n = say(&News { added: keys(&[1]), ..Default::default() }, &b);
    assert_eq!(n.text, format!("#1 {}…", "я".repeat(60)));
    let n = say(&News { reassigned: keys(&[1]), ..Default::default() }, &b);
    assert_eq!(n.text, format!("#1 {}… → теперь: —", "я".repeat(40)));
    // ровно по длине — без «…»
    let exact = board(vec![card(1, &"я".repeat(60))]);
    assert_eq!(say(&News { added: keys(&[1]), ..Default::default() }, &exact).text, format!("#1 {}", "я".repeat(60)));
}

#[test]
fn three_new_comments_are_three_lines() {
    // LimitsAsync: «Новые комментарии в заявках: 3», три строки
    let b = board(vec![card(51, "А"), card(52, "Б"), card(53, "В")]);
    let news = News {
        commented: vec![
            commented(51, "Сидоров С.", "Ещё в 51"),
            commented(52, "Сидоров С.", "Ещё в 52"),
            commented(53, "Сидоров С.", "Ещё в 53"),
        ],
        ..Default::default()
    };
    let n = say(&news, &b);
    assert_eq!(n.title, "Новые комментарии в заявках: 3");
    assert_eq!(n.text, "#51 Сидоров С.: Ещё в 51\n#52 Сидоров С.: Ещё в 52\n#53 Сидоров С.: Ещё в 53");
    assert_eq!(n.click, reveal(51));
}

#[test]
fn an_initiator_reply_names_the_ticket_and_his_words() {
    // BoardCheck 10
    let b = board(vec![card(106, "Не работает VPN")]);
    let n = say(&News { answered: vec![commented(106, "Петрова А.", "Всё равно не работает")], ..Default::default() }, &b);
    assert_eq!(
        n,
        Note {
            title: "Ответ инициатора в #106".into(),
            text: "Снова «В работе»:\n#106 Петрова А.: Всё равно не работает".into(),
            click: reveal(106)
        }
    );
}

#[test]
fn several_initiator_replies_are_counted() {
    let b = board(vec![card(1, "А"), card(2, "Б")]);
    let n = say(&News { answered: vec![commented(1, "П.", "да"), commented(2, "Р.", "нет")], ..Default::default() }, &b);
    assert_eq!(n.title, "Ответили инициаторы: 2");
    assert_eq!(n.text, "Снова «В работе»:\n#1 П.: да\n#2 Р.: нет");
    assert_eq!(n.click, reveal(1));
}

#[test]
fn a_card_without_a_number_is_named_so() {
    // `DisplayNumber` — «без номера»
    let mut t = card(1, "Заведена руками");
    t.intraservice_id = None;
    let b = board(vec![t]);
    let n = say(&News { added: keys(&[1]), ..Default::default() }, &b);
    assert_eq!(n.text, "без номера Заведена руками");
}

// ---------- несколько разделов ----------

#[test]
fn two_sections_make_one_notice_with_both_in_the_title() {
    // BoardCheck 12б; «Новые: » перед новыми — когда перед ними есть другой раздел; щелчок — действие первого
    let b = board(vec![card(108, "Новая во время сбоя"), card(111, "Ещё одна новая")]);
    let n = say(&News { closed: keys(&[108]), added: keys(&[111]), ..Default::default() }, &b);
    assert_eq!(n.title, "Заявки — закрыты: 1 · новые: 1");
    assert_eq!(n.text, "Щёлкните, чтобы перенести в «Готово»:\n#108 Новая во время сбоя\nНовые: #111 Ещё одна новая");
    assert_eq!(n.click, Some(Click::MoveClosed(keys(&[108]), closed())));
}

#[test]
fn all_six_sections_keep_the_order_of_importance() {
    let mut handed = card(5, "Передана");
    handed.executors = Some("Кузнецов К.".into());
    let b =
        board(vec![card(1, "Закрыта"), card(2, "Ответили"), card(3, "Комментарий"), card(4, "Открыта снова"), handed, card(6, "Новая")]);
    let news = News {
        added: keys(&[6]),
        closed: keys(&[1]),
        commented: vec![commented(3, "С.", "привет")],
        answered: vec![commented(2, "П.", "да")],
        reopened: keys(&[4]),
        reassigned: keys(&[5]),
    };
    let n = say(&news, &b);
    assert_eq!(n.title, "Заявки — закрыты: 1 · ответили: 1 · с комментариями: 1 · открыты снова: 1 · не на вас: 1 · новые: 1");
    assert_eq!(
        n.text,
        "Щёлкните, чтобы перенести в «Готово»:\n#1 Закрыта\nСнова «В работе»:\n#2 П.: да\n#3 С.: привет\n\
         Снова во «Входящих»:\n#4 Открыта снова\n#5 Передана → теперь: Кузнецов К.\nНовые: #6 Новая"
    );
    assert_eq!(n.click, Some(Click::MoveClosed(keys(&[1]), closed())));
}

#[test]
fn the_click_is_the_first_sections_that_has_one() {
    let b = board(vec![card(2, "Ответили"), card(3, "Комментарий"), card(4, "Открыта"), card(6, "Новая"), card(7, "Ещё новая")]);
    let answered = vec![commented(2, "П.", "да")];
    let commented_ = vec![commented(3, "С.", "привет")];
    // ответы важнее комментариев; комментарии — снова открытых
    let n = say(&News { answered: answered.clone(), commented: commented_.clone(), reopened: keys(&[4]), ..Default::default() }, &b);
    assert_eq!(n.click, reveal(2));
    let n = say(&News { commented: commented_, reopened: keys(&[4]), added: keys(&[6]), ..Default::default() }, &b);
    assert_eq!(n.click, reveal(3));
    // несколько новых щелчка не дают сами, но раздел перед ними — даёт
    let n = say(&News { reopened: keys(&[4]), added: keys(&[6, 7]), ..Default::default() }, &b);
    assert_eq!(n.title, "Заявки — открыты снова: 1 · новые: 2");
    assert_eq!(n.click, reveal(4));
    // а один новый в паре с другим — щелчок у другого
    let n = say(&News { reopened: keys(&[4]), added: keys(&[6]), ..Default::default() }, &b);
    assert_eq!(n.click, reveal(4));
}

#[test]
fn a_ticket_that_is_gone_from_the_board_is_skipped() {
    // пока висело уведомление или шёл заход, карточку могли удалить: её строки нет, раздел из одних пропавших — тоже
    let b = board(vec![card(106, "Не работает VPN")]);
    let n = say(&News { added: vec!["k999".into(), "k106".into()], ..Default::default() }, &b);
    assert_eq!(n, Note { title: "Новая заявка на вас".into(), text: "#106 Не работает VPN".into(), click: reveal(106) });
    let n = say(&News { closed: keys(&[999]), added: keys(&[106]), ..Default::default() }, &b);
    assert_eq!(
        (n.title.as_str(), n.text.as_str()),
        ("Новая заявка на вас", "#106 Не работает VPN"),
        "раздела закрытых нет: «Новые: » не нужно"
    );
    assert_eq!(
        note(
            &News { added: keys(&[999]), commented: vec![commented(998, "С.", "x")], ..Default::default() },
            &b,
            &closed(),
            None,
            &Columns::default()
        ),
        None
    );
}

#[test]
fn no_news_no_notice() {
    let b = board(vec![card(1, "А")]);
    assert_eq!(note(&News::default(), &b, &closed(), Some(&me()), &Columns::default()), None);
}

// ---------- мелкие помощники ----------

#[test]
fn lines_are_three_and_then_how_many_more() {
    // `Lines`: у Windows под всё уведомление 255 знаков
    let list: Vec<i32> = (1..=6).collect();
    let line = |n: &i32| format!("строка {n}");
    assert_eq!(lines(&list[..0], line), "", "пусто — пусто");
    assert_eq!(lines(&list[..1], line), "строка 1");
    assert_eq!(lines(&list[..3], line), "строка 1\nстрока 2\nстрока 3", "ровно три — без «ещё»");
    assert_eq!(lines(&list[..4], line), "строка 1\nстрока 2\nстрока 3\n…и ещё 1");
    assert_eq!(lines(&list, line), "строка 1\nстрока 2\nстрока 3\n…и ещё 3");
}

#[test]
fn four_new_tickets_show_three_and_the_rest_counted() {
    let b = board(vec![card(1, "А"), card(2, "Б"), card(3, "В"), card(4, "Г")]);
    let n = say(&News { added: keys(&[1, 2, 3, 4]), ..Default::default() }, &b);
    assert_eq!(n.text, "#1 А\n#2 Б\n#3 В\n…и ещё 1");
}

#[test]
fn one_line_never_cuts_a_character_in_half() {
    // сознательное отличие от C#: `line[..max]` режет по единицам UTF-16 и оставляет половину эмодзи (в строке Rust её не
    // бывает) — знак, что не влезает целиком, уходит весь
    assert_eq!(one_line("ab😀cd", 3), "ab…");
    assert_eq!(one_line("ab😀cd", 4), "ab😀…", "пара влезает целиком — остаётся");
    assert_eq!(one_line("😀", 1), "…");
}

#[test]
fn one_line_answers_as_c_does_on_every_row_of_the_table() {
    let wrong = common::parity_mismatches("autosync-one-line", |c| one_line(&c[0], c[1].parse().unwrap()));
    assert!(wrong.is_empty(), "{} строк расходятся с C#:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn who_now_answers_as_c_does_on_every_row_of_the_table() {
    let wrong = common::parity_mismatches("autosync-who-now", |c| {
        let me = (!c[2].is_empty()).then(|| User { id: 7, name: c[2].clone() });
        who_now(Some(&c[0]), Some(&c[1]), me.as_ref())
    });
    assert!(wrong.is_empty(), "{} строк расходятся с C#:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn who_now_with_nothing_sent_is_a_dash() {
    // у карточки поля могут быть «не присланы» (None) — как пустые
    assert_eq!(who_now(None, None, None), "—");
    assert_eq!(who_now(None, Some("Вторая линия"), None), "группа «Вторая линия»");
    assert_eq!(who_now(Some("Иванов И."), None, None), "Иванов И.");
}

// ---------- строка в заголовке ----------

fn waiting(id: i32, external: &str, status: Status) -> Ticket {
    let mut t = card(id, "Карточка");
    t.external_status = Some(external.into());
    t.status = status;
    t
}

fn after_pass(at_: &str) -> Memory {
    Memory { synced_at: Some(at(at_)), closed: closed(), ..Default::default() }
}

#[test]
fn before_the_first_pass_the_title_line_is_empty() {
    let b = board(vec![waiting(1, "Закрыта", Status::InProgress)]);
    assert_eq!(state_line(&Memory::default(), &b), "", "заходов не было — даже закрытые не считаются");
}

#[test]
fn a_good_pass_says_when_in_the_time_it_was_stored() {
    let b = board(vec![waiting(1, "Открыта", Status::InProgress)]);
    assert_eq!(state_line(&after_pass("2026-10-01T14:05:00+03:00"), &b), "обновлено 14:05");
    assert_eq!(state_line(&after_pass("2026-10-01T09:30:00+05:00"), &b), "обновлено 09:30", "часы — как записаны, без пересчёта");
    assert_eq!(state_line(&after_pass("2026-10-01T00:07:00+03:00"), &b), "обновлено 00:07", "с ведущими нулями");
}

#[test]
fn closed_in_intraservice_but_not_in_done_are_counted() {
    // BoardCheck 6: « · закрыты в Интрасервисе: 1 — F5»
    let b = board(vec![waiting(1, "Закрыта", Status::InProgress), waiting(2, "Открыта", Status::InProgress)]);
    assert_eq!(state_line(&after_pass("2026-10-01T14:05:00+03:00"), &b), "обновлено 14:05 · закрыты в Интрасервисе: 1 — F5");
    let b = board(vec![waiting(1, "Закрыта", Status::Inbox), waiting(2, "закрыта", Status::Waiting), waiting(3, "Закрыта", Status::Done)]);
    assert!(
        state_line(&after_pass("2026-10-01T14:05:00+03:00"), &b).ends_with(" · закрыты в Интрасервисе: 2 — F5"),
        "«Готово» не в счёт, регистр — тоже"
    );
}

#[test]
fn the_counter_is_gone_after_the_move_and_after_keep_open() {
    let t0 = after_pass("2026-10-01T14:05:00+03:00");
    // перенесли в «Готово» — счётчика нет
    let b = board(vec![waiting(1, "Закрыта", Status::Done)]);
    assert_eq!(state_line(&t0, &b), "обновлено 14:05");
    // «Оставить»: запомнен этот же статус — не считается; другой закрытый статус позже — снова
    let mut kept = waiting(1, "Закрыта", Status::Inbox);
    kept.kept_open_status = Some("Закрыта".into());
    assert_eq!(state_line(&t0, &board(vec![kept.clone()])), "обновлено 14:05");
    kept.kept_open_status = Some("Выполнена".into());
    assert_eq!(state_line(&t0, &board(vec![kept])), "обновлено 14:05 · закрыты в Интрасервисе: 1 — F5");
}

#[test]
fn the_counter_looks_at_numbered_cards_and_at_the_closed_names_of_the_pass() {
    let t0 = after_pass("2026-10-01T14:05:00+03:00");
    // карточка без номера в Интрасервисе не живёт — не считается
    let mut free = waiting(1, "Закрыта", Status::Inbox);
    free.intraservice_id = None;
    assert_eq!(state_line(&t0, &board(vec![free])), "обновлено 14:05");
    // без «закрытых названий» захода (нет справочника) — нечего считать
    let none = Memory { synced_at: Some(at("2026-10-01T14:05:00+03:00")), ..Default::default() };
    assert_eq!(state_line(&none, &board(vec![waiting(1, "Закрыта", Status::Inbox)])), "обновлено 14:05");
    // у карточки статус сервера не известен
    let mut unknown = waiting(2, "", Status::Inbox);
    unknown.external_status = None;
    assert_eq!(state_line(&t0, &board(vec![unknown])), "обновлено 14:05");
}

#[test]
fn a_failed_pass_says_so() {
    let b = board(vec![waiting(1, "Закрыта", Status::InProgress)]);
    let failed = Memory { failed: true, synced_at: None, closed: closed(), ..Default::default() };
    assert_eq!(state_line(&failed, &b), "не удалось обновить", "и счётчика закрытых при этом нет");
}

#[test]
fn the_time_is_not_shifted_by_a_span_it_was_stored_with() {
    // страховка от пересчёта в местный пояс: час берётся из самой даты
    let d = at("2026-10-01T23:59:00-11:00") + Span::zero();
    let m = Memory { synced_at: Some(d), closed: closed(), ..Default::default() };
    assert_eq!(state_line(&m, &board(vec![])), "обновлено 23:59");
}
