//! Паника: что из неё идёт в журнал и на экран (1.19.0). Сбой в потоке окна — журнал, окно, выход: состояние могло остаться наполовину изменённым.
//! В фоне — только строка журнала: разделу о сбое скажет обёртка работы (`app/work.rs`), программа жива.

use crate::{diagnostics, journal};
use std::path::PathBuf;

/// Столько знаков из слов паники идёт в журнал.
const LONGEST: usize = 200;

/// Поставить обработчик паники; зовут в потоке окна, повторный вызов заменяет прежний. Журнала нет — доска чужая, и ничего не пишется.
pub fn install(journal: Option<PathBuf>, show: fn(&str)) {
    let window = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        let place = info.location().map_or_else(|| "?".to_string(), |at| format!("{}:{}", at.file(), at.line()));
        let what = format!("{place}: {}", words(info.payload_as_str().unwrap_or_default()));
        let write = |line: String| {
            journal.iter().for_each(|dir| journal::write(dir, &line));
            diagnostics::fell(&line);
        };
        let thread = std::thread::current();
        if thread.id() != window {
            return write(format!("Сбой в фоне ({}): {what}", thread.name().unwrap_or("без имени")));
        }
        write(format!("Программа упала: {what}"));
        show(&format!("Ошибка — программа закроется:\n{what}"));
        // с раскруткой стека winit понёс бы панику дальше — через окно, изменённое наполовину
        std::process::abort();
    }));
}

/// Что из слов паники можно записать: первая строка, до первой кавычки, не длиннее 200 знаков. В кавычках Rust приводит сами данные — текст заявки
/// или ответа сервера.
pub fn words(payload: &str) -> String {
    let line = payload.lines().next().unwrap_or_default();
    line.split(['`', '"']).next().unwrap_or_default().chars().take(LONGEST).collect()
}
