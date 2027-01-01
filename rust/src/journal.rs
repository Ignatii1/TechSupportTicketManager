//! `errors.log` рядом с exe — как `App.AppendLog`: `[гггг-мм-дд чч:мм:сс] текст` и пустая строка. Пишут и окно, и потоки
//! чтения — под замком, иначе вторая запись пропала бы. Каждая запись идёт и в диагностику. Больше `MOST` — при запуске становится `errors.old.log`.

use chrono::NaiveDateTime;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

pub const FILE: &str = "errors.log";
pub const OLD_FILE: &str = "errors.old.log";
/// Больше журнал не растёт: человеку его пересылать, а прежний — рядом.
const MOST: u64 = 1_000_000;

/// При запуске: выросший журнал отложить, прежний отложенный забыть.
pub fn rotate(dir: &Path) {
    let big = std::fs::metadata(dir.join(FILE)).is_ok_and(|meta| meta.len() > MOST);
    if big {
        // открыт в редакторе — отложится в другой раз
        let _ = std::fs::rename(dir.join(FILE), dir.join(OLD_FILE));
    }
}

pub fn append(dir: &Path, text: &str) {
    crate::diagnostics::problem(text);
    write(dir, text);
}

/// Только строка журнала, без счёта: для обработчика паники (`diagnostics::fell`).
pub fn write(dir: &Path, text: &str) {
    append_at(dir, text, crate::clock::now().naive_local());
}

pub fn append_at(dir: &Path, text: &str, at: NaiveDateTime) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let line = format!("[{}] {text}\n\n", at.format("%Y-%m-%d %H:%M:%S"));
    // журнал не должен ронять приложение
    let _ = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(FILE)).and_then(|mut f| f.write_all(line.as_bytes()));
}
