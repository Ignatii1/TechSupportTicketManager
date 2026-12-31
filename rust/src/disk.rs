//! Файлы на диске без знания о базе знаний: запись через временный файл с повторами, подмена файла, уборка оборванных
//! временных (`KnowledgeExport.WriteAtomic`, `MoveWhenFreeAsync`, `SweepTemps`). Их зовут и выгрузка, и отметки автообновления.

use crate::rules::fold;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Паузы перед повторами записи, когда файл на миг держит антивирус или индексатор Windows (`WriteRetryDelays`).
pub const WRITE_RETRY: [Duration; 3] = [Duration::from_millis(100), Duration::from_millis(300), Duration::from_secs(1)];
/// Старше — точно не пишется сейчас: убираем (`StaleTemp`).
const STALE_TEMP: Duration = Duration::from_secs(10 * 60);

/// Кусок, которым ждут паузу, слушая «Остановить».
const SLICE: Duration = Duration::from_millis(10);

/// Подождать `pause` кусками; false — `stop` сказал «хватит», пока ждали.
pub fn pause_unless(pause: Duration, stop: &dyn Fn() -> bool) -> bool {
    let until = Instant::now() + pause;
    while Instant::now() < until {
        if stop() {
            return false;
        }
        std::thread::sleep(until.saturating_duration_since(Instant::now()).min(SLICE));
    }
    true
}

/// Временный файл рядом с местом файла: «номер — имя.1a2b.tmp» (`FileTemp`), «X.md.1a2b.tmp» у записи.
pub fn file_temp(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(format!(".{}.tmp", random4()));
    PathBuf::from(name)
}

/// Подменить закачанным файлом место вложения; занято на время — повтор после пауз записи (`MoveWhenFreeAsync`).
/// `mv` — сама подмена (`fs::rename`; у проверок — занятый файл, его на Linux не устроить).
pub fn move_into_place(from: &Path, to: &Path, mv: fn(&Path, &Path) -> io::Result<()>, stop: &dyn Fn() -> bool) -> io::Result<()> {
    move_when_free_until(from, to, &mv, &WRITE_RETRY, stop)
}

/// Подменить файл только что закрытым временным: антивирус или индексатор может держать его миг — подмена повторяется после
/// пауз, как у `write_atomic`; `mv` — подмена самой подмены (`MoveFile` у C#), занятый файл на Linux не устроить
/// (`MoveWhenFreeAsync`).
#[cfg(test)]
fn move_when_free(from: &Path, to: &Path, mv: &dyn Fn(&Path, &Path) -> io::Result<()>, pauses: &[Duration]) -> io::Result<()> {
    move_when_free_until(from, to, mv, pauses, &|| false)
}

/// `move_when_free`, но паузы слушают «Остановить» (`stop`): остановили — `Interrupted`, временный убирает тот, кто звал.
pub fn move_when_free_until(
    from: &Path,
    to: &Path,
    mv: &dyn Fn(&Path, &Path) -> io::Result<()>,
    pauses: &[Duration],
    stop: &dyn Fn() -> bool,
) -> io::Result<()> {
    for pause in pauses {
        match mv(from, to) {
            Err(e) if is_busy(&e) => {
                // паузу ждём кусками: остановили — ждать нечего (у C# — `Task.Delay(…, ct)`)
                if !pause_unless(*pause, stop) {
                    return Err(io::Error::from(io::ErrorKind::Interrupted));
                }
            }
            result => return result,
        }
    }
    mv(from, to)
}

/// Файл занят на время: нарушение совместного доступа (32) или блокировки (33) в Windows, отказ в доступе. Другая ошибка (на
/// месте файла папка, диск полон, путь длинный) от повтора не пройдёт (`IsBusy`).
pub fn is_busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied || matches!(e.raw_os_error(), Some(32 | 33))
}

/// Четыре шестнадцатеричных знака — имя временного своё у каждой попытки: оставшийся от сбоя или чужой «X.md.tmp» записи не
/// мешает.
pub fn random4() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(N.fetch_add(1, Ordering::Relaxed));
    format!("{:04x}", h.finish() & 0xFFFF)
}

/// Сначала во временный файл («X.md.1a2b.tmp»), потом подменой: оборванная запись не оставит полфайла. Не вышло — временный
/// убираем. Занят на время (антивирус, индексатор) — повторяем после пауз: временный пишется заново, только если занят был он
/// сам, а занят файл на месте — повторяется одна подмена. UTF-8 без метки (`WriteAtomic`).
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    write_atomic_with(path, text.as_bytes(), |tmp, bytes| fs::write(tmp, bytes), |from, to| fs::rename(from, to), &WRITE_RETRY)
}

/// Записать файл заявки не дало то, что лежит на его месте: временный рядом записался (`PathBlockedException`). Текст — прежней
/// ошибки; не записался и временный — беда папки (диск полон, нет доступа), её ошибка остаётся как есть.
#[derive(Debug)]
struct PathBlocked(io::Error);

impl std::fmt::Display for PathBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for PathBlocked {}

/// Ошибка записи — «путь занят» (`ex is PathBlockedException`).
pub fn is_path_blocked(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<PathBlocked>())
}

/// `write_atomic` для таблицы: дата записи файла — начало записи, а не конец (`FromStart`). Временный файл создаётся первым,
/// его дата (по часам файловой системы — тем же, что у файлов заявок, даже на сетевом диске) запоминается; `build` собирает
/// байты уже после этого, и дата возвращается временному перед подменой: файл заявки, что поменялся, пока собиралась таблица,
/// окажется новее её, и его месяц перечитается в следующий раз. `build`: `None` — остановили, ничего не пишется (`Ok(false)`);
/// ошибка — как у записи: занят на время (и месяц, что она читала) — собирается заново после паузы, как у C# `WriteAtomic`.
pub fn write_atomic_from_start(path: &Path, mut build: impl FnMut() -> io::Result<Option<Vec<u8>>>) -> io::Result<bool> {
    use std::io::Write;
    let mut stopped = false;
    let result = write_atomic_with(
        path,
        &[],
        |tmp, _| {
            let mut file = fs::File::create(tmp)?;
            let start = file.metadata()?.modified()?;
            let Some(bytes) = build()? else {
                stopped = true;
                return Err(io::Error::other("остановлено"));
            };
            file.write_all(&bytes)?;
            file.set_modified(start)
        },
        |from, to| fs::rename(from, to),
        &WRITE_RETRY,
    );
    match result {
        Ok(()) => Ok(true),
        Err(_) if stopped => Ok(false),
        Err(e) => Err(e),
    }
}

/// `write_atomic` с подменой записи, переименования и пауз: занятый на время файл на Linux не устроить, а повтор проверить
/// надо.
pub fn write_atomic_with(
    path: &Path,
    bytes: &[u8],
    mut write: impl FnMut(&Path, &[u8]) -> io::Result<()>,
    mut rename: impl FnMut(&Path, &Path) -> io::Result<()>,
    pauses: &[Duration],
) -> io::Result<()> {
    let mut attempt = 0;
    let tmp = loop {
        let tmp = file_temp(path);
        match write(&tmp, bytes) {
            Ok(()) => break tmp,
            Err(e) => {
                // временный не удалился — уберёт `sweep`; важна ошибка записи
                let _ = fs::remove_file(&tmp);
                if !is_busy(&e) || attempt >= pauses.len() {
                    return Err(e);
                }
            }
        }
        std::thread::sleep(pauses[attempt]);
        attempt += 1;
    };
    for pause in pauses.iter().map(Some).chain([None]) {
        // на Windows rename заменяет существующий файл (MoveFileEx с заменой)
        match (rename(&tmp, path), pause) {
            (Ok(()), _) => return Ok(()),
            (Err(e), Some(pause)) if is_busy(&e) => std::thread::sleep(*pause),
            (Err(e), _) => {
                // временный не удалился — уберёт `sweep`; важна ошибка записи
                let _ = fs::remove_file(&tmp);
                // временный записался, подмена — нет: мешает то, что на месте самого файла (`PathBlockedException`)
                return Err(io::Error::new(e.kind(), PathBlocked(e)));
            }
        }
    }
    unreachable!("последний круг без паузы возвращает результат")
}

// ---------- оборванные записи ----------

/// Имя после «.xxxx.tmp»: четыре шестнадцатеричных знака; что осталось до них — основа (маленькие буквы: сравнение без
/// регистра).
pub fn temp_base(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".tmp")?;
    let at = stem.len().checked_sub(5)?;
    let hex = stem.get(at..)?;
    (hex.starts_with('.') && hex[1..].bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then(|| stem[..at].to_string())
}

pub fn sweep_with(folder: &Path, ours: impl Fn(&str) -> bool) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !fold(&name).ends_with(".TMP") || !ours(&name) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|age| age > STALE_TEMP));
        if stale {
            // занят — удалится в другой заход
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Временная папка проверки (без неё `Drop` не убрал бы за упавшей проверкой — убирает следующий запуск тем же именем).
    fn tmp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tb-disk-unit-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_busy_file_is_a_sharing_violation_a_lock_or_a_refusal_and_nothing_else() {
        assert!(is_busy(&io::Error::from(io::ErrorKind::PermissionDenied)));
        assert!(is_busy(&io::Error::from_raw_os_error(32)));
        assert!(is_busy(&io::Error::from_raw_os_error(33)));
        assert!(!is_busy(&io::Error::from(io::ErrorKind::NotFound)));
        assert!(!is_busy(&io::Error::from_raw_os_error(2)));
        assert!(!is_busy(&io::Error::other("диск полон")));
    }

    #[test]
    fn the_temp_suffix_is_four_hex_digits() {
        for _ in 0..50 {
            let s = random4();
            assert!(s.len() == 4 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{s:?}");
        }
    }

    /// Подставная запись или подмена: первые `busy` вызовов — «занят» (или `fail` — другая ошибка), дальше — настоящая.
    struct Flaky {
        calls: usize,
        busy: usize,
        fail: bool,
    }

    impl Flaky {
        fn new(busy: usize, fail: bool) -> Self {
            Flaky { calls: 0, busy, fail }
        }

        fn next(&mut self) -> Option<io::Error> {
            self.calls += 1;
            if self.calls > self.busy {
                None
            } else if self.fail {
                Some(io::Error::other("диск полон"))
            } else {
                Some(io::Error::from(io::ErrorKind::PermissionDenied))
            }
        }
    }

    const NO_PAUSES: [Duration; 3] = [Duration::ZERO; 3];

    /// Запись через подставные: (итог, вызовов записи, вызовов подмены, что лежит в папке).
    fn write_flaky(tag: &str, mut w: Flaky, mut r: Flaky) -> (io::Result<()>, usize, usize, Vec<String>) {
        let dir = tmp(tag);
        let path = dir.join("1 — заявка.md");
        let result = write_atomic_with(
            &path,
            "текст".as_bytes(),
            |tmp, bytes| w.next().map_or_else(|| fs::write(tmp, bytes), Err),
            |from, to| r.next().map_or_else(|| fs::rename(from, to), Err),
            &NO_PAUSES,
        );
        let mut names: Vec<String> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let _ = fs::remove_dir_all(&dir);
        (result, w.calls, r.calls, names)
    }

    #[test]
    fn busy_temp_is_written_again_after_pauses() {
        // временный занят дважды — третья попытка ложится, подмена одна
        let (result, writes, renames, names) = write_flaky("busy-write", Flaky::new(2, false), Flaky::new(0, false));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!((writes, renames, names), (3, 1, vec!["1 — заявка.md".to_string()]));
    }

    #[test]
    fn busy_temp_gives_up_after_the_last_pause() {
        // занят дольше всех пауз: попытка и по одной после каждой паузы, потом ошибка; подменять нечего
        let (result, writes, renames, names) = write_flaky("busy-write-long", Flaky::new(10, false), Flaky::new(0, false));
        assert_eq!(result.map_err(|e| e.kind()), Err(io::ErrorKind::PermissionDenied));
        assert_eq!((writes, renames, names), (1 + NO_PAUSES.len(), 0, Vec::<String>::new()));
    }

    #[test]
    fn other_temp_error_is_not_retried() {
        // не «занят» (диск полон) — от повтора не пройдёт, сразу ошибка
        let (result, writes, renames, _) = write_flaky("full-write", Flaky::new(10, true), Flaky::new(0, false));
        assert_eq!(result.map_err(|e| e.to_string()), Err("диск полон".to_string()));
        assert_eq!((writes, renames), (1, 0));
    }

    #[test]
    fn busy_target_repeats_only_the_rename() {
        // файл на месте занят (открыт) дважды — временный не пишется заново, повторяется подмена
        let (result, writes, renames, names) = write_flaky("busy-rename", Flaky::new(0, false), Flaky::new(2, false));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!((writes, renames, names), (1, 3, vec!["1 — заявка.md".to_string()]));
    }

    #[test]
    fn busy_target_gives_up_and_removes_the_temp() {
        // занят дольше всех пауз: подмена и по одной после каждой паузы, ошибка, временный убран
        let (result, writes, renames, names) = write_flaky("busy-rename-long", Flaky::new(0, false), Flaky::new(10, false));
        assert_eq!(result.map_err(|e| e.kind()), Err(io::ErrorKind::PermissionDenied));
        assert_eq!((writes, renames, names), (1, 1 + NO_PAUSES.len(), Vec::<String>::new()));
    }

    #[test]
    fn other_rename_error_is_not_retried_and_removes_the_temp() {
        let (result, writes, renames, names) = write_flaky("full-rename", Flaky::new(0, false), Flaky::new(10, true));
        assert_eq!(result.map_err(|e| e.to_string()), Err("диск полон".to_string()));
        assert_eq!((writes, renames, names), (1, 1, Vec::<String>::new()));
    }

    #[test]
    fn a_busy_build_is_built_again() {
        // занят на время месяц или прежняя таблица, пока собиралась (антивирус, Excel): как C# `WriteAtomic` — собрать ещё раз,
        // а не сказать «остановлено», когда никто не останавливал
        let dir = tmp("busy-build");
        let path = dir.join("tickets.csv");
        let calls = std::cell::Cell::new(0);
        let wrote = write_atomic_from_start(&path, || {
            calls.set(calls.get() + 1);
            if calls.get() == 1 {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "месяц занят"))
            } else {
                Ok(Some(b"id;title\r\n".to_vec()))
            }
        });
        assert!(matches!(wrote, Ok(true)), "{wrote:?}");
        assert_eq!(calls.get(), 2, "собрана второй раз");
        assert_eq!(fs::read(&path).unwrap(), b"id;title\r\n");
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "временных не осталось: {left:?}");
        // занят всё время — ошибка своя, а не «остановлено»
        let e = write_atomic_from_start(&dir.join("other.csv"), || Err(io::Error::new(io::ErrorKind::PermissionDenied, "месяц занят")))
            .unwrap_err();
        assert_eq!(e.to_string(), "месяц занят");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stop_ends_the_wait_for_a_busy_file() {
        // C# `MoveWhenFreeAsync`: паузы — `Task.Delay(…, ct)`; остановили — ждать нечего, а вложение после «Остановить» легло бы
        let dir = tmp("busy-stop");
        let (from, to) = (dir.join("9941 — занят.txt.ab12.tmp"), dir.join("9941 — занят.txt"));
        fs::write(&from, "x").unwrap();
        let calls = std::cell::Cell::new(0);
        let started = std::time::Instant::now();
        let result = move_when_free_until(
            &from,
            &to,
            &|_, _| {
                calls.set(calls.get() + 1);
                Err(io::Error::from_raw_os_error(32))
            },
            &[Duration::from_millis(500); 3],
            &|| calls.get() >= 1,
        );
        assert_eq!(result.map_err(|e| e.kind()), Err(io::ErrorKind::Interrupted));
        assert_eq!(calls.get(), 1, "после остановки не пробуем");
        assert!(started.elapsed() < Duration::from_millis(400), "и не ждём пауз");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Подмена переименования: первые `busy` вызовов — «занят» (код 32 — нарушение совместного доступа, как у C#), или `fail` —
    /// другая ошибка, дальше — настоящая. (Итог, вызовов, остался ли временный, что лежит на месте.)
    fn move_flaky(tag: &str, busy: usize, fail: bool, pauses: &[Duration]) -> (io::Result<()>, usize, bool, Option<String>) {
        let dir = tmp(tag);
        let (from, to) = (dir.join("9940 — занят.txt.ab12.tmp"), dir.join("9940 — занят.txt"));
        fs::write(&from, "содержимое").unwrap();
        let calls = std::cell::Cell::new(0);
        let result = move_when_free(
            &from,
            &to,
            &|a, b| {
                calls.set(calls.get() + 1);
                match (calls.get() <= busy, fail) {
                    (true, true) => Err(io::Error::other("диск полон")),
                    (true, false) => Err(io::Error::from_raw_os_error(32)),
                    (false, _) => fs::rename(a, b),
                }
            },
            pauses,
        );
        let placed = fs::read_to_string(&to).ok();
        let left = from.exists();
        let _ = fs::remove_dir_all(&dir);
        (result, calls.get(), left, placed)
    }

    #[test]
    fn a_busy_move_is_repeated_and_the_file_lands() {
        // C# 619: подмена занята дважды (нарушение совместного доступа) — третья проходит: `moves == 3`, файл на месте
        let (result, calls, temp_left, placed) = move_flaky("move-busy", 2, false, &NO_PAUSES);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!((calls, temp_left, placed.as_deref()), (3, false, Some("содержимое")));
    }

    #[test]
    fn a_move_that_stays_busy_gives_up_after_the_last_pause() {
        // `attempt < WriteRetryDelays.Length`: попытка и по одной после каждой из трёх пауз — четыре; потом ошибка как есть
        let (result, calls, temp_left, placed) = move_flaky("move-busy-long", 100, false, &NO_PAUSES);
        assert_eq!(result.map_err(|e| e.raw_os_error()), Err(Some(32)));
        assert_eq!((calls, temp_left, placed), (1 + NO_PAUSES.len(), true, None), "временный убирает тот, кто скачивал");
    }

    #[test]
    fn a_move_that_fails_for_another_reason_is_not_retried() {
        // `IsBusy`: диск полон, на месте папка — от повтора не пройдёт
        let (result, calls, _, placed) = move_flaky("move-full", 100, true, &NO_PAUSES);
        assert_eq!(result.map_err(|e| e.to_string()), Err("диск полон".to_string()));
        assert_eq!((calls, placed), (1, None));
    }

    #[test]
    fn a_busy_move_waits_for_each_pause() {
        // паузы — настоящие: три по 25 мс — не меньше 75 мс (нижняя граница не мигает на медленной машине)
        let started = std::time::Instant::now();
        let (result, calls, _, _) = move_flaky("move-pauses", 3, false, &[Duration::from_millis(25); 3]);
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(calls, 4);
        assert!(started.elapsed() >= Duration::from_millis(75), "паузы не выдержаны: {:?}", started.elapsed());
    }
}
