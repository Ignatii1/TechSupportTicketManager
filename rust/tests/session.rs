//! Конец сеанса Windows (1.23.0): выключение — не обрыв. Окно и сообщение — настоящие, поэтому проверка только на Windows (CI).
#![cfg(windows)]

use std::cell::Cell;
use std::rc::Rc;
use ticketboard::session;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, IsWindowVisible, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION};

#[test]
fn the_end_of_the_session_is_heard_once_it_really_ends() {
    let ended = Rc::new(Cell::new(0));
    let count = ended.clone();
    let hwnd = session::watch(move || count.set(count.get() + 1)).expect("окно не создалось");
    // SAFETY: своё окно этого потока, указателей нет
    let send = |msg, sure: usize| unsafe { SendMessageW(hwnd, msg, Some(WPARAM(sure)), Some(LPARAM(0))) };
    assert_eq!(send(WM_QUERYENDSESSION, 0).0, 1, "выключению не мешаем");
    send(WM_ENDSESSION, 0);
    assert_eq!(ended.get(), 0, "выключение отменили");
    send(WM_ENDSESSION, 1);
    assert_eq!(ended.get(), 1);
    // сообщение о конце сеанса приходит окнам верхнего уровня; видеть его человеку незачем
    // SAFETY: своё окно этого потока
    unsafe {
        assert_eq!(GetAncestor(hwnd, GA_ROOT), hwnd);
        assert!(!IsWindowVisible(hwnd).as_bool());
    }
}
