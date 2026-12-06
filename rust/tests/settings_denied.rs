//! Чтение `settings.json` с заменяемым чтением (шов `load_settings_with`, как `Store::load_with` у `tickets.json`): «занят» и «нет
//! доступа» под root не воспроизвести. C# `ReadText` повторяет только `IOException`; `UnauthorizedAccessException` — не она.
//! Шов, которого ещё нет: `pub fn load_settings_with(dir: &Path, read: &dyn Fn(&Path) -> io::Result<Vec<u8>>, pause: Duration)
//! -> (Settings, String)` — то же, что `load_settings`, с этим чтением и этой паузой.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use ticketboard::settings::*;

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tb-rs-settings-denied-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("settings.json"), "{\"WipLimit\": 4}").unwrap();
    dir
}

#[test]
fn a_denied_read_is_not_retried() {
    let dir = temp("denied");
    let calls = Cell::new(0);
    let read = |_: &Path| {
        calls.set(calls.get() + 1);
        Err(io::Error::new(io::ErrorKind::PermissionDenied, "Access to the path is denied."))
    };
    let clock = Instant::now();
    let (s, problem) = load_settings_with(&dir, &read, Duration::from_millis(400));
    assert_eq!(calls.get(), 1, "нет доступа — одна попытка (у C# это не IOException)");
    assert!(clock.elapsed() < Duration::from_millis(400), "и без паузы");
    let prefix = "settings.json не прочитан — перезапустите приложение; пока настройки по умолчанию, файл не затирается. ";
    assert_eq!(problem, format!("{prefix}Access to the path is denied."));
    assert_eq!(s, Settings::default());
    assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), "{\"WipLimit\": 4}", "файл не тронут");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "ничего не отложено и не записано");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_busy_read_is_retried_three_times_with_the_pause_between() {
    let dir = temp("busy");
    let calls = Cell::new(0);
    let read = |_: &Path| {
        calls.set(calls.get() + 1);
        Err(io::Error::other("занят другим процессом"))
    };
    let pause = Duration::from_millis(60);
    let clock = Instant::now();
    let (_, problem) = load_settings_with(&dir, &read, pause);
    assert_eq!(calls.get(), 3, "три попытки");
    assert!(clock.elapsed() >= pause * 2, "две паузы между тремя попытками: {:?}", clock.elapsed());
    assert!(problem.ends_with("занят другим процессом"), "причина — из ошибки чтения: {problem}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_read_that_succeeds_on_the_second_try_gives_the_values() {
    let dir = temp("second");
    let calls = Cell::new(0);
    let read = |p: &Path| {
        calls.set(calls.get() + 1);
        if calls.get() < 2 { Err(io::Error::other("занят")) } else { fs::read(p) }
    };
    let (s, problem) = load_settings_with(&dir, &read, Duration::from_millis(10));
    assert_eq!((calls.get(), s.wip_limit, problem.as_str()), (2, 4, ""));
    fs::remove_dir_all(&dir).unwrap();
}
