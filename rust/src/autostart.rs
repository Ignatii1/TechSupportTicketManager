//! Автозапуск через HKCU\...\Run, без прав администратора — как `AutostartService` у C#: то же имя значения, поэтому запись
//! C# переходит на этот exe (одно приложение за раз).

use std::path::Path;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "TicketBoard";

/// Текст значения: путь в кавычках (в нём бывают пробелы) и `--minimized` — запуск сразу в трей.
pub fn value(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

/// Запись есть (путь не сверяется, как у C#: `GetValue is string`).
#[cfg(windows)]
pub fn is_enabled() -> bool {
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::HSTRING;
    let mut key = Default::default();
    // SAFETY: строки живут до конца вызова, ключ закрывается ниже
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(RUN_KEY), None, KEY_READ, &mut key).is_err() {
            return false;
        }
        let mut kind = Default::default();
        let found = RegQueryValueExW(key, &HSTRING::from(VALUE_NAME), None, Some(&mut kind), None, None);
        let _ = RegCloseKey(key);
        found.is_ok() && (kind == REG_SZ || kind == REG_EXPAND_SZ) // как `is string` у C#: и REG_EXPAND_SZ
    }
}

/// Включить (записать значение для этого exe) или выключить (удалить; нет значения — не ошибка). Err — текст для журнала.
#[cfg(windows)]
pub fn set(enabled: bool) -> Result<(), String> {
    use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
    };
    use windows::core::HSTRING;
    let mut key = Default::default();
    // SAFETY: строки живут до конца вызова, ключ закрывается ниже
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .ok()
        .map_err(|e| format!("автозапуск: ключ Run не открылся: {e}"))?;
        let done = if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("автозапуск: путь к exe неизвестен: {e}"))?;
            let text = HSTRING::from(value(&exe));
            let bytes = std::slice::from_raw_parts(text.as_ptr() as *const u8, (text.len() + 1) * 2); // с завершающим нулём
            RegSetValueExW(key, &HSTRING::from(VALUE_NAME), None, REG_SZ, Some(bytes)).ok()
        } else {
            match RegDeleteValueW(key, &HSTRING::from(VALUE_NAME)) {
                e if e == ERROR_FILE_NOT_FOUND => Ok(()),
                e => e.ok(),
            }
        };
        let _ = RegCloseKey(key);
        done.map_err(|e| format!("автозапуск: запись в реестр не удалась: {e}"))
    }
}

/// Не Windows (проверки на Linux): реестра нет.
#[cfg(not(windows))]
pub fn is_enabled() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_enabled: bool) -> Result<(), String> {
    Ok(())
}
