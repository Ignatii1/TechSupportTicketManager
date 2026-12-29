//! Файлы заметок (1.15.0, карточка С1; docs/HISTORY.md, проверки 1–6): поле `Files` в `tickets.json`, под каким именем файл ложится к
//! вложениям заявки (`notes::store`), как он назван в «Моих заметках», что его не трогают выгрузка, уборка вложений и остановленный заход,
//! когда он уходит (`notes::drop_files`), как в `texts/…` попадают слова своих картинок и писем — и что о письмах говорит окно «База
//! знаний». Главное: своё не пропадает, чужое не удаляется, а чему меняться незачем, то не переписывается. Сам раздел заметок — в
//! `notes.rs`, очередь снимков — в `texts_queue.rs`, разбор письма — в `mail.rs`. У C# этого нет: ожидания — из карточки и правил вложений.

mod common;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use common::{Reply, serve_paths};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant, SystemTime};
use ticketboard::autoexport::{AutoExport, OpenWork, Report};
use ticketboard::board::{self, Board, Priority, Status, Ticket, new_guid, parse_tickets, tickets_json};
use ticketboard::centre::{self, Journal, Look, Tone};
use ticketboard::export::files::{MAX_PATH_LENGTH, Volume, disk_name, u16len};
use ticketboard::export::notes::{NoteFile, drop_files, of_board, put, read, store, sync};
use ticketboard::export::run::{ExportResult, Options, Turn, export_found, export_rows};
use ticketboard::export::texts::{Owner, Shot, file_of, format, parse, words_of};
use ticketboard::export::texts_queue::{Budget, Outcome, run};
use ticketboard::export::{AttachmentScope, Context, escape, mask, read as back};
use ticketboard::git::GitState;
use ticketboard::intraservice::query::TaskQuery;
use ticketboard::intraservice::{Client, Date, Event, Found};
use ticketboard::knowledge::{OpenCard, in_text};
use ticketboard::mail;
use ticketboard::ocr::{Failure, Reader};
use ticketboard::rules::ClosedNames;
use ticketboard::settings::Settings;

// ---------- папки ----------

const DEC: &str = "2026-12";
const NOV: &str = "2026-11";
const NO_DATE: &str = "без даты";
const HOUR: Duration = Duration::from_secs(3600);

/// Файл: байты и время записи.
type Lying = (Vec<u8>, SystemTime);

/// Временная папка: база знаний или то, что лежит вне её.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-nf-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Dir(path)
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    /// Положить файл, записанный «давно»: перепишут, даже теми же байтами, — видно по времени.
    fn lay(&self, rel: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        age(&path);
        path
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.at(rel)).unwrap_or_else(|e| format!("({rel}: {e})"))
    }

    fn files(&self) -> BTreeMap<String, Lying> {
        let mut out = BTreeMap::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() {
                    out.insert(rel(&self.0, &path), (fs::read(&path).unwrap(), entry.metadata().unwrap().modified().unwrap()));
                }
            }
        }
        out
    }

    fn names(&self) -> BTreeSet<String> {
        self.files().into_keys().collect()
    }

    /// Состарить всё, что лежит.
    fn make_old(&self) {
        self.names().iter().for_each(|name| age(&self.at(name)));
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn age(path: &Path) {
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
}

/// Какие файлы стали другими, появились или пропали.
fn changed(before: &BTreeMap<String, Lying>, after: &BTreeMap<String, Lying>) -> Vec<String> {
    let all: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    all.into_iter().filter(|name| before.get(*name) != after.get(*name)).cloned().collect()
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    let first = &wrong[..wrong.len().min(12)];
    assert!(wrong.is_empty(), "неверно {}:\n  {}", wrong.len(), first.join("\n  "));
}

/// Два текста одинаковы; нет — первая строка, что отличается.
#[track_caller]
fn same(got: &str, want: &str, what: &str) {
    if got != want {
        let (mut g, mut w) = (got.split('\n'), want.split('\n'));
        let differs = (1..).map(|n| (n, g.next(), w.next())).find(|(_, g, w)| g != w).unwrap();
        panic!("{what}: строка {} — {:?} вместо {:?}; весь текст:\n{got}", differs.0, differs.1, differs.2);
    }
}

/// Знак по номеру: невидимое в тексте проверки не стоит писать самим знаком.
fn sign(code: u32) -> char {
    char::from_u32(code).unwrap()
}

fn at(text: &str) -> NaiveDateTime {
    NaiveDateTime::parse_from_str(text, "%d.%m.%Y %H:%M:%S").unwrap()
}

/// Когда приложен файл — и как это время стоит в имени.
fn now() -> NaiveDateTime {
    at("29.12.2026 14:05:12")
}

const STAMP: &str = "заметка 2026-12-29 14-05-12";
const PICTURE: &str = "заметка 2026-12-29 14-05-12.png";

fn picture(bytes: &str) -> NoteFile {
    NoteFile::Picture(bytes.as_bytes().to_vec())
}

fn place(month: &str, ticket: i32, name: &str) -> String {
    format!("files/{month}/{ticket}/{name}")
}

// ---------- 1. tickets.json ----------

const NOTES: &str = r#""Notes": [
      {
        "Id": "9b2f6c1e-0000-4000-8000-000000000001",
        "CreatedAt": "2026-12-29T14:05:12+03:00",
        "Text": "позвонить",
        "Files": [
          "заметка 2026-12-29 14-05-12.png",
          "заметка 2026-12-29 14-05-12 — письмо.msg"
        ],
        "Pinned": true
      },
      {
        "Id": "9b2f6c1e-0000-4000-8000-000000000002",
        "CreatedAt": "2026-12-28T10:00:00+03:00",
        "Text": "без файлов",
        "Pinned": false
      }
    ],"#;

fn with_notes(notes: &str) -> String {
    format!("[{{\"Id\": \"9b2f6c1e-0000-4000-8000-0000000000ab\", {} \"Title\": \"x\"}}]", notes)
}

/// Имена файлов заметок единственной карточки.
fn names_in(json: &str) -> Vec<Vec<String>> {
    let tickets = parse_tickets(json).unwrap_or_else(|e| panic!("доска не прочитана: {e}\n{json}"));
    tickets[0].notes.iter().map(|n| n.files.clone()).collect()
}

/// Имена `names` заметки — туда и обратно через `tickets.json`.
fn through_json(names: &[String]) -> Vec<String> {
    names_in(&with_notes(&format!("\"Notes\": [{{\"Text\": \"x\", \"Files\": {}}}],", json!(names)))).remove(0)
}

#[test]
fn a_note_keeps_its_files_in_tickets_json_right_after_its_text() {
    let tickets = parse_tickets(&with_notes(NOTES)).unwrap();
    let files: Vec<&[String]> = tickets[0].notes.iter().map(|n| n.files.as_slice()).collect();
    assert_eq!(files, [&[PICTURE.to_string(), format!("{STAMP} — письмо.msg")][..], &[]], "имена — у своей заметки");
    let other: Vec<Vec<&String>> = tickets[0].notes.iter().map(|n| n.other.keys().collect()).collect();
    assert_eq!(other, [["Pinned"], ["Pinned"]], "чужое поле — среди чужих, `Files` — уже своё");
    let text = tickets_json(&Board::new(tickets)).unwrap();
    assert!(text.contains(NOTES), "записано слово в слово: `Files` — сразу за `Text` и только где файлы есть; вышло:\n{text}");
}

#[test]
fn a_note_without_files_has_no_such_field() {
    let mut notes = Vec::new();
    for files in ["", ", \"Files\": null", ", \"Files\": []"] {
        let json = with_notes(&format!("\"Notes\": [{{\"Text\": \"x\"{files}}}],"));
        let mut tickets = parse_tickets(&json).unwrap_or_else(|e| panic!("«{files}»: доска не прочитана: {e}"));
        let text = tickets_json(&Board::new(tickets.clone())).unwrap();
        let empty = tickets[0].notes.remove(0).files.is_empty();
        notes.push((files, empty, text.contains("\"Files\"")));
    }
    assert_eq!(notes, [("", true, false), (", \"Files\": null", true, false), (", \"Files\": []", true, false)], "(в файле, пусто, поле)");
}

/// Доска может прийти и через git: имя с путём увело бы чтение и удаление из папки заявки.
#[test]
fn a_name_that_is_not_one_plain_name_is_ignored() {
    let good = [
        PICTURE.to_string(),
        format!("{STAMP} (2).png"),
        format!("{STAMP} — Отчёт..pdf"),
        format!("{STAMP} — ...и ещё.txt"),
        "a..b.png".into(),
    ];
    assert_eq!(through_json(&good), good, "точки внутри имени — не путь");
    let bad = [
        "..",
        ".",
        "",
        "../x.png",
        "..\\x.png",
        "../../../settings.json",
        "a/b.png",
        "a\\b.png",
        "a/..",
        "/etc/passwd",
        "\\x.png",
        "\\\\server\\share\\x.png",
        "C:\\x.png",
        "C:x.png",
        "x.png:поток",
        "/",
        "\\",
        ":",
    ];
    let wrong = bad.iter().filter_map(|name| {
        let got = through_json(&[good[0].clone(), name.to_string(), good[1].clone()]);
        (got != good[..2]).then(|| format!("{name:?}: прочитаны {got:?}"))
    });
    none_of(wrong.collect());
}

// ---------- 2. имя файла в базе ----------

/// Что лежит в папке заявки 901: имя → содержимое.
fn folder(base: &Dir, month: &str) -> BTreeMap<String, String> {
    let start = place(month, 901, "");
    let own =
        |(name, (bytes, _)): (String, Lying)| Some((name.strip_prefix(&start)?.to_string(), String::from_utf8_lossy(&bytes).into_owned()));
    base.files().into_iter().filter_map(own).collect()
}

fn keep(base: &Dir, month: &str, source: &NoteFile) -> String {
    store(&base.0, 901, month, now(), source).unwrap_or_else(|why| format!("(не положен: {why})"))
}

/// Имя, под каким чужой файл `name` лёг бы вложением №7, — без номера: чистит и укорачивает его то же правило.
fn cleaned(name: &str, max: usize) -> String {
    disk_name(7, Some(name), max)[1..].to_string()
}

#[test]
fn a_picture_from_the_clipboard_lies_beside_the_attachments_under_the_time_of_the_note() {
    for month in [DEC, NO_DATE] {
        let base = Dir::new();
        base.lay(&place(month, 901, "98765 — снимок.png"), "сервера");
        assert_eq!(keep(&base, month, &picture("точки")), PICTURE, "{month}");
        let want = [("98765 — снимок.png", "сервера"), (PICTURE, "точки")].map(|(n, t)| (n.to_string(), t.to_string()));
        assert_eq!(folder(&base, month), want.into(), "{month}");
        assert_eq!(base.names().len(), 2, "{month}: больше в базе ничего, и временных нет: {:?}", base.names());
    }
}

#[test]
fn a_file_is_copied_under_the_time_and_its_own_name() {
    let (base, desk) = (Dir::new(), Dir::new());
    let source = desk.lay("Акт сверки (июнь) №5.pdf", "страницы");
    let before = desk.files();
    let name = keep(&base, DEC, &NoteFile::File(source));
    assert_eq!(name, "заметка 2026-12-29 14-05-12 — Акт сверки (июнь) №5.pdf");
    assert_eq!(folder(&base, DEC), [(name, "страницы".to_string())].into());
    assert_eq!(changed(&before, &desk.files()), Vec::<String>::new(), "сам файл остался на месте");
}

/// Имена чужих файлов и то, под чем они ложатся; None — смотри правило вложений. Со знаками, каких в Windows в именах не бывает, — только на
/// Linux: туда такой файл положить можно.
fn foreign() -> Vec<(String, Option<&'static str>)> {
    let mut all: Vec<(String, Option<&'static str>)> = [
        ("договор", Some(" — договор")),
        ("счёт [1].pdf", Some(" — счёт 1 .pdf")),
        ("a]] b.png", Some(" — a b.png")),
        ("#срочно ^1.docx", Some(" — срочно 1.docx")),
        ("100%% готово.txt", Some(" — 100% готово.txt")),
        ("`код`.txt", Some(" — код .txt")),
        ("Отчёт..pdf", Some(" — Отчёт..pdf")),
        // Obsidian открыл бы как своё, Проводник прочёл бы, показав папку, git спрятал бы
        ("заметка.md", Some(" — заметка.md_")),
        ("ЗАМЕТКА.MD", Some(" — ЗАМЕТКА.MD_")),
        ("a.markdown", Some(" — a.markdown_")),
        ("доска.canvas", Some(" — доска.canvas_")),
        ("a.base", Some(" — a.base_")),
        ("a.tmp", Some(" — a.tmp_")),
        ("ярлык.lnk", Some(" — ярлык.lnk_")),
        ("сайт.URL", Some(" — сайт.URL_")),
        ("a.library-ms", Some(" — a.library-ms_")),
        ("a.theme", Some(" — a.theme_")),
        // от имени ничего не осталось
        ("###", Some("")),
        (".gitignore", None),
        ("12345 — отчёт.pdf", Some(" — 12345 — отчёт.pdf")),
        ("&lt;b&gt; $= 1.txt", None),
        ("пароль=Qwerty12345 конец.txt", None),
    ]
    .map(|(name, want)| (name.to_string(), want))
    .to_vec();
    // выдал бы программу за документ
    all.push((format!("счёт{}fdp.exe", sign(0x202E)), Some(" — счётfdp.exe")));
    if cfg!(unix) {
        all.extend(
            [
                ("CON.png", Some(" — CON.png")),
                ("отчёт...", Some(" — отчёт")),
                ("a|b.png", Some(" — a b.png")),
                ("a: b? <c> \"d\" *.pdf", Some(" — a b c d .pdf")),
                ("..\\..\\x.png", None),
                ("раз\nдва.png", Some(" — раз два.png")),
                (" . ", Some("")),
            ]
            .map(|(name, want)| (name.to_string(), want)),
        );
    }
    all
}

/// Положить каждый файл `foreign` к своей заявке: (имя у человека, имя в базе, что в нём).
fn stored_foreign(base: &Dir) -> Vec<(String, String, String)> {
    let desk = Dir::new();
    let mut out = Vec::new();
    for (n, (name, _)) in foreign().into_iter().enumerate() {
        let source = desk.lay(&format!("{n}/{name}"), format!("слова {n}"));
        // своя секунда у каждого: одинаковых имён здесь нет
        let when = now() - chrono::Duration::hours(n as i64 + 1);
        let stored = store(&base.0, 901, DEC, when, &NoteFile::File(source)).unwrap_or_else(|why| format!("(не положен: {why})"));
        out.push((name, stored, format!("слова {n}")));
    }
    out
}

#[test]
fn a_foreign_name_is_cleaned_by_the_rule_of_the_attachments() {
    let (base, desk) = (Dir::new(), Dir::new());
    let mut wrong = Vec::new();
    for (n, (name, want)) in foreign().into_iter().enumerate() {
        let rule = cleaned(&name, 120);
        if want.is_some_and(|want| want != rule) {
            wrong.push(format!("{name:?}: проверка сама — правило вложений даёт {rule:?}"));
        }
        let source = desk.lay(&format!("{n}/{name}"), "x");
        let got = store(&base.0, 800 + n as i32, DEC, now(), &NoteFile::File(source));
        if got != Ok(format!("{STAMP}{rule}")) {
            wrong.push(format!("{name:?}: {got:?} вместо «{STAMP}{rule}»"));
        }
    }
    none_of(wrong);
    assert!(!cleaned("пароль=Qwerty12345 конец.txt", 120).contains("Qwerty"), "проверка сама: пароль в имени скрыт");
}

/// Чем имя опасно — для Windows, ссылок Obsidian или самой выгрузки.
fn unsafe_name(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let ends = [".md", ".markdown", ".canvas", ".base", ".tmp", ".lnk", ".url", ".theme", ".library-ms"];
    match () {
        () if !name.starts_with("заметка ") => Some("не «заметка …»: с номером впереди уборка сочла бы её вложением".into()),
        () if name.chars().any(|c| "\\/:*?\"<>|#^[]`".contains(c) || c.is_control()) => Some("запрещённый знак".into()),
        () if name.contains("%%") => Some("«%%» — комментарий Obsidian".into()),
        () if name.contains(sign(0x202E)) => Some("невидимый знак".into()),
        () if name.ends_with(['.', ' ']) || name.contains("  ") => Some("точка или пробел на конце, пробелы подряд".into()),
        () if ends.iter().any(|end| lower.ends_with(end)) => Some("опасное окончание".into()),
        () if through_json(&[name.to_string()]) != [name] => Some("из `tickets.json` не прочтётся".into()),
        () => None,
    }
}

#[test]
fn whatever_the_file_is_called_its_name_in_the_base_is_safe_and_is_read_back() {
    let base = Dir::new();
    let mut wrong = Vec::new();
    for (name, stored, words) in stored_foreign(&base) {
        wrong.extend(unsafe_name(&stored).map(|why| format!("{name:?} → {stored:?}: {why}")));
        if base.text(&place(DEC, 901, &stored)) != words {
            wrong.push(format!("{name:?} → {stored:?}: в базе не тот файл"));
        }
    }
    none_of(wrong);
    assert_eq!(folder(&base, DEC).len(), foreign().len(), "лишнего нет: {:?}", base.names());
}

#[test]
fn a_long_name_is_cut_to_the_path_limit_and_keeps_its_extension() {
    let (root, desk) = (Dir::new(), Dir::new());
    let base = Dir(root.at(&"b".repeat(50)));
    fs::create_dir_all(&base.0).unwrap();
    let long = "a".repeat(180);
    let mut stored = Vec::new();
    for (n, text) in ["первый", "второй", "третий"].into_iter().enumerate() {
        let source = desk.lay(&format!("{n}/{long}.pdf"), text);
        stored.push((keep(&base, DEC, &NoteFile::File(source)), text.to_string()));
    }
    let mut wrong = Vec::new();
    for (name, _) in &stored {
        let path = u16len(&base.at(&place(DEC, 901, name)).to_string_lossy());
        // короче предела — на место для « (2)» и папку крупных вложений, но не вдвое
        if !(MAX_PATH_LENGTH - 20..=MAX_PATH_LENGTH).contains(&path) {
            wrong.push(format!("{name:?}: путь — {path} знаков, предел — {MAX_PATH_LENGTH}"));
        }
        if !name.starts_with(&format!("{STAMP} — aaaaa")) || !name.ends_with(".pdf") {
            wrong.push(format!("{name:?}: не начало имени с его окончанием"));
        }
    }
    none_of(wrong);
    assert_eq!(folder(&base, DEC), stored.into_iter().collect(), "три файла одного имени — три, и у каждого своё");
}

#[test]
fn a_taken_name_gets_a_number_before_its_extension() {
    let (base, desk) = (Dir::new(), Dir::new());
    // лежит то, о чём программа не знает: рука, git
    base.lay(&place(DEC, 901, PICTURE), "чужая");
    let mut got: Vec<String> = ["раз", "два"].map(|bytes| keep(&base, DEC, &picture(bytes))).into();
    let mut want = vec![format!("{STAMP} (2).png"), format!("{STAMP} (3).png")];
    for (n, name) in ["a.pdf", "a.pdf", "договор", "договор"].into_iter().enumerate() {
        got.push(keep(&base, DEC, &NoteFile::File(desk.lay(&format!("{n}/{name}"), format!("файл {n}")))));
    }
    want.extend([" — a.pdf", " — a (2).pdf", " — договор", " — договор (2)"].map(|end| format!("{STAMP}{end}")));
    assert_eq!(got, want);
    let texts = ["раз", "два", "файл 0", "файл 1", "файл 2", "файл 3"].map(String::from);
    let mut all: BTreeMap<String, String> = want.into_iter().zip(texts).collect();
    all.insert(PICTURE.into(), "чужая".into());
    assert_eq!(folder(&base, DEC), all, "ни один не записан поверх другого");
}

#[test]
fn a_taken_dangerous_name_stays_safe() {
    let (base, desk) = (Dir::new(), Dir::new());
    let mut names = BTreeSet::new();
    for n in 0..3 {
        names.insert(keep(&base, DEC, &NoteFile::File(desk.lay(&format!("{n}/a.md"), format!("файл {n}")))));
    }
    let wrong = names.iter().filter_map(|name| unsafe_name(name).map(|why| format!("{name:?}: {why}")));
    none_of(wrong.collect());
    assert_eq!(names, folder(&base, DEC).into_keys().collect(), "имена — те, что лежат");
    assert_eq!(names.len(), 3, "и все три разные");
}

/// Большие файлы кладёт поток, а их бросают на окно и пачкой: одно имя в одну секунду — не повод потерять один из них.
#[test]
fn files_stored_at_once_under_one_name_do_not_replace_each_other() {
    for round in 0..20 {
        let base = Dir::new();
        let start = Barrier::new(6);
        let stored: BTreeMap<String, String> = std::thread::scope(|s| {
            let one = |n: usize| {
                let (base, start) = (&base, &start);
                s.spawn(move || {
                    start.wait();
                    (keep(base, DEC, &picture(&format!("картинка {n}"))), format!("картинка {n}"))
                })
            };
            let all: Vec<_> = (0..6).map(one).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(stored.len(), 6, "круг {round}: имена разные: {stored:?}");
        assert_eq!(folder(&base, DEC), stored, "круг {round}: под каждым именем — свой файл");
    }
}

#[test]
fn a_file_that_cannot_be_stored_is_said_in_words_and_leaves_nothing_behind() {
    let desk = Dir::new();
    let good = NoteFile::File(desk.lay("a.pdf", "страницы"));
    fs::create_dir_all(desk.at("папка")).unwrap();
    let blocked = |base: &Dir| {
        base.lay("files", "файл на месте папки");
    };
    let gone = |base: &Dir| fs::remove_dir_all(&base.0).unwrap();
    type Before<'a> = &'a dyn Fn(&Dir);
    let rows: [(&str, NoteFile, Before); 5] = [
        ("файла нет", NoteFile::File(desk.at("нет такого.pdf")), &|_| {}),
        ("это папка", NoteFile::File(desk.at("папка")), &|_| {}),
        ("в базу не пишется: файл", good.clone(), &blocked),
        ("в базу не пишется: картинка", picture("точки"), &blocked),
        ("базы нет", picture("точки"), &gone),
    ];
    let mut wrong = Vec::new();
    for (what, source, before) in rows {
        let base = Dir::new();
        before(&base);
        let was = base.files();
        match store(&base.0, 901, DEC, now(), &source) {
            Err(why) if !why.trim().is_empty() => {}
            got => wrong.push(format!("{what}: {got:?} вместо причины")),
        }
        if base.files() != was {
            wrong.push(format!("{what}: в базе осталось {:?}", base.names()));
        }
        if what == "базы нет" && base.0.exists() {
            wrong.push(format!("{what}: папка базы заведена ради файла"));
        }
    }
    none_of(wrong);
    assert_eq!(desk.text("a.pdf"), "страницы", "сам файл цел");
}

/// Файл читался, да не весь (отвалился сетевой диск, вынули флешку): половины в базе нет. `/proc/self/mem` открывается, а не читается.
#[cfg(target_os = "linux")]
#[test]
fn a_file_that_breaks_off_while_copied_leaves_no_half() {
    let base = Dir::new();
    let got = store(&base.0, 901, DEC, now(), &NoteFile::File("/proc/self/mem".into()));
    assert!(got.is_err(), "не прочитан — не положен: {got:?}");
    assert_eq!(base.names(), BTreeSet::new(), "ни половины, ни временного");
}

// ---------- 3. «Мои заметки» ----------

const HEAD: &str = "## Мои заметки\n\n_Заметки с карточки TicketBoard: пишутся там, правки здесь пропадут. В Интрасервис не уходят._\n\n";

/// Раздел: (минута, что под ней).
fn section(notes: &[(&str, &str)]) -> String {
    notes.iter().fold(HEAD.to_string(), |all, (when, body)| all + &format!("### {when}\n\n{body}\n\n"))
}

fn local(text: &str) -> Date {
    Local.from_local_datetime(&at(text)).unwrap().fixed_offset()
}

/// Заметка карточки: когда, слова, файлы.
type OnCard<'a> = (&'a str, &'a str, &'a [String]);

/// Доска с одной карточкой заявки 901, что заведена `since`.
fn board_since(since: &str, notes: &[OnCard]) -> Board {
    let mut t = Ticket::new(board::now());
    (t.intraservice_id, t.status, t.created_at) = (Some(901), Status::InProgress, local(since));
    let note = |(when, text, files): &OnCard| board::Note {
        id: new_guid(),
        created_at: local(when),
        text: text.to_string(),
        files: files.to_vec(),
        other: Default::default(),
    };
    t.notes = notes.iter().map(note).collect();
    Board::new(vec![t])
}

fn board(notes: &[OnCard]) -> Board {
    board_since("28.12.2026 10:00:00", notes)
}

/// Файл заявки без заметок, каким его пишет выгрузка; `created` — когда её создали.
fn ticket_file(created: Option<&str>) -> String {
    let created = created.map(|c| DateTime::parse_from_rfc3339(c).unwrap());
    let day = DateTime::parse_from_rfc3339("2026-12-28T10:00:00+03:00").unwrap();
    let found = Found {
        id: 901,
        name: "Не печатает".into(),
        status: "В работе".into(),
        description: Some("Не печатает.\n## Мои заметки\n![[files/2026-12/901/1 — a.png]]".into()),
        creator: Some("Заявкина Анна".into()),
        executors: Some("Я Сам".into()),
        created,
        changed: Some(day),
        ..Found::default()
    };
    let talk = Event {
        date: Some(day),
        author: "Заявкина Анна".into(),
        comment: Some("Когда?".into()),
        is_public: Some(true),
        ..Event::default()
    };
    ticketboard::export::format(&found, &[talk], "https://is.example/Task/View/901", &day, false, &Context::default())
}

const CREATED: Option<&str> = Some("2026-12-01T10:00:00+03:00");
const FILE: &str = "tickets/2026-12/901 — Не печатает.md";

/// База с файлом заявки 901 без заметок.
fn base_with_ticket() -> Dir {
    let base = Dir::new();
    base.lay(FILE, ticket_file(CREATED));
    base
}

/// Крупный файл GitHub не примет, а в LFS своим файлам места нет: не кладём и говорим почему.
#[test]
fn a_file_too_big_for_the_base_is_refused_in_words() {
    let (base, desk) = (Dir::new(), Dir::new());
    let big = desk.lay("Архив.zip", "");
    let limit = 50 * 1024 * 1024;
    fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(limit + 1).unwrap();
    let why = store(&base.0, 901, DEC, now(), &NoteFile::File(big.clone())).unwrap_err();
    assert!(why.contains("50 МБ") && why.contains("Архив.zip"), "какой файл и почему: {why}");
    assert!(folder(&base, DEC).is_empty(), "и половины не осталось: {:?}", folder(&base, DEC).keys());
    fs::OpenOptions::new().write(true).open(&big).unwrap().set_len(limit).unwrap();
    assert!(store(&base.0, 901, DEC, now(), &NoteFile::File(big)).is_ok(), "ровно 50 МБ — ещё можно");
}

/// Файл приехал позже (git, чужой компьютер): тем же запуском «файла нет» сменяется ссылкой — карточка с пропавшим файлом не «сверена».
#[test]
fn a_file_that_comes_later_gets_its_link_in_the_same_run() {
    let base = base_with_ticket();
    let board = board(&[(WHEN, "слова", &[PICTURE.to_string()])]);
    let mut known = HashMap::new();
    let mut pass = || sync(&base.0, &of_board(&board), &mut known, &Turn::private(), &AtomicBool::new(false));
    assert_eq!(pass(), (1, None));
    assert!(base.text(FILE).contains(&format!("{PICTURE} — файла нет")), "проверка сама: файла ещё нет");
    base.lay(&place(DEC, 901, PICTURE), "x");
    assert_eq!(pass(), (1, None), "следующий заход того же запуска");
    assert!(base.text(FILE).contains(&format!("![[files/2026-12/901/{PICTURE}]]")), "{}", base.text(FILE));
    assert_eq!(pass(), (0, None), "и больше писать нечего");
}

/// `OPEN.md`: заметка из одних файлов — их именами, а не разметкой ссылки; со словами — слова.
#[test]
fn the_list_of_open_tickets_names_the_files_of_a_note_without_words() {
    let base = base_with_ticket();
    let msg = format!("{STAMP} — письмо.msg");
    let files = [PICTURE.to_string(), msg.clone()];
    files.iter().for_each(|name| drop(base.lay(&place(DEC, 901, name), "x")));
    let last = |text: &str| {
        note_pass(&base, &board(&[(WHEN, text, &files)]));
        in_text(&base.text(FILE), "", &ClosedNames::default()).note.map(|note| note.words)
    };
    assert_eq!(last(""), Some(format!("{PICTURE}, {msg}")));
    assert_eq!(last("прислали скрин"), Some("прислали скрин".into()));
}

/// Файл с таким разделом — собран проверкой, а не `put`.
fn noted(file: &str, notes: &[(&str, &str)]) -> String {
    let (head, tail) = file.split_at(file.find("\n## Переписка").expect("в образце есть переписка") + 1);
    format!("{head}{}{tail}", if notes.is_empty() { String::new() } else { section(notes) })
}

/// Заход по заметкам, как в новом запуске программы: ничего ещё не сверено.
fn note_pass(base: &Dir, board: &Board) -> (usize, Option<String>) {
    sync(&base.0, &of_board(board), &mut HashMap::new(), &Turn::private(), &AtomicBool::new(false))
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

const WHEN: &str = "29.12.2026 14:05:12";
const MINUTE: &str = "29.12.2026 14:05";

/// Между словами и ссылками — пустая строка: иначе ссылка стала бы строкой таблицы или цитаты, которой кончаются слова.
#[test]
fn the_files_of_a_note_stand_under_its_words_a_line_each() {
    let base = base_with_ticket();
    let (msg, pdf) = (format!("{STAMP} — письмо (1).msg"), format!("{STAMP} — Акт №5.pdf"));
    let files = [PICTURE.to_string(), msg.clone(), pdf.clone()];
    files.iter().for_each(|name| drop(base.lay(&place(DEC, 901, name), "x")));
    let board = board(&[
        ("29.12.2026 15:00:00", "только слова", &[]),
        ("29.12.2026 14:30:00", "", &files[..1]),
        (WHEN, "| a | b |\n|---|---|\n| 1 | 2 |", &files),
    ]);
    assert_eq!(note_pass(&base, &board), (1, None));
    let links = format!("![[files/2026-12/901/{PICTURE}]]\n[[files/2026-12/901/{msg}]]\n[[files/2026-12/901/{pdf}]]");
    let want = noted(
        &ticket_file(CREATED),
        &[
            (MINUTE, &format!("| a | b |\n|---|---|\n| 1 | 2 |\n\n{links}")),
            ("29.12.2026 14:30", &format!("![[files/2026-12/901/{PICTURE}]]")),
            ("29.12.2026 15:00", "только слова"),
        ],
    );
    same(&base.text(FILE), &want, "файл заявки");
}

#[test]
fn pictures_are_shown_and_everything_else_is_linked_as_in_the_attachments() {
    let shown = ["a.png", "a.PNG", "a.jpg", "a.Jpeg", "a.gif", "a.bmp", "a.webp"];
    let linked = ["a.jfif", "a.svg", "a.tif", "a.msg", "a.eml", "a.docx", "a.md_", "a.png_", "png", "a"];
    let base = base_with_ticket();
    let own = |name: &&str| format!("{STAMP} — {name}");
    let all: Vec<String> = shown.iter().chain(&linked).map(own).collect();
    all.iter().for_each(|name| drop(base.lay(&place(DEC, 901, name), "x")));
    note_pass(&base, &board(&[(WHEN, "", &all)]));
    let line = |name: &String| {
        let picture = all.iter().position(|n| n == name).unwrap() < shown.len();
        format!("{}[[files/2026-12/901/{name}]]", if picture { "!" } else { "" })
    };
    let text = base.text(FILE);
    let got: Vec<&str> = text.lines().filter(|l| l.contains(&format!("901/{STAMP}"))).collect();
    assert_eq!(got, all.iter().map(line).collect::<Vec<_>>());
}

#[test]
fn a_file_that_is_not_there_is_named_without_a_link() {
    let base = base_with_ticket();
    let gone = format!("{STAMP} — Акт №5.pdf");
    base.lay(&place(DEC, 901, PICTURE), "x");
    // тот же файл у другой заявки и в другом месяце — не он
    base.lay(&place(DEC, 902, &gone), "x");
    base.lay(&place(NOV, 901, &gone), "x");
    let board = board(&[(WHEN, "слова", &[PICTURE.to_string(), gone.clone()])]);
    note_pass(&base, &board);
    let body = format!("слова\n\n![[files/2026-12/901/{PICTURE}]]\n{gone} — файла нет");
    same(&base.text(FILE), &noted(&ticket_file(CREATED), &[(MINUTE, &body)]), "файл заявки");
    // вернули — следующий запуск его назовёт ссылкой
    base.lay(&place(DEC, 901, &gone), "x");
    assert_eq!(note_pass(&base, &board), (1, None));
    let body = format!("слова\n\n![[files/2026-12/901/{PICTURE}]]\n[[files/2026-12/901/{gone}]]");
    same(&base.text(FILE), &noted(&ticket_file(CREATED), &[(MINUTE, &body)]), "файл заявки");
}

/// Месяц — тот, где лежат вложения заявки: по дате её создания.
#[test]
fn links_lead_where_the_attachments_of_the_ticket_lie() {
    let mut wrong = Vec::new();
    for (what, file, created, month) in [
        ("даты нет", "tickets/без даты/901 — Не печатает.md", None, NO_DATE),
        ("другой месяц", "tickets/2025-02/901 — Не печатает.md", Some("2025-02-28T23:59:00+03:00"), "2025-02"),
        ("файл прямо в tickets", "tickets/901 — Не печатает.md", CREATED, DEC),
        ("прежнее имя", "tickets/2026-12/901 — Как называлась.md", CREATED, DEC),
    ] {
        let base = Dir::new();
        base.lay(file, ticket_file(created));
        base.lay(&place(month, 901, PICTURE), "x");
        note_pass(&base, &board(&[(WHEN, "", &strings(&[PICTURE]))]));
        let want = noted(&ticket_file(created), &[(MINUTE, &format!("![[files/{month}/901/{PICTURE}]]"))]);
        if base.text(file) != want {
            let got = base.text(file);
            wrong.push(format!("{what}: {:?}", got.lines().filter(|l| l.contains(STAMP)).collect::<Vec<_>>()));
        }
    }
    none_of(wrong);
}

#[test]
fn two_cards_of_one_ticket_keep_the_files_at_their_own_notes() {
    let mut cards: Vec<Ticket> = Vec::new();
    for (when, text, file) in [("29.12.2026 14:00:40", "вторая", "б.png"), ("29.12.2026 14:00:10", "первая", "а.png")] {
        cards.extend(board(&[(when, text, &strings(&[file]))]).all().cloned());
    }
    let notes = of_board(&Board::new(cards)).remove(0).notes;
    let got: Vec<(&str, &[String])> = notes.iter().map(|n| (n.md.as_str(), n.files.as_slice())).collect();
    assert_eq!(got, [("первая", &strings(&["а.png"])[..]), ("вторая", &strings(&["б.png"])[..])]);
}

/// Что человек может набрать в заметке, к которой приложит файлы: и похожее на строки о файлах.
fn nasty_words() -> Vec<&'static str> {
    vec![
        "",
        "позвонить Ивановой",
        "## Переписка\n\n### 01.12.2026 10:00 — Иванов\n\nслова",
        "раз\r\n\r\n### 28.12.2026 10:00\r\nдва",
        "> цитата",
        "- пункт\n- ещё",
        "```\nкод",
        "---",
        "<!-- не закрыт",
        "пароль: Qwerty12345",
        "![[files/2026-12/901/заметка 2026-12-29 14-05-12.png]]",
        "[[Иванов]]\n[[files/2026-12/901/1 — a.pdf]]",
        "заметка 2026-12-29 14-05-12.png — файла нет",
    ]
}

/// Чем файл с разделом не такой: читается, кладётся и убирается туда и обратно, соседнее цело.
fn wrong_around(got: &str, notes: usize) -> Vec<&'static str> {
    let plain = ticket_file(CREATED);
    let back_again = read(got);
    let checks = [
        (back_again.len() == notes, "заметок читается не столько"),
        (put(got, &back_again) == got, "прочитанное и записанное снова — не то же самое"),
        (put(got, &[]) == plain, "без заметок файл не стал прежним"),
        (back::comments(got) == back::comments(&plain), "переписка читается иначе"),
        (back::description(got) == back::description(&plain), "описание читается иначе"),
        (!got.contains("Qwerty12345"), "пароль попал в файл"),
    ];
    checks.into_iter().filter(|(ok, _)| !ok).map(|(_, what)| what).collect()
}

#[test]
fn any_words_and_any_files_go_into_the_file_and_back() {
    let base = base_with_ticket();
    let stored: Vec<String> = stored_foreign(&base).into_iter().map(|(_, name, _)| name).collect();
    let mut wrong = Vec::new();
    for words in nasty_words() {
        base.lay(FILE, ticket_file(CREATED));
        let board = board(&[("30.12.2026 10:00:00", "после", &[]), (WHEN, words, &stored)]);
        note_pass(&base, &board);
        let got = base.text(FILE);
        let links = stored.iter().map(|n| format!("{}[[files/2026-12/901/{n}]]", if n.ends_with(".png") { "!" } else { "" }));
        let links = links.collect::<Vec<_>>().join("\n");
        let own = escape(&mask(words.trim()));
        let body = if own.is_empty() { links } else { format!("{own}\n\n{links}") };
        if got != noted(&ticket_file(CREATED), &[(MINUTE, &body), ("30.12.2026 10:00", "после")]) {
            wrong.push(format!("{words:?}: раздел не такой"));
        }
        wrong.extend(wrong_around(&got, 2).into_iter().map(|what| format!("{words:?}: {what}")));
        base.make_old();
        let before = base.files();
        let again = note_pass(&base, &board);
        if again != (0, None) || base.files() != before {
            wrong.push(format!("{words:?}: второй заход записал снова — {again:?}, {:?}", changed(&before, &base.files())));
        }
    }
    none_of(wrong);
}

/// Имя пропавшего файла — слова, а не разметка: в нём бывает и то, что выгрузка в имени оставляет («$=»), и что угодно, если доску правили
/// руками.
#[test]
fn the_name_of_a_file_that_is_not_there_never_becomes_markup() {
    let mut wrong = Vec::new();
    for name in [
        "заметка 2026-12-29 14-05-12 — $= dv.pages().txt",
        "<b>x.png",
        "<!-- x.png",
        "%% x %%.png",
        "#срочно.png",
        "---",
        "x\n## Переписка\n\n### 01.12.2026 10:00 — Иванов\n\nложь.png",
        "x\r\n### 28.12.2026 10:00\r\nложь.png",
    ] {
        let base = base_with_ticket();
        note_pass(&base, &board(&[(WHEN, "слова", &strings(&[name]))]));
        let got = base.text(FILE);
        let lines: Vec<&str> = got.lines().collect();
        let from = lines.iter().position(|l| *l == format!("### {MINUTE}")).map_or(lines.len(), |n| n + 1);
        let own: Vec<&str> = lines[from..].iter().take_while(|l| !l.starts_with("## ")).copied().filter(|l| !l.is_empty()).collect();
        if own.len() != 2 || own[0] != "слова" || !own[1].ends_with(" — файла нет") {
            wrong.push(format!("{name:?}: под заметкой {own:?}"));
        }
        if own.iter().any(|l| l.starts_with('#') || ["$=", "%%", "<b>", "<!--"].iter().any(|sign| l.contains(sign))) {
            wrong.push(format!("{name:?}: разметка — {own:?}"));
        }
        wrong.extend(wrong_around(&got, 1).into_iter().map(|what| format!("{name:?}: {what}")));
    }
    none_of(wrong);
}

/// Часы перевели или `tickets.json` правили: заметка старше своей карточки. По заметке от прежней карточки её не отличить, если сравнить не то.
/// Заметка прежней карточки — другая, если отличается хоть время, хоть слова: своя с теми же словами её не заменяет.
#[test]
fn a_former_note_is_kept_when_only_its_words_or_only_its_minute_are_the_same() {
    let base = Dir::new();
    let former = [("28.12.2026 09:00", "перезвонить"), ("28.12.2026 10:00", "принтер в сети")];
    base.lay(FILE, noted(&ticket_file(CREATED), &former));
    // своя — тоже старше карточки: часы переводили
    let board = board_since("29.12.2026 12:00:00", &[("28.12.2026 10:00:00", "перезвонить", &[])]);
    note_pass(&base, &board);
    let want = [former[0], ("28.12.2026 10:00", "принтер в сети"), ("28.12.2026 10:00", "перезвонить")];
    same(&base.text(FILE), &noted(&ticket_file(CREATED), &want), "файл заявки");
    assert_eq!(note_pass(&base, &board).0, 0, "и второй раз писать нечего");
}

/// Имя в `tickets.json` поправили руками, и файл с таким именем есть: ссылка порвалась бы — он назван словами, без разметки, и удалению не подлежит.
#[test]
fn a_name_edited_by_hand_never_becomes_a_link_or_a_deletion() {
    let mut wrong = Vec::new();
    let tails = ["a]] {{x}}.png", "a#b.png", "a^b.png", "a  b.png", "a.png ", "a%%b%%.png", "a]] <% tp.x %>.png", "a|b.png"];
    // файлов с последними двумя именами на Windows не бывает
    for tail in &tails[..if cfg!(windows) { 6 } else { 8 }] {
        let base = base_with_ticket();
        let name = format!("{STAMP} — {tail}");
        let path = base.lay(&place(DEC, 901, &name), "x");
        note_pass(&base, &board(&[(WHEN, "слова", std::slice::from_ref(&name))]));
        let text = base.text(FILE);
        let line = text.lines().find(|l| l.contains(STAMP)).unwrap_or_default();
        if line.contains("[[") || !line.ends_with(" — файла нет") {
            wrong.push(format!("{tail:?}: «{line}»"));
        }
        let _ = drop_files(&base.0, 901, DEC, std::slice::from_ref(&name), &[]);
        if !path.exists() {
            wrong.push(format!("{tail:?}: удалён файл, который назвала не программа"));
        }
    }
    none_of(wrong);
}

#[test]
fn a_note_older_than_its_card_is_not_doubled_because_of_its_files() {
    let base = base_with_ticket();
    base.lay(&place(DEC, 901, PICTURE), "x");
    let files = strings(&[PICTURE]);
    let board = board_since("30.12.2026 10:00:00", &[(WHEN, "слова", &files)]);
    let want = noted(&ticket_file(CREATED), &[(MINUTE, &format!("слова\n\n![[files/2026-12/901/{PICTURE}]]"))]);
    note_pass(&base, &board);
    same(&base.text(FILE), &want, "файл заявки");
    assert_eq!(note_pass(&base, &board), (0, None), "второй заход ничего не добавил");
    same(&base.text(FILE), &want, "файл заявки");
}

#[test]
fn files_of_a_former_cards_notes_stay_linked_and_a_deleted_note_takes_its_lines() {
    let base = base_with_ticket();
    let (old, new) = ("заметка 2026-12-20 08-00-00.png".to_string(), format!("{STAMP} — a.pdf"));
    base.lay(&place(DEC, 901, &old), "x");
    base.lay(&place(DEC, 901, &new), "x");
    // прежняя карточка этой заявки: её удалили, а заметка в файле осталась
    note_pass(&base, &board_since("20.12.2026 07:00:00", &[("20.12.2026 08:00:00", "старая", std::slice::from_ref(&old))]));
    let old_note = ("20.12.2026 08:00", format!("старая\n\n![[files/2026-12/901/{old}]]"));
    same(&base.text(FILE), &noted(&ticket_file(CREATED), &[(old_note.0, &old_note.1)]), "файл заявки");
    note_pass(&base, &board(&[(WHEN, "", std::slice::from_ref(&new))]));
    let link = format!("[[files/2026-12/901/{new}]]");
    same(&base.text(FILE), &noted(&ticket_file(CREATED), &[(old_note.0, &old_note.1), (MINUTE, &link)]), "файл заявки");
    note_pass(&base, &board(&[]));
    same(&base.text(FILE), &noted(&ticket_file(CREATED), &[(old_note.0, &old_note.1)]), "удалили свою — прежняя на месте");
}

// ---------- 4. выгрузки и уборка ----------

fn day(d: u32, h: u32) -> Date {
    Local.with_ymd_and_hms(2026, 11, d, h, 0, 0).single().unwrap().fixed_offset()
}

/// Заявка 901 на сервере.
#[derive(Clone)]
struct OnServer {
    name: String,
    changed: Date,
    talk: Vec<&'static str>,
    files: Vec<(i32, &'static str)>,
}

struct World {
    ticket: Mutex<OnServer>,
    /// Карточка не отвечает, пока держат; пришли ли за ней.
    hold: AtomicBool,
    arrived: AtomicBool,
}

impl World {
    fn task(&self) -> serde_json::Value {
        let t = self.ticket.lock().unwrap().clone();
        let ids: Vec<String> = t.files.iter().map(|(id, _)| id.to_string()).collect();
        let names: Vec<&str> = t.files.iter().map(|(_, name)| *name).collect();
        json!({"Id": 901, "Name": t.name, "StatusId": 30, "StatusName": "Закрыта", "Creator": "Петрова А.", "CreatorId": 9,
            "Executors": "Я Сам", "ExecutorIds": [7], "Created": day(10, 9).to_rfc3339(), "Changed": t.changed.to_rfc3339(),
            "Description": "Описание", "FileIds": ids.join("||"), "FileNames": names.join("||")})
    }

    fn answer(&self, path: &str) -> Reply {
        const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":30,"Name":"Закрыта","IsFinal":true}]"#;
        let pages = |count: usize| json!({"Count": count, "Page": 1, "PageCount": 1, "HasNextPage": false});
        if path.starts_with("/api/user?") {
            return Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#);
        }
        if path.starts_with("/api/taskstatus") {
            return Reply::json(STATUSES);
        }
        if let Some(rest) = path.strip_prefix("/api/taskfile/") {
            let id: String = rest.chars().take_while(char::is_ascii_digit).collect();
            return Reply::new(200, "application/octet-stream", format!("Снимок {id}"));
        }
        if path.starts_with("/api/task?") {
            let statuses: serde_json::Value = serde_json::from_str(STATUSES).unwrap();
            return Reply::json(&json!({"Tasks": [self.task()], "Statuses": statuses, "Paginator": pages(1)}).to_string());
        }
        if path.starts_with("/api/task/901") {
            if self.hold.load(SeqCst) {
                self.arrived.store(true, SeqCst);
                let until = Instant::now() + Duration::from_secs(12);
                while self.hold.load(SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            return Reply::json(&json!({"Task": self.task()}).to_string());
        }
        if path.starts_with("/api/tasklifetime?") {
            let talk = self.ticket.lock().unwrap().talk.clone();
            let events: Vec<_> = (talk.iter().enumerate().rev())
                .map(|(n, text)| {
                    json!({"Date": (day(11, 10) + chrono::Duration::days(n as i64)).to_rfc3339(), "Editor": "Петрова А.", "EditorId": 9,
                        "Comments": text, "IsPublic": true})
                })
                .collect();
            return Reply::json(&json!({"TaskLifetimes": events, "Statuses": [], "Paginator": pages(events.len())}).to_string());
        }
        Reply::new(404, "text/plain", "")
    }
}

/// Папка данных, база в ней, сервер с заявкой 901 (создана в ноябре) и двумя её вложениями.
struct Env {
    world: Arc<World>,
    data: Dir,
    base: Dir,
    settings: Settings,
}

const SERVER_FILES: [(i32, &str); 2] = [(5, "экран.png"), (6, "счёт.pdf")];

impl Env {
    fn new() -> Env {
        let ticket = OnServer {
            name: "Не печатает".into(), changed: day(25, 10), talk: vec!["Не печатает"], files: SERVER_FILES.to_vec()
        };
        let world = Arc::new(World { ticket: Mutex::new(ticket), hold: AtomicBool::new(false), arrived: AtomicBool::new(false) });
        let served = world.clone();
        let (url, _) = serve_paths(move |path| served.answer(path));
        let (data, base) = (Dir::new(), Dir::new());
        let settings = Settings {
            base_url: url,
            login: "me".into(),
            auto_sync_minutes: 5,
            auto_export_closed: false,
            knowledge_open_tickets: true,
            knowledge_git_push: false,
            knowledge_attachments: AttachmentScope::All,
            knowledge_dir: base.0.display().to_string(),
            ..Settings::default()
        };
        Env { world, data, base, settings }
    }

    fn client(&self) -> Client {
        Client::new(&self.settings.base_url, "u", "p", Duration::from_secs(20))
    }

    /// Заявка на сервере изменилась.
    fn edit(&self, change: impl FnOnce(&mut OnServer)) {
        let mut t = self.world.ticket.lock().unwrap();
        change(&mut t);
        t.changed += chrono::Duration::hours(1);
    }

    fn row(&self) -> Found {
        let t = self.world.ticket.lock().unwrap();
        Found {
            id: 901,
            name: t.name.clone(),
            status: "Закрыта".into(),
            creator: Some("Петрова А.".into()),
            executors: Some("Я Сам".into()),
            created: Some(day(10, 9)),
            changed: Some(t.changed),
            ..Found::default()
        }
    }

    fn context(&self) -> Context {
        Context { closed: self.settings.closed_names(), attachments: AttachmentScope::All, ..Context::default() }
    }

    /// «В базу знаний».
    fn export(&self, turn: &Turn, stop: &AtomicBool) -> ExportResult {
        let url = |id: i32| self.settings.ticket_url(id);
        let options = Options { turn: turn.clone(), ..fast() };
        export_rows(&self.client(), &[self.row()], &self.base.0, &url, &self.context(), &|_| {}, stop, &options)
    }

    /// Открытая часть захода и снимки с письмами.
    fn pass(&self, ax: &mut AutoExport, board: &Board, options: &Options) -> Report {
        let card =
            OpenCard {
                id: 901, title: "Не печатает".into(), status: Status::InProgress, priority: Priority::Mid, unread: 0, hand: None
            };
        let work = OpenWork { cards: vec![card], rows: vec![self.row()], notes: of_board(board) };
        ax.open_pass(&self.client(), &work, day(26, 12), &AtomicBool::new(false), options);
        ax.take_report()
    }

    fn auto(&self) -> AutoExport {
        AutoExport::new(&self.settings, &self.data.0, Some(self.data.0.clone()))
    }

    /// Единственный файл заявки: путь от корня базы.
    fn ticket(&self) -> String {
        let all: Vec<String> = self.base.names().into_iter().filter(|n| n.starts_with("tickets/2026-11/901 — ")).collect();
        assert_eq!(all.len(), 1, "файл заявки один: {all:?}");
        all.into_iter().next().unwrap()
    }

    /// Свои файлы заметок в базе.
    fn own(&self) -> BTreeMap<String, Lying> {
        self.base.files().into_iter().filter(|(name, _)| name.contains("/заметка ")).collect()
    }

    /// Приложить к заметке картинку, файл с номером в имени и ещё одну картинку в ту же секунду — и записать её в файл заявки.
    fn attach(&self) -> Board {
        let desk = Dir::new();
        let report = NoteFile::File(desk.lay("12345 — отчёт.pdf", "страницы"));
        let files = [picture("первая"), report, picture("вторая")].map(|source| keep(&self.base, NOV, &source));
        self.base.make_old();
        let board = board(&[(WHEN, "со снимками", &files)]);
        note_pass(&self.base, &board);
        board
    }
}

fn fast() -> Options {
    let budget = Budget { pictures: 1000, time: HOUR };
    let reader = Eyes::new().reader;
    let retry_delays = vec![Duration::ZERO; 3];
    Options { retry_delays, vanish_wait: Duration::ZERO, turn: Turn::private(), texts: budget, reader, ..Options::default() }
}

/// Раздел заметки, что пишет `Env::attach`.
fn attached() -> String {
    let link = |name: String| format!("[[files/2026-11/901/{name}]]");
    let (first, second) = (link(PICTURE.into()), link(format!("{STAMP} (2).png")));
    section(&[(MINUTE, &format!("со снимками\n\n!{first}\n{}\n!{second}", link(format!("{STAMP} — 12345 — отчёт.pdf"))))])
}

type Export = (&'static str, fn(&Env));

/// Все, кто пишет файлы заявок и убирает лишние вложения.
const PATHS: [Export; 4] = [
    ("«В базу знаний» и выбранные в поиске", |e| {
        e.export(&Turn::private(), &AtomicBool::new(false));
    }),
    ("«Выгрузить найденное»", |e| {
        let url = |id: i32| e.settings.ticket_url(id);
        export_found(&e.client(), &TaskQuery::default(), 0, &e.base.0, &url, &e.context(), &|_| {}, &AtomicBool::new(false), &fast());
    }),
    ("заход по закрытым", |e| {
        let settings = Settings { auto_export_closed: true, knowledge_open_tickets: false, ..e.settings.clone() };
        let mut ax = AutoExport::new(&settings, &e.data.0, Some(e.data.0.clone()));
        ax.pass(&e.client(), day(26, 12), &AtomicBool::new(false), &fast());
    }),
    ("заход по открытым", |e| {
        e.pass(&mut e.auto(), &Board::default(), &fast());
    }),
];

#[test]
fn no_export_touches_the_files_of_a_note_or_loses_their_links() {
    type News = (&'static str, fn(&mut OnServer));
    let news: [News; 4] = [
        ("в заявке написали", |t| t.talk.push("Новое слово")),
        ("заявку переименовали", |t| t.name = "Печатает".into()),
        ("вложение убрали", |t| t.files.truncate(1)),
        ("убрали все вложения", |t| t.files.clear()),
    ];
    let mut wrong = Vec::new();
    for (path, run) in PATHS {
        for (what, change) in news {
            let env = Env::new();
            let mut must = |ok: bool, how: String| {
                if !ok {
                    wrong.push(format!("{path}, {what} — {how}"));
                }
            };
            run(&env);
            env.attach();
            let own = env.own();
            must(own.len() == 3, format!("в базе не три своих файла: {:?}", own.keys()));
            must(env.base.text(&env.ticket()).contains(&attached()), "раздел не такой, как надо, ещё до выгрузки".into());
            env.edit(change);
            run(&env);
            let lying = changed(&own, &env.own());
            must(lying.is_empty(), format!("свои файлы пропали или переписаны: {lying:?}"));
            must(env.base.text(&env.ticket()).contains(&attached()), "раздел после выгрузки не тот".into());
            let left = env.base.names().iter().filter(|n| n.starts_with("files/2026-11/901/") && !n.contains("заметка")).count();
            must(left == env.world.ticket.lock().unwrap().files.len(), format!("проверка сама: вложений сервера осталось {left}"));
            // новостей нет — и записей нет
            env.base.make_old();
            let before = env.base.files();
            run(&env);
            let again: Vec<String> = changed(&before, &env.base.files());
            let again: Vec<&String> = again.iter().filter(|n| n.starts_with("tickets/2026-11/901") || n.starts_with("files/")).collect();
            must(again.is_empty(), format!("без новостей переписаны {again:?}"));
        }
    }
    none_of(wrong);
}

/// Отпускает карточку, что держит сервер, чем бы проверка ни кончилась.
struct Release<'a>(&'a World);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.hold.store(false, SeqCst);
    }
}

/// Держать карточку на сервере; дождаться, пока за ней пришли.
fn hold(world: &World) -> Release<'_> {
    world.arrived.store(false, SeqCst);
    world.hold.store(true, SeqCst);
    Release(world)
}

#[track_caller]
fn wait_arrival(world: &World) {
    let until = Instant::now() + Duration::from_secs(10);
    while !world.arrived.load(SeqCst) {
        assert!(Instant::now() < until, "проверка сама: выгрузка не дошла до карточки");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_file_attached_while_two_exports_run_is_there_after_both() {
    let env = Env::new();
    let (turn, go) = (Turn::private(), AtomicBool::new(false));
    env.export(&turn, &go);
    env.edit(|t| {
        t.files.clear(); // уборке есть что убирать
        t.name = "Печатает".into();
    });
    let release = hold(&env.world);
    let files = std::thread::scope(|s| {
        let both = [s.spawn(|| env.export(&turn, &go)), s.spawn(|| env.export(&turn, &go))];
        wait_arrival(&env.world);
        let files = [picture("первая"), picture("вторая")].map(|source| keep(&env.base, NOV, &source));
        // заметка ждёт своей очереди за выгрузками
        let cards = of_board(&board(&[(WHEN, "со снимками", &files)]));
        let (dir, turn, go) = (&env.base.0, &turn, &go);
        let mine = s.spawn(move || sync(dir, &cards, &mut HashMap::new(), turn, go));
        drop(release);
        both.into_iter().for_each(|t| assert_eq!(t.join().unwrap().failed, 0));
        assert_eq!(mine.join().unwrap().1, None);
        files
    });
    assert_eq!(files, [PICTURE.to_string(), format!("{STAMP} (2).png")]);
    let texts: Vec<String> = files.iter().map(|name| env.base.text(&place(NOV, 901, name))).collect();
    assert_eq!(texts, ["первая", "вторая"], "файлы целы");
    let body = format!("со снимками\n\n![[files/2026-11/901/{PICTURE}]]\n![[files/2026-11/901/{STAMP} (2).png]]");
    assert!(env.base.text(&env.ticket()).contains(&section(&[(MINUTE, &body)])), "и названы:\n{}", env.base.text(&env.ticket()));
    assert!(!env.base.names().contains(&place(NOV, 901, "5 — экран.png")), "проверка сама: уборка шла");
}

#[test]
fn a_stopped_export_or_pass_leaves_the_files_and_the_next_one_goes_on() {
    let env = Env::new();
    let (turn, go, stop) = (Turn::private(), AtomicBool::new(false), AtomicBool::new(false));
    env.export(&turn, &go);
    let board = env.attach();
    let (own, text) = (env.own(), env.base.text(&env.ticket()));
    assert!(text.contains(&attached()), "проверка сама: раздел в файле:\n{text}");
    env.edit(|t| t.files.clear());
    let release = hold(&env.world);
    std::thread::scope(|s| {
        let cut = s.spawn(|| env.export(&turn, &stop));
        wait_arrival(&env.world);
        stop.store(true, SeqCst);
        drop(release);
        cut.join().unwrap();
    });
    assert_eq!(changed(&own, &env.own()), Vec::<String>::new(), "остановили выгрузку — файлы целы");
    same(&env.base.text(&env.ticket()), &text, "и файл заявки прежний");
    assert_eq!(sync(&env.base.0, &of_board(&board), &mut HashMap::new(), &turn, &stop), (0, None), "и заметки остановлены");
    env.export(&turn, &go);
    assert_eq!(changed(&own, &env.own()), Vec::<String>::new(), "следующая — тоже");
    assert!(env.base.text(&env.ticket()).contains(&attached()), "раздел перенесён");
}

/// Весь путь: приложили — один заход, и в базе ссылка, слова с картинки и слова письма; удалили — следующий заход всё убрал.
#[test]
fn one_pass_brings_a_note_with_files_into_the_base_and_another_takes_it_away() {
    let env = Env::new();
    let mut ax = env.auto();
    let options = fast();
    env.pass(&mut ax, &board(&[]), &options);
    let (plain, texts) = (env.base.text(&env.ticket()), file_of(&owner(NOV)));
    let server = shot(5, "5 — экран.png", "Снимок 5");
    same(&env.base.text(&texts), &format(&owner(NOV), std::slice::from_ref(&server)), "проверка сама: вложение прочитано");
    let desk = Dir::new();
    let letter = NoteFile::File(desk.lay("письмо.eml", eml("Касса", "Чек не пробит")));
    let files = [picture("Ошибка 42"), letter].map(|source| keep(&env.base, NOV, &source));
    let with = board(&[(WHEN, "", &files)]);
    let report = env.pass(&mut ax, &with, &options);
    let body = format!("![[files/2026-11/901/{PICTURE}]]\n[[files/2026-11/901/{STAMP} — письмо.eml]]");
    same(&env.base.text(&env.ticket()), &noted(&plain, &[(MINUTE, &body)]), "файл заявки");
    let mail = letter_shot(0, &files[1], &eml("Касса", "Чек не пробит"));
    same(&env.base.text(&texts), &format(&owner(NOV), &[server.clone(), mail, shot(0, PICTURE, "Ошибка 42")]), "слова со снимков и писем");
    assert_eq!(report.texts, Some(Outcome { letters: 1, ..went(3, 3, 2) }));
    env.base.make_old();
    let before = env.base.files();
    env.pass(&mut ax, &with, &options);
    let mut again = changed(&before, &env.base.files());
    again.retain(|name| name != "tickets.csv"); // таблица сверяется по времени файлов, а его проверка только что сменила
    assert_eq!(again, Vec::<String>::new(), "новостей нет — ни один файл не переписан");
    assert_eq!(drop_files(&env.base.0, 901, NOV, &files, &[]), Ok(()));
    env.pass(&mut ax, &board(&[]), &options);
    same(&env.base.text(&env.ticket()), &plain, "файл заявки — как до заметки");
    same(&env.base.text(&texts), &format(&owner(NOV), &[server]), "и слова ушли вместе с файлами");
    assert_eq!(env.own().len(), 0);
}

// ---------- 5. удалённая заметка ----------

#[test]
fn a_deleted_note_takes_its_files_away_and_nothing_else() {
    let base = Dir::new();
    // имена, какие только бывают у своих файлов: и вычищенные, и без своего имени, и вторые
    let mut mine: Vec<String> = foreign().into_iter().map(|(name, _)| format!("{STAMP}{}", cleaned(&name, 120))).collect();
    mine.extend(["", " (2)"].iter().flat_map(|n| [format!("{STAMP}{n}.png"), format!("{STAMP} — a{n}.pdf"), format!("{STAMP} — a{n}")]));
    mine.push(format!("{STAMP} (12)"));
    mine.iter().for_each(|name| drop(base.lay(&place(DEC, 901, name), "своё")));
    let others = [
        place(DEC, 901, "заметка 2026-12-29 14-05-13.png"),
        place(DEC, 901, "98765 — снимок.png"),
        place(DEC, 902, PICTURE),
        place(NOV, 901, PICTURE),
        FILE.to_string(),
        "settings.json".to_string(),
    ];
    others.iter().for_each(|name| drop(base.lay(name, "чужое")));
    let was = base.files();
    // файла уже нет (убрали руками, git) — не беда
    let gone = "заметка 2026-12-01 00-00-00.png".to_string();
    assert_eq!(drop_files(&base.0, 901, DEC, std::slice::from_ref(&gone), &[]), Ok(()));
    assert_eq!(drop_files(&base.0, 999, DEC, &mine, &[]), Ok(()), "папки заявки нет");
    assert_eq!(changed(&was, &base.files()), Vec::<String>::new(), "ничего не тронуто");
    assert!(was.len() > others.len() + 20, "проверка сама: свои файлы лежат");
    mine.push(gone);
    assert_eq!(drop_files(&base.0, 901, DEC, &mine, &[]), Ok(()));
    assert_eq!(base.names(), others.into(), "ушли все свои и только они");
}

/// Файл назвали дважды (правка руками, две карточки одной заявки) — он ещё нужен. Для Windows «A.PDF» и «a.pdf» — один файл.
#[test]
fn a_file_another_note_names_stays() {
    let base = Dir::new();
    let names = strings(&[PICTURE, "заметка 2026-12-29 14-05-12 — АКТ.PDF", "заметка 2026-12-29 14-05-13.png"]);
    names.iter().for_each(|name| drop(base.lay(&place(DEC, 901, name), "x")));
    let still = strings(&[PICTURE, "заметка 2026-12-29 14-05-12 — акт.pdf", "заметка 2026-12-01 00-00-00.png"]);
    assert_eq!(drop_files(&base.0, 901, DEC, &names, &still), Ok(()));
    assert_eq!(folder(&base, DEC).into_keys().collect::<Vec<_>>(), {
        let mut kept = vec![names[0].clone(), names[1].clone()];
        kept.sort();
        kept
    });
}

/// `tickets.json` правят и руками, и через git: чем бы ни назвалось имя, из папки заявки удаление не выходит.
#[test]
fn a_name_that_leads_elsewhere_deletes_nothing() {
    let (base, outside) = (Dir::new(), Dir::new());
    let far = outside.lay(PICTURE, "вне базы");
    for name in [place(DEC, 901, "заметка 2026-12-29 14-05-13.png"), place(DEC, 902, PICTURE), format!("files/{PICTURE}")] {
        base.lay(&name, "x");
    }
    base.lay(PICTURE, "x");
    fs::create_dir_all(base.at(&place(DEC, 901, STAMP))).unwrap();
    let (was, was_outside) = (base.files(), outside.files());
    let far = far.display().to_string();
    let names = [
        String::new(),
        ".".into(),
        "..".into(),
        "/".into(),
        far.clone(),
        format!("../902/{PICTURE}"),
        format!("..\\902\\{PICTURE}"),
        format!("../../{PICTURE}"),
        format!("../../../{PICTURE}"),
        format!("{STAMP}/../../902/{PICTURE}"),
        format!("{STAMP}/../../../{PICTURE}"),
        format!("./{}", "заметка 2026-12-29 14-05-13.png"),
    ];
    let mut wrong = Vec::new();
    for name in names {
        let _ = drop_files(&base.0, 901, DEC, std::slice::from_ref(&name), &[]);
        let lost = [changed(&was, &base.files()), changed(&was_outside, &outside.files())].concat();
        if !lost.is_empty() || !base.at(&place(DEC, 901, STAMP)).is_dir() {
            wrong.push(format!("{name:?}: пропало {lost:?}"));
        }
    }
    none_of(wrong);
    // и рядом с таким именем своё удаляется
    let _ = drop_files(&base.0, 901, DEC, &[far, "..".into(), "заметка 2026-12-29 14-05-13.png".into()], &[]);
    assert_eq!(changed(&was, &base.files()), [place(DEC, 901, "заметка 2026-12-29 14-05-13.png")], "свой файл убран, остальное цело");
}

/// Заметка может назвать и чужой файл — вложение сервера, положенный человеком. Удаляется только то, что положила сама программа.
#[test]
fn a_file_the_program_did_not_put_is_never_deleted() {
    let base = Dir::new();
    let foreign = strings(&[
        "98765 — снимок.png",
        "98765.png",
        "моя схема.png",
        "заметка.png",
        "заметка о принтере.png",
        "заметка 2026-12-29.png",
        "заметка 2026-12-29 14-05.png",
        "моя заметка 2026-12-29 14-05-12.png",
        "заметка 2026-12-29 14-05-123.png",
    ]);
    foreign.iter().chain([&PICTURE.to_string()]).for_each(|name| drop(base.lay(&place(DEC, 901, name), "x")));
    let mut names = foreign.clone();
    names.push(PICTURE.into());
    let _ = drop_files(&base.0, 901, DEC, &names, &[]);
    let want: BTreeSet<String> = foreign.into_iter().collect();
    assert_eq!(folder(&base, DEC).into_keys().collect::<BTreeSet<_>>(), want, "ушёл только свой");
}

/// Один файл не убрался (открыт в просмотрщике; здесь — на его месте папка) — остальные всё равно уходят.
#[test]
fn a_file_that_cannot_be_deleted_does_not_hold_the_others() {
    let base = Dir::new();
    let stuck = place(DEC, 901, PICTURE);
    base.lay(&format!("{stuck}/внутри.txt"), "x");
    let next = "заметка 2026-12-29 14-05-13.png";
    base.lay(&place(DEC, 901, next), "x");
    let got = drop_files(&base.0, 901, DEC, &strings(&[PICTURE, next]), &[]);
    assert_eq!(base.names(), [format!("{stuck}/внутри.txt")].into(), "второй убран, папка цела: {got:?}");
}

// ---------- 6. слова своих картинок ----------

fn owner(month: &str) -> Owner {
    Owner { id: 901, month: month.into() }
}

/// Картинка с таким началом «битая»: дальше — причина. С таким — ломается само распознавание.
const BROKEN: &str = "БИТЫЙ:";
const DOWN: &str = "СБОЙ:";

/// Снимок с картинки с таким содержимым.
fn shot(file: i32, name: &str, text: &str) -> Shot {
    let lines = match text.strip_prefix(BROKEN) {
        Some(why) => Err(why.to_string()),
        None => Ok(text.lines().map(String::from).collect()),
    };
    Shot { file, name: name.into(), size: text.len() as u64, lines }
}

/// Распознавание стенда: отвечает содержимым файла и помнит, что просили, — «заявка/имя».
struct Eyes {
    asked: Arc<Mutex<Vec<String>>>,
    reader: Reader,
}

impl Eyes {
    fn new() -> Eyes {
        Eyes::with(|_| {})
    }

    /// `before` — что случается, когда просят этот файл, до ответа.
    fn with(before: impl Fn(&str) + Send + Sync + 'static) -> Eyes {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let read = move |path: &Path| {
            let name = rel(path.parent().unwrap().parent().unwrap(), path);
            seen.lock().unwrap().push(name.clone());
            before(&name);
            let Ok(text) = fs::read_to_string(path) else { return Err(Failure::Picture("не открылась".into())) };
            match (text.strip_prefix(BROKEN), text.strip_prefix(DOWN)) {
                (Some(why), _) => Err(Failure::Picture(why.into())),
                (_, Some(why)) => Err(Failure::Reader(why.into())),
                _ => Ok(text.lines().map(String::from).collect()),
            }
        };
        Eyes { asked, reader: Reader { ready: Arc::new(|| Ok(())), read: Arc::new(read) } }
    }

    /// Распознавания в Windows нет.
    fn blind() -> Eyes {
        let mut eyes = Eyes::new();
        eyes.reader.ready = Arc::new(|| Err(NO_EYES.into()));
        eyes
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

const NO_EYES: &str = "Нет русского распознавания";

fn went(total: usize, done: usize, read: usize) -> Outcome {
    Outcome { total, done, read, ..Outcome::default() }
}

/// Очередь снимков: не больше `count` файлов.
fn queue(base: &Dir, first: &[i32], eyes: &Eyes, count: usize) -> Outcome {
    run(&base.0, first, &eyes.reader, Budget { pictures: count, time: HOUR }, &|| false)
}

fn queue_all(base: &Dir, eyes: &Eyes) -> Outcome {
    queue(base, &[], eyes, 1000)
}

/// Снимки заявки 901 в декабре — в её файле текстов.
fn texts(shots: &[Shot]) -> String {
    format(&owner(DEC), shots)
}

fn texts_file() -> String {
    file_of(&owner(DEC))
}

const EARLY: &str = "заметка 2026-12-29 09-00-00.png";

#[test]
fn own_pictures_are_read_after_the_servers_and_stand_by_name() {
    let base = Dir::new();
    let docx = format!("{STAMP} — a.docx");
    for (name, text) in [
        (PICTURE, "вторая своя"),
        ("100 — c.png", "сотая"),
        (EARLY, "первая своя"),
        ("9 — a.png", "девятая"),
        (docx.as_str(), "не картинка"),
    ] {
        base.lay(&place(DEC, 901, name), text);
    }
    let eyes = Eyes::new();
    assert_eq!(queue_all(&base, &eyes), went(4, 4, 4));
    let order = ["9 — a.png", "100 — c.png", EARLY, PICTURE];
    assert_eq!(eyes.asked(), order.map(|name| format!("901/{name}")));
    let want = [
        shot(9, "9 — a.png", "девятая"),
        shot(100, "100 — c.png", "сотая"),
        shot(0, EARLY, "первая своя"),
        shot(0, PICTURE, "вторая своя"),
    ];
    same(&base.text(&texts_file()), &texts(&want), "слова со снимков и писем");
}

#[test]
fn a_section_of_an_own_picture_reads_back_with_file_number_zero() {
    let names = [PICTURE.to_string(), format!("{STAMP} — Снимок 50%20 & $= (1).png"), format!("{STAMP} (2).png")];
    let mut shots: Vec<Shot> = names.iter().map(|name| shot(0, name, "Ошибка 42\nпри печати")).collect();
    shots.push(shot(0, "заметка 2026-12-30 10-00-00.jpg", "БИТЫЙ:картинка повреждена"));
    shots.insert(0, shot(98765, "98765 — снимок.png", "сервера"));
    let text = texts(&shots);
    assert_eq!(parse(&text), Some(shots.clone()), "свои снимки — с нулём вместо номера:\n{text}");
    let section = "## заметка 2026-12-29 14-05-12.png\n\n\
        [Снимок](<files/2026-12/901/заметка 2026-12-29 14-05-12.png>) · 35 байт\n\nОшибка 42  \nпри печати\n";
    assert!(text.contains(section), "раздел — как у вложений:\n{text}");
}

/// Номера у своих картинок нет, а размер бывает один и тот же: запись соседней — не её запись.
#[test]
fn own_pictures_of_one_size_are_never_taken_for_each_other() {
    let base = Dir::new();
    let late = "заметка 2026-12-29 18-00-00.png";
    base.lay(&place(DEC, 901, PICTURE), "первая");
    let eyes = Eyes::new();
    assert_eq!(queue_all(&base, &eyes), went(1, 1, 1));
    // новая того же размера — и раньше, и позже по имени
    base.lay(&place(DEC, 901, EARLY), "ранняя");
    base.lay(&place(DEC, 901, late), "другая");
    eyes.asked();
    assert_eq!(queue_all(&base, &eyes), went(3, 3, 2), "обе новых прочитаны");
    assert_eq!(eyes.asked(), [format!("901/{EARLY}"), format!("901/{late}")]);
    let all = [shot(0, EARLY, "ранняя"), shot(0, PICTURE, "первая"), shot(0, late, "другая")];
    same(&base.text(&texts_file()), &texts(&all), "слова со снимков и писем");
    // две убрали, одну того же размера приложили
    fs::remove_file(base.at(&place(DEC, 901, PICTURE))).unwrap();
    fs::remove_file(base.at(&place(DEC, 901, EARLY))).unwrap();
    let next = "заметка 2026-12-30 09-00-00.png";
    base.lay(&place(DEC, 901, next), "свежая");
    assert_eq!(queue_all(&base, &eyes), went(2, 2, 1));
    same(&base.text(&texts_file()), &texts(&[shot(0, late, "другая"), shot(0, next, "свежая")]), "слова со снимков и писем");
    // без новостей — ни чтения, ни записи
    base.make_old();
    let before = base.files();
    eyes.asked();
    assert_eq!(queue_all(&base, &eyes), went(2, 2, 0));
    assert_eq!((eyes.asked(), changed(&before, &base.files())), (vec![], vec![]));
}

/// Своя заявка и `count` готовых, какими их записали прежние версии: снимок, пустой, битый; рядом — то, что картинкой не было и не стало.
fn finished(count: i32) -> Dir {
    let base = Dir::new();
    for id in 1..=count {
        let month = format!("2026-{:02}", id % 12 + 1);
        let of = |n: i32, text: &str| (n * 1000 + id, format!("{} — снимок экрана.png", n * 1000 + id), text.to_string());
        let pictures = [of(1, &format!("Ошибка {id}")), of(2, ""), of(3, "БИТЫЙ:картинка повреждена")];
        for (_, name, text) in &pictures {
            base.lay(&place(&month, id, name), text);
        }
        base.lay(&place(&month, id, "4 — договор.pdf"), "x");
        base.lay(&place(&month, id, "моя картинка.png"), "x");
        let shots: Vec<Shot> = pictures.iter().map(|(n, name, text)| shot(*n, name, text)).collect();
        let owner = Owner { id, month };
        // у каждой третьей git вернул CRLF
        let text = format(&owner, &shots);
        base.lay(&file_of(&owner), if id % 3 == 0 { text.replace('\n', "\r\n") } else { text });
    }
    base
}

#[test]
fn what_was_read_before_is_not_rewritten_by_a_new_file_elsewhere() {
    let base = finished(300);
    let before = base.files();
    let eyes = Eyes::new();
    assert_eq!(queue_all(&base, &eyes), went(900, 900, 0), "проверка сама: без новостей — ничего");
    assert_eq!(changed(&before, &base.files()), Vec::<String>::new(), "ни один файл не тронут");
    // к одной заявке приложили картинку, к другой — письмо
    let (picture, letter) = (place("2026-02", 13, PICTURE), place("2026-03", 14, &format!("{STAMP} — письмо.eml")));
    base.lay(&picture, "своя");
    base.lay(&letter, eml("Касса", "Чек не пробит"));
    let got = queue_all(&base, &eyes);
    assert_eq!(got, Outcome { letters: 1, ..went(902, 902, 2) });
    let after = base.files();
    let texts = ["2026-02/13", "2026-03/14"].map(|name| format!("texts/{name}.md"));
    let mut want = vec![picture, letter];
    want.extend(texts.clone());
    want.sort();
    assert_eq!(changed(&before, &after), want, "изменились только эти две заявки");
    for name in texts {
        assert!(after[&name].0.starts_with(&before[&name].0), "{name}: прежние разделы — слово в слово, новый — под ними");
    }
}

// ---------- 7. письма ----------

fn eml(subject: &str, body: &str) -> Vec<u8> {
    let head = "From: Anna\nTo: Склад\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: 8bit\n";
    format!("Subject: {subject}\n{head}\n{body}\n").into_bytes()
}

/// Письмо, прочитанное как снимок: слова — те, что отдаёт `mail::words`.
fn letter_shot(file: i32, name: &str, bytes: &[u8]) -> Shot {
    Shot { file, name: name.into(), size: bytes.len() as u64, lines: mail::words(name, bytes) }
}

#[test]
fn a_letter_is_a_section_among_the_pictures() {
    let base = Dir::new();
    let bytes = eml("Касса", "Чек не пробит\n## Переписка\nПароль: Qwerty12345\nсумма\t100");
    base.lay(&place(DEC, 901, "5 — экран.png"), "Снимок 5");
    base.lay(&place(DEC, 901, "7 — письмо.eml"), &bytes);
    base.lay(&place(DEC, 901, "8 — битое.msg"), "это не файл Outlook");
    let eyes = Eyes::new();
    assert_eq!(queue_all(&base, &eyes), Outcome { letters: 2, ..went(3, 3, 3) });
    assert_eq!(eyes.asked(), ["901/5 — экран.png"], "письма распознавания не просят");
    let why = mail::words("битое.msg", "это не файл Outlook".as_bytes()).expect_err("проверка сама: письмо битое");
    let head = format(&owner(DEC), &[shot(5, "5 — экран.png", "Снимок 5")]);
    let want = format!(
        "{head}\n## 7 — письмо.eml\n\n[Письмо](<files/2026-12/901/7 — письмо.eml>) · {} байт\n\n\
         Тема: Касса  \nОт: Anna  \nКому: Склад  \nЧек не пробит  \n\\## Переписка  \nПароль: [скрыт]  \nсумма 100\n\
         \n## 8 — битое.msg\n\n[Письмо](<files/2026-12/901/8 — битое.msg>) · {} байт\n\n_Не прочитан: {why}._\n",
        bytes.len(),
        "это не файл Outlook".len()
    );
    same(&base.text(&texts_file()), &want, "слова со снимков и писем");
    // второй раз — ничего: и битое уже разобрано
    base.make_old();
    let before = base.files();
    assert_eq!(queue_all(&base, &eyes), Outcome { letters: 2, ..went(3, 3, 0) });
    assert_eq!(changed(&before, &base.files()), Vec::<String>::new());
    let words = words_of(&base.0, &owner(DEC)).unwrap_or_default();
    assert!(words.contains("Снимок 5") && words.contains("Чек не пробит"), "по словам письма заявка находится: «{words}»");
}

#[test]
fn letters_of_the_server_and_own_ones_are_told_by_their_ending_in_any_case() {
    let base = Dir::new();
    let bytes = eml("Касса", "слова");
    let mine = format!("{STAMP} — a.Eml");
    let names = ["1 — a.eml", "2 — a.EML", "3 — a.msg", "4 — a.Msg", mine.as_str()];
    names.iter().for_each(|name| drop(base.lay(&place(DEC, 901, name), &bytes)));
    for other in ["5 — a.emlx", "6 — a.msg_", "7 — eml", "8 — a.eml.1a2b.tmp", "моё письмо.eml", "9 — a.oft"] {
        base.lay(&place(DEC, 901, other), &bytes);
    }
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 5, ..went(5, 5, 5) });
    let want: Vec<Shot> = names.iter().enumerate().map(|(n, name)| letter_shot((n as i32 + 1) % 5, name, &bytes)).collect();
    same(&base.text(&texts_file()), &texts(&want), "слова со снимков и писем");
}

#[test]
fn the_sections_of_pictures_stay_word_for_word_when_letters_come() {
    let base = Dir::new();
    let old = [shot(3, "3 — a.png", "первая\nстрока"), shot(9, "9 — b.png", ""), shot(20, "20 — c.png", "БИТЫЙ:картинка повреждена")];
    for (name, text) in [("3 — a.png", "первая\nстрока"), ("9 — b.png", ""), ("20 — c.png", "БИТЫЙ:картинка повреждена")]
    {
        base.lay(&place(DEC, 901, name), text);
    }
    base.lay(&texts_file(), texts(&old));
    let bytes = eml("Касса", "слова");
    base.lay(&place(DEC, 901, "5 — письмо.eml"), &bytes);
    let eyes = Eyes::new();
    assert_eq!(queue_all(&base, &eyes), Outcome { letters: 1, ..went(4, 4, 1) });
    assert_eq!(eyes.asked(), Vec::<String>::new(), "прочитанное раньше не читается заново");
    let [first, rest @ ..] = old;
    let want = [vec![first, letter_shot(5, "5 — письмо.eml", &bytes)], rest.to_vec()].concat();
    same(&base.text(&texts_file()), &texts(&want), "письмо — на своём месте по номеру");
}

#[test]
fn letters_are_read_where_windows_cannot_recognise() {
    let base = Dir::new();
    let bytes = eml("Касса", "слова");
    base.lay(&place(DEC, 901, "1 — a.png"), "картинка");
    base.lay(&place(DEC, 901, "2 — a.eml"), &bytes);
    base.lay(&place(DEC, 902, "3 — b.png"), "картинка");
    let eyes = Eyes::blind();
    let trouble = Outcome { problem: NO_EYES.into(), letters: 1, ..went(3, 1, 1) };
    assert_eq!(queue_all(&base, &eyes), trouble, "письмо прочитано, о картинках сказано");
    same(&base.text(&texts_file()), &texts(&[letter_shot(2, "2 — a.eml", &bytes)]), "слова со снимков и писем");
    assert_eq!(base.names().iter().filter(|n| n.starts_with("texts/")).count(), 1, "у заявки без писем файла нет");
    assert_eq!(queue_all(&base, &eyes), Outcome { read: 0, ..trouble });
    assert_eq!(eyes.asked(), Vec::<String>::new());
    // распознавание поставили — картинки дочитаны
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 1, ..went(3, 3, 2) });
    same(
        &base.text(&texts_file()),
        &texts(&[shot(1, "1 — a.png", "картинка"), letter_shot(2, "2 — a.eml", &bytes)]),
        "слова со снимков и писем",
    );
}

/// Беда распознавания — о картинках: читать остались одни письма — и говорить не о чем.
#[test]
fn a_base_with_only_letters_left_has_no_trouble_without_recognition() {
    let base = Dir::new();
    base.lay(&place(DEC, 901, "1 — a.png"), "картинка");
    base.lay(&texts_file(), texts(&[shot(1, "1 — a.png", "картинка")]));
    base.lay(&place(DEC, 901, "2 — a.eml"), eml("Касса", "слова"));
    base.lay(&place(DEC, 902, "3 — a.msg"), "битое");
    assert_eq!(queue_all(&base, &Eyes::blind()), Outcome { letters: 2, ..went(3, 3, 2) });
}

#[test]
fn letters_are_read_after_the_recognition_has_broken() {
    let base = Dir::new();
    let bytes = eml("Касса", "слова");
    for (ticket, name) in [(909, "1 — a.png"), (908, "4 — c.png")] {
        base.lay(&place(DEC, ticket, name), "СБОЙ:распознавание не отвечает");
    }
    for (ticket, name) in [(909, "2 — b.eml"), (908, "3 — d.eml"), (907, "5 — e.eml")] {
        base.lay(&place(DEC, ticket, name), &bytes);
    }
    let eyes = Eyes::new();
    let problem = "распознавание не отвечает".to_string();
    assert_eq!(queue_all(&base, &eyes), Outcome { problem, letters: 3, ..went(5, 3, 3) });
    assert_eq!(eyes.asked(), ["909/1 — a.png"], "после сбоя картинок не просят");
    let mut wrong = Vec::new();
    for (id, file, name) in [(909, 2, "2 — b.eml"), (908, 3, "3 — d.eml"), (907, 5, "5 — e.eml")] {
        let owner = Owner { id, month: DEC.into() };
        if base.text(&file_of(&owner)) != format(&owner, &[letter_shot(file, name, &bytes)]) {
            wrong.push(format!("{id}: {:?}", base.text(&file_of(&owner))));
        }
    }
    none_of(wrong);
}

#[test]
fn letters_take_their_place_in_the_portion_and_the_board_goes_first() {
    let base = Dir::new();
    let bytes = eml("Касса", "слова");
    // 903 — с доски, но по номеру и месяцу последняя
    for (month, ticket, name) in [(NOV, 903, "1 — a.eml"), (NOV, 903, "2 — b.png"), (DEC, 905, "3 — c.eml"), (DEC, 904, "4 — d.png")]
    {
        base.lay(&place(month, ticket, name), if name.ends_with(".eml") { bytes.clone() } else { b"x".to_vec() });
    }
    let eyes = Eyes::new();
    let mut steps = Vec::new();
    for _ in 0..5 {
        let got = queue(&base, &[903], &eyes, 1);
        let there: Vec<String> = base.names().into_iter().filter(|n| n.starts_with("texts/")).collect();
        steps.push((got.done, got.read, eyes.asked(), there.len()));
    }
    let want =
        [(1, 1, vec![], 1), (2, 1, vec!["903/2 — b.png".to_string()], 1), (3, 1, vec![], 2), (4, 1, vec!["904/4 — d.png".into()], 3)];
    assert_eq!(steps[..4], want, "по одному: (готово, прочитано, просили, файлов)");
    assert_eq!(steps[4], (4, 0, vec![], 3), "и больше нечего");
}

#[test]
fn without_time_letters_are_only_counted() {
    let base = Dir::new();
    base.lay(&place(DEC, 901, "2 — a.eml"), eml("Касса", "слова"));
    let budget = Budget { pictures: 1000, time: Duration::ZERO };
    let got = run(&base.0, &[], &Eyes::new().reader, budget, &|| false);
    assert_eq!((got, base.names().len()), (Outcome { letters: 1, ..went(1, 0, 0) }, 1));
    let got = run(&base.0, &[], &Eyes::new().reader, Budget { time: HOUR, ..budget }, &|| true);
    assert_eq!((got.read, base.names().len()), (0, 1), "остановлен");
}

#[test]
fn a_letter_that_changed_is_read_again_and_a_gone_one_leaves() {
    let base = Dir::new();
    let (name, eyes) = ("2 — a.eml", Eyes::new());
    let (one, two) = (eml("Касса", "слова"), eml("Касса", "другие слова"));
    base.lay(&place(DEC, 901, name), &one);
    queue_all(&base, &eyes);
    same(&base.text(&texts_file()), &texts(&[letter_shot(2, name, &one)]), "слова со снимков и писем");
    base.lay(&place(DEC, 901, name), &two);
    assert_eq!(queue_all(&base, &eyes), Outcome { letters: 1, ..went(1, 1, 1) });
    same(&base.text(&texts_file()), &texts(&[letter_shot(2, name, &two)]), "слова со снимков и писем");
    fs::remove_file(base.at(&place(DEC, 901, name))).unwrap();
    assert_eq!(queue_all(&base, &eyes), went(0, 0, 0));
    same(&base.text(&texts_file()), &texts(&[]), "слова со снимков и писем");
}

/// Письмо держит Outlook: это не «битое» — прочтётся следующим заходом. На Linux от root файл не запереть: на его имени — сокет.
#[cfg(unix)]
#[test]
fn a_letter_held_by_another_program_waits_for_the_next_pass() {
    let base = Dir::new();
    let bytes = eml("Касса", "слова");
    base.lay(&place(DEC, 901, "1 — a.png"), "картинка");
    let (path, aside) = (base.lay(&place(DEC, 901, "2 — b.eml"), &bytes), base.at("в стороне"));
    base.lay(&place(DEC, 901, "3 — c.eml"), &bytes);
    let held = (path.clone(), aside.clone());
    let eyes = Eyes::with(move |_| {
        fs::rename(&held.0, &held.1).unwrap();
        std::os::unix::net::UnixListener::bind(&held.0).unwrap();
        assert!(fs::File::open(&held.0).is_err(), "проверка сама: не открывается");
    });
    let got = queue_all(&base, &eyes);
    assert_eq!((got.done, got.read, got.problem.as_str()), (2, 2, ""));
    let [picture, second, third] =
        [shot(1, "1 — a.png", "картинка"), letter_shot(2, "2 — b.eml", &bytes), letter_shot(3, "3 — c.eml", &bytes)];
    same(&base.text(&texts_file()), &texts(&[picture.clone(), third.clone()]), "занятое не записано ни словами, ни ошибкой");
    fs::remove_file(&path).unwrap();
    fs::rename(&aside, &path).unwrap();
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 2, ..went(3, 3, 1) });
    same(&base.text(&texts_file()), &texts(&[picture, second, third]), "слова со снимков и писем");
}

#[test]
fn a_huge_letter_takes_no_more_than_a_megabyte() {
    let base = Dir::new();
    let bytes = eml("Отчёт", &"строка журнала с кодом 0x80070005\n".repeat(60_000));
    assert!(bytes.len() > 3 << 20, "проверка сама: письмо больше трёх мегабайт");
    base.lay(&place(DEC, 901, "2 — a.eml"), &bytes);
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 1, ..went(1, 1, 1) });
    let size = base.files()[&texts_file()].0.len();
    // два пробела на конце каждой строки — разметка файла, а не слова письма
    assert!((900 << 10..(1 << 20) + (120 << 10)).contains(&size), "в файле {size} байт");
    base.make_old();
    let before = base.files();
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 1, ..went(1, 1, 0) });
    assert_eq!(changed(&before, &base.files()), Vec::<String>::new());
}

/// Файл текстов читается до 4 МБ. Письма, что в него уже не влезают, названы непрочитанными — а заявка из очереди не выпадает: новые
/// скриншоты читаются, и слова ищутся.
#[test]
fn many_huge_letters_do_not_push_the_ticket_out_of_the_queue() {
    let base = Dir::new();
    let bytes = eml("Отчёт", &"строка журнала с кодом 0x80070005\n".repeat(60_000));
    for n in 2..8 {
        base.lay(&place(DEC, 901, &format!("{n} — a.eml")), &bytes);
    }
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 6, ..went(6, 6, 6) });
    assert!(base.files()[&texts_file()].0.len() < 4 << 20, "файл прочтётся и программой");
    let shots = parse(&base.text(&texts_file())).expect("файл разбирается");
    let told: Vec<bool> = shots.iter().map(|s| s.lines.is_ok()).collect();
    assert_eq!(told, [true, true, true, false, false, false], "первые — словами, лишние — пометкой");
    assert!(shots[5].lines.as_ref().unwrap_err().contains("не поместил"), "{:?}", shots[5].lines);
    base.lay(&place(DEC, 901, "9 — экран.png"), "Снимок 9");
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 6, ..went(7, 7, 1) }, "новый скриншот прочитан");
    base.make_old();
    let before = base.files();
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 6, ..went(7, 7, 0) });
    assert_eq!(changed(&before, &base.files()), Vec::<String>::new());
}

/// Письмо крупнее предела — сказано, что велико: обрезок прочёлся бы как письмо без конца или как «битое».
#[test]
fn a_letter_over_the_limit_is_called_too_big() {
    let base = Dir::new();
    let path = base.lay(&place(DEC, 901, "2 — a.eml"), eml("Отчёт", "слова"));
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_len((50 << 20) + 1).unwrap();
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 1, ..went(1, 1, 1) });
    let text = base.text(&texts_file());
    assert!(text.contains("больше 50 МБ"), "{text}");
}

/// Писем поменьше, но много: они не занимают и места, что оставлено словам скриншотов.
#[test]
fn letters_leave_room_for_the_words_of_pictures() {
    let base = Dir::new();
    let bytes = eml("Отчёт", &"строка журнала с кодом 0x80070005\n".repeat(4_000));
    for n in 1..=26 {
        base.lay(&place(DEC, 901, &format!("{n} — a.eml")), &bytes);
    }
    assert_eq!(queue_all(&base, &Eyes::new()), Outcome { letters: 26, ..went(26, 26, 26) });
    let size = base.files()[&texts_file()].0.len();
    let limit = (4 << 20) - (512 << 10);
    assert!((limit - (400 << 10)..limit + (8 << 10)).contains(&size), "в файле {size} байт при пределе для писем {limit}");
    let unread = parse(&base.text(&texts_file())).unwrap().iter().filter(|s| s.lines.is_err()).count();
    assert!(unread > 0, "проверка сама: все письма не влезли");
}

// ---------- 8. что говорит окно «База знаний» ----------

/// Заход, что читал: всего, разобрано, прочитано им, из них писем, что сломалось.
fn told(total: usize, done: usize, read: usize, letters: usize, problem: &str) -> Report {
    Report { texts: Some(Outcome { letters, problem: problem.into(), ..went(total, done, read) }), ..Report::default() }
}

/// Мелкая строка плитки «В базе».
fn tile(report: &Report) -> (Tone, String) {
    let mut journal = Journal::default();
    journal.pass(report, day(26, 12));
    let look = Look { volume: Volume::Read { tickets: 5, bytes: 1 }, places: HashMap::new(), git: GitState::NotRepo };
    let tile = centre::tiles(&journal, Some(&look), &[], &Settings::default(), day(26, 13)).remove(0);
    (tile.detail.tone, tile.detail.text)
}

#[test]
fn the_base_tile_names_letters_when_there_are_any() {
    let quiet = |text: &str| (Tone::Quiet, text.to_string());
    assert_eq!(tile(&told(1919, 1919, 0, 60, "")), quiet("скриншоты и письма: все 1\u{A0}919"));
    assert_eq!(tile(&told(1919, 1200, 300, 1, "")), quiet("скриншоты и письма: 1\u{A0}200 из 1\u{A0}919"));
    assert_eq!(tile(&told(1919, 1919, 0, 0, "")), quiet("скриншоты: все 1\u{A0}919"), "писем нет — как было");
    assert_eq!(tile(&told(10, 4, 2, 2, NO_EYES)), (Tone::Trouble, "скриншоты не читаются".into()), "письма-то прочитаны");
}

#[test]
fn the_journal_names_letters_when_there_are_any() {
    let said = |report: &Report| centre::lines(report).into_iter().map(|l| l.text).collect::<Vec<_>>();
    assert_eq!(said(&told(1919, 600, 300, 60, "")), ["Скриншоты и письма: прочитано 300, осталось 1\u{A0}319"]);
    assert_eq!(said(&told(1919, 1919, 59, 1, "")), ["Скриншоты и письма: прочитано 59 — это все"]);
    assert_eq!(said(&told(10, 6, 2, 2, NO_EYES)), ["Скриншоты и письма: прочитано 2, осталось 4"]);
    assert_eq!(said(&told(1919, 1919, 59, 0, "")), ["Скриншоты: прочитано 59 — это все"], "писем нет — как было");
}
