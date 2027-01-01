//! Конец сеанса Windows (1.23.0): при выключении и выходе пользователя программу снимают без цикла событий, и без этого диагностика каждый вечер
//! считала бы её оборвавшейся. Сообщение о конце сеанса получают только окна верхнего уровня, а доска может быть ещё не показана — поэтому
//! окно своё, невидимое.

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WM_ENDSESSION, WS_OVERLAPPED};
    use windows::core::w;

    const SUBCLASS_ID: usize = 0x5443;

    thread_local! {
        static ENDED: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
        // 0 — выключение отменили
        if msg == WM_ENDSESSION && wparam.0 != 0 {
            ENDED.with(|ended| ended.borrow().iter().for_each(|ended| ended()));
        }
        // SAFETY: те же значения, что дала Windows
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Позвать `ended`, когда сеанс Windows кончается. Зовут в потоке окна: его цикл событий и разбирает сообщение. None — окно не создалось.
    pub fn watch(ended: impl Fn() + 'static) -> Option<HWND> {
        // SAFETY: имена — строки программы, указателей на своё нет; окно живёт до конца потока
        let hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("TicketBoard"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
        .ok()?;
        ENDED.with(|slot| *slot.borrow_mut() = Some(Box::new(ended)));
        // SAFETY: своё окно этого потока, `subclass` живёт до конца программы
        unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) }.as_bool().then_some(hwnd)
    }
}

#[cfg(windows)]
pub use imp::watch;

/// Не Windows (проверки на Linux): сообщать некому.
#[cfg(not(windows))]
pub fn watch(_ended: impl Fn() + 'static) -> Option<()> {
    None
}
