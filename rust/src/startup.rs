//! Запуск до окна, как `App.OnStartup` у C#: мьютекс → проба записи в папку → `tickets.json`.

use crate::board::Ticket;
use crate::single::Owner;
use crate::store::Store;
use std::path::Path;

/// Почему запуск остановлен: `Quiet` — второй запуск, выход без окна; `Box` — текст для окна с ошибкой.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Quiet,
    Box(String),
}

/// `--minimized` (автозапуск): окно доски при старте не показывается. Точное совпадение, регистр важен, место любое (`e.Args.Contains`).
pub fn minimized(args: &[String]) -> bool {
    args.iter().any(|a| a == "--minimized")
}

/// Папка данных пишется (создать, `.write-test` создать и удалить); нет — текст C# `OnStartup`.
pub fn check_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(".write-test");
    let ok = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&probe, "")).and_then(|_| std::fs::remove_file(&probe));
    // причин много (права, облачная папка, антивирус), совет один
    ok.map_err(|_| {
        format!(
            "Нет доступа на запись в папку программы:\n{}\n\nПеренеси TicketBoard.exe в папку, куда можно писать \
             (например %LOCALAPPDATA%\\Programs\\TicketBoard), и запусти снова.",
            dir.display()
        )
    })
}

/// Шаги запуска по порядку: `taken` (результат `single::take`) → `check_writable` → `Store::load`.
pub fn prepare(dir: &Path, taken: Option<Owner>) -> Result<(Owner, Vec<Ticket>), Stop> {
    let owner = taken.ok_or(Stop::Quiet)?;
    check_writable(dir).map_err(Stop::Box)?;
    let tickets = Store::new(dir).load().map_err(|e| {
        crate::journal::append(dir, &e); // как `LogError(ex)` до окна у C#; папка пишется — проба прошла
        Stop::Box(e)
    })?;
    Ok((owner, tickets))
}
