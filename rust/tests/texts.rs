//! Текст со снимков заявки (1.12.0, карточка O2): файл базы `texts/<месяц>/<номер>.md` — как он выглядит (golden-файл `golden/texts.md`
//! написан руками), что чужое в нём не ломает разметку, что записанное читается тем же и что за наш файл не принимается чужой.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticketboard::export::files::disk_name;
use ticketboard::export::texts::{Owner, Shot, TEXTS_FOLDER, file_of, format, parse, words_of};
use ticketboard::export::{self, Context, HIDDEN, escape, mask, one_line};
use ticketboard::intraservice::Found;

const GOLDEN: &str = include_str!("golden/texts.md");
const NO_TEXT: &str = "_Текста нет._\n";

// ---------- общее ----------

fn owner() -> Owner {
    Owner { id: 702180, month: "2026-12".into() }
}

fn shot(name: &str, size: u64, lines: Result<&[&str], &str>) -> Shot {
    let file = name.split(' ').next().unwrap().parse().expect("имя начинается с номера файла");
    Shot { file, name: name.into(), size, lines: lines.map(|l| l.iter().map(ToString::to_string).collect()).map_err(String::from) }
}

/// Снимок с такими распознанными строками.
fn read(lines: &[&str]) -> Shot {
    shot("98765 — снимок.png", 120345, Ok(lines))
}

/// Снимок, который всегда идёт следом: чужие строки не должны его ни спрятать, ни изменить.
fn next_one() -> Shot {
    shot("98766 — следующий.png", 5, Ok(&["Следующий снимок"]))
}

/// Что в файле под ссылкой единственного снимка.
fn body(shot: &Shot) -> String {
    format(&owner(), std::slice::from_ref(shot)).split_once(" байт\n\n").map(|(_, rest)| rest.to_string()).unwrap_or_default()
}

/// Прочитанное обратно: свой файл обязан узнаваться.
fn back(shots: &[Shot]) -> Vec<Shot> {
    let text = format(&owner(), shots);
    let got = parse(&text);
    assert!(got.is_some(), "свой файл не узнан:\n{text}");
    got.unwrap()
}

/// Что не так, по строке на образец; пусто — всё хорошо.
fn all_right(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "не так ({}), первые:\n{}", wrong.len(), wrong[..wrong.len().min(20)].join("\n"));
}

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-texts-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
    /// База с таким файлом на месте файла этой заявки.
    fn with(text: &str) -> Tmp {
        let dir = Tmp::new();
        let path = dir.0.join("texts/2026-12/702180.md");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        dir
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// ---------- образец ----------

/// Снимки образца, как их отдало распознавание.
fn recognised() -> Vec<Shot> {
    vec![
        shot("98765 — снимок.png", 120345, Ok(&["Не удалось провести документ «Заказ № 15»", "Обратитесь к администратору"])),
        shot("98770 — пусто.png", 2048, Ok(&[])),
        shot("98771 — битый.png", 10, Err("картинка повреждена")),
        shot(
            "98772 — Снимок экрана (2) 50%20.png",
            7,
            Ok(&[
                "## 98799 — чужой.png",
                "[Снимок](<files/2026-12/5/98799 — чужой.png>) · 7 байт",
                "_Текста нет._",
                "---",
                "",
                "=====",
                "```",
                "#принтер не печатает",
                "<b>Важно</b> %%скрыто%% $= 1",
                "Пароль:",
                "Qwerty12",
                "  Итого   3 листа ",
            ]),
        ),
    ]
}

/// Они же, прочитанные из файла: пустых строк и лишних пробелов нет, пароль скрыт, остальное — как было на снимке.
fn kept() -> Vec<Shot> {
    let mut shots = recognised();
    shots[3].lines = Ok([
        "## 98799 — чужой.png",
        "[Снимок](<files/2026-12/5/98799 — чужой.png>) · 7 байт",
        "_Текста нет._",
        "---",
        "=====",
        "```",
        "#принтер не печатает",
        "<b>Важно</b> %%скрыто%% $= 1",
        "Пароль:",
        "[скрыт]",
        "Итого 3 листа",
    ]
    .map(String::from)
    .to_vec());
    shots
}

#[test]
fn the_file_lies_in_texts_by_month_and_ticket_number() {
    assert_eq!(TEXTS_FOLDER, "texts");
    assert_eq!(file_of(&owner()), "texts/2026-12/702180.md");
    assert_eq!(file_of(&Owner { id: 5, month: "без даты".into() }), "texts/без даты/5.md");
}

#[test]
fn the_file_is_the_golden_one() {
    let text = format(&owner(), &recognised());
    let differs = text.split('\n').zip(GOLDEN.split('\n')).find(|(a, b)| a != b);
    assert!(text == GOLDEN, "файл не как образец tests/golden/texts.md; первая не та строка (вышло, образец): {differs:?}\n{text}");
}

#[test]
fn the_golden_file_reads_back_as_its_pictures() {
    assert_eq!(parse(GOLDEN), Some(kept()));
}

#[test]
fn a_file_without_pictures_is_ours_and_empty() {
    let text = format(&owner(), &[]);
    assert!(!text.is_empty() && GOLDEN.starts_with(&text), "свойства, заголовок и предупреждение, дальше ничего:\n{text}");
    assert_eq!(parse(&text), Some(vec![]));
}

/// Очередь читает файл, меняет один снимок и пишет его снова: остальные — буква в букву.
#[test]
fn one_picture_replaced_leaves_the_others_as_they_were() {
    let again = shot("98770 — пусто.png", 4096, Ok(&["Теперь # текст есть"]));
    let mut shots = back(&recognised());
    assert_eq!(shots.len(), 4);
    shots[1] = again.clone();
    let mut fresh = recognised();
    fresh[1] = again;
    assert_eq!(format(&owner(), &shots), format(&owner(), &fresh));
}

// ---------- строки ----------

#[test]
fn every_recognised_line_is_its_own_line_and_does_not_glue_when_shown() {
    // два пробела в конце — перенос строки Markdown, как в шапке файла заявки
    assert_eq!(body(&read(&["первая", "вторая", "третья"])), "первая  \nвторая  \nтретья\n");
}

#[test]
fn empty_lines_and_extra_spaces_are_dropped() {
    let nbsp = char::from_u32(0xA0).unwrap();
    let spaced = format!(" вторая\t{nbsp} строка ");
    assert_eq!(body(&read(&["", "    первая", "  ", &spaced, "\t"])), "первая  \nвторая строка\n");
}

#[test]
fn a_picture_with_only_empty_lines_has_no_text() {
    let blank = read(&["", "  ", "\t"]);
    assert_eq!(body(&blank), NO_TEXT);
    assert_eq!(back(&[blank]), [read(&[])]);
}

/// Чем защищён текст заявки, тем же — и текст снимка (`export::escape`): html, команды плагинов, «%%», теги, решётки, ограды, черта.
#[test]
fn the_text_is_protected_the_same_way_as_in_ticket_files() {
    let lines = [
        "<script>alert(1)</script>",
        "<!-- начало комментария",
        "<%* tR += 1 %>",
        "<?php echo 1;",
        "`$= dv.current()`",
        "Скидка 100%% и %%заметка",
        "см. #срочно и #702180",
        "#include <stdio.h>",
        "# Заголовок",
        "```rust",
        "> ~~~",
        "1. ```",
        "---",
        "***",
        "<https://help.example/task/5> и 2 < 3",
        r"\\srv-01\share\новая папка",
    ];
    let wrong = lines.iter().map(|line| (line, body(&read(&[line])), format!("{}\n", escape(line)))).filter(|(_, got, want)| got != want);
    all_right(wrong.map(|(line, got, want)| format!("«{line}»: {got:?}, а в файле заявки — {want:?}")).collect());
}

/// Строка файла начала бы заголовок (в том числе подчёркиванием строки выше), черту или ограду кода.
fn starts_markup(line: &str) -> bool {
    let line = line.trim();
    let bare: String = line.split_whitespace().collect();
    let only = |text: &str, c: char| !text.is_empty() && text.chars().all(|x| x == c);
    let mut inner = line;
    while let Some(rest) = [">", "- ", "1. "].iter().find_map(|m| inner.strip_prefix(m)) {
        inner = rest.trim_start();
    }
    line.starts_with('#')
        || only(line, '=')
        || only(line, '-')
        || (bare.len() >= 3 && ['-', '*', '_'].iter().any(|&c| only(&bare, c)))
        || inner.starts_with("```")
        || inner.starts_with("~~~")
}

/// Пункт списка со снимка — просто строка: «1.» на картинке меню иначе показывалось бы нумерованным списком с чужими номерами. Лишнего
/// «\\» нет там, где строка и так ничего не начинает.
#[test]
fn a_list_on_a_picture_stays_plain_lines_and_nothing_else_gets_a_backslash() {
    let mut wrong = Vec::new();
    for (line, written) in [
        ("- Файл", r"\- Файл"),
        ("* Файл", r"\* Файл"),
        ("+ Файл", r"\+ Файл"),
        ("*", r"\*"),
        ("+", r"\+"),
        ("1. Файл", r"1\. Файл"),
        ("12) Файл", r"12\) Файл"),
        ("7.", r"7\."),
        ("**", "**"),
        ("__", "__"),
        ("*Файл", "*Файл"),
        ("-Файл", "-Файл"),
        ("+7 900", "+7 900"),
        ("1.12.2026", "1.12.2026"),
        ("1)а", "1)а"),
        ("1234567890. Файл", "1234567890. Файл"),
        (". Файл", ". Файл"),
        (") Файл", ") Файл"),
    ] {
        let got = body(&read(&[line]));
        if got.trim_end() != written {
            wrong.push(format!("«{line}»: {got:?} вместо {written:?}"));
        }
        if back(&[read(&[line])]) != [read(&[line])] {
            wrong.push(format!("«{line}» прочитана иначе"));
        }
    }
    all_right(wrong);
}

/// Снимок экрана с разметкой, с кодом, с письмом, с другим таким же файлом: ни одна строка ничего не начинает, сама строка читается
/// обратно как была, следующий снимок цел.
#[test]
fn no_recognised_line_starts_markup_or_hides_the_next_picture() {
    let lines = [
        "# Заголовок",
        "###",
        "## 98799 — чужой.png",
        "### 12.12.2026 10:00 — Мастеров Олег",
        "-",
        "--",
        "---",
        "- - -",
        "----------",
        "=",
        "===",
        "==========",
        "***",
        "* * *",
        "___",
        "_ _ _",
        "```",
        "```rust",
        "````",
        "~~~",
        "> ```",
        "- ~~~",
        "[Снимок](<files/2026-12/5/98799 — чужой.png>) · 7 байт",
        "source: intraservice",
        "<!--",
        "<details><summary>",
        "%%",
        "-- ",
        "> Добрый день!",
        "    let x = 1;",
        "#include <stdio.h>",
        r"C:\Программы\1С\",
        r"\\srv-01\share",
    ];
    let mut wrong = Vec::new();
    for line in lines {
        let shots = [read(&["Строка выше", line, "Строка ниже"]), next_one()];
        let written = body(&shots[0]);
        let written: Vec<&str> = written.lines().collect();
        if written.len() != 3 || written.iter().any(|l| starts_markup(l)) {
            wrong.push(format!("«{line}» в файле: {written:?}"));
        }
        let want = [read(&["Строка выше", &one_line(line), "Строка ниже"]), next_one()];
        let got = parse(&format(&owner(), &shots));
        if got.as_deref() != Some(&want[..]) {
            wrong.push(format!("«{line}» прочитана иначе: {got:?}"));
        }
    }
    all_right(wrong);
}

#[test]
fn a_screenshot_of_another_file_with_texts_is_one_picture_with_all_its_lines() {
    let lines = [
        "---",
        "id: 5",
        "source: intraservice",
        "format: 1",
        "---",
        "# Текст на снимках заявки #5",
        "## 98799 — чужой.png",
        "[Снимок](<files/2026-12/5/98799 — чужой.png>) · 7 байт",
        "_Текста нет._",
        "## 98800 — битый.png",
        "[Снимок](<files/2026-12/5/98800 — битый.png>) · 8 байт",
        "_Не прочитан: картинка повреждена._",
    ];
    let shots = [read(&lines), next_one()];
    assert_eq!(back(&shots), shots);
}

/// Слова самой программы на снимке — текст, а не «текста нет» и не ошибка чтения.
#[test]
fn a_line_that_looks_like_our_own_mark_stays_text() {
    let marks = ["_Текста нет._", "_Не прочитан: картинка повреждена._", "_Не прочитан: ._"];
    let wrong =
        marks.iter().map(|mark| (mark, parse(&format(&owner(), &[read(&[mark])])))).filter(|(m, got)| *got != Some(vec![read(&[m])]));
    all_right(wrong.map(|(mark, got)| format!("«{mark}»: {got:?}")).collect());
}

/// На снимке — исходник страницы или файл базы: «&lt;», «&#37;» и «\» в нём уже есть. Прочесть их можно и как «<», но вторая запись
/// не должна отличаться от первой: очередь переписывает файл из прочитанного.
#[test]
fn text_that_already_looks_escaped_is_written_again_the_same() {
    let lines = [
        "if (a &lt; b &amp;&amp; c)",
        "&amp;lt;b&amp;gt;",
        "100&#37;&#37; и &#36;= и %%&#37;",
        r"\# Заголовок",
        r"\\## 5 — a.png",
        r"\#тег и \\#тег",
        r"\---",
        r"\```",
        r"> \```",
        r"\_Текста нет._",
        // до «:» больше двадцати знаков, а развернуть сущности — меньше: пароль, увиденный только со второго раза
        "пароль &lt;&lt;&lt;&lt;&lt;&lt;: Qwerty12",
    ];
    let mut wrong = Vec::new();
    for line in lines {
        let text = format(&owner(), &[read(&[line]), next_one()]);
        let again = parse(&text).map(|shots| format(&owner(), &shots));
        if again.as_ref() != Some(&text) {
            let second = again.as_ref().and_then(|t| t.split(" байт\n\n").nth(1)).and_then(|t| t.lines().next());
            wrong.push(format!("«{line}»: сперва «{}», потом {second:?}", body(&read(&[line])).trim_end()));
        }
    }
    all_right(wrong);
}

// ---------- пароли ----------

#[test]
fn a_password_on_a_picture_is_hidden_however_its_lines_were_split() {
    let samples: [&[&str]; 8] = [
        &["Логин: petrova", "Пароль: Qwerty12"],
        &["Пароль:", "Qwerty12"],
        &["Пароль:", "", "   ", "Qwerty12"],
        &["Пароль", ": Qwerty12"],
        // длинная строка письма перенесена: слово «пароль» и сам пароль — на разных строках снимка
        &["Ваш новый пароль для", "входа: Qwerty12", "Смените его"],
        &["password = Qwerty12"],
        &["Пароль: <Qwerty12>"],
        // скрывать надо до замен html: «$=», ставшее сущностью, спрятало бы от `mask` знак «=»
        &["pwd$=Qwerty12"],
    ];
    let mut wrong = Vec::new();
    for lines in samples {
        let text = body(&read(lines));
        if text.contains("Qwerty12") || text.matches("[скрыт]").count() != 1 {
            wrong.push(format!("{lines:?}: {text:?}"));
        }
    }
    all_right(wrong);
}

#[test]
fn a_password_label_at_the_end_of_a_picture_hides_nothing_on_the_next_one() {
    let shots = [read(&["Введите пароль:"]), next_one()];
    assert_eq!(back(&shots), shots);
}

// ---------- почему не прочитан ----------

#[test]
fn the_reason_of_an_error_is_one_protected_line_and_reads_back() {
    // причина; что в файле; что прочитано
    let samples = [
        ("картинка повреждена", "_Не прочитан: картинка повреждена._\n", "картинка повреждена"),
        ("Файл занят. Код 0x80070020.", "_Не прочитан: Файл занят. Код 0x80070020.._\n", "Файл занят. Код 0x80070020."),
        ("", "_Не прочитан: ._\n", ""),
        ("нет доступа:\r\n\r\n## 5 — a.png\n", "_Не прочитан: нет доступа: ## 5 — a.png._\n", "нет доступа: ## 5 — a.png"),
        ("<b>сбой</b> %%", "_Не прочитан: &lt;b>сбой&lt;/b> %&#37;._\n", "<b>сбой</b> %%"),
        ("пароль от\nархива: Qwerty12", "_Не прочитан: пароль от архива: [скрыт]._\n", "пароль от архива: [скрыт]"),
    ];
    let mut wrong = Vec::new();
    for (reason, line, again) in samples {
        let failed = shot("98771 — битый.png", 10, Err(reason));
        let got = body(&failed);
        if got != line {
            wrong.push(format!("{reason:?} в файле: {got:?}"));
        }
        let got = parse(&format(&owner(), &[failed, next_one()]));
        if got != Some(vec![shot("98771 — битый.png", 10, Err(again)), next_one()]) {
            wrong.push(format!("{reason:?} прочитана иначе: {got:?}"));
        }
    }
    all_right(wrong);
}

// ---------- имена файлов ----------

/// Сущности html — их знаками, как их показывает Markdown.
fn unentity(text: &str) -> String {
    let entities = [("&lt;", "<"), ("&gt;", ">"), ("&#36;", "$"), ("&#37;", "%"), ("&amp;", "&")];
    entities.iter().fold(text.to_string(), |text, (entity, sign)| text.replace(entity, sign))
}

/// Куда ведёт ссылка: сущности html и «%20» разворачивает тот, кто показывает Markdown.
fn opens(link: &str) -> String {
    let link = unentity(link);
    let (bytes, mut out, mut i) = (link.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        let code = link.get(i + 1..i + 3).and_then(|hex| u8::from_str_radix(hex, 16).ok()).filter(|_| bytes[i] == b'%');
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Что не так с именем: читается не тем же, ссылка ведёт не туда или рвётся, в заголовке — разметка.
fn name_problems(name: &str) -> Vec<String> {
    let shots = [shot(name, 1, Ok(&["текст"])), next_one()];
    let text = format(&owner(), &shots);
    let mut wrong = Vec::new();
    if parse(&text).as_deref() != Some(&shots[..]) {
        wrong.push(format!("«{name}» прочитано иначе: {:?}", parse(&text)));
    }
    let link = text.split("[Снимок](<").nth(1).and_then(|rest| rest.split_once(">) · 1 байт\n")).map_or("", |(link, _)| link);
    if opens(link) != format!("files/2026-12/702180/{name}") || link.contains(['<', '>', '`', '\n']) {
        wrong.push(format!("«{name}»: ссылка «{link}»"));
    }
    let heading = text.lines().find(|l| l.starts_with("## ")).unwrap_or("");
    if ["%%", "$=", "<b>", "<%"].iter().any(|bad| heading.contains(bad) || link.contains(bad)) {
        wrong.push(format!("«{name}»: команда или html в «{heading}», «{link}»"));
    }
    wrong
}

/// Имена, какими их кладёт на диск выгрузка (`files::disk_name`): что Windows запрещает и что ломает ссылки Obsidian, она уже убрала,
/// а «&», «%», «$=», скобки и кавычки — нет.
#[test]
fn a_file_name_reads_back_the_same_and_its_link_opens_the_file() {
    let long = format!("{}.png", "Очень длинное имя снимка ".repeat(20));
    let names = [
        "снимок.png",
        "Снимок экрана (2).png",
        "Снимок [1] <b>.png",
        "don't «так» “и так” 'нет'.png",
        "скидка 50%.png",
        "a%20b.png",
        "a%%b%25.png",
        "a&lt;b&gt;c&amp;d.png",
        "Р&Д.png",
        "x$=1.png",
        "пароль=Qwerty12.png",
        "a — b — c.png",
        "a>) · 5 байт.png",
        "_Текста нет._",
        "",
        &long,
    ];
    all_right(names.iter().flat_map(|name| name_problems(&disk_name(98765, Some(name), 200))).collect());
}

/// Файл мог лечь под этим именем раньше, быть переименован руками или прийти по git не с Windows, где можно и «<», и «>».
#[test]
fn a_name_the_export_would_have_cleaned_reads_back_too() {
    let names = [
        "98765 — [1] #тег.png",
        "98765 — %%a%%.png",
        "98765 — `$= dv.current()`.png",
        "98765 — a^b  c.png",
        "98765 — ##.png",
        "98765 — <b>) · 5 байт.png",
        "98765 — <% tp.file %>.png",
    ];
    all_right(names.iter().flat_map(|name| name_problems(name)).collect());
}

#[test]
fn a_percent_sign_in_a_link_is_written_as_its_code() {
    let text = format(&owner(), &[shot("98765 — a%20b.png", 1, Ok(&[]))]);
    // иначе ссылка открывала бы «a b.png»
    assert!(text.contains("(<files/2026-12/702180/98765 — a%2520b.png>)"), "{text}");
    assert!(text.contains("\n## 98765 — a%20b.png\n"), "в заголовке — имя как есть:\n{text}");
}

#[test]
fn the_link_of_a_ticket_without_a_date_starts_from_the_root_of_the_base() {
    let text = format(&Owner { id: 5, month: "без даты".into() }, &[read(&[])]);
    assert!(text.contains("\n[Снимок](<files/без даты/5/98765 — снимок.png>) · 120345 байт\n"), "{text}");
    assert!(text.contains("\nid: 5\n") && text.contains("\n# Текст на снимках заявки #5\n"), "{text}");
}

#[test]
fn sizes_and_numbers_at_the_limits_read_back() {
    let largest = shot("2147483647 — a.png", u64::MAX, Ok(&["а"]));
    let shots = [largest, shot("1", 0, Ok(&[]))];
    assert_eq!(back(&shots), shots, "и имя из одного номера");
}

// ---------- туда и обратно на случайном ----------

/// Своя простая последовательность: одинаковая при каждом запуске.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
    /// До `max` кусочков подряд.
    fn text(&mut self, pieces: &[&str], max: usize) -> String {
        (0..self.below(max + 1)).map(|_| pieces[self.below(pieces.len())]).collect()
    }
    fn shots(&mut self, pieces: &[&str]) -> Vec<Shot> {
        (0..self.below(4))
            .map(|_| {
                let file = 1 + self.below(99_999) as i32;
                let name = self.text(&NAMES, 6) + [".png", ".jpg", ""][self.below(3)];
                let lines = match self.below(6) {
                    0 => Err(self.text(pieces, 5)),
                    1 => Ok(vec![]),
                    _ => Ok((0..1 + self.below(6)).map(|_| self.text(pieces, 5)).collect()),
                };
                Shot { file, name: disk_name(file, Some(&name), 20 + self.below(100)), size: self.below(1 << 30) as u64, lines }
            })
            .collect()
    }
}

const NAMES: [&str; 20] =
    ["скрин", "a", " ", " — ", "%", "%20", "%25", "%%", "&lt;", "&amp;", "&", "(", ")", "'", "$=", "пароль=", ">) · 5", "[x]", "#1", "_"];

/// Чем снимок может навредить разметке: слова и пробелы, начала строк, html и команды, строки самой программы. Всё это возвращается
/// точно таким же.
const MARKUP: [&[&str]; 4] = [
    &["слово", "Ошибка", "42", " ", " ", "  ", "\t", ":", "`", "$"],
    &["#", "##", "# ", "#тег", "-", "- ", "--", "---", "=", "===", "*", "* ", "***", "_", "___", "```", "~~~", ">", "> ", "1. "],
    &["<", "<b>", "</div>", "<!--", "<%", "%", "%%", "$="],
    &["## 98799 — чужой.png", "_Текста нет._", "_Не прочитан: сбой._", "[Снимок](<files/2026-12/5/1 — a.png>) · 5 байт"],
];

/// А это файл вправе прочитать чуть иначе («&lt;» со снимка — как «<»), но не меняться от записи к записи: «\», сущности, пароли, переводы
/// строк внутри строки.
const TRICKY: [&[&str]; 4] = [
    &["\\", "\\#", "\\---", "\\_"],
    &["&", "&lt;", "&#37;", "&#36;", "&#36;=", "&amp;", "lt;", "#37;"],
    &["пароль", "Пароль: ", "pass", "pwd=", "[скрыт]"],
    &["\n", "\r\n", "\r"],
];

/// Буквы и цифры распознанного подряд: они не пропадают, как бы ни записали знаки между ними. На снимке пароль — None: он скрыт.
fn words(shot: &Shot) -> Option<String> {
    let mut text = one_line(&shot.lines.as_ref().map_or_else(Clone::clone, |lines| lines.join(" ")));
    if text.contains(HIDDEN) || mask(&text) != text {
        return None;
    }
    while unentity(&text) != text {
        text = unentity(&text);
    }
    Some(text.chars().filter(|c| c.is_alphanumeric()).collect())
}

/// Что не так со снимками, записанными и прочитанными: правила одни для любых.
fn round_trip_problem(shots: &[Shot]) -> Option<String> {
    let text = format(&owner(), shots);
    let Some(got) = parse(&text) else { return Some(format!("свой файл не узнан:\n{text}")) };
    let kind = |s: &Shot| match &s.lines {
        Ok(lines) if lines.iter().all(|l| l.trim().is_empty()) => "текста нет",
        Ok(_) => "текст",
        Err(_) => "не прочитан",
    };
    let known = |shots: &[Shot]| shots.iter().map(|s| (s.file, s.name.clone(), s.size, kind(s))).collect::<Vec<_>>();
    if known(&got) != known(shots) {
        return Some(format!("прочитаны другие снимки: {:?}\n{text}", known(&got)));
    }
    if let Some((was, is)) = shots.iter().zip(&got).find(|(was, is)| words(was).is_some_and(|w| words(is) != Some(w))) {
        return Some(format!("слова пропали или прибавились: {was:?} и {is:?}\n{text}"));
    }
    let again = format(&owner(), &got);
    if again != text {
        let differs = text.split('\n').zip(again.split('\n')).find(|(a, b)| a != b);
        return Some(format!("вторая запись другая, первая не та строка: {differs:?}\n{text}"));
    }
    // разметка файла — только своя
    let own = |l: &str| l == "---" || l.starts_with("# Текст на снимках заявки #") || l.starts_with("## ");
    let (own, rest): (Vec<&str>, Vec<&str>) = text.split('\n').partition(|l| own(l));
    if own.len() != 3 + shots.len() || text.contains('\r') {
        return Some(format!("в файле лишние заголовки, черта или \\r: {own:?}\n{text}"));
    }
    if let Some(line) = rest.iter().find(|l| starts_markup(l) || ["%%", "$=", "<b>", "</", "<!", "<%"].iter().any(|bad| l.contains(bad))) {
        return Some(format!("строка с разметкой: {line:?}\n{text}"));
    }
    None
}

#[test]
fn whatever_was_recognised_reads_back_and_does_not_change_when_written_again() {
    let pieces = [MARKUP.concat(), TRICKY.concat()].concat();
    let mut dice = Dice(20261225);
    for n in 0..4000 {
        let shots = dice.shots(&pieces);
        if let Some(problem) = round_trip_problem(&shots) {
            panic!("образец {n}: {shots:?}\n{problem}");
        }
    }
}

#[test]
fn markup_on_a_picture_reads_back_exactly_as_recognised() {
    let pieces = MARKUP.concat();
    let mut dice = Dice(1120);
    for n in 0..4000 {
        let shots = dice.shots(&pieces);
        let line = |l: &String| Some(one_line(l)).filter(|l| !l.is_empty());
        let clean = |s: &Shot| match &s.lines {
            Ok(lines) => Ok(lines.iter().filter_map(line).collect()),
            Err(why) => Err(one_line(why)),
        };
        let want: Vec<Shot> = shots.iter().map(|s| Shot { lines: clean(s), ..s.clone() }).collect();
        let got = parse(&format(&owner(), &shots));
        assert!(got.as_ref() == Some(&want), "образец {n}:\nснято     {want:?}\nпрочитано {got:?}");
    }
}

// ---------- чей это файл ----------

/// Файл заявки, каким его писала бы самая первая выгрузка: тот же `source` и тот же номер формата.
fn ticket_file_of_format_one() -> String {
    let found = Found { id: 702180, name: "Не печатает".into(), ..Found::default() };
    let date = chrono::DateTime::parse_from_rfc3339("2026-12-01T10:00:00+03:00").unwrap();
    let text = export::format(&found, &[], "https://is.example/Task/View/702180", &date, false, &Context::default());
    let old = text.replace(&format!("\nformat: {}\n", export::FORMAT_VERSION), "\nformat: 1\n");
    assert_ne!(old, text, "номер формата заменён");
    old
}

/// Чужой файл, принятый за наш, программа переписала бы: не наш — всё, где нет наших свойств, нашего номера формата и нашего заголовка.
#[test]
fn a_file_that_is_not_ours_is_not_read() {
    assert!(parse(GOLDEN).is_some(), "образец — наш");
    let without = |line: &str| {
        assert!(GOLDEN.contains(line), "в образце есть {line:?}");
        GOLDEN.replacen(line, "", 1)
    };
    let with = |format: &str| GOLDEN.replacen("format: 1\n", format, 1);
    let samples = [
        ("пустой файл", String::new()),
        ("заметка человека", "# Снимки\n\n## 98765 — снимок.png\n\nТут ошибка при печати\n".to_string()),
        ("заметка со своими свойствами", "---\nid: 702180\ntags: [снимки]\n---\n\n# Текст на снимках заявки #702180\n".to_string()),
        ("наш файл, вставленный в заметку", format!("Вот что пишет программа:\n{GOLDEN}")),
        ("другая программа", GOLDEN.replacen("source: intraservice", "source: ocr-tool", 1)),
        ("нет source", without("source: intraservice\n")),
        ("нет format", without("format: 1\n")),
        ("format пустой", with("format:\n")),
        ("format не число", with("format: 1a\n")),
        ("формат новее", with("format: 2\n")),
        ("формат новее, начинается с единицы", with("format: 10\n")),
        ("нет заголовка", without("# Текст на снимках заявки #702180\n")),
        ("файл заявки формата 1", ticket_file_of_format_one()),
    ];
    let wrong = samples.iter().filter_map(|(what, text)| parse(text).map(|got| format!("{what}: принят за наш, снимков {}", got.len())));
    all_right(wrong.collect());
}

/// git на Windows отдаёт файл с CRLF, Блокнот добавляет метку UTF-8, редактор срезает пробелы в конце строк: файл всё тот же.
#[test]
fn our_file_with_other_line_ends_reads_the_same() {
    let bom = char::from_u32(0xFEFF).unwrap();
    let trimmed: Vec<&str> = GOLDEN.lines().map(str::trim_end).collect();
    let samples = [
        ("CRLF", GOLDEN.replace('\n', "\r\n")),
        ("метка UTF-8 и CRLF", format!("{bom}{}", GOLDEN.replace('\n', "\r\n"))),
        ("без пробелов в конце строк", trimmed.join("\n") + "\n"),
    ];
    let mut wrong = Vec::new();
    for (what, text) in samples {
        let got = parse(&text);
        if got != Some(kept()) {
            wrong.push(format!("{what}: {got:?}"));
        } else if format(&owner(), &got.unwrap()) != GOLDEN {
            wrong.push(format!("{what}: записан снова не как образец"));
        }
    }
    all_right(wrong);
}

/// Обрезанный файл — наш, раз цел его заголовок: целые снимки не читать заново, недописанный — прочитать.
#[test]
fn a_file_cut_in_the_middle_keeps_its_whole_pictures_only() {
    let title = "# Текст на снимках заявки #702180\n";
    let title_from = GOLDEN.find(title).unwrap();
    let ends: Vec<usize> = GOLDEN.match_indices("\n\n## ").map(|(at, _)| at + 1).skip(1).chain([GOLDEN.len()]).collect();
    let all = kept();
    let mut wrong = Vec::new();
    for at in (0..GOLDEN.len()).filter(|&at| GOLDEN.is_char_boundary(at)) {
        let cut = &GOLDEN[..at];
        let got = parse(cut);
        if at <= title_from && got.is_some() {
            wrong.push(format!("обрезан на {at}, до заголовка: {got:?}"));
        }
        if at < title_from + title.len() {
            continue;
        }
        let Some(got) = got else {
            wrong.push(format!("обрезан на {at}: не узнан"));
            continue;
        };
        let whole = ends.iter().filter(|&&end| end <= at).count();
        // обрыв ровно на конце строки текста от целого снимка не отличить: лишним может быть только такой последний
        let begun = |s: &Shot| match (&s.lines, &all[whole].lines) {
            (Ok(lines), Ok(full)) => cut.ends_with('\n') && !lines.is_empty() && full.starts_with(lines),
            _ => false,
        };
        // оборван внутри «## »: начался ли следующий снимок, не видно — предыдущий можно прочитать и заново
        let least = if ["\n#", "\n##", "\n## "].iter().any(|start| cut.ends_with(start)) { whole.saturating_sub(1) } else { whole };
        let fits = |(i, s): (usize, &Shot)| if i < whole { *s == all[i] } else { i == whole && (*s == all[i] || begun(s)) };
        if got.len() < least || !got.iter().enumerate().all(fits) {
            wrong.push(format!("обрезан на {at}, целых снимков {whole}: {got:?}"));
        }
    }
    all_right(wrong);
}

/// Раздел без ссылки, размера или итога — не снимок: его прочитают заново, соседние целы.
#[test]
fn a_damaged_picture_is_left_out_and_its_neighbours_are_kept() {
    let shots = [read(&["первый"]), shot("98770 — второй.png", 2048, Ok(&["второй"])), next_one()];
    let text = format(&owner(), &shots);
    assert_eq!(parse(&text).as_deref(), Some(&shots[..]), "целый файл");
    let second = "## 98770 — второй.png\n\n[Снимок](<files/2026-12/702180/98770 — второй.png>) · 2048 байт\n\nвторой\n";
    let samples = [
        ("заметка", "## Заметка\n\nэто дописал человек\n"),
        ("нет ссылки", "## 98770 — второй.png\n\nвторой\n"),
        ("нет размера", "## 98770 — второй.png\n\n[Снимок](<files/2026-12/702180/98770 — второй.png>)\n\nвторой\n"),
        ("нет итога", "## 98770 — второй.png\n\n[Снимок](<files/2026-12/702180/98770 — второй.png>) · 2048 байт\n"),
        ("один заголовок", "## 98770 — второй.png\n"),
    ];
    let mut wrong = Vec::new();
    for (what, section) in samples {
        let damaged = text.replacen(second, section, 1);
        assert_ne!(damaged, text, "{what}: раздел заменён");
        let got = parse(&damaged);
        if got != Some(vec![shots[0].clone(), next_one()]) {
            wrong.push(format!("{what}: {got:?}"));
        }
    }
    all_right(wrong);
}

// ---------- слова ----------

#[test]
fn the_words_are_the_recognised_text_alone_with_an_empty_line_between_pictures() {
    let words = "Не удалось провести документ «Заказ № 15»\nОбратитесь к администратору\n\n\
                 ## 98799 — чужой.png\n[Снимок](<files/2026-12/5/98799 — чужой.png>) · 7 байт\n_Текста нет._\n---\n=====\n```\n\
                 #принтер не печатает\n<b>Важно</b> %%скрыто%% $= 1\nПароль:\n[скрыт]\nИтого 3 листа";
    assert_eq!(words_of(&Tmp::with(GOLDEN).0, &owner()).as_deref(), Some(words));
}

#[test]
fn the_words_are_read_from_a_file_with_crlf_too() {
    let text = format(&owner(), &[read(&["первая", "вторая"]), next_one()]);
    let dir = Tmp::with(&text.replace('\n', "\r\n"));
    assert_eq!(words_of(&dir.0, &owner()).as_deref(), Some("первая\nвторая\n\nСледующий снимок"));
}

#[test]
fn there_are_no_words_without_our_file_or_without_recognised_text() {
    assert!(words_of(&Tmp::with(GOLDEN).0, &owner()).is_some(), "образец прочитан");
    let nothing = format(&owner(), &[shot("98770 — пусто.png", 2048, Ok(&[])), shot("98771 — битый.png", 10, Err("картинка повреждена"))]);
    assert!(parse(&nothing).is_some(), "файл без слов — наш:\n{nothing}");
    let samples = [
        ("файла нет", Tmp::new()),
        ("чужая заметка", Tmp::with("# Снимки\n\nошибка при печати\n")),
        ("формат новее", Tmp::with(&GOLDEN.replacen("format: 1\n", "format: 2\n", 1))),
        ("ни на одном снимке нет текста", Tmp::with(&nothing)),
        ("снимков нет", Tmp::with(&format(&owner(), &[]))),
    ];
    let wrong = samples.iter().filter_map(|(what, dir)| words_of(&dir.0, &owner()).map(|got| format!("{what}: {got:?}")));
    all_right(wrong.collect());
    assert_eq!(words_of(&Tmp::with(GOLDEN).0, &Owner { id: 5, ..owner() }), None, "файл другой заявки");
}
