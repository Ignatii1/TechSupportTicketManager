//! Правила «Похожих решённых» (1.6.0, docs/HISTORY.md «1.6.0», решения 1–4, 7; проверки 3–9). Числа — из решений раунда. У C# такой
//! возможности нет. Слова в образцах латинские: они не режутся до основ, и доли считаются точно: у слов, что встречаются в равном
//! числе решённых, вес одинаков, и доля — просто «сколько слов названия совпало из всех».

use chrono::DateTime;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticketboard::export::files::{TICKETS_FOLDER, months_on_disk};
use ticketboard::export::table::{self, Row};
use ticketboard::export::{Context, format};
use ticketboard::intraservice::{Event, Extra, Found};
use ticketboard::rules::ClosedNames;
use ticketboard::similar::{Question, Similar, look, similar};

// ---------- общее ----------

const OLD: &str = "2026-01-15T10:00:00+03:00";
const MID: &str = "2026-03-15T10:00:00+03:00";
const NEW: &str = "2026-05-15T10:00:00+03:00";

fn closed_names() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string(), "Выполнена".to_string()])
}

fn ticket(id: i32, title: &str) -> Row {
    Row {
        id,
        title: title.into(),
        service: String::new(),
        status: "Закрыта".into(),
        ended: false,
        closed: OLD.into(),
        solution: "ok".into(),
        url: format!("https://is.example/Task/View/{id}"),
        file: format!("tickets/2026-01/{id} — t.md"),
    }
}

fn at(mut row: Row, closed: &str) -> Row {
    row.closed = closed.into();
    row
}

fn solved(mut row: Row, solution: &str) -> Row {
    row.solution = solution.into();
    row
}

fn of_service(mut row: Row, service: &str) -> Row {
    row.service = service.into();
    row
}

fn ask(title: &str) -> Question {
    Question { title: title.into(), ..Question::default() }
}

fn described(title: &str, description: &str) -> Question {
    Question { description: description.into(), ..ask(title) }
}

/// Файл заявки, как его пишет выгрузка, с таким описанием.
fn file_text(id: i32, title: &str, description: &str) -> String {
    let found = Found {
        id,
        name: title.into(),
        status: "Закрыта".into(),
        description: Some(description.into()),
        extra: Some(Extra::default()),
        ..Found::default()
    };
    let exported = DateTime::parse_from_rfc3339("2026-12-01T10:00:00+03:00").unwrap();
    format(&found, &[], "https://is.example", &exported, false, &Context::default())
}

fn no_files(_: &str) -> Option<String> {
    None
}

fn ids(found: &[Similar]) -> Vec<i32> {
    found.iter().map(|s| s.id).collect()
}

fn found(question: &Question, rows: &[Row]) -> Vec<i32> {
    ids(&similar(question, rows, &closed_names(), &no_files))
}

/// Похожие, когда у этих номеров в файле такое описание.
fn found_with(question: &Question, rows: &[Row], descriptions: &[(i32, String)]) -> Vec<i32> {
    let files: HashMap<String, String> = descriptions
        .iter()
        .map(|(id, d)| {
            let row = rows.iter().find(|r| r.id == *id).expect("номер из таблицы");
            (row.file.clone(), file_text(*id, &row.title, d))
        })
        .collect();
    ids(&similar(question, rows, &closed_names(), &|f| files.get(f).cloned()))
}

/// Разные латинские слова: «qaa», «qab»…
fn filler(n: usize) -> String {
    let c = |k: usize| char::from(b'a' + (k % 26) as u8);
    format!("q{}{}", c(n / 26), c(n))
}

fn fillers(count: usize) -> String {
    (0..count).map(filler).collect::<Vec<_>>().join(" ")
}

// ---------- что находится и что отдаётся ----------

#[test]
fn a_ticket_is_found_by_words_in_other_forms_with_all_its_fields() {
    let row = Row {
        solution: "Переустановил драйвер".into(), closed: MID.into(), ..ticket(7, "Принтер и сканер")
    };
    let got = similar(&ask("принтера сканера"), std::slice::from_ref(&row), &closed_names(), &no_files);
    let expected = Similar {
        id: 7,
        title: "Принтер и сканер".into(),
        closed: "15.03.2026".into(),
        solution: "Переустановил драйвер".into(),
        url: row.url.clone(),
        file: row.file.clone(),
        repeats: 0,
    };
    assert_eq!(got, [expected]);
}

#[test]
fn the_closing_date_is_shown_as_written_without_moving_it_to_another_zone() {
    let shown = |closed: &str| {
        let got = similar(&ask("alpha"), &[at(ticket(1, "alpha"), closed)], &closed_names(), &no_files);
        got.first().map(|s| s.closed.clone())
    };
    assert_eq!(shown("2026-03-31T23:30:00-10:00").as_deref(), Some("31.03.2026"));
    assert_eq!(shown("2026-01-01T00:10:00+14:00").as_deref(), Some("01.01.2026"));
    assert_eq!(shown("").as_deref(), Some(""), "даты нет — пусто, заявка не пропадает");
    assert_eq!(shown("вчера").as_deref(), Some(""), "дата не читается — пусто");
}

#[test]
fn only_tickets_in_a_closed_status_are_offered() {
    let status = |id, s: &str| Row { status: s.into(), ..ticket(id, &format!("alpha {}", filler(id as usize))) };
    let rows = [status(1, "Открыта"), status(2, "Закрыта"), status(3, " выполнена "), status(4, "В работе"), status(5, "")];
    let mut got = found(&ask("alpha"), &rows);
    got.sort();
    assert_eq!(got, [2, 3], "только закрытые по настройке; регистр и края не в счёт");
}

#[test]
fn the_card_itself_is_not_offered() {
    let rows = [ticket(1, "alpha one"), ticket(2, "alpha two")];
    let question = Question { id: Some(1), ..ask("alpha") };
    assert_eq!(found(&question, &rows), [2]);
}

#[test]
fn a_ticket_open_on_the_board_is_not_offered() {
    let rows = [ticket(1, "alpha one"), ticket(2, "alpha two")];
    let question = Question { open: HashSet::from([2]), ..ask("alpha") };
    assert_eq!(found(&question, &rows), [1]);
}

#[test]
fn a_card_without_a_number_gets_similar_tickets_too() {
    let question = Question { id: None, ..ask("alpha") };
    assert_eq!(found(&question, &[ticket(1, "alpha")]), [1]);
}

#[test]
fn a_question_that_looks_like_nothing_gets_an_empty_list() {
    let rows = [ticket(1, "alpha one")];
    assert_eq!(found(&ask("alpha"), &rows), [1], "образец находится");
    assert_eq!(found(&ask("zulu yankee"), &rows), Vec::<i32>::new());
    assert_eq!(found(&ask("alpha"), &[]), Vec::<i32>::new());
}

#[test]
fn a_question_without_words_in_its_title_gets_nothing_and_reads_nothing() {
    let rows = [ticket(1, "alpha")];
    let reads = RefCell::new(0);
    let text_of = |_: &str| {
        *reads.borrow_mut() += 1;
        None
    };
    assert_eq!(ids(&similar(&ask("alpha"), &rows, &closed_names(), &text_of)), [1], "образец находится");
    assert_eq!(*reads.borrow(), 1);
    for title in ["", "прошу помогите пожалуйста", "?!"] {
        let question = described(title, "alpha");
        assert_eq!(ids(&similar(&question, &rows, &closed_names(), &text_of)), Vec::<i32>::new(), "название «{}»", question.title);
    }
    assert_eq!(*reads.borrow(), 1, "без слов в названии файлы не читаются");
}

// ---------- порядок ----------

#[test]
fn a_word_in_the_title_outweighs_the_same_word_in_the_solution() {
    let rows = [of_service(solved(at(ticket(1, "zulu"), NEW), "alpha"), "Печать"), ticket(2, "alpha one")];
    let question = Question { service: "Печать".into(), ..ask("alpha") };
    assert_eq!(found(&question, &rows), [2, 1]);
}

#[test]
fn a_word_only_in_the_solution_is_enough_to_find_the_ticket() {
    assert_eq!(found(&ask("alpha"), &[solved(ticket(1, "zulu"), "alpha")]), [1]);
}

#[test]
fn a_word_in_the_solution_weighs_more_than_in_the_description() {
    let rows = [solved(ticket(1, "alpha one"), "bravo"), at(ticket(2, "alpha two"), NEW)];
    assert_eq!(found_with(&ask("alpha bravo"), &rows, &[(2, "bravo".into())]), [1, 2]);
}

/// Две решённые с «alpha» в названии и восемь посторонних; у второй, более старой, в файле такое описание.
fn two_alphas() -> Vec<Row> {
    let mut rows = vec![at(ticket(1, "alpha one"), NEW), ticket(2, "alpha two")];
    rows.extend((0..8).map(|n| ticket(100 + n, &format!("other{n}"))));
    rows
}

#[test]
fn the_description_in_the_file_of_a_solved_ticket_lifts_it() {
    let question = described("alpha", "bravo");
    assert_eq!(found_with(&question, &two_alphas(), &[]), [1, 2], "без описаний — свежая первой");
    assert_eq!(found_with(&question, &two_alphas(), &[(2, "bravo".into())]), [2, 1]);
}

#[test]
fn only_the_first_sixty_different_words_of_a_solved_description_count() {
    let question = described("alpha", "bravo");
    let within = format!("{} {} bravo", fillers(59), fillers(59));
    assert_eq!(found_with(&question, &two_alphas(), &[(2, within)]), [2, 1], "шестидесятое разное слово — в счёте, повторы не считаются");
    let beyond = format!("{} bravo", fillers(60));
    assert_eq!(found_with(&question, &two_alphas(), &[(2, beyond)]), [1, 2], "шестьдесят первое — нет");
}

#[test]
fn only_the_first_sixty_different_words_of_the_question_description_count() {
    let rows = [at(ticket(1, "alpha one"), NEW), ticket(2, "alpha bravo")];
    let within = format!("{} {} bravo", fillers(59), fillers(59));
    assert_eq!(found(&described("alpha", &within), &rows), [2, 1], "шестидесятое разное слово — в счёте");
    let beyond = format!("{} bravo", fillers(60));
    assert_eq!(found(&described("alpha", &beyond), &rows), [1, 2], "шестьдесят первое — нет");
}

#[test]
fn a_word_of_the_question_description_weighs_less_than_of_its_title() {
    let rows = [ticket(1, "alpha one"), at(ticket(2, "bravo two"), NEW)];
    assert_eq!(found(&described("alpha", "bravo"), &rows), [1], "0,35 от веса — меньше 0,4 лучшей");
    let rows = [ticket(1, "alpha one"), of_service(at(ticket(2, "bravo two"), NEW), "Печать")];
    let question = Question { service: "Печать".into(), ..described("alpha", "bravo") };
    assert_eq!(found(&question, &rows), [1, 2], "с тем же сервисом 0,35 × 1,25 — уже выше порога");
}

#[test]
fn a_word_both_in_the_title_and_the_description_of_the_question_counts_once_at_the_larger_weight() {
    let rows = [ticket(1, "alpha one"), at(ticket(2, "bravo two"), NEW)];
    // веса равны — вперёд свежая; сложились бы — первой была бы «alpha», заменился бы меньшим — осталась бы одна «bravo»
    assert_eq!(found(&described("alpha bravo", "alpha alpha"), &rows), [2, 1]);
}

#[test]
fn a_word_both_in_the_title_and_the_solution_of_a_solved_ticket_counts_once() {
    let rows = [solved(ticket(1, "alpha one"), "alpha"), at(ticket(2, "bravo two"), NEW)];
    assert_eq!(found(&ask("alpha bravo"), &rows), [2, 1]);
}

#[test]
fn the_same_service_raises_a_ticket_whatever_the_case_and_spaces() {
    let rows = [of_service(ticket(1, "alpha one"), "  ПЕЧАТЬ "), of_service(at(ticket(2, "alpha two"), NEW), "Сеть")];
    let question = Question { service: "Печать".into(), ..ask("alpha") };
    assert_eq!(found(&question, &rows), [1, 2]);
}

#[test]
fn two_unnamed_services_are_not_the_same_service() {
    let rows = [ticket(1, "alpha one"), of_service(at(ticket(2, "alpha two"), NEW), "Сеть")];
    let question = Question { service: "  ".into(), ..ask("alpha") };
    assert_eq!(found(&question, &rows), [2, 1]);
}

#[test]
fn a_ticket_closed_without_an_answer_goes_lower() {
    let rows = [solved(at(ticket(1, "alpha one"), NEW), ""), ticket(2, "bravo two")];
    assert_eq!(found(&ask("alpha bravo"), &rows), [2, 1]);
}

/// Останется ли в ответе заявка 1, у которой `has` слов вопроса из `of`, — все слова одинаково редкие, каждое ещё в одной заявке не встречается:
/// тогда доля — ровно вес × `has` / `of`, а порог 0,3 показывает вес.
fn stays(has: usize, of: usize, row: impl Fn(&str) -> Row, service: &str) -> bool {
    let words: Vec<String> = (0..of).map(filler).collect();
    let mut rows = vec![row(&words[..has].join(" "))];
    rows.extend(words[has..].iter().enumerate().map(|(n, w)| solved(ticket(100 + n as i32, w), "")));
    let question = Question { service: service.into(), ..ask(&words.join(" ")) };
    found(&question, &rows).contains(&1)
}

#[test]
fn a_word_of_the_answer_weighs_four_tenths_of_a_title_word() {
    let answered = |words: &str| solved(ticket(1, "other"), words);
    assert!(stays(4, 5, answered, ""), "0,4 × 4/5 = 0,32");
    assert!(!stays(2, 3, answered, ""), "0,4 × 2/3 = 0,27");
}

#[test]
fn the_same_service_is_worth_a_quarter_more() {
    let printing = |words: &str| of_service(ticket(1, words), "Печать");
    assert!(stays(1, 4, printing, "Печать") && !stays(1, 4, printing, ""), "1,25 × 1/4 = 0,31, без сервиса — 0,25");
    assert!(!stays(2, 9, printing, "Печать"), "1,25 × 2/9 = 0,28");
}

#[test]
fn a_ticket_without_an_answer_is_worth_a_fifth_less() {
    let silent = |words: &str| solved(ticket(1, words), "");
    assert!(stays(2, 5, silent, ""), "0,8 × 2/5 = 0,32");
    assert!(!stays(4, 11, silent, ""), "0,8 × 4/11 = 0,29");
}

#[test]
fn a_rare_word_outweighs_a_frequent_one() {
    let mut rows = vec![at(ticket(1, "alpha one"), NEW), ticket(2, "bravo two"), at(ticket(3, "alpha xa"), MID), ticket(4, "alpha xb")];
    rows.extend((0..16).map(|n| ticket(100 + n, &format!("other{n}"))));
    assert_eq!(found(&ask("alpha bravo"), &rows), [2, 1, 3, 4]);
}

#[test]
fn words_of_solutions_count_in_how_frequent_a_word_is() {
    let mut rows = vec![at(ticket(1, "alpha one"), NEW), ticket(2, "bravo two")];
    rows.extend((0..3).map(|n| solved(ticket(100 + n, &format!("other{n}")), "alpha")));
    assert_eq!(found(&ask("alpha bravo"), &rows), [2], "«alpha» есть в четырёх решённых — слово частое");
}

#[test]
fn tickets_that_are_not_candidates_do_not_change_how_frequent_a_word_is() {
    let mut rows = vec![at(ticket(1, "alpha one"), NEW), ticket(2, "bravo two")];
    rows.extend((0..10).map(|n| Row { status: "Открыта".into(), ..ticket(100 + n, "alpha") }));
    rows.extend((0..10).map(|n| ticket(200 + n, "alpha")));
    rows.push(ticket(300, "alpha"));
    let question = Question { id: Some(300), open: (200..210).collect(), ..ask("alpha bravo") };
    assert_eq!(found(&question, &rows), [1, 2], "открытые, открытые на доске и сама карточка в счёте не участвуют");
}

/// Слово, которого в базе нет, доли убавляет — но не больше обычного слова названия, а не как самое редкое.
#[test]
fn a_title_word_that_no_solved_ticket_has_counts_as_an_average_one() {
    let rows = [ticket(1, "alpha one")];
    assert_eq!(found(&ask("alpha zulu yankee"), &rows), [1], "одно из трёх — 0,33");
    assert_eq!(found(&ask("alpha zulu yankee xray"), &rows), Vec::<i32>::new(), "одно из четырёх — 0,25");
}

/// Чужое слово описания в счёт названия не идёт.
#[test]
fn an_unknown_word_of_the_description_does_not_lower_the_share() {
    let rows = [ticket(1, "alpha one")];
    assert_eq!(found(&described("alpha zulu yankee", "xray"), &rows), [1]);
}

/// Кабинет, инвентарный номер: в базе такого нет — о деле он ничего не говорит.
#[test]
fn a_number_that_no_solved_ticket_has_does_not_count() {
    let rows = [ticket(1, "alpha one"), ticket(2, "bravo 104512")];
    assert_eq!(found(&ask("alpha 305 каб77 инв99107"), &rows), [1]);
    assert_eq!(found(&ask("alpha 104512"), &rows), [2, 1], "а который есть — слово как слово");
    assert_eq!(found(&described("305", "alpha"), &rows), Vec::<i32>::new(), "в названии одни чужие номера — сравнивать нечем");
}

/// Закрывающий статус может называться как угодно: в базу такую заявку положила сама выгрузка, и видно это по таблице.
#[test]
fn a_ticket_with_a_status_unknown_to_the_settings_is_solved_when_the_table_says_so() {
    let row = |id: i32, ended: bool| Row { status: "Решена".into(), ended, ..ticket(id, "alpha") };
    assert_eq!(found(&ask("alpha"), &[row(1, true)]), [1]);
    assert_eq!(found(&ask("alpha"), &[row(1, false)]), Vec::<i32>::new());
}

/// Почти так же подходят несколько — показана последняя, хоть счёт у старой чуть выше.
#[test]
fn of_almost_equal_tickets_with_the_same_title_the_latest_is_shown() {
    // третья — чтобы «delta» встречалось столько же раз, сколько слова названия
    let third = solved(ticket(3, "other"), "delta");
    let rows = [solved(ticket(1, "alpha bravo charlie"), "delta"), at(ticket(2, "alpha bravo charlie"), NEW), third];
    let got = similar(&described("alpha bravo charlie", "delta"), &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [2], "0,14 от веса одного слова из трёх — в пределах десятой доли");
}

/// …а из них — та, где есть ответ.
#[test]
fn of_almost_equal_tickets_with_the_same_title_the_answered_one_is_shown() {
    // без ответа ×0,8, тот же сервис ×1,25 — счёт как у второй
    let rows = [solved(of_service(at(ticket(1, "alpha"), NEW), "Печать"), ""), ticket(2, "alpha")];
    let question = Question { service: "Печать".into(), ..ask("alpha") };
    let got = similar(&question, &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [2]);
}

/// Одинаковые названия — одной строкой, но показана та, что подошла: «Ошибка» бывает о разном.
#[test]
fn of_tickets_with_the_same_title_the_one_that_fits_is_shown() {
    let mut rows = vec![of_service(solved(ticket(1, "alpha"), "отчёт исправлен"), "1С")];
    rows.extend((2..=6).map(|n| of_service(at(ticket(n, "alpha"), NEW), "Печать")));
    let question = Question { service: "1С".into(), ..described("alpha", "отчёт") };
    let got = similar(&question, &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [1], "подошла она, а не последняя с тем же названием");
    assert_eq!(got[0].repeats, 5);
}

#[test]
fn equal_scores_go_the_later_closed_first_and_then_the_larger_number() {
    let rows = [ticket(9, "alpha one"), at(ticket(3, "alpha two"), MID), at(ticket(5, "alpha three"), MID)];
    assert_eq!(found(&ask("alpha"), &rows), [5, 3, 9]);
}

// ---------- порог ----------

const SEVEN: &str = "alpha bravo charlie delta echo foxtrot golf";

#[test]
fn a_ticket_needs_at_least_three_tenths_of_the_title_weight() {
    let one = |id, word: &str| ticket(id, word);
    let three = [one(1, "alpha"), one(2, "bravo"), one(3, "charlie")];
    assert_eq!(found(&ask("alpha bravo charlie"), &three), [3, 2, 1], "треть названия — хватает");
    let four = [one(1, "alpha"), one(2, "bravo"), one(3, "charlie"), one(4, "delta")];
    assert_eq!(found(&ask("alpha bravo charlie delta"), &four), Vec::<i32>::new(), "четверть — мало");
    let sevenths = [ticket(1, "alpha bravo"), ticket(2, "charlie delta"), ticket(3, "echo foxtrot"), ticket(4, "golf")];
    assert_eq!(found(&ask(SEVEN), &sevenths), Vec::<i32>::new(), "две седьмых (0,286) — мало");
    let thirteen = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike";
    let rows = [
        ticket(1, "alpha bravo charlie delta"),
        ticket(2, "echo foxtrot golf hotel"),
        ticket(3, "india juliet kilo lima"),
        ticket(4, "mike"),
    ];
    assert_eq!(found(&ask(thirteen), &rows), [3, 2, 1], "четыре тринадцатых (0,308) — хватает");
}

#[test]
fn a_ticket_needs_at_least_four_tenths_of_the_best_score() {
    let rows = [ticket(1, SEVEN), ticket(2, "alpha bravo charlie"), ticket(3, "delta echo"), ticket(4, "foxtrot golf")];
    assert_eq!(found(&ask(SEVEN), &rows), [1, 2], "три седьмых лучшей (0,43) — остаётся");
    let eight = format!("{SEVEN} hotel");
    let rows =
        [ticket(1, &eight), ticket(2, "alpha bravo charlie"), ticket(3, "delta echo"), ticket(4, "foxtrot golf"), ticket(5, "hotel")];
    assert_eq!(found(&ask(&eight), &rows), [1], "три восьмых лучшей (0,375) — уходит, хотя доля названия хватает");
}

#[test]
fn the_same_service_adds_a_quarter_to_the_score() {
    let rows = [of_service(ticket(1, "alpha"), "Печать"), ticket(2, "bravo"), ticket(3, "charlie"), ticket(4, "delta")];
    let question = Question { service: "Печать".into(), ..ask("alpha bravo charlie delta") };
    assert_eq!(found(&question, &rows), [1], "0,25 × 1,25 = 0,31 — уже выше порога");
}

#[test]
fn no_answer_takes_a_fifth_off_the_score() {
    let rows = [ticket(1, "alpha"), ticket(2, "bravo"), solved(ticket(3, "charlie"), "")];
    assert_eq!(found(&ask("alpha bravo charlie"), &rows), [2, 1], "0,33 × 0,8 = 0,27 — ниже порога");
}

// ---------- одинаковые названия и не больше пяти ----------

#[test]
fn tickets_with_the_same_words_in_the_title_are_one_line_with_the_latest_solved_one() {
    let rows = [
        solved(ticket(1, "alpha bravo"), "first"),
        solved(at(ticket(2, "Bravo, ALPHA!"), MID), "second"),
        solved(at(ticket(3, "alpha bravo alpha"), NEW), ""),
    ];
    let got = similar(&ask("alpha bravo"), &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [2], "показана последняя из тех, где есть ответ");
    assert_eq!(got[0].repeats, 2);
    assert_eq!(got[0].solution, "second");
}

#[test]
fn among_the_same_titles_without_answers_the_latest_is_shown() {
    let rows = [solved(at(ticket(1, "alpha"), NEW), ""), solved(ticket(2, "alpha"), "")];
    let got = similar(&ask("alpha"), &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [1]);
    assert_eq!(got[0].repeats, 1);
}

#[test]
fn a_line_of_same_titles_stands_where_its_best_member_would() {
    let rows = [
        // счёт группе даёт старая того же сервиса — её и показывают, а не эту, хоть она и свежее
        at(ticket(1, "alpha bravo"), MID),
        of_service(ticket(2, "alpha bravo"), "Печать"),
        at(ticket(3, "alpha bravo delta"), NEW),
    ];
    let question = Question { service: "Печать".into(), ..ask("alpha bravo") };
    let got = similar(&question, &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [2, 3], "место группы — по лучшему счёту, показана та, что его дала");
    assert_eq!(got[0].repeats, 1);
}

#[test]
fn repeats_count_only_solved_candidates() {
    let rows = [
        ticket(1, "alpha"),
        ticket(2, "alpha"),
        Row { status: "Открыта".into(), ..ticket(3, "alpha") },
        ticket(4, "alpha"),
        ticket(5, "alpha"),
    ];
    let question = Question { id: Some(4), open: HashSet::from([5]), ..ask("alpha") };
    let got = similar(&question, &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [2]);
    assert_eq!(got[0].repeats, 1);
}

#[test]
fn repeats_count_also_the_tickets_beyond_the_sixty_that_are_read() {
    let rows: Vec<Row> = (1..=70).map(|n| ticket(n, "alpha")).collect();
    let got = similar(&ask("alpha"), &rows, &closed_names(), &no_files);
    assert_eq!(ids(&got), [70]);
    assert_eq!(got[0].repeats, 69);
}

#[test]
fn at_most_five_lines_the_best_first() {
    let mut rows: Vec<Row> = (1..=8).map(|n| ticket(n, &format!("alpha {}", filler(n as usize)))).collect();
    assert_eq!(found(&ask("alpha"), &rows), [8, 7, 6, 5, 4]);
    // сначала одинаковые складываются в строку, потом берутся пять строк
    rows.extend((20..30).map(|n| at(ticket(n, "alpha"), NEW)));
    assert_eq!(found(&ask("alpha"), &rows), [29, 8, 7, 6, 5]);
}

// ---------- какие файлы читаются ----------

/// Какие файлы спросили, по алфавиту.
fn read_files(rows: &[Row], question: &Question) -> Vec<String> {
    let asked = RefCell::new(Vec::new());
    similar(question, rows, &closed_names(), &|f| {
        asked.borrow_mut().push(f.to_string());
        None
    });
    let mut asked = asked.into_inner();
    asked.sort();
    asked
}

fn files_of<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Vec<String> {
    let mut files: Vec<String> = rows.into_iter().map(|r| r.file.clone()).collect();
    files.sort();
    files
}

#[test]
fn only_the_files_of_candidates_with_a_common_word_are_read() {
    let rows = [
        ticket(1, "alpha one"),
        solved(ticket(2, "zulu"), "alpha"),
        ticket(3, "other"),
        Row { status: "Открыта".into(), ..ticket(4, "alpha") },
        ticket(5, "alpha"),
    ];
    let question = Question { id: Some(5), ..ask("alpha") };
    assert_eq!(read_files(&rows, &question), files_of(&rows[..2]));
}

#[test]
fn only_the_files_of_the_best_sixty_are_read() {
    let strong: Vec<Row> = (0..60).map(|n| ticket(1 + n, &format!("alpha {}", filler(n as usize)))).collect();
    // слабые — только по ответу и свежее сильных: место им даёт лишь счёт
    let weak = (0..10).map(|n| solved(at(ticket(100 + n, &format!("weak{n}")), NEW), "alpha"));
    let mut rows: Vec<Row> = weak.collect();
    rows.extend(strong.iter().cloned());
    assert_eq!(read_files(&rows, &ask("alpha")), files_of(&strong));
}

#[test]
fn sixty_files_are_read_when_there_are_that_many_candidates() {
    let rows: Vec<Row> = (0..61).map(|n| ticket(1 + n, &format!("alpha {}", filler(n as usize)))).collect();
    assert_eq!(read_files(&rows, &ask("alpha")).len(), 60);
}

// ---------- база в папке ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-similar-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn look_reads_the_table_and_the_files_of_a_real_export() {
    let dir = Tmp::new();
    let month = dir.0.join(TICKETS_FOLDER).join("2026-10");
    fs::create_dir_all(&month).unwrap();
    let exported = DateTime::parse_from_rfc3339("2026-12-01T10:00:00+03:00").unwrap();
    for (id, description, day) in [(1, "bravo", "01"), (2, "nothing", "02")] {
        let closed = DateTime::parse_from_rfc3339(&format!("2026-10-{day}T10:00:00+03:00")).unwrap();
        let found = Found {
            id,
            name: format!("alpha {}", filler(id as usize)),
            status: "Закрыта".into(),
            description: Some(description.into()),
            created: Some(closed),
            extra: Some(Extra { closed: Some(closed), ..Extra::default() }),
            ..Found::default()
        };
        let events =
            [Event { author: "Мастер".into(), status: "Закрыта".into(), comment: Some("ok".into()), ..Event::default() }];
        let text = format(&found, &events, "https://is.example", &exported, false, &Context::default());
        fs::write(month.join(format!("{id} — t.md")), text).unwrap();
    }
    let months = months_on_disk(&dir.0.join(TICKETS_FOLDER)).unwrap();
    assert_eq!(table::write(&dir.0, &[], &months, &|| false, &|_| {}).unwrap(), "");
    // свежее вторая, но описание первой совпало с описанием вопроса
    let got = look(&dir.0, &described("alpha", "bravo"), &closed_names()).expect("база в папке есть");
    assert_eq!(ids(&got), [1, 2]);
    assert_eq!(got[0].file, "tickets/2026-10/1 — t.md");
    assert_eq!(got[0].closed, "01.10.2026");
    let empty = Tmp::new();
    assert_eq!(look(&empty.0, &ask("alpha"), &closed_names()), None, "нет таблицы — нет базы");
}

// ---------- образец ----------

fn fields(table: &'static str, count: usize) -> Vec<Vec<&'static str>> {
    table
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('|').collect();
            assert_eq!(f.len(), count, "полей в строке «{l}»");
            f
        })
        .collect()
}

/// Слова, что есть в описании чего угодно.
const CHATTER: &str = "кабинет телефон компьютер сообщение окно работа вопрос отдел сегодня вчера утром коллеги проблема ошибка появляется \
                       нужно срочно можно посмотреть ответ программа экран кнопка сотрудник документ система включить выбрать открыть снова сделать";

/// Описание с двенадцатью такими словами, у каждой заявки своими.
/// Хвосты названий, каких в базе нет: фамилии, кабинеты, номера.
const TAILS: [&str; 6] = ["Петрова инв 104512", "Сидоренко", "каб 1105", "Кузнецова А.В. 2 этаж", "#48213", "Рыбаков инв 99107 каб 77"];

fn chatty(description: &str, n: usize) -> String {
    let words: Vec<&str> = CHATTER.split_whitespace().collect();
    (0..12).fold(description.to_string(), |text, j| format!("{text} {}", words[(n * 7 + j * 5) % words.len()]))
}

/// Тема вопроса («-» — ни о чём), что спросили, темы и названия показанных.
type Answered = (&'static str, &'static str, Vec<(&'static str, String)>);

/// Ответы на вопросы образца. `chat` — описания с болтовнёй.
fn sample(chat: bool, tails: bool) -> Vec<Answered> {
    let solved = fields(include_str!("similar/solved.tsv"), 5);
    let asked = fields(include_str!("similar/asked.tsv"), 4);
    assert!(asked.len() >= 40 && solved.len() >= 90, "образец прочитан не весь: {} и {}", asked.len(), solved.len());
    let said = |text: &str, n: usize| if chat { chatty(text, n) } else { text.to_string() };
    let (mut rows, mut files, mut topics) = (Vec::new(), HashMap::new(), HashMap::new());
    for (n, s) in solved.iter().enumerate() {
        let id = 1000 + n as i32;
        let closed = format!("2026-{:02}-{:02}T10:00:00+03:00", 1 + n / 28, 1 + n % 28);
        let row = Row { solution: s[4].into(), closed, ..of_service(ticket(id, s[1]), s[2]) };
        files.insert(row.file.clone(), file_text(id, s[1], &said(s[3], n)));
        topics.insert(id, s[0]);
        rows.push(row);
    }
    let answer = |(n, q): (usize, &Vec<&'static str>)| {
        // у вопросов слова свои: сдвиг на 9 — не то же, что у заявки с тем же номером
        let title = if tails { format!("{} {}", q[1], TAILS[n % TAILS.len()]) } else { q[1].to_string() };
        let question = Question { service: q[2].into(), ..described(&title, &said(q[3], n + 9)) };
        let got = similar(&question, &rows, &closed_names(), &|f| files.get(f).cloned());
        (q[0], q[1], got.iter().map(|s| (topics[&s.id], s.title.clone())).collect())
    };
    asked.iter().enumerate().map(answer).collect()
}

/// У каких вопросов первая — не своей темы.
fn led_astray(answers: &[Answered]) -> Vec<String> {
    let wrong = answers.iter().filter(|(topic, _, got)| *topic != "-" && got.first().is_none_or(|(t, _)| t != topic));
    wrong.map(|(topic, asked, got)| format!("{topic} «{asked}»: {got:?}")).collect()
}

/// Что показано на вопросы ни о чём.
fn stray(answers: &[Answered]) -> Vec<String> {
    let lines = answers.iter().filter(|a| a.0 == "-").flat_map(|(_, asked, got)| got.iter().map(move |g| format!("«{asked}»: {g:?}")));
    lines.collect()
}

#[test]
fn on_the_sample_base_every_question_gets_its_topic_first_and_a_stray_one_gets_nothing() {
    let answers = sample(false, false);
    assert_eq!(led_astray(&answers), Vec::<String>::new());
    assert_eq!(stray(&answers), Vec::<String>::new());
}

/// Слово, что есть в описании каждой второй заявки, а в названиях не встречается, — не редкое: общие «кабинет» и «сообщение» не делают
/// заявки похожими.
#[test]
fn words_common_to_all_descriptions_do_not_make_tickets_alike() {
    let answers = sample(true, false);
    // замер до кода (docs/HISTORY.md, 1.6.0): с болтовнёй верных первых 36–38 из 38; без поправки на частые слова — хуже
    let astray = led_astray(&answers);
    assert!(astray.len() <= 2, "первая не своей темы у {}: {astray:#?}", astray.len());
    let stray = stray(&answers);
    assert!(stray.len() <= 3, "на вопросы ни о чём показано {}: {stray:#?}", stray.len());
}

/// «Не печатает принтер Петрова инв 104512»: имя и номер не мешают найти «Не печатает принтер».
#[test]
fn names_and_numbers_in_the_title_do_not_hide_the_answer() {
    let answers = sample(false, true);
    assert_eq!(led_astray(&answers), Vec::<String>::new());
    assert_eq!(stray(&answers), Vec::<String>::new());
}

/// Насколько часто слово в описаниях, видно по тридцати заявкам вразброс — не по лучшим: те похожи на вопрос, и слова по делу
/// выглядели бы частыми. Описание вопроса пусто — читать их незачем.
#[test]
fn thirty_files_spread_over_the_base_tell_how_common_a_word_of_the_description_is() {
    let rows: Vec<Row> = (0..300).map(|n| ticket(1 + n, &format!("other{n}"))).chain([ticket(900, "alpha")]).collect();
    assert_eq!(read_files(&rows, &ask("alpha")), files_of([&rows[300]]));
    let read = read_files(&rows, &described("alpha", "bravo"));
    assert_eq!(read.len(), 31, "похожая и тридцать вразброс, каждая — раз");
    let numbers: Vec<i32> = rows.iter().filter(|r| read.contains(&r.file) && r.id < 900).map(|r| r.id).collect();
    assert!(numbers.windows(2).all(|w| (8..=12).contains(&(w[1] - w[0]))), "по всей базе ровно: {numbers:?}");
}
