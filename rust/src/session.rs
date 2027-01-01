//! Сообщения Windows, которых Slint не отдаёт (1.23.0). Их слушает своё окно, невидимое: доска может быть ещё не показана.
//!
//! - Конец сеанса: при выключении и выходе пользователя программу снимают без цикла событий — без этого диагностика каждый вечер считала бы её
//!   оборвавшейся. Приходит только окнам верхнего уровня.
//! - Таймер: отвечает ли поток окна. Таймеры Slint стоят, пока открыты меню значка, окно Windows «Сохранить как» или пока доску тащат мышью, — а
//!   таймер Windows идёт и тогда: он молчит, только когда поток и правда занят.

#[cfg(windows)]
mod imp {
    use std::cell::RefCell;
    use std::time::Duration;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, SetTimer, WINDOW_EX_STYLE, WM_ENDSESSION, WM_TIMER, WS_OVERLAPPED};
    use windows::core::w;

    const SUBCLASS_ID: usize = 0x5443;
    const TIMER_ID: usize = 1;

    struct Told {
        alive: Box<dyn Fn()>,
        ended: Box<dyn Fn()>,
    }

    thread_local! {
        static TOLD: RefCell<Option<Told>> = const { RefCell::new(None) };
    }

    unsafe extern "system" fn subclass(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
        TOLD.with(|told| {
            let told = told.borrow();
            match msg {
                WM_TIMER if wparam.0 == TIMER_ID => told.iter().for_each(|told| (told.alive)()),
                // 0 — выключение отменили
                WM_ENDSESSION if wparam.0 != 0 => told.iter().for_each(|told| (told.ended)()),
                _ => {}
            }
        });
        // SAFETY: те же значения, что дала Windows
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    /// Звать `alive` каждые `every`, пока поток окна отвечает, и `ended`, когда сеанс Windows кончается. Зовут в потоке окна: его цикл событий
    /// и разбирает сообщения. None — окно не создалось.
    pub fn watch(every: Duration, alive: impl Fn() + 'static, ended: impl Fn() + 'static) -> Option<HWND> {
        // SAFETY: имена — строки программы, указателей на своё нет; окно живёт до конца потока
        let hwnd = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("TicketBoard"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
        .ok()?;
        TOLD.with(|slot| *slot.borrow_mut() = Some(Told { alive: Box::new(alive), ended: Box::new(ended) }));
        // SAFETY: своё окно этого потока, `subclass` живёт до конца программы
        let heard = unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) }.as_bool();
        // SAFETY: своё окно этого потока; функции таймера нет — его сообщение разбирает `subclass`
        unsafe { SetTimer(Some(hwnd), TIMER_ID, every.as_millis() as u32, None) };
        heard.then_some(hwnd)
    }
}

#[cfg(windows)]
pub use imp::watch;

/// Не Windows (проверки на Linux): сообщать некому.
#[cfg(not(windows))]
pub fn watch(_every: std::time::Duration, _alive: impl Fn() + 'static, _ended: impl Fn() + 'static) -> Option<()> {
    None
}
