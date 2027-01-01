//! Запросы для консоли 1С (1.21.0, docs/HISTORY.md «1.21.0»): шаблон из файла базы, номера заявки, подстановка, отбор и ответ консоли. Имена
//! объектов здесь выдуманы: настоящие живут только в закрытой базе.

use std::fs;
use ticketboard::queries::{Kind, Numbers, Query, answer, documents, fitting, is_query, look, query, state};

const GS: char = '\u{1d}';
/// Выдуманные коды: контрольная цифра GTIN верная, серийный номер — 20 знаков.
const CODE: &str = "010460000000001521aB%_c[d]e^f~g\"h12345";
const PACKAGE: &str = "0000460000000000000001AB";

fn numbers(text: &str) -> Numbers {
    Numbers::of(text)
}

fn of(text: &str, kind: Kind) -> Vec<String> {
    numbers(text).of_kind(kind).to_vec()
}

fn template(body: &str) -> Query {
    query("queries/a.md", &format!("# Имя\n```\n{body}\n```\n")).expect("шаблон")
}

fn filled(body: &str, text: &str) -> String {
    template(body).filled(&numbers(text)).expect("номера есть")
}

// ---------- файл → шаблон ----------

#[test]
fn a_file_is_a_title_words_and_the_first_block_of_code() {
    let text = "---\nтеги: [x]\n---\r\n\r\n# Где **коды**\r\n\r\nПоказывает статус.\r\nСмотреть [[Статусы]].\r\n\r\n```bsl\r\nВЫБРАТЬ\r\n  К.Код -- {коды}\r\n```\r\n\r\nПотом слова.\r\n```\nвторой\n```\n";
    let q = query("queries/Коды — где.md", text).unwrap();
    assert_eq!(q.title, "Где коды");
    assert_eq!(q.about, "Показывает статус. Смотреть Статусы.");
    assert_eq!(q.text, "ВЫБРАТЬ\n  К.Код -- {коды}");
    assert_eq!((q.file.as_str(), q.ticket), ("queries/Коды — где.md", None));
    let wordy = query("queries/a.md", &format!("# {0}\n\n{0}\n```\nВЫБРАТЬ 1\n```", "слово ".repeat(200))).unwrap();
    assert!(
        wordy.title.chars().count() <= 121 && wordy.about.chars().count() <= 301 && wordy.about.ends_with('…'),
        "{} {}",
        wordy.title.len(),
        wordy.about.len()
    );
}

#[test]
fn a_file_without_a_title_is_called_by_its_name_and_without_code_is_not_a_query() {
    assert_eq!(query("queries/Статус кодов.md", "```\nВЫБРАТЬ 1\n```").unwrap().title, "Статус кодов");
    assert_eq!(query("queries/a.md", "# Заголовок\n\nПросто слова"), None);
    assert_eq!(query("queries/a.md", "# Заголовок\n```\n  \n```\n"), None, "пустой код");
    assert_eq!(query("queries/a.md", "```\nВЫБРАТЬ 1").unwrap().text, "ВЫБРАТЬ 1", "ограду забыли закрыть");
}

#[test]
fn a_file_named_by_a_ticket_belongs_to_it() {
    let ticket = |name: &str| query(&format!("queries/{name}.md"), "```\nВЫБРАТЬ 1\n```").unwrap().ticket;
    assert_eq!(ticket("702180 — что с кодами"), Some(702180));
    assert_eq!(ticket("702180"), Some(702180));
    assert_eq!(ticket("1702180, повтор"), Some(1702180));
    for common in ["01 — статусы", "1. Статусы", "2026 год", "20261231 коды", "702180й заказ", "702180_1", "Заявка 702180"]
    {
        assert_eq!(ticket(common), None, "«{common}»");
    }
}

// ---------- номера ----------

#[test]
fn document_numbers_are_told_from_everything_that_only_looks_like_them() {
    let docs = |text: &str| documents(text);
    assert_eq!(docs("Отгрузка 000198814 от 29.12, перемещение 0000079667; и 00000012345."), ["000198814", "0000079667", "00000012345"]);
    assert_eq!(docs("УПД ХИ123456, счёт ЭЛ1234567 и (ХИПМ-0220291)"), ["ХИ123456", "ЭЛ1234567", "ХИПМ-0220291"]);
    assert_eq!(docs("000198814 и снова 000198814"), ["000198814"], "без повторов");
    assert_eq!(docs("XИ123456"), ["ХИ123456"], "латинская X среди кириллицы");
    assert_eq!(docs("PK12345678"), ["PK12345678"], "вся латиница — как написано");
    assert_eq!(docs("-000198814 и -ХИ123456"), Vec::<String>::new(), "после дефиса");
    for (text, why) in [
        ("89161234567", "телефон"),
        ("00000000000", "одни нули"),
        ("01019881", "восемь цифр"),
        ("000198814000", "двенадцать цифр"),
        ("04600000000017", "GTIN"),
        ("ХИ12345", "пять цифр"),
        ("ХИ1234567890", "десять цифр после букв"),
        ("ХИ000000", "нули после букв"),
        ("CIMU1234567", "контейнер"),
        ("А1234567", "одна буква"),
        ("АБВГД123456", "слово"),
        ("хи123456", "строчные"),
        ("код000198814", "вплотную к слову"),
        ("a_000198814", "часть имени"),
        ("000198814_1", "часть имени"),
        ("7-000198814", "после дефиса"),
        ("000198814-2", "перед дефисом и цифрой"),
        ("ИР000123-ЗПМ-26", "заказ"),
        ("ИР000123 - ЗПМ - 26", "заказ с пробелами"),
        ("WMS0123456789", "заказ склада"),
        (PACKAGE, "упаковка"),
        (CODE, "код"),
        ("80cc00155d000198814ff", "ссылка 1С"),
        ("0.012345678", "доля числа"),
        ("125,012345678", "доля числа"),
    ] {
        assert_eq!(docs(text), Vec::<String>::new(), "{why}: {text}");
    }
    assert_eq!(docs("000198814,000198815;.000198816"), ["000198814", "000198815", "000198816"], "через запятую — номера, а не доли");
    assert_eq!(docs("000198814- нет"), ["000198814"], "тире после номера");
    assert_eq!(docs("000198814."), ["000198814"]);
}

/// Из приложенных таблиц номеров приходят тысячи: в запрос идут первые двести каждого вида, и об этом сказано.
#[test]
fn a_query_takes_the_first_two_hundred_of_a_kind() {
    let text = |count: usize| (1..=count).map(|i| format!("{i:09}\n")).collect::<String>() + "Заказ ИР000123-ЗПМ-26";
    let (whole, more) = (numbers(&text(200)), numbers(&text(201)));
    assert_eq!((whole.of_kind(Kind::Documents).len(), whole.counted(Kind::Documents)), (200, "200 документов".to_string()));
    assert_eq!((more.of_kind(Kind::Documents).len(), more.counted(Kind::Documents)), (200, "первые 200 документов".to_string()));
    assert_eq!(more.of_kind(Kind::Documents)[199], "000000200");
    assert_eq!(more.counted(Kind::Orders), "1 заказ", "предел — у каждого вида свой");
    // номера, что берутся из файла заявки к карточке: прочитанные снова — те же, и видно, что взяты не все
    let again = |n: &Numbers| numbers(&n.sample());
    assert_eq!(again(&whole), whole);
    assert_eq!(again(&numbers(&text(5000))).counted(Kind::Documents), "первые 200 документов");
    assert!(numbers(&text(5000)).sample().lines().count() < 210);
    let kinds = numbers(&format!("{PACKAGE} {CODE} ХИПМ-0220291 WMS0123456789 XИ123456"));
    assert_eq!(again(&kinds), kinds);
}

#[test]
fn every_kind_of_number_goes_to_its_own_list() {
    let text = format!("Заказ ИР000123-ЗПМ-26, упаковка {PACKAGE}, код {CODE}, документ 000198814");
    assert_eq!(of(&text, Kind::Orders), ["ИР000123-ЗПМ-26"]);
    assert_eq!(of(&text, Kind::Packages), [PACKAGE]);
    assert_eq!(of(&text, Kind::Codes), [CODE]);
    assert_eq!(of(&text, Kind::Documents), ["000198814"]);
    assert_eq!(numbers("ничего"), Numbers::default());
}

// ---------- подстановка ----------

#[test]
fn a_placeholder_becomes_a_list_of_strings_of_1c() {
    let text = "000198814 и ХИ123456";
    assert_eq!(filled("ГДЕ Д.Номер В ({документы})", text), "ГДЕ Д.Номер В (\"000198814\", \"ХИ123456\")");
    assert_eq!(filled("{Документы} {ДОКУМЕНТЫ}", "000198814"), "\"000198814\" \"000198814\"", "регистр не важен, мест может быть два");
    assert_eq!(filled("{ документы }", "000198814"), "\"000198814\"");
    assert_eq!(
        filled("В ({упаковки}) И В ({заказы})", &format!("{PACKAGE} ИР000123-ЗПМ-26")),
        format!("В (\"{PACKAGE}\") И В (\"ИР000123-ЗПМ-26\")")
    );
}

#[test]
fn a_quote_in_a_code_is_doubled() {
    assert_eq!(filled("{коды}", CODE), "\"010460000000001521aB%_c[d]e^f~g\"\"h12345\"");
}

#[test]
fn begins_with_is_written_for_every_number_and_its_signs_are_not_a_pattern() {
    let one = "К.Имя ПОДОБНО \"010460000000001521aB~%~_c~[d~]e~^f~~g\"\"h12345%\" СПЕЦСИМВОЛ \"~\"";
    assert_eq!(filled("ГДЕ {коды ПОДОБНО К.Имя}", CODE), format!("ГДЕ ({one})"));
    assert_eq!(
        filled("{документы  подобно  Д.Номер }", "000198814 000198815"),
        "(Д.Номер ПОДОБНО \"000198814%\" СПЕЦСИМВОЛ \"~\" ИЛИ Д.Номер ПОДОБНО \"000198815%\" СПЕЦСИМВОЛ \"~\")"
    );
}

#[test]
fn other_braces_stay_as_they_are() {
    let body = "{ГДЕ К.Склад} {} {коды из файла} {коды ПОДОБНО} {\n{документы}\n} {";
    assert_eq!(filled(body, "000198814"), "{ГДЕ К.Склад} {} {коды из файла} {коды ПОДОБНО} {\n\"000198814\"\n} {");
    assert_eq!(template("{ГДЕ К.Склад}").kinds(), []);
}

#[test]
fn what_the_ticket_lacks_is_named_and_nothing_is_filled() {
    let q = template("{коды} {документы} {коды ПОДОБНО К.Имя} {заказы}");
    assert_eq!(q.kinds(), [Kind::Codes, Kind::Documents, Kind::Orders], "по порядку, без повторов");
    assert_eq!(q.filled(&numbers("000198814")), Err(vec![Kind::Codes, Kind::Orders]));
}

/// Шаблон приезжает по git: какой бы он ни был, разбор — за один проход, и подстановка — короткая.
#[test]
fn a_run_of_open_braces_is_read_in_one_pass() {
    let q = query("queries/a.md", &format!("```\n{}{{документы}}\n```", "{".repeat(60_000))).unwrap();
    let start = std::time::Instant::now();
    assert_eq!(q.kinds(), [Kind::Documents]);
    assert!(start.elapsed() < std::time::Duration::from_secs(1), "{:?}", start.elapsed());
    let far = format!("{{{}документы}}", " ".repeat(300));
    assert_eq!(template(&far).kinds(), [], "скобка закрыта слишком далеко — это не подстановка");
}

/// Агент пишет запросы по `SCHEMA.md`: каждая подстановка, что там названа, работает, и пример имени файла — свой у заявки.
#[test]
fn the_guide_for_the_agent_tells_what_works() {
    let schema = ticketboard::export::table::schema();
    let line = schema.lines().find(|l| l.starts_with("- `queries/")).expect("строка о запросах");
    let named: Vec<&str> = line.split('`').filter(|part| part.starts_with('{')).collect();
    assert_eq!(named, ["{заказы}", "{упаковки}", "{коды}", "{документы}", "{коды ПОДОБНО Поле}"]);
    let whole = numbers(&format!("ИР000123-ЗПМ-26 {PACKAGE} {CODE} 000198814"));
    for part in named {
        assert_ne!(template(part).filled(&whole).unwrap(), part, "{part}");
    }
    assert!(line.contains("имён, телефонов и паролей не запрашивайте"));
    assert!(line.contains("`<номер> — о чём.md`") && line.contains("«Ответ 1С: …»"));
}

#[test]
fn the_kinds_are_called_as_people_say() {
    let kinds = [Kind::Orders, Kind::Packages, Kind::Codes, Kind::Documents];
    assert_eq!(kinds.map(|k| k.counted(1)), ["1 заказ", "1 упаковка", "1 код", "1 документ"]);
    assert_eq!(kinds.map(|k| k.counted(3)), ["3 заказа", "3 упаковки", "3 кода", "3 документа"]);
    assert_eq!(kinds.map(|k| k.counted(12)), ["12 заказов", "12 упаковок", "12 кодов", "12 документов"]);
    assert_eq!(kinds.map(Kind::missing), ["номера заказа", "упаковки", "кода маркировки", "номера документа"]);
}

// ---------- отбор ----------

#[test]
fn a_common_query_is_shown_when_all_its_numbers_are_there_and_the_tickets_own_always() {
    let make = |file: &str, title: &str, body: &str| query(&format!("queries/{file}.md"), &format!("# {title}\n```\n{body}\n```")).unwrap();
    let all = [
        make("b", "Б — документ", "{документы}"),
        make("a", "а — документ и код", "{документы} {коды}"),
        make("c", "А — документ", "{документы}"),
        make("d", "Без номеров", "ВЫБРАТЬ 1"),
        make("702180", "Я — свой", "{упаковки}"),
        make("702181", "Чужой", "{документы}"),
    ];
    let titles = |ticket: Option<i32>, text: &str| -> Vec<String> {
        fitting(&all, ticket, &numbers(text)).into_iter().map(|q| q.title.clone()).collect()
    };
    assert_eq!(titles(Some(702180), "000198814"), ["Я — свой", "А — документ", "Б — документ"]);
    assert_eq!(titles(None, &format!("000198814 {CODE}")), ["А — документ", "а — документ и код", "Б — документ"]);
    assert_eq!(titles(Some(5), "без номеров"), Vec::<String>::new());
}

#[test]
fn the_folder_gives_its_queries_and_a_sign_that_changes_with_them() {
    let dir = std::env::temp_dir().join(format!("tb-rs-queries-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(look(&dir), [], "папки нет");
    let empty = state(&dir);
    let folder = dir.join("queries");
    fs::create_dir_all(folder.join("вложенная.md")).unwrap();
    let put = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    put("a.md", "```\nВЫБРАТЬ 1\n```");
    put("_b.md", "```\nВЫБРАТЬ 2\n```");
    put(".c.md", "```\nВЫБРАТЬ 3\n```");
    put("d.txt", "```\nВЫБРАТЬ 4\n```");
    put("e.md", "слова");
    let files: Vec<String> = look(&dir).into_iter().map(|q| q.file).collect();
    assert_eq!(files, ["queries/a.md"]);
    put("big.md", &format!("```\nВЫБРАТЬ 1\n{}\n```", "-".repeat(64 * 1024)));
    assert_eq!(look(&dir).len(), 1, "слишком большой файл — не шаблон");
    fs::remove_file(folder.join("big.md")).unwrap();
    let one = state(&dir);
    assert_ne!(one, empty);
    assert_eq!(state(&dir), one, "ничего не менялось");
    put("a.md", "```\nВЫБРАТЬ 11\n```");
    assert_ne!(state(&dir), one, "другая длина");
    fs::remove_file(folder.join("a.md")).unwrap();
    put("я.md", "```\nВЫБРАТЬ 11\n```");
    assert_ne!(state(&dir), one);
    fs::remove_dir_all(&dir).unwrap();
}

// ---------- ответ ----------

#[test]
fn an_answer_is_a_note_with_a_row_on_a_line() {
    let text = "\r\nНомер\tСтатус \t\r\n000198814\t  Проведён\t\r\n\r\n   \t \r\n000198815\t\tда\r\n\r\n";
    assert_eq!(answer("Документы", text).unwrap(), "Ответ 1С: Документы\nНомер | Статус\n000198814 | Проведён\n000198815 |  | да");
    assert_eq!(answer("", "1").unwrap(), "Ответ 1С\n1", "какой запрос, неизвестно");
    assert_eq!(answer("Документы", " \r\n\t\r\n"), None);
}

#[test]
fn a_long_answer_is_cut_and_says_how_much() {
    let rows = |n: usize| (1..=n).map(|i| format!("{i}\r\n")).collect::<String>();
    assert_eq!(answer("Т", &rows(200)).unwrap().lines().count(), 201, "двести — целиком");
    let long = answer("Т", &rows(205)).unwrap();
    assert_eq!(long.lines().nth(200), Some("200"));
    assert_eq!(long.lines().last(), Some("…и ещё 5 строк не вошло — сузьте запрос"));
    assert_eq!(long.lines().count(), 202);
    // и длинные строки: заметка живёт в tickets.json
    let wide = answer("Т", &format!("{}\r\n", "я".repeat(9_000)).repeat(4)).unwrap();
    assert_eq!(wide.lines().last(), Some("…и ещё 2 строки не вошли — сузьте запрос"));
    let brim = answer("Т", &["я".repeat(9_000), "ю".repeat(11_000)].join("\n")).unwrap();
    assert_eq!(brim.lines().count(), 3, "ровно предел — целиком");
    let huge = answer("Т", &"я".repeat(50_000)).unwrap();
    assert!(huge.chars().count() < 21_000, "одна строка длиннее предела — её начало");
    assert!(huge.ends_with('…'), "и видно, что обрезана");
}

#[test]
fn a_code_in_the_answer_loses_its_secret_tail() {
    let whole = format!("{CODE}{GS}91EE06{GS}92c2VjcmV0");
    assert_eq!(
        answer("Т", &format!("Код\tСтатус\r\n{whole}\tВ обороте")).unwrap(),
        format!("Ответ 1С: Т\nКод | Статус\n{CODE} | В обороте")
    );
    // код стоит не с начала ячейки, в кавычках, в скобках GS1, и их в строке два; колонки разделены пробелами
    let tail = format!("{GS}91EE06{GS}92c2VjcmV0+/=");
    for (sent, said) in [
        (format!("Код: {CODE}{tail} конец"), format!("Код: {CODE} конец")),
        (format!("\"{CODE}{tail}\""), format!("\"{CODE}\"")),
        (format!("{GS}{CODE}{tail}"), CODE.to_string()),
        (
            format!("(01)04600000000015(21)aB%_c[d]e^f~g\"h12345{GS}(91)EE06{GS}(92)c2Vj"),
            "(01)04600000000015(21)aB%_c[d]e^f~g\"h12345".to_string(),
        ),
        (format!("{CODE}{tail}   {CODE}{tail}"), format!("{CODE}   {CODE}")),
        (format!("{CODE}{CODE}91EE06"), format!("{CODE}{CODE}")),
        (format!("010460000000001521abc123{tail}"), "010460000000001521abc123".to_string()),
        (format!("010460000000001521abcdefg123456{tail};1"), "010460000000001521abcdefg123456;1".to_string()),
    ] {
        assert_eq!(answer("", &sent).unwrap(), format!("Ответ 1С\n{said}"), "{sent}");
    }
    let plain = "0104600000000014 21 91EE06 и 010101";
    assert_eq!(answer("", plain).unwrap(), format!("Ответ 1С\n{plain}"), "не код — как есть");
    // буфер теряет разделитель — хвост всё равно не наш
    assert_eq!(answer("Т", &format!("{CODE}91EE0692c2VjcmV0")).unwrap(), format!("Ответ 1С: Т\n{CODE}"));
}

#[test]
fn a_query_is_not_an_answer() {
    for text in ["ВЫБРАТЬ\n 1", "  выбрать 1", "// Коды заявки\n\n// ещё\nВЫБРАТЬ РАЗЛИЧНЫЕ", "SELECT 1"]
    {
        assert!(is_query(text), "{text}");
    }
    for text in ["Выбрать всё\tда", "Номер\tСтатус", "", "// слова", "ВЫБРАТЬСЯ"] {
        assert!(!is_query(text), "{text}");
    }
}
