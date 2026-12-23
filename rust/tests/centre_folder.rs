//! Сколько заявок в папке базы и сколько она весит — для окна «База знаний» (1.5.0, проверка 6).

use std::fs;
use std::path::{Path, PathBuf};
use ticketboard::export::ask::{Place, file_in_base, files_in_base, places_in_base};
use ticketboard::export::files::{Volume, volume};
use ticketboard::intraservice::Found;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("tb-volume-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }

    fn put(&self, path: &str, bytes: usize) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, vec![b'x'; bytes]).unwrap();
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_ticket_files_of_the_months_are_counted_and_everything_there_is_weighed() {
    let base = Tmp::new("count");
    base.put("tickets/2026-11/5 — Принтер.md", 100);
    base.put("tickets/2026-12/6 — Почта.md", 200);
    base.put("tickets/2026-12/7.md", 10);
    base.put("tickets/без даты/8 — Старая.md", 30);
    base.put("tickets/2026-12/_index.md", 1);
    base.put("tickets/2026-12/заметка.md", 2);
    base.put("tickets/2026-12/9 — Недописанная.md.1a2b.tmp", 4);
    base.put("tickets/черновики/11 — Не месяц.md", 8);
    base.put("files/2026-12/5 — a.pdf", 1000);
    base.put("files/2026-12/вложенная/6 — b.pdf", 2000);
    base.put("files-lfs/2026-12/7 — c.iso", 50_000);
    // вне папок выгрузки — чужое: хранилище Obsidian бывает больше самой базы
    base.put("Мои заметки/10 — Заметка.md", 700_000);
    base.put(".git/objects/ab", 900_000);
    assert_eq!(volume(&base.0), Volume::Read { tickets: 4, bytes: 100 + 200 + 10 + 30 + 1 + 2 + 4 + 8 + 1000 + 2000 + 50_000 });
}

#[test]
fn an_empty_folder_and_no_folder_are_different_things() {
    let base = Tmp::new("empty");
    assert_eq!(volume(&base.0), Volume::Read { tickets: 0, bytes: 0 });
    assert_eq!(volume(&base.0.join("нет")), Volume::Missing);
    // не прочитать и папку рядом (сетевой диск отключён) — это не «ещё нет»
    assert_eq!(volume(Path::new("/нет\0диска/kb")), Volume::Unreadable("папка недоступна".into()));
}

#[test]
fn a_file_in_place_of_the_folder_is_told_as_unreadable() {
    let base = Tmp::new("file");
    base.put("knowledge", 5);
    assert!(matches!(volume(&base.0.join("knowledge")), Volume::Unreadable(why) if !why.is_empty()));
    // `tickets` — файл: папка базы есть, а заявок в ней не прочитать
    base.put("kb/tickets", 5);
    assert!(matches!(volume(&base.0.join("kb")), Volume::Unreadable(why) if !why.is_empty()));
}

#[test]
fn a_tickets_folder_that_never_was_is_an_empty_base_not_a_trouble() {
    let base = Tmp::new("files-only");
    base.put("files/2026-12/5 — a.pdf", 1000);
    assert_eq!(volume(&base.0), Volume::Read { tickets: 0, bytes: 1000 });
}

#[test]
fn a_file_newer_than_the_row_is_fresh_for_the_windows_and_only_equal_dates_do_for_the_request() {
    // строка списка прочитана раньше, чем заявку выгрузили: файл не «устарел», а новее. Запрос агенту («Спросить базу знаний») сравнивает,
    // как C#, — ровно: его строка всегда только что прочитана
    let base = Tmp::new("dates");
    let month = base.0.join("tickets").join("2026-12");
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join("5 — Принтер.md"), "---\nsource: intraservice\nid: 5\nchanged: 2026-12-23T12:02:00\n---\n").unwrap();
    let local = |text: &str| {
        use chrono::TimeZone;
        let naive = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S").unwrap();
        chrono::Local.from_local_datetime(&naive).unwrap().fixed_offset()
    };
    let row = |changed: &str| Found {
        id: 5,
        name: "Принтер".into(),
        created: Some(local("2026-12-01T09:00:00")),
        changed: Some(local(changed)),
        ..Found::default()
    };
    let rows = [row("2026-12-23T12:00:00"), row("2026-12-23T12:02:00"), row("2026-12-23T12:02:01")];
    assert_eq!(places_in_base(&base.0, &rows), [Place::Present, Place::Present, Place::Stale]);
    assert_eq!(rows.each_ref().map(|r| file_in_base(&base.0, r).1), [Place::Stale, Place::Present, Place::Stale]);
    let path = "tickets/2026-12/5 — Принтер.md".to_string();
    assert!(files_in_base(&base.0, &rows).iter().all(|(file, _)| *file == path), "и где файл — от корня базы");
}
