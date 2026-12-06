//! Запуск до окна, как `App.OnStartup` у C#: мьютекс → проба записи в папку → `tickets.json`.

use crate::board::Ticket;
use crate::single::Owner;
use std::path::Path;

/// Почему запуск остановлен: `Quiet` — второй запуск, выход без окна; `Box` — текст для окна с ошибкой.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Quiet,
    Box(String),
}

/// Папка данных пишется (создать, `.write-test` создать и удалить); нет — текст C# `OnStartup`.
pub fn check_writable(_dir: &Path) -> Result<(), String> {
    Ok(())
}

/// Шаги запуска по порядку: `taken` (результат `single::take`) → `check_writable` → `Store::load`.
pub fn prepare(_dir: &Path, _taken: Option<Owner>) -> Result<(Owner, Vec<Ticket>), Stop> {
    Err(Stop::Box(String::new()))
}
