//! Форма поиска без окна (`TicketSearch.cs`): даты «с» и «по» → период (карточка 3.2-1).

mod common;

use chrono::{NaiveDate, NaiveDateTime, TimeZone};
use common::{Reply, route};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticketboard::intraservice::query::{DateSpan, TaskQuery, escape_data_string};
use ticketboard::intraservice::{Client, Found, Ref, SearchPage, Status, parse};
use ticketboard::rules::ClosedNames;
use ticketboard::search::*;

fn midnight(y: i32, m: u32, d: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(0, 0, 0).unwrap()
}

/// Ответ в виде строки таблицы: `OK <с> <по>` или `ERR <текст>`.
fn answer(inputs: &[String]) -> String {
    let show = |d: Option<NaiveDateTime>| d.map_or("-".to_string(), |d| d.format("%Y-%m-%dT%H:%M:%S").to_string());
    match parse_span(&inputs[0], &inputs[1], &inputs[2]) {
        Ok(s) => format!("OK {} {}", show(s.from), show(s.to)),
        Err(e) => format!("ERR {e}"),
    }
}

#[test]
fn dates_agree_with_csharp_on_every_table_row() {
    let wrong = common::parity_mismatches("search-dates", answer);
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_valid_period_runs_from_the_first_day_to_the_day_after_the_last() {
    let span = parse_span("01.02.2026", "28.2.2026", "Создана").unwrap();
    assert_eq!(span, DateSpan { from: Some(midnight(2026, 2, 1)), to: Some(midnight(2026, 3, 1)) });
}

#[test]
fn empty_fields_leave_the_period_open() {
    assert_eq!(parse_span("", "  ", "Создана"), Ok(DateSpan { from: None, to: None }));
    let only_to = parse_span("", "31.12.2100", "Создана").unwrap();
    assert_eq!((only_to.from, only_to.to), (None, Some(midnight(2101, 1, 1))));
}

#[test]
fn a_single_day_is_a_period_of_one_day() {
    let span = parse_span("05.03.2026", "2026-03-05", "Изменена").unwrap();
    assert_eq!((span.from, span.to), (Some(midnight(2026, 3, 5)), Some(midnight(2026, 3, 6))));
}

#[test]
fn an_unreadable_date_is_an_error_with_the_exact_text() {
    assert_eq!(
        parse_span("\u{A0}1.2.26 ", "", "Закрыта"),
        Err("Закрыта: дата «1.2.26» не понятна — нужно дд.мм.гггг, год 2000–2100".to_string())
    );
}

#[test]
fn the_from_field_is_judged_before_the_to_field() {
    let e = parse_span("abc", "xyz", "Создана").unwrap_err();
    assert!(e.contains("«abc»") && !e.contains("xyz"), "{e}");
}

#[test]
fn a_start_after_the_end_is_an_error() {
    assert_eq!(parse_span("01.03.2026", "01.02.2026", "Изменена"), Err("Изменена: начало периода позже его конца".to_string()));
}

/// Поле «по» тоже судят: начало хорошее, конец не читается — ошибка о конце. (Раньше ли это проверки порядка, по
/// ответу не увидеть: у нечитаемого конца нет даты, сравнивать нечего.)
#[test]
fn a_bad_to_date_is_an_error_after_a_good_from() {
    let e = parse_span("05.03.2026", "abc", "Создана").unwrap_err();
    assert!(e.contains("«abc»"), "{e}");
}

// --- карточка 3.2-2: условия → запрос (`TicketSearch.ResolveAsync`, блок «живое» его SelfCheck) ---

const NBSP: &str = "\u{A0}";

fn users_page(users: &[(i32, &str)], count: usize) -> String {
    let list: Vec<String> = users.iter().map(|(id, name)| format!(r#"{{"Id":{id},"Name":"{name}"}}"#)).collect();
    format!(r#"{{"Users":[{}],"Paginator":{{"Count":{count},"Page":1,"PageCount":1}}}}"#, list.join(","))
}

/// Сотрудники поддельного сервера (`FakeUsers`): по «максимов» один, по «иванов» два, по «много» одиннадцать, по «сам» — я,
/// по «оба» — два из двадцати пяти (Count больше предела), по другому — никого.
fn fake_users(path: &str) -> String {
    let search = path.split("search=").nth(1).and_then(|r| r.split('&').next()).unwrap_or("");
    let is = |word: &str| search == escape_data_string(word);
    if is("максимов") {
        users_page(&[(38472, "Максимов М. С.")], 1)
    } else if is("иванов") {
        users_page(&[(5, "Иванов А."), (6, "Иванов Б.")], 2)
    } else if is("много") {
        let many: Vec<(i32, String)> = (100..111).map(|i| (i, format!("Сотрудник {i}"))).collect();
        let refs: Vec<(i32, &str)> = many.iter().map(|(i, n)| (*i, n.as_str())).collect();
        users_page(&refs, 11)
    } else if is("сам") {
        users_page(&[(7, "Я Сам")], 1)
    } else if is("оба") {
        users_page(&[(8, "Оба А."), (9, "Оба Б.")], 25)
    } else if is("десять") {
        let ten: Vec<(i32, String)> = (200..210).map(|i| (i, format!("Сотрудник {i}"))).collect();
        let refs: Vec<(i32, &str)> = ten.iter().map(|(i, n)| (*i, n.as_str())).collect();
        users_page(&refs, 10)
    } else if is("двое") {
        users_page(&[(11, "Двое А."), (12, "Двое Б.")], 10)
    } else {
        users_page(&[], 0)
    }
}

const EMPTY_TASKS: &str = r#"{"Tasks":[],"Paginator":{"Count":0,"Page":1,"PageCount":1}}"#;

fn world() -> (Client, Arc<Mutex<Vec<String>>>) {
    let (url, seen) = route(|path| {
        if path.starts_with("/api/user?getcurrentuserinfo=true") {
            Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#)
        } else if path.starts_with("/api/user?") {
            Reply::json(&fake_users(path))
        } else {
            Reply::json(EMPTY_TASKS)
        }
    });
    (Client::new(&url, "u", "p", Duration::from_secs(10)), seen)
}

fn paths(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().iter().map(|h| h.split(' ').nth(1).unwrap_or("").to_string()).collect()
}

fn status(id: i32, name: &str, is_fixed: bool) -> Status {
    Status { id, name: name.into(), is_fixed, ..Default::default() }
}

/// Открыта 31; Выполнена 29 (признак сервера); Закрыта 30 (только по названию из настроек).
fn statuses() -> Vec<Status> {
    vec![status(31, "Открыта", false), status(29, "Выполнена", true), status(30, "Закрыта", false)]
}

fn closed_names() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string()])
}

fn run(f: &SearchFilter) -> (Result<Resolved, String>, Vec<String>) {
    let (client, seen) = world();
    let r = resolve(&client, f, &statuses(), &[], &closed_names());
    (r, paths(&seen))
}

fn ok(f: &SearchFilter) -> Resolved {
    run(f).0.unwrap_or_else(|e| panic!("ждали запрос, пришла ошибка: {e}"))
}

fn err(f: &SearchFilter) -> String {
    run(f).0.expect_err("ждали ошибку")
}

fn filter(edit: impl FnOnce(&mut SearchFilter)) -> SearchFilter {
    let mut f = SearchFilter::default();
    edit(&mut f);
    f
}

#[test]
fn the_default_filter_is_empty_but_for_archived_services() {
    let f = SearchFilter::default();
    assert_eq!((f.words.as_str(), f.mine, f.executor.as_str(), f.creator.as_str()), ("", false, "", ""));
    assert_eq!((f.observer_mine, f.observer.as_str(), f.status), (false, "", SearchStatus::Any));
    assert!([&f.created_from, &f.created_to, &f.changed_from, &f.changed_to, &f.closed_from, &f.closed_to].iter().all(|s| s.is_empty()));
    assert!(f.include_archived, "и архивные сервисы — по умолчанию, как у C#");
}

#[test]
fn the_usual_filter_is_my_closed_tickets() {
    let f = SearchFilter::usual();
    assert_eq!(f, SearchFilter { mine: true, status: SearchStatus::Closed, ..SearchFilter::default() });
    assert!(f.include_archived);
}

#[test]
fn a_quick_filter_is_just_trimmed_words() {
    assert_eq!(SearchFilter::quick("  принтер vpn \t"), SearchFilter { words: "принтер vpn".into(), ..SearchFilter::default() });
    assert!(!SearchFilter::quick("принтер").mine, "прочие условия — по умолчанию, без «Я» и статуса");
    assert_eq!(SearchFilter::quick("   "), SearchFilter::default());
}

#[test]
fn all_conditions_at_once_become_one_query() {
    let f = filter(|f| {
        f.words = " принтер ".into();
        f.mine = true;
        f.executor = "максимов".into();
        f.creator = "иванов".into();
        f.status = SearchStatus::Closed;
        f.created_from = "01.01.2026".into();
        f.changed_to = "31.12.2026".into();
    });
    let q = ok(&f).query;
    assert_eq!(q.executor_ids, vec![7, 38472], "я и Максимов; я не задваиваюсь");
    assert_eq!(q.creator_ids, vec![5, 6]);
    assert_eq!(q.status_ids, vec![29, 30], "закрытые — по признаку сервера и по названию из настроек");
    assert_eq!(q.search, "принтер");
    assert_eq!(q.created, DateSpan { from: Some(midnight(2026, 1, 1)), to: None });
    assert_eq!(q.changed, DateSpan { from: None, to: Some(midnight(2027, 1, 1)) });
    assert_eq!(q.closed, DateSpan::default());
    assert!(q.observer_ids.is_empty() && q.service_ids.is_empty() && q.type_ids.is_empty() && q.filter_id.is_none());
    assert!(q.include_archived);
}

#[test]
fn the_notes_say_who_was_found_by_name() {
    let f = filter(|f| {
        f.mine = true;
        f.executor = "максимов".into();
        f.creator = "иванов".into();
    });
    assert_eq!(ok(&f).notes, vec!["Исполнитель: Максимов М. С.", "Заявитель «иванов»: подошли 2 — Иванов А., Иванов Б."]);
}

#[test]
fn the_query_goes_to_the_server_as_the_window_sends_it() {
    let f = filter(|f| {
        f.words = " принтер ".into();
        f.mine = true;
        f.executor = "максимов".into();
        f.creator = "иванов".into();
        f.status = SearchStatus::Closed;
        f.created_from = "01.01.2026".into();
        f.changed_to = "31.12.2026".into();
    });
    let (client, seen) = world();
    let q = resolve(&client, &f, &statuses(), &[], &closed_names()).unwrap().query;
    client.find_tasks(&q, 1).unwrap();
    let url = paths(&seen).pop().unwrap();
    assert!(url.contains("ExecutorIds=7,38472&StatusIds=29,30&CreatorIds=5,6&search="), "{url}");
    assert!(url.contains("&CreatedMoreThan=2026-01-01%2000%3A00&ChangedLessThan=2027-01-01%2000%3A00&"), "{url}");
    assert!(url.contains("&archive=true&inactive=true&include=status,service&sort="), "{url}");
    assert!(!url.contains("count="), "count=all живой сервер не принимает: {url}");
    assert!(url.ends_with("&pagesize=50&page=1"), "{url}");
}

#[test]
fn the_archived_switch_goes_into_the_query() {
    let q = ok(&filter(|f| {
        f.words = "принтер".into();
        f.include_archived = false;
    }))
    .query;
    assert!(!q.include_archived);
}

#[test]
fn an_observer_is_me_and_or_a_part_of_a_name() {
    let r = ok(&filter(|f| {
        f.observer_mine = true;
        f.observer = "максимов".into();
    }));
    assert!(r.query.executor_ids.is_empty(), "исполнителя не задавали");
    assert_eq!(r.query.observer_ids, vec![7, 38472]);
    assert_eq!(r.notes, vec!["Наблюдатель: Максимов М. С."]);
    assert_eq!(ok(&filter(|f| f.observer_mine = true)).query.observer_ids, vec![7]);
}

#[test]
fn me_is_in_both_lists_when_both_i_are_set() {
    let q = ok(&filter(|f| {
        f.mine = true;
        f.observer_mine = true;
    }))
    .query;
    assert_eq!((q.executor_ids, q.observer_ids), (vec![7], vec![7]));
}

#[test]
fn a_person_found_by_name_who_is_me_is_not_counted_twice() {
    let q = ok(&filter(|f| {
        f.mine = true;
        f.executor = "сам".into();
        f.observer_mine = true;
        f.observer = "сам".into();
    }))
    .query;
    assert_eq!((q.executor_ids, q.observer_ids), (vec![7], vec![7]));
}

#[test]
fn names_are_trimmed_before_the_directory_and_in_the_texts() {
    let (r, asked) = run(&filter(|f| f.executor = "  максимов  ".into()));
    assert_eq!(r.unwrap().notes, vec!["Исполнитель: Максимов М. С."]);
    assert!(asked[0].contains(&format!("search={}&", escape_data_string("максимов"))), "{asked:?}");
    assert_eq!(
        err(&filter(|f| f.creator = "  никого ".into())),
        "Заявитель «никого»: такого сотрудника не нашёл — достаточно части фамилии, но верной"
    );
}

#[test]
fn a_blank_name_is_no_condition_and_no_request() {
    let (r, asked) = run(&filter(|f| {
        f.executor = "   ".into();
        f.creator = "\t".into();
        f.observer = " ".into();
        f.words = "принтер".into();
    }));
    let r = r.unwrap();
    assert!(r.query.executor_ids.is_empty() && r.query.creator_ids.is_empty() && r.query.observer_ids.is_empty());
    assert!(asked.is_empty(), "справочник не спрашивали: {asked:?}");
}

#[test]
fn nobody_by_that_name_is_an_error_with_a_hint() {
    assert_eq!(
        err(&filter(|f| f.creator = "никого".into())),
        "Заявитель «никого»: такого сотрудника не нашёл — достаточно части фамилии, но верной"
    );
    assert_eq!(
        err(&filter(|f| f.executor = "никого".into())),
        "Исполнитель «никого»: такого сотрудника не нашёл — достаточно части фамилии, но верной"
    );
    assert_eq!(
        err(&filter(|f| f.observer = "никого".into())),
        "Наблюдатель «никого»: такого сотрудника не нашёл — достаточно части фамилии, но верной"
    );
}

#[test]
fn more_than_ten_by_that_name_is_an_error() {
    assert_eq!(err(&filter(|f| f.executor = "много".into())), "Исполнитель «много»: подходит больше 10 сотрудников — уточните");
}

#[test]
fn exactly_ten_by_that_name_is_still_a_search() {
    // предел — «больше 10»: десять подошедших (и строк, и по счёту сервера) — ещё поиск по всем десяти (мутанты 3.2-2)
    let ten = ok(&filter(|f| f.executor = "десять".into()));
    assert_eq!(ten.query.executor_ids, (200..210).collect::<Vec<_>>());
    let counted = ok(&filter(|f| f.creator = "двое".into()));
    assert_eq!(counted.query.creator_ids, vec![11, 12], "сервер насчитал ровно 10 — ещё не «слишком много»");
}

#[test]
fn a_total_above_ten_is_too_many_even_if_few_rows_came() {
    // сервер отдал две строки, а подходит двадцать пять
    assert_eq!(err(&filter(|f| f.creator = "оба".into())), "Заявитель «оба»: подходит больше 10 сотрудников — уточните");
}

#[test]
fn a_server_failure_while_looking_for_a_person_is_an_error_with_its_text() {
    // 401, 403 и 500 — отказ справочника, тогда ищем по заявкам (раунд 0.26); другой сбой — ошибка с его текстом, как раньше
    let (url, seen) =
        route(|path| if path.starts_with("/api/user?") { Reply::new(404, "text/plain", "") } else { Reply::json(EMPTY_TASKS) });
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    let e = resolve(&client, &filter(|f| f.executor = "максимов".into()), &statuses(), &[], &closed_names()).unwrap_err();
    assert_eq!(e, "Исполнитель «максимов»: не удалось найти сотрудника\nпо этому адресу нет API (HTTP 404)");
    assert_eq!(paths(&seen).len(), 1);
}

#[test]
fn me_is_asked_from_the_server_and_a_failure_stops_before_any_name() {
    let (url, seen) = route(|path| {
        if path.starts_with("/api/user?getcurrentuserinfo") { Reply::new(500, "text/plain", "") } else { Reply::json(&fake_users(path)) }
    });
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    let f = filter(|f| {
        f.mine = true;
        f.executor = "максимов".into();
    });
    let e = resolve(&client, &f, &statuses(), &[], &closed_names()).unwrap_err();
    assert_eq!(e, "ошибка сервера (HTTP 500)");
    assert_eq!(paths(&seen).len(), 1, "справочник сотрудников не спрашивали: {:?}", paths(&seen));
}

#[test]
fn the_people_are_looked_up_executor_then_creator_then_observer() {
    let e = err(&filter(|f| {
        f.executor = "никого".into();
        f.creator = "никого".into();
        f.observer = "никого".into();
    }));
    assert!(e.starts_with("Исполнитель «никого»"), "{e}");
    let e = err(&filter(|f| {
        f.creator = "никого".into();
        f.observer = "никого".into();
    }));
    assert!(e.starts_with("Заявитель «никого»"), "{e}");
    // исполнитель найден, заявитель — нет: ошибка о заявителе, не о наблюдателе
    let e = err(&filter(|f| {
        f.executor = "максимов".into();
        f.creator = "никого".into();
        f.observer = "никого".into();
    }));
    assert!(e.starts_with("Заявитель «никого»"), "{e}");
}

#[test]
fn me_and_an_observer_note_both_i_are_set() {
    let both = ok(&filter(|f| {
        f.mine = true;
        f.observer_mine = true;
    }))
    .notes;
    assert_eq!(
        both,
        vec!["«Я» и у исполнителя, и у наблюдателя — это заявки, где вы и то и другое; все, где вы наблюдатель, — без «Я» у исполнителя"]
    );
}

#[test]
fn me_as_executor_with_a_named_observer_is_noted() {
    let notes = ok(&filter(|f| {
        f.mine = true;
        f.observer = " максимов ".into();
    }))
    .notes;
    assert_eq!(
        notes,
        vec![
            "Наблюдатель: Максимов М. С.",
            "«Я» у исполнителя и наблюдатель «максимов» — это только ваши заявки с этим наблюдателем; все заявки этого наблюдателя — без «Я» у исполнителя"
        ]
    );
}

#[test]
fn with_all_three_set_only_the_first_warning_is_given() {
    let notes = ok(&filter(|f| {
        f.mine = true;
        f.observer_mine = true;
        f.observer = "максимов".into();
    }))
    .notes;
    assert_eq!(notes.iter().filter(|n| n.starts_with("«Я»")).count(), 1, "{notes:?}");
    assert!(notes[1].starts_with("«Я» и у исполнителя, и у наблюдателя"), "{notes:?}");
}

#[test]
fn single_i_and_a_named_observer_without_i_give_no_warning() {
    assert!(ok(&filter(|f| f.observer_mine = true)).notes.is_empty());
    assert!(ok(&filter(|f| f.mine = true)).notes.is_empty());
    assert_eq!(ok(&filter(|f| f.observer = "максимов".into())).notes, vec!["Наблюдатель: Максимов М. С."]);
}

#[test]
fn no_conditions_is_all_tickets_and_says_so_without_a_request() {
    let (r, asked) = run(&SearchFilter::default());
    let r = r.unwrap();
    assert!(r.query.is_unrestricted());
    assert_eq!(r.notes, vec!["Условий нет: ищу среди всех заявок, которые видит ваша учётная запись"]);
    assert!(asked.is_empty(), "«я» и сотрудников не искали: {asked:?}");
}

#[test]
fn any_condition_removes_the_no_conditions_note() {
    assert!(ok(&filter(|f| f.words = "принтер".into())).notes.is_empty());
    assert!(ok(&filter(|f| f.status = SearchStatus::Closed)).notes.is_empty());
    assert!(ok(&filter(|f| f.closed_to = "01.02.2026".into())).notes.is_empty());
}

#[test]
fn the_archived_switch_alone_is_not_a_condition() {
    let r = ok(&filter(|f| f.include_archived = false));
    assert_eq!(r.notes.len(), 1);
}

#[test]
fn words_shorter_than_three_are_an_error() {
    assert_eq!(err(&filter(|f| f.words = "аб".into())), "Слова — минимум 3 символа");
    assert_eq!(err(&filter(|f| f.words = " аб ".into())), "Слова — минимум 3 символа");
    assert_eq!(err(&filter(|f| f.words = "а".into())), "Слова — минимум 3 символа");
}

#[test]
fn three_characters_are_enough_and_blank_words_are_no_words() {
    assert_eq!(ok(&filter(|f| f.words = "абв".into())).query.search, "абв");
    assert_eq!(ok(&filter(|f| f.words = "  абв  ".into())).query.search, "абв");
    assert_eq!(ok(&filter(|f| f.words = "   ".into())).query.search, "");
}

#[test]
fn the_length_of_words_is_counted_as_dotnet_counts_it() {
    // `string.Length` — единицы UTF-16: смайлик — две, с буквой — три, этого хватает (ревью «проверки» 3.2)
    assert_eq!(ok(&filter(|f| f.words = "\u{1F600}a".into())).query.search, "\u{1F600}a");
    assert!(err(&filter(|f| f.words = "\u{1F600}".into())).contains("минимум 3"));
}

#[test]
fn a_quoted_number_is_searched_as_the_number_itself() {
    // 1.2.0: «"702185"» — «искать это число словами», а не заявку; кавычки на сервер не уходят
    for words in ["\"702185\"", "«702185»", "  \"702185\"  "] {
        assert_eq!(ok(&filter(|f| f.words = words.into())).query.search, "702185", "слова «{words}»");
    }
    assert_eq!(ok(&filter(|f| f.words = "\"принтер\"".into())).query.search, "\"принтер\"", "прочее в кавычках — как набрано");
}

#[test]
fn the_length_of_a_quoted_number_is_judged_without_its_quotes() {
    assert_eq!(err(&filter(|f| f.words = "\"12\"".into())), "Слова — минимум 3 символа");
}

#[test]
fn each_period_is_judged_with_its_own_label() {
    assert_eq!(err(&filter(|f| f.created_from = "вчера".into())), "Создана: дата «вчера» не понятна — нужно дд.мм.гггг, год 2000–2100");
    assert_eq!(err(&filter(|f| f.changed_from = "вчера".into())), "Изменена: дата «вчера» не понятна — нужно дд.мм.гггг, год 2000–2100");
    assert_eq!(err(&filter(|f| f.closed_to = "завтра".into())), "Закрыта: дата «завтра» не понятна — нужно дд.мм.гггг, год 2000–2100");
    assert_eq!(
        err(&filter(|f| {
            f.changed_from = "01.03.2026".into();
            f.changed_to = "01.02.2026".into();
        })),
        "Изменена: начало периода позже его конца"
    );
}

#[test]
fn the_periods_come_in_the_order_created_changed_closed() {
    let bad = |f: &mut SearchFilter| {
        f.created_from = "а".into();
        f.changed_from = "б".into();
        f.closed_from = "в".into();
    };
    assert!(err(&filter(bad)).starts_with("Создана:"));
    assert!(
        err(&filter(|f| {
            f.changed_from = "б".into();
            f.closed_from = "в".into();
        }))
        .starts_with("Изменена:")
    );
    assert!(err(&filter(|f| f.closed_from = "в".into())).starts_with("Закрыта:"));
}

#[test]
fn the_closed_period_goes_into_the_query() {
    let q = ok(&filter(|f| {
        f.closed_from = "01.02.2026".into();
        f.closed_to = "28.02.2026".into();
    }))
    .query;
    assert_eq!(q.closed, DateSpan { from: Some(midnight(2026, 2, 1)), to: Some(midnight(2026, 3, 1)) });
}

#[test]
fn words_are_judged_before_dates() {
    let e = err(&filter(|f| {
        f.words = "аб".into();
        f.created_from = "вчера".into();
    }));
    assert_eq!(e, "Слова — минимум 3 символа");
}

#[test]
fn dates_are_judged_before_the_status_list() {
    let (client, seen) = world();
    let f = filter(|f| {
        f.created_from = "вчера".into();
        f.status = SearchStatus::Open;
    });
    let e = resolve(&client, &f, &[], &[], &closed_names()).unwrap_err();
    assert!(e.starts_with("Создана:"), "{e}");
    assert!(paths(&seen).is_empty());
}

#[test]
fn the_status_list_is_judged_before_me_and_the_names() {
    let (client, seen) = world();
    let f = filter(|f| {
        f.status = SearchStatus::Open;
        f.mine = true;
        f.executor = "никого".into();
    });
    let e = resolve(&client, &f, &[], &[], &closed_names()).unwrap_err();
    assert_eq!(e, "Список статусов не загрузился — «закрытые» и «открытые» определить нечем; выберите статус «Любой»");
    assert!(paths(&seen).is_empty(), "до ошибки сервер не спрашивали: {:?}", paths(&seen));
}

#[test]
fn early_errors_make_no_request_at_all() {
    let short_words = filter(|f| {
        f.words = "аб".into();
        f.mine = true;
    });
    let bad_date = filter(|f| {
        f.closed_to = "вчера".into();
        f.mine = true;
        f.executor = "максимов".into();
    });
    for (bad, expected) in
        [(short_words, "Слова — минимум 3 символа"), (bad_date, "Закрыта: дата «вчера» не понятна — нужно дд.мм.гггг, год 2000–2100")]
    {
        let (r, asked) = run(&bad);
        assert_eq!(r.unwrap_err(), expected);
        assert!(asked.is_empty(), "{asked:?}");
    }
}

#[test]
fn closed_and_open_statuses_are_told_by_the_server_flags_and_the_settings_names() {
    assert_eq!(ok(&filter(|f| f.status = SearchStatus::Closed)).query.status_ids, vec![29, 30]);
    assert_eq!(ok(&filter(|f| f.status = SearchStatus::Open)).query.status_ids, vec![31]);
    assert!(ok(&filter(|f| f.status = SearchStatus::Any)).query.status_ids.is_empty());
}

#[test]
fn any_status_needs_no_status_list() {
    let (client, _) = world();
    let f = filter(|f| f.words = "принтер".into());
    assert!(resolve(&client, &f, &[], &[], &closed_names()).is_ok());
}

#[test]
fn an_empty_status_list_is_an_error_for_open_and_closed() {
    let (client, _) = world();
    for s in [SearchStatus::Open, SearchStatus::Closed] {
        let e = resolve(&client, &filter(|f| f.status = s), &[], &[], &closed_names()).unwrap_err();
        assert_eq!(e, "Список статусов не загрузился — «закрытые» и «открытые» определить нечем; выберите статус «Любой»");
    }
}

#[test]
fn no_closed_status_at_all_is_an_error_for_closed() {
    let (client, _) = world();
    let only_open = [status(31, "Открыта", false), status(32, "В работе", false)];
    let e = resolve(&client, &filter(|f| f.status = SearchStatus::Closed), &only_open, &[], &ClosedNames::default()).unwrap_err();
    assert_eq!(e, "Сервер не назвал ни одного закрытого статуса");
}

#[test]
fn all_statuses_closed_is_an_error_for_open() {
    let (client, _) = world();
    let all_closed = [status(29, "Выполнена", true), status(30, "Закрыта", false)];
    let e = resolve(&client, &filter(|f| f.status = SearchStatus::Open), &all_closed, &[], &closed_names()).unwrap_err();
    assert_eq!(e, "Все статусы считаются закрытыми — проверьте ClosedStatusNames в settings.json");
}

// --- карточка 3.2-2: сотрудники и страницы списка по адресу ---

fn user_names(users: &[Ref]) -> Vec<(i32, &str)> {
    users.iter().map(|u| (u.id, u.name.as_str())).collect()
}

#[test]
fn find_users_asks_one_page_of_max_plus_one() {
    let (client, seen) = world();
    let (users, total) = client.find_users("  ив а ", 10).unwrap();
    assert_eq!(paths(&seen), vec!["/api/user?fields=Id,Name&search=%D0%B8%D0%B2%20%D0%B0&pagesize=11&page=1"]);
    assert_eq!((users.len(), total), (0, 0));
    client.find_users("ив", 3).unwrap();
    assert_eq!(paths(&seen)[1], "/api/user?fields=Id,Name&search=%D0%B8%D0%B2&pagesize=4&page=1");
}

#[test]
fn find_users_returns_the_rows_and_the_servers_total_and_reads_no_second_page() {
    // сервер обещает ещё страницы (PageCount 3), а всего подошло 25
    let (url, seen) = route(|_| {
        Reply::json(r#"{"Users":[{"Id":8,"Name":"Оба А."},{"Id":9,"Name":"Оба Б."}],"Paginator":{"Count":25,"Page":1,"PageCount":3}}"#)
    });
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    let (users, total) = client.find_users("оба", 10).unwrap();
    assert_eq!(user_names(&users), vec![(8, "Оба А."), (9, "Оба Б.")]);
    assert_eq!(total, 25);
    assert_eq!(paths(&seen).len(), 1, "вторую страницу не читаем");
}

#[test]
fn find_users_without_a_paginator_counts_what_came() {
    let (url, _) = route(|_| Reply::json(r#"{"Users":[{"Id":8,"Name":"Оба А."}]}"#));
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    let (users, total) = client.find_users("оба", 10).unwrap();
    assert_eq!((users.len(), total), (1, 1));
}

#[test]
fn find_users_turns_a_server_failure_into_an_error() {
    let (url, _) = route(|_| Reply::new(404, "text/plain", ""));
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    assert_eq!(client.find_users("оба", 10).unwrap_err(), "по этому адресу нет API (HTTP 404)");
    let (url, _) = route(|_| Reply::json("это не json"));
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    assert!(client.find_users("оба", 10).unwrap_err().starts_with("непонятный ответ сервера:"));
}

#[test]
fn find_tasks_asks_a_detailed_counted_page_of_fifty() {
    let (client, seen) = world();
    client.find_tasks(&TaskQuery::default(), 2).unwrap();
    assert_eq!(paths(&seen), vec!["/api/task?include=status,service&sort=Changed%20desc&pagesize=50&page=2"]);
}

#[test]
fn find_tasks_reads_the_page_and_its_total() {
    let (url, _) = route(|_| Reply::json(r#"{"Tasks":[{"Id":5,"Name":"Принтер"}],"Paginator":{"Count":1234,"Page":1,"PageCount":25}}"#));
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    let page = client.find_tasks(&TaskQuery::default(), 1).unwrap();
    assert_eq!((page.found.len(), page.found[0].id, page.total), (1, 5, 1234));
}

#[test]
fn find_tasks_has_its_own_not_found_text() {
    let (url, _) = route(|_| Reply::new(404, "text/plain", ""));
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    assert_eq!(client.find_tasks(&TaskQuery::default(), 1).unwrap_err(), "ничего не найдено (HTTP 404)");
}

#[test]
fn find_tasks_reports_an_unreadable_answer() {
    let (url, _) = route(|_| Reply::json("{\"что-то\":1}"));
    let client = Client::new(&url, "u", "p", Duration::from_secs(10));
    assert!(client.find_tasks(&TaskQuery::default(), 1).unwrap_err().starts_with("непонятный ответ сервера:"));
}

// --- карточка 3.2-2: подписи строки (таблица сверки) ---

#[test]
fn row_labels_agree_with_csharp_on_every_table_row() {
    let wrong = common::parity_mismatches("search-rows", |inputs| match parse::search(&inputs[0]) {
        Some(page) => page.found.iter().map(|f| format!("{} | {}", service_of(f), details_of(f))).collect::<Vec<_>>().join(" ‖ "),
        None => "НЕ РАЗОБРАН".to_string(),
    });
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

// --- карточка 3.2-2: число с тысячами ---

#[test]
fn thousands_are_grouped_with_a_no_break_space() {
    assert_eq!(thousands(0), "0");
    assert_eq!(thousands(999), "999");
    assert_eq!(thousands(1000), format!("1{NBSP}000"));
    assert_eq!(thousands(12345), format!("12{NBSP}345"));
    assert_eq!(thousands(1234567), format!("1{NBSP}234{NBSP}567"));
    assert_eq!(thousands(-1500), format!("-1{NBSP}500"));
}

// --- карточка 3.2-2: список найденного (`SearchViewModel.LoadPageAsync`) ---

fn row(id: i32) -> Found {
    Found { id, name: format!("Заявка {id}"), status: "Закрыта".into(), ..Default::default() }
}

fn page(ids: std::ops::Range<i32>, total: i32) -> SearchPage {
    SearchPage { found: ids.map(row).collect(), total, has_next: None }
}

fn ids(r: &Results) -> Vec<i32> {
    r.rows.iter().map(|f| f.id).collect()
}

fn plain() -> TaskQuery {
    TaskQuery::default()
}

#[test]
fn a_page_seam_repeat_is_shown_once() {
    let mut r = Results::default();
    r.add_page(page(1..4, 10), &plain());
    // список сдвинулся: третья пришла и второй страницей, под другим названием
    r.add_page(SearchPage { found: vec![Found { name: "другое".into(), ..row(3) }, row(4)], total: 10, has_next: None }, &plain());
    assert_eq!(ids(&r), vec![1, 2, 3, 4]);
    assert_eq!(r.rows[2].name, "Заявка 3", "остаётся первая");
    assert_eq!(r.pages, 2);
}

#[test]
fn the_total_is_never_below_what_is_shown() {
    let mut r = Results::default();
    r.add_page(page(1..4, 2), &plain());
    assert_eq!((r.total, r.rows.len()), (3, 3));
    let mut r = Results::default();
    r.add_page(page(1..4, 3), &plain());
    assert_eq!(r.total, 3);
    r.add_page(page(4..6, 5), &plain());
    assert_eq!(r.total, 5);
}

#[test]
fn the_total_follows_the_latest_page() {
    // как у C#: Total = max(ответ страницы, показано) — предыдущий итог не помнится
    let mut r = Results::default();
    r.add_page(page(1..51, 200), &plain());
    r.add_page(page(51..101, 120), &plain());
    assert_eq!(r.total, 120);
}

#[test]
fn more_is_offered_while_a_non_empty_page_leaves_some_unshown() {
    let mut r = Results::default();
    r.add_page(page(1..51, 120), &plain());
    assert!(r.has_more);
    r.add_page(page(51..101, 120), &plain());
    assert!(r.has_more);
    r.add_page(page(101..121, 120), &plain());
    assert!(!r.has_more, "показаны все");
}

#[test]
fn an_empty_page_ends_the_list() {
    let mut r = Results::default();
    r.add_page(page(1..51, 500), &plain());
    r.add_page(page(51..51, 500), &plain());
    assert!(!r.has_more);
    assert_eq!(r.rows.len(), 50);
}

#[test]
fn more_stops_at_a_thousand_shown() {
    let mut r = Results::default();
    r.add_page(page(1..1000, 5000), &plain());
    assert!(r.has_more, "999 показано — ещё можно");
    let mut r = Results::default();
    r.add_page(page(1..1001, 5000), &plain());
    assert!(!r.has_more, "1000 показано — хватит");
    assert_eq!(r.rows.len(), 1000);
}

#[test]
fn a_page_of_only_repeats_adds_nothing_but_still_counts_as_loaded() {
    let mut r = Results::default();
    r.add_page(page(1..4, 10), &plain());
    r.add_page(page(1..4, 10), &plain());
    assert_eq!((r.rows.len(), r.pages), (3, 2));
    assert!(r.has_more, "страница не пуста, показано меньше итога");
}

#[test]
fn nothing_found_says_so() {
    let mut r = Results::default();
    assert_eq!(r.message(), "Ничего не найдено");
    r.add_page(page(0..0, 0), &plain());
    assert_eq!((r.message().as_str(), r.has_more, r.pages), ("Ничего не найдено", false, 1));
}

#[test]
fn everything_found_is_just_the_count() {
    let mut r = Results::default();
    r.add_page(page(1..4, 3), &plain());
    assert_eq!(r.message(), "Найдено: 3");
    let mut r = Results::default();
    r.add_page(page(1..121, 120), &plain());
    assert_eq!(r.message(), "Найдено: 120");
}

#[test]
fn a_part_found_says_how_many_are_shown() {
    let mut r = Results::default();
    r.add_page(page(1..51, 120), &plain());
    assert_eq!(r.message(), "Найдено: 120 · показано 50");
}

#[test]
fn the_server_ceiling_is_shown_with_a_plus() {
    let mut r = Results::default();
    r.add_page(page(1..51, 1000), &plain());
    assert_eq!(r.message(), format!("Найдено: 1{NBSP}000+ · показано 50"));
}

#[test]
fn at_a_thousand_shown_the_message_asks_to_narrow_the_conditions() {
    let mut r = Results::default();
    r.add_page(page(1..1001, 5000), &plain());
    assert_eq!(r.message(), format!("Найдено: 5{NBSP}000 · показано 1{NBSP}000 — уточните условия"));
    let mut r = Results::default();
    r.add_page(page(1..1001, 1000), &plain());
    assert_eq!(r.message(), format!("Найдено: 1{NBSP}000+ · показано 1{NBSP}000 — уточните условия"));
    let mut r = Results::default();
    r.add_page(page(1..1000, 5000), &plain());
    assert_eq!(r.message(), format!("Найдено: 5{NBSP}000 · показано 999"), "на 999 просьбы ещё нет");
}

// предупреждение «сервер условие не применил»

fn dated_row(id: i32, changed_day: u32) -> Found {
    let at = chrono::FixedOffset::east_opt(3 * 3600).unwrap().with_ymd_and_hms(2026, 6, changed_day, 12, 0, 0).unwrap();
    Found { changed: Some(at), ..row(id) }
}

/// Изменена с 10 по 20 июня 2026: 15-е — внутри, 25-е — вне (больше чем на сутки за краем).
fn june_query() -> TaskQuery {
    TaskQuery { changed: DateSpan { from: Some(midnight(2026, 6, 10)), to: Some(midnight(2026, 6, 21)) }, ..TaskQuery::default() }
}

fn watching_query() -> TaskQuery {
    TaskQuery { observer_ids: vec![7], ..TaskQuery::default() }
}

#[test]
fn no_warning_while_every_row_fits_the_conditions() {
    let mut r = Results::default();
    r.add_page(SearchPage { found: vec![dated_row(1, 15), dated_row(2, 16)], total: 2, has_next: None }, &june_query());
    assert_eq!(r.warning, "");
}

#[test]
fn rows_outside_the_period_raise_a_warning_with_the_counts() {
    let mut r = Results::default();
    r.add_page(SearchPage { found: vec![dated_row(1, 25), dated_row(2, 15)], total: 2, has_next: None }, &june_query());
    assert_eq!(
        r.warning,
        "Сервер вернул заявки вне выбранного периода (1 из 2 загруженных): условие по дате он, похоже, не применил — в списке лишнее"
    );
}

#[test]
fn the_warning_words_name_the_observer_condition() {
    let mut r = Results::default();
    let wrong = Found { observer_ids: Some(vec![3]), ..row(1) };
    r.add_page(SearchPage { found: vec![wrong], total: 1, has_next: None }, &watching_query());
    assert_eq!(
        r.warning,
        "Сервер вернул заявки без выбранного наблюдателя (1 из 1 загруженных): условие по наблюдателю он, похоже, не применил — в списке лишнее"
    );
}

#[test]
fn the_warning_counts_over_all_loaded_pages() {
    let mut r = Results::default();
    r.add_page(SearchPage { found: vec![dated_row(1, 25), dated_row(2, 15)], total: 6, has_next: None }, &june_query());
    r.add_page(SearchPage { found: vec![dated_row(2, 15), dated_row(3, 16), dated_row(4, 17)], total: 6, has_next: None }, &june_query());
    assert_eq!(
        r.warning,
        "Сервер вернул заявки вне выбранного периода (1 из 5 загруженных): условие по дате он, похоже, не применил — в списке лишнее"
    );
}

#[test]
fn an_outside_row_repeated_on_the_next_page_is_counted_again() {
    // как у C#: считаются все пришедшие строки, а не показанные
    let mut r = Results::default();
    r.add_page(SearchPage { found: vec![dated_row(1, 25)], total: 2, has_next: None }, &june_query());
    r.add_page(SearchPage { found: vec![dated_row(1, 25)], total: 2, has_next: None }, &june_query());
    assert_eq!(r.rows.len(), 1);
    assert_eq!(
        r.warning,
        "Сервер вернул заявки вне выбранного периода (2 из 2 загруженных): условие по дате он, похоже, не применил — в списке лишнее"
    );
}

// --- карточка 3.3-1: сервис, тип, сохранённый фильтр, один статус (`TicketSearch.ResolveAsync`) ---

fn rf(id: i32, name: &str, path: Option<&str>, is_archive: bool) -> Ref {
    Ref { id, name: name.into(), path: path.map(str::to_string), is_archive, is_default: false }
}

/// Справочник сервисов SelfCheck C#: 840 → 844 → 850 вложены друг в друга; 84 — сосед с общей цифрой; 9 — архивный.
fn tree() -> Vec<Ref> {
    vec![
        rf(840, "ТСД", Some("840|"), false),
        rf(844, "Приложение на ТСД", Some("840|844|"), false),
        rf(850, "Mobile Mark", Some("840|844|850|"), false),
        rf(84, "Другой", Some("84|"), false),
        rf(9, "Почта", Some("9|"), true),
    ]
}

fn run_with(f: &SearchFilter, services: &[Ref]) -> (Result<Resolved, String>, Vec<String>) {
    let (client, seen) = world();
    let r = resolve(&client, f, &statuses(), services, &closed_names());
    (r, paths(&seen))
}

fn query_with(services: &[Ref], edit: impl FnOnce(&mut SearchFilter)) -> TaskQuery {
    run_with(&filter(edit), services).0.unwrap_or_else(|e| panic!("ждали запрос, пришла ошибка: {e}")).query
}

#[test]
fn the_new_conditions_are_off_in_the_default_filter_and_children_are_on() {
    let f = SearchFilter::default();
    assert_eq!((f.status_id, f.service_id, f.type_id, f.saved_filter_id), (0, 0, 0, 0));
    assert!(f.with_children, "сервис вместе с вложенными — по умолчанию, как у C#");
    assert!(SearchFilter::usual().with_children && SearchFilter::quick("принтер").with_children);
}

/// Порт блока «всё сразу» из `TicketSearch.SelfCheck`: те же условия, справочники и ответы.
#[test]
fn all_conditions_at_once_with_service_type_and_saved_filter() {
    let f = filter(|f| {
        f.words = " принтер ".into();
        f.mine = true;
        f.executor = "максимов".into();
        f.creator = "иванов".into();
        f.status = SearchStatus::Closed;
        f.service_id = 840;
        f.type_id = 1009;
        f.created_from = "01.01.2026".into();
        f.changed_to = "31.12.2026".into();
        f.saved_filter_id = 45;
    });
    let (client, seen) = world();
    let r = resolve(&client, &f, &statuses(), &tree(), &closed_names()).unwrap();
    let q = &r.query;
    assert_eq!(q.executor_ids, vec![7, 38472]);
    assert_eq!(q.creator_ids, vec![5, 6]);
    assert_eq!(q.status_ids, vec![29, 30]);
    assert_eq!(q.service_ids, vec![840, 844, 850]);
    assert_eq!(q.type_ids, vec![1009]);
    assert_eq!((q.search.as_str(), q.filter_id), ("принтер", Some(45)));
    assert_eq!(q.created.from, Some(midnight(2026, 1, 1)));
    assert_eq!(q.changed.to, Some(midnight(2027, 1, 1)));
    assert_eq!(r.notes, vec!["Исполнитель: Максимов М. С.", "Заявитель «иванов»: подошли 2 — Иванов А., Иванов Б."]);
    client.find_tasks(q, 1).unwrap();
    let url = paths(&seen).pop().unwrap();
    assert!(url.contains("ExecutorIds=7,38472&StatusIds=29,30&CreatorIds=5,6&ServiceIds=840,844,850&TypeIds=1009&search="), "{url}");
    assert!(url.contains("&CreatedMoreThan=2026-01-01%2000%3A00&ChangedLessThan=2027-01-01%2000%3A00&filterid=45&"), "{url}");
    assert!(url.contains("&include=status,service&sort=") && !url.contains("count="), "{url}");
}

#[test]
fn one_status_goes_into_the_query_as_it_is() {
    let q = query_with(&tree(), |f| {
        f.status = SearchStatus::One;
        f.status_id = 30;
    });
    assert_eq!(q.status_ids, vec![30], "ровно тот, что выбран, — «Закрыта» тут закрыта лишь по названию");
}

#[test]
fn one_status_needs_no_status_list_and_no_request() {
    // номер не проверяется по списку, а список не нужен вовсе (в отличие от «открытых» и «закрытых»)
    let f = filter(|f| {
        f.status = SearchStatus::One;
        f.status_id = 999;
    });
    let (client, seen) = world();
    let r = resolve(&client, &f, &[], &[], &closed_names());
    assert_eq!(r.map(|r| r.query.status_ids), Ok(vec![999]));
    assert!(paths(&seen).is_empty());
}

#[test]
fn one_status_without_a_chosen_one_is_an_error() {
    for id in [0, -1] {
        let (r, asked) = run(&filter(|f| {
            f.status = SearchStatus::One;
            f.status_id = id;
        }));
        assert_eq!(r.err().as_deref(), Some("Выберите статус"), "номер {id}");
        assert!(asked.is_empty());
    }
}

#[test]
fn the_choose_a_status_error_comes_after_the_dates_and_before_me_and_the_names() {
    let e = err(&filter(|f| {
        f.status = SearchStatus::One;
        f.created_from = "вчера".into();
    }));
    assert!(e.starts_with("Создана:"), "{e}");
    let (r, asked) = run(&filter(|f| {
        f.status = SearchStatus::One;
        f.mine = true;
        f.executor = "никого".into();
    }));
    assert_eq!(r.err().as_deref(), Some("Выберите статус"));
    assert!(asked.is_empty(), "до ошибки сервер не спрашивали: {asked:?}");
}

#[test]
fn the_status_number_matters_only_for_one_status() {
    let any = query_with(&[], |f| f.status_id = 31);
    assert!(any.status_ids.is_empty(), "«любой» с номером — всё равно любой");
    let closed = query_with(&[], |f| {
        f.status = SearchStatus::Closed;
        f.status_id = 31;
    });
    assert_eq!(closed.status_ids, vec![29, 30]);
}

#[test]
fn a_service_comes_with_its_nested_ones_by_default() {
    assert_eq!(query_with(&tree(), |f| f.service_id = 840).service_ids, vec![840, 844, 850]);
    assert_eq!(query_with(&tree(), |f| f.service_id = 844).service_ids, vec![844, 850]);
}

#[test]
fn a_service_without_children_is_just_itself() {
    let q = query_with(&tree(), |f| {
        f.service_id = 840;
        f.with_children = false;
    });
    assert_eq!(q.service_ids, vec![840]);
}

#[test]
fn a_service_missing_from_the_list_or_with_no_list_is_still_asked_for() {
    assert_eq!(query_with(&tree(), |f| f.service_id = 900).service_ids, vec![900]);
    assert_eq!(query_with(&[], |f| f.service_id = 840).service_ids, vec![840], "список не загрузился — номер серверу понятен и так");
}

#[test]
fn no_service_chosen_means_no_condition_whatever_the_list_holds() {
    for id in [0, -5] {
        let q = query_with(&tree(), |f| f.service_id = id);
        assert!(q.service_ids.is_empty(), "номер {id}");
    }
}

#[test]
fn a_service_a_type_or_a_saved_filter_alone_is_a_condition_and_asks_the_server_nothing() {
    for edit in [
        (|f: &mut SearchFilter| f.service_id = 840) as fn(&mut SearchFilter),
        |f| f.type_id = 1009,
        |f| f.saved_filter_id = 45,
        |f| {
            f.status = SearchStatus::One;
            f.status_id = 31
        },
    ] {
        let (r, asked) = run_with(&filter(edit), &tree());
        let r = r.unwrap();
        assert!(r.notes.is_empty(), "«Условий нет» не говорят: {:?}", r.notes);
        assert!(asked.is_empty(), "{asked:?}");
    }
}

#[test]
fn a_type_and_a_saved_filter_go_into_the_query_only_when_chosen() {
    let q = query_with(&[], |f| {
        f.type_id = 1009;
        f.saved_filter_id = 45;
    });
    assert_eq!((q.type_ids, q.filter_id), (vec![1009], Some(45)));
    for id in [0, -3] {
        let q = query_with(&[], |f| {
            f.type_id = id;
            f.saved_filter_id = id;
        });
        assert!(q.type_ids.is_empty() && q.filter_id.is_none(), "номер {id}");
    }
}

// --- карточка 3.3-1: функции списков выбора (таблицы сверки и подписи) ---

fn parsed_services(json: &str) -> Option<Vec<Ref>> {
    parse::refs(json, "Services", "ServiceList").map(|r| r.items)
}

#[test]
fn nested_services_agree_with_csharp_on_every_table_row() {
    let wrong = common::parity_mismatches("search-service-children", |inputs| match parsed_services(&inputs[0]) {
        Some(items) => {
            let id: i32 = inputs[1].parse().unwrap();
            service_with_children(&items, id).iter().map(i32::to_string).collect::<Vec<_>>().join(",")
        }
        None => "НЕ РАЗОБРАН".to_string(),
    });
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn service_labels_agree_with_csharp_on_every_table_row() {
    // «нет» во втором входе — список неполный: пути отброшены, отступов нет (как `FillChoices`)
    let wrong = common::parity_mismatches("search-service-labels", |inputs| match parsed_services(&inputs[0]) {
        Some(items) => items
            .iter()
            .map(|s| service_label(&if inputs[1] == "нет" { Ref { path: None, ..s.clone() } } else { s.clone() }))
            .collect::<Vec<_>>()
            .join(" ‖ "),
        None => "НЕ РАЗОБРАН".to_string(),
    });
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn the_service_label_shifts_by_depth_and_marks_the_archived() {
    // порт блока SelfCheck C#: три пробела на уровень, «(архив) » перед названием, без пути — без сдвига
    let t = tree();
    assert_eq!(service_label(&t[2]), "      Mobile Mark");
    assert_eq!(service_label(&t[4]), "(архив) Почта");
    assert_eq!(service_label(&rf(1, "Без пути", None, false)), "Без пути");
}

#[test]
fn the_type_label_marks_the_archived() {
    assert_eq!(type_label(&rf(3, "Инцидент", None, true)), "(архив) Инцидент");
    assert_eq!(type_label(&rf(1009, "Запрос на обслуживание", None, false)), "Запрос на обслуживание");
}

#[test]
fn the_filter_label_marks_the_default_one() {
    let default = Ref { is_default: true, ..rf(46, "Основной", None, false) };
    assert_eq!(filter_label(&default), "Основной (по умолчанию)");
    assert_eq!(filter_label(&rf(45, "Мои заявки", None, false)), "Мои заявки");
    // архивность фильтру не подпись: пометка только у типов
    assert_eq!(filter_label(&rf(47, "Старый", None, true)), "Старый");
}

#[test]
fn nested_services_missing_from_the_list_are_told_about() {
    let f = filter(|f| f.service_id = 840);
    assert_eq!(children_note(&f, false, false).as_deref(), Some("Список сервисов не загрузился: вложенные сервисы в поиск не вошли."));
    assert_eq!(
        children_note(&f, true, true).as_deref(),
        Some("Список сервисов неполный: вложенные сервисы, которых в нём нет, в поиск не вошли.")
    );
}

#[test]
fn a_list_that_did_not_load_is_told_as_not_loaded_even_if_marked_partial() {
    let f = filter(|f| f.service_id = 840);
    assert_eq!(children_note(&f, false, true).as_deref(), Some("Список сервисов не загрузился: вложенные сервисы в поиск не вошли."));
}

#[test]
fn no_note_when_the_list_is_whole_or_nested_ones_are_not_asked() {
    let with = filter(|f| f.service_id = 840);
    assert_eq!(children_note(&with, true, false), None, "список полный");
    let without = filter(|f| {
        f.service_id = 840;
        f.with_children = false;
    });
    assert_eq!(children_note(&without, false, false), None, "вложенные не просили");
    assert_eq!(children_note(&without, true, true), None);
    let none = SearchFilter::default();
    assert_eq!(children_note(&none, false, false), None, "сервис не выбран");
    assert_eq!(children_note(&none, true, true), None);
    assert_eq!(children_note(&filter(|f| f.service_id = -1), true, true), None);
}

// --- карточка 0.26-2: сервис по части названия, человек без справочника сотрудников (пункты 1-11) ---

fn ids_of(items: &[Ref]) -> String {
    items.iter().map(|s| s.id.to_string()).collect::<Vec<_>>().join(",")
}

/// Что показано и что найдено — одной строкой, как в таблице сверки; пусто — «-».
fn filtered(list: &[Ref], text: &str, partial: bool) -> String {
    let (shown, matched) = filter_services(list, text, partial);
    let dash = |s: String| if s.is_empty() { "-".to_string() } else { s };
    format!("{} | {}", dash(ids_of(&shown)), dash(matched.iter().map(i32::to_string).collect::<Vec<_>>().join(",")))
}

#[test]
fn service_filter_agrees_with_csharp_on_every_table_row() {
    // второй вход: «да» — справочник полный (родители найденных показываются), всё иное — неполный (как ParityCheck.cs: partial = ячейка != «да»)
    let wrong = common::parity_mismatches("search-service-filter", |inputs| match parsed_services(&inputs[0]) {
        Some(items) => filtered(&items, &inputs[2], inputs[1] != "да"),
        None => "НЕ РАЗОБРАН".to_string(),
    });
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn name_match_agrees_with_csharp_on_every_table_row() {
    let wrong =
        common::parity_mismatches("people-name-match", |inputs| (if name_matches(&inputs[0], &inputs[1]) { "да" } else { "нет" }).into());
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn people_of_a_page_agree_with_csharp_on_every_table_row() {
    let wrong = common::parity_mismatches("people-of", |inputs| match parse::search(&inputs[0]) {
        Some(page) => {
            let pairs: Vec<String> = people_of(&page.found).iter().map(|(id, name)| format!("{id}:{name}")).collect();
            if pairs.is_empty() { "-".to_string() } else { pairs.join(" ‖ ") }
        }
        None => "НЕ РАЗОБРАН".to_string(),
    });
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

// порт ServiceFilterSelfCheck C# (пункт 1)
#[test]
fn an_empty_service_text_leaves_the_list_as_it_is() {
    let t = tree();
    for (text, partial) in [("", false), ("  \t ", true)] {
        assert_eq!(filtered(&t, text, partial), "840,844,850,84,9 | -", "текст «{text}»");
    }
}

#[test]
fn a_whole_list_adds_the_parents_of_the_found_and_a_partial_one_does_not() {
    let t = tree();
    assert_eq!(filtered(&t, "mark", false), "840,844,850 | 850", "полный: он и его родители");
    assert_eq!(filtered(&t, "mark", true), "850 | 850", "неполный: только он");
    assert_eq!(filtered(&t, "приложение", false), "840,844,850 | 844,850", "слово родителя находит вложенных");
    assert_eq!(filtered(&t, "приложение", true), "844,850 | 844,850");
    assert_eq!(filtered(&t, "тсд", false), "840,844,850 | 840,844,850", "общий родитель — один раз");
}

#[test]
fn every_word_is_needed_in_any_order_and_nothing_found_is_empty() {
    let t = tree();
    assert_eq!(filtered(&t, "ТСД  приложение", false), "840,844,850 | 844,850");
    assert_eq!(filtered(&t, "mark почта", false), "- | -", "слово из другой ветки");
    assert_eq!(filtered(&t, "ПОЧТА", false), "9 | 9", "регистр не важен");
    assert_eq!(filtered(&t, "zzz", false), "- | -");
    assert_eq!(filtered(&t, "иложен", true), "844,850 | 844,850", "середина слова — тоже часть названия");
}

#[test]
fn yo_and_ye_are_the_same_letter_in_a_service_name() {
    let yo = vec![rf(1, "Ёлка", Some("1|"), false), rf(2, "Подъём", Some("2|"), false), rf(3, "Ель", Some("3|"), false)];
    assert_eq!(filtered(&yo, "елка", false), "1 | 1");
    assert_eq!(filtered(&yo, "ЁЛКА", false), "1 | 1");
    assert_eq!(filtered(&yo, "подъем", false), "2 | 2");
    assert_eq!(filtered(&yo, "ель", false), "3 | 3", "«ель» не находит «Ёлка»");
}

#[test]
fn parents_missing_from_the_list_and_own_number_in_the_path_are_not_parents() {
    let orphan = vec![
        rf(850, "Mobile Mark", Some("840|844|850|"), false),
        rf(844, "Приложение на ТСД", Some("840|844|"), false),
        rf(5, "Пять", Some("5|"), false),
    ];
    assert_eq!(filtered(&orphan, "тсд", false), "850,844 | 850,844", "родителя 840 в списке нет — не показан");
    assert_eq!(filtered(&orphan, "mark", false), "850,844 | 850", "порядок списка, а не дерева");
    assert_eq!(filtered(&orphan, "пять", false), "5 | 5", "свой номер в пути — не родитель");
    let spaced = vec![rf(5, "Пять", Some(" 5 |"), false), rf(50, "Пятьдесят", Some(" 5 | 50 |"), false)];
    assert_eq!(filtered(&spaced, "пятьдесят", false), "5,50 | 50", "номера пути с пробелами читаются");
}

// порт NameMatchSelfCheck C# (пункт 2)
#[test]
fn a_typed_name_matches_a_name_with_initials() {
    for (typed, name) in [
        ("Максимов Максим Сергеевич", "Максимов М. С."),
        ("макс", "Максимов М. С."),
        ("Максимов М", "Максимов Максим Сергеевич"),
        ("Иванов И", "Иванов И.И."),
        ("ИВАНОВ иван", "иванов и."),
        ("Семён", "Семен С."),
        ("Ёж", "еж"),
        ("Макс", "Максим"),
        ("и", "Иванов"),
        ("Иванов", "Иванов И. И."),
    ] {
        assert!(name_matches(typed, name), "«{typed}» ~ «{name}» должно подойти");
    }
}

#[test]
fn a_typed_name_does_not_match_a_different_one() {
    for (typed, name) in [
        ("аксимов", "Максимов М. С."),
        ("", "Иванов"),
        ("  . ", "Иванов"),
        ("Иванов И. И. И.", "Иванов И."),
        ("Максимов Максим", "Максимов"),
        ("Иванов П", "Иванов И."),
        ("Иванов Иван", "Иванов Игорь"),
        ("Максимовы", "Максимов"),
        ("Петров", "Иванов Петров"),
    ] {
        assert!(!name_matches(typed, name), "«{typed}» ~ «{name}» не должно подойти");
    }
}

// F2 (0.26-F): полное слово запроса — не начало чужой фамилии; «начинается с» — только у последнего слова запроса
#[test]
fn a_full_typed_word_is_not_the_start_of_another_surname() {
    for (typed, name) in [
        ("Иванов Иван Иванович", "Иванова И. И."),
        ("Иванов И", "Иванова И. И."),
        ("Макс Максим", "Максимов М. С."),
        ("Иван Иванов", "Иванов Иванов"),
        ("𝐀б", "𝐀"), // U+1D400 — две единицы UTF-16: не «одна буква» ни у имени, ни у запроса
    ] {
        assert!(!name_matches(typed, name), "«{typed}» ~ «{name}» не должно подойти");
    }
    for (typed, name) in [
        ("Иванов", "Иванова И. И."),
        ("Максимов М С", "Максимов Максим Сергеевич"),
        ("Максимов М Сергеевич", "Максимов Максим Сергеевич"),
        ("Иванов Иван", "Иванов Иван Иванович"),
        ("𝐀", "𝐀 Б."),
    ] {
        assert!(name_matches(typed, name), "«{typed}» ~ «{name}» должно подойти");
    }
}

// F4/T5 (0.26-F): номер в списке повторён — свой номер в пути не родитель; родитель — первый из повторённых
#[test]
fn a_repeated_service_number_is_not_its_own_parent() {
    let twin = vec![rf(5, "Альфа", Some("5|"), false), rf(5, "Бета", Some("5|"), false)];
    assert_eq!(filtered(&twin, "альфа", false), "5 | 5");
    assert_eq!(filtered(&twin, "альфа", true), "5 | 5");
    let twins = vec![rf(5, "Альфа", Some("5|"), false), rf(5, "Гамма", Some("5|"), false), rf(6, "Бета", Some("5|6|"), false)];
    assert_eq!(filtered(&twins, "альфа бета", false), "5,6 | 6", "родитель — первый из повторённых");
}

// порт PeopleOfSelfCheck C# (пункт 3)
fn people(json: &str) -> String {
    people_of(&parse::search(json).expect("страница разобрана").found)
        .iter()
        .map(|(id, n)| format!("{id}:{n}"))
        .collect::<Vec<_>>()
        .join(" ‖ ")
}

#[test]
fn people_of_a_page_come_creator_executors_observers_in_place() {
    assert_eq!(
        people(
            r#"{"Tasks":[{"Id":1,"Name":"A","Creator":"Петрова А.","CreatorId":11,"Executors":"Максимов М. С., Иванов И.","ExecutorIds":"38472, 5","Observers":"Сидоров С.","ObserverIds":[21]}]}"#
        ),
        "11:Петрова А. ‖ 38472:Максимов М. С. ‖ 5:Иванов И. ‖ 21:Сидоров С."
    );
}

#[test]
fn a_role_with_lists_of_different_length_or_without_a_number_or_name_has_no_pairs() {
    assert_eq!(
        people(
            r#"{"Tasks":[{"Id":1,"Name":"A","Executors":"Один О., Два Д.","ExecutorIds":"1","Creator":"Без Номера","Observers":"Наблюдатель Н.","ObserverIds":"7"},{"Id":2,"Name":"B","CreatorId":9,"Executors":"Нет Номеров","ExecutorIds":"","ObserverIds":"8"}]}"#
        ),
        "7:Наблюдатель Н."
    );
}

#[test]
fn people_of_a_page_are_not_repeated_and_a_number_may_have_two_names() {
    assert_eq!(
        people(
            r#"{"Tasks":[{"Id":1,"Name":"A","Creator":"Иванов И.","CreatorId":5,"Executors":"Иванов И.","ExecutorIds":"5"},{"Id":2,"Name":"B","Creator":"Иванов Иван","CreatorId":5,"Executors":"Иванов И.","ExecutorIds":"6"}]}"#
        ),
        "5:Иванов И. ‖ 5:Иванов Иван ‖ 6:Иванов И."
    );
    assert_eq!(people(r#"{"Tasks":[]}"#), "", "пустая страница — никого");
    assert_eq!(people(r#"{"Tasks":[{"Id":1,"Name":"A"}]}"#), "", "строка без людей — никого");
}

// ---------- человек по заявкам, когда справочник отказал (пункты 4-11; `PeopleFallbackSelfCheck` C#) ----------

const DENIED: &str = r#"{"Message":"Authorization has been denied for this request."}"#;
const PEOPLE_FIELDS: &str = "&fields=Id,Creator,CreatorId,Executors,ExecutorIds,Observers,ObserverIds";
const TAIL: &str = "&archive=true&inactive=true&include=status&count=false&sort=Changed%20desc&pagesize=1000&page=1";
const CLOSED: &str = "(по заявкам — справочник сотрудников закрыт)";

type TicketsAnswer = Box<dyn Fn(&str) -> (u16, String) + Send>;

/// Поддельный сервер: справочник сотрудников отвечает на каждое имя по `special` (нет в нём — как `fake_users`), заявки — по `tickets`.
struct Fake {
    special: Mutex<std::collections::HashMap<String, (u16, String)>>,
    tickets: Mutex<TicketsAnswer>,
}

impl Fake {
    fn deny(&self, word: &str, code: u16, body: &str) {
        self.special.lock().unwrap().insert(escape_data_string(word), (code, body.to_string()));
    }
    fn undeny(&self, word: &str) {
        self.special.lock().unwrap().remove(&escape_data_string(word));
    }
    fn tickets(&self, answer: impl Fn(&str) -> (u16, String) + Send + 'static) {
        *self.tickets.lock().unwrap() = Box::new(answer);
    }
}

fn fake() -> (Client, Arc<Mutex<Vec<String>>>, Arc<Fake>) {
    let fake = Arc::new(Fake { special: Mutex::new(Default::default()), tickets: Mutex::new(Box::new(|_| (200, tasks_page(&[])))) });
    let f = fake.clone();
    let (url, seen) = route(move |path| {
        if path.starts_with("/api/user?getcurrentuserinfo=true") {
            Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#)
        } else if path.starts_with("/api/user?") {
            let search = path.split("search=").nth(1).and_then(|r| r.split('&').next()).unwrap_or("");
            match f.special.lock().unwrap().get(search) {
                Some((code, body)) => Reply::new(*code, "application/json", body.as_str()),
                None => Reply::json(&fake_users(path)),
            }
        } else if path.starts_with("/api/task?") {
            let (code, body) = (f.tickets.lock().unwrap())(path);
            Reply::new(code, "application/json", body)
        } else {
            Reply::new(404, "application/json", "{}")
        }
    });
    (Client::new(&url, "u", "p", Duration::from_secs(10)), seen, fake)
}

#[allow(clippy::too_many_arguments)]
fn task_row(
    id: i32,
    creator: Option<&str>,
    creator_id: Option<i32>,
    executors: Option<&str>,
    executor_ids: Option<&str>,
    observers: Option<&str>,
    observer_ids: Option<&str>,
) -> String {
    let mut s = format!(r#"{{"Id":{id},"Name":"З{id}""#);
    for (key, value) in [
        ("Creator", creator),
        ("Executors", executors),
        ("ExecutorIds", executor_ids),
        ("Observers", observers),
        ("ObserverIds", observer_ids),
    ] {
        if let Some(v) = value {
            s.push_str(&format!(r#","{key}":"{v}""#));
        }
    }
    if let Some(c) = creator_id {
        s.push_str(&format!(r#","CreatorId":{c}"#));
    }
    s + "}"
}

fn tasks_page(rows: &[String]) -> String {
    tasks_page_with(rows, r#""Page":1,"HasNextPage":false"#)
}

/// Страница с чужим Paginator: «есть следующая» или счёт без HasNextPage.
fn tasks_page_with(rows: &[String], paginator: &str) -> String {
    format!(r#"{{"Tasks":[{}],"Paginator":{{{paginator}}}}}"#, rows.join(","))
}

fn svc3() -> Vec<Ref> {
    tree()[..3].to_vec()
}

fn resolve_in(client: &Client, seen: &Arc<Mutex<Vec<String>>>, f: &SearchFilter) -> Result<Resolved, String> {
    seen.lock().unwrap().clear();
    resolve(client, f, &statuses(), &svc3(), &closed_names())
}

fn task_requests(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    paths(seen).into_iter().filter(|p| p.starts_with("/api/task?")).collect()
}

fn joined(ids: &[i32]) -> String {
    ids.iter().map(i32::to_string).collect::<Vec<_>>().join(",")
}

/// Страница из C#-образца: две строки, в которых «Максимов Максим Сергеевич» — полнее «Максимов М. С.».
fn sample_page() -> String {
    tasks_page(&[
        task_row(1, Some("Петрова А."), Some(11), Some("Максимов М. С., Иванов И."), Some("38472, 5"), Some("Сидоров С."), Some("21")),
        task_row(2, Some("Максимов М."), Some(38472), Some("Максимов Максим Сергеевич"), Some("38472"), None, None),
    ])
}

#[test]
fn a_denied_directory_401_finds_the_person_among_the_tickets() {
    // пункты 5-6: живой текст отказа 401; запрос по остальным условиям, без людей; имя — самое полное
    let (client, seen, fake) = fake();
    let page = sample_page();
    fake.tickets(move |_| (200, page.clone()));
    fake.deny("максимов", 401, DENIED);
    let f = filter(|f| {
        f.words = "принтер".into();
        f.mine = true;
        f.executor = "максимов".into();
        f.creator = "иванов".into();
        f.status = SearchStatus::One;
        f.status_id = 31;
        f.service_id = 844;
        f.type_id = 1009;
        f.created_from = "01.01.2026".into();
    });
    let r = resolve_in(&client, &seen, &f).expect("поиск собрался");
    assert_eq!(joined(&r.query.executor_ids), "7,38472", "исполнители — я и найденный по заявкам");
    assert_eq!(joined(&r.query.creator_ids), "5,6", "заявитель — из справочника, как раньше");
    assert_eq!(
        r.notes.join(" | "),
        format!("Исполнитель: Максимов Максим Сергеевич {CLOSED} | Заявитель «иванов»: подошли 2 — Иванов А., Иванов Б.")
    );
    assert_eq!(
        task_requests(&seen),
        vec![format!(
            "/api/task?StatusIds=31&ServiceIds=844,850&TypeIds=1009&search={}&CreatedMoreThan=2026-01-01%2000%3A00{TAIL}{PEOPLE_FIELDS}",
            escape_data_string("принтер")
        )],
        "один запрос заявок по остальным условиям (без людей), 1000 строк, без счёта, с полями людей"
    );
}

#[test]
fn a_denied_directory_403_finds_the_person_among_the_tickets_too() {
    // 500 — сбой, а не отказ: как раньше (итоговая проверка раунда; `other_directory_failures_are_as_before…`)
    let (client, seen, fake) = fake();
    let page = sample_page();
    fake.tickets(move |_| (200, page.clone()));
    fake.deny("максимов", 403, r#"{"Message":"x"}"#);
    let r = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into()));
    assert_eq!(r.map(|r| r.notes.join(" | ")), Ok(format!("Исполнитель: Максимов Максим Сергеевич {CLOSED}")));
    assert_eq!(task_requests(&seen).len(), 1, "один запрос заявок");
}

#[test]
fn a_saved_filter_asks_for_its_own_fields_and_adds_none() {
    let (client, seen, fake) = fake();
    let page = sample_page();
    fake.tickets(move |_| (200, page.clone()));
    fake.deny("максимов", 401, DENIED);
    resolve_in(
        &client,
        &seen,
        &filter(|f| {
            f.executor = "максимов".into();
            f.saved_filter_id = 45;
        }),
    )
    .expect("поиск собрался");
    let sent = task_requests(&seen);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].starts_with("/api/task?filterid=45&fields=Id,Name,"), "поля задаёт сохранённый фильтр: {}", sent[0]);
    assert_eq!(sent[0].matches("fields=").count(), 1, "второго fields нет: {}", sent[0]);
    assert!(sent[0].ends_with(TAIL) && sent[0].contains("ObserverIds"), "{}", sent[0]);
}

#[test]
fn a_400_on_count_false_is_asked_again_with_the_count() {
    let (client, seen, fake) = fake();
    let page = sample_page();
    fake.tickets(move |p| {
        if p.contains("count=false") {
            (400, r#"{"errors":{"count":["The value 'false' is not valid."]},"status":400}"#.to_string())
        } else {
            (200, page.clone())
        }
    });
    fake.deny("максимов", 401, DENIED);
    let r = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into()));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(
        task_requests(&seen),
        vec![
            format!("/api/task?{}{PEOPLE_FIELDS}", &TAIL[1..]),
            format!("/api/task?{}{PEOPLE_FIELDS}", TAIL[1..].replace("count=false&", ""))
        ],
        "второй запрос — тот же, но со счётом"
    );
}

#[test]
fn an_answering_directory_is_used_as_before_and_no_tickets_are_read() {
    // пункт 4
    let (client, seen, fake) = fake();
    let page = sample_page();
    fake.tickets(move |_| (200, page.clone()));
    let r = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into())).expect("поиск собрался");
    assert_eq!(r.notes, vec!["Исполнитель: Максимов М. С.".to_string()]);
    assert!(task_requests(&seen).is_empty(), "заявки не читались: {:?}", paths(&seen));
}

#[test]
fn several_found_by_tickets_go_in_order_of_first_appearance_with_the_longest_name() {
    // пункт 6: порядок номеров — по первому появлению, имя номера — самое длинное, при равных — первое
    let (client, seen, fake) = fake();
    fake.deny("иванов", 403, DENIED);
    fake.tickets(|_| {
        (
            200,
            tasks_page(&[
                task_row(1, Some("Иванов И."), Some(5), Some("Иванов Б."), Some("6"), Some("Иванов Ф., Иванов Г."), Some("7, 7")),
                task_row(2, Some("Иванов Иван Иванович"), Some(5), Some("Петров П."), Some("9"), None, None),
                task_row(3, Some("Иванов Ф."), Some(7), None, None, None, None),
            ]),
        )
    });
    let r = resolve_in(&client, &seen, &filter(|f| f.creator = "иванов".into())).expect("поиск собрался");
    assert_eq!(
        r.notes.join(" | "),
        format!("Заявитель «иванов»: по заявкам подошли 3 — Иванов Иван Иванович, Иванов Б., Иванов Ф. (справочник сотрудников закрыт)")
    );
    assert_eq!(joined(&r.query.creator_ids), "5,6,7");
}

fn petrovs(n: usize) -> String {
    let names: Vec<String> = "АБВГДЕЖЗИКЛ".chars().take(n).map(|c| format!("Петров {c}.")).collect();
    let ids: Vec<String> = (100..100 + n as i32).map(|i| i.to_string()).collect();
    tasks_page(&[task_row(1, None, None, Some(&names.join(", ")), Some(&ids.join(", ")), None, None)])
}

#[test]
fn ten_found_by_tickets_are_still_a_search_and_eleven_are_too_many() {
    let (client, seen, fake) = fake();
    fake.deny("петров", 401, DENIED);
    fake.tickets(|_| (200, petrovs(10)));
    let ten = resolve_in(&client, &seen, &filter(|f| f.executor = "петров".into())).expect("десять — ещё поиск");
    let names: Vec<String> = "АБВГДЕЖЗИК".chars().map(|c| format!("Петров {c}.")).collect();
    assert_eq!(
        ten.notes.join(" | "),
        format!("Исполнитель «петров»: по заявкам подошли 10 — {} (справочник сотрудников закрыт)", names.join(", "))
    );
    assert_eq!(ten.query.executor_ids.len(), 10);
    fake.tickets(|_| (200, petrovs(11)));
    assert_eq!(
        resolve_in(&client, &seen, &filter(|f| f.executor = "петров".into())).unwrap_err(),
        "Исполнитель «петров»: подходит больше 10 сотрудников — уточните"
    );
}

#[test]
fn nobody_in_the_tickets_says_the_directory_is_closed_how_many_were_read_and_what_to_do() {
    // пункт 8
    let (client, seen, fake) = fake();
    fake.deny("никто", 403, DENIED);
    // F3 (0.26-F): совет «сузьте условия» — когда прочитана лишь часть заявок (HasNextPage true)
    let page = sample_page().replace(r#""HasNextPage":false"#, r#""HasNextPage":true"#);
    fake.tickets(move |_| (200, page.clone()));
    let e = resolve_in(&client, &seen, &filter(|f| f.observer = "никто".into())).unwrap_err();
    assert_eq!(
        e,
        "Наблюдатель «никто»: справочник сотрудников вашей учётной записи закрыт (HTTP 403), а в последних заявках \
         по остальным условиям (просмотрено: 2) такого нет — сузьте условия (сервис, период) или задайте его сохранённым фильтром Интрасервиса"
    );
    assert!(!e.contains('\n'), "одна строка");
    fake.tickets(|_| (200, tasks_page_with(&[], r#""Page":1,"HasNextPage":true"#)));
    let e = resolve_in(&client, &seen, &filter(|f| f.observer = "никто".into())).unwrap_err();
    assert!(e.contains("(просмотрено: 0)"), "{e}");
}

fn whole(rows: usize) -> String {
    format!(
        "Наблюдатель «никто»: справочник сотрудников вашей учётной записи закрыт (HTTP 403), а во всех заявках по остальным условиям \
         (их {rows}) такого нет — проверьте фамилию или задайте его сохранённым фильтром Интрасервиса"
    )
}

fn partial(rows: usize) -> String {
    format!(
        "Наблюдатель «никто»: справочник сотрудников вашей учётной записи закрыт (HTTP 403), а в последних заявках по остальным условиям \
         (просмотрено: {rows}) такого нет — сузьте условия (сервис, период) или задайте его сохранённым фильтром Интрасервиса"
    )
}

/// Ошибка поиска наблюдателя «никто» при справочнике, закрытом кодом 403, и заявках, которые отдаёт `answer`.
fn nobody_told(answer: impl Fn(&str) -> (u16, String) + Send + 'static) -> String {
    let (client, seen, fake) = fake();
    fake.deny("никто", 403, DENIED);
    fake.tickets(answer);
    resolve_in(&client, &seen, &filter(|f| f.observer = "никто".into())).unwrap_err()
}

fn two_rows() -> Vec<String> {
    vec![
        task_row(1, Some("Петрова А."), Some(11), None, None, None, None),
        task_row(2, Some("Максимов М."), Some(38472), None, None, None, None),
    ]
}

fn many_rows(n: i32) -> Vec<String> {
    (1..=n).map(|i| task_row(i, None, None, None, None, None, None)).collect()
}

#[test]
fn when_every_ticket_was_read_the_text_says_so_and_does_not_tell_to_narrow() {
    // F3: HasNextPage false — все заявки прочитаны
    let page = tasks_page(&two_rows());
    let e = nobody_told(move |_| (200, page.clone()));
    assert_eq!(e, whole(2));
    assert!(!e.contains('\n'), "одна строка");
    let page = tasks_page(&[]);
    assert_eq!(nobody_told(move |_| (200, page.clone())), whole(0), "пустая страница без продолжения");
    let page = tasks_page(&two_rows()).replace(r#""HasNextPage":false"#, r#""HasNextPage":true"#);
    assert_eq!(nobody_told(move |_| (200, page.clone())), partial(2), "HasNextPage true — просмотрена часть");
}

#[test]
fn without_has_next_page_the_total_and_the_thousand_decide() {
    // повтор со счётом (400 на count=false): общее число против прочитанных строк
    let counted = |count: i32, rows: Vec<String>| {
        let page = tasks_page_with(&rows, &format!(r#""Count":{count},"Page":1"#));
        nobody_told(move |p| {
            if p.contains("count=false") { (400, r#"{"errors":{"count":["bad"]},"status":400}"#.to_string()) } else { (200, page.clone()) }
        })
    };
    assert_eq!(counted(1500, two_rows()), partial(2), "всего 1500 больше прочитанных 2");
    assert_eq!(counted(2, two_rows()), whole(2), "всего 2 = прочитанные 2, меньше 1000");
    // без HasNextPage и без повтора: строк не меньше 1000 — «столько или больше»
    let page = tasks_page_with(&many_rows(1000), r#""Count":1000,"Page":1"#);
    assert_eq!(nobody_told(move |_| (200, page.clone())), partial(1000), "ровно 1000 строк — потолок");
    let page = tasks_page_with(&many_rows(999), r#""Count":999,"Page":1"#);
    assert_eq!(nobody_told(move |_| (200, page.clone())), whole(999), "999 строк и всего 999");
    let page = tasks_page(&many_rows(1000));
    assert_eq!(nobody_told(move |_| (200, page.clone())), whole(1000), "HasNextPage false важнее числа строк");
}

#[test]
fn a_negative_paginator_count_is_not_more_than_was_read() {
    // C# `r.Total > r.Found.Count`: Count −1 при одной строке — не «больше прочитанного»; HasNextPage нет, строк меньше 1000 → «во всех»
    let page = tasks_page_with(&[task_row(1, Some("Петрова А."), Some(11), None, None, None, None)], r#""Count":-1,"Page":1"#);
    assert_eq!(nobody_told(move |_| (200, page.clone())), whole(1));
}

#[test]
fn unparsed_tickets_say_so_with_the_directorys_code() {
    // T3: 200, а тело не разбирается — не «просмотрено: 0»; код — справочника
    let (client, seen, fake) = fake();
    fake.deny("максимов", 403, DENIED);
    fake.tickets(|_| (200, r#"{"Foo":1}"#.to_string()));
    let tickets_error = client.get_task_people(&TaskQuery::default()).unwrap_err();
    assert!(tickets_error.starts_with("непонятный ответ сервера"), "клиент: {tickets_error}");
    let e = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into())).unwrap_err();
    assert_eq!(
        e,
        format!(
            "Исполнитель «максимов»: не удалось найти сотрудника — справочник сотрудников не отдали (HTTP 403), а заявки не прочитались:\n{tickets_error}"
        )
    );
    assert!(!e.contains("просмотрено"), "{e}");
}

#[test]
fn the_rest_query_carries_the_changed_and_closed_periods_and_no_archive_when_not_asked() {
    // T1: точный адрес заявок «по остальным условиям»
    let (client, seen, fake) = fake();
    let page = sample_page();
    fake.tickets(move |_| (200, page.clone()));
    fake.deny("максимов", 401, DENIED);
    resolve_in(
        &client,
        &seen,
        &filter(|f| {
            f.executor = "максимов".into();
            f.changed_from = "03.02.2026".into();
            f.changed_to = "05.02.2026".into();
            f.closed_from = "10.03.2026".into();
            f.include_archived = false;
        }),
    )
    .expect("поиск собрался");
    assert_eq!(
        task_requests(&seen),
        vec![format!(
            "/api/task?ChangedMoreThan=2026-02-03%2000%3A00&ChangedLessThan=2026-02-06%2000%3A00&ClosedMoreThan=2026-03-10%2000%3A00\
             &include=status&count=false&sort=Changed%20desc&pagesize=1000&page=1{PEOPLE_FIELDS}"
        )]
    );
}

#[test]
fn three_refused_names_ask_the_tickets_the_same_way_each_time() {
    // T2: найденные раньше номера не просачиваются в следующий запрос
    let (client, seen, fake) = fake();
    fake.deny("максимов", 401, DENIED);
    fake.deny("иванов", 401, DENIED);
    fake.deny("сидоров", 403, DENIED);
    fake.tickets(|_| {
        (
            200,
            tasks_page(&[task_row(
                1,
                Some("Иванов И. И."),
                Some(5),
                Some("Максимов М. С."),
                Some("38472"),
                Some("Сидоров С."),
                Some("21"),
            )]),
        )
    });
    resolve_in(
        &client,
        &seen,
        &filter(|f| {
            f.executor = "максимов".into();
            f.creator = "иванов".into();
            f.observer = "сидоров".into();
        }),
    )
    .expect("поиск собрался");
    let sent = task_requests(&seen);
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert!(sent.iter().all(|u| u == &sent[0]), "три запроса заявок одинаковы: {sent:?}");
    assert!(!sent[0].contains("ExecutorIds=") && !sent[0].contains("CreatorIds=") && !sent[0].contains("ObserverIds="), "{}", sent[0]);
}

#[test]
fn unreadable_tickets_give_both_answers() {
    // пункт 9: первая строка — про справочник, дальше текст ошибки заявок; тот же текст отдаёт клиент
    let (client, seen, fake) = fake();
    fake.deny("максимов", 401, DENIED);
    fake.tickets(|_| (404, "{}".to_string()));
    let tickets_error = client.get_task_people(&TaskQuery::default()).unwrap_err();
    assert!(tickets_error.contains("(HTTP 404)"), "клиент: {tickets_error}");
    let e = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into())).unwrap_err();
    assert_eq!(
        e,
        format!(
            "Исполнитель «максимов»: не удалось найти сотрудника — справочник сотрудников не отдали (HTTP 401), а заявки не прочитались:\n{tickets_error}"
        )
    );
}

#[test]
fn other_directory_failures_are_as_before_and_no_tickets_are_read() {
    // пункт 10: 404, 500 и непонятный ответ (500 — сбой, а не отказ: итоговая проверка раунда)
    for (name, answer) in [("404", (404u16, "{}")), ("500", (500, r#"{"Message":"x"}"#)), ("непонятный ответ", (200, r#"{"Foo":1}"#))]
    {
        let (client, seen, fake) = fake();
        let page = sample_page();
        fake.tickets(move |_| (200, page.clone()));
        fake.deny("максимов", answer.0, answer.1);
        let e = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into())).unwrap_err();
        assert!(
            e.starts_with("Исполнитель «максимов»: не удалось найти сотрудника\n") && !e.contains("справочник сотрудников"),
            "{name}: {e}"
        );
        assert!(task_requests(&seen).is_empty(), "{name}: заявки не читались: {:?}", paths(&seen));
    }
}

#[test]
fn each_role_has_its_own_label_numbers_and_ticket_request() {
    // пункт 11
    let (client, seen, fake) = fake();
    fake.deny("максимов", 401, DENIED);
    fake.deny("иванов", 401, DENIED);
    fake.deny("сидоров", 403, DENIED);
    fake.tickets(|_| {
        (
            200,
            tasks_page(&[task_row(
                1,
                Some("Иванов И. И."),
                Some(5),
                Some("Максимов М. С."),
                Some("38472"),
                Some("Сидоров С."),
                Some("21"),
            )]),
        )
    });
    let r = resolve_in(
        &client,
        &seen,
        &filter(|f| {
            f.executor = "максимов".into();
            f.creator = "иванов".into();
            f.observer = "сидоров".into();
        }),
    )
    .expect("поиск собрался");
    assert_eq!(
        (joined(&r.query.executor_ids), joined(&r.query.creator_ids), joined(&r.query.observer_ids)),
        ("38472".to_string(), "5".to_string(), "21".to_string())
    );
    assert_eq!(
        r.notes.join(" | "),
        format!("Исполнитель: Максимов М. С. {CLOSED} | Заявитель: Иванов И. И. {CLOSED} | Наблюдатель: Сидоров С. {CLOSED}")
    );
    assert_eq!(task_requests(&seen).len(), 3, "по запросу заявок на каждого");
    // человек, который в заявках только наблюдатель, находится и как исполнитель: роли не различаем
    fake.tickets(|_| (200, tasks_page(&[task_row(1, None, None, None, None, Some("Максимов М. С."), Some("38472"))])));
    fake.undeny("иванов");
    let r = resolve_in(&client, &seen, &filter(|f| f.executor = "максимов".into())).expect("поиск собрался");
    assert_eq!(joined(&r.query.executor_ids), "38472", "найден в любой роли заявки");
}

/// Вторая строка таблицы окна и подзаголовок просмотра (1.2.0): чего у заявки нет — того и нет, без пустых «· ·» и стрелок.
#[test]
fn the_row_and_the_preview_say_only_what_is_known() {
    use ticketboard::intraservice::{Extra, Found};
    use ticketboard::search::{about, meta_of};
    let extra = |service: &str, kind: &str| Some(Extra { service: Some(service.into()), task_type: Some(kind.into()), ..Extra::default() });
    let full = Found {
        status: "Закрыта".into(),
        creator: Some(" Петрова А. ".into()),
        executors: Some("Иванов И. И.".into()),
        extra: extra("Печать", "Инцидент"),
        ..Found::default()
    };
    assert_eq!(meta_of(&full), "Печать · Инцидент · Петрова А. → Иванов И. И.");
    assert_eq!(about(&full), "Закрыта · Печать · Инцидент · автор: Петрова А. · исполнители: Иванов И. И.");
    assert_eq!(meta_of(&Found { executors: Some("  ".into()), ..full.clone() }), "Печать · Инцидент · Петрова А.");
    assert_eq!(meta_of(&Found { creator: None, extra: None, ..full.clone() }), "→ Иванов И. И.");
    assert_eq!((meta_of(&Found::default()), about(&Found::default())), (String::new(), String::new()));
}
