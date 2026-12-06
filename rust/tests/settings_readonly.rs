//! Режим «только чтение» (`App::open(dir, false)`) не пишет в папку ничего, в том числе `settings.json` (карточка А1-1:
//! нет файла и испорчен — у записывающей доски C# пишет файл по умолчанию и откладывает испорченный, у этой — нет). Одна
//! проверка на процесс: платформа Slint ставится раз.

mod common;

use common::window::install;
use std::fs;
use ticketboard::app::App;

fn listing(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap_or_default()))
        .collect();
    all.sort();
    all
}

#[test]
fn the_read_only_board_writes_nothing_beside_its_files() {
    let (_windows, _jobs) = install();
    let root = std::env::temp_dir().join(format!("tb-rs-settings-readonly-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (name, settings) in [("missing", None), ("corrupt", Some("{ \"WipLimit\": ")), ("fine", Some("{\"WipLimit\": 4}"))] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tickets.json"), "[]").unwrap();
        if let Some(text) = settings {
            fs::write(dir.join("settings.json"), text).unwrap();
        }
        let before = listing(&dir);
        let app = App::open(&dir, false).unwrap();
        drop(app);
        assert_eq!(listing(&dir), before, "{name}: доска только для чтения не пишет и не откладывает ничего");
    }
    fs::remove_dir_all(&root).unwrap();
}
