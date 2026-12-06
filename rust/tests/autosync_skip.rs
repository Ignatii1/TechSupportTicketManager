//! Список «не возвращать на доску» (`AutoSyncSkipIds`; `SkipOnAutoSync`, `AllowAutoSync`) — карточка 5-3, с А1-2 состояние
//! живёт в `settings.json`, как у TicketBoard.exe. Здесь — чистые правила списка и чтение прежнего `autosync-rs.json`
//! (его читает только перенос при запуске); запуск, перенос и запись в `settings.json` — разделы окна в `autosync_app.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use ticketboard::autosync::skip::{FILE, Saved, allow, forget, read};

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

// ---------- прежний файл ----------

#[test]
fn the_old_file_is_named_and_shaped_as_it_was_written() {
    // до А1-2 прототип писал `autosync-rs.json` сам; перенос при запуске читает его в прежнем виде
    let dir = Tmp::new("round");
    assert_eq!(FILE, "autosync-rs.json");
    assert_eq!(read(dir.path()), None, "файла ещё нет");
    fs::write(dir.path().join(FILE), r#"{"account": "https://hd|me", "skip": [105, 106]}"#).unwrap();
    assert_eq!(read(dir.path()), Some(Saved { account: "https://hd|me".into(), skip: vec![105, 106] }));
    fs::write(dir.path().join(FILE), r#"{"account": "https://hd|me", "skip": []}"#).unwrap();
    assert_eq!(read(dir.path()), Some(Saved { account: "https://hd|me".into(), skip: vec![] }), "пустой список — список");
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
    assert_eq!(allow(Some(&[9, 7, 5]), &[7]), Some(vec![5, 9]), "список из settings.json мог лежать не по порядку: пишется `Order()`");
    assert_eq!(allow(Some(&[1, 2]), &[2, 2, 1]), Some(vec![]), "список опустел — это список, не «нет списка»");
}
