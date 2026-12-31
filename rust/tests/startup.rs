//! `tickets.json` и запуск, как у TicketBoard.exe 0.26.1 (`TicketStore.Load`, `App.OnStartup`; `StoreCheck` 4–4в): битый
//! файл откладывается, доска пустая и пишется; папка, «нет доступа», «занят дольше повторов» — причина, а не пустая
//! доска; папка программы без записи — окно; второй запуск — тихий выход; порядок шагов.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ticketboard::board::*;
use ticketboard::single;
use ticketboard::startup::*;
use ticketboard::store::*;

/// Мьютекс одного экземпляра на Windows — один на сеанс: проверки, что его берут (`single::take`), идут по одной, иначе
/// соседняя (проверки файла идут параллельно) взяла бы его раньше и эта получила бы «второй запуск». На Linux мьютекса нет.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tb-rs-startup-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn card(title: &str) -> Ticket {
    let mut t = Ticket::new(ticketboard::clock::now().fixed_offset());
    t.title = title.to_string();
    t
}

fn saved(dir: &Path) -> Store {
    let store = Store::new(dir);
    store.write(&Board::new(vec![card("Принтер")])).unwrap();
    store
}

fn asides(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("tickets.json.corrupt-"))
        .collect();
    v.sort();
    v
}

const BROKEN: &str = "[ { \"Title\": \"оборвано";

#[test]
fn a_broken_file_is_set_aside_as_it_was_and_the_board_is_empty_and_writable() {
    let dir = temp("corrupt");
    let store = Store::new(&dir);
    fs::write(store.file(), BROKEN).unwrap();
    let before = ticketboard::clock::now().format("%Y%m%d-%H%M%S").to_string();
    let loaded = store.load();
    let after = ticketboard::clock::now().format("%Y%m%d-%H%M%S").to_string();
    assert_eq!(loaded.as_ref().map(|t| t.len()), Ok(0), "битый файл — пустая доска, не ошибка");
    assert!(!store.file().exists(), "битый файл ушёл с места");
    let aside = asides(&dir);
    assert_eq!(aside.len(), 1, "рядом ровно один tickets.json.corrupt-…: {aside:?}");
    assert_eq!(fs::read_to_string(&aside[0]).unwrap(), BROKEN, "отложен как был");
    let stamp = aside[0].file_name().unwrap().to_string_lossy().trim_start_matches("tickets.json.corrupt-").to_string();
    assert!(
        stamp.len() == 15 && stamp >= before && stamp <= after,
        "время — местное, гггггммдд-ччммсс: {stamp} не между {before} и {after}"
    );
    // следующая запись — новый файл, отложенный цел
    store.write(&Board::new(vec![card("Принтер")])).unwrap();
    assert_eq!(store.load().unwrap().len(), 1, "доска пишется и читается");
    assert_eq!(asides(&dir), aside, "отложенный цел и один");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_empty_file_and_a_non_board_json_are_broken_but_null_is_an_empty_board() {
    // C#: пустой текст и не список — JsonException (откладывается); `null` — `?? new()`, файл на месте
    for (name, text) in [("empty", ""), ("object", "{\"Title\": \"x\"}"), ("number", "5")] {
        let dir = temp(name);
        let store = Store::new(&dir);
        fs::write(store.file(), text).unwrap();
        assert_eq!(store.load().map(|t| t.len()), Ok(0), "{name}");
        assert!(!store.file().exists() && asides(&dir).len() == 1, "{name}: файл отложен");
        fs::remove_dir_all(&dir).unwrap();
    }
    let dir = temp("null");
    let store = Store::new(&dir);
    fs::write(store.file(), "null").unwrap();
    assert_eq!(store.load().map(|t| t.len()), Ok(0));
    assert!(store.file().exists() && asides(&dir).is_empty(), "null — это пустая доска, а не битый файл");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_corrupt_file_of_the_same_second_is_overwritten() {
    // File.Move(..., overwrite: true): имя на эту секунду занято — не ошибка. Занимаем три секунды подряд.
    let dir = temp("overwrite");
    let store = Store::new(&dir);
    let now = ticketboard::clock::now();
    for s in 0..3 {
        let stamp = (now + chrono::Duration::seconds(s)).format("%Y%m%d-%H%M%S");
        fs::write(dir.join(format!("tickets.json.corrupt-{stamp}")), "старое").unwrap();
    }
    fs::write(store.file(), BROKEN).unwrap();
    assert_eq!(store.load().map(|t| t.len()), Ok(0));
    let aside = asides(&dir);
    assert_eq!(aside.len(), 3, "новых имён не прибавилось: {aside:?}");
    assert!(aside.iter().any(|p| fs::read_to_string(p).unwrap() == BROKEN), "битый файл лёг поверх одного из занятых имён");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_failed_move_aside_is_unreadable_not_an_empty_board() {
    // C#: File.Move упал → «tickets.json не прочитан: …»; здесь имена на эти секунды заняты непустыми папками
    let dir = temp("movefail");
    let store = Store::new(&dir);
    let now = ticketboard::clock::now();
    for s in 0..3 {
        let stamp = (now + chrono::Duration::seconds(s)).format("%Y%m%d-%H%M%S");
        fs::create_dir_all(dir.join(format!("tickets.json.corrupt-{stamp}")).join("внутри")).unwrap();
    }
    fs::write(store.file(), BROKEN).unwrap();
    let err = store.load().expect_err("не отложился — ошибка, а не пустая доска");
    assert!(err.starts_with("tickets.json не прочитан: ") && err.len() > "tickets.json не прочитан: ".len(), "{err}");
    assert_eq!(fs::read_to_string(store.file()).unwrap(), BROKEN, "файл на месте");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_instead_of_the_file_is_an_error_with_its_path() {
    let dir = temp("folder");
    let store = Store::new(&dir);
    fs::create_dir(store.file()).unwrap();
    assert_eq!(store.load(), Err(format!("tickets.json — папка, а не файл: {}", store.file().display())));
    assert!(store.file().is_dir() && asides(&dir).is_empty(), "ничего не тронуто");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn no_file_is_an_empty_board_and_creates_nothing() {
    let dir = temp("missing");
    let store = Store::new(&dir);
    assert_eq!(store.load().map(|t| t.len()), Ok(0));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "чтение ничего не создаёт");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_pause_between_read_attempts_is_200_ms() {
    assert_eq!(READ_PAUSE, Duration::from_millis(200));
}

#[test]
fn a_file_busy_for_fewer_attempts_than_the_retries_is_read() {
    let dir = temp("busy");
    let store = saved(&dir);
    let calls = Cell::new(0);
    let read = |p: &Path| {
        calls.set(calls.get() + 1);
        if calls.get() < 3 { Err(io::Error::other("занят")) } else { fs::read(p) }
    };
    let got = store.load_with(&read, Duration::from_millis(20));
    assert_eq!(got.map(|t| t.len()), Ok(1), "занят две попытки — на третьей читается");
    assert_eq!(calls.get(), 3);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_busy_all_the_time_is_unreadable_after_three_attempts_and_two_pauses() {
    let dir = temp("stuck");
    let store = saved(&dir);
    let calls = Cell::new(0);
    let read = |_: &Path| {
        calls.set(calls.get() + 1);
        Err(io::Error::other("занят другим процессом"))
    };
    let pause = Duration::from_millis(60);
    let clock = Instant::now();
    let got = store.load_with(&read, pause);
    let took = clock.elapsed();
    assert_eq!(got, Err("tickets.json не прочитан: занят другим процессом".to_string()), "причина — из ошибки чтения");
    assert_eq!(calls.get(), 3, "три попытки, не больше и не меньше");
    assert!(took >= pause * 2, "две паузы между тремя попытками: {took:?}");
    assert!(store.file().exists() && asides(&dir).is_empty(), "файл не тронут, не отложен");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn no_access_is_not_retried_and_says_why() {
    // C#: UnauthorizedAccess — не IOException, повтор не делается; сообщение — «tickets.json не прочитан: <причина>»
    let dir = temp("denied");
    let store = saved(&dir);
    let calls = Cell::new(0);
    let read = |_: &Path| {
        calls.set(calls.get() + 1);
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "Access to the path is denied."))
    };
    let clock = Instant::now();
    let got = store.load_with(&read, Duration::from_millis(300));
    assert_eq!(got, Err("tickets.json не прочитан: Access to the path is denied.".to_string()));
    assert_eq!(calls.get(), 1, "нет доступа — одна попытка");
    assert!(clock.elapsed() < Duration::from_millis(300), "и без паузы");
    assert!(asides(&dir).is_empty(), "файл не отложен");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn load_with_still_applies_the_other_rules() {
    let dir = temp("with");
    let store = Store::new(&dir);
    let any = |p: &Path| fs::read(p);
    assert_eq!(store.load_with(&any, Duration::ZERO).map(|t| t.len()), Ok(0), "нет файла");
    fs::create_dir(store.file()).unwrap();
    assert!(store.load_with(&any, Duration::ZERO).unwrap_err().starts_with("tickets.json — папка, а не файл: "));
    fs::remove_dir_all(&dir).unwrap();
    let dir = temp("with2");
    let store = Store::new(&dir);
    fs::write(store.file(), BROKEN).unwrap();
    assert_eq!(store.load_with(&any, Duration::ZERO).map(|t| t.len()), Ok(0));
    assert_eq!(asides(&dir).len(), 1, "битый — отложен и тут");
    fs::remove_dir_all(&dir).unwrap();
}

/// Текст окна C# `App.OnStartup` (перенос строк и слова — как там, `{dir}` — папка данных).
fn no_write(dir: &Path) -> String {
    format!(
        "Нет доступа на запись в папку программы:\n{}\n\nПеренеси TicketBoard.exe в папку, куда можно писать \
         (например %LOCALAPPDATA%\\Programs\\TicketBoard), и запусти снова.",
        dir.display()
    )
}

#[test]
fn a_writable_folder_passes_leaves_no_probe_and_is_created_if_missing() {
    let dir = temp("probe-ok");
    assert_eq!(check_writable(&dir), Ok(()));
    assert!(!dir.join(".write-test").exists(), "пробный файл удалён");
    let nested = dir.join("a").join("b");
    assert_eq!(check_writable(&nested), Ok(()), "Directory.CreateDirectory(DataDir): нет папки — создаётся");
    assert!(nested.is_dir() && !nested.join(".write-test").exists(), "папка создана, пробы нет");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_folder_that_cannot_be_written_gets_the_text_of_csharp() {
    // под root права не запретить: пробный файл — папка (и папка данных — файл)
    let dir = temp("probe-bad");
    fs::create_dir(dir.join(".write-test")).unwrap();
    assert_eq!(check_writable(&dir), Err(no_write(&dir)));
    let file = dir.join("файл");
    fs::write(&file, "x").unwrap();
    assert_eq!(check_writable(&file), Err(no_write(&file)), "вместо папки данных — файл");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_second_start_exits_quietly_and_touches_nothing() {
    // мьютекс держит другой: тишина (не окно), папку и файл не трогаем даже когда они в плохом виде
    let dir = temp("second");
    fs::write(dir.join("tickets.json"), BROKEN).unwrap();
    assert_eq!(prepare(&dir, None).err(), Some(Stop::Quiet));
    assert!(dir.join("tickets.json").exists() && asides(&dir).is_empty(), "битый файл не отложен вторым запуском");
    assert!(!dir.join(".write-test").exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_first_start_is_ours_with_the_board_and_a_corrupt_file_does_not_stop_it() {
    let _one = one_at_a_time();
    let dir = temp("first");
    let store = saved(&dir);
    {
        let (_owner, tickets) = prepare(&dir, single::take()).expect("свободно — запуск");
        assert_eq!(tickets.len(), 1);
    } // мьютекс отпущен
    fs::write(store.file(), BROKEN).unwrap();
    let (_owner, tickets) = prepare(&dir, single::take()).expect("битый файл не мешает запуску");
    assert!(tickets.is_empty() && asides(&dir).len() == 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_steps_go_in_the_order_of_csharp_mutex_then_probe_then_tickets() {
    let _one = one_at_a_time();
    // папка данных не пишется и tickets.json — папка: окно с пробой (она раньше), а не с «папка, а не файл»
    let dir = temp("order");
    fs::create_dir(dir.join(".write-test")).unwrap();
    fs::create_dir(dir.join("tickets.json")).unwrap();
    assert_eq!(prepare(&dir, single::take()).err(), Some(Stop::Box(no_write(&dir))), "проба — до чтения tickets.json");
    assert_eq!(prepare(&dir, None).err(), Some(Stop::Quiet), "мьютекс — раньше пробы");
    fs::remove_dir(dir.join(".write-test")).unwrap();
    assert_eq!(
        prepare(&dir, single::take()).err(),
        Some(Stop::Box(format!("tickets.json — папка, а не файл: {}", dir.join("tickets.json").display()))),
        "проба прошла — читается tickets.json, текст окна — причина как есть"
    );
    fs::remove_dir_all(&dir).unwrap();
}

fn log_of(dir: &Path) -> String {
    fs::read_to_string(dir.join("errors.log")).unwrap_or_default()
}

#[test]
fn an_unreadable_tickets_file_is_logged_before_the_window_text() {
    let _one = one_at_a_time();
    // C# `App.OnStartup`: `LogError(ex)` и только потом окно с причиной; папка данных пишется (проба прошла) — журнал там же
    let dir = temp("log-unread");
    let file = dir.join("tickets.json");
    fs::create_dir(&file).unwrap();
    let reason = format!("tickets.json — папка, а не файл: {}", file.display());
    assert_eq!(prepare(&dir, single::take()).err(), Some(Stop::Box(reason.clone())));
    assert!(log_of(&dir).contains(&reason), "в errors.log — причина, что показана в окне:\n{}", log_of(&dir));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_clean_start_a_quiet_exit_and_an_unwritable_folder_log_nothing_and_do_not_crash() {
    let _one = one_at_a_time();
    let dir = temp("log-none");
    saved(&dir);
    drop(prepare(&dir, single::take()).expect("запуск"));
    assert!(!dir.join("errors.log").exists(), "чистый запуск журнал не создаёт");
    assert_eq!(prepare(&dir, None).err(), Some(Stop::Quiet));
    assert!(!dir.join("errors.log").exists(), "второй запуск молчит и в журнал не пишет");
    // папка не пишется (проба — папка): окно с текстом C#, журнал не создан (писать некуда; C# до пробы журнал не вёл)
    fs::create_dir(dir.join(".write-test")).unwrap();
    assert_eq!(prepare(&dir, single::take()).err(), Some(Stop::Box(no_write(&dir))));
    assert!(!dir.join("errors.log").exists(), "проба не прошла — журнала нет");
    // данные «вместо папки» — файл: ни паники, ни журнала
    let file = dir.join("файл");
    fs::write(&file, "x").unwrap();
    assert_eq!(prepare(&file, single::take()).err(), Some(Stop::Box(no_write(&file))));
    fs::remove_dir_all(&dir).unwrap();
}
