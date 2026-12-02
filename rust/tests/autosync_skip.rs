//! Список «не возвращать на доску» на диске (`AutoSyncSkipIds`, `AutoSyncAccount`; `SkipOnAutoSync`, `AllowAutoSync`, начало
//! `ApplySettings`) — карточка 5-3. Прототип `settings.json` не пишет: у него свой `autosync-rs.json`; нет его — берётся то,
//! что записал TicketBoard.exe. Оба приложения ходят по очереди, поэтому списки складываются.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use ticketboard::autoexport::account_key;
use ticketboard::autosync::skip::{FILE, Saved, Start, allow, forget, read, start, write};
use ticketboard::settings::Settings;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-autosync-skip-{tag}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        fs::create_dir_all(&path).unwrap();
        Tmp(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const OTHER: &str = "https://other|me";

/// Настройки с адресом и логином; своя учётная запись — `account_key`: адрес без «/» и логин, строчными.
fn settings(skip: Option<&[i32]>, account: Option<&str>) -> Settings {
    Settings {
        base_url: "https://HD/".into(),
        login: " Me ".into(),
        auto_sync_skip_ids: skip.map(<[i32]>::to_vec),
        auto_sync_account: account.map(String::from),
        ..Settings::default()
    }
}

fn current() -> String {
    account_key(&settings(None, None))
}

fn own_file(dir: &Tmp, account: &str, skip: &[i32]) {
    write(dir.path(), &Saved { account: account.into(), skip: skip.to_vec() }).unwrap();
}

fn started(saved: Option<&[i32]>, forget_assigned: bool) -> Start {
    Start { saved: saved.map(<[i32]>::to_vec), forget_assigned }
}

// ---------- файл ----------

#[test]
fn the_file_round_trips_is_named_and_shaped_as_decided_and_is_written_atomically() {
    let dir = Tmp::new("round");
    assert_eq!(FILE, "autosync-rs.json");
    assert_eq!(read(dir.path()), None, "файла ещё нет");
    let saved = Saved { account: "https://hd|me".into(), skip: vec![105, 106] };
    write(dir.path(), &saved).unwrap();
    assert_eq!(read(dir.path()), Some(saved));
    let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.path().join(FILE)).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({"account": "https://hd|me", "skip": [105, 106]}), "{{\"account\": …, \"skip\": […]}}");
    write(dir.path(), &Saved { account: "https://hd|me".into(), skip: vec![] }).unwrap();
    assert_eq!(
        read(dir.path()),
        Some(Saved { account: "https://hd|me".into(), skip: vec![] }),
        "вторая запись заменяет первую, пустой список — список"
    );
    let names: Vec<String> = fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, [FILE], "временных файлов не осталось: запись атомарная");
}

#[test]
fn an_unreadable_or_misshapen_file_means_no_file() {
    let dir = Tmp::new("bad");
    for (what, text) in [
        ("пустой", ""),
        ("не json", "это не json"),
        ("пустой объект", "{}"),
        ("массив", "[1, 2]"),
        ("оборван", "{\"account\": \"a\", \"skip\": [1,"),
        ("нет номеров", r#"{"account": "a"}"#),
        ("нет учётной записи", r#"{"skip": [1]}"#),
        ("учётная запись — число", r#"{"account": 5, "skip": [1]}"#),
        ("номера — не массив", r#"{"account": "a", "skip": "1"}"#),
        ("в номерах — текст", r#"{"account": "a", "skip": [1, "2"]}"#),
        ("в номерах — дробь", r#"{"account": "a", "skip": [1.5]}"#),
        ("номер не влезает в int32", r#"{"account": "a", "skip": [3000000000]}"#),
    ] {
        fs::write(dir.path().join(FILE), text).unwrap();
        assert_eq!(read(dir.path()), None, "{what}: файла нет, а не падение");
    }
    fs::remove_file(dir.path().join(FILE)).unwrap();
    fs::create_dir(dir.path().join(FILE)).unwrap();
    assert_eq!(read(dir.path()), None, "на месте файла — папка");
}

// ---------- с чего начинается запуск ----------

#[test]
fn nothing_anywhere_means_the_first_pass_counts() {
    let dir = Tmp::new("nothing");
    assert_eq!(start(dir.path(), &settings(None, None)), started(None, false), "ни файла, ни записи TicketBoard.exe — первый заход отсчёт");
    // учётная запись записана, а списка нет: автообновление не доходило до списка — тоже отсчёт, «моё» не забываем
    assert_eq!(start(dir.path(), &settings(None, Some(&current()))), started(None, false));
}

#[test]
fn default_settings_without_an_address_are_not_another_account() {
    // settings.json нет — настройки по умолчанию, учётная запись пустая: это не «другая», «была моей» не забывается
    let dir = Tmp::new("no-settings");
    own_file(&dir, &current(), &[7, 3]);
    assert_eq!(start(dir.path(), &Settings::default()), started(None, false), "свой список — от учётной записи с адресом; пустая — не она");
    // и без своего файла — тоже ничего не забыто
    let empty = Tmp::new("no-settings-no-file");
    assert_eq!(start(empty.path(), &Settings::default()), started(None, false));
}

#[test]
fn the_own_file_of_this_account_is_the_list() {
    let dir = Tmp::new("own");
    own_file(&dir, &current(), &[7, 3]);
    assert_eq!(start(dir.path(), &settings(None, None)), started(Some(&[3, 7]), false), "по возрастанию");
    // пустой список — не «нет списка»: заход уже был, пропускать нечего
    own_file(&dir, &current(), &[]);
    assert_eq!(start(dir.path(), &settings(None, None)), started(Some(&[]), false));
}

#[test]
fn the_account_is_compared_by_its_key() {
    // адрес и логин в настройках — с косой, пробелами и заглавными; в файле — ключ, как его даёт `account_key`
    assert_eq!(current(), "https://hd|me");
    let dir = Tmp::new("key");
    own_file(&dir, "https://hd|me", &[5]);
    assert_eq!(start(dir.path(), &settings(None, None)).saved, Some(vec![5]));
    own_file(&dir, "https://HD/|Me", &[5]);
    assert_eq!(start(dir.path(), &settings(None, None)), started(None, true), "сырой адрес и логин — не ключ: это другая запись");
}

#[test]
fn the_own_file_of_another_account_starts_over_and_forgets_who_was_mine() {
    let dir = Tmp::new("other");
    own_file(&dir, OTHER, &[1, 2]);
    assert_eq!(start(dir.path(), &settings(None, None)), started(None, true));
    // и список TicketBoard.exe другой учётной записи не берётся
    assert_eq!(start(dir.path(), &settings(Some(&[9]), Some(OTHER))), started(None, true));
}

#[test]
fn without_the_own_file_the_list_comes_from_settings_json() {
    let dir = Tmp::new("settings");
    assert_eq!(
        start(dir.path(), &settings(Some(&[4, 2]), Some(&current()))),
        started(Some(&[4, 2]), false),
        "запись TicketBoard.exe — как есть"
    );
    // учётную запись не записывали никогда — список какой есть, «моё» не забываем
    assert_eq!(start(dir.path(), &settings(Some(&[4]), None)), started(Some(&[4]), false));
    assert_eq!(start(dir.path(), &settings(Some(&[]), None)), started(Some(&[]), false), "пустой список — тоже список");
    // записана другая — пропуски заново, «была моей» забыть
    assert_eq!(start(dir.path(), &settings(Some(&[4]), Some(OTHER))), started(None, true));
    assert_eq!(start(dir.path(), &settings(None, Some(OTHER))), started(None, true));
}

#[test]
fn a_file_that_cannot_be_read_is_as_if_it_was_not_there() {
    let dir = Tmp::new("broken");
    fs::write(dir.path().join(FILE), "{").unwrap();
    assert_eq!(start(dir.path(), &settings(Some(&[4]), Some(&current()))), started(Some(&[4]), false));
    assert_eq!(start(dir.path(), &settings(None, None)), started(None, false));
}

#[test]
fn both_lists_count_because_the_two_apps_take_turns() {
    // своя и TicketBoard.exe: удалённое в любом из них не возвращается
    let dir = Tmp::new("union");
    own_file(&dir, &current(), &[3, 1]);
    assert_eq!(
        start(dir.path(), &settings(Some(&[2, 3]), Some(&current()))),
        started(Some(&[1, 2, 3]), false),
        "без повторов, по возрастанию"
    );
    assert_eq!(
        start(dir.path(), &settings(Some(&[8]), None)),
        started(Some(&[1, 3, 8]), false),
        "учётную запись не записывали — список считается"
    );
    assert_eq!(start(dir.path(), &settings(Some(&[8]), Some(OTHER))), started(Some(&[1, 3]), false), "его список — другой учётной записи");
    assert_eq!(start(dir.path(), &settings(None, Some(&current()))), started(Some(&[1, 3]), false), "у TicketBoard.exe списка нет");
    // свой файл — другой учётной записи, а TicketBoard.exe записал эту: берётся его список, а «была моей» он забыл сам, когда
    // менял учётную запись (`ApplySettings`) — забыть снова значило бы забывать на каждом запуске (свой файл перепишется
    // только с переменой списка)
    own_file(&dir, OTHER, &[1]);
    assert_eq!(start(dir.path(), &settings(Some(&[5]), Some(&current()))), started(Some(&[5]), false));
    assert_eq!(start(dir.path(), &settings(None, Some(&current()))), started(None, false), "сменил, а зайти ещё не успел");
}

// ---------- удалили с доски, вернули руками ----------

#[test]
fn a_deleted_card_is_added_to_the_list_unless_the_first_pass_has_not_happened() {
    assert_eq!(forget(None, 5), None, "автообновление ещё не запускалось — первый заход учтёт сам");
    assert_eq!(forget(Some(&[1, 5]), 5), None, "уже в списке — записывать нечего");
    assert_eq!(forget(Some(&[]), 5), Some(vec![5]));
    assert_eq!(forget(Some(&[7, 1]), 3), Some(vec![1, 3, 7]), "по возрастанию");
}

#[test]
fn a_card_brought_back_by_hand_is_followed_again() {
    assert_eq!(allow(None, &[1]), None, "списка нет — нечего снимать");
    assert_eq!(allow(Some(&[1, 2]), &[3]), None, "этих в списке не было — не менялось");
    assert_eq!(allow(Some(&[]), &[1]), None);
    assert_eq!(allow(Some(&[1, 2]), &[]), None, "вернули пустую пачку");
    assert_eq!(allow(Some(&[1, 2, 3]), &[2]), Some(vec![1, 3]));
    assert_eq!(allow(Some(&[3, 1, 2]), &[1, 3, 9]), Some(vec![2]), "часть пачки в списке, часть нет; по возрастанию");
    assert_eq!(allow(Some(&[1, 2]), &[2, 2, 1]), Some(vec![]), "список опустел — это список, не «нет списка»");
}

#[test]
fn a_deleted_card_stays_out_over_a_restart_and_comes_back_when_allowed() {
    // BoardCheck 5 через диск: удалили → после перезапуска автообновление её не возвращает; вернули руками → ведёт снова
    let dir = Tmp::new("restart");
    let s = settings(None, None);
    own_file(&dir, &current(), &[105]);
    let first = start(dir.path(), &s).saved.expect("список есть");
    let after_delete = forget(Some(&first), 106).expect("поменялся");
    write(dir.path(), &Saved { account: current(), skip: after_delete }).unwrap();
    assert_eq!(start(dir.path(), &s).saved, Some(vec![105, 106]));
    let after_import = allow(Some(&[105, 106]), &[105, 106]).expect("поменялся");
    write(dir.path(), &Saved { account: current(), skip: after_import }).unwrap();
    assert_eq!(start(dir.path(), &s).saved, Some(vec![]));
}
