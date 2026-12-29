//! Маркировка (1.16.0, `src/marking.rs`): номера в тексте заявки, единственный запрос к системе маркировки, разбор ответа и сводка.
//! Проверки держат четыре вещи: наружу уходит только этот запрос — один, с `"test":true`, без повтора и без переадресации; пароля нет ни в
//! одном сообщении, что бы сервер ни ответил; номер находится там, где его пишет человек, а похожее на номер — нет; ответ считается верно
//! при любом дереве, а враждебный не роняет и не вешает программу.
//!
//! Номера здесь выдуманы: GTIN — из учебного диапазона GS1 (952), контрольную цифру считает `gtin`. Настоящих сюда не класть: репозиторий
//! открыт. Сервер — из сырого сокета, как в `tests/write.rs`: обрыв, молчание и ответ по байту `common::route` не умеет.

mod common;

use common::base64_of;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::intraservice::{http_code, is_transient};
use ticketboard::marking::{Answer, Client, Inside, Number, TIMEOUT, answer, numbers, summary};

// ---------------------------------------------------------------------------------------------------------------------
// Образцы
// ---------------------------------------------------------------------------------------------------------------------

/// Настоящий номер: стоит рядом с каждым «не номером», чтобы проверка не проходила у того, кто не находит ничего.
const REAL: &str = "ЯЯ777777-ВОЗВРАТ-25";
const ORDER: &str = "АБ000123-ПРИХОД-26";

fn order(number: &str) -> Number {
    Number::Order(number.into())
}

fn package(number: &str) -> Number {
    Number::Package(number.into())
}

fn code(number: &str) -> Number {
    Number::Code(number.into())
}

/// GTIN из 14 цифр: веса 3, 1, 3, … слева направо, последняя цифра дополняет сумму до десятка.
fn gtin(first: u64) -> String {
    let digits = format!("{first:013}");
    let sum: u32 = digits.bytes().enumerate().map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 3 } else { 1 }).sum();
    format!("{digits}{}", (10 - sum % 10) % 10)
}

/// GTIN товара `n` из учебного диапазона.
fn good(n: u64) -> String {
    gtin(952_000_000_000 + n)
}

/// Серийный номер кода: обычно 20 знаков (так у 3 247 кодов настоящих заявок из 3 259) и редко — 13.
const SERIAL: &str = "5abcdefghijklmnoPg4x";
const SHORT_SERIAL: &str = "5abcdefghPg4x";
/// Криптохвост: за кодом он идёт после знака GS, а где знаки потерялись — вплотную.
const CRYPTO: &str = "91EE1192abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQR=";

/// Начало кода: 01, GTIN, 21.
fn start(n: u64) -> String {
    format!("01{}21", good(n))
}

/// Код маркировки: начало и серийный номер из 20 или 13 знаков.
fn mark(n: u64, serial: &str) -> String {
    assert!(matches!(serial.len(), 13 | 20), "проверка сама: в серийном номере 20 или 13 знаков: {serial}");
    format!("{}{serial}", start(n))
}

/// Номер упаковки: 00, 20 цифр и хвост.
fn pack(n: u64, tail: &str) -> String {
    format!("0024{n:018}{tail}")
}

/// Работа, у которой есть конец: дольше `limit` — проверка падает, а не висит.
#[track_caller]
fn within<T: Send + 'static>(limit: Duration, what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    thread::spawn(move || done.send(work()));
    match wait.recv_timeout(limit) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("{what}: не кончилось за {} с", limit.as_secs()),
        Err(mpsc::RecvTimeoutError::Disconnected) => panic!("{what}: паника"),
    }
}

#[test]
fn the_samples_themselves() {
    // образец карточки: 04600000000015; и по правилу GS1 — вторая сумма для 13 нечётных весов
    assert_eq!((gtin(460_000_000_001), gtin(0)), ("04600000000015".into(), "00000000000000".into()));
    assert_eq!((pack(1, "Me1").len(), mark(1, SERIAL).len(), mark(1, SHORT_SERIAL).len()), (25, 38, 31));
}

// ---------------------------------------------------------------------------------------------------------------------
// 1. Номера в тексте
// ---------------------------------------------------------------------------------------------------------------------

/// В каждом тексте — ровно эти номера; показывает все расхождения сразу.
#[track_caller]
fn finds(cases: Vec<(String, Vec<Number>)>) {
    let wrong: Vec<String> = cases
        .into_iter()
        .filter_map(|(text, expected)| {
            let found = numbers(&text);
            (found != expected).then(|| format!("{text:?}\n   найдено: {found:?}\n   ждали:   {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Ни в одном тексте номера нет: рядом стоит настоящий, и найден только он — и после текста, и до него (текст тогда кончается ничем).
#[track_caller]
fn finds_nothing(texts: &[String]) {
    let around = |text: &String| [format!("{text}\n{REAL}"), format!("{REAL}\n{text}")];
    finds(texts.iter().flat_map(around).map(|text| (text, vec![order(REAL)])).collect());
}

fn owned(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| text.to_string()).collect()
}

#[test]
fn an_order_in_a_sentence() {
    let texts = [
        "Не приходит заказ АБ000123-ПРИХОД-26, помогите",
        "АБ000123-ПРИХОД-26",
        "Заказ АБ000123-ПРИХОД-26.",
        "(АБ000123-ПРИХОД-26)",
        "«АБ000123-ПРИХОД-26»",
        "\"АБ000123-ПРИХОД-26\"",
        "№АБ000123-ПРИХОД-26: не закрыт",
        "Заказ:АБ000123-ПРИХОД-26;срочно",
        "Заказ АБ000123-ПРИХОД-26 - срочно",
        "Заказ - АБ000123-ПРИХОД-26 - 3 паллеты",
        "Заказ АБ000123-ПРИХОД-26 — срочно",
        "Заказ\nАБ000123-ПРИХОД-26\nне закрыт",
        "Заказ\tАБ000123-ПРИХОД-26\tне закрыт",
        "Не закрыт АБ000123-ПРИХОД-26?!",
        "\u{1F4E6}АБ000123-ПРИХОД-26\u{1F4E6}",
    ];
    finds(texts.iter().map(|text| (text.to_string(), vec![order(ORDER)])).collect());
}

#[test]
fn the_dashes_and_spaces_a_person_writes() {
    let texts = [
        "АБ000123–ПРИХОД–26",
        "АБ000123—ПРИХОД—26",
        "АБ000123-ПРИХОД–26",
        "АБ000123 - ПРИХОД - 26",
        "АБ000123 – ПРИХОД – 26",
        "АБ000123- ПРИХОД -26",
        "АБ000123 -ПРИХОД- 26",
        "АБ000123  —  ПРИХОД  —  26",
        "АБ000123\u{A0}-\u{A0}ПРИХОД\u{A0}-\u{A0}26",
    ];
    finds(texts.iter().map(|text| (format!("Заказ {text}, срочно"), vec![order(ORDER)])).collect());
}

#[test]
fn a_line_break_is_not_a_space() {
    // список под числом: «00012345» и строки, начатые с тире, — не номер
    finds_nothing(&owned(&["Накладная 00012345\n- приход - 26 штук", "АБ000123-\nПРИХОД-26", "АБ000123-ПРИХОД\r\n-26"]));
}

/// Одни нули — образец («номер вида АБ000000-ПРИХОД-26»): так пишет и сам сервер, а его слова становятся заметкой заявки.
#[test]
fn a_sample_of_zeros_is_not_a_number() {
    let packs = [format!("00{}Me1", "0".repeat(20)), "0".repeat(24), "0".repeat(25)];
    let orders = ["АБ000000-ПРИХОД-26", "аб 00000-приход-26", "АБ00000000000 - ПРИХОД - 26", "WMS00000000"];
    finds_nothing(&[&owned(&orders)[..], &packs[..]].concat());
    // один знак не ноль — уже номер
    let last = format!("00{}1Me1", "0".repeat(19));
    finds(vec![
        ("АБ000001-ПРИХОД-26".into(), vec![order("АБ000001-ПРИХОД-26")]),
        ("WMS00000001".into(), vec![order("WMS00000001")]),
        (last.clone(), vec![Number::Package(last)]),
    ]);
}

#[test]
fn the_case_of_an_order_does_not_matter() {
    let of = |text: &str, number: &str| (text.to_string(), vec![order(number)]);
    finds(vec![of("заказ аб000123-приход-26", ORDER), of("Заказ Аб000123-Приход-26", ORDER), of("ёж00123-приём-26", "ЁЖ00123-ПРИЁМ-26")]);
}

#[test]
fn latin_letters_that_look_cyrillic_become_cyrillic() {
    // раскладка не та, а на вид — то же: сервер знает только кириллицу
    let of = |text: &str, number: &str| (text.to_string(), vec![order(number)]);
    finds(vec![
        // A и B, P, X и O — латинские
        of("AB000123-ПPИXOД-26", "АВ000123-ПРИХОД-26"),
        of("PTX00123-ABCEHKMO-26", "РТХ00123-АВСЕНКМО-26"),
        of("ptx00123-abcehkmo-26", "РТХ00123-АВСЕНКМО-26"),
    ]);
}

#[test]
fn an_order_as_long_and_as_short_as_it_gets() {
    let of = |text: &str| (format!("Заказ {text}, срочно"), vec![order(text)]);
    finds(vec![
        of("00012-ЗАЯ-26"),
        of("12345678901-ЗАЯ-26"),
        of("Я00012-ВОЗВРАТЫ-26"),
        of("ЯЁЩД12345678901-ВОЗВРАТЫ-00"),
        of("ЯЁЩ000123-ЗАЯ-99"),
    ]);
}

#[test]
fn a_little_too_long_or_too_short_is_not_an_order() {
    finds_nothing(&owned(&[
        "АБ0012-ПРИХОД-26",
        "0012-ПРИХОД-26",
        "АБ123456789012-ПРИХОД-26",
        "123456789012-ПРИХОД-26",
        "АБВГД000123-ПРИХОД-26",
        "АБ000123-ПР-26",
        "АБ000123-ПРИХОДНАЯ-26",
        "АБ000123-ПРИХОД-2",
        "АБ000123-ПРИХОД-261",
        "АБ000123-ПРИХОД-2026",
        "АБ000123-ПРИХОД",
        "АБ000123--ПРИХОД-26",
        "АБ000123 ПРИХОД 26",
        "АБ000123-ПРИ1ОД-26",
        "АБ000123.ПРИХОД.26",
    ]));
}

#[test]
fn a_part_of_a_longer_word_is_not_an_order() {
    finds_nothing(&owned(&[
        "file-000123-abc-26.png",
        "file_000123-abc-26.png",
        "заказАБ000123-ПРИХОД-26",
        "7АБ000123-ПРИХОД-26",
        "_АБ000123-ПРИХОД-26",
        "-АБ000123-ПРИХОД-26",
        "АБ000123-ПРИХОД-26-1",
        "АБ000123-ПРИХОД-26_1",
        "АБ000123-ПРИХОД-26г",
        "АБ000123-ПРИХОД-26x",
        "00000000-АБ000123-ПРИХОД-26",
    ]));
}

#[test]
fn a_false_start_does_not_hide_the_order_behind_it() {
    // «00001 - АБВ…» начинается как номер; настоящий — внутри того, что уже примерили
    let of = |text: &str, number: &str| (text.to_string(), vec![order(number)]);
    finds(vec![
        of("склад 00001 - АБВ000123-ПРИХОД-26", "АБВ000123-ПРИХОД-26"),
        of("склад 00001 - 000123-ПРИХОД-26", "000123-ПРИХОД-26"),
        of("00012345-приход АБ000123-ПРИХОД-26", ORDER),
        of("АБ000123-ПРИХОД-АБ000123-ПРИХОД-26 АБ000123-ПРИХОД-26", ORDER),
    ]);
}

#[test]
fn orders_side_by_side() {
    let two = vec![order("АБ000123-ПРИХОД-26"), order("АБ000124-ПРИХОД-26")];
    let between = [", ", ",", "\n", " ", "/", ";", " и ", " - ", "+"];
    finds(between.iter().map(|b| (format!("АБ000123-ПРИХОД-26{b}АБ000124-ПРИХОД-26"), two.clone())).collect());
}

#[test]
fn a_number_of_the_warehouse_system() {
    // и остаётся латинским: «M» здесь не становится кириллической
    let of = |text: &str, number: &str| (text.to_string(), vec![order(number)]);
    finds(vec![
        of("Заказ WMS00012345 не закрыт", "WMS00012345"),
        of("Заказ WMS000123456789.", "WMS000123456789"),
        of("(WMS0001234567)", "WMS0001234567"),
        of("заказ wms00012345", "WMS00012345"),
        of("WMS00012345", "WMS00012345"),
    ]);
}

#[test]
fn what_only_looks_like_a_number_of_the_warehouse_system() {
    finds_nothing(&owned(&[
        "WMS0001234",
        "WMS0001234567890",
        "WMS 00012345",
        "XWMS00012345",
        "складWMS00012345",
        "1WMS00012345",
        "log-WMS00012345",
        "log_WMS00012345",
        "WMS00012345_1.log",
        "WMS00012345-1",
        "WMS00012345z",
    ]));
}

#[test]
fn a_package_in_a_sentence() {
    let (long, short, digits) = (pack(1, "Me1"), pack(2, "7Q"), pack(3, "123"));
    let of = |text: String, number: &str| (text, vec![package(number)]);
    finds(vec![
        of(long.clone(), &long),
        of(format!("Упаковка {long} не найдена"), &long),
        of(format!("Упаковка {short} не найдена"), &short),
        of(format!("Упаковка {digits}."), &digits),
        of(format!("упаковки ({long}), «{long}»; {long}"), &long),
        of(format!("Упаковка:{long};"), &long),
        of(format!("упаковка{long}"), &long),
        of(format!("{long}упаковка"), &long),
        of(format!("{short}упаковка"), &short),
        of(format!("\u{1F4E6}{long}\u{1F4E6}"), &long),
    ]);
}

#[test]
fn the_case_of_a_package_is_kept() {
    let (one, other) = (pack(1, "Me1"), pack(1, "ME1"));
    finds(vec![(format!("{one}, {other}, {one}"), vec![package(&one), package(&other)])]);
}

#[test]
fn a_little_too_long_or_too_short_is_not_a_package() {
    let digits = pack(1, "");
    finds_nothing(&[
        digits.clone(),
        format!("{digits}M"),
        format!("{digits}Me12"),
        format!("{digits}7Me1"),
        format!("{}Me1", &digits[..21]),
        format!("{digits}-Me1"),
        format!("{digits} Me1"),
        format!("{digits}\u{41C}\u{435}1"), // «М» и «е» — кириллицей
        format!("10{}Me1", &digits[2..]),
        "0".repeat(30),
        format!("5{digits}Me1"), // цифра впереди — число длиннее
    ]);
}

#[test]
fn a_code_in_a_sentence() {
    let mut cases = Vec::new();
    for one in [mark(1, SERIAL), mark(1, SHORT_SERIAL)] {
        let texts = [
            one.clone(),
            format!("Код {one} не найден"),
            format!("Код:{one}"),
            format!("код{one}"),
            format!("«{one}»"),
            format!("({one}"),
            format!("\"{one}"),
            format!("строка 1\n{one}\nстрока 3"),
            format!("\u{1F4E6}{one}"),
        ];
        cases.extend(texts.map(|text| (text, vec![code(&one)])));
    }
    finds(cases);
}

#[test]
fn any_printable_sign_may_be_in_a_code() {
    // и «;», и «,», и кавычка, и «&», и обратная черта: знаки кода — не разметка
    let mut cases = Vec::new();
    for sign in '!'..='~' {
        // первый знак, последний, посередине и по обе стороны тринадцатого
        for (serial, at) in [(SERIAL, 0), (SERIAL, 6), (SERIAL, 12), (SERIAL, 13), (SERIAL, 19), (SHORT_SERIAL, 0), (SHORT_SERIAL, 12)] {
            let one = mark(1, &format!("{}{sign}{}", &serial[..at], &serial[at + 1..]));
            cases.push((format!("Код {one} не найден"), vec![code(&one)]));
        }
    }
    let quoted = [mark(1, "5\";'<b>&amp;|,.:)(!#"), mark(2, "\\\",,;;||<<>>&5)':\".,"), mark(3, "5\";'<b>&amp;|")];
    cases.push((quoted.join("\n"), quoted.iter().map(|one| code(one)).collect()));
    finds(cases);
}

#[test]
fn whatever_follows_a_code_is_not_the_code() {
    let one = mark(1, SERIAL);
    let after = [
        "",
        " ",
        ". Не найден",
        ";",
        "»",
        "\n",
        "\r\n",
        "\t",
        "\u{A0}",
        "не найден",
        "Ж",
        "…",
        "\u{1F4E6}",
        "\u{1d}93abcd",
        &format!("\u{1d}{CRYPTO}"),
        CRYPTO,
        "abcdefghijklmnopqrstuvwxyz",
    ];
    finds(after.iter().map(|after| (format!("Код {one}{after}"), vec![code(&one)])).collect());
    // за коротким — всё, что не продолжает серийный номер до двадцати знаков
    let one = mark(1, SHORT_SERIAL);
    let after = ["", " ", " and more words", "\n", "\t", "\u{A0}", "не найден", "…", "\u{1F4E6}", &format!("\u{1d}{CRYPTO}")];
    finds(after.iter().map(|after| (format!("Код {one}{after}"), vec![code(&one)])).collect());
}

/// Печатных знаков после «21» подряд — сколько угодно; серийный номер — двадцать первых, а не набралось двадцати — тринадцать.
#[test]
fn as_many_signs_as_a_serial_number_has() {
    let signs = format!("{SERIAL}KLM");
    let after = ["", " and more words", "\n", "\t1234567", "\u{A0}1234567", "не найден", "\u{1d}91EE11", "\u{7f}abcdefg", "\u{1F4E6}"];
    let (mut cases, mut nothing) = (Vec::new(), Vec::new());
    for run in [11, 12, 13, 14, 15, 16, 19, 20, 21, 22, 23] {
        for start in [start(1), format!("(01){}(21)", good(1))] {
            for after in after {
                let text = format!("{start}{}{after}", &signs[..run]);
                match run {
                    ..13 => nothing.push(text),
                    13..20 => cases.push((text, vec![code(&mark(1, &signs[..13]))])),
                    _ => cases.push((text, vec![code(&mark(1, SERIAL))])),
                }
            }
        }
    }
    finds(cases);
    finds_nothing(&nothing);
}

#[test]
fn punctuation_glued_behind_a_code_is_not_the_code() {
    // так коды и стоят в заявках: в кавычках, в скобках, через запятую
    let glued = ["'", ":", "\"", ",", ".", ")", ";", "\",", "').", "\"),", "..."];
    let mut cases = Vec::new();
    for one in [mark(1, SERIAL), mark(1, SHORT_SERIAL)] {
        for glued in glued {
            for after in ["", " дальше", "\n"] {
                cases.push((format!("Код {one}{glued}{after}"), vec![code(&one)]));
            }
        }
    }
    // за коротким их бывает и шесть: двадцати знаков всё ещё нет
    let short = mark(1, SHORT_SERIAL);
    cases.push((format!("[[\"{short}\"]]}}}}."), vec![code(&short)]));
    finds(cases);
}

#[test]
fn codes_side_by_side() {
    // первый кончается цифрой, второй с неё начинается: он всё равно отдельный — и за коротким тоже
    let between = ["", ";", ",", "\",\"", "','", ";01;", " ", ", ", "\", \"", "\n", " и ", &format!("\u{1d}{CRYPTO} ")];
    let mut cases = Vec::new();
    for first in ["abcdefghijklmnopqr12", "abcdefghijk12"] {
        for second in ["01234567890123456789", "0123456789012"] {
            let (one, other) = (mark(1, first), mark(2, second));
            cases.extend(between.iter().map(|b| (format!("{one}{b}{other}"), vec![code(&one), code(&other)])));
        }
    }
    finds(cases);
}

#[test]
fn short_codes_glued_in_a_row() {
    // разделителя нет вовсе: сканер прислал их одной строкой
    let short: Vec<String> = (0..300).map(|n| mark(n, &format!("s{n:012}"))).collect();
    let mixed: Vec<String> =
        (0..300).map(|n| if n % 3 == 0 { mark(n, &format!("s{n:019}")) } else { mark(n, &format!("s{n:012}")) }).collect();
    let all = |codes: &[String]| codes.iter().map(|one| code(one)).collect::<Vec<_>>();
    let written = format!("(01){}(21){SHORT_SERIAL}(01){}(21){SHORT_SERIAL}", good(1), good(2));
    finds(vec![
        (short.concat(), all(&short)),
        (mixed.concat(), all(&mixed)),
        (written, vec![code(&mark(1, SHORT_SERIAL)), code(&mark(2, SHORT_SERIAL))]),
    ]);
}

#[test]
fn a_list_of_codes_without_spaces() {
    // ответ системы, вставленный в заявку: кавычка, запятая, кавычка — и следующий код
    let list = |codes: &[String]| format!("{{\"codes\":[\"{}\"]}}", codes.join("\",\""));
    let long: Vec<String> = (0..50).map(|n| mark(n, &format!("s{n:019}"))).collect();
    let short: Vec<String> = (0..50).map(|n| mark(n, &format!("s{n:012}"))).collect();
    let all = |codes: &[String]| codes.iter().map(|one| code(one)).collect::<Vec<_>>();
    finds(vec![(list(&long), all(&long)), (list(&short), all(&short))]);
}

/// Где в печатных знаках за «21» начинается следующий код, там первый кончился: с 14-го знака и дальше у первого — тринадцать.
#[test]
fn a_code_that_begins_inside_a_serial_number() {
    let (signs, second) = (format!("{SERIAL}KLM"), mark(2, "z1234567890123456789"));
    let mut cases = Vec::new();
    for at in 14..=20 {
        cases.push((format!("{}{}{second}", start(1), &signs[..at - 1]), vec![code(&mark(1, &signs[..13])), code(&second)]));
    }
    // второй оборван, кодом не стал — а первый всё равно кончился на нём
    cases.push((format!("{}{}{}abc", start(1), &signs[..13], start(2)), vec![code(&mark(1, &signs[..13]))]));
    // с 21-го — обычный код вплотную к обычному
    cases.push((format!("{}{SERIAL}{second}", start(1)), vec![code(&mark(1, SERIAL)), code(&second)]));
    // с 13-го: двенадцати знаков у кода не бывает, значит это его собственные знаки
    let own = format!("{}{}{second}", start(1), &signs[..12]);
    cases.push((own.clone(), vec![code(&own[..38])]));
    finds(cases);
}

#[test]
fn what_only_looks_like_a_code_inside_a_serial_number() {
    // не та контрольная цифра, не «21», тринадцать цифр: серийный номер идёт дальше, до двадцати знаков
    let right = good(2);
    let wrong = format!("{}{}", &right[..13], (right.as_bytes()[13] - b'0' + 1) % 10);
    let inside =
        [format!("01{wrong}21{SERIAL}"), format!("01{right}22{SERIAL}"), format!("01{}x21{SERIAL}", &right[..13]), "01".repeat(20)];
    finds(
        inside
            .iter()
            .map(|inside| {
                let text = format!("{}{SHORT_SERIAL}{inside}", start(1));
                let expected = vec![code(&text[..38])];
                (text, expected)
            })
            .collect(),
    );
}

#[test]
fn a_code_written_with_brackets() {
    // из сканера и из накладной: ищем в ответе всё равно слитно
    let mut cases = Vec::new();
    for serial in [SERIAL, SHORT_SERIAL] {
        let (one, written) = (mark(1, serial), format!("(01){}(21){serial}", good(1)));
        let texts = [
            written.clone(),
            format!("Код {written} не найден"),
            format!("код:{written}."),
            format!("({written})"),
            format!("{written}\u{1d}(91)EE11"),
            format!("{written}\n{one}"),
        ];
        cases.extend(texts.map(|text| (text, vec![code(&one)])));
    }
    cases.push((format!("(01){}(21){SERIAL}(91)EE11(92)abc=", good(1)), vec![code(&mark(1, SERIAL))]));
    finds(cases);
}

#[test]
fn a_wrong_check_digit_is_not_a_code() {
    // из десяти последних цифр верна одна
    for n in [1, 2, 37, 905] {
        let right = good(n);
        let all: Vec<String> = (0..10).map(|last| format!("01{}{last}21{SERIAL}", &right[..13])).collect();
        let (good, bad): (Vec<String>, Vec<String>) = all.into_iter().partition(|text| text[2..16] == right);
        finds(good.iter().map(|text| (text.clone(), vec![code(text)])).collect());
        finds_nothing(&bad);
        finds_nothing(&[format!("(01){}(21){SERIAL}", &bad[0][2..16])]);
    }
}

#[test]
fn a_short_tail_is_not_a_code() {
    let start = start(1);
    // двенадцать знаков, а дальше — то, что знаком кода быть не может: пробел тоже не знак
    let mut texts: Vec<String> =
        ["", " и ещё", " and some more words", "\t1234", "\u{A0}1234", "не найден", "\u{1d}91EE11", "\u{7f}abc", "\u{1F4E6}abc"]
            .iter()
            .map(|after| format!("{start}abcdefghijkl{after}"))
            .collect();
    texts.extend([start.clone(), format!("{start} {SERIAL}"), format!("({start}"), format!("(01){}(21)abcdefghijkl", good(1))]);
    finds_nothing(&texts);
}

#[test]
fn other_long_numbers_are_not_codes() {
    let right = good(1);
    finds_nothing(&[
        right.clone(),
        format!("02{right}21{SERIAL}"),
        format!("01{right}22{SERIAL}"),
        format!("01{} 21{SERIAL}", &right[..13]),
        format!("01{right} 21{SERIAL}"),
        format!("01{}21{SERIAL}", &right[1..]),
    ]);
}

#[test]
fn nothing_is_taken_from_inside_a_code_or_a_package() {
    // внутри хвоста кода — «номер заказа»
    let (one, short) = (mark(1, ";;12345-abc-26;;;;;;"), mark(1, ";12345-abc-26"));
    // внутри упаковки — «01», GTIN с верной цифрой и «21»; следующие знаки тоже годились бы коду
    let box_with_a_code = format!("0001{}2107Me1", good(2));
    assert_eq!(box_with_a_code.len(), 25, "проверка сама: это номер упаковки");
    finds(vec![
        (format!("Код {one}, срочно"), vec![code(&one)]),
        (format!("Код {short}, срочно"), vec![code(&short)]),
        (format!("{box_with_a_code};{ORDER}"), vec![package(&box_with_a_code), order(ORDER)]),
        (format!("{box_with_a_code}{}", ";".repeat(30)), vec![package(&box_with_a_code)]),
    ]);
}

#[test]
fn numbers_come_in_order_of_appearance_and_once() {
    let (one, other, a_code, wms) = (pack(1, "Me1"), pack(2, "Me1"), mark(1, SERIAL), "WMS00012345");
    let text = format!(
        "Код {a_code} из упаковки {one}, заказ {ORDER}.\nЗаказ аб000123 – приход – 26, код (01){}(21){SERIAL},\n\
         упаковки {other} и {one}; {wms}, wms00012345; АБ000124-ПРИХОД-26 {a_code}",
        good(1)
    );
    let expected = [code(&a_code), package(&one), order(ORDER), package(&other), order(wms), order("АБ000124-ПРИХОД-26")];
    finds(vec![(text, expected.to_vec())]);
}

#[test]
fn ordinary_words_and_numbers_are_not_numbers_of_an_order() {
    finds_nothing(&owned(&[
        "",
        "Здравствуйте! Принтер на складе не печатает, заявка 700001 от 01.12.2026, тел. 8-800-000-00-00",
        "ИНН 0000000000, счёт 00000000000000000000, EAN 4600000000008",
        "9b2f6c1e-0000-4000-8000-000000000001",
        "12345678-abcd-4000-8000-000000000001",
        "2026-12-29T10:00:00+03:00",
        "http://mark.example.ru/base/hs/exchange/orders?from=000123",
        "Win32-x64-26",
        "- - - — – 01 21 00 (01) (21)",
    ]));
}

#[test]
fn thousands_of_numbers() {
    let count = 100_000;
    let found = within(Duration::from_secs(30), "сто тысяч номеров, и каждый дважды", move || {
        let line = |n: usize| format!("АБ{n:06}-ПРИХОД-26\n");
        let once: String = (1..=count).map(line).collect();
        numbers(&format!("{once}{once}"))
    });
    assert_eq!(found.len(), count);
    assert_eq!(found.last(), Some(&order("АБ100000-ПРИХОД-26")));
}

#[test]
fn a_megabyte_of_anything_ends_soon() {
    // срок щедрый (сборка отладочная, машина занята): за него успевает поиск, что идёт по тексту раз, но не тот, что возвращается
    // с каждого знака — у него здесь сотни миллиардов шагов
    let (starts, long, short) = (start(1), mark(1, SERIAL), mark(1, SHORT_SERIAL));
    let spaces = " ".repeat(1000);
    let units = [
        "7",
        "0",
        "01",
        "00",
        "(01)",
        "21",
        "Я",
        "z",
        " ",
        "-",
        "12345-",
        "12345 ",
        "АБ12345-ПРИ",
        "АБ12345 - ",
        "WMS",
        "WMS0000000",
        starts.as_str(),
        long.as_str(),
        short.as_str(),
        spaces.as_str(),
    ];
    for unit in units {
        let text = format!("{}\n{REAL}", unit.repeat(1_000_000 / unit.len()));
        let found = within(Duration::from_secs(10), &format!("мегабайт из «{}»", unit.trim()), move || numbers(&text));
        assert_eq!(found.last(), Some(&order(REAL)), "мегабайт из «{}», а за ним номер", unit.trim());
    }
    // и одно тире после мегабайта пробелов
    let text = format!("АБ12345{}-", " ".repeat(1_000_000)).repeat(2) + "\n" + REAL;
    assert_eq!(within(Duration::from_secs(10), "пробелы и тире", move || numbers(&text)), [order(REAL)]);
}

/// Чем номер обязан быть — по правилам карточки, без поиска.
fn well_formed(number: &Number) -> bool {
    let digits = |s: &str, min: usize, max: usize| (min..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    // после приведения латинских двойников не остаётся
    let letter = |c: char| matches!(c, 'А'..='Я' | 'Ё') || (c.is_ascii_uppercase() && !"ABCEHKMOPTX".contains(c));
    match number {
        Number::Order(s) if s.starts_with("WMS") && !s.contains('-') => digits(&s[3..], 8, 12),
        Number::Order(s) => {
            let parts: Vec<&str> = s.split('-').collect();
            let [head, kind, year] = parts[..] else { return false };
            let (letters, rest) = head.split_at(head.find(|c: char| c.is_ascii_digit()).unwrap_or(head.len()));
            let kinds = kind.chars().count();
            letters.chars().count() <= 4
                && (3..=8).contains(&kinds)
                && letters.chars().chain(kind.chars()).all(letter)
                && digits(rest, 5, 11)
                && digits(year, 2, 2)
        }
        Number::Package(s) => {
            s.is_ascii()
                && matches!(s.len(), 24 | 25)
                && s.starts_with("00")
                && digits(&s[..22], 22, 22)
                && s[22..].bytes().all(|b| b.is_ascii_alphanumeric())
        }
        Number::Code(s) => {
            matches!(s.len(), 31 | 38)
                && s.bytes().all(|b| b.is_ascii_graphic())
                && s.starts_with("01")
                && digits(&s[2..16], 14, 14)
                && gtin(s[2..15].parse().unwrap()) == s[2..16]
                && &s[16..18] == "21"
        }
    }
}

#[test]
fn whatever_the_text_only_real_numbers_come_out() {
    // тексты из кусков номеров вперемешку: не упасть посреди знака, не взять кривого, не повторить, и найденное находится снова
    let (one, two) = (good(1), good(2));
    let (start, written) = (start(1), format!("(01){two}(21)"));
    let pieces = [
        &start,
        &written,
        "01",
        "21",
        "00",
        "24",
        "-",
        "–",
        " - ",
        " ",
        "\u{A0}",
        "\n",
        "АБ",
        "ПРИХОД",
        "abc",
        "WMS",
        "Me1",
        "ME",
        "(01)",
        "(21)",
        "\u{1d}",
        "26",
        "12345",
        "000123",
        "00012345",
        "7",
        "Ж",
        "\u{1F4E6}",
        "ё",
        ";",
        "_",
        SHORT_SERIAL,
        "KLMNOPq",
        "000000000000000001",
        &one,
        &two,
    ];
    let mut seed = 20_261_229_u64;
    let mut next = |max: usize| {
        // xorshift: тексты каждый раз те же
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % max as u64) as usize
    };
    let mut kinds = [0usize; 3];
    for _ in 0..60_000 {
        let text: String = (0..3 + next(14)).map(|_| pieces[next(pieces.len())]).collect();
        let found = numbers(&text);
        let unique: HashSet<&Number> = found.iter().collect();
        assert_eq!(unique.len(), found.len(), "повтор: {text:?} → {found:?}");
        let mut again = String::new();
        for number in &found {
            assert!(well_formed(number), "не номер: {text:?} → {number:?}");
            let (kind, written) = match number {
                Number::Order(s) => (0, s),
                Number::Package(s) => (1, s),
                Number::Code(s) => (2, s),
            };
            kinds[kind] += 1;
            again.push_str(written);
            again.push('\n');
        }
        assert_eq!(numbers(&again), found, "найденное не находится снова: {text:?}");
    }
    assert!(kinds.iter().all(|n| *n > 20), "проверка сама: номера в этих текстах есть, заказов, упаковок и кодов {kinds:?}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 2. Ответ
// ---------------------------------------------------------------------------------------------------------------------

/// Код, как его пишет сервер: base64.
fn sent_code(n: u64) -> String {
    base64_of(&full_code(n))
}

fn full_code(n: u64) -> String {
    mark(1, &format!("s{n:019}"))
}

#[track_caller]
fn read(body: &Value) -> Answer {
    read_text(&body.to_string())
}

#[track_caller]
fn read_text(body: &str) -> Answer {
    answer(body.as_bytes()).unwrap_or_else(|e| panic!("ответ не прочитан ({e}): {}", body.chars().take(300).collect::<String>()))
}

fn inside(packages: usize, codes: usize) -> Inside {
    Inside { packages, codes }
}

fn packages<const N: usize>(expected: [(&str, Inside); N]) -> HashMap<String, Inside> {
    expected.into_iter().map(|(number, inside)| (number.to_string(), inside)).collect()
}

fn codes(expected: impl IntoIterator<Item = u64>) -> HashSet<String> {
    expected.into_iter().map(full_code).collect()
}

/// Заказ: два товара; у первого паллета с двумя коробками и кодом россыпью, у второго — код без упаковки.
fn whole_order() -> Value {
    json!({
        "OrderNo": ORDER,
        "Date": "2026-12-01T10:20:30",
        "Kind": "in",
        "goods": [
            {"Article": "A-1", "Count": 6, "Parts": [{
                "PckgNo": "pallet",
                "Inner": [
                    {"PckgNo": "box 1", "markingCodes": [sent_code(1), sent_code(2)]},
                    {"PckgNo": "box 2", "markingCodes": [sent_code(3), sent_code(4), sent_code(5)]},
                ],
                "markingCodes": [sent_code(6)],
            }]},
            {"Article": "A-2", "Count": 1, "Parts": [{"markingCodes": [sent_code(7)]}]},
        ],
    })
}

#[test]
fn an_order_is_counted() {
    let expected = Answer {
        said: String::new(),
        order: Some(ORDER.into()),
        date: Some("2026-12-01T10:20:30".into()),
        goods: 2,
        packages: packages([("pallet", inside(2, 6)), ("box 1", inside(0, 2)), ("box 2", inside(0, 3))]),
        codes: codes(1..=7),
        unread: 0,
    };
    assert_eq!(read(&whole_order()), expected);
}

#[test]
fn a_byte_order_mark_does_not_spoil_the_data() {
    let mut body = vec![0xEF, 0xBB, 0xBF];
    body.extend(whole_order().to_string().into_bytes());
    let got = answer(&body).expect("ответ с BOM — тоже данные");
    assert_eq!((got.said.as_str(), got.goods, got.packages.len(), got.codes.len()), ("", 2, 3, 7));
}

#[test]
fn a_package_counts_everything_below_it() {
    // между упаковками — сколько угодно промежуточных слоёв с чужими именами
    let body = json!({"a": {"PckgNo": "outer", "b": [[{"c": {"PckgNo": "middle", "d": {"e": [
        {"PckgNo": "inner", "f": {"markingCodes": [sent_code(1), sent_code(2)]}}, {"markingCodes": [sent_code(3)]}
    ]}}}]], "g": {"markingCodes": [sent_code(4)]}}});
    let got = read(&body);
    assert_eq!(got.packages, packages([("outer", inside(2, 4)), ("middle", inside(1, 3)), ("inner", inside(0, 2))]));
    assert_eq!((got.goods, got.codes), (0, codes(1..=4)));
}

#[test]
fn a_package_met_twice_is_one_package_with_all_its_codes() {
    // паллета с двумя товарами названа у каждого из них
    let part = |n: u64| json!({"PckgNo": "pallet", "markingCodes": [sent_code(n), sent_code(n + 1)]});
    let got = read(&json!({"goods": [{"Parts": [part(1)]}, {"Parts": [part(3)]}]}));
    assert_eq!(got.packages, packages([("pallet", inside(0, 4))]));
}

#[test]
fn whatever_the_root_is() {
    let part = json!({"PckgNo": "box", "markingCodes": [sent_code(1)]});
    let counted = |body: Value| {
        let got = read(&body);
        (got.goods, got.packages.get("box").copied(), got.codes.len())
    };
    let one = Some(inside(0, 1));
    assert_eq!(counted(part.clone()), (0, one, 1), "упаковка");
    assert_eq!(counted(json!([part])), (0, one, 1), "список упаковок");
    assert_eq!(counted(json!([{"goods": [part, {}]}, {"goods": [{}]}])), (3, one, 1), "список заказов");
    assert_eq!(counted(json!({"Data": {"Orders": [{"goods": [{"x": part}]}]}})), (1, one, 1), "заказ глубоко внутри");
    assert_eq!(counted(json!({"markingCodes": [sent_code(1)]})), (0, None, 1), "одни коды");
    for scalar in ["null", "true", "17", "-1.5e10", "\"\"", "[]", "{}", " [ ] "] {
        let got = read_text(scalar);
        assert_eq!((got.goods, got.packages.len(), got.codes.len(), got.unread), (0, 0, 0, 0), "{scalar}: считать нечего");
    }
}

#[test]
fn only_the_root_names_the_order() {
    let got = read(&json!({"goods": [{"OrderNo": "чужой", "Date": "вчера"}]}));
    assert_eq!((got.goods, got.order, got.date), (1, None, None));
}

#[test]
fn a_code_that_cannot_be_read_is_still_counted() {
    use base64::Engine;
    let not_text = base64::engine::general_purpose::STANDARD.encode([0xFF, 0xFE, 0x00, 0xC3]);
    let got = read(&json!({"PckgNo": "box", "markingCodes": [sent_code(1), "не base64", "%%%", not_text, sent_code(2)]}));
    assert_eq!((got.codes, got.unread), (codes(1..=2), 3), "прочитанные — в поиск, остальные — только в счёт");
    assert_eq!(got.packages, packages([("box", inside(0, 5))]), "и внутри упаковки посчитаны все");
}

#[test]
fn a_code_keeps_every_sign() {
    // после разбора — те же знаки, что искать в заявке: кавычки, «&» и разделитель групп
    let texts =
        [mark(1, "5\";'<b>&amp;|,.:)(!#"), mark(1, "5\";'<b>&amp;|"), format!("партия 7{}91EE11", char::from(29)), "а\u{0}б".to_string()];
    let got = read(&json!({"markingCodes": texts.iter().map(|text| base64_of(text)).collect::<Vec<_>>()}));
    assert_eq!((got.codes, got.unread), (texts.into_iter().collect(), 0));
}

#[test]
fn fields_of_another_type_are_passed_by() {
    let got = read(&json!({
        "OrderNo": 5,
        "Date": null,
        "goods": null,
        "Parts": [
            {"PckgNo": 7, "markingCodes": [sent_code(1)]},
            {"PckgNo": null, "markingCodes": "не список"},
            {"PckgNo": ["x"], "markingCodes": {"a": "не список"}},
            {"PckgNo": "box", "markingCodes": [null, 1, true, sent_code(2)]},
        ],
    }));
    assert_eq!((got.order, got.date, got.goods), (None, None, 0));
    assert_eq!(got.packages, packages([("box", inside(0, 1))]), "номер упаковки — только строка");
    assert_eq!((got.codes, got.unread), (codes(1..=2), 0), "код — только строка, и код без номера упаковки не потерян");
}

/// `depth` вложенных скобок, в самой глубокой — код.
fn deep(depth: usize, list: bool) -> String {
    let codes = format!("{{\"markingCodes\":[\"{}\"]}}", sent_code(1));
    let (open, close) = if list { ("[", "]") } else { ("{\"a\":", "}") };
    format!("{}{codes}{}", open.repeat(depth - 2), close.repeat(depth - 2))
}

#[test]
fn as_deep_as_sixty_four() {
    for list in [true, false] {
        for depth in [2, 63, 64] {
            let got = answer(deep(depth, list).as_bytes());
            assert_eq!(got.map(|a| a.codes), Ok(codes([1])), "глубина {depth}, списки: {list}");
        }
    }
}

/// Глубина считается скобками, где бы они ни стояли: в словах, в товарах, среди кодов.
#[test]
fn the_sixty_fifth_bracket_is_the_first_too_deep() {
    let shapes: [(&str, &str, &str, usize); 4] = [
        ("слова", "[\"слово\"", "]", 1),
        ("товары", "{\"goods\":[{\"a\":1}", "]}", 3),
        ("среди кодов", "{\"markingCodes\":[{\"a\":1}", "]}", 3),
        ("товары в товарах", "{\"goods\":[{\"goods\":[1]}", "]}", 4),
    ];
    for (what, open, close, own) in shapes {
        for (depth, fits) in [(64, true), (65, false)] {
            let outer = depth - own;
            let text = format!("{}{open}{close}{}", "[".repeat(outer), "]".repeat(outer));
            assert_eq!(answer(text.as_bytes()).is_ok(), fits, "{what}: скобок {depth}");
        }
    }
}

#[test]
fn deeper_than_sixty_four_is_an_error() {
    // не слова сервера и не паника: и чуть глубже, и так, что кончился бы стек
    for list in [true, false] {
        for depth in [65, 66, 100, 127, 128, 129, 200, 5_000, 300_000] {
            let got = within(Duration::from_secs(30), "глубокий ответ", move || answer(deep(depth, list).as_bytes()));
            let why = got.expect_err(&format!("глубина {depth}, списки: {list}"));
            assert_eq!(why, "ответ вложен глубже 64 уровней — не читаю", "глубина {depth}, списки: {list}");
        }
    }
}

#[test]
fn a_broken_answer_is_not_a_panic() {
    // оборванный, склеенный, с нулями, с половиной знака: данных в нём нет, а слова есть
    let whole = whole_order().to_string();
    let bodies: Vec<Vec<u8>> = vec![
        whole.as_bytes()[..whole.len() - 5].to_vec(),
        format!("{whole}{whole}").into_bytes(),
        format!("{whole}\u{0}").into_bytes(),
        b"\x00\x00\x00\x00 word".to_vec(),
        b"word \xFF\xFE\xD0".to_vec(),
        b"[1e999999999, word]".to_vec(),
        format!("{{\"a\":\"{}\"}}", ["\\", "ud800"].concat()).into_bytes(),
        "[".repeat(1_000_000).into_bytes(),
    ];
    for body in bodies {
        let start = String::from_utf8_lossy(&body[..body.len().min(40)]).into_owned();
        let last = body.len() == 1_000_000;
        match within(Duration::from_secs(30), "битый ответ", move || answer(&body)) {
            Ok(got) => {
                assert_eq!((got.goods, got.packages.len(), got.codes.len()), (0, 0, 0), "{start:?}: считать нечего");
                assert!(!got.said.is_empty(), "{start:?}: слова сервера не потеряны");
            }
            // миллион незакрытых скобок — и слишком глубоко, и не json
            Err(why) => assert!(last && !why.is_empty(), "{start:?}: {why}"),
        }
    }
}

#[test]
fn an_answer_of_thirty_two_megabytes_is_counted() {
    let (boxes, each) = (600, 1000);
    let body: String = (0..boxes)
        .map(|b| {
            let codes: Vec<String> = (0..each).map(|n| format!("\"{}\"", sent_code(b * each + n))).collect();
            format!("{{\"PckgNo\":\"box {b}\",\"markingCodes\":[{}]}}", codes.join(","))
        })
        .collect::<Vec<_>>()
        .join(",");
    let body = format!("{{\"goods\":[{{\"PckgNo\":\"pallet\",\"Inner\":[{body}]}}]}}");
    assert!((30 << 20..=32 << 20).contains(&body.len()), "проверка сама: байт {}", body.len());
    let got = within(Duration::from_secs(120), "32 МБ кодов", move || answer(body.as_bytes())).expect("большой ответ прочитан");
    let total = (boxes * each) as usize;
    assert_eq!((got.goods, got.packages.len(), got.codes.len()), (1, boxes as usize + 1, total));
    assert_eq!(got.packages["pallet"], inside(boxes as usize, total));
}

#[test]
fn thirty_two_megabytes_of_rubbish_end_soon() {
    let of = |start: &str, unit: &str| format!("{start}{}", unit.repeat((32 << 20) / unit.len()));
    let bodies = [
        of("words ", "a"),
        of("words ", " "),
        of("words ", "\n"),
        of("words ", "\u{0}"),
        of("words ", "&"),
        of("<html>words ", "<"),
        of("<html>words ", "<p>"),
        of("<html>words ", "<!--"),
        of("<html>words ", "<td>x</td>"),
        of("<html>words ", "&#"),
    ];
    for body in bodies {
        let start: String = body.chars().take(20).collect();
        let got = within(Duration::from_secs(60), &format!("32 МБ {start:?}"), move || answer(body.as_bytes()));
        let said = got.expect("это слова, а не ошибка").said;
        assert!(said.starts_with("words") && said.chars().count() <= 500, "{start:?}: {said:?}");
    }
}

#[test]
fn an_empty_answer_has_nothing_in_it() {
    for body in ["", " ", "\r\n"] {
        let got = read_text(body);
        assert_eq!((got.goods, got.packages.len(), got.codes.len(), got.unread, got.order), (0, 0, 0, 0, None), "{body:?}");
    }
}

/// Слова сервера, если он ответил ими.
#[track_caller]
fn said(body: &str) -> String {
    let got = read_text(body);
    assert_eq!((got.goods, got.packages.len(), got.codes.len()), (0, 0, 0), "в словах считать нечего: {body}");
    got.said
}

/// Данных нет, а слова есть — в json они или нет: «упаковок 0» вместо причины обмануло бы.
#[test]
fn words_inside_json_are_words_of_the_server() {
    assert_eq!(said(r#""Нет такого документа""#), "Нет такого документа");
    assert_eq!(
        said(r#"{"Error":"Нет такого документа","Code":7,"Details":{"Hint":"проверьте номер"}}"#),
        "Нет такого документа; проверьте номер"
    );
    assert_eq!(said(r#"["первое","","второе"]"#), "первое; второе");
    assert_eq!(said(r#"{"ok":false,"count":0}"#), r#"{"ok":false,"count":0}"#, "слов нет — как есть");
    let long = said(&json!({"Error": "ё".repeat(900)}).to_string());
    assert!(long.chars().count() <= 500, "и здесь не больше 500 знаков: {}", long.chars().count());
    // заказ есть, а товаров в нём нет — это данные, а не слова
    let got = read(&json!({"OrderNo": ORDER, "Type": "in", "goods": []}));
    assert_eq!((got.said.as_str(), got.order.as_deref(), got.goods), ("", Some(ORDER), 0));
}

/// Угловая скобка ещё не страница, а слово о теге — тем более.
#[test]
fn words_with_brackets_are_not_a_page() {
    assert_eq!(said("<номер> не найден"), "<номер> не найден");
    assert_eq!(said("Нет тега </goods> в ответе"), "Нет тега </goods> в ответе");
    assert_eq!(said("<b>Нет</b> такого документа"), "Нет такого документа", "а это страница");
}

/// У страницы слова начинаются далеко: сперва оформление.
#[test]
fn words_of_a_page_stand_after_its_styles() {
    let page = format!("<html><head><style>{}</style></head><body>Нет такого документа</body></html>", "p{color:red}".repeat(5_000));
    assert_eq!(said(&page), "Нет такого документа");
}

/// Строки, отступы и нечитаемые знаки сервера — один пробел.
#[test]
fn words_come_in_one_line() {
    assert_eq!(said("Нет   такого\r\n\tдокумента"), "Нет такого документа", "пробелы и переводы строки");
    assert_eq!(said("Нет\u{1}такого\u{a0}\u{a0}документа"), "Нет такого документа", "управляющий знак и неразрывные пробелы");
}

#[test]
fn nothing_at_all_is_called_so() {
    for body in ["", " ", "\r\n", "null", "{}", "[]", " [ ] ", "\"\""] {
        assert_eq!(said(body), "пустой ответ", "{body:?}");
    }
}

#[test]
fn a_package_without_a_number_is_not_a_package() {
    let got = read(&json!({"goods": [{"PckgNo": "", "markingCodes": [sent_code(1)]}, {"PckgNo": "  ", "x": [{"PckgNo": "box"}]}]}));
    assert_eq!((got.packages, got.codes.len()), (packages([("box", inside(0, 0))]), 1), "коды из неё — в счёт");
}

/// Коды ответа, какими их помнит разбор.
fn kept(sent: &[String]) -> HashSet<String> {
    let got = read(&json!({"markingCodes": sent.iter().map(|text| base64_of(text)).collect::<Vec<_>>()}));
    assert_eq!(got.unread, 0, "все прочитаны: {sent:?}");
    got.codes
}

/// Каждый код ответа запомнен так, как ждали; показывает все расхождения сразу.
#[track_caller]
fn keeps(cases: &[(String, String)]) {
    let wrong: Vec<String> = cases
        .iter()
        .map(|(sent, expected)| (sent, expected, kept(std::slice::from_ref(sent))))
        .filter(|(_, expected, got)| *got != HashSet::from([expected.to_string()]))
        .map(|(sent, expected, got)| format!("{sent:?}\n   запомнен: {got:?}\n   ждали:    {expected:?}"))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Сервер отдаёт код и с криптохвостом, а в заявке его обычно нет: код — то, что до знака GS.
#[test]
fn a_crypto_tail_does_not_hide_the_code() {
    let middle = format!("{}{}", start(1), &SERIAL[..17]);
    let cases = [mark(1, SERIAL), mark(1, SHORT_SERIAL), middle].map(|one| (format!("{one}\u{1d}{CRYPTO}"), one));
    keeps(&cases);
    assert_eq!(kept(&[cases[0].0.clone(), cases[0].1.clone()]).len(), 1, "с хвостом и без него — один и тот же код");
}

#[test]
fn a_crypto_tail_without_its_separator() {
    // знак GS потерялся: от длинного — 38 знаков, а короче — как прислан, серийный номер бывает любым до двадцати
    let (long, short) = (mark(1, SERIAL), mark(1, SHORT_SERIAL));
    let as_sent = |len: usize| (long[..len].to_string(), long[..len].to_string());
    keeps(&[
        (format!("{long}{CRYPTO}"), long.clone()),
        (format!("{long}9"), long.clone()),
        (format!("{short}91EE119"), format!("{short}91EE119")),
        (short.clone(), short.clone()),
        as_sent(38),
        as_sent(37),
        as_sent(35),
        as_sent(32),
    ]);
}

/// Первый знак GS потерялся, а второй, перед «92», на месте: до него — код и ещё шесть чужих знаков. Серийный номер длиннее двадцати не
/// бывает, и остаться с чужими знаками — ложное «нет» обычному коду заявки.
#[test]
fn a_crypto_tail_with_only_its_second_separator() {
    let (long, tail) = (mark(1, SERIAL), "91EE11\u{1d}92abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQR=");
    keeps(&[(format!("{long}{tail}"), long.clone())]);
    let got = read(&json!({"goods": [{"markingCodes": [base64_of(&format!("{long}{tail}"))]}]}));
    let told = summary(&order(ORDER), &got, &[code(&long)]);
    assert_eq!(told.lines().last(), Some("Код 09520000000011…Pg4x — есть"));
}

#[test]
fn what_is_not_a_code_in_the_list_is_kept_as_sent() {
    // начало не то или до знака GS слишком мало: резать нечего
    let right = good(1);
    let wrong = format!("{}{}", &right[..13], (right.as_bytes()[13] - b'0' + 1) % 10);
    let texts = [
        format!("01{wrong}21{SERIAL}\u{1d}{CRYPTO}"),
        format!("01{wrong}21{SERIAL}{CRYPTO}"),
        format!("02{right}21{SERIAL}\u{1d}{CRYPTO}"),
        format!("01{right}22{SERIAL}{CRYPTO}"),
        format!("{}{}\u{1d}{CRYPTO}", start(1), &SERIAL[..12]),
        pack(1, "Me1"),
        "длинное слово, которое кодом не было и которое никто не режет".to_string(),
    ];
    keeps(&texts.map(|text| (text.clone(), text)));
}

#[test]
fn a_hostile_code_is_not_a_panic() {
    // кириллица в серийном номере: предел в 38 приходится на середину знака
    for lead in ["", "a", "ab"] {
        for tail in ["ж".repeat(40), format!("{}\u{1d}91", "ж".repeat(40)), "\u{1F4E6}".repeat(20)] {
            let got =
                within(Duration::from_secs(30), "код с кириллицей", move || kept(&[format!("{}{lead}{tail}", start(1))]));
            assert_eq!(got.len(), 1, "код посчитан: {got:?}");
        }
    }
}

#[test]
fn an_answer_in_words_is_kept_as_it_is() {
    let words = [
        "Нет такого документа: АБ000123-ПРИХОД-26. Проверьте номер!",
        "Укажите <OrderNo> или <PalletNumber>",
        "5 документов < 6 & \"много\"",
    ];
    for text in words {
        assert_eq!(said(text), text);
        assert_eq!(said(&format!("\u{feff}\r\n{text}\r\n")), text, "без BOM и пустых строк по краям");
    }
}

#[test]
fn the_words_take_one_line() {
    assert_eq!(said("Нет такого документа.\r\nПроверьте номер.\n\nИ год."), "Нет такого документа. Проверьте номер. И год.");
}

#[test]
fn a_page_is_shown_by_its_words() {
    let page = "<!DOCTYPE html>\r\n<html><head><title>Ошибка</title><style>p{color:red}</style></head><body><h1>Нет доступа</h1>\
                <p>Склад &laquo;Север&raquo; закрыт</p><script>alert(1)</script></body></html>";
    let text = said(page);
    for word in ["Ошибка", "Нет доступа", "Склад «Север» закрыт"] {
        assert!(text.contains(word), "нет слов «{word}»: {text}");
    }
    for extra in ['<', '>', '{', '\n', '\r'] {
        assert!(!text.contains(extra), "лишнее {extra:?}: {text}");
    }
    assert!(!text.contains("alert") && !text.contains("html"), "{text}");
}

#[test]
fn the_words_are_not_endless() {
    let line = "слово и ещё ";
    let exact: String = line.chars().cycle().take(499).chain(['.']).collect();
    assert_eq!(said(&exact), exact, "ровно 500 знаков — целиком");
    let long = said(&line.repeat(1000));
    assert!(long.chars().count() <= 500, "знаков {}", long.chars().count());
    assert!(long.starts_with(&exact[..exact.char_indices().nth(480).unwrap().0]), "начало на месте: {long}");
    let page = said(&format!("<html><body><p>{}</p></body></html>", line.repeat(1000)));
    assert!(page.chars().count() <= 500 && page.starts_with("слово и ещё слово"), "и у страницы: {page}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 3. Сводка
// ---------------------------------------------------------------------------------------------------------------------

/// Как в сводке назван номер: упаковка — целиком, код — коротко: GTIN и четыре последних знака (история, решение 5).
fn named(number: &Number) -> String {
    match number {
        Number::Order(s) => s.clone(),
        Number::Package(s) => format!("Упаковка {s}"),
        Number::Code(s) => format!("Код {}…{}", &s[2..16], &s[s.len() - 4..]),
    }
}

/// Неразрывный пробел между тысячами, как везде в программе (`search::thousands`).
fn nbsp(text: &str) -> String {
    text.replace('_', "\u{A0}")
}

/// Ответ с этими упаковками (`внутри` — у каждой) и кодами.
fn having(packed: &[&str], within: Inside, codes: &[&str]) -> Answer {
    Answer {
        order: Some(ORDER.into()),
        goods: 3,
        packages: packed.iter().map(|p| (p.to_string(), within)).collect(),
        codes: codes.iter().map(|c| c.to_string()).collect(),
        ..Answer::default()
    }
}

#[test]
fn an_order_in_one_line() {
    let full = Answer {
        order: Some(ORDER.into()),
        goods: 3,
        packages: (0..214).map(|n| (pack(n, "Me1"), inside(0, 0))).collect(),
        codes: (0..12_480).map(full_code).collect(),
        ..Answer::default()
    };
    let expected = nbsp("АБ000123-ПРИХОД-26: артикулов 3, упаковок 214, кодов 12_480");
    assert_eq!(summary(&order(ORDER), &full, &[]), expected);
    assert_eq!(summary(&order(ORDER), &full, &[order(ORDER), order("АБ000124-ПРИХОД-26")]), expected, "другие заказы заявки — не сюда");
    let more = Answer { goods: 1_234_567, packages: (0..1000).map(|n| (pack(n, "Me1"), inside(0, 0))).collect(), ..Answer::default() };
    let expected = nbsp("АБ000123-ПРИХОД-26: артикулов 1_234_567, упаковок 1_000, кодов 0");
    assert_eq!(summary(&order(ORDER), &more, &[]), expected);
}

#[test]
fn unreadable_codes_are_in_the_count() {
    let got = read(&json!({"goods": [{"markingCodes": [sent_code(1), "%%%", sent_code(2)]}]}));
    assert_eq!(summary(&order(ORDER), &got, &[]), "АБ000123-ПРИХОД-26: артикулов 1, упаковок 0, кодов 3");
}

#[test]
fn the_packages_and_codes_of_the_ticket_are_looked_up() {
    let (here, gone) = (pack(1, "Me1"), pack(2, "Me1"));
    let (found, lost) = (mark(1, SERIAL), mark(2, "5abcdefghijklmnoQh5y"));
    let got = having(&[&here], inside(10, 200), &[&found]);
    // в заявке код раньше упаковки, а в сводке — упаковки, потом коды
    let ticket = [code(&lost), package(&gone), order(ORDER), code(&found), package(&here)];
    let expected = [
        "АБ000123-ПРИХОД-26: артикулов 3, упаковок 1, кодов 1".to_string(),
        format!("Упаковка {gone} — нет"),
        format!("Упаковка {here} — есть, внутри упаковок 10, кодов 200"),
        "Код 09520000000028…Qh5y — нет".to_string(),
        "Код 09520000000011…Pg4x — есть".to_string(),
    ];
    assert_eq!((good(1), good(2)), ("09520000000011".into(), "09520000000028".into()), "проверка сама");
    assert_eq!(summary(&order(ORDER), &got, &ticket), expected.join("\n"));
}

#[test]
fn a_package_of_another_case_is_another_package() {
    let got = having(&[&pack(1, "ME1")], inside(0, 20), &[]);
    let line = summary(&order(ORDER), &got, &[package(&pack(1, "Me1"))]).lines().last().unwrap_or("").to_string();
    assert_eq!(line, format!("Упаковка {} — нет", pack(1, "Me1")));
}

#[test]
fn thousands_inside_a_package() {
    let here = pack(1, "Me1");
    let got = having(&[&here], inside(1000, 20_000), &[]);
    let line = summary(&order(ORDER), &got, &[package(&here)]).lines().last().unwrap_or("").to_string();
    assert_eq!(line, nbsp(&format!("Упаковка {here} — есть, внутри упаковок 1_000, кодов 20_000")));
}

#[test]
fn a_code_is_never_written_whole() {
    let (found, short, lost) = (mark(1, SERIAL), mark(3, "5abcdefghRk6z"), mark(2, "5;\"<&|,'Q);:.,'#;\"<y"));
    let got = having(&[], inside(0, 0), &[&found, &short]);
    let text = summary(&order(ORDER), &got, &[code(&found), code(&short), code(&lost)]);
    let lines: Vec<&str> = text.lines().skip(1).collect();
    let third = format!("Код {}…Rk6z — есть", good(3));
    assert_eq!(lines, ["Код 09520000000011…Pg4x — есть", &third, "Код 09520000000028…;\"<y — нет"]);
}

/// Есть ли код заявки в ответе с этими кодами — по словам сводки.
#[track_caller]
fn is_here(ticket: &str, answered: &[&str]) -> bool {
    let text = summary(&order(ORDER), &having(&[], inside(0, 0), answered), &[code(ticket)]);
    match text.lines().nth(1).and_then(|line| line.rsplit_once(" — ")).map(|(_, end)| end) {
        Some("есть") => true,
        // похожий — ещё не этот
        Some("нет" | "похожий есть, сверьте") => false,
        _ => panic!("ни «есть», ни «нет»: {text}"),
    }
}

/// Ложное «нет» — худшее, что может сказать сводка: по нему человек пойдёт искать пропажу, которой не было.
#[test]
fn a_code_is_here_by_itself_by_its_start_or_by_its_part() {
    let (long, short, other) = (mark(1, SERIAL), mark(1, &SERIAL[..13]), mark(2, SERIAL));
    let missed: Vec<String> = [
        ("тот же код", long.as_str(), long.as_str()),
        ("тот же короткий", &short, &short),
        ("в заявке за коротким кодом стояло ещё семь знаков", &long, &short),
        ("из заявки скопирована часть кода", &short, &long),
        ("часть кода, который короче обычного", &short, &long[..35]),
        ("часть кода с одним лишним знаком", &short, &long[..32]),
    ]
    .iter()
    .filter(|(_, ticket, answered)| !is_here(ticket, &[&other, answered, "слова", ""]))
    .map(|(what, ticket, answered)| format!("{what}: в заявке {ticket}, в ответе {answered}"))
    .collect();
    assert!(missed.is_empty(), "код в ответе есть, а сводка сказала «нет»:\n{}", missed.join("\n"));
}

#[test]
fn a_code_that_only_looks_alike_is_not_here() {
    let (long, short) = (mark(1, SERIAL), mark(1, &SERIAL[..13]));
    // код, где знак номер `at` (с единицы) — другой
    let changed = |code: &str, at: usize| format!("{}~{}", &code[..at - 1], &code[at..]);
    let wrong: Vec<String> = [
        ("другой последний знак", long.as_str(), changed(&long, 38)),
        ("первые 31 — те же, дальше — нет", &long, changed(&long, 32)),
        ("короткий отличается последним знаком от начала длинного", &long, changed(&short, 31)),
        ("часть отличается последним знаком", &short, changed(&long, 31)),
        ("часть отличается первым знаком серийного номера", &short, changed(&long, 19)),
        ("короткие отличаются последним знаком", &short, changed(&short, 31)),
        ("тот же серийный номер у другого товара", &long, mark(2, SERIAL)),
        ("и часть его", &short, mark(2, SERIAL)),
        ("другой регистр", &long, format!("{}{}", start(1), SERIAL.to_uppercase())),
        ("в ответе только начало кода", &long, start(1)),
        ("в ответе на знак меньше", &short, short[..30].to_string()),
        ("пустой код в ответе", &long, String::new()),
        ("часть стоит не в начале", &short, format!("x{long}")),
    ]
    .iter()
    .filter(|(_, ticket, answered)| is_here(ticket, &[answered]))
    .map(|(what, ticket, answered)| format!("{what}: в заявке {ticket}, в ответе {answered}"))
    .collect();
    assert!(wrong.is_empty(), "кода в ответе нет, а сводка сказала «есть»:\n{}", wrong.join("\n"));
}

/// Начало (31 знак) то же, а целиком код не совпал: за кодом в заявке могли стоять чужие знаки. «Нет» здесь — догадка, поэтому и сказано
/// иначе; «есть» — тоже: так начинается и соседний код.
#[test]
fn a_code_with_the_same_beginning_is_called_similar() {
    let long = mark(1, SERIAL);
    let said = |ticket: &str, sent: &str| {
        let got = read(&json!({"markingCodes": [base64_of(sent)]}));
        summary(&order(ORDER), &got, &numbers(ticket)).lines().last().unwrap_or_default().to_string()
    };
    let similar = "похожий есть, сверьте";
    let glued = format!("{}\"],\"count\":1", mark(1, SHORT_SERIAL));
    let line = said(&glued, &format!("{}{CRYPTO}", mark(1, SHORT_SERIAL)));
    assert!(line.ends_with(similar) || line.ends_with("— есть"), "короткий код с чужими знаками за ним: {line}");
    assert!(said(&format!("{}\"],\"n\":1", &long[..34]), &long).ends_with(similar), "часть кода и чужие знаки");
    assert!(said(&format!("{}~", &long[..37]), &long).ends_with(similar), "другой последний знак");
    assert!(said(&format!("{}~{}", &long[..30], &long[31..]), &long).ends_with("— нет"), "другой тридцать первый");
    // и в числах за двадцатой строкой
    let far = |n: u64| mark(100 + n, SERIAL);
    let ticket: Vec<Number> =
        (0..20).map(|n| code(&far(n))).chain([code(&long), code(&format!("{}~", &long[..37])), code(&mark(2, SERIAL))]).collect();
    let told = summary(&order(ORDER), &having(&[], inside(0, 0), &[&long]), &ticket);
    assert_eq!(told.lines().last(), Some("и ещё 3: есть 1, похожих 1, нет 1"));
}

/// FNC1 в начале (GS1 DataMatrix) сканер отдаёт знаком GS: код — после него.
#[test]
fn a_separator_before_the_code_is_not_a_part_of_it() {
    let (gs, long) = (char::from(29), mark(1, SERIAL));
    keeps(&[(format!("{gs}{long}"), long.clone()), (format!("{gs}{gs}{long}{gs}{CRYPTO}"), long)]);
}

/// Весь путь: сервер прислал код так, человек записал его в заявке эдак — сводка говорит «есть», а о соседнем так не говорит.
#[test]
fn a_code_is_found_however_the_ticket_and_the_server_write_it() {
    let around = |one: &str, serial: &str| {
        vec![
            one.to_string(),
            format!("«{one}»"),
            format!("(\"{one}\"),"),
            format!("'{one}':"),
            format!("{one}\u{1d}{CRYPTO}"),
            format!("{one}{CRYPTO}"),
            format!("(01){}(21){serial}", good(1)),
            format!("(01){}(21){serial}\u{1d}(91)EE11", good(1)),
            format!("[\"{}\",\"{one}\"]", mark(7, "z1234567890123456789")),
            format!("{}{one}", mark(7, "z123456789012")),
        ]
    };
    let (long, short) = (mark(1, SERIAL), mark(1, SHORT_SERIAL));
    // обычный код — и целиком, и частью: оборван, сокращён многоточием
    let mut written = around(&long, SERIAL);
    written.extend((31..38).flat_map(|len| [long[..len].to_string(), format!("{}…", &long[..len]), format!("{}\n", &long[..len])]));
    let sent = [long.clone(), format!("{long}\u{1d}{CRYPTO}"), format!("{long}{CRYPTO}")];
    // и редкий, короткий: за ним — что угодно, и семь знаков, и больше
    let mut short_written = around(&short, SHORT_SERIAL);
    short_written.extend([
        format!("{short}\"],\"count\":1}}"),
        format!("{short}</td></tr>"),
        format!("(01){}(21){SHORT_SERIAL}(91)EE11(92)abc=", good(1)),
    ]);
    let short_sent = [short.clone(), format!("{short}\u{1d}{CRYPTO}")];

    // сосед того же товара: первые тринадцать знаков серийного номера — те же, дальше — другие
    let foreign = mark(1, &format!("{}ZZZZZZZ", &SERIAL[..13]));
    let mut missed = Vec::new();
    // с длинным кодом у соседа одно начало — «похожий», с коротким — ничего общего
    for (written, sent, neighbour) in [(&written, &sent[..], "сверьте"), (&short_written, &short_sent[..], "нет")] {
        for text in written {
            for sent in sent {
                let got = read(&json!({"goods": [{"markingCodes": [base64_of(&mark(8, SERIAL)), base64_of(sent)]}]}));
                let ticket: Vec<Number> = numbers(&format!("Код {text} и {foreign} тоже"));
                let ticket: Vec<Number> =
                    ticket.into_iter().filter(|number| !matches!(number, Number::Code(c) if c[2..16] == good(7))).collect();
                let told = summary(&order(ORDER), &got, &ticket);
                let ends: Vec<&str> = told.lines().skip(1).filter_map(|line| line.rsplit(' ').next()).collect();
                if ends != ["есть", neighbour] {
                    missed.push(format!("в заявке {text:?}, в ответе {sent:?}\n   {told}"));
                }
            }
        }
    }
    assert!(missed.is_empty(), "код в ответе есть, а сводка говорит не то:\n{}", missed.join("\n"));
}

#[test]
fn the_rest_is_counted_by_the_same_rule() {
    // двадцать чужих, а за ними — коды, которые есть целиком, началом и частью, и один похожий
    let (long, short) = (|n: u64| mark(n, SERIAL), |n: u64| mark(n, &SERIAL[..13]));
    let mut ticket: Vec<Number> = (100..120).map(|n| code(&long(n))).collect();
    ticket.extend([code(&long(1)), code(&long(2)), code(&short(3)), code(&short(4))]);
    let alike = long(4).replace('l', "~"); // «l» — тринадцатый знак серийного номера
    let got = having(&[], inside(0, 0), &[&long(1), &short(2), &long(3), &alike]);
    let told = summary(&order(ORDER), &got, &ticket);
    assert_eq!(told.lines().last(), Some("и ещё 4: есть 3, нет 1"));
}

#[test]
fn a_package_asked_for_itself() {
    let (asked, other, a_code) = (pack(1, "Me1"), pack(2, "Me1"), mark(1, SERIAL));
    let mut got = having(&[&asked], inside(10, 200), &[&a_code]);
    got.goods = 0;
    got.packages.extend((100..110).map(|n| (pack(n, "Me1"), inside(0, 20))));
    let first = format!("Упаковка {asked}: упаковок 10, кодов 200");
    // о самой себе второй строки нет, об остальных — как всегда
    let ticket = [order(ORDER), package(&asked), package(&other), code(&a_code)];
    let expected = [first.clone(), format!("Упаковка {other} — нет"), "Код 09520000000011…Pg4x — есть".to_string()];
    assert_eq!(summary(&package(&asked), &got, &ticket), expected.join("\n"));
    assert_eq!(summary(&package(&asked), &got, &[]), first);
}

#[test]
fn words_of_the_server_are_the_whole_summary() {
    // данных не было: сказать об упаковке «нет» — соврать
    let words = Answer { said: "Нет такого документа. Проверьте номер".into(), ..Answer::default() };
    let ticket = [order(ORDER), package(&pack(1, "Me1")), code(&mark(1, SERIAL))];
    assert_eq!(summary(&order(ORDER), &words, &ticket), "АБ000123-ПРИХОД-26: Нет такого документа. Проверьте номер");
    let expected = format!("Упаковка {}: Нет такого документа. Проверьте номер", pack(1, "Me1"));
    assert_eq!(summary(&package(&pack(1, "Me1")), &words, &ticket), expected);
}

/// Сводка заявки, где упаковок `packed` и кодов `coded`; есть в ответе — у кого номер не из `gone` (номера идут подряд: упаковки, коды).
fn crowd(packed: u64, coded: u64, gone: &[u64]) -> (Vec<String>, Vec<String>) {
    let ticket: Vec<Number> =
        (0..packed).map(|n| package(&pack(n, "Me1"))).chain((packed..packed + coded).map(|n| code(&mark(n, SERIAL)))).collect();
    let is_here = |n: usize| !gone.contains(&(n as u64));
    let mut got = having(&[], inside(0, 0), &[]);
    for number in ticket.iter().enumerate().filter(|(n, _)| is_here(*n)).map(|(_, number)| number) {
        match number {
            Number::Package(p) => drop(got.packages.insert(p.clone(), inside(0, 20))),
            Number::Order(c) | Number::Code(c) => drop(got.codes.insert(c.clone())),
        }
    }
    let line = |(n, number): (usize, &Number)| match (number, is_here(n)) {
        (Number::Package(_), true) => format!("{} — есть, внутри упаковок 0, кодов 20", named(number)),
        (_, true) => format!("{} — есть", named(number)),
        (_, false) => format!("{} — нет", named(number)),
    };
    let expected = ticket.iter().enumerate().take(20).map(line).collect();
    // коды в заявке стоят раньше упаковок: место в двадцатке — всё равно упаковкам
    let mut mixed = ticket.clone();
    mixed.rotate_left(packed as usize);
    let text = summary(&order(ORDER), &got, &mixed);
    (text.lines().skip(1).map(str::to_string).collect(), expected)
}

#[test]
fn twenty_numbers_are_named_and_the_rest_are_counted() {
    let (lines, expected) = crowd(12, 20, &[3, 13, 25, 31]);
    assert_eq!(lines[..lines.len().min(20)], expected, "двадцать строк");
    assert_eq!(lines[lines.len().min(20)..], ["и ещё 12: есть 10, нет 2"], "и остальные — числом");
}

#[test]
fn twenty_numbers_leave_no_rest() {
    let (lines, expected) = crowd(5, 15, &[4]);
    assert_eq!(lines, expected, "двадцать — это ещё все");
    let (lines, expected) = crowd(21, 0, &[]);
    assert_eq!(lines[..lines.len().min(20)], expected);
    assert_eq!(lines[lines.len().min(20)..], ["и ещё 1: есть 1, нет 0"], "двадцать первый — уже число");
}

// ---------------------------------------------------------------------------------------------------------------------
// Сервер из сырого сокета
// ---------------------------------------------------------------------------------------------------------------------

const LOGIN: &str = "склад-чтение";
/// Кавычки, «&», «<» и кириллица: страница и json запишут его каждый по-своему.
const PASSWORD: &str = "p@ss\"ворд\"&<7>";
/// Слово пароля, которого больше нигде нет: видно его — виден пароль.
const PASSWORD_WORD: &str = "ворд";
const PATH: &str = "base/hs/exchange/orders";
/// Срок, который не выйдет и на медленной машине: ответ есть всегда.
const LONG: Duration = Duration::from_secs(20);
/// Срок там, где ответа не будет: выйти он обязан.
const SHORT: Duration = Duration::from_millis(300);
/// Срок там, где начало ответа приходит, а конец — нет: успеть прочесть начало и дождаться срока.
const STALL: Duration = Duration::from_secs(3);

/// Запрос, прочитанный до конца: соединение (по счёту, с нуля), голова и тело.
#[derive(Clone, Debug)]
struct Got {
    connection: usize,
    head: String,
    body: Vec<u8>,
}

impl Got {
    fn line(&self) -> &str {
        self.head.lines().next().unwrap_or("")
    }

    /// Все заголовки: имена строчными.
    fn headers(&self) -> Vec<(String, String)> {
        let lines = self.head.lines().skip(1).filter_map(|l| l.split_once(':'));
        lines.map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect()
    }

    fn header(&self, name: &str) -> String {
        self.headers().into_iter().filter(|(k, _)| k == name).map(|(_, v)| v).collect::<Vec<_>>().join(" | ")
    }

    fn text(&self) -> String {
        String::from_utf8(self.body.clone()).expect("тело — UTF-8")
    }
}

/// Что сервер делает с соединением.
#[derive(Clone)]
enum Act {
    /// Закрыть, не прочитав ни байта.
    Slam,
    /// Прочитать запрос, отдать эти байты (хоть ни одного) и закрыть.
    Say(Vec<u8>),
    /// …отдать и молчать, пока клиент не уйдёт.
    SayAndHold(Vec<u8>),
    /// …отдать голову, а тело — по байту, 20 мс каждый.
    Drip(Vec<u8>, Vec<u8>),
    /// …отвечать на каждый запрос соединения и не закрывать его.
    KeepAlive(Vec<u8>),
}

#[derive(Clone)]
struct Server {
    url: String,
    got: Arc<Mutex<Vec<Got>>>,
    connections: Arc<AtomicUsize>,
}

impl Server {
    fn new(act: Act) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/{PATH}", listener.local_addr().unwrap());
        let server = Server { url, got: Arc::default(), connections: Arc::default() };
        let shared = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (shared, act) = (shared.clone(), act.clone());
                let connection = shared.connections.fetch_add(1, SeqCst);
                thread::spawn(move || shared.serve(stream, connection, &act));
            }
        });
        server
    }

    fn saying(answer: Vec<u8>) -> Server {
        Server::new(Act::Say(answer))
    }

    fn serve(&self, mut stream: TcpStream, connection: usize, act: &Act) {
        if matches!(act, Act::Slam) {
            return;
        }
        while let Some(request) = read_request(&mut stream, connection) {
            self.got.lock().unwrap().push(request);
            let mut say = |bytes: &[u8]| stream.write_all(bytes).and_then(|_| stream.flush()).is_ok();
            match act {
                Act::Slam => {}
                Act::KeepAlive(bytes) => {
                    say(bytes);
                    continue;
                }
                Act::Say(bytes) => {
                    say(bytes);
                }
                Act::SayAndHold(bytes) => {
                    say(bytes);
                    // молчать, пока клиент сам не закроет соединение
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                    let mut sink = [0u8; 64];
                    while stream.read(&mut sink).is_ok_and(|n| n > 0) {}
                }
                Act::Drip(head, body) => {
                    say(head);
                    for byte in body {
                        thread::sleep(Duration::from_millis(20));
                        if !say(&[*byte]) {
                            break;
                        }
                    }
                }
            }
            return;
        }
    }

    /// Соединений и прочитанных запросов.
    fn counts(&self) -> (usize, usize) {
        (self.connections.load(SeqCst), self.got.lock().unwrap().len())
    }

    /// Те же числа, когда дошло не меньше `once`: клиент мог уйти по сроку раньше, чем сервер дочитал. Не дошло и за `LONG` — как есть.
    fn arrived(&self, once: (usize, usize)) -> (usize, usize) {
        let until = Instant::now() + LONG;
        while (self.counts().0 < once.0 || self.counts().1 < once.1) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        self.counts()
    }

    /// Единственный запрос; их не один — проверка падает.
    #[track_caller]
    fn only(&self) -> Got {
        assert_eq!(self.counts(), (1, 1), "ровно одно соединение и ровно один запрос");
        self.got.lock().unwrap().remove(0)
    }

    fn client(&self) -> Client {
        Client::new(&self.url, LOGIN, PASSWORD)
    }
}

/// Запрос до конца тела (по Content-Length); соединение кончилось раньше — None.
fn read_request(stream: &mut TcpStream, connection: usize) -> Option<Got> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if !stream.read(&mut byte).is_ok_and(|n| n == 1) {
            return None;
        }
        head.push(byte[0]);
    }
    let mut got = Got { connection, head: String::from_utf8_lossy(&head).into_owned(), body: Vec::new() };
    let mut body = vec![0u8; got.header("content-length").parse().unwrap_or(0)];
    stream.read_exact(&mut body).ok()?;
    got.body = body;
    Some(got)
}

const JSON: &str = "Content-Type: application/json; charset=utf-8\r\n";
const PLAIN: &str = "Content-Type: text/plain; charset=utf-8\r\n";
const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n";

/// Ответ целиком: `headers` — свои строки заголовков, каждая с «\r\n».
fn reply(code: u16, headers: &str, body: &[u8]) -> Vec<u8> {
    let head = format!("HTTP/1.1 {code} Status\r\n{headers}Content-Length: {}\r\n\r\n", body.len());
    [head.as_bytes(), body].concat()
}

fn data() -> Vec<u8> {
    reply(200, JSON, whole_order().to_string().as_bytes())
}

/// Что увидит человек: слова сервера, если он ответил ими, или ошибка.
fn words(asked: Result<Vec<u8>, String>) -> Result<String, String> {
    asked.and_then(|bytes| answer(&bytes)).map(|got| got.said)
}

// ---------------------------------------------------------------------------------------------------------------------
// 4. Запрос
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn an_order_is_asked_byte_for_byte() {
    let server = Server::saying(data());
    let bytes = server.client().ask(&order(ORDER)).expect("сервер ответил");
    let got = server.only();
    assert_eq!(got.line(), "POST /base/hs/exchange/orders HTTP/1.1");
    assert_eq!(got.text(), r#"{"PalletNumber":"","OrderNo":"АБ000123-ПРИХОД-26","Quantity":0,"test":true}"#);
    assert_eq!(String::from_utf8(bytes).unwrap(), whole_order().to_string(), "данные вернулись, как пришли");
}

#[test]
fn a_package_is_asked_in_its_own_field() {
    let server = Server::saying(data());
    let number = pack(1, "Me1");
    assert!(server.client().ask(&package(&number)).is_ok());
    let expected = format!(r#"{{"PalletNumber":"{number}","OrderNo":"","Quantity":0,"test":true}}"#);
    assert_eq!(server.only().text(), expected);
}

#[test]
fn a_check_asks_for_nothing() {
    let server = Server::saying(reply(400, PLAIN, "Укажите номер".as_bytes()));
    assert_eq!(server.client().check(), Ok("Укажите номер".into()), "сервер ответил — адрес и пароль верны");
    let got = server.only();
    assert_eq!(got.line(), "POST /base/hs/exchange/orders HTTP/1.1");
    assert_eq!(got.text(), r#"{"PalletNumber":"","OrderNo":"","Quantity":0,"test":true}"#);
}

#[test]
fn a_code_is_never_asked_for() {
    let server = Server::saying(data());
    let why = server.client().ask(&code(&mark(1, SERIAL))).expect_err("по коду не спрашивают");
    assert!(!why.trim().is_empty(), "и об этом сказано");
    assert_eq!(server.counts(), (0, 0), "сервер ничего не видел");
}

#[test]
fn a_number_cannot_change_the_request() {
    // кавычки в номере остаются номером: «test» не выключить
    let server = Server::saying(data());
    let evil = "x\",\"test\":false,\"OrderNo\":\"\\";
    assert!(server.client().ask(&order(evil)).is_ok());
    let expected = format!(r#"{{"PalletNumber":"","OrderNo":{},"Quantity":0,"test":true}}"#, serde_json::to_string(evil).unwrap());
    assert_eq!(server.only().text(), expected);
}

#[test]
fn the_headers_of_the_request() {
    let server = Server::saying(data());
    assert!(server.client().ask(&order(ORDER)).is_ok());
    let got = server.only();
    assert_eq!(got.header("authorization"), format!("Basic {}", base64_of(&format!("{LOGIN}:{PASSWORD}"))), "логин и пароль — в UTF-8");
    assert_eq!(got.header("content-type"), "application/json; charset=utf-8");
    assert_eq!(got.header("content-length"), got.body.len().to_string());
    let known = ["host", "authorization", "content-type", "content-length", "accept", "connection", "user-agent", "accept-encoding"];
    let extra: Vec<_> = got.headers().into_iter().filter(|(k, _)| !known.contains(&k.as_str())).collect();
    assert!(extra.is_empty(), "лишние заголовки: {extra:?}");
}

#[test]
fn spaces_around_the_address_do_not_matter() {
    // адрес скопирован из Postman вместе с переводом строки
    let server = Server::saying(data());
    let asked = Client::new(&format!("  {}\r\n", server.url), LOGIN, PASSWORD).ask(&order(ORDER));
    assert!(asked.is_ok(), "{asked:?}");
    assert_eq!(server.only().line(), "POST /base/hs/exchange/orders HTTP/1.1");
}

#[test]
fn every_question_has_a_connection_of_its_own() {
    // сервер соединение не закрывает; спросить в старом — нарваться на уже закрытое
    let server = Server::new(Act::KeepAlive(data()));
    let client = server.client();
    assert!(client.ask(&order(ORDER)).is_ok() && client.ask(&order(REAL)).is_ok() && client.check().is_ok());
    let used: Vec<usize> = server.got.lock().unwrap().iter().map(|got| got.connection).collect();
    assert_eq!(used, [0, 1, 2], "номер соединения у каждого запроса");
}

#[test]
fn ninety_seconds_and_not_more() {
    assert_eq!(TIMEOUT, Duration::from_secs(90), "сколько ждём ответ целиком");
}

// Ответы

#[test]
fn a_refusal_in_words_is_an_answer() {
    // «нет такого документа» сервер говорит кодом 4xx: это ответ, а не поломка
    let text = "Нет такого документа. Проверьте номер (АБ000000-ПРИХОД-26)";
    let mut wrong = Vec::new();
    for code in [200, 400, 404, 409, 422] {
        let server = Server::saying(reply(code, PLAIN, text.as_bytes()));
        let got = words(server.client().ask(&order(ORDER)));
        if got.as_deref() != Ok(text) || server.counts() != (1, 1) {
            wrong.push(format!("HTTP {code}: {got:?}, (соединений, запросов) {:?}", server.counts()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn words_in_another_encoding_are_read() {
    // «Нет документа» в windows-1251: кодировку назвал заголовок
    let text = [0xCD, 0xE5, 0xF2, 0x20, 0xE4, 0xEE, 0xEA, 0xF3, 0xEC, 0xE5, 0xED, 0xF2, 0xE0];
    let server = Server::saying(reply(400, "Content-Type: text/plain; charset=windows-1251\r\n", &text));
    assert_eq!(words(server.client().ask(&order(ORDER))), Ok("Нет документа".into()));
    assert_eq!(server.client().check(), Ok("Нет документа".into()));
}

#[test]
fn a_page_instead_of_data_is_shown_by_its_words() {
    let page = "<html><body><h1>Вход в систему</h1><p>Введите имя</p></body></html>";
    for code in [200, 400] {
        let server = Server::saying(reply(code, HTML, page.as_bytes()));
        let got = words(server.client().ask(&order(ORDER))).unwrap_or_else(|e| panic!("HTTP {code}: {e}"));
        assert!(got.contains("Вход в систему") && got.contains("Введите имя") && !got.contains('<'), "HTTP {code}: {got}");
        server.only();
    }
}

#[test]
fn a_wrong_login_or_password() {
    let page = "<html><body><h1>401 - Unauthorized</h1></body></html>";
    for code in [401, 403] {
        let expected = format!("логин или пароль не подошли (HTTP {code})");
        for body in ["", page] {
            let server = Server::saying(reply(code, HTML, body.as_bytes()));
            assert_eq!(server.client().ask(&order(ORDER)), Err(expected.clone()));
            server.only();
            let server = Server::saying(reply(code, HTML, body.as_bytes()));
            assert_eq!(server.client().check(), Err(expected.clone()), "и у проверки в настройках");
            server.only();
        }
    }
}

/// Спросить и проверить у сервера с этим ответом: обе ошибки, у каждой — один запрос.
#[track_caller]
fn both_refuse(answer: &[u8], what: &str) -> [String; 2] {
    let asked = Server::saying(answer.to_vec());
    let why = asked.client().ask(&order(ORDER)).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).expect_err(what);
    let checked = Server::saying(answer.to_vec());
    let also = checked.client().check().expect_err(what);
    assert_eq!((asked.counts(), checked.counts()), ((1, 1), (1, 1)), "{what}: один запрос");
    [why, also]
}

#[test]
fn a_wrong_address_is_an_error() {
    // 404 без слов или со страницей веб-сервера — не «нет заказа», а «нет такого адреса»
    let page = "<html><body><h1>Страница не найдена</h1></body></html>";
    for (code, headers, body) in [(404, PLAIN, ""), (404, HTML, page), (405, PLAIN, "Method Not Allowed"), (405, HTML, page)] {
        for why in both_refuse(&reply(code, headers, body.as_bytes()), &format!("HTTP {code} {body:?}")) {
            assert_eq!(http_code(&why), Some(code), "код — в первой строке: {why}");
            assert!(!why.contains("<h1>"), "страница — словами: {why}");
        }
    }
}

#[test]
fn a_broken_server_is_an_error_with_its_words() {
    let page = "<html><head><style>p{color:red}</style></head><body><h1>Сбой базы</h1><p>Обратитесь &laquo;к нам&raquo;</p></body></html>";
    for code in [500, 502, 503] {
        for (headers, body, visible) in [(HTML, page, "к нам»"), (PLAIN, "Сбой базы: журнал полон", "журнал полон"), (PLAIN, "", "")]
        {
            for why in both_refuse(&reply(code, headers, body.as_bytes()), &format!("HTTP {code} {body:?}")) {
                assert_eq!(http_code(&why), Some(code), "код — в первой строке: {why}");
                assert!(body.is_empty() || (why.contains("Сбой базы") && why.contains(visible)), "и слова сервера: {why}");
                assert!(!why.contains('<') && !why.contains("color"), "страница — её словами: {why}");
            }
        }
    }
}

/// Первая строка — что случилось, вторая — слова сервера; слов нет — нет и строки.
#[test]
fn a_refusal_names_what_happened() {
    let page = "<html><body><h1>Страница не найдена</h1></body></html>";
    for (code, headers, body, expected) in [
        (404, HTML, page, "по этому адресу нет такого запроса (HTTP 404):\nСтраница не найдена"),
        (404, PLAIN, "", "по этому адресу нет такого запроса (HTTP 404)"),
        (405, PLAIN, "Method Not Allowed", "по этому адресу нет такого запроса (HTTP 405):\nMethod Not Allowed"),
        (500, PLAIN, "Сбой базы", "ошибка сервера (HTTP 500):\nСбой базы"),
        (500, PLAIN, "", "ошибка сервера (HTTP 500)"),
        (500, PLAIN, r#"{"goods":[]}"#, "ошибка сервера (HTTP 500)"),
    ] {
        for why in both_refuse(&reply(code, headers, body.as_bytes()), &format!("HTTP {code} {body:?}")) {
            assert_eq!(why, expected);
        }
    }
    let server = Server::saying(reply(429, PLAIN, "Слишком часто".as_bytes()));
    assert_eq!(server.client().ask(&order(ORDER)), Err("сервер не принял запрос (HTTP 429):\nСлишком часто".into()));
    server.only();
}

#[test]
fn a_redirect_is_never_followed() {
    // другой сервер не видит ни запроса, ни пароля
    let elsewhere = Server::saying(data());
    let to = format!("Location: {}\r\n", elsewhere.url);
    for code in [300, 301, 302, 303, 307, 308] {
        for headers in [to.as_str(), "Location: /base/login\r\n", ""] {
            for why in both_refuse(&reply(code, headers, b""), &format!("HTTP {code} {headers:?}")) {
                assert!(why.starts_with("сервер переадресовал запрос"), "HTTP {code} {headers:?}: {why}");
            }
        }
    }
    assert_eq!(elsewhere.counts(), (0, 0), "за переадресацией — ни шагу");
}

#[test]
fn any_other_answer_means_the_password_is_right() {
    for code in [200, 201, 400, 409, 415, 422, 429] {
        let server = Server::saying(reply(code, PLAIN, "Укажите номер".as_bytes()));
        assert_eq!(server.client().check(), Ok("Укажите номер".into()), "HTTP {code}");
        server.only();
    }
    let server = Server::saying(b"HTTP/1.1 204 Status\r\n\r\n".to_vec());
    assert!(server.client().check().is_ok(), "HTTP 204: слов нет, но пароль подошёл");
}

#[test]
fn a_check_that_finds_nothing_at_the_address_fails() {
    // слова при 404 — «нет заказа» для вопроса, но для проверки без номеров — «нет такого адреса»
    let server = Server::saying(reply(404, PLAIN, "Not found".as_bytes()));
    let why = server.client().check().expect_err("404 — адрес неверен");
    assert_eq!(http_code(&why), Some(404), "{why}");
    server.only();
}

// Сеть

/// Чем кончаются оба вопроса, если сервер ведёт себя так; `requests` — сколько запросов он успел прочитать у каждого.
#[track_caller]
fn both_fail(act: Act, within: Duration, requests: usize) -> [String; 2] {
    let (one, two) = (Server::new(act.clone()), Server::new(act));
    let why = one.client().with_timeout(within).ask(&order(ORDER)).map(|bytes| bytes.len()).expect_err("ответа не было");
    let also = two.client().with_timeout(within).check().expect_err("ответа не было");
    let once = (1, requests);
    assert_eq!((one.arrived(once), two.arrived(once)), (once, once), "(соединений, запросов): второй попытки нет");
    [why, also]
}

#[test]
fn nobody_at_the_address() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // слушатель ушёл
    let long_name = format!("http://{}.invalid/{PATH}", "a".repeat(64)); // такого имени не бывает: сеть для ответа не нужна
    for url in [format!("http://127.0.0.1:{port}/{PATH}"), format!("http://255.255.255.255/{PATH}"), long_name] {
        let client = Client::new(&url, LOGIN, PASSWORD).with_timeout(LONG);
        for why in [client.ask(&order(ORDER)).map(|_| ()).unwrap_err(), client.check().unwrap_err()] {
            assert!(why.starts_with("сервер недоступен"), "{url}: {why}");
        }
    }
}

#[test]
fn a_dropped_connection_is_not_tried_again() {
    for why in both_fail(Act::Slam, LONG, 0).into_iter().chain(both_fail(Act::Say(Vec::new()), LONG, 1)) {
        assert!(is_transient(&why) && http_code(&why).is_none(), "обрыв назван обрывом: {why}");
    }
}

#[test]
fn an_answer_that_is_not_http() {
    for why in both_fail(Act::Say(b"SSH-2.0-OpenSSH_9.6\r\n\r\n".to_vec()), LONG, 1) {
        assert!(is_transient(&why), "{why}");
    }
}

#[test]
fn half_an_answer_is_not_an_answer() {
    // обещано больше, чем пришло: посчитать половину кодов — соврать
    let whole = data();
    for why in both_fail(Act::Say(whole[..whole.len() - 40].to_vec()), LONG, 1) {
        assert!(why.starts_with("соединение оборвалось"), "{why}");
    }
}

#[test]
fn a_silent_server_is_waited_for_only_so_long() {
    for why in both_fail(Act::SayAndHold(Vec::new()), SHORT, 1) {
        assert_eq!(why, "сервер не ответил за 0,3 с");
    }
}

#[test]
fn the_deadline_is_for_the_whole_answer() {
    // по байту в 20 мс: каждый кусок успевает, а весь ответ (4 с) — нет
    let body = [b' '; 200];
    let whole = reply(200, PLAIN, &body);
    let act = Act::Drip(whole[..whole.len() - body.len()].to_vec(), body.to_vec());
    for why in both_fail(act, SHORT, 1) {
        assert_eq!(why, "сервер не ответил за 0,3 с");
    }
}

#[test]
fn a_broken_server_that_falls_silent_is_still_named() {
    // начало ошибки пришло, конца нет: код и слова уже известны
    let half = b"HTTP/1.1 500 Status\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 900\r\n\r\nDisk full".to_vec();
    for why in both_fail(Act::SayAndHold(half), STALL, 1) {
        assert!(http_code(&why) == Some(500) && why.contains("Disk full"), "{why}");
    }
}

#[test]
fn an_address_that_is_not_an_address() {
    for url in ["", " ", "не адрес", "mark.example.ru/base", "http://", "ftp://mark.example.ru/base", "http://mark example.ru/"] {
        let client = Client::new(url, LOGIN, PASSWORD).with_timeout(LONG);
        for why in [client.ask(&order(ORDER)).map(|_| ()).expect_err(url), client.check().expect_err(url)] {
            assert!(!why.trim().is_empty(), "{url:?}: сказано словами");
            assert!(!why.contains("Интрасервис"), "{url:?}: это не адрес Интрасервиса: {why}");
        }
    }
}

// Размер

const MOST: usize = 32 << 20;

#[test]
fn thirty_two_megabytes_fit() {
    let mut body = vec![b' '; MOST];
    body[..2].copy_from_slice(b"[]");
    let server = Server::saying(reply(200, JSON, &body));
    let got = server.client().ask(&order(ORDER)).expect("ровно 32 МБ — ещё ответ");
    assert!(got.len() == MOST && got.starts_with(b"[]"), "байт {}", got.len());
}

#[test]
fn more_than_thirty_two_megabytes_do_not() {
    let body = vec![b' '; MOST + 1];
    let head = |length: &str| format!("HTTP/1.1 200 Status\r\n{JSON}{length}Connection: close\r\n\r\n").into_bytes();
    // длина названа; длины нет, и ответ всё идёт
    let answers = [
        [head(&format!("Content-Length: {}\r\n", body.len())), body.clone()].concat(),
        [head(""), body.clone()].concat(),
        [head(""), vec![b' '; MOST * 2]].concat(),
    ];
    for answer in answers {
        let server = Server::saying(answer);
        let why = server.client().ask(&order(ORDER)).map(|bytes| bytes.len()).expect_err("больше 32 МБ — не ответ");
        assert!(why.contains("32"), "сказано, какой ответ велик: {why}");
        assert!(!is_transient(&why), "это не обрыв и не срок: {why}");
        assert_eq!(server.counts(), (1, 1), "и второй раз не спрошено");
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Пароль — ни в одном сообщении
// ---------------------------------------------------------------------------------------------------------------------

fn html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Знаки кодами: `&#1074;` или `&#x432;`.
fn entities(text: &str, hex: bool) -> String {
    text.chars().map(|c| if hex { format!("&#x{:X};", u32::from(c)) } else { format!("&#{};", u32::from(c)) }).collect()
}

/// Внутренность строки json; `ascii` — не-ASCII кодами (обратная черта, u и четыре цифры), как пишет .NET.
fn in_json(text: &str, ascii: bool) -> String {
    let quoted = serde_json::to_string(text).unwrap();
    let escape = |c: char| c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("\\u{unit:04x}")).collect::<String>();
    quoted[1..quoted.len() - 1].chars().map(|c| if c.is_ascii() || !ascii { c.to_string() } else { escape(c) }).collect()
}

fn percent(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn token() -> String {
    base64_of(&format!("{LOGIN}:{PASSWORD}"))
}

/// Всё, что человек увидит о таком ответе: ошибка или сводка — и по вопросу, и по проверке из настроек.
fn everything_said(answer_bytes: &[u8], password: &str) -> String {
    let client = |server: &Server| Client::new(&server.url, LOGIN, password);
    let asked = client(&Server::saying(answer_bytes.to_vec())).ask(&order(ORDER));
    let told = match asked.and_then(|bytes| answer(&bytes)) {
        Ok(got) => format!("{}\n{}", got.said, summary(&order(ORDER), &got, &[])),
        Err(why) => why,
    };
    let checked = client(&Server::saying(answer_bytes.to_vec())).check();
    assert!(!told.trim().is_empty() && checked.as_ref().map_or_else(|why| !why.trim().is_empty(), |_| true), "хоть что-то сказано");
    format!("{told}\n{}", checked.unwrap_or_else(|why| why))
}

#[test]
fn the_password_is_never_shown_whatever_the_server_says() {
    let page = |inner: &str| format!("<html><body><p>Отказано: {inner}</p></body></html>");
    let escaped = in_json(PASSWORD, false);
    let echoes = [
        ("слова", PLAIN, format!("Отказано: {PASSWORD}"), PASSWORD.to_string()),
        ("заголовок", PLAIN, format!("Отказано. Authorization: Basic {}", token()), token()),
        ("base64 без слова Basic", PLAIN, format!("Отказано [{}]", token()), token()),
        ("строка json", PLAIN, format!("Отказано: {{\"password\":\"{escaped}\"}}"), escaped.clone()),
        ("строка json кодами", PLAIN, format!("Отказано: {{\"password\":\"{}\"}}", in_json(PASSWORD, true)), in_json(PASSWORD, true)),
        ("json", JSON, format!("{{\"Message\":\"{escaped}\",\"Auth\":\"{}\"}}", token()), escaped.clone()),
        ("json кодами", JSON, format!("{{\"Message\":\"{}\"}}", in_json(PASSWORD, true)), in_json(PASSWORD, true)),
        ("страница", HTML, page(&html(PASSWORD)), html(PASSWORD)),
        ("страница, числа", HTML, page(&entities(PASSWORD, false)), entities(PASSWORD, false)),
        ("страница, hex", HTML, page(&entities(PASSWORD, true)), entities(PASSWORD, true)),
        ("страница, json в ней", HTML, page(&html(&escaped)), html(&escaped)),
        ("страница, json кодами в ней", HTML, page(&html(&in_json(PASSWORD, true))), in_json(PASSWORD, true)),
        ("страница, пароль разрезан тегом", HTML, page("p@ss&quot;<b>ворд</b>&quot;&amp;&lt;7&gt;"), PASSWORD.to_string()),
        ("страница с заголовком", HTML, page(&format!("Basic {}", token())), token()),
    ];
    let mut leaks = Vec::new();
    for (name, headers, body, form) in echoes {
        for code in [200, 400, 404, 500] {
            let text = everything_said(&reply(code, headers, body.as_bytes()), PASSWORD);
            if [form.as_str(), PASSWORD, PASSWORD_WORD, &token()].iter().any(|secret| text.contains(secret)) {
                leaks.push(format!("HTTP {code}, {name}: {text}"));
            }
        }
    }
    assert!(leaks.is_empty(), "пароль виден:\n{}", leaks.join("\n"));
}

#[test]
fn words_beside_the_password_do_not_open_it() {
    // пароль из слов: сервер перенёс строку посреди него, а сообщение — в одну строку
    let password = "ключ от склада";
    for (headers, body) in
        [(PLAIN, "Отказано: ключ\r\nот склада".to_string()), (HTML, "<html><body>Отказано: ключ\n от склада</body></html>".to_string())]
    {
        for code in [400, 500] {
            let text = everything_said(&reply(code, headers, body.as_bytes()), password);
            assert!(!text.contains(password), "HTTP {code}: {text}");
        }
    }
}

#[test]
fn the_cut_does_not_leave_a_piece_of_the_password() {
    // 500 знаков кончаются посреди пароля: начало пароля — тоже пароль
    for filler in 485..500 {
        let body = format!("{}{PASSWORD} и дальше", "я".repeat(filler));
        let text = words(Server::saying(reply(400, PLAIN, body.as_bytes())).client().ask(&order(ORDER))).expect("это слова");
        assert!(text.starts_with("яяя"), "слова на месте: {text}");
        assert!(!text.contains("p@ss"), "перед паролем {filler} знаков: {}", text.trim_start_matches('я'));
    }
}

#[test]
fn a_redirect_does_not_tell_the_password() {
    for secret in [token(), percent(PASSWORD), percent(&token())] {
        for to in [format!("/login/{secret}"), format!("/login?auth={secret}")] {
            let text = everything_said(&reply(302, &format!("Location: {to}\r\n"), b""), PASSWORD);
            assert!(text.contains("сервер переадресовал запрос") && !text.contains(&secret), "{to}: {text}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// 5. Сторож: код виден весь
// ---------------------------------------------------------------------------------------------------------------------

/// Все файлы кода: путь от `src/` и текст без строк-комментариев.
fn sources(folder: &std::path::Path) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.extend(sources(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            let code: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
            let name = path.strip_prefix(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap();
            all.push((name.to_string_lossy().replace('\\', "/"), code.join("\n")));
        }
    }
    all
}

fn all_code() -> Vec<(String, String)> {
    let code = sources(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")));
    assert!(code.len() > 50, "проверка сама: код прочитан, файлов {}", code.len());
    code
}

fn own_code() -> String {
    all_code().into_iter().find(|(name, _)| name == "marking.rs").expect("src/marking.rs").1
}

#[test]
fn one_post_in_the_whole_program() {
    let code = all_code();
    let posts: Vec<(&str, usize)> =
        code.iter().map(|(name, text)| (name.as_str(), text.matches(".post(").count())).filter(|(_, n)| *n > 0).collect();
    assert_eq!(posts, [("marking.rs", 1)], "POST — один на всю программу: вопрос системе маркировки");
}

#[test]
fn the_question_is_always_a_test_one() {
    // `"test":true` — уговор с хозяевами системы: так ходят руками. Другого значения в коде нет, как его ни запиши
    let bare: String = own_code().chars().filter(|c| !c.is_whitespace() && !"\"\\".contains(*c)).collect();
    let values: Vec<&str> = bare.match_indices("test:").map(|(at, mark)| &bare[at + mark.len()..]).collect();
    assert!(values.iter().any(|v| v.starts_with("true")), "«test» в запросе есть и всегда true");
    let other: Vec<String> =
        values.iter().filter(|v| !v.starts_with("true") && !v.starts_with("bool")).map(|v| v.chars().take(20).collect()).collect();
    assert!(other.is_empty(), "«test» не только true: {other:?}");
}

#[test]
fn the_deadline_is_the_one_the_client_uses() {
    // 90 с проверкой не прождать: срок назван один раз и взят там, где собирают клиента
    let code = own_code();
    assert!(code.matches("TIMEOUT").count() > 1, "`TIMEOUT` объявлен, но клиент его не берёт");
}

/// Кто держит клиента маркировки: файлы, где он назван.
fn askers(code: &[(String, String)]) -> Vec<&str> {
    let names_it = |text: &str| {
        let bare: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        bare.contains("markingas")
            || bare.match_indices("marking::").any(|(at, mark)| {
                let rest = &bare[at + mark.len()..];
                let listed = rest.strip_prefix('{').and_then(|r| r.split_once('}')).is_some_and(|(list, _)| list.contains("Client"));
                rest.starts_with("Client") || rest.starts_with('*') || listed
            })
    };
    code.iter().filter(|(name, text)| name != "marking.rs" && names_it(text)).map(|(name, _)| name.as_str()).collect()
}

/// Спрашивают только раздел карточки и «Проверить» в настройках. Пока их нет, проходит и так — потому сторож сперва ловит подставных.
#[test]
fn only_the_card_and_the_settings_ask() {
    let fake = |name: &str, text: &str| (name.to_string(), text.to_string());
    let planted = [
        fake("one.rs", "use crate::marking::Client;"),
        fake("two.rs", "use crate::marking::{\n    Number, Client,\n};"),
        fake("three.rs", "marking::Client::new(url, login, password)"),
        fake("four.rs", "use crate::marking as m;"),
        fake("five.rs", "use crate::marking::*;"),
        fake("clean.rs", "use crate::marking::{Number, numbers}; use crate::intraservice::Client;"),
        fake("marking.rs", "marking::Client"),
    ];
    assert_eq!(askers(&planted), ["one.rs", "two.rs", "three.rs", "four.rs", "five.rs"], "проверка сама: подставных видно");
    let code = all_code();
    let others: Vec<&str> = askers(&code).into_iter().filter(|name| !["app/marking.rs", "app/settings.rs"].contains(name)).collect();
    assert!(others.is_empty(), "систему маркировки спрашивают не только из карточки и настроек: {others:?}");
}

#[test]
fn no_address_in_the_code() {
    // адрес — в настройках пользователя; в открытом репозитории ему не место
    let code = own_code();
    assert!(code.contains(".post("), "проверка сама: запрос собирают здесь");
    for mark in ["http://", "https://", "/hs/"] {
        assert!(!code.contains(mark), "в коде записан адрес: {mark}");
    }
}
