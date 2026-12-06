//! `tickets.json` на диске — как `TicketStore`: запись через `.tmp` и переименование (оборванная запись не портит файл),
//! копия прежнего файла раз в день в `backups/`, их не больше 30. Писать может только хозяин доски (`single`).

use crate::board::{Board, Ticket, parse_tickets, tickets_json};
use chrono::NaiveDate;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Пауза между тремя попытками чтения (как `Thread.Sleep(200)` в `TicketStore.ReadText`).
pub const READ_PAUSE: Duration = Duration::from_millis(200);

/// Сколько дневных копий держать (`BackupOncePerDay`).
pub const BACKUPS_KEPT: usize = 30;

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: &Path) -> Store {
        Store { dir: dir.to_path_buf() }
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join("tickets.json")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.dir.join("backups")
    }

    /// Карточки, как `TicketStore.Load`: файла нет — пустая доска; не доска (битый JSON) — отложен рядом и доска пустая;
    /// папка вместо файла, не читается или не отложился — причина.
    pub fn load(&self) -> Result<Vec<Ticket>, String> {
        self.load_with(&|p| std::fs::read(p), READ_PAUSE)
    }

    /// `load` с заменяемым чтением и паузой (шов проверок: «занят» и «нет доступа» под root не воспроизвести).
    pub fn load_with(&self, read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>, pause: Duration) -> Result<Vec<Ticket>, String> {
        self.load_from(read, pause, true)
    }

    /// Чтение доски «только чтение»: то же, но битый файл не откладывается — она ничего не пишет и не переносит.
    pub fn load_readonly(&self) -> Result<Vec<Ticket>, String> {
        self.load_from(&|p| std::fs::read(p), READ_PAUSE, false)
    }

    fn load_from(&self, read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>, pause: Duration, may_move: bool) -> Result<Vec<Ticket>, String> {
        let file = self.file();
        if file.is_dir() {
            return Err(format!("tickets.json — папка, а не файл: {}", file.display()));
        }
        let unread = |e: std::io::Error| format!("tickets.json не прочитан: {e}");
        // три попытки через `pause`; «нет доступа» не повторяется (у C# это не IOException)
        let mut tries = 1;
        let bytes = loop {
            match read(&file) {
                Ok(b) => break b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied || tries == 3 => return Err(unread(e)),
                Err(_) => {
                    tries += 1;
                    std::thread::sleep(pause);
                }
            }
        };
        let text = crate::intraservice::charset::decode(&bytes, None);
        if text.trim() == "null" {
            return Ok(Vec::new()); // `?? new()` у C#: пустая доска, файл на месте
        }
        match parse_tickets(&text) {
            Ok(tickets) => Ok(tickets),
            // доска «только чтение» не откладывает (мьютекс не её), но и пустой молча не притворяется: причина — в шапке
            Err(e) if !may_move => Err(format!("tickets.json не прочитан: {e}")),
            Err(_) => {
                // не доска: откладываем как был (имя на эту секунду занято — поверх), доска начинается пустой
                let aside = self.dir.join(format!("tickets.json.corrupt-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
                std::fs::rename(&file, aside).map_err(unread)?;
                Ok(Vec::new())
            }
        }
    }

    /// Копия нынешнего файла за сегодня, если её ещё нет, и лишние старые — долой (по имени: `tickets-гггг-мм-дд.json`).
    pub fn backup(&self, today: NaiveDate) -> Result<(), String> {
        let file = self.file();
        if !file.exists() {
            return Ok(());
        }
        let dir = self.backup_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("папка backups не создана: {e}"))?;
        let copy = dir.join(format!("tickets-{}.json", today.format("%Y-%m-%d")));
        if copy.exists() {
            return Ok(());
        }
        std::fs::copy(&file, &copy).map_err(|e| format!("копия tickets.json за день не сделана: {e}"))?;
        let mut old: Vec<String> = std::fs::read_dir(&dir)
            .map_err(|e| format!("папка backups не читается: {e}"))?
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.starts_with("tickets-") && n.ends_with(".json"))
            .collect();
        old.sort_unstable_by(|a, b| b.cmp(a));
        for name in old.iter().skip(BACKUPS_KEPT) {
            let _ = std::fs::remove_file(dir.join(name)); // занят — удалится в другой день
        }
        Ok(())
    }

    /// Записать доску: во временный файл рядом, потом поверх `tickets.json`.
    pub fn write(&self, board: &Board) -> Result<(), String> {
        let file = self.file();
        let tmp = self.dir.join("tickets.json.tmp");
        let text = tickets_json(board)?;
        std::fs::write(&tmp, text).map_err(|e| format!("tickets.json не записан: {e}"))?;
        std::fs::rename(&tmp, &file).map_err(|e| format!("tickets.json не записан: {e}"))
    }
}
