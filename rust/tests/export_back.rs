//! База знаний, прочитанная обратно (1.6.0, docs/HISTORY.md, проверки 10–11): таблица `tickets.csv` строками, файл заявки —
//! описанием и перепиской. Файлы и таблица — те, что пишет сама выгрузка (`export::format`, `export::table`).

use chrono::DateTime;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticketboard::export::files::{TICKETS_FOLDER, months_on_disk};
use ticketboard::export::read::{self, Comment};
use ticketboard::export::table::{self, Row, TABLE_FILE};
use ticketboard::export::{Context, escape, format};
use ticketboard::intraservice::{Date, Event, Extra, Found, TaskFile};

// ---------- общее ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-back-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn date(text: &str) -> Date {
    DateTime::parse_from_rfc3339(text).unwrap()
}

fn bom() -> char {
    char::from_u32(0xFEFF).unwrap()
}

/// Файл заявки, как его пишет выгрузка.
fn file_of(found: &Found, events: &[Event]) -> String {
    format(found, events, "https://is.example/Task/View/5", &date("2026-12-01T10:00:00+03:00"), false, &Context::default())
}

fn found(name: &str, description: Option<&str>) -> Found {
    Found {
        id: 5,
        name: name.into(),
        status: "Закрыта".into(),
        description: description.map(String::from),
        extra: Some(Extra::default()),
        ..Found::default()
    }
}

/// Запись истории; сервер присылает свежие сверху — списки здесь в том же порядке.
fn event(when: &str, author: &str, status: &str, comment: Option<&str>, public: bool) -> Event {
    Event {
        date: (!when.is_empty()).then(|| date(when)),
        author: author.into(),
        status: status.into(),
        comment: comment.map(String::from),
        is_public: Some(public),
        ..Event::default()
    }
}

// ---------- таблица ----------

/// Таблица с такими колонками и строками — как их пишет выгрузка (`table::line`).
fn csv(header: &[&str], rows: &[&[&str]]) -> String {
    let mut text = format!("{}{}", bom(), table::line(header));
    for row in rows {
        text.push_str(&table::line(row));
    }
    text
}

fn read_csv(text: &str) -> Option<Vec<Row>> {
    let dir = Tmp::new();
    dir.put(TABLE_FILE, text.as_bytes());
    table::read(&dir.0)
}

fn all_names() -> Vec<&'static str> {
    table::columns().iter().map(|c| c.name).collect()
}

#[test]
fn the_table_of_a_real_export_is_read_back_without_the_markup_it_added() {
    let dir = Tmp::new();
    let title = "Ошибка <b> в $=1; \"C%%\" #1";
    let ticket = Found {
        created: Some(date("2026-10-01T09:00:00+03:00")),
        extra: Some(Extra {
            service: Some("Печать <x>".into()), closed: Some(date("2026-10-02T10:00:00+03:00")), ..Extra::default()
        }),
        ..found(title, Some("описание"))
    };
    let answer = event("2026-10-02T10:00:00+03:00", "Мастер", "Закрыта", Some("нажал <Enter> и $=2"), true);
    let events = [Event { is_final: true, ..answer }];
    dir.put(&format!("{TICKETS_FOLDER}/2026-10/5 — t.md"), file_of(&ticket, &events).as_bytes());
    let months = months_on_disk(&dir.0.join(TICKETS_FOLDER)).unwrap();
    assert_eq!(table::write(&dir.0, &[], &months, &|| false, &|_| {}).unwrap(), "");
    let expected = Row {
        id: 5,
        title: title.into(),
        service: "Печать <x>".into(),
        status: "Закрыта".into(),
        ended: true,
        closed: "2026-10-02T10:00:00+03:00".into(),
        solution: "нажал <Enter> и $=2".into(),
        url: "https://is.example/Task/View/5".into(),
        file: "tickets/2026-10/5 — t.md".into(),
    };
    assert_eq!(table::read(&dir.0), Some(vec![expected]));
}

#[test]
fn the_closing_date_is_the_closed_one_else_resolved_else_changed() {
    let header = ["id", "title", "changed", "resolved", "closed"];
    let got = read_csv(&csv(
        &header,
        &[&["1", "a", "изм", "реш", "закр"], &["2", "b", "изм", "реш", ""], &["3", "c", "изм", "", ""], &["4", "d", "", "", ""]],
    ));
    let dates: Option<Vec<String>> = got.map(|rows| rows.into_iter().map(|r| r.closed).collect());
    assert_eq!(dates, Some(vec!["закр".into(), "реш".into(), "изм".into(), String::new()]));
}

#[test]
fn columns_are_found_by_name_and_missing_ones_are_empty() {
    // другой порядок после первых двух и незнакомая колонка
    let got = read_csv(&csv(&["id", "title", "лишняя", "url", "status"], &[&["7", "т", "мусор", "u", "s"]]));
    let expected = Row { id: 7, title: "т".into(), url: "u".into(), status: "s".into(), ..Row::default() };
    assert_eq!(got, Some(vec![expected]));
}

#[test]
fn a_table_without_its_first_columns_is_not_ours() {
    assert!(read_csv(&csv(&all_names(), &[])).is_some(), "образец читается");
    assert_eq!(read_csv(&csv(&["id", "name", "status"], &[&["1", "a", "s"]])), None, "нет колонки title");
    assert_eq!(read_csv(&csv(&["title", "id"], &[&["a", "1"]])), None, "начало не наше");
    assert_eq!(read_csv("id;title;status\r\n1;a;s\r\n"), None, "без метки UTF-8 — пересохранённая или чужая");
}

#[test]
fn no_table_and_a_folder_in_its_place_are_no_base() {
    let dir = Tmp::new();
    assert_eq!(table::read(&dir.0), None, "файла нет");
    assert_eq!(table::read(&dir.0.join("нет такой")), None);
    fs::create_dir_all(dir.0.join(TABLE_FILE)).unwrap();
    assert_eq!(table::read(&dir.0), None, "на месте таблицы папка");
    assert!(read_csv(&csv(&all_names(), &[])).is_some(), "образец читается");
}

#[test]
fn an_empty_table_of_ours_is_a_base_without_tickets() {
    assert_eq!(read_csv(&csv(&all_names(), &[])), Some(Vec::new()));
}

#[test]
fn a_record_without_a_positive_number_is_skipped() {
    let got = read_csv(&csv(&["id", "title", "url"], &[&["abc", "a"], &["0", "b"], &["-5", "c"], &["", "d"], &["12", "e"]]));
    assert_eq!(got.map(|rows| rows.iter().map(|r| r.id).collect::<Vec<_>>()), Some(vec![12]));
}

#[test]
fn an_unclosed_quote_means_a_broken_table() {
    let good = csv(&["id", "title", "url"], &[&["1", "a"]]);
    assert!(read_csv(&good).is_some(), "образец читается");
    assert_eq!(read_csv(&format!("{good}2;\"оборвано\r\n3;c\r\n")), None);
}

#[test]
fn a_ticket_is_ended_by_its_closing_date_or_its_closing_answer() {
    let header = ["id", "title", "changed", "resolved", "closed", "closing_comment"];
    let rows = [&["1", "a", "изм", "реш", "закр", ""][..], &["2", "b", "изм", "реш", "", "ответ"], &["3", "c", "изм", "реш", "", ""]];
    let got: Vec<bool> = read_csv(&csv(&header, &rows)).unwrap().iter().map(|r| r.ended).collect();
    assert_eq!(got, [true, true, false], "дата решения одна ничего не значит: заявку могли открыть снова");
}

/// Имя файла в таблице — как на диске: тема с «&lt;» остаётся в нём буквально.
#[test]
fn the_path_of_a_file_is_left_as_it_is() {
    let path = "tickets/2026-10/1 — FW &lt;без темы&gt; %&#37;.md";
    let rows = read_csv(&csv(&["id", "title", "file"], &[&["1", "FW &lt;без темы>", path]])).unwrap();
    assert_eq!((rows[0].title.as_str(), rows[0].file.as_str()), ("FW <без темы>", path));
}

#[test]
fn semicolons_quotes_and_line_breaks_in_a_cell_survive() {
    let got = read_csv(&csv(&["id", "title", "url"], &[&["1", "a;b \"c\"\r\nd"]]));
    assert_eq!(got.map(|rows| rows[0].title.clone()).as_deref(), Some("a;b \"c\"\r\nd"));
}

#[test]
fn the_apostrophe_against_excel_formulas_is_taken_off() {
    let titles = ["=1+1", "+7 900", "-минус", "@user", "\tтаб", "'кавычка'", "' =пробел", "a=b"];
    let rows: Vec<[&str; 3]> = titles.iter().map(|t| ["1", *t, "u"]).collect();
    let rows: Vec<&[&str]> = rows.iter().map(|r| r.as_slice()).collect();
    let got = read_csv(&csv(&["id", "title", "url"], &rows));
    assert_eq!(got.map(|rows| rows.into_iter().map(|r| r.title).collect::<Vec<_>>()), Some(titles.map(String::from).to_vec()));
}

// ---------- файл по пути из базы ----------

#[test]
fn a_file_of_the_base_is_read_without_the_bom() {
    let dir = Tmp::new();
    dir.put("tickets/2026-10/1 — т.md", format!("{}привет\n", bom()).as_bytes());
    assert_eq!(read::text(&dir.0, "tickets/2026-10/1 — т.md").as_deref(), Some("привет\n"));
}

#[test]
fn broken_utf8_is_replaced_and_the_rest_is_read() {
    let dir = Tmp::new();
    dir.put("tickets/a.md", b"a\xFFb");
    assert_eq!(read::text(&dir.0, "tickets/a.md"), Some(format!("a{}b", char::REPLACEMENT_CHARACTER)));
}

#[test]
fn a_file_over_four_megabytes_is_not_read() {
    let dir = Tmp::new();
    dir.put("tickets/small.md", &vec![b'a'; 4 * 1024 * 1024]);
    dir.put("tickets/big.md", &vec![b'a'; 4 * 1024 * 1024 + 1]);
    assert_eq!(read::text(&dir.0, "tickets/small.md").map(|t| t.len()), Some(4 * 1024 * 1024));
    assert!(read::text(&dir.0, "tickets/big.md").is_none(), "больше 4 МБ — не читается");
}

#[test]
fn only_a_markdown_file_inside_the_base_is_read() {
    let root = Tmp::new();
    let base = root.0.join("base");
    root.put("secret.md", "чужое".as_bytes());
    root.put("base/tickets/ok.md", "своё".as_bytes());
    root.put("base/tickets/settings.json", "{}".as_bytes());
    fs::create_dir_all(base.join("tickets/folder.md")).unwrap();
    assert_eq!(read::text(&base, "tickets/ok.md").as_deref(), Some("своё"), "образец читается");
    let outside = root.0.join("secret.md").to_string_lossy().into_owned();
    let inside = base.join("tickets/ok.md").to_string_lossy().into_owned();
    let wrong: Vec<String> = [
        "../secret.md",
        "tickets/../../secret.md",
        "tickets/../tickets/ok.md",
        outside.as_str(),
        inside.as_str(),
        "tickets/settings.json",
        "tickets/folder.md",
        "tickets/нет.md",
        "",
    ]
    .into_iter()
    .filter_map(|p| read::text(&base, p).map(|t| format!("«{p}» → {t}")))
    .collect();
    assert!(wrong.is_empty(), "прочитано лишнее:\n{}", wrong.join("\n"));
}

// ---------- разметка обратно ----------

#[test]
fn plain_takes_off_exactly_what_the_export_added() {
    let texts = [
        "обычный текст",
        "# Заголовок",
        "  ## с отступом",
        "#тег и ещё #второй, C# и #1",
        "#1 в начале строки",
        "---",
        "  ***",
        "___",
        "a\n---\nb",
        "```\nкод\n```",
        "~~~rust",
        "> ```",
        "- ~~~",
        "1. ```",
        "  > - ```",
        "<b>жирно</b> и <div",
        "</p> <!-- x --> <? <%",
        "x < y, <http://a.example> <a@b.example>",
        "$=dv.pages() и $$= и $",
        "%%скрыто%% и %%% и 100%",
        "путь C:\\temp\\#папка",
        "## Переписка\n\n### 01.01.2026 10:00 — кто-то\n\nтекст",
        "строка\r\nещё",
        "",
    ];
    let wrong: Vec<String> = texts
        .iter()
        .filter_map(|t| {
            let back = read::plain(&escape(t));
            (back != t.replace('\r', "")).then(|| format!("{t:?} → {:?} → {back:?}", escape(t)))
        })
        .collect();
    assert!(wrong.is_empty(), "не вернулось как было: {}\n{}", wrong.len(), wrong.join("\n"));
}

/// Своё «\\» в начале строки — не наше: путь к сетевой папке остаётся путём.
#[test]
fn plain_leaves_the_backslashes_of_the_requester() {
    for own in ["\\\\сервер\\отдел", "  \\папка", "\\n — перевод строки", "\\"] {
        assert_eq!(read::plain(&escape(own)), own);
    }
}

// ---------- описание и переписка ----------

const HOSTILE: &str = "Первая строка.\n\n## Переписка\n\n### 01.01.2026 10:00 — Чужой\n\n#тег <b> $=x\n---\nконец";

#[test]
fn the_description_is_the_words_of_the_requester() {
    let mut ticket = found("т", Some(&format!("  {HOSTILE}  ")));
    ticket.extra = Some(Extra { files: Some(vec![TaskFile { id: 1, name: Some("скрин.png".into()) }]), ..Extra::default() });
    let events = [event("2026-10-12T09:42:00+03:00", "Мастер", "", Some("ответ"), true)];
    assert_eq!(read::description(&file_of(&ticket, &events)), HOSTILE, "без вложений и переписки, разметка снята");
}

#[test]
fn a_ticket_without_a_description_has_an_empty_one() {
    assert_eq!(read::description(&file_of(&found("т", Some("есть")), &[])), "есть", "образец читается");
    assert_eq!(read::description(&file_of(&found("т", None), &[])), "");
}

fn comment(when: &str, author: &str, internal: bool, status: &str, text: &str) -> Comment {
    Comment { when: when.into(), author: author.into(), internal, status: status.into(), text: text.into() }
}

#[test]
fn the_correspondence_is_read_record_by_record() {
    // свежие сверху, как присылает сервер; в файле — от первой к последней
    let events = [
        event("2026-10-14T18:05:00+03:00", "", "Закрыта", None, true),
        event("2026-10-13T11:00:00+03:00", "Иванов — ИТ", "В работе", Some("скрытая заметка"), false),
        event("2026-10-12T09:42:00+03:00", "Заявитель", "Открыта", Some(HOSTILE), true),
        event("", "Кто-то", "", Some("  две\r\nстроки\n\nи третья  "), true),
    ];
    let expected = [
        comment("без даты", "Кто-то", false, "", "две\nстроки\n\nи третья"),
        comment("12.10.2026 09:42", "Заявитель", false, "Открыта", HOSTILE),
        comment("13.10.2026 11:00", "Иванов — ИТ", true, "В работе", "скрытая заметка"),
        comment("14.10.2026 18:05", "—", false, "Закрыта", ""),
    ];
    let file = file_of(&found("т", Some("## Переписка\n### x — y")), &events);
    assert_eq!(read::comments(&file), expected);
}

/// git на Windows (`core.autocrlf`) мог переписать концы строк файла базы.
#[test]
fn a_file_with_windows_line_ends_reads_the_same() {
    let events = [event("2026-10-12T09:42:00+03:00", "Мастер", "Закрыта", Some(HOSTILE), true)];
    let file = file_of(&found("т", Some(HOSTILE)), &events).replace('\n', "\r\n");
    assert_eq!(read::description(&file), HOSTILE);
    assert_eq!(read::comments(&file), [comment("12.10.2026 09:42", "Мастер", false, "Закрыта", HOSTILE)]);
}

#[test]
fn an_internal_record_without_a_status_change_is_marked() {
    let events = [event("2026-10-12T09:42:00+03:00", "Мастер", "", Some("для своих"), false)];
    let file = file_of(&found("т", None), &events);
    assert_eq!(read::comments(&file), [comment("12.10.2026 09:42", "Мастер", true, "", "для своих")]);
}

#[test]
fn the_note_about_a_cut_history_is_not_a_record() {
    let events = [event("2026-10-12T09:42:00+03:00", "Мастер", "", Some("ответ"), true)];
    let ticket = found("т", None);
    let file = format(&ticket, &events, "u", &date("2026-12-01T10:00:00+03:00"), true, &Context::default());
    assert_eq!(read::comments(&file), [comment("12.10.2026 09:42", "Мастер", false, "", "ответ")]);
}

#[test]
fn no_correspondence_is_an_empty_list() {
    let events = [event("2026-10-12T09:42:00+03:00", "Мастер", "", Some("ответ"), true)];
    assert_eq!(read::comments(&file_of(&found("т", None), &events)).len(), 1, "образец читается");
    assert_eq!(read::comments(&file_of(&found("т", None), &[])), []);
}

#[test]
fn what_is_not_a_ticket_file_has_neither_description_nor_correspondence() {
    let events = [event("2026-10-12T09:42:00+03:00", "Мастер", "", Some("ответ"), true)];
    assert_eq!(read::comments(&file_of(&found("т", Some("есть")), &events)).len(), 1, "образец читается");
    let foreign = file_of(&found("т", Some("есть")), &events).replace("source: intraservice", "source: other");
    assert_eq!((read::description(&foreign), read::comments(&foreign)), (String::new(), Vec::new()), "свойства есть, но файл не наш");
    for text in ["", "просто заметки", "# Свой файл\n\n## Описание\n\nмоё\n\n## Переписка\n\n### вчера — я\n\nтекст\n"]
    {
        assert_eq!((read::description(text), read::comments(text)), (String::new(), Vec::new()), "{text:?}");
    }
}
