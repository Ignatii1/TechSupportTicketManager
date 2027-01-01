//! Таблицы в базе (1.24.0, docs/HISTORY.md «1.24.0»): очередь кладёт их слова в `texts/…` рядом со снимками и письмами, указатель их находит, а
//! номерам из них — в отличие от снимков — можно верить. Разбор самих файлов — `tables.rs`, очередь вообще — `texts_queue.rs`, карточка — `queries_app.rs`.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use ticketboard::centre;
use ticketboard::export::texts::{Owner, Shot, exact_words_of, file_of, format, parse, words_of};
use ticketboard::export::texts_queue::{Budget, Outcome, run};
use ticketboard::ocr::Reader;
use ticketboard::tables;

const TABLE: &str = "7 — заказы.xlsx";

struct Base(PathBuf);

impl Base {
    fn new(tag: &str) -> Base {
        let dir = std::env::temp_dir().join(format!("tb-rs-tables-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("files/2026-12/901")).unwrap();
        Base(dir)
    }

    fn lay(&self, name: &str, bytes: &[u8]) {
        fs::write(self.0.join("files/2026-12/901").join(name), bytes).unwrap();
    }

    fn texts(&self) -> String {
        fs::read_to_string(self.0.join(file_of(&owner()))).unwrap()
    }

    /// Снимок читается своим же содержимым; `eyes` — есть ли чем распознавать.
    fn queue(&self, eyes: bool) -> Outcome {
        let reader = Reader {
            ready: Arc::new(move || if eyes { Ok(()) } else { Err("распознавать нечем".into()) }),
            read: Arc::new(|path| Ok(vec![fs::read_to_string(path).unwrap()])),
        };
        run(&self.0, &[], &reader, Budget { pictures: 100, time: Duration::from_secs(60) }, &|| false)
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn owner() -> Owner {
    Owner { id: 901, month: "2026-12".into() }
}

fn orders() -> Vec<u8> {
    fs::read(format!("{}/tests/golden/tables/orders.xlsx", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn a_table_is_a_section_among_the_pictures_and_letters() {
    let base = Base::new("section");
    let bytes = orders();
    base.lay("5 — экран.png", "Накладная 000198814".as_bytes());
    base.lay(TABLE, &bytes);
    base.lay("8 — письмо.eml", "Subject: Касса\n\nЧек 000198815".as_bytes());
    base.lay("9 — битая.xls", "\u{1}".as_bytes());
    let want = Outcome { total: 4, done: 4, letters: 1, tables: 2, read: 4, problem: String::new() };
    assert_eq!(base.queue(true), want);
    let text = base.texts();
    let section = format!(
        "\n## {TABLE}\n\n[Таблица](<files/2026-12/901/{TABLE}>) · {} байт\n\nЛист «Заказы & возвраты»  \nДокумент | Дата |",
        bytes.len()
    );
    assert!(text.contains(&section), "{text}");
    assert!(text.contains("\n000012345 | 05.11.2026 |") && text.contains("[Письмо](<") && text.contains("[Снимок](<"), "{text}");
    assert!(text.contains("0104600000000008215abcdefghijklmnopqrs\n") && !text.contains("91EE06"), "криптохвосту в базе не место: {text}");

    // прочитанное — то, что записано: второй раз ничего не читается, и записанное читается обратно словом в слово
    assert_eq!(base.queue(true), Outcome { read: 0, ..want });
    assert_eq!(base.texts(), text);
    let shots = parse(&text).unwrap();
    assert_eq!(format(&owner(), &shots), text);
    assert_eq!(shots[1], Shot { file: 7, name: TABLE.into(), size: bytes.len() as u64, lines: tables::words(TABLE, &bytes) });

    let all = words_of(&base.0, &owner()).unwrap();
    assert!(all.contains("Накладная 000198814") && all.contains("000012345") && all.contains("Чек 000198815"));
    let exact = exact_words_of(&base.0, &owner()).unwrap();
    assert!(
        exact.contains("000012345") && exact.contains("Чек 000198815") && !exact.contains("000198814"),
        "снимок распознан без проверки: {exact}"
    );
}

#[test]
fn tables_are_read_where_windows_cannot_recognise() {
    let base = Base::new("blind");
    base.lay("5 — экран.png", b"x");
    base.lay("7 — a.csv", "Код;1".as_bytes());
    let got = base.queue(false);
    assert_eq!((got.total, got.done, got.read, got.tables, got.problem.as_str()), (2, 1, 1, 1, "распознавать нечем"));
    assert!(base.texts().contains("Код | 1"));
    assert_eq!(exact_words_of(&base.0, &Owner { id: 902, ..owner() }), None, "у заявки без файла слов нет");
}

/// Письма и таблицы делят одно место: файл крупнее предела программа уже не прочла бы.
#[test]
fn tables_that_do_not_fit_say_so() {
    let base = Base::new("room");
    let row = |n: usize| format!("{n} {}\n", "ш".repeat(480));
    for n in 0..70 {
        base.lay(&format!("{} — t.txt", n + 1), (0..100).map(row).collect::<String>().as_bytes());
    }
    let got = base.queue(true);
    assert_eq!((got.done, got.tables), (70, 70));
    let shots = parse(&base.texts()).expect("файл прочёлся обратно целиком");
    let refused: Vec<&Shot> = shots.iter().filter(|shot| shot.lines.is_err()).collect();
    assert!(!refused.is_empty() && refused.len() < 20, "не поместились последние: {}", refused.len());
    assert_eq!(refused[0].lines, Err("слова не поместились: писем и таблиц у заявки слишком много".into()));
}

/// Место общее и между заходами: письма заняли его раньше — таблице, приложенной потом, места нет, а файл по-прежнему читается.
#[test]
fn letters_read_before_take_the_room_of_tables() {
    let base = Base::new("shared");
    let letter = format!("Subject: Касса\n\n{}", "слово ".repeat(90_000));
    for n in 0..4 {
        base.lay(&format!("{} — a.eml", n + 1), letter.as_bytes());
    }
    assert_eq!(base.queue(true).read, 4);
    let held = parse(&base.texts()).unwrap().iter().filter(|shot| shot.lines.is_ok()).count();
    base.lay("9 — t.txt", "ш\n".repeat(400).as_bytes());
    let fits = base.queue(true);
    for n in 0..80 {
        base.lay(&format!("{} — t.txt", n + 10), (0..100).map(|n| format!("{n} {}\n", "ш".repeat(480))).collect::<String>().as_bytes());
    }
    base.queue(true);
    let shots = parse(&base.texts()).expect("файл прочёлся обратно целиком");
    let refused = shots.iter().filter(|shot| shot.lines.is_err()).count();
    assert_eq!((fits.read, shots.len()), (1, 85));
    // одни таблицы заняли бы всё место шестьюдесятью файлами; письма отняли у них долю
    let tables = shots.len() - refused - held;
    assert!(held > 0 && tables < 50, "писем {held}, таблиц поместилось {tables}");
}

#[test]
fn the_centre_names_what_it_has_read() {
    let said = |letters, tables| {
        let texts = Some(Outcome { total: 3, done: 3, letters, tables, read: 3, problem: String::new() });
        centre::lines(&ticketboard::autoexport::Report { texts, ..Default::default() })
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
    };
    for (letters, tables, start) in [
        (0, 0, "Скриншоты: прочитано 3"),
        (1, 0, "Скриншоты и письма: "),
        (0, 1, "Скриншоты и таблицы: "),
        (1, 1, "Скриншоты, письма и таблицы: "),
    ] {
        assert!(said(letters, tables)[0].starts_with(start), "{:?}", said(letters, tables));
    }
}
