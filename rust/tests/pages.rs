//! Страницы базы, написанные агентом (1.9.0, docs/HISTORY.md «1.9.0», решения 1–3; проверки 1–11): текст без разметки и какие статьи подходят к
//! карточке. Содержание придумано. Слова подбора латинские: они не режутся до основ, и счёт выходит точно.

use chrono::DateTime;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticketboard::export::table::Row;
use ticketboard::export::{Context, format};
use ticketboard::intraservice::{Extra, Found};
use ticketboard::pages::{Article, Page, Section, answer, article, articles, fitting, look, page, stamp};
use ticketboard::similar::Question;

fn section(head: &str, text: &str) -> Section {
    Section { head: head.into(), text: text.into() }
}

/// Текст единственного раздела страницы.
fn plain(text: &str) -> String {
    let sections = page("a.md", text).sections;
    assert!(sections.len() < 2, "{sections:?}");
    sections.into_iter().next().unwrap_or_default().text
}

// ---------- страница ----------

const ANSWER: &str = "# 70114 — Не печатает принтер\n\n[Заявка](https://is.example/Task/View/70114) · Заявкина А.\n\n**Суть.** Служба печати стоит.\n\n\
                      ## Что сделать\n1. Перезапустить службу.\n2. Проверить `spool_dir`.\n\n## Что сказать заявителю\n> Служба печати перезапущена.\n";

#[test]
fn a_page_is_its_title_and_sections_without_markup() {
    let got = page("answers/70114.md", ANSWER);
    let want = Page {
        file: "answers/70114.md".into(),
        title: "70114 — Не печатает принтер".into(),
        sections: vec![
            section("", "Заявка · Заявкина А.\n\nСуть. Служба печати стоит."),
            section("Что сделать", "1. Перезапустить службу.\n2. Проверить spool_dir."),
            section("Что сказать заявителю", "Служба печати перезапущена."),
        ],
    };
    assert_eq!(got, want);
    assert_eq!(got.beginning(), "Заявка · Заявкина А. Суть. Служба печати стоит.");
}

#[test]
fn a_page_without_a_heading_is_named_by_its_file() {
    assert_eq!(page("Knowledge Base/06/Нет связи.md", "текст").title, "Нет связи");
    assert_eq!(page("Knowledge Base/06/Нет связи.md", "# \nтекст").title, "Нет связи", "пустой заголовок");
    let got = page("a.md", "## Раздел\nтекст");
    assert_eq!((got.title.as_str(), got.sections), ("a", vec![section("Раздел", "текст")]), "раздел — не название");
    assert_eq!(page("a.md", ""), Page { file: "a.md".into(), title: "a".into(), sections: vec![] });
    assert_eq!(page("a.md", "").beginning(), "");
}

#[test]
fn properties_are_not_text() {
    let text = "---\nтип: диагностика\nключевые_слова: [принтер]\n---\n\n# Печать\nтекст\n";
    assert_eq!(page("a.md", text).sections, [section("", "текст")]);
    // строка «---» внутри текста свойства не открывает
    assert_eq!(page("a.md", "текст\n---\nниже: да\n---\nещё").sections, [section("", "текст\n\nниже: да\n\nещё")]);
    // свойства не закрыты — это текст
    assert_eq!(page("a.md", "---\nтип: диагностика\n").sections, [section("", "тип: диагностика")]);
}

#[test]
fn a_second_first_level_heading_starts_a_section_and_lesser_ones_stay_in_the_text() {
    let got = page("a.md", "# Имя\n# Ещё\n### Мелкий\nтекст\n#тег в тексте\n## Пустой раздел\n## [[Печать|С разметкой]] **да**");
    assert_eq!(got.title, "Имя");
    assert_eq!(got.sections, [section("Ещё", "Мелкий\nтекст\n#тег в тексте"), section("Пустой раздел", ""), section("С разметкой да", "")]);
}

#[test]
fn a_beginning_is_the_first_text_whatever_section_it_is_in_and_not_all_of_it() {
    assert_eq!(page("a.md", "# Имя\n## Пусто\n## Есть\nодин\n\nдва").beginning(), "один два");
    assert_eq!(page("a.md", &"ы".repeat(5000)).beginning().chars().count(), 400);
}

#[test]
fn emphasis_links_and_pictures_become_words() {
    for (raw, want) in [
        ("**жирный** и *наклонный*, ~~зачёркнутый~~", "жирный и наклонный, зачёркнутый"),
        ("см. [[Статья о печати]].", "см. Статья о печати."),
        ("см. [[Статья о печати|статью]] и [[Другая#Раздел]]", "см. статью и Другая"),
        ("выше: [[#Причины]]", "выше: Причины"),
        ("[Заявка](https://is.example/Task/View/1) и [[не ссылка", "Заявка и [[не ссылка"),
        ("до ![[Pasted image 1.png]] после ![схема](a.png)", "до (картинка) после (картинка)"),
        ("5*3*2 = 30, a * b * c, file_name_x, 2*", "5*3*2 = 30, a * b * c, file_name_x, 2*"),
        ("массив [1] и (да) — [нет] (мимо)! Всё!", "массив [1] и (да) — [нет] (мимо)! Всё!"),
        ("сноска * в тексте* и дальше", "сноска * в тексте* и дальше"),
        ("маска (*а*б)", "маска (*а*б)"),
        (r"\*не выделено\*, C:\Temp, \\srv\share", r"*не выделено*, C:\Temp, \\srv\share"),
        ("**[[Печать|о *печати*]]**", "о печати"),
        ("строка<br>ниже", "строка\nниже"),
    ] {
        assert_eq!(plain(raw), want, "{raw}");
    }
}

#[test]
fn code_stays_as_written() {
    assert_eq!(plain("запрос `SELECT * FROM a WHERE b = '**'` и **всё**"), "запрос SELECT * FROM a WHERE b = '**' и всё");
    assert_eq!(plain("`[[не ссылка]]`"), "[[не ссылка]]");
    assert_eq!(plain("**раз** `**два**` **три** `**четыре**` **пять**"), "раз **два** три **четыре** пять");
    assert_eq!(plain("одна ` и **жирный**"), "одна  и жирный", "не закрыта — не код");
    let fenced = "до\n```sql\n# не заголовок\n## и это\n| a | b |\n**\n```\n- после";
    assert_eq!(plain(fenced), "до\n# не заголовок\n## и это\n| a | b |\n**\n• после");
}

#[test]
fn a_fence_on_one_line_is_code_and_the_rest_of_the_page_stays_text() {
    let got = page("a.md", "```ipconfig /flushdns```\n\n## Дальше\n- **пункт**\n```\n**код**\n```\n- после");
    assert_eq!(got.sections, [section("", "ipconfig /flushdns"), section("Дальше", "• пункт\n**код**\n• после")]);
}

#[test]
fn a_file_with_windows_line_ends_reads_the_same() {
    let unix = format!("{ANSWER}\n| а | б |\n|---|---|\n| 1 | 2 |\n\n```\nкод\n```\n---\nконец\n");
    let windows = unix.replace('\n', "\r\n");
    assert_eq!(page("a.md", &windows), page("a.md", &unix));
    let unix = keyed("alpha bravo charlie, 1001", "# Имя\nтекст");
    let windows = article("a.md", &unix.replace('\n', "\r\n")).expect("статья");
    assert_eq!(windows.page, article("a.md", &unix).unwrap().page);
    assert_eq!(found(&ask("alpha bravo charlie"), &[windows]), ["a"]);
}

#[test]
fn a_table_is_lines_of_its_cells() {
    let table = "| Причина | Что делали | Заявка |\n|---|:--:|---|\n| Служба **стоит** | [[Перезапуск\\|перезапустить]] | 70114 |\n| Нет бумаги | | |\n| — | a \\| b | 5 |\n\nтекст | не таблица";
    let want = "Причина — Что делали — Заявка\n• Служба стоит — перезапустить — 70114\n• Нет бумаги\n• — — a | b — 5\n\nтекст | не таблица";
    assert_eq!(plain(table), want);
    assert_eq!(plain("текст\n| а | б |\n|---|---|\n| 1 | 2 |"), "текст\nа — б\n• 1 — 2", "шапка таблицы после текста — тоже шапка");
    // строка с дефисом — не черта под заголовком, пустая — не черта тоже
    assert_eq!(plain("| Узел |\n| :-- |\n| srv-01 |\n| - |"), "Узел\n• srv-01");
    assert_eq!(plain("| Узел |\n|---|\n| | |\n| srv |"), "Узел\n• \n• srv");
}

#[test]
fn lists_quotes_and_rules_are_plain_lines() {
    assert_eq!(
        plain("- раз\n  - два\n* три\n+ четыре\n- [ ] дело\n1. пункт\n-5 градусов"),
        "• раз\n  • два\n• три\n• четыре\n• [ ] дело\n1. пункт\n-5 градусов"
    );
    assert_eq!(plain("> [!warning]- Осторожно\n> - пункт\n>> глубже"), "Осторожно\n• пункт\nглубже");
    assert_eq!(plain("раз\n\n\n---\n\n\nдва\n\n"), "раз\n\nдва");
}

// ---------- что считается статьёй ----------

fn keyed(keywords: &str, body: &str) -> String {
    format!("---\nтип: диагностика\nключевые_слова: [{keywords}]\n---\n\n{body}\n")
}

/// Статья с такими ключевыми словами и текстом под вторым заголовком.
fn about(name: &str, keywords: &str, text: &str) -> Article {
    article(&format!("Knowledge Base/{name}.md"), &keyed(keywords, &format!("# x\n## y\n{text}"))).expect("статья")
}

#[test]
fn only_a_page_with_keywords_is_an_article() {
    assert!(article("a.md", &keyed("alpha", "текст")).is_some());
    assert!(article("a.md", "---\nключевые_слова:\n  - alpha\n---\nтекст").is_some(), "списком построчно");
    assert!(article("a.md", "---\nтип: диагностика\n---\nключевые_слова: [alpha]").is_none(), "слова — в тексте, не в свойствах");
    assert!(article("a.md", "ключевые_слова: [alpha]\nтекст").is_none());
}

// ---------- подбор ----------

fn row(id: i32, title: &str, service: &str) -> Row {
    Row { id, title: title.into(), service: service.into(), file: format!("tickets/2026-10/{id} — t.md"), ..Row::default() }
}

/// Таблица, где слов вопроса нет: каждое — самое редкое. Заявки 1000… — сервис «Печать».
fn quiet() -> Vec<Row> {
    (0..60).map(|i| row(1000 + i, "zulu", if i < 30 { "Печать" } else { "Почта" })).collect()
}

fn no_files(_: &str) -> Option<String> {
    None
}

fn ask(title: &str) -> Question {
    Question { title: title.into(), service: "Печать".into(), ..Question::default() }
}

fn names(pages: &[Page]) -> Vec<&str> {
    pages.iter().map(|p| p.file.trim_start_matches("Knowledge Base/").trim_end_matches(".md")).collect()
}

fn found(question: &Question, articles: &[Article]) -> Vec<String> {
    names(&fitting(question, articles, &quiet(), &no_files)).into_iter().map(String::from).collect()
}

// у слова, которого нет в заявках, вес ln(1 + 60,5 / 0,5) = 4,80: три таких слова — 14,4, порог — 10

#[test]
fn an_article_with_the_words_of_the_question_is_found() {
    let all = [about("своя", "alpha bravo charlie, 1001", ""), about("чужая", "delta echo foxtrot, 1001", "")];
    assert_eq!(found(&ask("alpha bravo charlie"), &all), ["своя"]);
    assert_eq!(found(&ask("hotel india juliet"), &all), [""; 0]);
    assert_eq!(found(&ask(""), &all), [""; 0]);
}

#[test]
fn words_of_the_name_the_title_the_stage_the_lead_and_the_headings_count_in_full() {
    let whole = |file: &str, text: &str| {
        let a = article(file, text).unwrap();
        // два слова из трёх в полную силу — 9,6: мало; со словами в половину — 12,0; все три — 14,4. Вопрос из двух слов вполовину — 4,8
        found(&ask("alpha bravo charlie"), &[a]).len()
    };
    let props = "---\nключевые_слова: [alpha, 1001]\nэтап: ";
    assert_eq!(whole("a.md", &format!("{props}bravo\n---\ncharlie")), 1, "этап и вступление");
    assert_eq!(whole("charlie.md", &format!("{props}x\n---\n# bravo")), 1, "имя файла и название");
    assert_eq!(whole("a.md", &format!("{props}x\n---\n## bravo\nx\n## charlie")), 1, "заголовки");
    assert_eq!(whole("a.md", "---\nключевые_слова:\n  - alpha\n  - bravo 1001\nэтап: x\n---\n## charlie"), 1, "слова построчно");
    assert_eq!(whole("a.md", &format!("{props}x\n---\n## y\nbravo charlie")), 0, "в тексте — вполовину: 4,8 + 4,8 = 9,6");
    assert_eq!(whole("a.md", &format!("{props}bravo\n---\n## y\ncharlie")), 1, "9,6 + 2,4 = 12,0");
}

#[test]
fn a_word_of_the_description_weighs_about_a_third() {
    let all = [about("a", "alpha bravo charlie delta echo, 1001", "")];
    let described = |description: &str| Question { description: description.into(), ..ask("alpha bravo") };
    // 9,59 + 0,35 × 4,80 = 11,3; слово, что уже в названии, второй раз не в счёт
    assert_eq!(found(&described("charlie"), &all), ["a"]);
    assert_eq!(found(&described("alpha bravo"), &all), [""; 0]);
    assert_eq!(
        found(&Question { description: "alpha bravo charlie delta echo".into(), ..ask("") }, &all),
        [""; 0],
        "5 × 0,35 × 4,80 = 8,4"
    );
}

#[test]
fn only_sixty_words_of_the_description_count() {
    let filler: Vec<String> = (0..59).map(|i| format!("q{}{}", char::from(b'a' + i / 26), char::from(b'a' + i % 26))).collect();
    let all = [about("a", "alpha bravo charlie, 1001", "")];
    let described = |words: String| Question { description: words, ..ask("alpha bravo") };
    assert_eq!(found(&described(filler.join(" ") + " charlie"), &all), ["a"], "шестидесятое");
    assert_eq!(found(&described(filler.join(" ") + " qzz charlie"), &all), [""; 0], "шестьдесят первое");
}

#[test]
fn a_word_common_in_tickets_weighs_little_wherever_it_stands_in_them() {
    let all = [about("a", "alpha bravo charlie, 1001", "")];
    let mut table = quiet();
    assert_eq!(names(&fitting(&ask("alpha bravo charlie"), &all, &table, &no_files)), ["a"]);
    for r in table.iter_mut().step_by(2) {
        r.title = "charlie".into();
    }
    assert_eq!(names(&fitting(&ask("alpha bravo charlie"), &all, &table, &no_files)), ["a"], "в каждой второй: 9,6 + 0,69");
    for r in &mut table {
        r.title = "charlie".into();
    }
    assert!(fitting(&ask("alpha bravo charlie"), &all, &table, &no_files).is_empty(), "в каждой: 9,6 + 0,01");
    // то же — в описаниях: они в файлах
    let file = |_: &str| Some(ticket_text(1, "charlie"));
    assert!(fitting(&ask("alpha bravo charlie"), &all, &quiet(), &file).is_empty());
}

/// Файл заявки с таким описанием, как его пишет выгрузка.
fn ticket_text(id: i32, description: &str) -> String {
    let found = Found { id, name: "zulu".into(), description: Some(description.into()), extra: Some(Extra::default()), ..Found::default() };
    format(&found, &[], "", &DateTime::parse_from_rfc3339("2026-12-01T10:00:00+03:00").unwrap(), false, &Context::default())
}

#[test]
fn rarity_is_measured_over_the_whole_table_by_sixty_files() {
    // шестьсот заявок, частое слово — только во второй половине таблицы
    let mut table: Vec<Row> = (0..600).map(|i| row(1000 + i, if i < 300 { "zulu" } else { "charlie" }, "Печать")).collect();
    let all = [about("a", "alpha bravo charlie delta echo, 1001", "")];
    let read = std::cell::RefCell::new(HashSet::new());
    let count = |f: &str| {
        read.borrow_mut().insert(f.to_string());
        None
    };
    // 0,69 + 4,80 + 4,80 = 10,3
    assert_eq!(names(&fitting(&ask("alpha bravo charlie"), &all, &table, &count)), ["a"]);
    assert_eq!(read.borrow().len(), 60);
    // два слова часты во второй половине: 4,80 + 0,69 + 0,69; по одним первым шестидесяти они были бы редкими
    table.iter_mut().skip(300).for_each(|r| r.title = "charlie bravo".into());
    assert!(fitting(&ask("alpha bravo charlie"), &all, &table, &no_files).is_empty());
    table.iter_mut().skip(1).for_each(|r| r.title = "charlie bravo".into());
    assert!(fitting(&ask("alpha bravo charlie delta"), &all, &table, &no_files).is_empty(), "0,1 + 0,1 + 4,80 + 4,80 = 9,7");
}

#[test]
fn an_article_that_cites_no_ticket_of_the_same_service_needs_more_words() {
    // 1001 — «Печать», 1031 — «Почта». Три слова: 14,4 × 0,7 = 10,07 — ещё да; из них одно вполовину — уже нет
    let words = "alpha bravo";
    let all = |ticket: &str| [about("a", &format!("{words}, {ticket}"), "charlie")];
    let q = ask("alpha bravo charlie");
    assert_eq!(found(&q, &all("1001")), ["a"]);
    assert_eq!(found(&q, &all("1031 1001")), ["a"], "довольно одной");
    assert_eq!(found(&q, &all("1031")), [""; 0]);
    assert_eq!(found(&q, &all("")), [""; 0], "ни на что не ссылается");
    assert_eq!(found(&q, &all("ИР1001 2607-1001а")), [""; 0], "код документа — не номер заявки");
    assert_eq!(found(&Question { service: " печать ".into(), ..q.clone() }, &all("1001")), ["a"], "регистр и пробелы");
    let unnamed: Vec<Row> = quiet().into_iter().map(|r| Row { service: String::new(), ..r }).collect();
    assert!(
        fitting(&Question { service: String::new(), ..q.clone() }, &all("1001"), &unnamed, &no_files).is_empty(),
        "сервис не известен — не тот же"
    );
    assert_eq!(found(&ask("alpha bravo charlie"), &[about("a", "alpha bravo charlie", "")]), ["a"], "14,4 × 0,7 = 10,07");
}

#[test]
fn an_article_must_cover_two_fifths_of_what_the_articles_know_about() {
    // три слова из семи — 0,43, из восьми — 0,375; слово, которого нет ни в одной статье, не в счёт
    let all = [about("a", "alpha bravo charlie, 1001", ""), about("b", "delta echo foxtrot golf hotel", "")];
    assert_eq!(found(&ask("alpha bravo charlie delta echo foxtrot golf"), &all)[0], "a");
    let many = ask("alpha bravo charlie delta echo foxtrot golf hotel");
    assert!(!found(&many, &all).contains(&"a".to_string()));
    assert_eq!(found(&ask("alpha bravo charlie uniform victor whiskey yankee xray tango"), &all), ["a"]);
}

#[test]
fn the_best_three_the_best_first_and_equal_ones_by_name() {
    let three = "alpha bravo charlie, 1001";
    let all = [
        about("г", three, ""),
        about("в", three, ""),
        about("а", three, ""),
        about("я", "alpha bravo charlie delta, 1001", ""),
        about("б", three, ""),
    ];
    assert_eq!(found(&ask("alpha bravo charlie delta"), &all), ["я", "а", "б"]);
}

/// Счёт складывается из дробей: в разном порядке — чуть разный, и равные статьи менялись бы местами при каждом чтении базы.
#[test]
fn equal_articles_keep_their_order_every_time() {
    let table: Vec<Row> = (0..60).map(|i| row(1000 + i, ["zulu", "alpha", "alpha bravo", "charlie"][i as usize % 4], "Печать")).collect();
    let all = [about("б", "alpha bravo charlie delta echo, 1001", ""), about("а", "alpha bravo charlie delta foxtrot, 1001", "")];
    let q = ask("alpha bravo charlie delta echo foxtrot golf hotel");
    for n in 0..200 {
        assert_eq!(names(&fitting(&q, &all, &table, &no_files)), ["а", "б"], "раз {n}");
    }
}

#[test]
fn an_article_that_names_the_ticket_goes_first_and_needs_no_words() {
    let all = [about("похожа", "alpha bravo charlie, 1001", ""), about("о ней", "nothing", "разбирали в 70114, помогло")];
    let q = Question { id: Some(70114), ..ask("alpha bravo charlie") };
    assert_eq!(found(&q, &all), ["о ней", "похожа"]);
    assert_eq!(found(&Question { id: Some(7011), ..q.clone() }, &all), ["похожа"], "номер — целиком");
    let short = [about("a", "nothing", "123")];
    assert_eq!(found(&Question { id: Some(123), ..ask("x") }, &short), [""; 0], "три цифры — это не ссылка на заявку");
}

#[test]
fn the_ticket_itself_does_not_make_its_own_service_known() {
    // статья ссылается на 1031 («Почта») и на саму карточку: своей её делает имя, а не сервис — порог для порядка тот же
    let all = [about("о ней", "1001", ""), about("другая", "alpha bravo, 1001", "charlie")];
    let q = Question { id: Some(1001), ..ask("alpha bravo charlie") };
    assert_eq!(found(&q, &all), ["другая", "о ней"], "обе названы: по счёту");
}

#[test]
fn numbers_are_not_words() {
    // «0000000123» в вопросе и в статье — не сходство
    let all = [about("a", "alpha 0000000123 0000000456, 1001", "")];
    assert_eq!(found(&ask("alpha 0000000123 0000000456"), &all), [""; 0]);
}

// ---------- папка ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-pages-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
    fn put(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn articles_are_pages_with_keywords_of_the_knowledge_folder_at_any_depth() {
    let base = Tmp::new();
    let text = keyed("alpha", "текст");
    for file in ["Knowledge Base/сверху.md", "Knowledge Base/06 Диагностика/внутри.md", "Knowledge Base/06 Диагностика/глубже/ещё.md"]
    {
        base.put(file, &text);
    }
    for file in ["_служебная/a.md", "06/_черновик.md", ".obsidian/a.md", "06/.скрытая.md", "06/a.txt"] {
        base.put(&format!("Knowledge Base/{file}"), &text);
    }
    base.put("Knowledge Base/без слов.md", "# Имя\nтекст");
    base.put("Другая папка/a.md", &text);
    let mut files: Vec<String> = articles(&base.0).into_iter().map(|a| a.page.file).collect();
    files.sort();
    let want = ["Knowledge Base/06 Диагностика/внутри.md", "Knowledge Base/06 Диагностика/глубже/ещё.md", "Knowledge Base/сверху.md"];
    assert_eq!(files, want);
    assert!(articles(&Tmp::new().0).is_empty(), "папки нет");
}

#[test]
fn the_answer_of_a_ticket_is_the_page_named_by_its_number() {
    let base = Tmp::new();
    base.put("answers/70114.md", ANSWER);
    base.put("answers/70115.md", "\n\n");
    assert_eq!(answer(&base.0, Some(70114)).unwrap(), Some(page("answers/70114.md", ANSWER)));
    assert_eq!(answer(&base.0, Some(70115)).unwrap(), None, "пустой разбор — нет разбора");
    assert_eq!(answer(&base.0, Some(7)).unwrap(), None, "файла нет");
    assert_eq!(answer(&base.0, None).unwrap(), None, "своя задача");
    // файл есть, а не прочёлся — это не «разбора нет»
    fs::create_dir_all(base.0.join("answers/70116.md")).unwrap();
    assert!(answer(&base.0, Some(70116)).is_err());
}

#[test]
fn the_folder_of_a_base_gives_the_articles_their_table_and_ticket_files() {
    let base = Tmp::new();
    base.put("Knowledge Base/a.md", &keyed("alpha bravo, 1001", "# x\n## y\ncharlie"));
    let ask = ask("alpha bravo charlie");
    // 9,6 + 2,4 = 12,0 — и только с сервисом из таблицы: без него 8,4
    assert_eq!(names(&look(&base.0, &ask, &quiet())), ["a"]);
    assert_eq!(look(&base.0, &ask, &[]), [], "таблицы нет — и сервиса нет");
    // слово, что стоит в описании каждой заявки, — не редкое: 0,01 + 4,8 + 2,4
    for row in quiet() {
        base.put(&row.file, &ticket_text(row.id, "alpha"));
    }
    assert_eq!(look(&base.0, &ask, &quiet()), [], "описания — в файлах заявок");
}

#[test]
fn the_stamp_changes_with_the_answer_file() {
    let base = Tmp::new();
    assert_eq!(stamp(&base.0, Some(5)), None);
    base.put("answers/5.md", "раз");
    let first = stamp(&base.0, Some(5));
    assert!(first.is_some());
    assert_eq!(stamp(&base.0, Some(5)), first);
    base.put("answers/5.md", "раз, два");
    assert_ne!(stamp(&base.0, Some(5)), first);
    // «порт 9100» → «порт 9200»: длина та же, а время другое
    let second = stamp(&base.0, Some(5));
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    fs::OpenOptions::new().write(true).open(base.0.join("answers/5.md")).unwrap().set_modified(later).unwrap();
    assert_ne!(stamp(&base.0, Some(5)), second);
    assert_eq!(stamp(&base.0, Some(6)), None);
    assert_eq!(stamp(&base.0, None), None);
}
