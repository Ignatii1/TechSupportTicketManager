//! Доска: `tickets.json` в формате TicketBoard.exe и правила того, что видно на доске (как в C#: `Ticket`, `Matches`,
//! `ColumnViewModel`).

use chrono::{DateTime, FixedOffset, NaiveDate};
use std::fs;
use ticketboard::board::*;

mod common;

use common::STORE_SAMPLE as SAMPLE;

/// Номер карточки вида Guid: другие C# не прочтёт, и прототип их заменяет.
fn g(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn at(s: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(s).unwrap()
}

fn rules() -> Rules {
    Rules { overdue_days: 3, hide_done_days: 7, wip_limit: 5 }
}

fn card(json: &str) -> Ticket {
    parse_tickets(&format!("[{json}]")).unwrap().remove(0)
}

#[test]
fn the_store_check_sample_loads_whole() {
    let tickets = parse_tickets(SAMPLE).expect("образец читается");
    assert_eq!(tickets.len(), 1);
    let t = &tickets[0];
    assert_eq!(t.id, "9b2f6c1e-0000-4000-8000-000000000001");
    assert_eq!(t.title, "Принтер не печатает");
    assert_eq!(t.url, "https://hd/Task/View/702180");
    assert_eq!(t.description, "с утра");
    assert_eq!(t.priority, Priority::High);
    assert_eq!(t.status, Status::Waiting);
    assert_eq!(t.status_changed_at, at("2026-09-02T11:00:00+03:00"));
    assert_eq!(t.completed_at, Some(at("2026-09-03T12:00:00+03:00")));
    assert_eq!(t.intraservice_id, Some(702180));
    assert_eq!(t.external_status.as_deref(), Some("Закрыта"));
    assert_eq!(t.creator.as_deref(), Some("Петрова А."));
    assert_eq!(t.service.as_deref(), Some("Почта"));
    assert_eq!(t.creator_company.as_deref(), Some("ООО Ромашка"));
    assert_eq!(t.unread_comments, 3);
    let files = t.files.as_ref().expect("вложения прочитаны");
    assert_eq!(files.len(), 2);
    assert_eq!((files[0].id, files[0].name.as_deref()), (900101, Some("экран.png")));
    assert_eq!((files[1].id, files[1].name.as_deref()), (900102, None));
    assert_eq!(t.notes.len(), 1);
    assert_eq!(t.notes[0].text, "позвонить");
}

#[test]
fn unknown_fields_nulls_and_missing_fields() {
    // поле из будущей версии — мимо; null и отсутствие — значения по умолчанию, как у C# (Mid, Inbox)
    let t = card(r#"{"Id": "a", "Title": null, "FutureField": {"x": 1}, "Notes": null, "Files": null, "UnreadComments": null}"#);
    assert_eq!(t.title, "");
    assert_eq!(t.priority, Priority::Mid);
    assert_eq!(t.status, Status::Inbox);
    assert!(t.notes.is_empty() && t.files.is_none());
    assert_eq!(t.unread_comments, 0);
    assert_eq!(t.intraservice_id, None);
    assert_eq!(t.number(), "без номера");
    // дата с долями секунды, как пишет .NET (7 знаков)
    let t = card(r#"{"Id": "b", "StatusChangedAt": "2026-10-05T14:03:12.1234567+03:00", "IntraserviceId": 9}"#);
    assert_eq!(Some(t.status_changed_at.date_naive()), NaiveDate::from_ymd_opt(2026, 10, 5));
    assert_eq!(t.number(), "#9");
}

#[test]
fn missing_and_corrupt_files() {
    let dir = std::env::temp_dir().join(format!("tb-rs-board-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("tickets.json");
    let _ = fs::remove_file(&path);
    assert_eq!(load_tickets(&path).map(|t| t.len()), Ok(0), "файла нет — пустая доска");
    fs::write(&path, "[{\"Id\": \"a\", ").unwrap();
    let err = load_tickets(&path).expect_err("битый файл — ошибка, не паника");
    assert!(err.contains("tickets.json"), "{err}");
    fs::write(&path, "[{\"Id\": \"a\", \"Status\": \"Archived\"}]").unwrap();
    assert!(load_tickets(&path).is_err(), "колонка, которой нет, — ошибка, как у C#");
    fs::write(&path, SAMPLE).unwrap();
    assert_eq!(load_tickets(&path).map(|t| t.len()), Ok(1));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn column_titles_and_order() {
    let titles: Vec<_> = Status::ALL.iter().map(|s| s.title()).collect();
    assert_eq!(titles, ["Входящие", "В работе", "Ждёт ответа", "Готово"]);
    for (i, s) in Status::ALL.iter().enumerate() {
        assert_eq!(s.index(), i);
        assert_eq!(Status::from_index(i), Some(*s));
    }
    assert_eq!(Status::from_index(4), None);
    let p: Vec<_> = [Priority::Low, Priority::Mid, Priority::High].iter().map(|p| p.title()).collect();
    assert_eq!(p, ["Низкий", "Средний", "Высокий"]);
}

#[test]
fn age_rules_as_in_csharp() {
    let today = NaiveDate::from_ymd_opt(2026, 10, 10).unwrap();
    let t = |status: &str, changed: &str| card(&format!(r#"{{"Id": "a", "Status": "{status}", "StatusChangedAt": "{changed}"}}"#));
    // дни — по датам (дата записи — по её смещению), не по часам
    assert_eq!(t("InProgress", "2026-10-10T00:01:00+03:00").days_in_status(today), 0);
    assert_eq!(t("InProgress", "2026-10-09T23:59:00+03:00").days_in_status(today), 1);
    assert_eq!(t("InProgress", "2026-10-11T09:00:00+03:00").days_in_status(today), 0, "в будущем — 0, не минус");
    assert_eq!(card(r#"{"Id": "a"}"#).days_in_status(today), 0);
    // подпись
    assert_eq!(t("InProgress", "2026-10-10T09:00:00+03:00").age_label(today), "сегодня");
    assert_eq!(t("InProgress", "2026-10-06T09:00:00+03:00").age_label(today), "4 д");
    // состояние: просрочка 3 дня — внимание с 2, просрочена с 3; «Готово» — всегда нейтрально
    let r = rules();
    assert_eq!(t("InProgress", "2026-10-09T09:00:00+03:00").age_state(today, r), AgeState::Neutral);
    assert_eq!(t("InProgress", "2026-10-08T09:00:00+03:00").age_state(today, r), AgeState::Warn);
    assert_eq!(t("Waiting", "2026-10-07T09:00:00+03:00").age_state(today, r), AgeState::Overdue);
    assert_eq!(t("Done", "2026-09-01T09:00:00+03:00").age_state(today, r), AgeState::Neutral);
}

#[test]
fn old_done_cards_are_hidden() {
    let now = at("2026-10-10T12:00:00+03:00");
    let r = rules();
    let done = |completed: &str| card(&format!(r#"{{"Id": "a", "Status": "Done", "CompletedAt": "{completed}"}}"#));
    assert!(done("2026-10-03T11:59:00+03:00").hidden(now, r), "старше 7 дней — скрыта");
    assert!(!done("2026-10-03T12:01:00+03:00").hidden(now, r), "моложе — видна");
    assert!(!card(r#"{"Id": "a", "Status": "Done"}"#).hidden(now, r), "без даты — видна");
    assert!(
        !card(r#"{"Id": "a", "Status": "InProgress", "CompletedAt": "2026-01-01T00:00:00+03:00"}"#).hidden(now, r),
        "не в «Готово» — видна"
    );
}

#[test]
fn context_line_number_and_move() {
    let t = card(r#"{"Id": "a", "Service": "Почта", "CreatorCompany": "ООО Ромашка"}"#);
    assert_eq!(t.context(), "Почта · ООО Ромашка");
    assert_eq!(card(r#"{"Id": "a", "CreatorCompany": "ООО Ромашка"}"#).context(), "ООО Ромашка");
    assert_eq!(card(r#"{"Id": "a", "Service": " "}"#).context(), "");
    // перенос — как Ticket.MoveTo: дата смены колонки — сейчас, «выполнена» — только в «Готово»
    let now = at("2026-10-10T12:00:00+03:00");
    let mut t = card(r#"{"Id": "a", "Status": "InProgress", "StatusChangedAt": "2026-01-01T00:00:00+03:00"}"#);
    t.move_to(Status::Done, now);
    assert_eq!((t.status, t.status_changed_at, t.completed_at), (Status::Done, now, Some(now)));
    t.move_to(Status::Inbox, now);
    assert_eq!((t.status, t.completed_at), (Status::Inbox, None));
    let before = t.status_changed_at;
    t.move_to(Status::Inbox, at("2026-10-11T12:00:00+03:00"));
    assert_eq!(t.status_changed_at, before, "в ту же колонку — ничего");
}

#[test]
fn board_columns_moves_and_limits() {
    let now = at("2026-10-10T12:00:00+03:00");
    let r = Rules { wip_limit: 2, ..rules() };
    let json = r#"[{"Id": "1", "Status": "Inbox"}, {"Id": "2", "Status": "InProgress"}, {"Id": "3", "Status": "Inbox"},
            {"Id": "4", "Status": "InProgress"}, {"Id": "5", "Status": "Done", "CompletedAt": "2026-01-01T00:00:00+03:00"},
            {"Id": "6", "Status": "Done", "CompletedAt": "2026-10-09T00:00:00+03:00"}, {"Id": "", "Title": "без ключа"}]"#;
    let tickets =
        parse_tickets(&(1..=6).fold(json.to_string(), |j, n| j.replace(&format!("\"Id\": \"{n}\""), &format!("\"Id\": \"{}\"", g(n)))))
            .unwrap();
    let mut board = Board::new(tickets);
    let ids = |b: &Board, s: Status| {
        b.visible(s, now, r, &Filter::default())
            .iter()
            .map(|t| if t.title.is_empty() { t.id[t.id.len() - 1..].to_string() } else { t.title.clone() })
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&board, Status::Inbox), ["1", "3", "без ключа"], "порядок файла");
    assert_eq!(ids(&board, Status::Done), ["6"], "старая «Готово» скрыта");
    assert!(!board.overloaded(Status::InProgress, now, r, &Filter::default()), "2 при лимите 2 — не перегруз");
    // перенос — наверх колонки, как MoveTicket
    assert_eq!(board.move_card(&g(3), Status::InProgress, now), Some(Status::Inbox), "ответ — колонка, откуда ушла");
    assert_eq!(ids(&board, Status::InProgress), ["3", "2", "4"]);
    assert_eq!(ids(&board, Status::Inbox), ["1", "без ключа"]);
    assert!(board.overloaded(Status::InProgress, now, r, &Filter::default()), "3 при лимите 2 — перегруз");
    assert!(!board.overloaded(Status::Inbox, now, r, &Filter::default()), "лимит — только у «В работе»");
    assert_eq!(board.move_card(&g(3), Status::InProgress, now), None, "в ту же колонку — не перенос");
    assert_eq!(board.move_card("нет такой", Status::Done, now), None);
    assert_eq!(board.find(&g(2)).map(|t| t.status), Some(Status::InProgress));
    // карточка без Id получает свой Guid — переносится
    let key = board.visible(Status::Inbox, now, r, &Filter::default())[1].id.clone();
    assert!(is_guid(&key));
    assert_eq!(board.move_card(&key, Status::Waiting, now), Some(Status::Inbox));
    // подписи колонок — как в C#
    assert_eq!(Board::hint(Status::InProgress, r, &Filter::default()), "лимит 2");
    assert_eq!(Board::hint(Status::Done, r, &Filter::default()), "скрыты >7 д");
    assert_eq!(Board::hint(Status::Inbox, r, &Filter::default()), "");
}

#[test]
fn age_text_as_in_the_panel() {
    // как Ticket.AgeText: «с сегодня» / «2 дня» / «5 дней — просрочена»; «Готово» не просрочивается
    let today = NaiveDate::from_ymd_opt(2026, 10, 30).unwrap();
    let r = rules();
    let t = |status: &str, days: i64| {
        let changed = today - chrono::Days::new(days as u64);
        card(&format!(r#"{{"Id": "a", "Status": "{status}", "StatusChangedAt": "{changed}T10:00:00+03:00"}}"#)).age_text(today, r)
    };
    assert_eq!(t("Inbox", 0), "с сегодня");
    assert_eq!(t("Inbox", 1), "1 день");
    assert_eq!(t("Inbox", 2), "2 дня");
    assert_eq!(t("InProgress", 5), "5 дней — просрочена");
    assert_eq!(t("InProgress", 11), "11 дней — просрочена");
    assert_eq!(t("InProgress", 21), "21 день — просрочена");
    assert_eq!(t("Waiting", 22), "22 дня — просрочена");
    assert_eq!(t("Done", 5), "5 дней");
    assert_eq!(plural(14, "день", "дня", "дней"), "дней");
    assert_eq!(plural(104, "день", "дня", "дней"), "дня");
}

#[test]
fn the_board_filter_as_matches() {
    // отбор доски — как `Matches`: слова в названии, описании, номере, ссылке и заметках, без учёта регистра; приоритет;
    // старые «Готово» скрыты, пока включено; лимит «В работе» и подпись «Готово» — по отбору
    let now = at("2026-10-10T12:00:00+03:00");
    let r = Rules { wip_limit: 1, ..rules() };
    let json = format!(
        r#"[{{"Id": "{}", "Title": "Принтер в 305", "Status": "Inbox", "IntraserviceId": 702180, "Priority": "High"}},
        {{"Id": "{}", "Title": "Нет доступа", "Description": "Папка ОТДЕЛА кадров", "Status": "InProgress", "Priority": "Low"}},
        {{"Id": "{}", "Title": "Склад", "Url": "https://helpdesk.example/Task/View/70119", "Status": "InProgress"}},
        {{"Id": "{}", "Title": "Звонок", "Status": "Waiting",
          "Notes": [{{"Id": "{}", "Text": "перезвонить Петровой", "CreatedAt": "2026-10-01T09:00:00+03:00"}}]}},
        {{"Id": "{}", "Title": "Старая", "Status": "Done", "CompletedAt": "2026-01-01T00:00:00+03:00"}}]"#,
        g(1),
        g(2),
        g(3),
        g(4),
        g(9),
        g(5)
    );
    let board = Board::new(parse_tickets(&json).unwrap());
    let shown =
        |f: &Filter| -> Vec<String> { Status::ALL.iter().flat_map(|&s| board.visible(s, now, r, f)).map(|t| t.title.clone()).collect() };
    let words = |text: &str| Filter { text: text.into(), ..Filter::default() };
    assert_eq!(shown(&Filter::default()), ["Принтер в 305", "Нет доступа", "Склад", "Звонок"], "старая «Готово» скрыта");
    assert_eq!(shown(&words("  ")), shown(&Filter::default()), "одни пробелы — все");
    assert_eq!(shown(&words("принтер")), ["Принтер в 305"], "регистр не важен");
    assert_eq!(shown(&words(" склад ")), ["Склад"], "пробелы по краям не в счёт");
    assert_eq!(shown(&words("отдела")), ["Нет доступа"], "описание");
    assert_eq!(shown(&words("#7021")), ["Принтер в 305"], "номер");
    assert_eq!(shown(&words("70119")), ["Склад"], "ссылка");
    assert_eq!(shown(&words("ПЕТРОВОЙ")), ["Звонок"], "заметки");
    assert_eq!(shown(&words("без номера")), ["Нет доступа", "Склад", "Звонок"], "у карточки без номера — «без номера»");
    assert!(shown(&words("нет такого")).is_empty());
    let high = Filter { priority: Some(Priority::High), ..Filter::default() };
    assert_eq!(shown(&high), ["Принтер в 305"], "приоритет");
    let low_words = Filter { text: "склад".into(), priority: Some(Priority::Low), ..Filter::default() };
    assert!(shown(&low_words).is_empty(), "и слова, и приоритет");
    let all = Filter { hide_old_done: false, ..Filter::default() };
    assert_eq!(shown(&all).last().map(String::as_str), Some("Старая"), "показаны все");
    assert!(shown(&Filter { text: "старая".into(), ..Filter::default() }).is_empty(), "скрытая не находится");
    // лимит «В работе» — по видимым (`IsOverloaded` — `VisibleCount`)
    assert!(board.overloaded(Status::InProgress, now, r, &Filter::default()), "2 при лимите 1");
    assert!(!board.overloaded(Status::InProgress, now, r, &words("склад")), "видна одна");
    // подпись «Готово» — переключатель: что скрыто или что видно всё
    assert_eq!(Board::hint(Status::Done, r, &Filter::default()), "скрыты >7 д");
    assert_eq!(Board::hint(Status::Done, r, &all), "видны все");
    assert_eq!(Board::hint(Status::InProgress, r, &all), "лимит 1");
    assert_eq!(Board::hint(Status::Inbox, r, &all), "");
}

#[test]
fn a_title_is_one_line() {
    // название — одной строкой, как у C#: перевод строки (вставка) — пробел, несколько подряд — один
    assert_eq!(one_line("Принтер\r\nне печатает\nсовсем"), "Принтер не печатает совсем");
    assert_eq!(one_line("один  пробел внутри не трогается "), "один  пробел внутри не трогается ");
    assert_eq!(one_line("\n\nа\n\n"), "а");
    assert_eq!(one_line(""), "");
}

#[test]
fn hidden_boundary_and_read_errors() {
    // ровно N дней назад — ещё видна: скрыты только раньше (как `done < now.AddDays(-N)`)
    let now = at("2026-10-10T12:00:00+03:00");
    let t = card(r#"{"Id": "a", "Status": "Done", "CompletedAt": "2026-10-03T12:00:00+03:00"}"#);
    assert!(!t.hidden(now, rules()));
    // файл есть, но не читается (на его месте папка) — ошибка, а не «пустая доска»
    let dir = std::env::temp_dir().join(format!("tb-rs-board-dir-{}", std::process::id()));
    fs::create_dir_all(dir.join("tickets.json")).unwrap();
    let err = load_tickets(&dir.join("tickets.json")).expect_err("не читается — ошибка");
    assert!(err.contains("tickets.json"), "{err}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn duplicate_ids_get_their_own_keys() {
    // два одинаковых Id (правка руками, слияние) — у каждой карточки свой: перенос одной не трогает другую
    let now = at("2026-10-10T12:00:00+03:00");
    let x = g(7);
    let json = format!(r#"[{{"Id": "{x}", "Title": "первая"}}, {{"Id": "{x}", "Title": "вторая"}}, {{"Title": "третья"}}]"#);
    let mut board = Board::new(parse_tickets(&json).unwrap());
    let keys: Vec<String> = board.all().map(|t| t.id.clone()).collect();
    assert_eq!(keys.len(), 3);
    assert!(keys[0] != keys[1] && keys[1] != keys[2] && keys[0] != keys[2], "{keys:?}");
    assert_eq!(keys[0], x, "первая сохраняет свой Id");
    assert_eq!(board.move_card(&keys[1], Status::Done, now), Some(Status::Inbox));
    let titles = |s| board.visible(s, now, rules(), &Filter::default()).iter().map(|t| t.title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(Status::Inbox), ["первая", "третья"]);
    assert_eq!(titles(Status::Done), ["вторая"]);
}

#[test]
fn edits_as_in_the_board() {
    let now = at("2026-10-10T12:00:00+03:00");
    let later = at("2026-10-11T09:00:00+03:00");
    let json = format!(
        r#"[{{"Id": "{}", "Title": "a", "Status": "Inbox"}}, {{"Id": "{}", "Title": "b", "Status": "Done", "CompletedAt": "2026-10-09T00:00:00+03:00"}},
            {{"Id": "{}", "Title": "c", "Status": "Waiting"}}]"#,
        g(1),
        g(2),
        g(3)
    );
    let mut board = Board::new(parse_tickets(&json).unwrap());
    let titles = |b: &Board| b.all().map(|t| t.title.clone()).collect::<Vec<_>>();
    // новая — во «Входящие» сверху, как Insert; номер, даты и колонка — как у new Ticket()
    let mut fresh = Ticket::new(now);
    fresh.title = "новая".into();
    fresh.status = Status::Done; // куда бы ни целилась — во «Входящие»
    assert!(is_guid(&fresh.id) && fresh.created_at == now && fresh.status_changed_at == now && fresh.priority == Priority::Mid);
    board.insert(fresh);
    assert_eq!(titles(&board), ["новая", "a", "c", "b"], "запись — колонки слева направо, сверху вниз");
    assert_eq!(board.len(), 4);
    // ←/→: у края — ничего; шаг — колонка рядом, наверх
    assert!(!board.shift(&g(1), -1, now), "левее «Входящих» некуда");
    assert!(board.shift(&g(1), 1, later));
    assert_eq!(board.find(&g(1)).map(|t| (t.status, t.status_changed_at)), Some((Status::InProgress, later)));
    assert!(!board.shift(&g(2), 1, now), "правее «Готово» некуда");
    assert!(board.shift(&g(3), 1, later), "в «Готово»");
    assert_eq!(board.find(&g(3)).map(|t| t.completed_at), Some(Some(later)));
    assert_eq!(titles(&board), ["новая", "a", "c", "b"], "c — наверх «Готово»");
    // из «Готово» назад — «выполнена» снята
    assert_eq!(board.move_card(&g(2), Status::Waiting, later), Some(Status::Done));
    assert_eq!(board.find(&g(2)).map(|t| (t.status, t.completed_at)), Some((Status::Waiting, None)));
    assert!(!board.shift("нет такой", 1, now));
    // заметки: сверху, без пробелов по краям; пустая — нет; удаление по номеру
    let t = board.find_mut(&g(1)).unwrap();
    assert!(!t.add_note("   ", now), "пустая — не добавляется");
    assert!(t.add_note("  позвонить  ", now) && t.add_note("перезвонил", later));
    assert_eq!(board.find(&g(1)).map(|t| t.notes.len()), Some(2), "заметки — у той самой карточки");
    assert!(board.find(&g(3)).is_some_and(|t| t.notes.is_empty()));
    let t = board.find_mut(&g(1)).unwrap();
    assert_eq!(t.notes.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["перезвонил", "позвонить"]);
    assert!(is_guid(&t.notes[0].id) && t.notes[0].created_at == later);
    let first = t.notes[1].id.clone();
    assert!(t.delete_note(&first) && !t.delete_note(&first));
    assert_eq!(t.notes.len(), 1);
    // удаление с доски; вопрос перед ним — с номером: «в Интрасервисе останется»
    let mut numbered = Ticket::new(now);
    numbered.title = "Принтер".into();
    numbered.intraservice_id = Some(702180);
    assert_eq!(delete_question(&numbered), "#702180  «Принтер»\n\nВ Интрасервисе она останется.");
    assert_eq!(delete_question(board.find(&g(1)).unwrap()), "«a»");
    assert_eq!(board.remove(&g(1)).map(|t| t.title), Some("a".into()));
    assert!(board.remove(&g(1)).is_none() && board.find(&g(1)).is_none());
    assert_eq!(board.len(), 3);
    assert!(!board.is_empty() && Board::default().is_empty());
    assert_eq!(board.numbers(), std::collections::HashSet::new(), "номеров на доске нет");
}

#[test]
fn panel_lines_and_net_precision() {
    // строки панели — как CreatorRole, CreatorContacts, ServiceText: части через « · », пустые — мимо
    let t = card(
        r#"{"Id": "a", "CreatorPosition": "Бухгалтер", "CreatorCompany": "ООО Ромашка", "CreatorPhone": "+7 900", "CreatorEmail": " ",
            "Service": "Почта", "TaskType": "Инцидент"}"#,
    );
    assert_eq!(
        (t.creator_role(), t.creator_contacts(), t.service_text()),
        ("Бухгалтер · ООО Ромашка".into(), "+7 900".into(), "Почта · Инцидент".into())
    );
    let bare = card(r#"{"Id": "a"}"#);
    assert_eq!((bare.creator_role(), bare.creator_contacts(), bare.service_text()), (String::new(), String::new(), String::new()));
    // время — с точностью .NET: доли секунды до 100 нс
    let d = at("2026-10-10T12:00:00.123456789+03:00");
    assert_eq!(ticks(d), at("2026-10-10T12:00:00.1234567+03:00"));
    assert_eq!(ticks(at("2026-10-10T12:00:00+03:00")), at("2026-10-10T12:00:00+03:00"));
    let n = now();
    assert!(
        n.timestamp_subsec_nanos().is_multiple_of(100) && (ticketboard::clock::now().fixed_offset() - n).num_milliseconds().abs() < 1000
    );
}

#[test]
fn server_changed_lives_in_memory_only() {
    // `[JsonIgnore] ServerChanged`: из tickets.json не читается (даже если кто-то его туда записал) и в него не пишется
    let mut t = card(r#"{"Id":"9b2f6c1e-0000-4000-8000-000000000002","Title":"x","ServerChanged":"2026-10-09T15:00:00+03:00"}"#);
    assert_eq!(t.server_changed, None, "не читается");
    t.other.remove("ServerChanged"); // чужой ключ из файла — «прочее», его судьба здесь не проверяется
    t.server_changed = Some(at("2026-10-09T15:00:00+03:00"));
    let written = tickets_json(&Board::new(vec![t])).unwrap();
    assert!(!written.contains("ServerChanged") && !written.contains("server_changed"), "не пишется: {written}");
}

/// Перенос отвечает, откуда карточка ушла (по этому ответу окно решит, предлагать ли запись статуса): из каждой колонки — её
/// колонкой; «нет такой» и «в ту же» — ничего, и доска не тронута; `shift` идёт тем же путём.
#[test]
fn move_card_answers_the_column_it_left() {
    let now = at("2026-10-10T12:00:00+03:00");
    let later = at("2026-10-11T09:00:00+03:00");
    let json = format!(
        r#"[{{"Id": "{}", "Title": "a", "Status": "Inbox"}}, {{"Id": "{}", "Title": "b", "Status": "InProgress"}},
            {{"Id": "{}", "Title": "c", "Status": "Waiting"}}, {{"Id": "{}", "Title": "d", "Status": "Done", "CompletedAt": "2026-10-09T00:00:00+03:00"}}]"#,
        g(1),
        g(2),
        g(3),
        g(4)
    );
    let mut board = Board::new(parse_tickets(&json).unwrap());
    assert_eq!(board.move_card(&g(4), Status::Inbox, later), Some(Status::Done), "из «Готово»");
    assert_eq!(board.move_card(&g(3), Status::Done, later), Some(Status::Waiting), "из «Ожидание»");
    assert_eq!(board.move_card(&g(2), Status::Waiting, later), Some(Status::InProgress), "из «В работе»");
    assert_eq!(board.move_card(&g(1), Status::InProgress, later), Some(Status::Inbox), "из «Входящих»");
    let before = board.all().map(|t| (t.id.clone(), t.status, t.status_changed_at)).collect::<Vec<_>>();
    assert_eq!(board.move_card(&g(1), Status::InProgress, now), None, "в ту же колонку");
    assert_eq!(board.move_card("нет такой", Status::Inbox, now), None, "неизвестный номер");
    let after = board.all().map(|t| (t.id.clone(), t.status, t.status_changed_at)).collect::<Vec<_>>();
    assert_eq!(before, after, "ответ «ничего» — доска не тронута");
    // shift: тот же перенос — карточка наверху новой колонки, дата смены статуса — «сейчас»
    assert!(board.shift(&g(1), 1, now));
    assert_eq!(board.find(&g(1)).map(|t| (t.status, t.status_changed_at)), Some((Status::Waiting, now)));
}

/// Доска из видимых и спрятанных карточек: буквы — ключи, «!» после буквы — названа «прочее» (отбор по слову «дело» её прячет).
fn lettered(columns: [&str; 4]) -> Board {
    let mut tickets = Vec::new();
    for (status, letters) in Status::ALL.into_iter().zip(columns) {
        let mut chars = letters.chars().peekable();
        while let Some(c) = chars.next() {
            let title = if chars.next_if_eq(&'!').is_some() { "прочее" } else { "дело" };
            let mut t = card(&format!(r#"{{"Id": "{}", "Title": "{title}", "StatusChangedAt": "2026-11-01T10:00:00+03:00"}}"#, k(c)));
            t.status = status;
            tickets.push(t);
        }
    }
    Board::new(tickets)
}

/// Буква карточки — её ключом (ключ — Guid) и обратно.
fn k(c: char) -> String {
    g(c as u32)
}

fn letter(key: &str) -> char {
    char::from_u32(key[24..].parse().unwrap()).unwrap()
}

fn order(board: &Board, status: Status) -> String {
    board.all().filter(|t| t.status == status).map(|t| letter(&t.id)).collect()
}

fn shown_only() -> Filter {
    Filter { text: "дело".into(), ..Filter::default() }
}

/// Перенос мышью: карточка встаёт на место под курсором (`at` — место среди видимых), а не наверх.
#[test]
fn a_dropped_card_takes_the_place_it_was_dropped_at() {
    let now = at("2026-11-20T10:00:00+03:00");
    // (куда, место, что вышло во «В работе»); «Входящие» — «a», спрятанные — «x», «y»
    for (work, place, expected) in [
        ("bcd", 0, "abcd"),
        ("bcd", 1, "bacd"),
        ("bcd", 3, "bcda"),
        ("bcd", 9, "bcda"),
        ("", 0, "a"),
        // перед видимой — вплотную к ней: спрятанные остаются, где были
        ("bx!c", 1, "bxac"),
        ("x!bc", 0, "xabc"),
        // в конец — за последней видимой, спрятанные ниже неё
        ("bcx!y!", 2, "bcaxy"),
        ("x!y!", 0, "axy"),
    ] {
        let mut b = lettered(["a", work, "", ""]);
        assert!(b.place(&k('a'), Status::InProgress, place, now, rules(), &shown_only()), "«{work}», место {place}");
        assert_eq!(order(&b, Status::InProgress), expected, "«{work}», место {place}");
        assert_eq!(order(&b, Status::Inbox), "");
        let t = b.find(&k('a')).unwrap();
        assert_eq!((t.status, t.status_changed_at), (Status::InProgress, now), "другая колонка — возраст заново");
    }
}

#[test]
fn a_card_dropped_in_its_own_column_changes_places_and_keeps_its_age() {
    let now = at("2026-11-20T10:00:00+03:00");
    // место считается вместе с самой карточкой: её и видят в колонке, пока несут
    for (column, key, place, expected, changed) in [
        ("abcd", 'c', 0, "cabd", true),
        ("abcd", 'c', 1, "acbd", true),
        ("abcd", 'a', 2, "bacd", true),
        ("abcd", 'a', 4, "bcda", true),
        // на себя и сразу за собой — то же место
        ("abcd", 'b', 1, "abcd", false),
        ("abcd", 'b', 2, "abcd", false),
        ("abcd", 'd', 4, "abcd", false),
        ("abcd", 'd', 9, "abcd", false),
        ("a", 'a', 0, "a", false),
        ("a", 'a', 1, "a", false),
        // спрятанная между видимыми: «b» ниже «c» — за ней, «x» не двигается
        ("ax!bc", 'b', 3, "axcb", true),
        ("ax!bc", 'c', 0, "caxb", true),
        ("abx!", 'a', 2, "bax", true),
    ] {
        let mut b = lettered(["", column, "", ""]);
        assert_eq!(b.place(&k(key), Status::InProgress, place, now, rules(), &shown_only()), changed, "«{column}»: {key} на {place}");
        assert_eq!(order(&b, Status::InProgress), expected, "«{column}»: {key} на {place}");
        assert_eq!(b.find(&k(key)).unwrap().status_changed_at, at("2026-11-01T10:00:00+03:00"), "возраст прежний");
    }
}

#[test]
fn placing_an_unknown_card_changes_nothing() {
    let mut b = lettered(["a", "b", "", ""]);
    assert!(!b.place(&k('z'), Status::InProgress, 0, at("2026-11-20T10:00:00+03:00"), rules(), &shown_only()));
    assert_eq!((order(&b, Status::Inbox), order(&b, Status::InProgress)), ("a".into(), "b".into()));
}

/// Стрелка по видимым в прежнем виде доски.
fn neighbour(b: &Board, key: &str, step: Step, now: Date, rules: Rules, filter: &Filter) -> Option<String> {
    neighbour_in(&Status::ALL.map(|s| b.visible(s, now, rules, filter)), key, step)
}

/// ↑/↓, Home/End — по видимым карточкам колонки; у края — остаться; выбора нет (или он спрятан отбором) — первая видимая доски.
#[test]
fn arrows_walk_the_visible_cards_of_the_column() {
    let now = at("2026-11-20T10:00:00+03:00");
    let b = lettered(["x!", "ay!bcz!", "d", ""]);
    for (key, step, expected) in [
        (k('a'), Step::Down, Some('b')),
        (k('b'), Step::Down, Some('c')),
        (k('c'), Step::Down, None),
        (k('c'), Step::Up, Some('b')),
        (k('a'), Step::Up, None),
        (k('c'), Step::First, Some('a')),
        (k('a'), Step::First, None),
        (k('a'), Step::Last, Some('c')),
        (k('c'), Step::Last, None),
        (k('d'), Step::Down, None),
        (String::new(), Step::Down, Some('a')),
        (String::new(), Step::Up, Some('a')),
        (String::new(), Step::Last, Some('a')),
        (k('y'), Step::Down, Some('a')),
        ("нет такой".into(), Step::Up, Some('a')),
    ] {
        assert_eq!(neighbour(&b, &key, step, now, rules(), &shown_only()).map(|n| letter(&n)), expected, "{key:?} {step:?}");
    }
    let empty = lettered(["x!", "", "", ""]);
    assert_eq!(neighbour(&empty, "", Step::Down, now, rules(), &shown_only()), None, "видимых нет");
    assert_eq!(neighbour(&lettered(["", "", "", ""]), "", Step::Down, now, rules(), &Filter::default()), None, "доска пуста");
}

/// Быстрый поиск (1.4.0): карточка, где есть все слова, — каждое где угодно: название, описание, номер, ссылка, заметки; спрятанные
/// отбором и старые «Готово» — тоже; порядок — доски.
#[test]
fn quick_search_finds_cards_by_all_their_words() {
    let t = |n: u32, status: &str, extra: &str| card(&format!(r#"{{"Id": "{}", "Status": "{status}", {extra}}}"#, g(n)));
    let b = Board::new(vec![
        t(1, "Inbox", r#""Title": "Принтер не печатает", "IntraserviceId": 702180, "Url": "https://hd/Task/View/702180""#),
        t(2, "InProgress", r#""Title": "Сканер", "Description": "рядом с ПРИНТЕРОМ на складе""#),
        t(3, "Done", r#""Title": "Счёт за принтер", "CompletedAt": "2020-01-01T10:00:00+03:00""#),
        t(4, "Inbox", &format!(r#""Title": "Папка", "Notes": [{{"Id": "{}", "Text": "принтер ни при чём"}}]"#, g(77))),
        t(5, "Waiting", r#""Title": "Другое", "IntraserviceId": 702185"#),
    ]);
    let found = |words: &[&str], id: Option<i32>| -> Vec<u32> {
        b.mentioning(words, id).iter().map(|t| (1..=5).find(|&n| g(n) == t.id).unwrap()).collect()
    };
    assert_eq!(found(&["принтер"], None), [1, 4, 2, 3], "в названии, описании, заметке; порядок — по колонкам");
    assert_eq!(found(&["принтер", "складе"], None), [2], "все слова, не обязательно подряд");
    assert_eq!(found(&["печатает", "принтер"], None), [1], "и в любом порядке");
    assert_eq!(found(&["принтер", "ксерокс"], None), [0u32; 0], "одного слова нет — не она");
    assert_eq!(found(&["счет"], None), [3], "«ё» и «е» — одно");
    assert_eq!(found(&["7021"], None), [1, 5], "часть номера");
    assert_eq!(found(&["#702185"], None), [5]);
    assert_eq!(found(&["№702185"], None), [5], "«№» — тот же «#»");
    assert_eq!(found(&["https://hd.example/view/702185"], Some(702185)), [5], "ссылка — по номеру из неё");
    assert_eq!(found(&["7021"], Some(7021)), [1, 5], "номер ещё набирают");
    assert_eq!(found(&["принтер"], Some(702185)), [5, 1, 4, 2, 3], "карточка самой заявки — первой, и не повторена");
    assert_eq!(found(&[], None), [0u32; 0], "слов нет — не вся доска");
    assert_eq!(found(&["без"], None), [0u32; 0], "«без номера» — подпись карточки, а не её слово");
}

// ---------- отбор «Молчат» (карточка S3, 1.11.0) ----------

/// Только молчащие: сами карточки, `n` — их номера в `silent_sample` (`g`).
fn silent_of(n: &[u32]) -> Filter {
    Filter { silent: Some(n.iter().map(|n| g(*n)).collect()), ..Filter::default() }
}

/// Четыре заявки с номерами и своя карточка без номера; во «В работе» — две из них.
fn silent_sample() -> Board {
    let json = format!(
        r#"[{{"Id": "{}", "Title": "Принтер", "Status": "Inbox", "IntraserviceId": 702180, "Priority": "High"}},
        {{"Id": "{}", "Title": "Сканер", "Status": "InProgress", "IntraserviceId": 702181, "Priority": "Low"}},
        {{"Id": "{}", "Title": "Склад", "Status": "InProgress", "IntraserviceId": 702182, "Priority": "High"}},
        {{"Id": "{}", "Title": "Своя 702180", "Status": "Waiting"}},
        {{"Id": "{}", "Title": "Почта", "Status": "Waiting", "IntraserviceId": 702183}}]"#,
        g(1),
        g(2),
        g(3),
        g(4),
        g(5)
    );
    Board::new(parse_tickets(&json).unwrap())
}

fn titles(board: &Board, f: &Filter) -> Vec<String> {
    let now = at("2026-10-10T12:00:00+03:00");
    Status::ALL.iter().flat_map(|&s| board.visible(s, now, rules(), f)).map(|t| t.title.clone()).collect()
}

#[test]
fn the_silent_filter_keeps_these_cards() {
    let b = silent_sample();
    assert_eq!(titles(&b, &Filter::default()).len(), 5, "не отбирать — вся доска");
    assert_eq!(titles(&b, &silent_of(&[1])), ["Принтер"], "одна");
    assert_eq!(titles(&b, &silent_of(&[5, 2])), ["Сканер", "Почта"], "несколько");
    assert_eq!(titles(&b, &silent_of(&[4])), ["Своя 702180"], "и карточка без номера: ждать можно и по ней");
    assert_eq!(titles(&b, &silent_of(&[9])), [""; 0], "таких нет");
}

#[test]
fn an_empty_silent_set_shows_nothing() {
    let b = silent_sample();
    assert_eq!(titles(&b, &silent_of(&[])), [""; 0], "пустой набор — ни одной карточки, и без номера тоже");
}

#[test]
fn the_silent_filter_narrows_together_with_words_and_priority() {
    let b = silent_sample();
    let set = silent_of(&[1, 3, 5]);
    assert_eq!(titles(&b, &set), ["Принтер", "Склад", "Почта"], "проверка сама: только набор");
    let words = Filter { text: "скл".into(), ..set.clone() };
    assert_eq!(titles(&b, &words), ["Склад"], "и слова, и отметка");
    assert_eq!(titles(&b, &Filter { text: "скан".into(), ..set.clone() }), [""; 0], "слова есть, отметки нет");
    let high = Filter { priority: Some(Priority::High), ..set.clone() };
    assert_eq!(titles(&b, &high), ["Принтер", "Склад"], "и приоритет, и отметка");
    let all = Filter { text: "скл".into(), priority: Some(Priority::High), ..set };
    assert_eq!(titles(&b, &all), ["Склад"], "все три сразу");
}

#[test]
fn the_overload_counts_what_the_silent_filter_leaves_visible() {
    // как поиск по доске (`IsOverloaded` — `VisibleCount`): значок перегруза — по видимым
    let b = silent_sample();
    let now = at("2026-10-10T12:00:00+03:00");
    let r = Rules { wip_limit: 1, ..rules() };
    assert!(b.overloaded(Status::InProgress, now, r, &Filter::default()), "проверка сама: 2 при лимите 1");
    assert!(!b.overloaded(Status::InProgress, now, r, &silent_of(&[2])), "видна одна");
}

/// Та же доска букв, что у отбора по словам: видимые — из набора, «!» — без отметки.
fn marked(columns: [&str; 4]) -> (Board, Filter) {
    let mut b = lettered(columns);
    let mut cards = std::collections::HashSet::new();
    for letter in columns.iter().flat_map(|c| c.chars()).filter(|c| *c != '!') {
        let t = b.find_mut(&k(letter)).unwrap();
        if t.title == "дело" {
            cards.insert(t.id.clone());
        }
    }
    (b, Filter { silent: Some(cards), ..Filter::default() })
}

#[test]
fn a_card_dropped_under_the_silent_filter_takes_its_place_among_the_visible() {
    let now = at("2026-11-20T10:00:00+03:00");
    for (work, place, expected) in [("bx!c", 1, "bxac"), ("x!bc", 0, "xabc"), ("bcx!y!", 2, "bcaxy"), ("x!y!", 0, "axy")] {
        let (mut b, f) = marked(["a", work, "", ""]);
        assert!(b.place(&k('a'), Status::InProgress, place, now, rules(), &f), "«{work}», место {place}");
        assert_eq!(order(&b, Status::InProgress), expected, "«{work}», место {place}");
    }
}

#[test]
fn arrows_walk_the_silent_cards_only() {
    let now = at("2026-11-20T10:00:00+03:00");
    let (b, f) = marked(["x!", "ay!bcz!", "d", ""]);
    for (key, step, expected) in [
        (k('a'), Step::Down, Some('b')),
        (k('c'), Step::Down, None),
        (k('b'), Step::Up, Some('a')),
        (k('a'), Step::Last, Some('c')),
        (k('c'), Step::First, Some('a')),
        (String::new(), Step::Down, Some('a')),
        (k('y'), Step::Down, Some('a')),
    ] {
        assert_eq!(neighbour(&b, &key, step, now, rules(), &f).map(|n| letter(&n)), expected, "{key:?} {step:?}");
    }
}

// ---------- ход, названный рукой (1.17.0, решения 5–7, проверка 7) ----------

fn day(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap()
}

/// Карточка файла с таким полем «HandTurn» — как она есть в JSON; пусто — поля нет.
fn with_turn(value: &str) -> String {
    let field = if value.is_empty() { String::new() } else { format!(r#", "HandTurn": {value}"#) };
    format!(r#"[{{"Id": "{}", "Title": "Принтер"{field}}}, {{"Id": "{}", "Title": "Сканер"}}]"#, g(1), g(2))
}

/// Как карточка записана в `tickets.json`: все поля, что пишутся всегда, ход рукой — `turn` — и незнакомое поле после него.
fn stored(n: u32, turn: &str) -> String {
    format!(
        r#"  {{
    "Id": "{}",
    "CreatedAt": "2026-12-01T10:00:00+03:00",
    "Notes": [],
    "Title": "Принтер",
    "Url": "",
    "Description": "",
    "Priority": "Mid",
    "Status": "Inbox",
    "StatusChangedAt": "2026-12-01T10:00:00+03:00",
    "UnreadComments": 0,
    "AssignedToMe": true{turn},
    "Appendix": {{
      "x": 1
    }}
  }}"#,
        g(n)
    )
}

#[test]
fn a_hand_turn_stands_in_the_file_after_assigned_to_me_and_only_when_named() {
    let turn = r#",
    "HandTurn": {
      "Ours": false,
      "At": "2026-12-28T10:00:30.1234567+03:00",
      "Until": "2027-01-12",
      "Color": "red"
    }"#;
    let without_day = r#",
    "HandTurn": {
      "Ours": true,
      "At": "2026-12-28T10:00:00+03:00"
    }"#;
    // «Appendix» и «Color» программа не знает: что пишет версия новее, цело и на своём месте
    let file = format!("[\n{},\n{},\n{}\n]", stored(1, turn), stored(2, ""), stored(3, without_day));
    let board = Board::new(parse_tickets(&file).unwrap());
    let turns: Vec<_> = board.all().map(|t| t.hand_turn.as_ref().map(|h| (h.ours, h.at, h.until, h.other.len()))).collect();
    let want = [
        Some((false, at("2026-12-28T10:00:30.1234567+03:00"), Some(day("2027-01-12")), 1)),
        None,
        Some((true, at("2026-12-28T10:00:00+03:00"), None, 0)),
    ];
    assert_eq!(turns, want);
    assert_eq!(tickets_json(&board).unwrap(), file, "прочитан и записан — тот же файл, байт в байт");
}

#[test]
fn a_file_without_hand_turns_stays_byte_for_byte() {
    // поле новое: файл прежней версии от одного чтения и записи не меняется
    let file = format!("[\n{},\n{}\n]", stored(1, ""), stored(2, ""));
    let mut board = Board::new(parse_tickets(&file).unwrap());
    assert_eq!(tickets_json(&board).unwrap(), file);
    // назвали и сняли — тоже как было
    let now = at("2026-12-28T10:00:00+03:00");
    assert!(board.name_turn(&g(1), true, None, now), "ход назван");
    assert!(tickets_json(&board).unwrap().contains("HandTurn"), "и записан");
    assert!(board.forget_turn(&g(1)), "ход снят");
    assert_eq!(tickets_json(&board).unwrap(), file);
}

#[test]
fn garbage_in_the_hand_turn_does_not_break_the_board() {
    let good = r#"{"Ours": false, "At": "2026-12-28T10:00:00+03:00", "Until": "2027-01-12"}"#;
    let read = |value: &str| parse_tickets(&with_turn(value)).map(|cards| (cards.len(), cards[0].hand_turn.is_some()));
    assert_eq!(read(good), Ok((2, true)), "для сравнения: верный ход читается");
    let wrong: Vec<String> = [
        "null",
        r#""мой ход""#,
        "7",
        "true",
        "[]",
        r#"[true, "2026-12-28T10:00:00+03:00"]"#,
        "{}",
        r#"{"Ours": true}"#,
        r#"{"Ours": true, "At": null}"#,
        r#"{"Ours": true, "At": ""}"#,
        r#"{"Ours": true, "At": "вчера"}"#,
        r#"{"Ours": true, "At": "2026-02-31T10:00:00+03:00"}"#,
        r#"{"Ours": true, "At": 5}"#,
        r#"{"At": "2026-12-28T10:00:00+03:00"}"#,
        r#"{"Ours": "да", "At": "2026-12-28T10:00:00+03:00"}"#,
        r#"{"Ours": false, "At": "2026-12-28T10:00:00+03:00", "Until": "31.02.2027"}"#,
        r#"{"Ours": false, "At": "2026-12-28T10:00:00+03:00", "Until": "2027-02-31"}"#,
    ]
    .into_iter()
    .filter(|value| read(value) != Ok((2, false)))
    .map(|value| format!("{value}: {:?}", read(value)))
    .collect();
    assert!(wrong.is_empty(), "доска читается, а хода нет:\n  {}", wrong.join("\n  "));
}

#[test]
fn a_turn_named_over_garbage_is_written_once() {
    let mut board = Board::new(parse_tickets(&with_turn(r#""мой ход""#)).unwrap());
    assert!(!tickets_json(&board).unwrap().contains("HandTurn"), "непонятное не хранится");
    assert!(board.name_turn(&g(1), true, None, at("2026-12-28T10:00:00+03:00")));
    let json = tickets_json(&board).unwrap();
    assert_eq!(json.matches("\"HandTurn\"").count(), 1, "{json}");
    assert!(parse_tickets(&json).unwrap()[0].hand_turn.as_ref().is_some_and(|t| t.ours), "и читается назад");
}

/// Ход рукой у карточки: наш ли, когда назван, до какого дня.
fn turn_of(board: &Board, key: &str) -> Option<(bool, Date, Option<NaiveDate>)> {
    board.find(key).and_then(|t| t.hand_turn.as_ref()).map(|h| (h.ours, h.at, h.until))
}

#[test]
fn naming_a_turn_remembers_when_and_the_same_turn_again_is_a_new_one() {
    // прежний мог уже кончиться: ответили — и снова «ждём»
    let mut board = lettered(["a", "b", "c", "d"]);
    let hour = |h: u32| at(&format!("2026-12-28T{h:02}:00:00+03:00"));
    let (january, february) = (Some(day("2027-01-12")), Some(day("2027-02-12")));
    let mut wrong = Vec::new();
    // (что назвали, в котором часу, изменилось ли, что теперь)
    for (what, ours, until, h, changed, now) in [
        ("мой ход", true, None, 1, true, (true, hour(1), None)),
        ("он же", true, None, 2, true, (true, hour(2), None)),
        ("ждём", false, None, 3, true, (false, hour(3), None)),
        ("ждём ещё раз", false, None, 4, true, (false, hour(4), None)),
        ("ждём до дня", false, january, 5, true, (false, hour(5), january)),
        ("до того же дня", false, january, 6, true, (false, hour(6), january)),
        ("до другого", false, february, 7, true, (false, hour(7), february)),
        ("просто ждём — день снят", false, None, 8, true, (false, hour(8), None)),
        ("снова мой", true, None, 9, true, (true, hour(9), None)),
    ] {
        let got = (board.name_turn(&k('a'), ours, until, hour(h)), turn_of(&board, &k('a')));
        if got != (changed, Some(now)) {
            wrong.push(format!("{what}: {got:?} вместо {:?}", (changed, Some(now))));
        }
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
    assert!(board.name_turn(&k('b'), true, None, hour(1)) && board.name_turn(&k('c'), false, None, hour(1)), "в любой открытой колонке");
}

#[test]
fn a_turn_is_not_named_for_a_done_or_unknown_card() {
    let mut board = lettered(["a", "", "", "d"]);
    let now = at("2026-12-28T10:00:00+03:00");
    assert!(board.name_turn(&k('a'), true, None, now), "для сравнения: открытая");
    assert!(!board.name_turn(&k('d'), true, None, now) && !board.name_turn(&k('d'), false, None, now), "«Готово»: хода нет");
    assert!(!board.name_turn("нет такой", true, None, now));
    assert_eq!((turn_of(&board, &k('a')), turn_of(&board, &k('d'))), (Some((true, now, None)), None));
}

#[test]
fn naming_and_forgetting_a_turn_move_nothing() {
    let mut board = lettered(["ab", "cd", "", ""]);
    let now = at("2026-12-28T10:00:00+03:00");
    let look = |b: &Board| b.all().map(|t| (letter(&t.id), t.status, t.status_changed_at)).collect::<Vec<_>>();
    let before = look(&board);
    assert!(board.name_turn(&k('d'), false, None, now));
    assert_eq!(look(&board), before, "колонка, место и возраст прежние");
    assert_eq!(turn_of(&board, &k('c')), None, "соседней не касается");
    assert!(board.forget_turn(&k('d')), "снят");
    assert_eq!((turn_of(&board, &k('d')), look(&board)), (None, before));
    assert!(!board.forget_turn(&k('d')), "снимать уже нечего");
    assert!(!board.forget_turn("нет такой"));
}

#[test]
fn done_clears_the_hand_turn_and_other_columns_keep_it() {
    let (now, later) = (at("2026-12-28T10:00:00+03:00"), at("2026-12-29T10:00:00+03:00"));
    let mut board = lettered(["abc", "", "", ""]);
    let named = Some((false, now, Some(day("2027-01-12"))));
    for c in ['a', 'b', 'c'] {
        assert!(board.name_turn(&k(c), false, Some(day("2027-01-12")), now));
    }
    board.move_card(&k('a'), Status::InProgress, later);
    assert_eq!(turn_of(&board, &k('a')), named, "«В работе»");
    board.shift(&k('a'), 1, later);
    assert_eq!(turn_of(&board, &k('a')), named, "«Ждёт ответа»");
    board.move_card(&k('a'), Status::Inbox, later);
    assert_eq!(turn_of(&board, &k('a')), named, "назад во «Входящие»");
    board.move_card(&k('a'), Status::Done, later);
    assert!(board.place(&k('b'), Status::Done, 0, later, rules(), &Filter::default()), "мышью");
    let mut own = board.find(&k('c')).unwrap().clone();
    own.move_to(Status::Done, later);
    assert_eq!((turn_of(&board, &k('a')), turn_of(&board, &k('b')), own.hand_turn), (None, None, None), "«Готово»: ждать нечего");
    board.move_card(&k('a'), Status::Inbox, later);
    assert_eq!(turn_of(&board, &k('a')), None, "и вернули — ход не ожил");
}

/// ↑/↓ по данным колонкам: порядок в них свой, не доски.
#[test]
fn arrows_walk_the_given_columns() {
    let board = lettered(["abcd", "e", "", ""]);
    let column = |letters: &str| letters.chars().map(|c| board.find(&k(c)).unwrap()).collect::<Vec<_>>();
    let columns = [column(""), column("cae"), column("b"), column("")];
    let mut wrong = Vec::new();
    for (key, step, expected) in [
        (k('c'), Step::Down, Some('a')),
        (k('a'), Step::Down, Some('e')),
        (k('e'), Step::Down, None),
        (k('e'), Step::Up, Some('a')),
        (k('c'), Step::Up, None),
        (k('e'), Step::First, Some('c')),
        (k('c'), Step::First, None),
        (k('c'), Step::Last, Some('e')),
        (k('e'), Step::Last, None),
        (k('b'), Step::Down, None),
        // выбора нет, или карточки нет в этих колонках — первая из них
        (String::new(), Step::Up, Some('c')),
        (k('d'), Step::Down, Some('c')),
    ] {
        let got = neighbour_in(&columns, &key, step).map(|n| letter(&n));
        if got != expected {
            wrong.push(format!("{key:?} {step:?}: {got:?} вместо {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
    assert_eq!(neighbour_in(&[vec![], vec![], vec![], vec![]], "", Step::Down), None, "карточек нет");
}
