//! Указатель базы знаний (1.8.0, docs/HISTORY.md, проверки 1–11): по нему `Ctrl+K` ищет во всём, что выгружено. Файлы базы пишет
//! сама выгрузка (`export::format`), кроме нарочно испорченных. У C# такой возможности нет.

mod common;

use common::index_kit::*;
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;
use ticketboard::export::index::{self, Found as Answer, Hit, INDEX_FILE, Progress, Refreshed};
use ticketboard::intraservice::{Event, Extra, Found};
use ticketboard::words::words;

// ---------- общее ----------

/// База и указатель в соседней папке (папка данных программы).
struct World {
    base: Tmp,
    data: Tmp,
}

impl World {
    fn new() -> World {
        World { base: Tmp::new(), data: Tmp::new() }
    }

    fn index(&self) -> PathBuf {
        self.data.path(INDEX_FILE)
    }

    fn put(&self, found: &Found, events: &[Event]) -> PathBuf {
        put(&self.base, found, events)
    }

    fn refresh(&self) -> Refreshed {
        index::refresh(&self.base.0, &self.index(), &mut |_| {}, &|| false)
    }

    /// Обновить и вернуть всё, что сказано о ходе чтения.
    fn refresh_told(&self) -> (Refreshed, Vec<Progress>) {
        let mut told = Vec::new();
        let result = index::refresh(&self.base.0, &self.index(), &mut |p| told.push(p), &|| false);
        (result, told)
    }

    fn find(&self, line: &str) -> Option<Answer> {
        index::find(&self.base.0, &self.index(), line, None, 100)
    }

    /// Номера найденных по порядку; None — указателя нет.
    fn ids(&self, line: &str) -> Option<Vec<i32>> {
        self.find(line).map(|f| f.hits.iter().map(|h| h.id).collect())
    }

    /// Номера найденных по возрастанию — когда порядок не проверяется.
    fn set(&self, line: &str) -> Option<Vec<i32>> {
        self.ids(line).map(|mut ids| {
            ids.sort_unstable();
            ids
        })
    }

    fn snapshot(&self) -> Option<(Vec<u8>, SystemTime)> {
        fs::read(self.index()).ok().map(|bytes| (bytes, modified(&self.index())))
    }
}

/// Отодвинуть время указателя в прошлое, чтобы повторная запись тех же байтов была видна.
fn age_index(world: &World) {
    if world.index().is_file() {
        set_modified(&world.index(), SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000));
    }
}

// ---------- 1: указатель по файлам выгрузки ----------

#[test]
fn a_hit_says_the_ticket_as_its_file_does() {
    let w = World::new();
    let found = Found {
        status: "Закрыта".into(),
        extra: Some(Extra { closed: Some(day("2026-10-07")), ..Extra::default() }),
        ..ticket(5, "Не печатает принтер", "описание")
    };
    let name = "tickets/2026-10/5 — Не печатает принтер.md";
    w.base.put(name, file_of(&found, &[], &url_of(5)).as_bytes());
    assert_eq!(w.refresh(), Refreshed::Changed, "первое чтение базы меняет указатель");
    let expected = Hit {
        id: 5,
        title: "Не печатает принтер".into(),
        status: "Закрыта".into(),
        date: "2026-10-07".into(),
        url: url_of(5),
        file: name.into(),
        by_picture: false,
    };
    assert_eq!(w.find("принтер"), Some(Answer { total: 1, hits: vec![expected] }));
}

#[test]
fn the_date_is_the_closed_one_else_resolved_else_changed_else_created_else_empty() {
    let w = World::new();
    let dated = |id, closed: Option<&str>, resolved: Option<&str>, changed: Option<&str>, created: Option<&str>| {
        let found = Found {
            changed: changed.map(day),
            created: created.map(day),
            extra: Some(Extra { closed: closed.map(day), resolved: resolved.map(day), ..Extra::default() }),
            ..ticket(id, "альфа", "")
        };
        w.put(&found, &[]);
    };
    dated(1, Some("2026-01-01"), Some("2026-02-02"), Some("2026-03-03"), Some("2026-04-04"));
    dated(2, None, Some("2026-02-02"), Some("2026-03-03"), Some("2026-04-04"));
    dated(3, None, None, Some("2026-03-03"), Some("2026-04-04"));
    dated(4, None, None, None, Some("2026-04-04"));
    dated(5, None, None, None, None);
    w.refresh();
    let got = w.find("альфа").map(|f| {
        let mut dates: Vec<(i32, String)> = f.hits.into_iter().map(|h| (h.id, h.date)).collect();
        dates.sort();
        dates
    });
    let expected = [(1, "2026-01-01"), (2, "2026-02-02"), (3, "2026-03-03"), (4, "2026-04-04"), (5, "")];
    assert_eq!(got, Some(expected.map(|(id, d)| (id, d.to_string())).to_vec()), "дата заявки: закрыта → решена → менялась → создана");
}

#[test]
fn ticket_files_are_those_of_the_month_folders_only() {
    let w = World::new();
    let text = |id| file_of(&ticket(id, "альфа", ""), &[], &url_of(id));
    for (id, rel) in [
        (1, "tickets/2026-10/1.md"),
        (2, "tickets/2026-09/2 — с названием.md"),
        (3, "tickets/без даты/3.md"),
        (4, "tickets/4.md"),
        (5, "tickets/мои заметки/5.md"),
        (6, "tickets/2026-10/вложенная/6.md"),
        (7, "tickets/2026-10/_index.md"),
        (8, "tickets/2026-10/заметка 8.md"),
        (9, "tickets/2026-10/9 - через дефис.md"),
        (10, "tickets/2026-10/10.txt"),
        (11, "2026-10/11.md"),
    ] {
        w.base.put(rel, text(id).as_bytes());
    }
    w.refresh();
    assert_eq!(w.set("альфа"), Some(vec![1, 2, 3]), "в указателе только файлы заявок в папках месяцев и «без даты»");
}

// ---------- 2–3: что перечитывается ----------

#[test]
fn a_second_refresh_reads_nothing_and_writes_nothing() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    w.put(&ticket(2, "браво", ""), &[]);
    w.refresh();
    age_index(&w);
    let before = w.snapshot();
    let (result, told) = w.refresh_told();
    assert_eq!(result, Refreshed::Same, "в базе ничего не менялось");
    assert_eq!(told, [], "читать нечего — о ходе не говорится");
    assert!(before.is_some(), "после первого чтения файл указателя есть");
    assert!(w.snapshot() == before, "указатель не переписан: те же байты и то же время");
}

#[test]
fn a_file_with_the_same_time_and_size_is_not_read_again_and_a_new_time_makes_it_read() {
    for shift in [10, -10] {
        let w = World::new();
        let path = w.put(&ticket(1, "альфа", ""), &[]);
        w.refresh();
        let text = fs::read_to_string(&path).unwrap().replace("альфа", "браво");
        assert_eq!(text.len(), fs::read(&path).unwrap().len());
        rewrite(&path, text.as_bytes(), 0);
        assert_eq!(w.refresh(), Refreshed::Same, "время и размер прежние — файл не перечитывается");
        assert_eq!((w.set("альфа"), w.set("браво")), (Some(vec![1]), Some(vec![])), "слова из прежнего чтения");
        rewrite(&path, text.as_bytes(), shift);
        assert_eq!(w.refresh(), Refreshed::Changed, "время изменилось на {shift} с — файл перечитан");
        assert_eq!((w.set("альфа"), w.set("браво")), (Some(vec![]), Some(vec![1])), "слова из нового чтения ({shift} с)");
    }
}

#[test]
fn a_new_size_makes_the_file_read_even_with_the_old_time() {
    let w = World::new();
    let path = w.put(&ticket(1, "альфа", ""), &[]);
    w.refresh();
    let longer = file_of(&ticket(1, "браво чарли", ""), &[], &url_of(1));
    rewrite(&path, longer.as_bytes(), 0);
    assert_eq!(w.refresh(), Refreshed::Changed, "размер другой — файл перечитан");
    assert_eq!((w.set("альфа"), w.set("браво")), (Some(vec![]), Some(vec![1])));
}

#[test]
fn a_new_file_joins_and_a_deleted_one_leaves() {
    let w = World::new();
    let first = w.put(&ticket(1, "альфа", ""), &[]);
    w.refresh();
    w.put(&ticket(2, "альфа", ""), &[]);
    let (result, told) = w.refresh_told();
    assert_eq!(result, Refreshed::Changed, "новый файл");
    assert_eq!(told.last(), Some(&Progress { read: 1, of: 1 }), "читается только новый");
    assert_eq!(w.set("альфа"), Some(vec![1, 2]));
    fs::remove_file(first).unwrap();
    let (result, told) = w.refresh_told();
    assert_eq!(result, Refreshed::Changed, "файл удалён");
    assert_eq!(told, [], "только удаление — читать нечего");
    assert_eq!(w.set("альфа"), Some(vec![2]), "удалённая заявка из указателя ушла");
}

#[test]
fn a_renamed_file_is_one_entry_with_the_new_path() {
    let w = World::new();
    let old = w.put(&ticket(1, "альфа", ""), &[]);
    w.refresh();
    let new = "tickets/2026-11/1 — новое имя.md";
    fs::create_dir_all(w.base.path(new).parent().unwrap()).unwrap();
    fs::rename(old, w.base.path(new)).unwrap();
    assert_eq!(w.refresh(), Refreshed::Changed, "файл переименован");
    let files = w.find("альфа").map(|f| (f.total, f.hits.into_iter().map(|h| h.file).collect::<Vec<_>>()));
    assert_eq!(files, Some((1, vec![new.to_string()])), "одна запись, с новым путём");
}

// ---------- 4: чужие и негодные файлы ----------

#[test]
fn a_file_without_our_properties_is_found_by_nothing_and_is_not_read_again() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    let ours = file_of(&ticket(2, "альфа", ""), &[], &url_of(2));
    w.base.put(&rel(2), ours.replace("source: intraservice", "source: другое").as_bytes());
    let ours = file_of(&ticket(3, "альфа", ""), &[], &url_of(3));
    w.base.put(&rel(3), ours.replace("\nid: 3\n", "\n").as_bytes());
    w.base.put(&rel(4), "альфа: заметка человека\n".as_bytes());
    for (file, id) in [(5, "-5"), (6, "0")] {
        let ours = file_of(&ticket(file, "альфа", ""), &[], &url_of(file));
        w.base.put(&rel(file), ours.replace(&format!("\nid: {file}\n"), &format!("\nid: {id}\n")).as_bytes());
    }
    w.refresh();
    assert_eq!(w.set("альфа"), Some(vec![1]), "нет source или id (или он не номер) — не заявка");
    let by_number = index::find(&w.base.0, &w.index(), "", Some(2), 10).map(|f| f.total);
    assert_eq!(by_number, Some(0), "и по номеру чужой файл не находится");
    age_index(&w);
    let before = w.snapshot();
    let (result, told) = w.refresh_told();
    assert_eq!((result, told), (Refreshed::Same, vec![]), "чужие файлы не перечитываются каждый раз");
    assert!(w.snapshot() == before, "указатель не переписан");
}

#[test]
fn one_bad_file_does_not_stop_the_rest() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    w.put(&ticket(9, "альфа", ""), &[]);
    // не UTF-8
    let mut bytes = file_of(&ticket(3, "браво", ""), &[], &url_of(3)).into_bytes();
    bytes.extend([0xFF, 0xFE, 0xC0]);
    w.base.put(&rel(3), &bytes);
    // больше, чем читает `export::read::text`
    let mut big = file_of(&ticket(4, "браво", ""), &[], &url_of(4));
    big.push_str(&"чарли ".repeat(500_000));
    w.base.put(&rel(4), big.as_bytes());
    // не открывается
    #[cfg(unix)]
    std::os::unix::fs::symlink(w.base.path("нет такого"), w.base.path(&rel(5))).unwrap();
    assert_eq!(w.refresh(), Refreshed::Changed, "негодный файл — не отказ всего чтения");
    assert_eq!(w.set("альфа"), Some(vec![1, 9]), "остальные заявки в указателе");
    assert_eq!(w.set("чарли"), Some(vec![]), "слишком большой файл не читается");
}

/// Сетевая папка моргнула, антивирус держит файл: прочтётся в следующий раз, а не «чужой навсегда». Ход чтения говорится между
/// партиями — тогда файл второй партии и пропадает; вернулся он с тем же временем и размером.
#[test]
fn a_file_that_could_not_be_read_this_time_is_read_the_next_time() {
    let w = World::new();
    (1001..=1250).for_each(|id| drop(w.put(&ticket(id, "альфа", ""), &[])));
    let (file, away) = (w.base.path(&rel(1250)), w.data.path("унесли"));
    let result = index::refresh(&w.base.0, &w.index(), &mut |_| drop(fs::rename(&file, &away)), &|| false);
    assert_eq!(result, Refreshed::Changed);
    assert!(!file.exists() && away.is_file(), "проверка сама: файла при чтении не было");
    assert_eq!(w.find("альфа").map(|f| f.total), Some(249), "остальные — в указателе");
    fs::rename(&away, &file).unwrap();
    assert_eq!(w.refresh(), Refreshed::Changed, "непрочитанный читается снова");
    assert_eq!(w.find("альфа").map(|f| (f.total, f.hits[0].id)), Some((250, 1250)), "и находится");
    assert_eq!(w.refresh(), Refreshed::Same, "а потом — как все");
}

/// После слияния git у заявки бывает два файла (переименовали на двух компьютерах; закрыли снова в другом месяце): заявка одна.
#[test]
fn two_files_of_one_ticket_are_one_ticket() {
    let w = World::new();
    for (path, title) in [("tickets/2026-10/7 — старое.md", "альфа старая"), ("tickets/2026-11/7 — новое.md", "альфа новая")]
    {
        w.base.put(path, file_of(&ticket(7, title, ""), &[], &url_of(7)).as_bytes());
    }
    w.put(&ticket(5, "альфа", ""), &[]);
    w.refresh();
    let found = w.find("альфа").unwrap();
    assert_eq!((found.total, found.hits.len()), (2, 2), "{:?}", found.hits);
    let files: Vec<_> = found.hits.iter().map(|h| h.file.as_str()).collect();
    assert_eq!(files, ["tickets/2026-11/7 — новое.md", "tickets/2026-10/5.md"], "из двух — последний по порядку месяцев");
    assert_eq!(w.find("старая").map(|f| f.total), Some(0), "слов прежнего файла в заявке больше нет");
}

/// Программу закрыли посреди чтения базы: недописанный указатель — десятки мегабайт — рядом не остаётся навсегда.
#[test]
fn an_unfinished_index_of_a_closed_program_is_swept() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    w.refresh();
    let old = SystemTime::now() - std::time::Duration::from_secs(3600);
    for (name, stays) in [("base-index.tsv.1a2b.tmp", false), ("tickets.json.1a2b.tmp", true), ("base-index.tsv.заметка.tmp", true)]
    {
        let path = w.data.put(name, b"x");
        set_modified(&path, old);
        let fresh = w.data.put("base-index.tsv.2b3c.tmp", b"x");
        assert_eq!(w.refresh(), Refreshed::Same);
        assert_eq!(path.exists(), stays, "{name}");
        assert!(fresh.exists(), "свежий — чей-то, что пишется сейчас");
    }
}

/// Сетевой диск не подключён: базы не «нет» — о ней ничего не известно, и прежний указатель остаётся.
#[test]
fn in_a_git_repository_the_index_goes_into_its_gitignore_once_and_first() {
    // программа лежит в самой базе, а базу раз в минуту отправляет плагин: десятки мегабайт указателя — не для GitHub
    let w = World::new();
    fs::create_dir(w.data.path(".git")).unwrap();
    fs::write(w.data.path(".gitignore"), "settings.json\n").unwrap();
    w.put(&ticket(1, "альфа", ""), &[]);
    let ignored = || fs::read_to_string(w.data.path(".gitignore")).unwrap();
    let mut before_the_file = None;
    index::refresh(
        &w.base.0,
        &w.index(),
        &mut |_| before_the_file = before_the_file.take().or(Some((ignored(), w.index().exists()))),
        &|| false,
    );
    assert_eq!(before_the_file, Some(("settings.json\nbase-index.tsv*\n".into(), false)), "строка — раньше самого файла");
    w.refresh();
    assert_eq!(ignored(), "settings.json\nbase-index.tsv*\n", "второй раз не дописана");
}

#[test]
fn outside_git_no_gitignore_appears() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    w.refresh();
    assert!(w.index().exists() && !w.data.path(".gitignore").exists());
}

#[test]
fn an_unreachable_folder_is_a_failure_and_not_a_missing_base() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    w.refresh();
    let before = w.snapshot();
    let away = PathBuf::from(format!("{}\0нет диска", w.base.0.display()));
    let result = index::refresh(&away, &w.index(), &mut |_| {}, &|| false);
    assert_eq!(result, Refreshed::Failed("папка недоступна".into()));
    assert!(w.snapshot() == before, "указатель цел");
}

#[test]
fn without_the_tickets_folder_there_is_no_base() {
    let w = World::new();
    w.base.put("заметка.md", b"x");
    assert_eq!(w.refresh(), Refreshed::NoBase);
    assert_eq!(w.find("альфа"), None, "указателя нет");
}

#[test]
fn an_empty_base_has_an_index_that_finds_nothing() {
    let w = World::new();
    assert_eq!(w.find("альфа"), None, "до первого чтения указателя нет");
    fs::create_dir_all(w.base.path("tickets")).unwrap();
    w.refresh();
    assert_eq!(w.find("альфа"), Some(Answer::default()), "база пуста — указатель есть, не найдено ничего");
}

// ---------- 5: чужой и испорченный указатель ----------

fn three() -> World {
    let w = World::new();
    for id in 1..=3 {
        w.put(&ticket(id, "альфа", "описание заявки"), &[]);
    }
    w.refresh();
    w
}

#[test]
fn the_index_of_another_folder_is_built_again() {
    let w = three();
    // другая база: те же пути, размеры и времена, другие слова
    let other = Tmp::new();
    for id in 1..=3 {
        let from = w.base.path(&rel(id));
        let text = fs::read_to_string(&from).unwrap().replace("альфа", "браво");
        let to = other.put(&rel(id), text.as_bytes());
        set_modified(&to, modified(&from));
    }
    assert_eq!(index::find(&other.0, &w.index(), "альфа", None, 10), None, "указатель чужой папки — указателя нет");
    assert_eq!(index::refresh(&other.0, &w.index(), &mut |_| {}, &|| false), Refreshed::Changed, "собран заново");
    let total = |line| index::find(&other.0, &w.index(), line, None, 10).map(|f| f.total);
    assert_eq!((total("альфа"), total("браво")), (Some(0), Some(3)), "слова из файлов новой папки");
    assert_eq!(w.find("альфа"), None, "для прежней папки этот указатель теперь чужой");
}

/// Испортить указатель, проверить, что его нет (если `gone`), и что после обновления всё на месте.
fn rebuilt_after(what: &str, gone: bool, spoil: impl Fn(&[u8]) -> Vec<u8>) {
    let w = three();
    let good = fs::read(w.index()).unwrap_or_default();
    assert!(!good.is_empty(), "указатель записан ({what})");
    fs::write(w.index(), spoil(&good)).unwrap();
    let found = w.find("альфа");
    if gone {
        assert_eq!(found, None, "{what}: это не указатель");
    }
    assert_eq!(w.refresh(), Refreshed::Changed, "{what}: собран заново");
    assert_eq!(w.set("альфа"), Some(vec![1, 2, 3]), "{what}: после обновления всё на месте");
}

/// Конец первой строки (вместе с переводом).
fn first_line(bytes: &[u8]) -> usize {
    bytes.iter().position(|&b| b == b'\n').map_or(bytes.len(), |i| i + 1)
}

/// Начало последней строки.
fn last_line(bytes: &[u8]) -> usize {
    let body = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    body.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1)
}

#[test]
fn an_empty_index_file_is_built_again() {
    rebuilt_after("пустой файл", true, |_| Vec::new());
}

#[test]
fn garbage_instead_of_the_index_is_built_again() {
    rebuilt_after("мусор не в UTF-8", true, |_| vec![0xFF, 0x00, 0xC0, b'\n', 0x80, b'\t', 0xFE]);
    rebuilt_after("чужой текст", true, |_| "это не указатель\nи это тоже\n".as_bytes().to_vec());
}

#[test]
fn an_index_with_another_first_line_is_built_again() {
    rebuilt_after("первая строка не наша", true, |good| {
        let mut bytes = "base-index\t999999\n".as_bytes().to_vec();
        bytes.extend(&good[first_line(good)..]);
        bytes
    });
    // та же папка, а строки писала другая версия программы: в них другое
    rebuilt_after("другая версия", true, |good| {
        let head = std::str::from_utf8(&good[..first_line(good)]).unwrap();
        let fields: Vec<&str> = head.split('\t').collect();
        let version: u32 = fields[1].parse().expect("проверка сама: второе поле — версия");
        let mut bytes = format!("{}\t{}\t{}", fields[0], version + 1, fields[2..].join("\t")).into_bytes();
        bytes.extend(&good[first_line(good)..]);
        bytes
    });
}

#[test]
fn a_truncated_index_is_built_again() {
    rebuilt_after("обрезан пополам", true, |good| good[..good.len() / 2].to_vec());
    rebuilt_after("без последней строки", true, |good| good[..last_line(good)].to_vec());
    rebuilt_after("одна первая строка", true, |good| good[..first_line(good)].to_vec());
}

#[test]
fn an_index_with_a_broken_line_is_built_again() {
    rebuilt_after("строка посередине испорчена", false, |good| {
        let start = first_line(good);
        let end = start + first_line(&good[start..]);
        [&good[..start], "мусор\n".as_bytes(), &good[end..]].concat()
    });
}

// ---------- 6: ход, остановка, неудачная запись ----------

#[test]
fn progress_is_told_at_least_every_two_hundred_files_and_at_the_end() {
    let w = World::new();
    for id in 1..=450 {
        w.put(&ticket(id, "альфа", ""), &[]);
    }
    let (_, told) = w.refresh_told();
    assert_eq!(told.last(), Some(&Progress { read: 450, of: 450 }), "в конце прочитано всё");
    assert!(told.iter().all(|p| p.of == 450), "всего читать 450: {told:?}");
    let mut was = 0;
    for p in &told {
        assert!(p.read >= was && p.read - was <= 200, "шаг не больше 200 и не назад: {told:?}");
        was = p.read;
    }
    // меняются три файла — читать только их
    for id in 1..=3 {
        w.put(&ticket(id, "браво подлиннее", ""), &[]);
    }
    let (_, told) = w.refresh_told();
    assert_eq!(told.last(), Some(&Progress { read: 3, of: 3 }));
    assert!(told.iter().all(|p| p.of == 3), "всего читать 3: {told:?}");
}

/// Обновить, остановив после первого сообщения о ходе.
fn refresh_and_stop(w: &World) -> Refreshed {
    let stop = Cell::new(false);
    let seen = RefCell::new(Vec::new());
    index::refresh(
        &w.base.0,
        &w.index(),
        &mut |p| {
            seen.borrow_mut().push(p);
            stop.set(true);
        },
        &|| stop.get(),
    )
}

#[test]
fn stopped_in_the_middle_keeps_the_old_index() {
    let w = World::new();
    w.put(&ticket(1000, "браво", ""), &[]);
    w.refresh();
    for id in 1..=450 {
        w.put(&ticket(id, "альфа", ""), &[]);
    }
    let before = w.snapshot();
    assert_eq!(refresh_and_stop(&w), Refreshed::Stopped);
    assert!(before.is_some() && w.snapshot() == before, "прежний указатель не тронут");
    assert_eq!((w.set("браво"), w.set("альфа")), (Some(vec![1000]), Some(vec![])), "отвечает как раньше");
}

#[test]
fn stopped_during_the_first_reading_leaves_no_index() {
    let w = World::new();
    for id in 1..=450 {
        w.put(&ticket(id, "альфа", ""), &[]);
    }
    assert_eq!(refresh_and_stop(&w), Refreshed::Stopped);
    assert_eq!(w.find("альфа"), None, "половина базы за указатель не выдаётся");
}

/// Имя в 250 байт читается и пишется напрямую, а временный файл рядом («имя.xxxx.tmp») уже не создать.
#[cfg(unix)]
#[test]
fn a_failed_write_keeps_the_old_index() {
    let w = three();
    let long = w.data.path(&"i".repeat(250));
    fs::write(&long, fs::read(w.index()).unwrap_or_default()).unwrap();
    w.put(&ticket(4, "альфа", ""), &[]);
    let before = fs::read(&long).unwrap();
    let result = index::refresh(&w.base.0, &long, &mut |_| {}, &|| false);
    assert!(matches!(result, Refreshed::Failed(_)), "запись не через временный файл или ошибка не сказана: {result:?}");
    assert_eq!(fs::read(&long).unwrap(), before, "прежний указатель цел");
    let total = index::find(&w.base.0, &long, "альфа", None, 10).map(|f| f.total);
    assert_eq!(total, Some(3), "и отвечает как раньше");
}

#[test]
fn an_index_that_cannot_be_written_is_a_failure() {
    let w = World::new();
    w.put(&ticket(1, "альфа", ""), &[]);
    fs::create_dir_all(w.index()).unwrap();
    let result = w.refresh();
    assert!(matches!(result, Refreshed::Failed(_)), "на месте указателя папка: {result:?}");
}

// ---------- 7, 9: слова ----------

/// Прогнать таблицу «строка → номера» и назвать все строки, что разошлись.
fn table(w: &World, rows: &[(&str, &[i32])]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|(line, expected)| {
            let got = w.set(line);
            (got.as_deref() != Some(*expected)).then(|| format!("«{line}»: ждали {expected:?}, нашли {got:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "разошлись строки:\n{}", wrong.join("\n"));
}

#[test]
fn words_are_compared_by_stems_from_their_beginnings_and_all_are_required() {
    let w = World::new();
    for (id, title, text) in [
        (1, "Пользователи печатали", ""),
        (2, "Заменить картридж", ""),
        (3, "Очередь принтера", "бумага застряла"),
        (4, "Ошибка экспорт", ""),
        (5, "Занят порт", ""),
        (6, "Учётная запись", ""),
        (7, "Учетка", ""),
        (8, "Обновить 1С", ""),
        (9, "Обновить 1C", ""),
        (10, "Принтер без бумаги", "тонер"),
    ] {
        w.put(&ticket(id, title, text), &[]);
    }
    w.refresh();
    table(
        &w,
        &[
            ("печатает", &[1]),
            ("карт", &[2]),
            ("принт", &[3, 10]),
            ("порт", &[5]),
            ("экспорт", &[4]),
            ("принтер бумага", &[3, 10]),
            ("принтер тонер", &[10]),
            ("принтер картридж", &[]),
            ("принтер не в х", &[3, 10]),
            ("не в", &[]),
            ("х", &[]),
            ("", &[]),
            ("ПРИНТЕР", &[3, 10]),
            ("учетная", &[6]),
            ("учётка", &[7]),
            // латинская C и русская С
            ("1C", &[8, 9]),
            ("1С", &[8, 9]),
        ],
    );
}

#[test]
fn addresses_versions_and_inventory_numbers_are_found_as_typed() {
    let w = World::new();
    for (id, text) in [
        (1, "сервер (10.0.0.15), не отвечает"),
        (2, "сервер 10.0.0.2"),
        (3, "сервер 110.0.0.15"),
        (4, "монитор INV-00123."),
        (5, "монитор INV-00456"),
        (6, "узел srv-01 завис"),
        (7, "узел srv-02 завис"),
        (8, "клиент 8.3.25.1374"),
        (9, "клиент 8.3.24.1548"),
        (10, "принтер HP LaserJet 1020"),
        (11, "бухгалтерия, база 1С"),
        (12, "принтер HP LaserJet 1022"),
    ] {
        w.put(&ticket(id, "заявка", text), &[]);
    }
    w.refresh();
    table(
        &w,
        &[
            ("10.0.0.15", &[1]),
            ("10.0.0.1", &[1]),
            ("10.0.0.2", &[2]),
            ("110.0.0.15", &[3]),
            ("10.0.0.3", &[]),
            ("INV-00123", &[4]),
            ("inv-00456", &[5]),
            ("srv-01", &[6]),
            ("srv-02", &[7]),
            ("srv-03", &[]),
            ("8.3.25.1374", &[8]),
            ("8.3.24", &[9]),
            ("сервер 10.0.0.15", &[1]),
            ("монитор 10.0.0.15", &[]),
            ("hp-1020", &[10]),
            ("1с-бухгалтерия", &[11]),
        ],
    );
}

/// Латиница и цифры вместе пишутся одинаково на любой раскладке («НР1020»), но набрать могут и одно начало — «hp».
#[test]
fn the_latin_beginning_of_a_model_is_found() {
    let w = World::new();
    for (id, text) in [
        (1, "Не печатает HP1020"),
        (2, "обновление KB5034441"),
        (3, "сканер на COM3"),
        (4, "квартальный отчёт"),
        (5, "сомнения бухгалтера"),
        (6, "печатает НР1020 кириллицей"),
    ] {
        w.put(&ticket(id, text, ""), &[]);
    }
    w.refresh();
    table(
        &w,
        &[
            ("hp", &[1]),
            ("hp печатает", &[1]),
            ("HP10", &[1, 6]),
            ("нр1020", &[1, 6]),
            ("kb", &[2]),
            ("KB5034441", &[2]),
            ("com", &[3]),
            ("сом", &[3, 5]),
        ],
    );
}

/// Слова и коды через запятую, двоеточие, в скобках — всё равно все нужны.
#[test]
fn words_glued_by_signs_are_all_required() {
    let w = World::new();
    for (id, text) in [(1, "srv-01: принтер"), (2, "srv-01: сканер"), (3, "srv-02 и 10.0.0.15"), (4, "10.0.0.15, 10.0.0.16")]
    {
        w.put(&ticket(id, "заявка", text), &[]);
    }
    w.refresh();
    table(
        &w,
        &[
            ("srv-01,принтер", &[1]),
            ("srv-01:принтер", &[1]),
            ("(srv-01)", &[1, 2]),
            ("srv-01,srv-02", &[]),
            ("srv-02,10.0.0.15", &[3]),
            ("10.0.0.15,10.0.0.16", &[4]),
        ],
    );
}

/// Слово ищется, пока его набирают: с третьей буквы и до последней группа не пропадает. Слова — из эталона основ, по два десятка в заявке.
#[test]
fn a_word_is_found_by_each_of_its_beginnings() {
    let w = World::new();
    let all: Vec<&str> = include_str!("golden/stems.tsv")
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(word, _)| word)
        .filter(|word| !words(word).is_empty()) // «здравствуйте», «день» не ищутся вовсе — и начало их тоже
        .collect();
    assert!(all.len() > 750, "эталон прочитан: {}", all.len());
    let tickets: Vec<&[&str]> = all.chunks(20).collect();
    for (i, some) in tickets.iter().enumerate() {
        w.put(&ticket(i as i32 + 1, "заявка", &some.join(" ")), &[]);
    }
    w.refresh();
    let mut lost = Vec::new();
    for (i, word) in tickets.iter().enumerate().flat_map(|(i, some)| some.iter().map(move |w| (i, w))) {
        let letters: Vec<char> = word.chars().collect();
        for n in 3..=letters.len() {
            let typed: String = letters[..n].iter().collect();
            // пустое слово («при» от «принтер») не ищется вовсе
            let found = index::find(&w.base.0, &w.index(), &typed, None, 100).unwrap();
            if found.total > 0 && found.hits.iter().all(|h| h.id != i as i32 + 1) || found.total == 0 && !words(&typed).is_empty() {
                lost.push(format!("«{typed}» от «{word}»"));
            }
        }
    }
    assert!(lost.is_empty(), "не нашлись {}: {:?}", lost.len(), &lost[..lost.len().min(30)]);
}

/// Имена серверов стоят внутри путей: «\\srv-01\Бухгалтерия» — ищут и сервер, и начало пути, и путь целиком, как скопировали.
#[test]
fn a_code_inside_a_path_or_a_link_is_found() {
    let w = World::new();
    for (id, text) in [
        (1, r"папка \\srv-01\Бухгалтерия\Отчётность\Квартальные_отчеты\Архив_за_прошлые_годы\2026 не открывается"),
        (2, r"диск \\10.0.0.15\Обмен"),
        (3, r"образ на \\dc\srv-02\образы"),
        (4, "страница https://portal.example/wiki/kb-0042/print"),
        (5, "акт 1941/2"),
        (6, "акт 1941, лист 2"),
        (7, "подсеть 192.168.0.0/24"),
        (8, "маска 24 у 192.168.0.0"),
    ] {
        w.put(&ticket(id, "заявка", text), &[]);
    }
    w.refresh();
    table(
        &w,
        &[
            ("srv-01", &[1]),
            (r"\\srv-01", &[1]),
            (r"\\srv-01\бухгалтерия", &[1]),
            (r"\\srv-01\Бухгалтерия\Отчётность\Квартальные_отчеты\Архив_за_прошлые_годы\2026", &[1]),
            (r"srv-01\отчётность", &[1]),
            (r"srv-01\образы", &[]),
            ("10.0.0.15", &[2]),
            ("srv-02", &[3]),
            (r"srv-02\образы", &[3]),
            ("kb-0042", &[4]),
            ("1941/2", &[5]),
            ("1941", &[5, 6]),
            ("192.168.0.0/24", &[7]),
            ("192.168.0.0", &[7, 8]),
            ("24", &[]), // само по себе это не код, а как слово — слишком коротко
        ],
    );
}

// ---------- 8: где ищется ----------

#[test]
fn words_are_searched_in_the_text_of_the_ticket_people_service_and_company() {
    let w = World::new();
    let found = Found {
        creator: Some("Инициаторов Пётр".into()),
        executors: Some("Мастеров Иван, Второв Олег".into()),
        extra: Some(Extra { service: Some("Телефония".into()), company: Some("Ромашка".into()), ..Extra::default() }),
        ..ticket(1, "заголовок", "кофеварка <b>сломалась</b>")
    };
    let answer = Event {
        status: "Выполнена".into(), is_final: true, ..comment("Техников Семён", "заменили предохранитель")
    };
    let note = Event { is_public: Some(false), ..comment("Внутренних Олег", "проверить удлинитель") };
    w.put(&found, &[answer, note]);
    w.refresh();
    table(
        &w,
        &[
            ("заголовок", &[1]),
            ("кофеварка", &[1]),
            ("сломалась", &[1]),
            ("предохранитель", &[1]),
            ("удлинитель", &[1]),
            ("Техников", &[1]),
            ("Инициаторов", &[1]),
            ("Мастеров", &[1]),
            ("Второв", &[1]),
            ("телефония", &[1]),
            ("ромашка", &[1]),
        ],
    );
}

#[test]
fn the_markup_of_the_export_is_not_searched() {
    let w = World::new();
    let found = Found {
        status: "Зависла".into(),
        creator: Some("Петров".into()),
        executors: Some("Сидоров".into()),
        executor_group: Some("Бригада".into()),
        changed: Some(day("2026-10-03")),
        extra: Some(Extra { service: Some("Телефония".into()), task_type: Some("Инцидент".into()), ..Extra::default() }),
        ..ticket(1, "кофеварка", "")
    };
    let note =
        Event { is_public: Some(false), status: "Выполнена".into(), ..comment("Техников", "a<b сделано $=1") };
    w.put(&found, &[note]);
    w.refresh();
    let lines = [
        // названия свойств и сами свойства
        "title",
        "status",
        "source",
        "intraservice",
        "revision",
        "format",
        "exported",
        "comments_internal",
        "https",
        "example",
        // слова шапки и разделов
        "статус",
        "создана",
        "изменена",
        "инициатор",
        "исполнители",
        "группа",
        "сервис",
        "ссылка",
        "описание",
        "описания",
        "переписка",
        "внутренний",
        // замены, что делает выгрузка («<» — «&lt;»)
        "lt",
        // не из перечисленного в карте: статус, тип, группа
        "зависла",
        "инцидент",
        "бригада",
    ];
    let rows: Vec<(&str, &[i32])> = [("кофеварка", &[1][..])].into_iter().chain(lines.map(|l| (l, &[][..]))).collect();
    table(&w, &rows);
}

// ---------- 10: порядок ----------

/// Заявка с датой закрытия.
fn closed(id: i32, title: &str, text: &str, when: &str) -> Found {
    Found { extra: Some(Extra { closed: Some(day(when)), ..Extra::default() }), ..ticket(id, title, text) }
}

#[test]
fn more_words_in_the_title_come_first_whatever_the_date() {
    let w = World::new();
    w.put(&closed(1, "альфа браво", "", "2026-01-01"), &[]);
    w.put(&closed(2, "альфа", "браво", "2026-05-05"), &[]);
    w.put(&closed(3, "прочее", "альфа браво", "2026-09-09"), &[]);
    // повтор одного слова в теме — всё то же одно слово строки
    w.put(&closed(4, "альфа альфа альфа", "браво", "2026-04-04"), &[]);
    w.refresh();
    assert_eq!(w.ids("альфа браво"), Some(vec![1, 2, 4, 3]));
}

#[test]
fn then_the_newer_one_then_the_greater_number() {
    let w = World::new();
    let with = |id, closed: Option<&str>, resolved: Option<&str>, changed: Option<&str>, created: &str| {
        let found = Found {
            changed: changed.map(day),
            created: Some(day(created)),
            extra: Some(Extra { closed: closed.map(day), resolved: resolved.map(day), ..Extra::default() }),
            ..ticket(id, "альфа", "")
        };
        w.put(&found, &[]);
    };
    // закрыта раньше всех, хоть и менялась позже всех
    with(50, Some("2026-02-01"), None, Some("2026-12-01"), "2026-01-01");
    with(10, None, Some("2026-03-01"), None, "2026-01-01");
    with(20, None, None, Some("2026-04-01"), "2026-01-01");
    with(30, None, None, None, "2026-05-01");
    with(7, Some("2026-06-01"), None, None, "2026-01-01");
    with(8, Some("2026-06-01"), None, None, "2026-01-01");
    w.refresh();
    assert_eq!(w.ids("альфа"), Some(vec![8, 7, 30, 20, 10, 50]));
}

#[test]
fn the_number_comes_first_and_once_and_the_total_counts_all_beyond_the_limit() {
    let w = World::new();
    w.put(&closed(700100, "альфа", "", "2026-03-01"), &[]);
    w.put(&closed(700200, "альфа", "", "2026-02-01"), &[]);
    w.put(&closed(700300, "браво", "", "2026-01-01"), &[]);
    w.put(&closed(700400, "альфа", "см. заявку 700300", "2026-04-01"), &[]);
    w.refresh();
    let ask = |line: &str, number, limit| {
        index::find(&w.base.0, &w.index(), line, number, limit).map(|f| (f.total, f.hits.iter().map(|h| h.id).collect::<Vec<_>>()))
    };
    assert_eq!(ask("альфа", None, 2), Some((3, vec![700400, 700100])), "всего три, отдано два");
    assert_eq!(ask("альфа", Some(700200), 10), Some((3, vec![700200, 700400, 700100])), "номер первым и один раз");
    assert_eq!(ask("альфа", Some(700300), 10), Some((4, vec![700300, 700400, 700100, 700200])), "номер — какими бы ни были слова");
    assert_eq!(ask("альфа", Some(700300), 2), Some((4, vec![700300, 700400])), "номер входит в предел");
    assert_eq!(ask("700300", Some(700300), 10), Some((2, vec![700300, 700400])), "сама заявка, потом та, где номер назван");
    assert_eq!(ask("", Some(700200), 10), Some((1, vec![700200])), "одного номера достаточно");
    assert_eq!(ask("альфа", Some(999999), 10), Some((3, vec![700400, 700100, 700200])), "такого номера в базе нет");
}

// ---------- 11: знаки, что ломают строку указателя ----------

#[test]
fn quotes_backslashes_and_other_signs_come_back_as_they_were() {
    let w = World::new();
    let title = "Кофе \"мокка\" из C:\\new\\temp № 5 \u{1F600} <b> $=1";
    let found = Found { status: "Ждёт «ответа» \\n \"так\"".into(), ..ticket(1, title, "") };
    let url = "https://is.example/Task/View/1?a=\"b\"\\t";
    w.base.put(&rel(1), file_of(&found, &[], url).as_bytes());
    w.put(&ticket(2, "мокка", ""), &[]);
    w.refresh();
    let got = w.find("мокка").map(|f| f.hits.into_iter().find(|h| h.id == 1).map(|h| (h.title, h.status, h.url)));
    assert_eq!(got, Some(Some((title.to_string(), found.status.clone(), url.to_string()))));
    assert_eq!(w.set("мокка"), Some(vec![1, 2]));
}

#[test]
fn tabs_in_a_title_status_or_link_do_not_break_the_index() {
    let w = World::new();
    let found = Found { status: "СТАТУС".into(), ..ticket(1, "НАЗВАНИЕ", "") };
    // выгрузка пишет свойства одной строкой без табуляций — такие появляются только от правки руками
    let text = file_of(&found, &[], "ССЫЛКА")
        .replace("title: \"НАЗВАНИЕ\"", "title: \"кофе\tи\tчай\"")
        .replace("status: \"СТАТУС\"", "status: \"в\tработе\"")
        .replace("url: \"ССЫЛКА\"", "url: \"https://is.example/\ta\"");
    assert_eq!(text.matches('\t').count(), 4);
    w.base.put(&rel(1), text.as_bytes());
    w.put(&ticket(2, "чай", ""), &[]);
    w.refresh();
    let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let got = w
        .find("кофе")
        .map(|f| f.hits.iter().map(|h| (h.id, one(&h.title), one(&h.status), one(&h.url), h.file.clone())).collect::<Vec<_>>());
    let expected = (1, "кофе и чай".to_string(), "в работе".to_string(), "https://is.example/ a".to_string(), rel(1));
    assert_eq!(got, Some(vec![expected]));
    assert_eq!(w.set("чай"), Some(vec![1, 2]), "соседняя строка цела");
    assert_eq!(w.refresh(), Refreshed::Same, "указатель читается и во второй раз");
}

// ---------- 1.12.0: слова со снимков ----------

/// Всё, что нашлось, по порядку: номер и «только по снимку».
fn marked(w: &World, line: &str) -> Option<Vec<(i32, bool)>> {
    w.find(line).map(|f| f.hits.iter().map(|h| (h.id, h.by_picture)).collect())
}

/// Снимки заявки `id` из папки «2026-10», по строке на снимок.
fn pictures(w: &World, id: i32, lines: &[&str]) -> PathBuf {
    let shots: Vec<_> = lines.iter().enumerate().map(|(i, line)| shot(i as i32 + 1, &[line])).collect();
    put_texts(&w.base.0, "2026-10", id, &shots)
}

#[test]
fn a_word_written_only_on_a_screenshot_finds_the_ticket() {
    let w = World::new();
    w.put(&ticket(1, "заявка", "не работает кофеварка"), &[]);
    w.put(&ticket(2, "заявка", "не работает чайник"), &[]);
    pictures(&w, 1, &["Нет доступа к родителю", "сервер 10.0.0.15"]);
    w.refresh();
    assert_eq!(marked(&w, "родитель"), Some(vec![(1, true)]), "слово есть только на снимке");
    assert_eq!(marked(&w, "родите"), Some(vec![(1, true)]), "набранное наполовину");
    assert_eq!(marked(&w, "10.0.0.15"), Some(vec![(1, true)]), "адрес на втором снимке");
    assert_eq!(marked(&w, "кофеварка родителя"), Some(vec![(1, true)]), "одно слово в тексте, другое на снимке");
    assert_eq!(marked(&w, "доступа 10.0.0.15"), Some(vec![(1, true)]), "слова на разных снимках");
    assert_eq!(marked(&w, "родитель чайник"), Some(vec![]), "все слова — в одной заявке");
    assert_eq!(marked(&w, "кофеварка"), Some(vec![(1, false)]), "своим текстом нашлась и без снимков");
}

#[test]
fn a_ticket_found_without_its_pictures_is_not_marked() {
    let w = World::new();
    w.put(&ticket(1, "квитанция", ""), &[]);
    w.put(&ticket(2, "заявка", "квитанция"), &[comment("Иванов Иван", "пропала")]);
    w.put(&ticket(3, "заявка", ""), &[]);
    for id in 1..=3 {
        pictures(&w, id, &["квитанция пропала"]);
    }
    w.refresh();
    let got = w.find("квитанция").map(|f| {
        let mut all: Vec<(i32, bool)> = f.hits.iter().map(|h| (h.id, h.by_picture)).collect();
        all.sort_unstable();
        all
    });
    assert_eq!(got, Some(vec![(1, false), (2, false), (3, true)]), "пометка — только без своего слова");
    let asked = index::find(&w.base.0, &w.index(), "квитанция", Some(3), 10).map(|f| (f.hits[0].id, f.hits[0].by_picture));
    assert_eq!(asked, Some((3, false)), "спрошенная по номеру нашлась бы и без снимков");
}

#[test]
fn finds_by_the_own_text_stand_before_finds_by_pictures() {
    let w = World::new();
    // своим текстом — старые; только по снимку — новее и с большими номерами
    w.put(&closed(1, "заявка", "альфа браво", "2026-01-01"), &[]);
    w.put(&closed(2, "заявка", "альфа браво", "2026-02-01"), &[]);
    w.put(&closed(3, "альфа", "", "2025-01-01"), &[]);
    w.put(&closed(4, "заявка", "альфа", "2026-05-05"), &[]);
    w.put(&closed(5, "заявка", "альфа", "2026-05-05"), &[]);
    w.put(&closed(6, "заявка", "", "2026-09-09"), &[]);
    pictures(&w, 3, &["браво"]);
    pictures(&w, 4, &["браво"]);
    pictures(&w, 5, &["браво"]);
    pictures(&w, 6, &["альфа браво"]);
    w.refresh();
    // сперва слова в названии (3), потом свой текст (2, 1), потом по снимкам: новее, больший номер
    let expected = vec![(3, true), (2, false), (1, false), (6, true), (5, true), (4, true)];
    assert_eq!(marked(&w, "альфа браво"), Some(expected));
    let cut =
        index::find(&w.base.0, &w.index(), "альфа браво", None, 3).map(|f| (f.total, f.hits.iter().map(|h| h.id).collect::<Vec<_>>()));
    assert_eq!(cut, Some((6, vec![3, 2, 1])), "снимки не выталкивают настоящие находки за предел; всего — все");
    let asked = index::find(&w.base.0, &w.index(), "альфа браво", Some(4), 3).map(|f| f.hits.iter().map(|h| h.id).collect::<Vec<_>>());
    assert_eq!(asked, Some(vec![4, 3, 2]), "спрошенный номер — первым");
}

/// Три заявки; указатель собран.
fn three_for_pictures() -> World {
    let w = World::new();
    for id in 1..=3 {
        w.put(&ticket(id, "заявка", "кофеварка"), &[]);
    }
    w.refresh();
    w
}

#[test]
fn a_new_texts_file_makes_only_its_ticket_read_again() {
    let w = three_for_pictures();
    pictures(&w, 2, &["квитанция"]);
    let (result, told) = w.refresh_told();
    assert_eq!(result, Refreshed::Changed, "появился только файл со снимками");
    assert_eq!(told.last(), Some(&Progress { read: 1, of: 1 }), "читается только эта заявка");
    assert_eq!(marked(&w, "квитанция"), Some(vec![(2, true)]));
}

#[test]
fn a_changed_texts_file_makes_its_ticket_read_again() {
    for (word, shift) in [("квитанция подлиннее", 0), ("накладная", 10)] {
        let w = three_for_pictures();
        let path = pictures(&w, 2, &["квитанция"]);
        w.refresh();
        assert_eq!(marked(&w, "квитанция"), Some(vec![(2, true)]), "проверка сама: прочитано");
        // «квитанция» и «накладная» — одной длины: во втором случае меняется только время
        rewrite(&path, texts_of("2026-10", 2, &[shot(1, &[word])]).as_bytes(), shift);
        let (result, told) = w.refresh_told();
        assert_eq!(result, Refreshed::Changed, "«{word}»: переписан только файл со снимками");
        assert_eq!(told.last(), Some(&Progress { read: 1, of: 1 }), "«{word}»: читается только эта заявка");
        assert_eq!(marked(&w, word), Some(vec![(2, true)]), "«{word}»: новые слова");
    }
}

#[test]
fn a_texts_file_that_is_gone_takes_its_words_away() {
    let w = three_for_pictures();
    let path = pictures(&w, 2, &["квитанция"]);
    w.refresh();
    assert_eq!(marked(&w, "квитанция"), Some(vec![(2, true)]), "пока файл есть — находится");
    fs::remove_file(path).unwrap();
    let (result, told) = w.refresh_told();
    assert_eq!(result, Refreshed::Changed, "файл со снимками удалён");
    assert_eq!(told.last(), Some(&Progress { read: 1, of: 1 }), "заявка прочитана заново, остальные — нет");
    assert_eq!(marked(&w, "квитанция"), Some(vec![]));
    assert_eq!(w.set("кофеварка"), Some(vec![1, 2, 3]), "сами заявки на месте");
}

#[test]
fn with_pictures_and_nothing_new_nothing_is_read_or_written() {
    let w = three_for_pictures();
    pictures(&w, 2, &["квитанция"]);
    w.refresh();
    assert_eq!(marked(&w, "квитанция"), Some(vec![(2, true)]), "проверка сама: снимки в указателе");
    age_index(&w);
    let before = w.snapshot();
    let (result, told) = w.refresh_told();
    assert_eq!((result, told), (Refreshed::Same, vec![]), "в базе ничего не менялось");
    assert!(w.snapshot() == before, "указатель не переписан");
}

#[test]
fn a_changed_ticket_file_keeps_the_words_of_its_pictures() {
    let w = three_for_pictures();
    pictures(&w, 2, &["квитанция"]);
    w.refresh();
    w.put(&ticket(2, "заявка", "кофемолка подлиннее"), &[]);
    w.refresh();
    assert_eq!(marked(&w, "кофемолка квитанция"), Some(vec![(2, true)]), "новый текст и прежние снимки");
}

#[test]
fn an_index_of_version_1_is_built_once_again() {
    let w = three_for_pictures();
    pictures(&w, 2, &["квитанция"]);
    w.refresh();
    let good = fs::read(w.index()).unwrap();
    let head = std::str::from_utf8(&good[..first_line(&good)]).unwrap();
    let fields: Vec<&str> = head.split('\t').collect();
    // 1 — версия указателя программы 1.8.0–1.11.0
    let mut old = format!("{}\t1\t{}", fields[0], fields[2..].join("\t")).into_bytes();
    old.extend(&good[first_line(&good)..]);
    fs::write(w.index(), old).unwrap();
    assert_eq!(w.find("кофеварка"), None, "указатель прежней версии — как «указателя нет»");
    let (result, told) = w.refresh_told();
    assert_eq!(result, Refreshed::Changed, "собран заново, без ошибки");
    assert_eq!(told.last(), Some(&Progress { read: 3, of: 3 }), "прочитаны все");
    assert_eq!(marked(&w, "квитанция"), Some(vec![(2, true)]));
    assert_eq!(w.refresh(), Refreshed::Same, "и только один раз");
}

#[test]
fn a_texts_file_that_is_not_ours_or_broken_changes_nothing() {
    let w = World::new();
    for id in 1..=5 {
        w.put(&ticket(id, "заявка", ""), &[]);
    }
    pictures(&w, 1, &["квитанция"]);
    let ours = texts_of("2026-10", 2, &[shot(1, &["квитанция"])]);
    w.base.put(&texts_rel("2026-10", 2), ours.replace("source: intraservice", "source: другое").as_bytes());
    let mut bytes = texts_of("2026-10", 3, &[shot(1, &["квитанция"])]).into_bytes();
    bytes.extend([0xFF, 0xFE, 0xC0]);
    w.base.put(&texts_rel("2026-10", 3), &bytes);
    w.base.put(&texts_rel("2026-10", 4), "квитанция: заметка человека\n".as_bytes());
    let failed = ticketboard::export::texts::Shot { lines: Err("квитанция повреждена".into()), ..shot(1, &[]) };
    put_texts(&w.base.0, "2026-10", 5, &[failed, shot(2, &["накладная"])]);
    assert_eq!(w.refresh(), Refreshed::Changed, "негодный файл — не ошибка");
    assert_eq!(marked(&w, "квитанция"), Some(vec![(1, true)]), "только из своего файла; причина «не прочитан» — не слова");
    assert_eq!(marked(&w, "накладная"), Some(vec![(5, true)]), "прочитанный рядом снимок — слова");
    assert_eq!(marked(&w, "распознано"), Some(vec![]), "шапка файла — не слова снимков");
    assert_eq!(w.set("заявка"), Some(vec![1, 2, 3, 4, 5]), "сами заявки на месте");
    assert_eq!(w.refresh(), Refreshed::Same, "и не перечитываются каждый раз");
}

/// Файл текстов был при обходе, а к чтению пропал (или его держит антивирус): заявка находится своим текстом, а отметка — без него, чтобы
/// в следующий раз решать заново. Пачка — 200 файлов, поэтому пропажу устраивает ход после первой.
#[test]
fn a_texts_file_that_was_not_read_is_not_marked_as_read() {
    let w = World::new();
    for id in 1..=201 {
        w.put(&ticket(id, "заявка", ""), &[]);
    }
    // последняя по порядку путей — во второй пачке
    let id = (1..=201).max_by_key(|&id| rel(id)).unwrap();
    pictures(&w, id, &["квитанция"]);
    let gone = w.base.path(&texts_rel("2026-10", id));
    let mut told = |_: Progress| {
        let _ = std::fs::remove_file(&gone);
    };
    assert_eq!(index::refresh(&w.base.0, &w.index(), &mut told, &|| false), Refreshed::Changed);
    assert!(!gone.exists(), "проверка сама: файл пропал посреди чтения");
    assert_eq!(w.find("заявка").map(|f| f.total), Some(201), "заявка на месте");
    assert_eq!(w.refresh(), Refreshed::Same, "файла нет — и в отметке его нет");
}

#[test]
fn a_texts_file_without_a_ticket_file_changes_nothing() {
    let w = three_for_pictures();
    pictures(&w, 99, &["квитанция"]);
    assert_eq!(w.refresh(), Refreshed::Same, "заявки 99 в базе нет — в указателе ничего не изменилось");
    assert_eq!(marked(&w, "квитанция"), Some(vec![]));
    let by_number = index::find(&w.base.0, &w.index(), "", Some(99), 10).map(|f| f.total);
    assert_eq!(by_number, Some(0));
    w.put(&ticket(99, "заявка", ""), &[]);
    w.refresh();
    assert_eq!(marked(&w, "квитанция"), Some(vec![(99, true)]), "появился файл заявки — нашлась по снимку");
}

#[test]
fn the_texts_file_is_that_of_the_month_folder_of_the_ticket() {
    let w = World::new();
    w.put(&ticket(1, "заявка", ""), &[]);
    w.put(&ticket(2, "заявка", ""), &[]);
    w.base.put("tickets/без даты/3 — старая.md", file_of(&ticket(3, "заявка", ""), &[], &url_of(3)).as_bytes());
    put_texts(&w.base.0, "2026-11", 1, &[shot(1, &["квитанция"])]);
    put_texts(&w.base.0, "2026-10", 2, &[shot(1, &["квитанция"])]);
    put_texts(&w.base.0, "без даты", 3, &[shot(1, &["квитанция"])]);
    w.refresh();
    let got = w.find("квитанция").map(|f| {
        let mut ids: Vec<i32> = f.hits.iter().map(|h| h.id).collect();
        ids.sort_unstable();
        ids
    });
    assert_eq!(got, Some(vec![2, 3]), "снимки чужого месяца — не этой заявки");
}

#[test]
fn two_files_of_one_ticket_have_each_its_own_pictures() {
    let w = World::new();
    for month in ["2026-10", "2026-11"] {
        let text = file_of(&ticket(7, "заявка", ""), &[], &url_of(7));
        w.base.put(&format!("tickets/{month}/7.md"), text.as_bytes());
    }
    put_texts(&w.base.0, "2026-10", 7, &[shot(1, &["накладная"])]);
    put_texts(&w.base.0, "2026-11", 7, &[shot(1, &["квитанция"])]);
    w.refresh();
    let got = w.find("квитанция").map(|f| f.hits.iter().map(|h| (h.id, h.file.clone(), h.by_picture)).collect::<Vec<_>>());
    assert_eq!(got, Some(vec![(7, "tickets/2026-11/7.md".to_string(), true)]), "у позднего файла — свои снимки");
    assert_eq!(marked(&w, "накладная"), Some(vec![]), "заявка — по позднему файлу, снимки прежнего не в счёт");
    fs::remove_file(w.base.path("tickets/2026-11/7.md")).unwrap();
    w.refresh();
    assert_eq!(marked(&w, "накладная"), Some(vec![(7, true)]), "остался прежний файл — с его снимками");
    assert_eq!(marked(&w, "квитанция"), Some(vec![]));
}

/// Скорость на большой базе (карта 1.12.0): 20 000 заявок, у 5 000 — текст снимков. Границы с большим запасом: сборка для проверок
/// без оптимизации. Руками: `cargo test --test base_index -- --ignored --nocapture`.
#[test]
#[ignore = "25 000 файлов: запускается руками"]
fn a_big_base_with_pictures_is_built_and_searched_in_time() {
    let w = World::new();
    let pattern = file_of(&ticket(777_777, "заявка 777777", &"замена картриджа на складе ".repeat(40)), &[], &url_of(777_777));
    let pictured = texts_of("2026-10", 777_777, &[shot(1, &["окно программы квитанция 777777", &"Файл Сервис Правка ".repeat(30)])]);
    fs::create_dir_all(w.base.path("tickets/2026-10")).unwrap();
    fs::create_dir_all(w.base.path("texts/2026-10")).unwrap();
    for id in 1..=20_000 {
        fs::write(w.base.path(&rel(id)), pattern.replace("777777", &id.to_string())).unwrap();
        if id <= 5_000 {
            fs::write(w.base.path(&texts_rel("2026-10", id)), pictured.replace("777777", &id.to_string())).unwrap();
        }
    }
    let timed = |what: &str, limit: u64, act: &dyn Fn()| {
        let start = std::time::Instant::now();
        act();
        let took = start.elapsed();
        eprintln!("{what}: {took:?}");
        assert!(took < std::time::Duration::from_secs(limit), "{what}: {took:?}, граница {limit} с");
    };
    timed("первая сборка", 120, &|| assert_eq!(w.refresh(), Refreshed::Changed));
    timed("повторная проверка", 10, &|| assert_eq!(w.refresh(), Refreshed::Same));
    timed("поиск по снимкам", 5, &|| assert_eq!(w.find("квитанция").map(|f| f.total), Some(5_000)));
    timed("поиск по тексту", 5, &|| assert_eq!(w.find("картридж").map(|f| f.total), Some(20_000)));
}
