//! Слова таблиц (1.24.0, docs/HISTORY.md «1.24.0»). Образцы в `golden/tables` написаны настоящими программами (`make.py`: xlsxwriter, openpyxl, xlwt,
//! LibreOffice) и придуманы; что в них лежит, видно из него же — отсюда и ожидаемые строки. Битое и враждебное собирается здесь.

use miniz_oxide::deflate::compress_to_vec;
use ticketboard::tables::{is_table, words};

fn golden(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/golden/tables/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn read(name: &str) -> Vec<String> {
    words(name, &golden(name)).unwrap()
}

// ---------- настоящие файлы ----------

/// Что в `orders.xlsx`, и в нём же, пересохранённом LibreOffice в `.xls`.
const ORDERS: [&str; 7] = [
    "Лист «Заказы & возвраты»",
    "Документ | Дата | Принято | Время | Сумма | Верно | Итог",
    "000012345 | 05.11.2026 | 05.11.2026 14:30 | 09:05 | 1234.5 | да | 2469",
    "наряд № 7 — <срочно> & «сейчас» | Документ! | | | | нет | #DIV/0!",
    "две строки | 0.1 | -3 | 4.601234567890124e17",
    "Лист «Коды»",
    "0104600000000008215abcdefghijklmnopqrs",
];

#[test]
fn a_new_table_reads_as_a_person_sees_it() {
    assert_eq!(read("orders.xlsx"), ORDERS);
}

#[test]
fn an_old_table_reads_the_same() {
    let old = read("orders.xls");
    // ошибку формулы старый формат хранит числом — её нет; готовый итог-строку LibreOffice при пересохранении теряет (пишет ноль)
    let said: Vec<String> = ORDERS.iter().map(|line| line.replace(" | #DIV/0!", "").replace("Документ! ", "0 ")).collect();
    assert_eq!(old, said);
}

#[test]
fn results_of_formulas_are_read_and_not_the_formulas() {
    assert_eq!(read("formulas.xls"), ["21 | итог 21 | 42 | да | нет"]);
}

/// Строки прямо в ячейках, а дни считаются с 1904 года.
#[test]
fn inline_words_and_the_other_calendar() {
    assert_eq!(read("plain.xlsx"), ["Имя | Число", "один | 1", "01.03.2026 | 2.5"]);
}

/// Общие строки `.xls` длиннее записи рвутся посреди слова, и у продолжения — своя ширина знака.
#[test]
fn strings_torn_between_records_are_whole() {
    let mut lines = read("long.xls");
    // шестьдесят килобайт слов — чуть больше трёхсот строк: разрывов на них десяток
    let last = lines.pop().unwrap();
    assert!(lines.len() > 300);
    assert_eq!(last, format!("… ещё строк: {} — они в самом файле", 400 - lines.len()));
    for i in 0..lines.len() as i32 {
        let number = if i % 4 == 0 { format!("{}", i / 4) } else { format!("{}", f64::from(i) / 4.0) };
        let latin = format!("latin {i} {}", "xyz".repeat(i as usize % 31));
        let want = format!("строка {i} {} конец | {} | {number}", "абвгд".repeat(i as usize % 23), latin.trim_end()).replace("  ", " ");
        assert_eq!(lines[i as usize], want);
    }
}

// ---------- что за файл ----------

#[test]
fn the_ending_says_what_is_a_table_and_the_beginning_what_kind() {
    for name in ["5 — заказы.xlsx", "А.XLSM", "a.b.xls", "коды.csv", "1.txt"] {
        assert!(is_table(name), "{name}");
    }
    for name in ["xlsx", "a.xlsx_", "a.docx", "a.xlsb", "a.png", ""] {
        assert!(!is_table(name), "{name}");
    }
    assert_eq!(words("переименован.xls", &golden("plain.xlsx")).unwrap().len(), 3, "новый под старым именем");
    assert_eq!(words("переименован.xlsx", &golden("orders.xls")).unwrap().len(), 7);
    assert_eq!(words("страница.xls", "<html><body><table><tr><td>Код</td></tr></table></body></html>".as_bytes()).unwrap(), ["Код"]);
}

#[test]
fn plain_text_is_read_in_either_code_page() {
    let lines = ["Код | Имя", "1 | Ёж"];
    assert_eq!(words("a.csv", "Код;Имя\r\n\r\n1;Ёж\r\n".as_bytes()).unwrap(), lines);
    let cp1251 = [0xCA, 0xEE, 0xE4, b';', 0xC8, 0xEC, 0xFF, b'\n', b'1', b';', 0xA8, 0xE6];
    assert_eq!(words("a.csv", &cp1251).unwrap(), lines);
    let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Код;Имя\n1;Ёж".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    assert_eq!(words("a.csv", &utf16).unwrap(), lines);
    assert_eq!(words("a.csv", &utf16[2..]).unwrap(), lines, "и без метки");
    assert_eq!(words("a.txt", b"").unwrap(), Vec::<String>::new());
}

#[test]
fn csv_is_read_by_its_own_rules() {
    // кавычки: удвоенная внутри, разделитель и перевод строки — часть значения; разделитель — тот, что в первой строке
    let text = "Код;Имя;Сумма\n1;\"Ёж; \"\"Колючий\"\"\nвторой\";1,5\n;;3\n";
    assert_eq!(words("a.csv", text.as_bytes()).unwrap(), ["Код | Имя | Сумма", "1 | Ёж; \"Колючий\" второй | 1,5", "| | 3"]);
    assert_eq!(words("a.csv", b"a,b\n1;2,3\n").unwrap(), ["a | b", "1;2 | 3"]);
    assert_eq!(words("a.csv", b"a\tb\n1\t2").unwrap(), ["a | b", "1 | 2"]);
    assert_eq!(words("a.txt", b"a\tb;c\n\t2").unwrap(), ["a | b;c", "| 2"]);
    assert_eq!(words("a.csv", "PK;Номер\n1;2".as_bytes()).unwrap(), ["PK | Номер", "1 | 2"], "на «PK» начинается и не архив");
    assert_eq!(words("a.csv", b"a;\"b\nc").unwrap(), ["a | b c"], "кавычку не закрыли");
    assert_eq!(words("a.csv", "1/2\" труба;\"5\"".as_bytes()).unwrap(), ["1/2\" труба | 5"], "кавычка посреди значения — дюйм");
    assert_eq!(words("a.csv", b"a;b,c\n1;2,5").unwrap(), ["a | b,c", "1 | 2,5"], "разделителей поровну — точка с запятой");
    // дальше последнего столбца Excel — не таблица
    let far = |columns: usize| words("a.csv", format!("a{}b", ";".repeat(columns)).as_bytes()).unwrap();
    assert_eq!((far(16_383), far(16_384)), (vec!["a | b".to_string()], vec!["a".to_string()]));
}

#[test]
fn what_is_not_a_table_is_said_so() {
    assert_eq!(words("a.xls", &[9, 0, 4, 0, 2, 0, 16, 0]).unwrap_err(), "таблица Excel 95 или старше — не читается");
    assert_eq!(words("a.txt", b"MZ\0\0\x01\x02").unwrap_err(), "это не текст и не таблица");
    assert_eq!(words("a.txt", b"a\x07b\x1bc").unwrap(), ["a b c"], "управляющие знаки — не слова");
}

/// Так под именем `.xls` сохраняют «Таблицу XML 2003»: пропущенные ячейки названы номером следующей.
#[test]
fn a_table_of_2003_in_markup_is_read() {
    let xml = r#"<?xml version="1.0"?><?mso-application progid="Excel.Sheet"?><Workbook xmlns:ss="urn:x"><Worksheet ss:Name="Заказы"><Table><Row><Cell><Data ss:Type="String">Документ</Data></Cell><Cell><Data ss:Type="String">Склад</Data></Cell><Cell><Data ss:Type="String">Возврат</Data></Cell></Row><Row><Cell><Data ss:Type="String">000012345</Data></Cell><Cell ss:Index="3"><Data ss:Type="Number">5</Data></Cell></Row></Table></Worksheet></Workbook>"#;
    assert_eq!(words("a.xls", xml.as_bytes()).unwrap(), ["Документ | Склад | Возврат", "000012345 | | 5"]);
    // примечание — не значение; листов читается не больше пятидесяти
    let cell = "<Cell><Data>7</Data><Comment><Data>сверить</Data></Comment></Cell><Cell><Data>8</Data></Cell>";
    let sheet = format!(r#"<Worksheet ss:Name="Л"><Row>{cell}</Row></Worksheet>"#);
    let many = words("a.xls", format!("<Workbook>{}</Workbook>", sheet.repeat(60)).as_bytes()).unwrap();
    assert_eq!((many.len(), many[..2].concat()), (100, "Лист «Л»7 | 8".to_string()));
}

// ---------- столбцы и пароли ----------

/// Пустая ячейка остаётся пустой: иначе возврат прочёлся бы отгрузкой. Столбцы, пустые во всём листе, — не столбцы.
#[test]
fn a_cell_stands_under_its_own_heading() {
    let text = |at: &str, text: &str| format!(r#"<c r="{at}" t="inlineStr"><is><t>{text}</t></is></c>"#);
    let sheet = format!(
        "<sheetData><row>{}{}{}</row><row>{}{}</row><row>{}</row></sheetData>",
        text("C3", "Документ"),
        text("E3", "Отгружено"),
        text("AA3", "Возврат"),
        text("C4", "000012345"),
        text("AA4", "5"),
        text("E5", "7"),
    );
    assert_eq!(words("a.xlsx", &book(&sheet, vec![])).unwrap(), ["Документ | Отгружено | Возврат", "000012345 | | 5", "| 7"]);
}

#[test]
fn a_password_is_hidden_in_the_next_cell_and_under_its_heading() {
    let read = |text: &str| words("a.csv", text.as_bytes()).unwrap();
    assert_eq!(read("Сервер;касса\nПароль:;Qwerty1;запас\n"), ["Сервер | касса", "Пароль: | [скрыт] | запас"]);
    assert_eq!(read("Сервер;касса\nПароль;;Qwerty1\n"), ["Сервер | касса", "Пароль | | [скрыт]"]);
    assert_eq!(
        read("Логин;Пароль;Роль\nivanov;Qwerty1;кассир\npetrov;Zx2;кассир\n"),
        ["Логин | Пароль | [скрыт]", "ivanov | [скрыт] | кассир", "petrov | [скрыт] | кассир"]
    );
    assert_eq!(read("Пароль: Qwerty1;x\n"), ["Пароль: Qwerty1 | x"], "в самой ячейке его скроет общее правило базы");
}

// ---------- код маркировки ----------

/// Код целиком — секрет: где бы ни стоял и как бы ни был записан разделитель, криптохвоста в словах нет, а код и соседи остаются.
#[test]
fn the_crypto_tail_never_gets_through() {
    const CODE: &str = "0104600000000008215abcdefghijklmnop!r";
    const SIGN: &str = "dGVzdHRlc3R0ZXN0dGVzdHRlc3R0ZXN0dGVzdHRlc3Q=";
    let gs = '\u{1d}';
    let forms = [
        format!("{CODE}s{gs}91EE06{gs}92{SIGN}"),
        format!("{CODE}!{gs}91EE06{gs}92{SIGN}"),
        format!("{CODE}s91EE0692{SIGN}"),
        format!("{CODE}s<GS>91EE06<GS>92{SIGN}"),
        format!("{CODE}s{{GS}}91EE06{{GS}}92{SIGN}"),
        format!("{CODE}s^]91EE06^]92{SIGN}"),
        format!("{CODE}s\\x1d91EE06\\x1d92{SIGN}"),
        format!("{CODE}s\u{241d}91EE06\u{241d}92{SIGN}"),
        format!("{CODE}s_x001D_91EE06_x001D_92{SIGN}"),
        format!("{CODE}s\u{feff}{gs}91EE06\u{200b}{gs}92{SIGN}"),
        format!("{CODE}s 91EE06 92{SIGN}"),
        format!("{}\u{200b}{}s{gs}91EE06{gs}92{SIGN}", &CODE[..9], &CODE[9..]),
        format!("(01){}(21){}s(91)EE06(92){SIGN}", &CODE[2..16], &CODE[18..]),
        format!("(01) {} (21) {}s (91) EE06 (92) {SIGN}", &CODE[2..16], &CODE[18..]),
    ];
    let clean = |said: &[String], form: &str| {
        let said = said.join("\n");
        assert!(!said.contains("dGVz") && !said.contains("EE06"), "хвост уцелел: «{form}» → «{said}»");
        assert!(said.contains("5abcdefghijklmnop!r"), "код потерян: «{form}» → «{said}»");
        assert!(said.contains("коробка") && said.contains("склад"), "соседи потеряны: «{form}» → «{said}»");
    };
    for form in &forms {
        clean(&words("a.txt", format!("коробка {form} склад").as_bytes()).unwrap(), form);
        clean(&words("a.csv", format!("коробка;\"{}\";склад", form.replace('"', "\"\"")).as_bytes()).unwrap(), form);
        let cell = form.replace('&', "&amp;").replace('<', "&lt;").replace(gs, "_x001D_");
        let cells = format!(r#"<c t="str"><v>коробка</v></c><c t="str"><v>{cell}</v></c><c t="str"><v>склад</v></c>"#);
        clean(&words("a.xlsx", &book(&rows(&cells), vec![])).unwrap(), form);
    }
    // серийный номер с кавычкой: в csv она удвоена, а в коде одна
    let quoted = format!("коробка;\"0104600000000008215ab\"\"cdefghijklmno!{gs}91EE06{gs}92{SIGN}\";склад");
    assert_eq!(words("a.csv", quoted.as_bytes()).unwrap(), ["коробка | 0104600000000008215ab\"cdefghijklmno! | склад"]);
    // поля хвоста — в соседних ячейках; число после кода — не поле
    let cells = words("a.csv", format!("{CODE}s;91EE06;92{SIGN};коробка\n{CODE}s;91;склад").as_bytes()).unwrap();
    assert_eq!(cells, [format!("{CODE}s | | | коробка"), format!("{CODE}s | 91 | склад")]);
    let kept = words("a.csv", format!("{CODE}s;91ab-c;92 шт").as_bytes()).unwrap();
    assert_eq!(kept, [format!("{CODE}s | 91ab-c | 92 шт")], "похожее на поле — не поле");
    // и в названии листа
    let book = zip(&[
        part("xl/workbook.xml", &format!("<sheet name=\"{CODE}s_x001D_91EE06\"/><sheet name=\"Б\"/>")),
        part("xl/worksheets/sheet1.xml", &rows("<c><v>1</v></c>")),
        part("xl/worksheets/sheet2.xml", &rows("<c><v>2</v></c>")),
    ]);
    assert_eq!(words("a.xlsx", &book).unwrap()[0], format!("Лист «{CODE}s»"));
}

// ---------- старая таблица своими руками ----------

/// Составной файл с одним потоком: сектора потока подряд, за ними каталог и таблица цепочек.
fn compound(name: &str, mut stream: Vec<u8>) -> Vec<u8> {
    stream.resize(stream.len().next_multiple_of(512).max(4096), 0);
    let count = (stream.len() / 512) as u32;
    assert!(count < 120, "одной таблицы цепочек хватает на 128 секторов");
    let words = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let (end, none) = (0xFFFF_FFFE_u32, 0xFFFF_FFFF_u32);
    let entry = |name: &str, kind: u8, child: u32, start: u32, size: usize| {
        let mut bytes: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let length = bytes.len() as u16 + 2;
        bytes.resize(64, 0);
        bytes.extend(length.to_le_bytes());
        bytes.extend([kind, 1]);
        bytes.extend(words(&[none, none, child]));
        bytes.extend([0; 36]);
        bytes.extend(words(&[start, size as u32, 0]));
        bytes
    };
    let mut head = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    head.extend([0; 16]);
    head.extend([0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    head.extend(words(&[0, 1, count, 0, 4096, end, 0, end, 0, count + 1]));
    head.resize(512, 0xFF);
    let mut directory = [entry("Root Entry", 5, 1, end, 0), entry(name, 2, none, 0, stream.len())].concat();
    directory.resize(512, 0);
    let mut fat: Vec<u32> = (1..count).chain([end, end, 0xFFFF_FFFD]).collect();
    fat.resize(128, none);
    [head, stream, directory, words(&fat)].concat()
}

fn record(id: u16, data: &[u8]) -> Vec<u8> {
    [&id.to_le_bytes()[..], &(data.len() as u16).to_le_bytes(), data].concat()
}

/// Ячейка: строка, столбец, вид и остальное.
fn cell(id: u16, row: u16, column: u16, look: u16, rest: &[u8]) -> Vec<u8> {
    record(id, &[&row.to_le_bytes()[..], &column.to_le_bytes(), &look.to_le_bytes(), rest].concat())
}

const BOF: [u8; 8] = [0, 6, 16, 0, 0, 0, 0, 0];

/// Книга: общие записи, потом лист. Листом названы ещё диаграмма и то, что стоит за ней.
fn old_book(globals: &[Vec<u8>], sheet: &[Vec<u8>]) -> Vec<u8> {
    let sheets = |at: usize| {
        let named = |at: usize, kind: u8, name: &[u8]| {
            record(0x85, &[&(at as u32).to_le_bytes()[..], &[0, kind, name.len() as u8, 0], name].concat())
        };
        [named(at, 0, b"List"), named(at, 2, b"Chart")].concat()
    };
    let begin = [record(0x809, &BOF), globals.concat()].concat();
    let after = record(0x0A, &[]);
    let at = begin.len() + sheets(0).len() + after.len();
    compound("Workbook", [begin, sheets(at), after, record(0x809, &BOF), sheet.concat()].concat())
}

#[test]
fn every_record_of_an_old_cell_is_read() {
    let rk = |raw: u32| raw.to_le_bytes();
    let float = |value: f64| ((value.to_bits() >> 32) as u32) & !3;
    let text = |text: &str| {
        [&(text.chars().count() as u16).to_le_bytes()[..], &[1], &text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()]
            .concat()
    };
    let strings = [&9u32.to_le_bytes()[..], &2u32.to_le_bytes(), &text("общая"), &[2, 0, 0, b'a', 0xE4]].concat();
    let globals = [
        record(0x22, &[1, 0]),
        record(0x41E, &[&164u16.to_le_bytes()[..], &[10, 0, 0], b"dd.mm.yyyy"].concat()),
        record(0xE0, &[0; 20]),
        record(0xE0, &[&[0, 0][..], &164u16.to_le_bytes(), &[0; 16]].concat()),
        record(0xFC, &strings),
    ];
    let many = [
        &3u16.to_le_bytes()[..],
        &0u16.to_le_bytes(),
        &0u16.to_le_bytes(),
        &rk(5 << 2 | 2),
        &1u16.to_le_bytes(),
        &rk(1 << 2 | 2),
        &1u16.to_le_bytes(),
    ]
    .concat();
    let sheet = [
        // общие записи кончились: что стоит в листе, книги не меняет
        record(0x22, &[0, 0]),
        cell(0xFD, 0, 0, 0, &0u32.to_le_bytes()),
        cell(0xFD, 0, 1, 0, &1u32.to_le_bytes()),
        cell(0xFD, 0, 2, 0, &7u32.to_le_bytes()),
        cell(0x204, 0, 3, 0, &text("своя")),
        // целое, сотые, дробное, сотые дробного
        cell(0x27E, 1, 0, 0, &rk((-7i32 << 2) as u32 | 2)),
        cell(0x27E, 1, 1, 0, &rk(1234 << 2 | 3)),
        cell(0x27E, 1, 2, 0, &rk(float(2.5))),
        cell(0x27E, 1, 3, 0, &rk(float(250.0) | 1)),
        // вложенная диаграмма — со своими ячейками
        record(0x809, &BOF),
        cell(0x203, 2, 0, 0, &9f64.to_le_bytes()),
        record(0x0A, &[]),
        cell(0x203, 2, 1, 1, &1f64.to_le_bytes()),
        record(0xBD, &many),
        cell(0x205, 4, 0, 0, &[1, 0]),
        cell(0x205, 4, 1, 0, &[0, 0]),
        cell(0x205, 4, 2, 0, &[7, 1]),
        cell(0x203, 4, 256, 0, &1f64.to_le_bytes()),
        cell(0x06, 4, 3, 0, &[&[2, 0, 7, 0, 0, 0, 0xFF, 0xFF][..], &[0; 8]].concat()),
        cell(0x06, 5, 0, 0, &[&4.5f64.to_le_bytes()[..], &[0; 8]].concat()),
        cell(0x06, 5, 1, 0, &[&[0, 0, 0, 0, 0, 0, 0xFF, 0xFF][..], &[0; 8]].concat()),
        record(0x207, &text("итог")),
        cell(0x06, 5, 2, 0, &[&[1, 0, 1, 0, 0, 0, 0xFF, 0xFF][..], &[0; 8]].concat()),
        record(0x0A, &[]),
        cell(0x203, 6, 0, 0, &6f64.to_le_bytes()),
    ];
    let want = ["общая | aä | ? | своя", "-7 | 12.34 | 2.5 | 2.5", "| 02.01.1904", "5 | 02.01.1904", "да | нет", "4.5 | итог | да"];
    assert_eq!(words("a.xls", &old_book(&globals, &sheet)).unwrap(), want);
}

/// Продолжение бывает и у других записей: к общим строкам оно не относится.
#[test]
fn a_continuation_belongs_to_the_record_before_it() {
    let text = |letter: u8| [1, 0, 0, letter];
    let strings = [&2u32.to_le_bytes()[..], &2u32.to_le_bytes(), &text(b'a')].concat();
    let sheet = [cell(0xFD, 0, 0, 0, &0u32.to_le_bytes()), cell(0xFD, 0, 1, 0, &1u32.to_le_bytes())];
    let own = old_book(&[record(0xFC, &strings), record(0x3C, &text(b'b'))], &sheet);
    assert_eq!(words("a.xls", &own).unwrap(), ["a | b"]);
    let foreign = old_book(&[record(0xFC, &strings), record(0xFF, &[0]), record(0x3C, &text(b'b'))], &sheet);
    assert_eq!(words("a.xls", &foreign).unwrap(), ["a | ?", "… файл прочитан не целиком: он повреждён или слишком велик"]);
}

#[test]
fn another_compound_file_is_not_a_table() {
    assert_eq!(words("a.xls", &compound("WordDocument", vec![1])).unwrap_err(), "это не таблица Excel");
    assert_eq!(words("a.xls", &compound("Book", vec![1])).unwrap_err(), "таблица Excel 95 или старше — не читается");
    assert_eq!(words("a.xlsx", &compound("EncryptedPackage", vec![1])).unwrap_err(), "таблица закрыта паролем");
}

/// Записи идут в любом порядке, а берутся первые строки листа; сколько их всего — сказано.
#[test]
fn the_first_rows_of_an_old_sheet_are_taken_in_any_order() {
    let row = |n: u16| cell(0x203, n, 0, 0, &f64::from(n).to_le_bytes());
    let read = |rows: Vec<u16>| words("a.xls", &old_book(&[], &rows.into_iter().map(row).collect::<Vec<_>>())).unwrap();
    for rows in [(0..620).collect::<Vec<u16>>(), (0..620).rev().collect(), (310..620).chain(0..310).collect()] {
        let said = read(rows);
        assert_eq!(
            (said.len(), said[0].as_str(), said[499].as_str(), said[500].as_str()),
            (501, "0", "499", "… ещё строк: 120 — они в самом файле")
        );
    }
    assert_eq!(read((0..500).collect()).len(), 500);
    // в строку, что уже взята, ячейка приходит и потом
    let late = [(0..620).map(row).collect::<Vec<_>>(), vec![cell(0x203, 499, 1, 0, &7f64.to_le_bytes())]].concat();
    assert_eq!(words("a.xls", &old_book(&[], &late)).unwrap()[499], "499 | 7");
}

#[test]
fn a_file_over_the_limit_is_not_read() {
    let mut bytes = vec![b' '; 50 << 20];
    assert_eq!(words("a.xlsx", &bytes).unwrap_err(), "файл таблицы повреждён");
    bytes.push(b' ');
    assert_eq!(words("a.xlsx", &bytes).unwrap_err(), "таблица больше 50 МБ — не читается");
}

// ---------- пределы ----------

#[test]
fn a_long_table_gives_its_beginning_and_says_how_much_is_left() {
    let text = |rows: usize, row: &str| (0..rows).map(|i| format!("{i} {row}\n")).collect::<String>();
    let whole = words("a.txt", text(500, "x").as_bytes()).unwrap();
    assert_eq!((whole.len(), whole.last().unwrap().as_str()), (500, "499 x"));
    let cut = words("a.txt", text(503, "x").as_bytes()).unwrap();
    assert_eq!((cut.len(), cut.last().unwrap().as_str()), (501, "… ещё строк: 3 — они в самом файле"));
    let blank = words("a.csv", (text(503, "x") + &";;\n".repeat(9)).as_bytes()).unwrap();
    assert_eq!(blank.last().unwrap(), "… ещё строк: 3 — они в самом файле", "пустые — не строки и за пределом");
    let late = format!("<sheetData>{}</sheetData>", "<row><c><v> </v></c><c><v>7</v></c></row>".repeat(503));
    assert_eq!(
        words("a.xlsx", &book(&late, vec![])).unwrap().last().unwrap(),
        "… ещё строк: 3 — они в самом файле",
        "первая ячейка пуста, а строка — нет"
    );
    // и по размеру: строка в килобайт — шестьдесят строк, шестьдесят первая ещё считается
    let wide = words("a.txt", text(100, &"ш".repeat(511)).as_bytes()).unwrap();
    assert_eq!(wide.last().unwrap(), "… ещё строк: 41 — они в самом файле");
    assert_eq!(wide.len(), 60);
}

// ---------- архив своими руками ----------

struct Part {
    name: &'static str,
    body: Vec<u8>,
    method: u16,
    flags: u16,
}

fn part(name: &'static str, body: &str) -> Part {
    Part { name, body: compress_to_vec(body.as_bytes(), 6), method: 8, flags: 0 }
}

fn zip(parts: &[Part]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for p in parts {
        let at = out.len() as u32;
        let sizes =
            [&0u32.to_le_bytes()[..], &(p.body.len() as u32).to_le_bytes(), &0u32.to_le_bytes(), &(p.name.len() as u16).to_le_bytes()]
                .concat();
        out.extend(
            [
                b"PK\x03\x04\x14\0",
                &p.flags.to_le_bytes()[..],
                &p.method.to_le_bytes(),
                &[0; 4],
                &sizes,
                &3u16.to_le_bytes(),
                p.name.as_bytes(),
                b"???",
            ]
            .concat(),
        );
        out.extend(&p.body);
        list.extend(
            [
                b"PK\x01\x02\x14\0\x14\0",
                &p.flags.to_le_bytes()[..],
                &p.method.to_le_bytes(),
                &[0; 4],
                &sizes,
                &[0; 12],
                &at.to_le_bytes(),
                p.name.as_bytes(),
            ]
            .concat(),
        );
    }
    let (at, size, count) = (out.len() as u32, list.len() as u32, (parts.len() as u16).to_le_bytes());
    out.extend(list);
    out.extend(
        [b"PK\x05\x06\0\0\0\0", &count[..], &count, &size.to_le_bytes(), &at.to_le_bytes(), &7u16.to_le_bytes(), b"comment"].concat(),
    );
    out
}

fn book(sheet: &str, more: Vec<Part>) -> Vec<u8> {
    let mut parts = vec![
        part("xl/workbook.xml", r#"<workbook><sheets><sheet name="Л" sheetId="1"/></sheets></workbook>"#),
        part("xl/worksheets/sheet1.xml", sheet),
    ];
    parts.extend(more);
    zip(&parts)
}

fn rows(cells: &str) -> String {
    format!("<worksheet><sheetData><row>{cells}</row></sheetData></worksheet>")
}

#[test]
fn markup_of_other_programs_is_understood() {
    // приставки, кавычки внутри, комментарий, CDATA, пустые теги, «>» в атрибуте
    let sheet = r#"<?xml version="1.0"?><x:worksheet><!-- <x:row> --><x:sheetData><x:row a="1>2"><x:c t='inlineStr'><x:is><x:t>раз</x:t></x:is></x:c><x:c/><x:c t="str"><x:v><![CDATA[два <b>]]></x:v></x:c><x:c t="inlineStr"><x:is><x:r><x:t>три_x000D_ _x_xZZZZ_ _x12</x:t></x:r><x:r><x:t> &amp; ч</x:t></x:r></x:is></x:c></x:row><x:row/></x:sheetData></x:worksheet>"#;
    assert_eq!(words("a.xlsx", &book(sheet, vec![])).unwrap(), ["раз | два <b> | три _x_xZZZZ_ _x12 & ч"]);
}

/// Общая строка: куски подряд, а подсказки чтения иероглифов и то, что стоит вне слов, — не слова. Похожее на управляющий знак — не он.
#[test]
fn a_shared_string_is_its_words() {
    let strings = r#"<sst><si>мимо<r><t>раз </t></r>мимо<rPh sb="0"><t>подсказка</t></rPh><r><t>два</t></r></si><si><t>_x1234 a_x00e9_</t></si></sst>"#;
    let sheet = rows(r#"<c t="s"><v>0</v></c><c note="1>2" t="s"><v>1</v></c><c note='1>2' t="s"><v>0</v></c>"#);
    assert_eq!(words("a.xlsx", &book(&sheet, vec![part("xl/sharedStrings.xml", strings)])).unwrap(), ["раз два | _x1234 aé | раз два"]);
}

/// Адрес ячейки есть не у всех: без него она — следующая, а строка начинается с первого столбца.
#[test]
fn a_cell_without_an_address_is_the_next_one() {
    let many = (1..=28).map(|i| format!("<c><v>{i}</v></c>")).collect::<String>();
    let sheet =
        format!(r#"<row>{many}</row><row><c r="B2"><v>7</v></c><c><v>8</v></c><c r="AB2"><v>9</v></c></row><row><c><v>5</v></c></row>"#);
    let said = words("a.xlsx", &book(&sheet, vec![])).unwrap();
    assert_eq!(said[1..], [format!("| 7 | 8{} | 9", " |".repeat(24)), "5".to_string()]);
    assert!(said[0].ends_with("27 | 28"));
}

#[test]
fn the_calendar_is_told_by_either_word() {
    let read = |on: &str| {
        let book = format!(r#"<workbook><workbookPr date1904="{on}"/><sheet name="Л"/></workbook>"#);
        let styles = part("xl/styles.xml", r#"<cellXfs><xf numFmtId="14"/></cellXfs>"#);
        words("a.xlsx", &zip(&[part("xl/workbook.xml", &book), part("xl/worksheets/sheet1.xml", &rows("<c><v>366</v></c>")), styles]))
            .unwrap()
            .concat()
    };
    assert_eq!(["1", "true", "0", "false"].map(read), ["01.01.1905", "01.01.1905", "31.12.1900", "31.12.1900"]);
}

#[test]
fn cells_that_cannot_be_read_are_not_taken_for_empty() {
    let cells = r#"<c t="s"><v>9</v></c><c t="s"><v>-1</v></c><c><v> </v></c><c><v>не число</v></c><c s="99"><v>7</v></c><c t="d"><v>2026-11-05</v></c><c><v>1e400</v></c>"#;
    assert_eq!(words("a.xlsx", &book(&rows(cells), vec![])).unwrap(), ["? | ? | не число | 7 | 2026-11-05 | 1e400"]);
}

#[test]
fn numbers_are_shown_by_their_format() {
    let styles = r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd;@"/><numFmt numFmtId="165" formatCode="&quot;days&quot; 0"/><numFmt numFmtId="166" formatCode="[h]:mm"/><numFmt numFmtId="167" formatCode="0;dd"/><numFmt numFmtId="168" formatCode="00000"/><numFmt numFmtId="169" formatCode="General"/><numFmt numFmtId="170" formatCode="[Red]0"/></numFmts><cellStyleXfs><xf numFmtId="14"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="22"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="166"/><xf numFmtId="167"/><xf numFmtId="168"/><xf numFmtId="169"/><xf numFmtId="13"/><xf numFmtId="45"/><xf numFmtId="46"/><xf numFmtId="170"/></cellXfs></styleSheet>"#;
    let show = |style: usize, value: &str| {
        let sheet = rows(&format!(r#"<c s="{style}"><v>{value}</v></c>"#));
        words("a.xlsx", &book(&sheet, vec![part("xl/styles.xml", styles)])).unwrap().concat()
    };
    let pairs = [
        (0, "46331", "46331"),
        (1, "46331", "05.11.2026"),
        (2, "46331.604166666664", "05.11.2026 14:30"),
        (3, "46331", "05.11.2026"),
        (4, "46331", "46331"),
        (5, "0.5", "12:00"),
        // прошло — часов и больше суток
        (5, "1.5", "36:00"),
        (11, "1.0007", "24:01"),
        (12, "5", "5"),
        (6, "5", "5"),
        (7, "42", "00042"),
        (7, "-42", "-42"),
        (7, "4.5", "4.5"),
        (8, "3", "3"),
        (9, "0.25", "0.25"),
        (10, "0.25", "06:00"),
        // дня с таким номером нет — число
        (1, "-1", "-1"),
        (1, "2958466", "2958466"),
        (1, "2958465", "31.12.9999"),
        // секунды видны, если они есть; последней доли секунды до полуночи не хватило — полночь
        (2, "46331.99998842593", "05.11.2026 23:59:59"),
        (2, "46331.3788194444", "05.11.2026 09:05:30"),
        (2, "46331.999999", "06.11.2026"),
        // до первого марта 1900 счёт Excel сдвинут на день, которого не было
        (1, "1", "01.01.1900"),
        (1, "59", "28.02.1900"),
        (1, "60", "28.02.1900"),
        (1, "61", "01.03.1900"),
        (5, "-1.5", "-1.5"),
        (7, "1000000000000000", "1e15"),
        (0, "999999999999999", "999999999999999"),
        (0, "1000000000000000", "1e15"),
        (0, "0.30000000000000004", "0.30000000000000004"),
    ];
    for (style, value, shown) in pairs {
        assert_eq!(show(style, value), shown, "формат {style}, число {value}");
    }
}

#[test]
fn a_locked_or_strange_archive_says_so() {
    let sheet = rows("<c><v>1</v></c>");
    let with = |method, flags| {
        let mut parts =
            vec![part("xl/workbook.xml", r#"<workbook><sheet name="Л"/></workbook>"#), part("xl/worksheets/sheet1.xml", &sheet)];
        (parts[1].method, parts[1].flags) = (method, flags);
        words("a.xlsx", &zip(&parts))
    };
    assert_eq!(with(8, 0).unwrap(), ["1"]);
    assert_eq!(with(8, 1).unwrap_err(), "таблица закрыта паролем");
    assert_eq!(with(14, 0).unwrap_err(), "таблица сжата способом, которого программа не знает");
    assert_eq!(words("a.xlsx", &zip(&[part("word/document.xml", "<w/>")])).unwrap_err(), "это не таблица Excel");
    let stored = Part { name: "xl/worksheets/sheet1.xml", body: sheet.clone().into_bytes(), method: 0, flags: 0 };
    assert_eq!(words("a.xlsx", &zip(&[part("xl/workbook.xml", r#"<sheet name="Л"/>"#), stored])).unwrap(), ["1"]);
}

/// Связь листа с файлом — из книги: по порядку имена файлов не идут.
#[test]
fn sheets_are_found_by_their_links() {
    let parts = [
        part(
            "xl/workbook.xml",
            r#"<workbook><sheet name="Первый" r:id="rId9"/><sheet name="Диаграмма" r:id="rId3"/><sheet name="Второй" r:id="rId1"/></workbook>"#,
        ),
        part(
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships><Relationship Id="rId1" Target="worksheets/a.xml"/><Relationship Target="/xl/worksheets/b.xml" Id="rId9"/><Relationship Id="rId3" Target="chartsheets/sheet1.xml"/></Relationships>"#,
        ),
        part("xl/worksheets/a.xml", &rows("<c><v>1</v></c>")),
        part("xl/worksheets/b.xml", &rows("<c><v>2</v></c>")),
        part("xl/chartsheets/sheet1.xml", &rows("<c><v>3</v></c>")),
    ];
    assert_eq!(words("a.xlsx", &zip(&parts)).unwrap(), ["Лист «Первый»", "2", "Лист «Второй»", "1"]);
}

/// Мегабайты нулей из килобайта: читается начало, а память не кончается.
#[test]
fn a_zip_bomb_gives_its_beginning() {
    let sheet = format!("<worksheet><row><c><v>1</v></c></row>{}", " ".repeat(80 << 20));
    let bytes = book(&sheet, vec![]);
    assert!(bytes.len() < 200 << 10);
    assert_eq!(words("a.xlsx", &bytes).unwrap(), ["1"]);
}

/// Память — под то, что пойдёт в слова: на один длинный текст ссылаются все ячейки, у номера — формат из тысяч нулей, листы — один и тот же файл.
#[test]
fn a_small_file_cannot_take_all_the_memory_or_time() {
    let began = std::time::Instant::now();
    let long = format!("<sst><si><t>{}</t></si></sst>", "я".repeat(1 << 20));
    let cells = r#"<c t="s"><v>0</v></c>"#.repeat(200_000);
    let said = words("a.xlsx", &book(&rows(&cells), vec![part("xl/sharedStrings.xml", &long)])).unwrap();
    assert!(said.concat().len() < 200 << 10, "{}", said.concat().len());

    let zeros = |count: usize| {
        let styles =
            format!(r#"<s><numFmt numFmtId="200" formatCode="{}"/><cellXfs><xf numFmtId="200"/></cellXfs></s>"#, "0".repeat(count));
        words("a.xlsx", &book(&rows(&r#"<c s="0"><v>7</v></c>"#.repeat(9)), vec![part("xl/styles.xml", &styles)])).unwrap()
    };
    assert!(zeros(30)[0].starts_with(&format!("{}7 | ", "0".repeat(29))));
    assert_eq!(zeros(31), zeros(70_000));
    assert_eq!(zeros(31), [["7"; 9].join(" | ")]);

    let many = (200..40_200).map(|id| format!(r#"<numFmt numFmtId="{id}" formatCode="0"/>"#)).collect::<String>();
    let styles = format!("<s>{many}<cellXfs>{}</cellXfs></s>", r#"<xf numFmtId="40199"/>"#.repeat(200_000));
    assert_eq!(words("a.xlsx", &book(&rows("<c><v>7</v></c>"), vec![part("xl/styles.xml", &styles)])).unwrap(), ["7"]);

    let sheets = r#"<sheet name="Л" id="r"/>"#.repeat(60);
    let parts = [
        part("xl/workbook.xml", &sheets),
        part("xl/_rels/workbook.xml.rels", r#"<Relationship Id="r" Target="worksheets/a.xml"/>"#),
        part("xl/worksheets/a.xml", &format!("{}{}", rows("<c><v>1</v></c>"), " ".repeat(40 << 20))),
    ];
    let said = words("a.xlsx", &zip(&parts)).unwrap();
    assert_eq!(said.last().unwrap(), "… файл прочитан не целиком: он повреждён или слишком велик");
    assert!(said.len() < 10, "{said:?}");
    assert!(began.elapsed() < std::time::Duration::from_secs(40), "{:?}", began.elapsed());
}

/// Общие строки оборваны: чего нет, то «?», и сказано, что файл прочитан не весь.
#[test]
fn lost_words_are_not_silent() {
    let other = (1..500).map(|i| format!("<si><t>{}</t></si>", i * 7919 % 1009)).collect::<String>();
    let mut strings = part("xl/sharedStrings.xml", &format!("<sst><si><t>первая</t></si>{other}</sst>"));
    strings.body.truncate(strings.body.len() / 2);
    let sheet = rows(r#"<c t="s"><v>0</v></c><c t="s"><v>499</v></c><c><v>5</v></c>"#);
    let said = words("a.xlsx", &book(&sheet, vec![strings])).unwrap();
    assert_eq!(said, ["первая | ? | 5", "… файл прочитан не целиком: он повреждён или слишком велик"]);
}

/// Размеры, места файлов и само оглавление — в полях zip64, а перед ними — чужое поле.
#[test]
fn an_archive_is_read_by_its_zip64_fields() {
    let parts = [part("xl/workbook.xml", r#"<sheet name="Л"/>"#), part("xl/worksheets/sheet1.xml", &rows("<c><v>7</v></c>"))];
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for p in &parts {
        let (at, name) = (out.len() as u64, p.name.as_bytes());
        let lengths = |extra: u16| [(name.len() as u16).to_le_bytes(), extra.to_le_bytes()].concat();
        out.extend([&b"PK\x03\x04"[..], &[20, 0, 0, 0, 8, 0], &[0; 8], &[0xFF; 8], &lengths(5), name, b"extra", &p.body].concat());
        let sizes = [99u64, p.body.len() as u64, at].map(u64::to_le_bytes).concat();
        let extra = [&[0x55, 0x54, 5, 0, 1, 1, 1, 1, 1, 1, 0, 24, 0][..], &sizes].concat();
        list.extend(
            [
                &b"PK\x01\x02"[..],
                &[20, 0, 20, 0, 0, 0, 8, 0],
                &[0; 8],
                &[0xFF; 8],
                &lengths(extra.len() as u16),
                &[4, 0],
                &[0; 8],
                &[0xFF; 4],
                name,
                &extra,
                b"note",
            ]
            .concat(),
        );
    }
    let at = out.len() as u64;
    out.extend(&list);
    let big = out.len() as u64;
    let counts = [2u64, 2, list.len() as u64, at].map(u64::to_le_bytes).concat();
    out.extend([&b"PK\x06\x06"[..], &44u64.to_le_bytes(), &[45, 0, 45, 0], &[0; 8], &counts].concat());
    out.extend([&b"PK\x06\x07"[..], &[0; 4], &big.to_le_bytes(), &[1, 0, 0, 0]].concat());
    // в обычном конце не поместилось место, число файлов или то и другое
    for (count, place) in [([0xFF, 0xFF], u32::MAX), ([2, 0], u32::MAX), ([0xFF, 0xFF], at as u32)] {
        let end = [&b"PK\x05\x06"[..], &[0; 4], &count, &count, &(list.len() as u32).to_le_bytes(), &place.to_le_bytes(), &[0, 0]].concat();
        assert_eq!(words("a.xlsx", &[&out[..], &end].concat()).unwrap(), ["7"], "{count:?} {place}");
    }
}

/// Большие архивы держат размеры отдельно; так пишут и маленькие (выгрузки на Java).
#[test]
fn an_archive_with_big_sizes_is_read() {
    assert_eq!(read("zip64.xlsx"), read("plain.xlsx"));
}

/// Обрезанный и испорченный в любом месте файл — ошибка или то, что уцелело, но не паника.
#[test]
fn a_broken_file_never_panics() {
    for name in ["orders.xlsx", "orders.xls", "zip64.xlsx"] {
        let whole = golden(name);
        for cut in (0..whole.len()).step_by(7) {
            let _ = words(name, &whole[..cut]);
        }
        for at in (0..whole.len()).step_by(3) {
            for flip in [0xFF, 0x01] {
                let mut bytes = whole.clone();
                bytes[at] ^= flip;
                let _ = words(name, &bytes);
            }
        }
    }
    assert_eq!(words("a.xlsx", b"PK").unwrap_err(), "файл таблицы повреждён");
    assert_eq!(words("a.xlsx", "не архив".as_bytes()).unwrap_err(), "файл таблицы повреждён");
    assert_eq!(words("a.xls", &[0xD0, 0xCF, 0x11, 0xE0]).unwrap_err(), "файл таблицы повреждён");
}

/// То же — с самой разметкой: в любом её месте лишний знак или обрыв.
#[test]
fn broken_markup_never_panics() {
    let sheet = r#"<w><!-- a --><row r="1"><c t="inlineStr"><is><t>ё&amp;_x001D_</t></is></c><c s='1'><v>1.5</v></c><c t="s"><v>0</v></c></row><![CDATA[x]]></w>"#;
    let strings = "<sst><si><r><t>ы</t></r><rPh><t>x</t></rPh></si></sst>";
    let styles = r#"<s><numFmt numFmtId="200" formatCode="&quot;a\"/><cellXfs><xf/><xf numFmtId="200"/></cellXfs></s>"#;
    let run = |sheet: &str, strings: &str, styles: &str| {
        let more = vec![part("xl/sharedStrings.xml", strings), part("xl/styles.xml", styles)];
        words("a.xlsx", &book(sheet, more)).unwrap()
    };
    assert_eq!(run(sheet, strings, styles), ["ё& | 1.5 | ы"]);
    for bit in ["<", ">", "\"", "'", "&", "/", "=", "_x", "</", "<!--", "<![CDATA[", "ё", ""] {
        let broken = |text: &str| {
            let at = text.char_indices().map(|(at, _)| at).collect::<Vec<_>>();
            let text = text.to_string();
            at.into_iter()
                .flat_map(move |at| [format!("{}{bit}{}", &text[..at], &text[at..]), format!("{}{bit}", &text[..at])])
                .collect::<Vec<_>>()
        };
        broken(sheet).iter().for_each(|sheet| drop(run(sheet, strings, styles)));
        broken(strings).iter().for_each(|strings| drop(run(sheet, strings, styles)));
        broken(styles).iter().for_each(|styles| drop(run(sheet, strings, styles)));
    }
}

/// Закрытая паролем старая таблица начинается записью FILEPASS.
#[test]
fn an_old_locked_table_says_so() {
    let mut bytes = golden("orders.xls");
    // запись DATEMODE (0x22, два байта) есть в каждой книге — на её месте FILEPASS
    let at = bytes.windows(4).position(|w| w == [0x22, 0, 2, 0]).unwrap();
    bytes[at] = 0x2F;
    assert_eq!(words("a.xls", &bytes).unwrap_err(), "таблица закрыта паролем");
}
