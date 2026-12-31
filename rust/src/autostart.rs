//! Автозапуск через HKCU\...\Run, без прав администратора — как `AutostartService` у C#: то же имя значения, поэтому запись
//! C# переходит на этот exe (одно приложение за раз).

use std::path::Path;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "TicketBoard";

/// Текст значения: путь в кавычках (в нём бывают пробелы) и `--minimized` — запуск сразу в трей.
pub fn value(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

/// Перевести ли запись автозапуска на этот exe: она ведёт на другой exe той же папки (та же доска — 1.0 положили рядом с
/// пре-релизом или C#-версией). Копия в другой папке чужую запись не трогает. Пути Windows — без учёта регистра.
pub fn repoint(stored: &str, exe: &str) -> bool {
    let stored = stored.trim();
    // путь — в кавычках (так пишут обе версии); без кавычек — до « --»
    let path = match stored.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => stored.split(" --").next().unwrap_or("").trim(),
    };
    let folder = |p: &str| p.rfind(['\\', '/']).map(|i| p[..i].to_lowercase());
    !path.is_empty() && path.to_lowercase() != exe.to_lowercase() && folder(path).is_some() && folder(path) == folder(exe)
}

/// Что записано в автозапуске сейчас (нет записи или не строка — None).
#[cfg(windows)]
pub fn stored() -> Option<String> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::HSTRING;
    let mut buffer = vec![0u16; 1024];
    let mut size = (buffer.len() * 2) as u32;
    // SAFETY: буфер и его размер в байтах — свои, строки живут до конца вызова
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN_KEY),
            &HSTRING::from(VALUE_NAME),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if found.is_err() {
        return None;
    }
    let len = (size as usize / 2).min(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]).trim_end_matches('\0').to_string())
}

/// Не Windows: реестра нет.
#[cfg(not(windows))]
pub fn stored() -> Option<String> {
    None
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
        // свой открытый ключ: закрыть его нельзя только по нашей ошибке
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
        // свой открытый ключ: закрыть его нельзя только по нашей ошибке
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
