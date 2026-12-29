//! Текст из буфера обмена — для быстрого добавления (скопировал ссылку в браузере → клавиша → Enter). Через уже
//! подключённый `windows`, без своей библиотеки. Буфер занят или в нём не текст — None.

use std::path::PathBuf;

/// Что лежит в буфере для заметки с файлом (1.15.0). Слова — без самих слов: их вставляет поле, где стоит курсор.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pasted {
    /// Файлы из Проводника.
    Files(Vec<PathBuf>),
    Text,
    /// Картинка — байты PNG.
    Picture(Vec<u8>),
    Nothing,
    /// Буфер держит другая программа.
    Busy,
}

/// В каком виде буфер что-то предлагает: `CF_HDROP`, слова, «PNG», `CF_DIB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Files,
    Text,
    Png,
    Dib,
}

/// Что лежит в буфере обмена. Не Windows — слова: их вставляет само поле.
// ponytail: заготовка — всегда слова
pub fn pasted() -> Pasted {
    Pasted::Text
}

/// Что взять, когда предложено несколько видов сразу.
// ponytail: заготовка — ничего
pub fn first(offered: &[Kind]) -> Option<Kind> {
    let _ = offered;
    None
}

/// Начинаются ли байты как PNG.
// ponytail: заготовка — никогда
pub fn is_png(bytes: &[u8]) -> bool {
    let _ = bytes;
    false
}

/// Файл BMP из `CF_DIB` (картинка без заголовка файла); заголовок обещает больше, чем есть байтов, — None.
// ponytail: заготовка — всегда None
pub fn bmp_of_dib(dib: &[u8]) -> Option<Vec<u8>> {
    let _ = dib;
    None
}

#[cfg(windows)]
pub fn text() -> Option<String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    // SAFETY: буфер открыт и закрыт здесь же; данные читаются не дальше их размера и до первого нуля
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let data: HANDLE = GetClipboardData(CF_UNICODETEXT).ok()?;
            let global = HGLOBAL(data.0);
            let ptr = GlobalLock(global) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let units = GlobalSize(global) / 2;
            let slice = std::slice::from_raw_parts(ptr, units);
            let len = slice.iter().position(|&c| c == 0).unwrap_or(units);
            let s = String::from_utf16_lossy(&slice[..len]);
            let _ = GlobalUnlock(global);
            Some(s)
        })();
        let _ = CloseClipboard();
        text
    }
}

#[cfg(not(windows))]
pub fn text() -> Option<String> {
    None
}

/// Текст — в буфер обмена (`ClipboardWatcher.TrySetText`): «Копировать» в окне поиска. Буфер держит другая программа (менеджер
/// буфера, перенаправление RDP) — до пяти попыток через 40 мс, как у C#; не вышло — false (пусть нажмут ещё раз).
#[cfg(windows)]
pub fn set_text(text: &str) -> bool {
    (0..5).any(|attempt| {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        set_once(text)
    })
}

#[cfg(windows)]
fn set_once(text: &str) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: память выделена под units целиком и заполнена до разблокировки; отдана буферу — ею владеет он, не отдана —
    // освобождается здесь; буфер открыт и закрыт здесь же
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let done = (|| {
            EmptyClipboard().ok()?;
            let global = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).ok()?;
            let ptr = GlobalLock(global) as *mut u16;
            if ptr.is_null() {
                let _ = GlobalFree(Some(global));
                return None;
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
            let _ = GlobalUnlock(global);
            if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(global.0))).is_err() {
                let _ = GlobalFree(Some(global));
                return None;
            }
            Some(())
        })();
        let _ = CloseClipboard();
        done.is_some()
    }
}

#[cfg(not(windows))]
pub fn set_text(_text: &str) -> bool {
    false
}

/// Счётчик буфера обмена (`ClipboardWatcher.SequenceNumber`): растёт при каждой смене содержимого; не Windows — 0.
#[cfg(windows)]
pub fn sequence() -> u32 {
    // SAFETY: вызов без аргументов и без указателей
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
pub fn sequence() -> u32 {
    0
}
