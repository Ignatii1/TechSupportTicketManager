//! Доска «только чтение» (`App::open(dir, false)`) читает, но не пишет, не переносит и не удаляет: битый `tickets.json` она не
//! откладывает в `.corrupt-…` (его откладывает хозяин доски, у которого мьютекс). Одна проверка на процесс: платформа Slint — раз.

mod common;

use common::window::install;
use std::fs;
use ticketboard::app::App;

#[test]
fn the_read_only_board_does_not_move_a_corrupt_tickets_file_aside() {
    let (_windows, _jobs) = install();
    let dir = std::env::temp_dir().join(format!("tb-rs-readonly-corrupt-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let broken = "[ { \"Title\": \"оборвано";
    fs::write(dir.join("tickets.json"), broken).unwrap();
    let listing = || {
        let mut all: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap_or_default()))
            .collect();
        all.sort();
        all
    };
    let before = listing();
    let app = App::open(&dir, false).unwrap();
    assert!(!app.writable(), "доска только для чтения");
    // пустая доска без причины неотличима от пустого файла: в шапке — что tickets.json не прочитан
    let notice = app.window.get_notice().to_string();
    assert!(notice.contains("tickets.json не прочитан"), "причина в шапке: {notice}");
    assert_eq!(listing(), before, "папка байт в байт та же: битый tickets.json на месте, `.corrupt-…` не появилось");
    drop(app);
    fs::remove_dir_all(&dir).unwrap();
}
