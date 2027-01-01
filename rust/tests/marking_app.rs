//! Раздел «Маркировка» в карточке (1.16.0, карточка М2; docs/HISTORY.md, проверки 7, 8, 10): что делает программа. Главное: сама она не спрашивает
//! никогда, одно нажатие — один вопрос, и второй не начинается, пока идёт первый; ответ ложится к своей карточке и никуда больше, что бы за это
//! время ни случилось; сам ответ и пароль не попадают ни в файл, ни в журнал, ни на экран; заметка — одна на каждый новый ответ и ни одной на
//! ошибку. Доска — `common/marking_kit.rs`, сервер маркировки (свой, не Интрасервис) — `common/marking_server.rs`; там же имена, по которым раздел
//! находят. Вид — `marking_look.rs`, настройки — `settings_marking.rs`, номера, запрос и сводка без окна — `marking.rs`.
//!
//! Как в `paste_app.rs`: один процесс — одно окно, сценарии по очереди, упавшие названы в конце все.

#[path = "common/marking_kit.rs"]
mod bench;
mod common;
#[path = "common/paste_kit.rs"]
mod desk;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/marking_server.rs"]
mod marks;
#[path = "common/finder_world.rs"]
mod world;

use bench::{ASKING, Bench, FAILED, HEAD, apply, bench, bench_with, card, foreign};
use common::window::Jobs;
use desk::{A, B, OWN, PAUSE, none_of, note, pass_time, run, update};
use marks::{
    CANNOT_OPEN, LOGIN, NO_SUCH, ORDER, OTHER, PASSWORD, PASSWORD_WORD, PATH, RAW, THIRD, basic, code, data, locked, pack, question, sent,
};
use serde_json::{Value, json};
use slint::platform::{Key, WindowEvent};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use ticketboard::app::PANEL_PAUSE;
use ticketboard::board::{Date, now};
use world::card_key;

/// Заявка с двумя заказами и упаковкой и ещё одна — о том же первом заказе.
fn two(name: &str, jobs: &Jobs) -> Bench {
    bench(name, jobs, two_cards())
}

fn two_cards() -> Vec<Value> {
    vec![
        card(A, &format!("Не приходит {ORDER}, а с ним {OTHER}; упаковка {}", pack(1))),
        card(B, &format!("Тот же {ORDER}, упаковка {}", pack(2))),
    ]
}

/// Ответ о заказе: две упаковки (вторая и третья) по коду.
fn two_packs() -> String {
    data(ORDER, &[(pack(2), vec![code(1)]), (pack(3), vec![code(2)])])
}

/// Первая строка сводки.
fn first(order: &str, goods: usize, packs: usize, codes: usize) -> String {
    format!("{order}: артикулов {goods}, упаковок {packs}, кодов {codes}")
}

fn words(order: &str) -> String {
    format!("{order}: {NO_SUCH}")
}

fn list(numbers: &[&str]) -> Vec<String> {
    numbers.iter().map(|n| n.to_string()).collect()
}

// ---------- 7. что в разделе ----------

fn the_numbers_of_a_ticket_are_rows(jobs: &Jobs) {
    let packs: Vec<String> = (1..=42).map(pack).collect();
    let codes: Vec<String> = (1..=12).map(code).collect();
    let text = format!("{}\n{ORDER}, {OTHER} и {THIRD}\n{}\n{ORDER}", codes.join("\n"), packs.join(" "));
    let b = bench("ma-rows", jobs, vec![card(A, &text)]);
    b.open(A);
    let mut want = list(&[ORDER, OTHER, THIRD]);
    want.extend(packs[..5].iter().cloned());
    assert_eq!(b.rows(), want, "заказы, за ними пять упаковок; коды и остальные упаковки — без «Спросить», повторов нет");
    assert_eq!(b.free(), want, "спросить можно о любом");
    let mut wrong = Vec::new();
    for line in ["и ещё 37 упаковок — найдутся в ответе о заказе", "Кодов в заявке: 12 — найдутся в ответе о заказе или упаковке"]
    {
        if b.lines(line) != 1 {
            wrong.push(format!("нет строки «{line}»"));
        }
    }
    wrong.extend(want.iter().filter(|n| !b.has(n)).map(|n| format!("номера {n} в разделе не прочесть")));
    if b.has(ASKING) || b.has("спрошено") {
        wrong.push(format!("ещё не спрашивали, а в разделе: {}", b.section()));
    }
    none_of(wrong);
    assert_eq!(b.marks.counts(), (0, 0), "открыли карточку — систему маркировки не спросили");
}

/// До пяти упаковок — все строками; о шестой уже словами, и число согласовано.
fn the_packages_beyond_five_are_counted(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let more = |rest: &str| Some(format!("и ещё {rest} в ответе о заказе"));
    let cases = [
        (5, None),
        (6, more("1 упаковка — найдётся")),
        (7, more("2 упаковки — найдутся")),
        (16, more("11 упаковок — найдутся")),
        (26, more("21 упаковка — найдётся")),
    ];
    for (count, rest) in cases {
        let packs: Vec<String> = (1..=count).map(pack).collect();
        let b = bench("ma-five", jobs, vec![card(A, &format!("{ORDER} {}", packs.join(" ")))]);
        b.open(A);
        if b.rows().len() != 1 + count.min(5) {
            wrong.push(format!("{count} упаковок: строк {:?}", b.rows()));
        }
        match rest {
            None if b.has("и ещё") => wrong.push(format!("{count} упаковок: лишние слова — {}", b.section())),
            Some(words) if b.lines(&words) != 1 => wrong.push(format!("{count} упаковок: нет «{words}» — {}", b.section())),
            _ => {}
        }
        if b.has("Кодов в заявке") {
            wrong.push(format!("{count} упаковок: кодов в заявке нет, а сказано — {}", b.section()));
        }
    }
    none_of(wrong);
}

/// Все упаковки — по кнопке: без заказа в заявке спросить можно только о них, а с заказом нужная бывает и не из него.
fn all_the_packages_are_shown_on_request(jobs: &Jobs) {
    const ALL: &str = "Показать все";
    let packs: Vec<String> = (1..=7).map(pack).collect();
    let mut wrong = Vec::new();
    for (what, head, rest) in
        [("без заказа", "Не едут", "и ещё 2 упаковки"), ("с заказом", ORDER, "и ещё 2 упаковки — найдутся в ответе о заказе")]
    {
        let b = bench("ma-all", jobs, vec![card(A, &format!("{head} {}", packs.join(" "))), card(B, &packs[..5].join(" "))]);
        b.open(B);
        if !look::find(b.w(), ALL, look::Role::Button).is_empty() {
            wrong.push(format!("{what}: пять упаковок видны все, а кнопка «{ALL}» есть"));
        }
        b.open(A);
        let orders = usize::from(head == ORDER);
        if b.rows().len() != orders + 5 || b.lines(rest) != 1 {
            wrong.push(format!("{what}: строк {}, нет «{rest}» — {}", b.rows().len(), b.section()));
        }
        let (x, y) = look::place(b.w(), ALL, look::Role::Button).centre();
        look::click_at(b.window(), x, y);
        if b.rows()[orders..] != packs[..] || b.has("и ещё") || !look::find(b.w(), ALL, look::Role::Button).is_empty() {
            wrong.push(format!("{what}: нажали «{ALL}» — строки {:?}\n{}", b.rows(), b.section()));
        }
        // ответ — под своей строкой, даже когда «Показать все» нажали уже в другой карточке: упаковка с ответом видна всегда
        b.ask(&packs[6]);
        if b.rows().len() != orders + 7 || b.marks.bodies() != [question(&packs[6], "")] {
            wrong.push(format!("{what}: спросили о седьмой — строк {}, ушло {:?}", b.rows().len(), b.marks.bodies()));
        }
        b.open(B);
        b.w().invoke_show_all_packages();
        b.open(A);
        let few: Vec<String> = [&packs[..5], &packs[6..]].concat();
        if b.rows()[orders..] != few[..] || !b.has("и ещё 1 упаковка") || !b.has(NO_SUCH) {
            wrong.push(format!("{what}: вернулись — строки {:?}\n{}", b.rows(), b.section()));
        }
    }
    none_of(wrong);
}

/// Образец номера в словах сервера («проверьте номер (АБ000000-…)») становится заметкой — но не строкой «Спросить».
fn a_sample_in_the_answer_is_not_a_row(jobs: &Jobs) {
    let b = two("ma-sample", jobs);
    b.open(A);
    let rows = b.rows();
    b.marks.say(400, format!("Нет документа. Проверьте номер (АБ000000-ПРИХОД-26 или 00{}1a)", "0".repeat(20 + 1)));
    b.ask(ORDER);
    assert!(b.noted(A).first().is_some_and(|text| text.contains("АБ000000-ПРИХОД-26")), "проверка сама: слова в заметке {:?}", b.noted(A));
    assert_eq!(b.rows(), rows, "новых строк нет");
}

fn codes_alone_ask_for_a_number(jobs: &Jobs) {
    let codes: Vec<String> = (1..=12).map(code).collect();
    let b = bench("ma-codes", jobs, vec![card(A, &codes.join("\n"))]);
    b.open(A);
    let alone = "Кодов в заявке: 12. Спросить можно о заказе или упаковке — впишите номер в заметку.";
    assert_eq!((b.lines(HEAD), b.lines(alone), b.rows()), (1, 1, vec![]), "только коды: раздел есть, спрашивать не о чем: {}", b.section());
    // послушались: номер в заметке — и строка появилась
    b.w().invoke_add_note(format!("это {ORDER}").into());
    update();
    assert_eq!(b.rows(), [ORDER]);
    assert_eq!((b.lines(alone), b.has("Кодов в заявке: 12 — найдутся")), (0, true), "и слова уже другие: {}", b.section());
}

/// Переписка заявки на сервере: записи с этими словами, свежие сверху; «внутренние» — через одну.
fn talk(b: &Bench, n: i32, records: &[&str]) {
    let all = records.iter().enumerate().map(|(i, text)| {
        json!({"Comments": text, "IsPublic": i % 2 == 0, "Date": format!("2026-10-02T14:{:02}:00", 59 - i), "EditorId": 1, "Editor": "Иванов Иван", "StatusId": 31})
    });
    let count = records.len();
    let life = json!({"TaskLifetimes": all.collect::<Vec<_>>(), "Statuses": [{"Id": 31, "Name": "Открыта"}],
        "Paginator": {"Count": count, "Page": 1, "PageCount": 1}});
    b.e.world.lives.lock().unwrap().insert(n, life.to_string());
}

/// Прочесть переписку открытой карточки (⟳ у её заголовка).
#[track_caller]
fn read_talk(b: &Bench, n: usize) {
    b.w().invoke_refresh_comments();
    b.e.wait("переписка прочитана", || slint::Model::row_count(&b.w().get_comments()) == n);
}

fn numbers_are_looked_for_in_every_text_of_the_card(jobs: &Jobs) {
    let mut titled = card(A, "ничего");
    titled["Title"] = format!("Принять {ORDER}").into();
    let mut noted = card(B, "ничего");
    noted["Notes"] = json!([note(1, "свежая, без номера", &[]), note(2, &format!("звонили про {OTHER}"), &[])]);
    let b = bench("ma-where", jobs, vec![titled, noted, card(903, "ничего"), card(904, "ничего")]);
    // в переписке — как её шлёт сервер: html, знаки кодами; вторая запись внутренняя
    let coded = code(7).replace("xYz+b%", "x<z&b\"");
    let html = coded.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    talk(
        &b,
        903,
        &[
            "<p>Добрый день!</p>",
            &format!("<p>заказ <b>{THIRD}</b></p>"),
            &format!("<p>упаковка {}</p>", pack(4)),
            &format!("<p>{html}</p>"),
        ],
    );
    let mut wrong = Vec::new();
    let mut check = |what: &str, want: Vec<String>, b: &Bench| {
        if b.rows() != want {
            wrong.push(format!("{what}: строки {:?}, а ждали {want:?}", b.rows()));
        }
    };
    b.open(A);
    check("название", list(&[ORDER]), &b);
    b.open(B);
    check("вторая по счёту заметка", list(&[OTHER]), &b);
    b.open(903);
    check("переписка ещё не прочитана", vec![], &b);
    read_talk(&b, 4);
    check("прочитанная переписка", vec![THIRD.into(), pack(4)], &b);
    let one_code = b.has("Кодов в заявке: 1");
    b.open(904);
    check("в другой карточке чужой переписки нет", vec![], &b);
    if !one_code {
        wrong.push("код, записанный в html, не найден".into());
    }
    none_of(wrong);
    assert_eq!(b.marks.counts(), (0, 0));
}

/// Название, описание, заметки, переписка — в этом порядке; номер, названный везде, — одной строкой; соседние тексты в один номер не склеены.
fn one_number_is_one_row(jobs: &Jobs) {
    let mut c = card(A, &format!("-ПРИХОД-26 {ORDER} и {OTHER}"));
    c["Title"] = format!("{THIRD} ЖЖ777777").into();
    c["Notes"] = json!([note(1, &format!("{} {ORDER}", pack(5)), &[])]);
    let b = bench("ma-once", jobs, vec![c]);
    talk(&b, A, &[&format!("{OTHER}, {ORDER}, ДЕ000789-ПРИХОД-26, {} {}", pack(5), pack(6))]);
    b.open(A);
    read_talk(&b, 1);
    assert_eq!(b.rows(), [THIRD, ORDER, OTHER, "ДЕ000789-ПРИХОД-26", &pack(5), &pack(6)]);
}

/// Раздел считается заново от каждой правки — и ни одной не нужен запрос.
fn the_rows_follow_the_card(jobs: &Jobs) {
    let b = bench("ma-follow", jobs, vec![card(A, "ничего"), card(B, OTHER)]);
    b.open(A);
    let before = b.e.paths().len();
    let mut wrong = Vec::new();
    let mut check = |what: &str, want: &[&str]| {
        update();
        if b.rows() != want {
            wrong.push(format!("{what}: строки {:?}, а ждали {want:?}", b.rows()));
        }
        if b.lines(HEAD) != usize::from(!want.is_empty()) {
            wrong.push(format!("{what}: слов «{HEAD}» — {}", b.lines(HEAD)));
        }
    };
    check("номеров нет", &[]);
    b.w().invoke_edit_description(format!("вот {ORDER}").into());
    check("вписали в описание", &[ORDER]);
    b.w().invoke_edit_title(format!("{THIRD} не едет").into());
    check("и в название", &[THIRD, ORDER]);
    b.w().invoke_add_note(OTHER.into());
    check("и в заметку", &[THIRD, ORDER, OTHER]);
    let id = b.notes(A).first().map(|n| n.id.clone()).unwrap_or_default();
    b.w().invoke_delete_note(id.as_str().into());
    check("заметку удалили", &[THIRD, ORDER]);
    b.w().invoke_edit_description("".into());
    check("описание стёрли", &[THIRD]);
    b.w().invoke_edit_title("не едет".into());
    check("и название поправили", &[]);
    b.open(B);
    check("открыли другую", &[OTHER]);
    b.open(A);
    check("и вернулись", &[]);
    none_of(wrong);
    b.e.fence();
    assert_eq!((b.marks.counts(), b.e.paths().len()), ((0, 0), before), "ни систему маркировки, ни Интрасервис не спросили");
}

/// Раздела нет без адреса, логина или пароля, на доске только для чтения, в своём режиме, у карточки без номера и без номеров в тексте.
fn where_there_is_no_section(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let own = || json!({"Id": card_key(OWN), "Title": format!("Своё дело: {ORDER}"), "Status": "InProgress"});
    let cases: [(&str, Value, bool, i32, bool); 8] = [
        ("проверка сама: всё есть", json!({}), true, A, true),
        ("нет адреса", json!({"MarkingUrl": ""}), true, A, false),
        ("нет логина", json!({"MarkingLogin": ""}), true, A, false),
        ("нет пароля", json!({"MarkingPasswordProtected": ""}), true, A, false),
        ("свой режим", json!({"UseIntraservice": false}), true, A, false),
        ("доска только для чтения", json!({}), false, A, false),
        ("карточка без номера", json!({}), true, OWN, false),
        ("номеров в карточке нет", json!({}), true, B, false),
    ];
    for (what, settings, owner, open, there) in cases {
        let mut cards = two_cards();
        cards[1]["Description"] = "Не печатает".into();
        cards.push(own());
        let b = bench_with("ma-none", jobs, cards, settings, owner);
        b.open(open);
        let seen = !look::find(b.w(), HEAD, look::Role::Text).is_empty();
        if (seen, !b.rows().is_empty()) != (there, there) {
            wrong.push(format!("{what}: слово «{HEAD}» — {seen}, строки {:?}", b.rows()));
        }
        if b.marks.counts() != (0, 0) {
            wrong.push(format!("{what}: спросили — {:?}", b.marks.bodies()));
        }
    }
    none_of(wrong);
}

fn the_section_comes_and_goes_with_the_settings(jobs: &Jobs) {
    let b = two("ma-live", jobs);
    b.open(A);
    let url = b.marks.url.clone();
    let mut wrong = Vec::new();
    let mut check = |what: &str, there: bool| {
        if b.rows().is_empty() == there {
            wrong.push(format!("{what}: строки {:?}", b.rows()));
        }
    };
    check("настроено", true);
    apply(&b, |s| s.use_intraservice = false);
    check("перешли в свой режим", false);
    apply(&b, |s| s.use_intraservice = true);
    check("вернулись", true);
    apply(&b, |s| s.marking_url.clear());
    check("адрес стёрли", false);
    apply(&b, |s| s.marking_url = url.clone());
    check("адрес вписали", true);
    none_of(wrong);
    assert_eq!(b.marks.counts(), (0, 0), "настройки сохраняли пять раз — не спросили ни разу");
}

// ---------- 7. вопрос ----------

fn one_press_is_one_question(jobs: &Jobs) {
    let b = two("ma-ask", jobs);
    b.open(A);
    b.e.fence();
    let intraservice = b.e.paths().len();
    b.marks.say(200, data(ORDER, &[(pack(1), vec![code(1), code(2)]), (pack(3), vec![code(3)])]));
    let pressed = now();
    b.ask(ORDER);
    let answered = now();
    assert_eq!(b.marks.counts(), (1, 1), "одно нажатие — одно соединение и один запрос");
    let got = b.marks.requests().remove(0);
    assert_eq!(got.body, question("", ORDER));
    assert!(got.line().starts_with(&format!("POST {PATH} ")), "{}", got.line());
    assert_eq!(got.header("Authorization"), basic(LOGIN, PASSWORD), "вход — своей парой логина и пароля, а не паролем Интрасервиса");
    let mut wrong = Vec::new();
    for line in [first(ORDER, 2, 2, 3), format!("Упаковка {} — есть, внутри упаковок 0, кодов 2", pack(1))]
    {
        if b.lines(&line) != 1 {
            wrong.push(format!("в разделе нет строки «{line}»"));
        }
    }
    let times = [pressed, answered].map(|t| format!("спрошено {}", t.format("%H:%M")));
    if !times.iter().any(|t| b.has(t)) {
        wrong.push(format!("в разделе нет «{}»", times[0]));
    }
    if b.has(&format!("{OTHER}: ")) {
        wrong.push("ответ есть и у того, о чём не спрашивали".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}\nраздел:\n{}", b.section());

    // об упаковке — своим полем; прежний ответ остаётся на месте
    b.marks.say(200, data(ORDER, &[(pack(1), vec![code(1), code(2)])]));
    b.ask(&pack(1));
    assert_eq!(b.marks.counts(), (2, 2));
    assert_eq!(b.marks.bodies()[1], question(&pack(1), ""));
    let both = [first(ORDER, 2, 2, 3), format!("Упаковка {}: упаковок 0, кодов 2", pack(1))].map(|line| b.lines(&line));
    assert_eq!(both, [1, 1], "спрошенное хранится, пока о том же номере не спросят снова:\n{}", b.section());
    b.e.fence();
    assert_eq!(b.e.paths().len(), intraservice, "Интрасервис о вопросах не узнал");
}

/// Код из двадцати знаков серии: на экране и в заметке — коротко. До исправления правила кодов (карточка M1, CORRECTION) красная.
fn a_code_of_the_ticket_is_named_shortly(jobs: &Jobs) {
    let b = bench("ma-code", jobs, vec![card(A, &format!("{ORDER}: {} и {}", code(1), code(2)))]);
    b.open(A);
    b.marks.say(200, data(ORDER, &[(pack(1), vec![code(1)])]));
    b.ask(ORDER);
    let want = [first(ORDER, 1, 1, 1), format!("Код {}…1001 — есть", marks::gtin(1)), format!("Код {}…1002 — нет", marks::gtin(2))];
    assert_eq!(b.noted(A), [want.join("\n")]);
    assert_eq!(want.each_ref().map(|line| b.lines(line)), [1, 1, 1], "{}", b.section());
}

/// Пока идёт вопрос: своя строка говорит об этом, остальные не нажать ничем, и ничего второго не уходит.
fn while_it_runs_nothing_else_is_asked(jobs: &Jobs) {
    let b = two("ma-busy", jobs);
    b.open(A);
    let at = b.button(ORDER).centre();
    b.ask_and_hold(ORDER);
    let mut wrong = Vec::new();
    if b.section().matches(ASKING).count() != 1 {
        wrong.push(format!("«{ASKING}» должно быть у одной строки:\n{}", b.section()));
    }
    let same_line = |b: &Bench| {
        let all = b.words();
        let row = all.iter().find(|(text, _)| text == ORDER).map(|(_, r)| *r);
        all.iter().any(|(text, r)| text.contains(ASKING) && row.is_some_and(|row| r.centre().1 >= row.y && r.y < row.bottom() + 24.0))
    };
    if !same_line(&b) {
        wrong.push(format!("«{ASKING}» не у строки {ORDER}: {:?}", b.words()));
    }
    let rows = b.rows();
    if !b.free().is_empty() || !rows.contains(&OTHER.to_string()) || !rows.contains(&pack(1)) {
        wrong.push(format!("остальные строки на месте, но нажать нельзя ни одну: {:?}", b.buttons_of()));
    }
    // второе нажатие, двойной щелчок, чтец экрана, соседняя строка, другая карточка
    let click = |(x, y): (f32, f32)| look::click_at(b.window(), x, y);
    click(at);
    look::double_click(b.window(), at.0, at.1);
    let by_reader = |b: &Bench| {
        for number in b.rows() {
            look::one(b.w(), &format!("Спросить: {number}"), look::Role::Button).invoke_accessible_default_action();
        }
    };
    by_reader(&b);
    click(b.button(OTHER).centre());
    b.open(B);
    if !b.free().is_empty() || b.rows() != [ORDER.to_string(), pack(2)] {
        wrong.push(format!("вопрос один на всю программу — в другой карточке тоже не нажать: {:?}", b.buttons_of()));
    }
    if b.has(ASKING) {
        wrong.push("о том же заказе спросили из другой карточки, а «спрашиваю…» стоит и здесь".into());
    }
    click(b.button(ORDER).centre());
    by_reader(&b);
    if b.marks.counts() != (1, 1) {
        wrong.push(format!("пока шёл первый вопрос, ушли ещё: {:?}", b.marks.bodies()));
    }
    b.marks.release();
    b.answered();
    if b.free() != b.rows() || b.marks.counts() != (1, 1) {
        wrong.push(format!("после ответа строки свободны, а отложенных вопросов нет: {:?}, {:?}", b.buttons_of(), b.marks.counts()));
    }
    none_of(wrong);
    b.ask(ORDER);
    assert_eq!(b.marks.counts(), (2, 2), "и спросить можно снова — уже из другой карточки");
}

/// Ответ бывает быстрее человека: вторая половина двойного щелчка застаёт строку уже свободной.
fn a_double_click_with_a_quick_answer_asks_once(jobs: &Jobs) {
    let b = two("ma-double", jobs);
    b.open(A);
    b.rest();
    let (x, y) = b.button(ORDER).centre();
    look::click_at(b.window(), x, y);
    b.settled();
    pass_time(200);
    look::click_at(b.window(), x, y);
    b.settled();
    assert_eq!(b.marks.counts(), (1, 1), "двойной щелчок — один вопрос, даже если ответ пришёл между щелчками");
    b.ask(ORDER);
    assert_eq!(b.marks.counts(), (2, 2), "а нажатие секундой позже — новый вопрос");
}

/// Клавишу держат: Windows повторяет её и после ответа.
fn a_held_key_asks_once(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for (name, key) in [("Enter", slint::SharedString::from(Key::Return)), ("пробел", " ".into())] {
        let b = two("ma-held", jobs);
        b.open(A);
        b.size(1280, 1200); // до кнопки идут по картинкам: большая рисуется долго
        b.focus_board();
        if !b.tab_to(ORDER) {
            wrong.push(format!("{name}: до «Спросить» не дойти по Tab"));
            continue;
        }
        b.rest();
        b.marks.hold();
        let send = |event| {
            b.window().dispatch_event(event);
            update();
        };
        let repeat = || (0..10).for_each(|_| send(WindowEvent::KeyPressRepeated { text: key.clone() }));
        send(WindowEvent::KeyPressed { text: key.clone() });
        if !b.marks.reached(1) {
            wrong.push(format!("{name}: с клавиатуры не спросить"));
            continue;
        }
        repeat();
        b.marks.release();
        b.answered();
        b.rest();
        repeat();
        send(WindowEvent::KeyReleased { text: key.clone() });
        b.answered();
        if b.marks.counts() != (1, 1) {
            wrong.push(format!("{name} держали — вопросов {}", b.marks.counts().1));
        }
    }
    none_of(wrong);
}

fn the_seconds_run(jobs: &Jobs) {
    let b = two("ma-seconds", jobs);
    b.open(A);
    b.marks.hold();
    b.rest();
    let before = Instant::now();
    b.press_on(ORDER);
    let after = Instant::now();
    assert!(b.has(ASKING), "сразу после нажатия — «{ASKING}»: {}", b.section());
    // окно было занято две секунды: таймер сработает один раз, а прошло — две
    std::thread::sleep(Duration::from_millis(2_100));
    let least = after.elapsed().as_secs();
    pass_time(1_000);
    let shown = b.seconds();
    let most = before.elapsed().as_secs();
    assert!(shown.is_some_and(|s| least <= s && s <= most), "секунды — от нажатия: {shown:?}, а прошло от {least} до {most}");
    // и идут дальше сами, в том числе когда карточку закрыли и открыли
    b.open(B);
    std::thread::sleep(Duration::from_millis(1_100));
    let least = after.elapsed().as_secs();
    pass_time(1_000);
    b.open(A);
    let (shown, most) = (b.seconds(), before.elapsed().as_secs());
    assert!(shown.is_some_and(|s| least <= s && s <= most), "вернулись к карточке: {shown:?}, а прошло от {least} до {most}");
    b.marks.release();
    b.answered();
    let section = b.section();
    pass_time(5_000);
    assert_eq!(b.section(), section, "ответ пришёл — счёт кончился");
}

/// Сама программа не спрашивает никогда. После всего — одно нажатие: до сервера дошло оно одно.
fn nothing_is_asked_by_itself(jobs: &Jobs) {
    let b = bench_with("ma-self", jobs, two_cards(), json!({"KnowledgeOpenTickets": true, "AutoExportClosed": true}), true);
    let mut wrong = Vec::new();
    let mut check = |what: &str, b: &Bench| {
        update();
        if b.marks.counts() != (0, 0) && wrong.is_empty() {
            wrong.push(format!("{what}: спросили — {:?}", b.marks.bodies()));
        }
    };
    let idle = |b: &Bench| b.e.wait("заход кончился", || !b.e.app.auto_sync_running() && !b.e.app.auto_export_running());
    for n in [A, B, A] {
        b.open(n);
        pass_time(1_000);
        check("открыли карточку", &b);
    }
    assert!(b.rows().len() > 1, "проверка сама: раздел в карточке есть");
    b.w().set_panel_open(false);
    update();
    b.w().set_panel_open(true);
    b.w().invoke_panel_opened();
    check("закрыли и открыли панель", &b);
    b.w().invoke_sync();
    b.e.wait("карточка прочитана", || !b.w().get_syncing());
    check("⟳ у карточки", &b);
    // описание теперь с сервера; номер — в заметке, чтобы раздел был и дальше
    b.w().invoke_add_note(format!("{ORDER} {OTHER}").into());
    check("добавили заметку с номером", &b);
    b.w().invoke_refresh_comments();
    b.e.wait("переписка прочитана", || b.w().get_comments_message() != "загружаю…");
    check("⟳ у переписки", &b);
    b.w().invoke_refresh_all();
    b.e.wait("F5 кончился", || !b.w().get_refreshing());
    b.w().invoke_dialog_close();
    check("F5", &b);
    assert!(b.e.app.auto_sync_now(), "проверка сама: автообновление началось");
    idle(&b);
    check("автообновление", &b);
    b.e.app.auto_export_now();
    idle(&b);
    check("заход базы", &b);
    b.w().invoke_export_to_base();
    b.e.wait("«В базу знаний» кончилось", || !b.w().get_exporting_to_base());
    check("«В базу знаний»", &b);
    apply(&b, |s| s.wip_limit = 7);
    check("применили настройки", &b);
    b.w().invoke_open_settings();
    b.e.app.settings.invoke_save();
    check("«Сохранить» в настройках", &b);
    pass_time(600_000);
    idle(&b);
    check("прошло десять минут", &b);
    b.w().invoke_dialog_close();
    let b = b.reopened();
    b.open(A);
    pass_time(10_000);
    idle(&b);
    check("открыли программу заново", &b);
    none_of(wrong);
    b.w().invoke_dialog_close();
    b.ask(ORDER);
    assert_eq!(b.marks.bodies(), [question("", ORDER)], "за всё время до сервера дошло одно — нажатие");
    assert_eq!(b.marks.counts(), (1, 1));
}

/// Номера стоят только в приложенной таблице: строки появляются сами, когда база прочитана, и у другой карточки их нет ни на миг.
fn the_numbers_of_an_attached_table_are_rows(jobs: &Jobs) {
    let b = bench("ma-table", jobs, vec![card(A, "Список в файле"), card(B, "Без номеров")]);
    b.attach(A, &[("экран.png", OTHER), ("отгрузки.xlsx", &format!("Заказ | Упаковка\n{ORDER} | {}", pack(1)))]);
    b.open(A);
    let want = list(&[ORDER, &pack(1)]);
    assert_eq!(b.rows(), Vec::<String>::new(), "проверка сама: база ещё не прочитана");
    pass_time(PANEL_PAUSE.as_millis() as u64);
    b.e.wait("номера таблицы — строками", || b.rows() == want);
    b.open(B);
    assert_eq!(b.rows(), Vec::<String>::new(), "чужие заказы у другой карточки");
    b.open(A);
    assert_eq!(b.rows(), want, "вернулись — номера уже прочитаны");
}

/// Заказов в таблице бывает сотня: строками — пять, остальные — по кнопке; кодов больше предела — так и сказано.
fn a_register_does_not_fill_the_panel(jobs: &Jobs) {
    let orders: Vec<String> = (1..=42).map(|i| format!("АБ{i:06}-ПРИХОД-26")).collect();
    let codes: Vec<String> = (1..=230).map(code).collect();
    let b = bench("ma-register", jobs, vec![card(A, "Список в файле")]);
    b.attach(
        A,
        &[
            ("реестр.xlsx", &orders.join("\n")),
            ("упаковки.txt", &(1..=7).map(pack).collect::<Vec<_>>().join("\n")),
            ("коды.csv", &codes.join("\n")),
        ],
    );
    b.open(A);
    pass_time(PANEL_PAUSE.as_millis() as u64);
    b.e.wait("номера таблицы — строками", || b.rows().len() == 10);
    assert_eq!(b.lines("и ещё 37 заказов и 2 упаковки"), 1, "{}", b.section());
    assert_eq!(b.lines("Кодов в заявке: больше 200 — найдутся в ответе о заказе или упаковке"), 1, "{}", b.section());
    let (x, y) = look::place(b.w(), "Показать все", look::Role::Button).centre();
    look::click_at(b.window(), x, y);
    assert_eq!((b.rows().len(), b.has("и ещё")), (49, false));
}

// ---------- 7. ответ — своей карточке ----------

/// Пока шёл ответ, открыли другую карточку: в заметке — упаковки из таблицы своей.
fn the_answer_finds_the_numbers_of_its_own_table(jobs: &Jobs) {
    let b = bench("ma-table-note", jobs, vec![card(A, &format!("Не приходит {ORDER}, упаковки в файле")), card(B, "Без номеров")]);
    b.attach(A, &[("упаковки.xlsx", &pack(2))]);
    b.open(A);
    pass_time(PANEL_PAUSE.as_millis() as u64);
    b.e.wait("номер таблицы — строкой", || b.rows().len() == 2);
    b.marks.say(200, two_packs());
    b.ask_and_hold(ORDER);
    b.open(B);
    pass_time(PANEL_PAUSE.as_millis() as u64);
    b.e.fence();
    b.marks.release();
    b.e.wait("ответ — заметкой своей карточки", || !b.noted(A).is_empty());
    assert!(b.noted(A).concat().contains(&format!("Упаковка {} — есть", pack(2))), "{:?}", b.noted(A));
}

fn an_answer_waits_at_its_own_card(jobs: &Jobs) {
    let b = two("ma-own", jobs);
    b.open(A);
    b.marks.say(200, two_packs());
    b.ask_and_hold(ORDER);
    b.open(B);
    b.w().invoke_add_note("своя заметка".into());
    b.write("недописанное");
    b.marks.release();
    b.answered();
    let line = first(ORDER, 2, 2, 2);
    let mut wrong = Vec::new();
    if b.has(&line) || b.has("спрошено") {
        wrong.push(format!("ответ показан в чужой карточке, хотя в ней тот же заказ:\n{}", b.section()));
    }
    if b.noted(B) != ["своя заметка"] || b.field() != "недописанное" {
        wrong.push(format!("в чужой карточке тронуты заметки {:?} или поле «{}»", b.noted(B), b.field()));
    }
    if b.noted(A).len() != 1 || !b.noted(A)[0].starts_with(&line) {
        wrong.push(format!("заметка — у своей карточки: {:?}", b.noted(A)));
    }
    b.w().set_panel_open(false);
    b.open(A);
    if b.lines(&line) != 1 {
        wrong.push(format!("вернулись — ответа под строками нет:\n{}", b.section()));
    }
    // ни другая карточка, ни правка, ни сохранённые настройки, ни вопрос о другом его не уносят
    b.open(B);
    b.open(A);
    b.w().invoke_set_priority(2);
    apply(&b, |s| s.wip_limit = 9);
    b.marks.say(400, NO_SUCH);
    b.ask(OTHER);
    if b.lines(&line) != 1 || b.lines(&words(OTHER)) != 1 {
        wrong.push(format!("оба ответа должны стоять под строками:\n{}", b.section()));
    }
    none_of(wrong);
}

/// Панель закрыта, доска отобрана поиском, поверх — вопрос: ответ всё равно ложится к своей карточке.
fn an_answer_finds_a_card_nobody_looks_at(jobs: &Jobs) {
    let mut wrong = Vec::new();
    type Meanwhile = fn(&Bench);
    let cases: [(&str, Meanwhile); 4] = [
        ("панель закрыли", |b| b.w().set_panel_open(false)),
        ("ничего не выбрано", |b| b.w().invoke_select("".into())),
        ("доску отобрали поиском", |b| b.w().invoke_filter_text("такого нет".into())),
        ("карточку перенесли", |b| b.w().invoke_move_to(2)),
    ];
    for (what, meanwhile) in cases {
        let b = two("ma-nobody", jobs);
        b.open(A);
        b.ask_and_hold(ORDER);
        meanwhile(&b);
        update();
        b.marks.release();
        b.e.wait("заметка легла", || !b.noted(A).is_empty() || b.marks.gave_up());
        if b.noted(A) != [words(ORDER)] || !b.noted(B).is_empty() {
            wrong.push(format!("{what}: заметки {:?} и {:?}", b.noted(A), b.noted(B)));
        }
        b.w().invoke_filter_text("".into());
        b.open(A);
        b.answered();
        if b.lines(&words(ORDER)) != 1 || b.free() != b.rows() {
            wrong.push(format!("{what}: открыли снова — {}", b.section()));
        }
    }
    none_of(wrong);
}

/// Программа живёт в трее днями: вчерашний ответ — с числом.
#[test]
fn an_answer_of_another_day_says_the_day() {
    let at = |text: &str| chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").unwrap().and_local_timezone(chrono::Local).unwrap();
    let said = |asked: &str, now: &str| ticketboard::app::marking::asked_at(at(asked).into(), at(now).into());
    assert_eq!(said("2026-12-28 14:05", "2026-12-28 23:59"), "спрошено 14:05");
    assert_eq!(said("2026-12-28 23:59", "2026-12-29 00:01"), "спрошено 28.12 в 23:59");
    assert_eq!(said("2025-12-29 14:05", "2026-12-29 14:05"), "спрошено 29.12 в 14:05");
}

fn a_number_asked_again_has_one_answer(jobs: &Jobs) {
    let b = two("ma-again", jobs);
    b.open(A);
    b.marks.say(200, two_packs());
    b.ask(ORDER);
    b.marks.say(200, data(ORDER, &[(pack(2), vec![code(1), code(3)])]));
    b.ask(ORDER);
    let counts = |b: &Bench| [first(ORDER, 2, 2, 2), first(ORDER, 1, 1, 2)].map(|line| b.lines(&line));
    assert_eq!(counts(&b), [0, 1], "на месте прежнего ответа — новый:\n{}", b.section());
    b.marks.say(500, "сломалось");
    b.ask(ORDER);
    assert_eq!((counts(&b), b.has(FAILED)), ([0, 0], true), "ошибка — тоже на месте прежнего:\n{}", b.section());
    b.marks.say(200, two_packs());
    b.ask(ORDER);
    assert_eq!((counts(&b), b.has(FAILED)), ([1, 0], false), "а удачный ответ убирает ошибку:\n{}", b.section());
}

/// Сводка сверяет ответ с номерами заявки, какие они сейчас, а не когда нажали.
fn the_summary_looks_for_the_numbers_of_this_moment(jobs: &Jobs) {
    let b = two("ma-moment", jobs);
    b.open(A);
    b.marks.say(200, two_packs());
    b.ask_and_hold(ORDER);
    b.w().invoke_edit_description(format!("Не приходит {ORDER}, и ещё {}", pack(8)).into());
    b.w().invoke_add_note(format!("и {}", pack(3)).into());
    b.marks.release();
    b.answered();
    let want =
        [first(ORDER, 2, 2, 2), format!("Упаковка {} — нет", pack(8)), format!("Упаковка {} — есть, внутри упаковок 0, кодов 1", pack(3))];
    assert_eq!(b.noted(A).first(), Some(&want.join("\n")), "упаковку дописали, пока спрашивали, прежнюю — стёрли");
    assert_eq!(want.each_ref().map(|line| b.lines(line)), [1, 1, 1], "{}", b.section());
}

fn a_deleted_card_drops_its_answer(jobs: &Jobs) {
    // номера проверок — из трёх цифр: в ссылке их узнаёт свой образец
    let b = bench_with("ma-deleted", jobs, two_cards(), json!({"IntraserviceIdPattern": r"Task/View/(\d+)"}), true);
    b.e.world.fields.lock().unwrap().insert(A, json!({"Description": format!("Не приходит {ORDER}")}));
    b.open(A);
    b.ask_and_hold(ORDER);
    b.delete_card();
    assert!(b.saved(A).is_none(), "проверка сама: карточки нет");
    // ту же заявку вернули на доску: карточка новая, вопрос был не её
    b.e.app.capture.invoke_edited(desk::url_of(A).into());
    b.e.app.capture.invoke_accepted();
    b.e.wait("новая карточка прочитана", || !b.w().get_syncing() && !b.rows().is_empty());
    b.marks.release();
    b.answered();
    b.deliver();
    let mut wrong = Vec::new();
    if b.has(&words(ORDER)) || b.has("спрошено") || b.has(FAILED) {
        wrong.push(format!("ответ удалённой карточки показан в новой:\n{}", b.section()));
    }
    b.open(B);
    if b.has(&words(ORDER)) || b.free() != b.rows() {
        wrong.push(format!("соседняя карточка: {:?}\n{}", b.buttons_of(), b.section()));
    }
    b.e.app.save_now();
    let file = fs::read_to_string(b.e.dir.join("tickets.json")).unwrap();
    if file.contains(NO_SUCH) {
        wrong.push(format!("ответ удалённой карточки остался в файле: {file}"));
    }
    none_of(wrong);
    b.ask(ORDER);
    assert_eq!((b.marks.counts(), b.noted(B)), ((2, 2), vec![words(ORDER)]), "и спрашивать можно дальше");
}

/// Сменили адрес, логин или пароль или ушли в свой режим, пока вопрос в пути: его ответ — ни слова в карточке, ни заметки; строка свободна.
fn changed_settings_drop_the_answer(jobs: &Jobs) {
    let mut wrong = Vec::new();
    type Change = fn(&Bench);
    let changes: [(&str, Change); 5] = [
        ("другой адрес", |b| apply(b, |s| s.marking_url = s.marking_url.replace("orders", "prihod"))),
        ("другой логин", |b| apply(b, |s| s.marking_login = "второй".into())),
        ("другой пароль", |b| apply(b, |s| s.marking_password_protected = locked("другой"))),
        ("свой режим", |b| apply(b, |s| s.use_intraservice = false)),
        ("свой режим и обратно", |b| {
            apply(b, |s| s.use_intraservice = false);
            apply(b, |s| s.use_intraservice = true);
        }),
    ];
    for (code, body) in [(200, two_packs()), (500, "сломалось".to_string())] {
        for (what, change) in changes {
            let b = two("ma-changed", jobs);
            b.open(A);
            b.marks.say(code, body.clone());
            b.ask_and_hold(ORDER);
            change(&b);
            // настройки применены — открытая переписка читается заново: её ответ не принять за ответ маркировки
            b.e.wait("переписка прочитана", || b.w().get_comments_message() != "загружаю…");
            b.release_unseen();
            b.deliver();
            apply(&b, |s| s.use_intraservice = true);
            b.answered();
            if !b.noted(A).is_empty() || b.has(&first(ORDER, 2, 2, 2)) || b.has(FAILED) || b.has("спрошено") {
                wrong.push(format!("{what}, HTTP {code}: заметки {:?}, раздел:\n{}", b.noted(A), b.section()));
            }
            if b.free().len() != 3 {
                wrong.push(format!("{what}, HTTP {code}: строки не свободны — {:?}", b.buttons_of()));
            }
            b.marks.say(400, NO_SUCH);
            b.ask(ORDER);
            if b.marks.counts() != (2, 2) || b.lines(&words(ORDER)) != 1 {
                wrong.push(format!("{what}, HTTP {code}: спросили снова — {:?}\n{}", b.marks.counts(), b.section()));
            }
        }
    }
    none_of(wrong);
}

/// Прежний сервер молчит — адрес сменили и спросили снова, не дожидаясь: поздний ответ прежнего нового вопроса не кончает.
fn a_late_answer_does_not_end_the_next_question(jobs: &Jobs) {
    let b = two("ma-late", jobs);
    let next = marks::Marks::on("127.0.0.2");
    b.open(A);
    b.marks.say(200, two_packs());
    b.ask_and_hold(ORDER);
    apply(&b, |s| s.marking_url = next.url.clone());
    b.e.wait("переписка прочитана", || b.w().get_comments_message() != "загружаю…");
    assert_eq!(b.free(), b.rows(), "сменили адрес — ждать прежнего сервера не нужно");
    next.say(400, NO_SUCH);
    next.hold();
    b.press_on(ORDER);
    assert!(next.reached(1), "спросили новый сервер");
    b.release_unseen();
    b.deliver();
    assert!(b.has(ASKING) && b.noted(A).is_empty(), "ответил прежний, а ждём новый: {:?}\n{}", b.noted(A), b.section());
    next.release();
    b.answered();
    assert_eq!((b.noted(A), b.lines(&words(ORDER))), (vec![words(ORDER)], 1), "{}", b.section());
}

/// А лимит, пороги и учётная запись Интрасервиса ответу не помеха.
fn other_settings_do_not_drop_the_answer(jobs: &Jobs) {
    let b = two("ma-kept", jobs);
    b.open(A);
    b.ask_and_hold(ORDER);
    apply(&b, |s| (s.wip_limit, s.silent_days) = (9, 12));
    b.marks.release();
    b.answered();
    assert_eq!((b.noted(A), b.lines(&words(ORDER))), (vec![words(ORDER)], 1), "{}", b.section());
}

/// Любой плохой конец — «Не удалось: …» под строками, без заметки; спросить снова можно.
fn a_failure_is_said_and_is_not_a_note(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let deep = format!("{}{}", "[".repeat(80), "]".repeat(80));
    type Break = Box<dyn Fn(&Bench)>;
    let answers = |code: u16, body: &str| -> Break {
        let body = body.to_string();
        Box::new(move |b| b.marks.say(code, body.clone()))
    };
    let cases: Vec<(&str, Break, &str, usize)> = vec![
        ("логин", answers(401, ""), "логин или пароль не подошли (HTTP 401)", 1),
        ("ошибка сервера", answers(500, "склад закрыт"), "склад закрыт", 1),
        ("такого запроса нет", answers(404, ""), "HTTP 404", 1),
        ("ответ не разобрать", answers(200, &deep), "ответ вложен глубже 64 уровней", 1),
        ("обрыв", Box::new(|b| b.marks.hang_up()), "сервер недоступен", 1),
        ("пароль не расшифрован", Box::new(|b| apply(b, foreign)), CANNOT_OPEN, 0),
    ];
    for (what, go, why, requests) in cases {
        let b = two("ma-failed", jobs);
        b.open(A);
        go(&b);
        b.ask(ORDER);
        let section = b.section();
        if !section.split_once(FAILED).is_some_and(|(_, after)| after.contains(why)) {
            wrong.push(format!("{what}: нет «{FAILED}…{why}» в разделе:\n{section}"));
        }
        if !b.noted(A).is_empty() || b.has(&format!("{ORDER}: ")) {
            wrong.push(format!("{what}: ошибка — не ответ: заметки {:?}", b.noted(A)));
        }
        if b.free().len() != 3 || b.marks.counts() != (requests, requests) {
            wrong.push(format!("{what}: строки {:?}, запросов {:?}", b.buttons_of(), b.marks.counts()));
        }
        b.open(B);
        if b.has(FAILED) {
            wrong.push(format!("{what}: ошибка показана и в другой карточке"));
        }
    }
    none_of(wrong);
}

// ---------- сам ответ и пароль ----------

fn files_with(dir: &Path, secrets: &[String], found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            files_with(&entry.path(), secrets, found);
            continue;
        }
        let text = String::from_utf8_lossy(&fs::read(entry.path()).unwrap_or_default()).into_owned();
        found.extend(secrets.iter().filter(|s| text.contains(s.as_str())).map(|s| format!("{}: «{s}»", entry.path().display())));
    }
}

/// Сервер повторяет в ответе всё, что ему прислали, а в данных — то, чего человек не спрашивал: ничего из этого не остаётся нигде.
fn the_answer_itself_and_the_password_stay_nowhere(jobs: &Jobs) {
    let b = bench_with("ma-secret", jobs, two_cards(), json!({"KnowledgeOpenTickets": true}), true);
    b.open(A);
    let token = basic(LOGIN, PASSWORD);
    let json_password = json!(PASSWORD).to_string();
    let answers: [(u16, String); 5] = [
        (200, data(ORDER, &[(pack(1), vec![code(1), code(2)]), (pack(3), vec![code(3)])])),
        (400, format!("Нет документа; вход {PASSWORD}, {token}")),
        (500, format!("Сбой: пароль {PASSWORD}, заголовок {token}")),
        (500, data(ORDER, &[(pack(1), vec![code(1)])])),
        (200, format!(r#"{{"Error": "отказ", "Password": {json_password}, "Auth": "{token}"}}"#)),
    ];
    let mut secrets: Vec<String> = RAW.iter().take(2).map(|s| s.to_string()).collect();
    secrets.extend([PASSWORD.to_string(), PASSWORD_WORD.into(), token.trim_start_matches("Basic ").into(), sent(&code(1)), code(1)]);
    let mut wrong = Vec::new();
    for (i, (http, body)) in answers.into_iter().enumerate() {
        b.marks.say(http, body);
        b.ask(ORDER);
        if !b.has("спрошено") && !b.has(FAILED) {
            wrong.push(format!("ответ {i}: в разделе ни ответа, ни ошибки"));
        }
        let app = &b.e.app;
        for secret in &secrets {
            let seen =
                [look::texts_with(&app.window, secret), look::texts_with(&app.settings, secret), look::texts_with(&app.centre, secret)];
            wrong.extend(seen.concat().into_iter().map(|text| format!("ответ {i}: «{secret}» на экране: {text}")));
        }
    }
    let notes = b.noted(A);
    if notes.len() != 3 {
        wrong.push(format!("проверка сама: ответов три, ошибок две, а заметки: {notes:?}"));
    }
    // заход кладёт заметки в базу: и там, и в журнале, и в настройках — ничего
    pass_time(PAUSE);
    b.e.wait("заход кончился", || !b.e.app.auto_sync_running() && !b.e.app.auto_export_running());
    b.e.app.save_now();
    files_with(&b.e.dir, &secrets, &mut wrong);
    none_of(wrong);
}

// ---------- 8. заметка ----------

/// Заметка — на каждый новый ответ, словами он или данными; тот же текст второй раз не пишется.
fn a_note_for_every_different_answer(jobs: &Jobs) {
    let b = two("ma-notes", jobs);
    b.open(A);
    b.marks.say(200, two_packs());
    b.ask_and_hold(ORDER);
    let answered: Date = now();
    b.marks.release();
    b.answered();
    let after = now();
    let summary = format!("{}\nУпаковка {} — нет", first(ORDER, 2, 2, 2), pack(1));
    let notes = b.notes(A);
    assert_eq!(desk::texts(&notes), [summary.as_str()], "заметка — та же сводка");
    let at = notes[0].created_at;
    assert!(
        answered - chrono::Duration::microseconds(1) <= at && at <= after,
        "время заметки — миг ответа, а не нажатия: {at}, ответ с {answered}"
    );
    let mut wrong = Vec::new();
    let mut check = |what: &str, want: &[&String]| {
        let got = b.noted(A);
        if got.iter().ne(want.iter().copied()) {
            wrong.push(format!("{what}: {got:?}"));
        }
    };
    b.ask(ORDER);
    check("тот же ответ", &[&summary]);
    let no = words(ORDER);
    b.marks.say(400, NO_SUCH);
    b.ask(ORDER);
    check("«нет такого» — тоже ответ, новый сверху", &[&no, &summary]);
    b.marks.say(200, two_packs());
    b.ask(ORDER);
    check("прежний ответ, но не последний", &[&no, &summary]);
    let id = b.notes(A)[1].id.clone();
    b.w().invoke_delete_note(id.as_str().into());
    b.ask(ORDER);
    check("заметку удалили и спросили снова", &[&summary, &no]);
    // «такой уже есть» — про эту карточку: у другой заметка своя
    b.marks.say(400, NO_SUCH);
    b.open(B);
    b.ask(ORDER);
    if b.noted(B) != [no.clone()] {
        wrong.push(format!("вторая заявка о том же заказе: {:?}", b.noted(B)));
    }
    none_of(wrong);
    // заметки — на диске, а сам ответ живёт до выхода
    let b = b.reopened();
    b.open(A);
    assert_eq!(b.noted(A), [summary.clone(), no], "после перезапуска заметки на месте");
    assert_eq!((b.lines(&first(ORDER, 2, 2, 2)), b.has("спрошено")), (0, false), "а ответа под строками уже нет:\n{}", b.section());
}

/// Начинается ли заход, когда проходит столько времени.
fn begins(b: &Bench, ms: u64) -> bool {
    b.e.fence();
    let before = b.e.paths().len();
    pass_time(ms);
    let running = b.e.app.auto_export_running() || b.e.app.auto_sync_running();
    b.e.wait("заход кончился", || !b.e.app.auto_sync_running() && !b.e.app.auto_export_running());
    b.e.fence();
    running || b.e.paths().len() > before
}

fn the_note_starts_a_pass(jobs: &Jobs) {
    let b = bench_with("ma-pass", jobs, two_cards(), json!({"KnowledgeOpenTickets": true}), true);
    b.open(A);
    // пять секунд считаются от заметки: после ответа часы окна стоят
    let ask = || {
        b.rest();
        b.press_on(ORDER);
        b.settled();
    };
    b.marks.say(500, "сломалось");
    ask();
    assert!(!begins(&b, PAUSE), "ошибка — не заметка: заход не начинается");
    b.marks.say(400, NO_SUCH);
    ask();
    assert!(!begins(&b, PAUSE - 1), "пять секунд ещё не прошли");
    assert!(begins(&b, 1), "через пять секунд после заметки начинается заход");
    let base: Vec<String> = kept_files(&b.e.base);
    assert!(base.iter().any(|text| text.contains(&words(ORDER))), "и агент видит ответ в файле заявки: {base:?}");
    ask();
    assert!(!begins(&b, PAUSE), "новой заметки нет — и захода нет");
}

/// Тексты файлов заявок в базе.
fn kept_files(base: &Path) -> Vec<String> {
    let months = fs::read_dir(base.join("tickets")).into_iter().flatten().flatten();
    let files = months.flat_map(|m| fs::read_dir(m.path()).into_iter().flatten().flatten());
    files.map(|f| fs::read_to_string(f.path()).unwrap_or_default()).collect()
}

// ---------- 10. выход ----------

fn leaving_does_not_wait_for_an_answer(jobs: &Jobs) {
    let b = two("ma-leave", jobs);
    // срок, которого выход ждёт ответа в заявку, — дольше терпения сервера: ждал бы и вопрос — сервер сдался бы раньше
    b.e.app.use_leave_wait(marks::PATIENCE * 3);
    b.open(A);
    b.w().invoke_add_note("последняя правка".into());
    b.ask_and_hold(ORDER);
    b.e.app.finish();
    assert!(!b.marks.gave_up(), "выход не ждёт ответа системы маркировки");
    assert_eq!(b.noted(A), ["последняя правка"], "а правки записаны");
    assert_eq!(b.marks.counts(), (1, 1));
}

/// Ответ уже у окна, но событие не разобрано: выход его не теряет — как и остальные ответы потоков (`App::finish`).
fn an_answer_that_has_come_is_kept_on_leaving(jobs: &Jobs) {
    let b = two("ma-came", jobs);
    b.open(A);
    b.ask_and_hold(ORDER);
    b.release_unseen();
    b.e.app.finish();
    let saved = fs::read_to_string(b.e.dir.join("tickets.json")).unwrap();
    assert!(saved.contains(NO_SUCH), "ответ пришёл до выхода — заметка на диске: {saved}");
}

#[test]
fn marking_app() {
    run(&[
        ("7: номера — строками", the_numbers_of_a_ticket_are_rows),
        ("7: больше пяти упаковок", the_packages_beyond_five_are_counted),
        ("7: показать все упаковки", all_the_packages_are_shown_on_request),
        ("номера из таблицы", the_numbers_of_an_attached_table_are_rows),
        ("реестр в таблице", a_register_does_not_fill_the_panel),
        ("ответ и своя таблица", the_answer_finds_the_numbers_of_its_own_table),
        ("7: образец в словах сервера", a_sample_in_the_answer_is_not_a_row),
        ("7: одни коды", codes_alone_ask_for_a_number),
        ("7: где ищутся номера", numbers_are_looked_for_in_every_text_of_the_card),
        ("7: один номер — одна строка", one_number_is_one_row),
        ("7: строки идут за карточкой", the_rows_follow_the_card),
        ("7: где раздела нет", where_there_is_no_section),
        ("7: раздел и настройки", the_section_comes_and_goes_with_the_settings),
        ("7: одно нажатие — один вопрос", one_press_is_one_question),
        ("7: код коротко", a_code_of_the_ticket_is_named_shortly),
        ("7: пока идёт вопрос", while_it_runs_nothing_else_is_asked),
        ("7: двойной щелчок и быстрый ответ", a_double_click_with_a_quick_answer_asks_once),
        ("7: клавишу держат", a_held_key_asks_once),
        ("7: секунды идут", the_seconds_run),
        ("7: сама — никогда", nothing_is_asked_by_itself),
        ("7: ответ ждёт у своей карточки", an_answer_waits_at_its_own_card),
        ("7: на карточку не смотрят", an_answer_finds_a_card_nobody_looks_at),
        ("7: спросили снова", a_number_asked_again_has_one_answer),
        ("7: номера этого мига", the_summary_looks_for_the_numbers_of_this_moment),
        ("7: карточку удалили", a_deleted_card_drops_its_answer),
        ("7: настройки сменили", changed_settings_drop_the_answer),
        ("7: поздний ответ", a_late_answer_does_not_end_the_next_question),
        ("7: сменили другие настройки", other_settings_do_not_drop_the_answer),
        ("7: не удалось", a_failure_is_said_and_is_not_a_note),
        ("сам ответ и пароль — нигде", the_answer_itself_and_the_password_stay_nowhere),
        ("8: заметка на новый ответ", a_note_for_every_different_answer),
        ("8: заметка начинает заход", the_note_starts_a_pass),
        ("10: выход не ждёт", leaving_does_not_wait_for_an_answer),
        ("10: ответ пришёл к выходу", an_answer_that_has_come_is_kept_on_leaving),
    ]);
}
