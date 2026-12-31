//! TicketBoard (с 1.0 — основная версия; на Rust ради размера, памяти и скорости). Логика — здесь, её гоняют проверки (`cargo test`); окно —
//! `ui/board.slint`; запуск, трей и глобальная клавиша — `main.rs`. Пишет `tickets.json`, `errors.log`, файлы базы знаний и
//! отметку автовыгрузки `autoexport-rs.json`, список автообновления `autosync-rs.json` — только когда доска его (`single`);
//! `settings.json` и Интрасервис — только читаются.

pub mod app;
pub mod attachments;
pub mod autoexport;
pub mod autostart;
pub mod autosync;
pub mod board;
pub mod capture;
pub mod centre;
pub mod clipboard;
pub mod clock;
pub mod conditions;
pub mod conversation;
pub mod crash;
pub mod disk;
pub mod dpapi;
pub mod export;
pub mod git;
pub mod hotkey;
pub mod intraservice;
pub mod journal;
pub mod keys;
pub mod knowledge;
pub mod link;
pub mod mail;
pub mod marking;
pub mod metrics;
pub mod notify;
pub mod ocr;
pub mod pages;
pub mod refresh;
pub mod reply;
pub mod rules;
pub mod search;
pub mod settings;
pub mod shell;
pub mod similar;
pub mod single;
pub mod startup;
pub mod store;
pub mod sync;
pub mod tray;
pub mod turns;
pub mod update;
pub mod winres;
pub mod words;

slint::include_modules!();
