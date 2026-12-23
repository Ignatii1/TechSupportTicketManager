//! Слова текста заявки для «Похожих решённых» (1.6.0, docs/HISTORY.md, проверки 1–2): регистр, «ё», двойники латиницы, что не в
//! счёт, основы — как у эталонного стеммера Snowball. У C# такой возможности нет.

use ticketboard::words::{stem, words};

fn said(text: &str, expected: &[&str]) {
    assert_eq!(words(text), expected, "слова текста «{text}»");
}

#[test]
fn words_come_in_order_with_repeats_and_without_case() {
    said("ALPHA, bravo — Alpha!", &["alpha", "bravo", "alpha"]);
    said("ПРИНТЕР принтер", &["принтер", "принтер"]);
}

#[test]
fn everything_but_latin_and_cyrillic_letters_and_digits_splits_words() {
    said(
        "alpha_bravo/charlie.delta:echo\nfoxtrot\t«golf»№hotel",
        &["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"],
    );
    said("Wi-Fi", &["wi", "fi"]);
    said("alpha\u{3b1}bravo\u{4e2d}charlie", &["alpha", "bravo", "charlie"]);
}

#[test]
fn yo_is_the_same_as_ye() {
    said("учётные УЧЁТНЫЕ учетные", &["учетн", "учетн", "учетн"]);
}

#[test]
fn russian_words_are_cut_to_their_stems() {
    said("принтера принтером, сканера!", &["принтер", "принтер", "сканер"]);
}

#[test]
fn latin_and_digit_words_are_not_cut() {
    // цифры рядом с русскими буквами — слово не режется
    said("printers printing кабинета305", &["printers", "printing", "кабинета305"]);
}

#[test]
fn latin_one_c_is_the_same_as_cyrillic_one_c() {
    let latin = "1C"; // латинская C
    let cyrillic = "1С";
    assert_ne!(latin, cyrillic);
    assert_eq!(words(latin), ["1с"], "«1C» латиницей — то же, что «1С»");
    assert_eq!(words(cyrillic), ["1с"]);
}

#[test]
fn every_latin_look_alike_becomes_cyrillic_in_a_word_with_a_digit_or_a_cyrillic_letter() {
    said("1aceopxykmthb", &["1асеорхукмтнв"]);
    said("1ACEOPXYKMTHB", &["1асеорхукмтнв"]);
    said("0x0000007E", &["0х0000007е"]);
    // «пароль» с латинской «a»
    said("п\u{61}роль", &["парол"]);
}

#[test]
fn a_purely_latin_word_keeps_its_letters() {
    said("cache Excel Teams", &["cache", "excel", "teams"]);
}

#[test]
fn one_letter_and_short_numbers_do_not_count() {
    said("я b х 7 alpha 5 42 99 404 2026 x1", &["alpha", "404", "2026", "х1"]);
}

const STOP: &str = "и в во не на с со по к ко у о об от до для из за при или а но что как это нет ли же бы то мы вы я он она \
они мне нам меня нас его ее их есть был была было были быть уже еще только очень добрый день здравствуйте прошу просим \
пожалуйста помогите спасибо уважением";

#[test]
fn stop_words_do_not_count() {
    let leaked: Vec<String> = STOP
        .split_whitespace()
        .filter_map(|w| {
            let got = words(&format!("alpha {w} {} bravo", w.to_uppercase()));
            (got != ["alpha", "bravo"]).then(|| format!("«{w}» → {got:?}"))
        })
        .collect();
    assert!(leaked.is_empty(), "пустые слова в счёте: {}\n{}", leaked.len(), leaked.join("\n"));
}

#[test]
fn stop_words_are_dropped_after_yo_and_look_alikes_are_made_cyrillic() {
    // «Ещё», «Её» — с «ё»; «нa» — с латинской «a»
    said("Ещё Её н\u{61} alpha", &["alpha"]);
}

#[test]
fn empty_and_punctuation_only_texts_have_no_words() {
    said("alpha", &["alpha"]); // чтобы проверка не проходила на пустом ответе всегда
    said("", &[]);
    said("  ,.!? — «» ", &[]);
}

#[test]
fn stems_agree_with_the_reference_snowball_stemmer_on_every_line() {
    let table = include_str!("golden/stems.tsv");
    let mut wrong = Vec::new();
    let mut total = 0;
    for line in table.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let (word, expected) = line.split_once('\t').expect("слово и основа через табуляцию");
        total += 1;
        let got = stem(word);
        if got != expected {
            wrong.push(format!("{word}: ждали {expected}, вышло {got}"));
        }
    }
    assert!(total > 800, "эталон прочитан не весь: {total}");
    assert!(wrong.is_empty(), "основы расходятся с эталоном: {} из {total}\n{}", wrong.len(), wrong.join("\n"));
}
