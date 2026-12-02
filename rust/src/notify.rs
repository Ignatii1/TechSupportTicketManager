//! Уведомление у значка в трее (`App.ShowTrayNotification`): всплывающее сообщение Windows и щелчок по нему.
//!
//! ponytail: у `SystemTrayIcon` Slint 1.18 уведомлений нет — сообщение ставится на его же значок (`NIM_MODIFY` + `NIF_INFO`),
//! а щелчок (`NIN_BALLOONUSERCLICK`) ловится подклассом его скрытого окна. Опирается на устройство трея Slint: класс окна
//! `SlintSystemTrayWindow`, номер значка 1, сообщение `WM_APP + 1` (`i-slint-core/items/system_tray/windows.rs`). Обновили
//! Slint — перепроверить: проверка `tray_window_is_found` (Windows CI) ищет окно; не нашлось — уведомлений нет (в лог раз),
//! строка в заголовке доски остаётся.

/// Текст для поля Windows фиксированной длины: не больше `max` единиц UTF-16 (знак, что не влезает целиком, не режем
/// пополам), без завершающего нуля.
pub fn fit(text: &str, max: usize) -> Vec<u16> {
    let mut out = Vec::new();
    for c in text.chars() {
        let mut buf = [0u16; 2];
        let units = c.encode_utf16(&mut buf);
        if out.len() + units.len() > max {
            break;
        }
        out.extend_from_slice(units);
    }
    out
}

/// Заглушка карточки 5-F: настоящий `clip` — как `Cut` у C# (в единицах UTF-16, «…», без невидимых знаков).
pub fn clip(_text: &str, _max: usize) -> String {
    String::new()
}

#[cfg(windows)]
mod imp {
    use super::fit;
    use std::cell::RefCell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::Shell::{
        DefSubclassProc, NIF_INFO, NIIF_INFO, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, SetWindowSubclass, Shell_NotifyIconW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE, WM_APP};
    use windows::core::w;

    const TRAY_UID: u32 = 1;
    const WM_TRAYICON: u32 = WM_APP + 1;
    const SUBCLASS_ID: usize = 0x5442; // «TB»

    thread_local! {
        /// Что сделать по щелчку на последнем уведомлении: у Windows щелчок не говорит, по какому.
        static CLICK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    /// Скрытое окно значка Slint в этом процессе: окна-сообщения других программ с тем же классом не наши.
    pub fn tray_window() -> Option<HWND> {
        let me = unsafe { GetCurrentProcessId() };
        let mut after: Option<HWND> = None;
        loop {
            let hwnd = unsafe { FindWindowExW(Some(HWND_MESSAGE), after, w!("SlintSystemTrayWindow"), None) }.ok()?;
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid == me {
                return Some(hwnd);
            }
            after = Some(hwnd);
        }
    }

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
        if msg == WM_TRAYICON && (lparam.0 as u32 & 0xFFFF) == NIN_BALLOONUSERCLICK {
            CLICK.with(|c| {
                if let Some(f) = c.borrow().as_ref() {
                    f();
                }
            });
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Показать уведомление; щелчок — `click`. false — окна значка нет (трей Slint устроен иначе) или Windows отказала.
    pub fn show(title: &str, text: &str, click: Box<dyn Fn()>) -> bool {
        let Some(hwnd) = tray_window() else { return false };
        CLICK.with(|c| *c.borrow_mut() = Some(click));
        // подкласс ставится раз: тот же номер — Windows просто обновит данные
        let _ = unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) };
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        let t = fit(title, data.szInfoTitle.len() - 1);
        data.szInfoTitle[..t.len()].copy_from_slice(&t);
        let b = fit(text, data.szInfo.len() - 1);
        data.szInfo[..b.len()].copy_from_slice(&b);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
    }
}

#[cfg(windows)]
pub use imp::{show, tray_window};

/// Не Windows (проверки на Linux): уведомлений нет.
#[cfg(not(windows))]
pub fn show(_title: &str, _text: &str, _click: Box<dyn Fn()>) -> bool {
    false
}
