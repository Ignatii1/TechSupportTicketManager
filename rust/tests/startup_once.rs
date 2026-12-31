//! `tickets.json` при запуске читается один раз: доска `App::open_with` получает карточки, что вернула `startup::prepare`, а не
//! читает файл снова (второе чтение, занятое дольше трёх попыток, давало доску только для чтения при занятом мьютексе).
//! Шов, которого ещё нет: `App::open_with(dir: &Path, owner: bool, tickets: Vec<Ticket>) -> Result<App, slint::PlatformError>`;
//! `App::open(dir, owner)` остаётся (читает сам). Одна проверка на процесс: платформа Slint — раз.

mod common;

use common::window::install;
use slint::Model;
use std::fs;
use ticketboard::app::App;
use ticketboard::board::{Board, Ticket};
use ticketboard::single;
use ticketboard::startup::prepare;
use ticketboard::store::Store;

fn card(title: &str) -> Ticket {
    let mut t = Ticket::new(ticketboard::clock::now().fixed_offset());
    t.title = title.to_string();
    t
}

#[test]
fn the_board_shows_the_tickets_prepare_returned_even_if_the_file_changed_after() {
    let (_windows, _jobs) = install();
    let dir = std::env::temp_dir().join(format!("tb-rs-startup-once-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let store = Store::new(&dir);
    store.write(&Board::new(vec![card("Принтер"), card("Монитор")])).unwrap();
    let (owner, tickets) = prepare(&dir, single::take()).expect("запуск свободен");
    assert_eq!(tickets.len(), 2);
    // после `prepare` файл стал нечитаемым (занят антивирусом) и другим: вторым чтением доска не воспользуется
    fs::remove_file(store.file()).unwrap();
    fs::create_dir(store.file()).unwrap();
    let tickets_again = tickets.clone();
    let app = App::open_with(&dir, true, tickets).unwrap();
    assert!(app.writable(), "доска своя и пишется: второго чтения, что её понижает до «только чтение», нет");
    let mut titles: Vec<String> =
        app.window.get_columns().iter().flat_map(|c| c.cards.iter().map(|card| card.title.to_string()).collect::<Vec<_>>()).collect();
    titles.sort();
    assert_eq!(titles, ["Монитор", "Принтер"], "на доске — карточки, что вернула prepare");
    drop(app);
    // и вторая половина: файл стал другим, но читаемым — доска всё равно показывает то, что вернула prepare
    fs::remove_dir(store.file()).unwrap();
    store.write(&Board::new(vec![card("Чужая")])).unwrap();
    let app = App::open_with(&dir, true, tickets_again).unwrap();
    let mut titles: Vec<String> =
        app.window.get_columns().iter().flat_map(|c| c.cards.iter().map(|card| card.title.to_string()).collect::<Vec<_>>()).collect();
    titles.sort();
    assert_eq!(titles, ["Монитор", "Принтер"], "файл на диске другой и читается, а доска — прежняя: второго чтения нет");
    drop(app);
    let _released = owner; // мьютекс отпускается в конце проверки (на Linux у `Owner` нет `Drop` — clippy против `drop`)
    fs::remove_dir_all(&dir).unwrap();
}
