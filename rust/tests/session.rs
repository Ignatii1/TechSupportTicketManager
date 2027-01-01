//! Сообщения Windows, которых Slint не отдаёт (1.23.0): конец сеанса — не обрыв, таймер говорит, что поток отвечает. Окно и сообщения — настоящие,
//! поэтому проверка только на Windows (CI).
#![cfg(windows)]

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use ticketboard::session;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GA_ROOT, GetAncestor, GetMessageW, IsWindowVisible, MSG, SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION,
};

#[test]
fn the_hidden_window_hears_the_timer_and_the_end_of_the_session() {
    let (alive, ended) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let (a, e) = (alive.clone(), ended.clone());
    let add = |n: &Cell<i32>| n.set(n.get() + 1);
    let hwnd = session::watch(Duration::from_millis(20), move || add(&a), move || add(&e)).expect("окно не создалось");

    // любой цикл сообщений — и чужой, пока открыто меню, — отдаёт таймер окну
    let began = Instant::now();
    while alive.get() < 3 && began.elapsed() < Duration::from_secs(10) {
        let mut msg = MSG::default();
        // SAFETY: `msg` живёт до конца вызовов
        unsafe {
            let _ = GetMessageW(&mut msg, None, 0, 0);
            DispatchMessageW(&msg);
        }
    }
    assert!(alive.get() >= 3, "таймер молчит");
    assert_eq!(ended.get(), 0);

    // SAFETY: своё окно этого потока, указателей нет
    let send = |msg, sure: usize| unsafe { SendMessageW(hwnd, msg, Some(WPARAM(sure)), Some(LPARAM(0))) };
    assert_eq!(send(WM_QUERYENDSESSION, 0).0, 1, "выключению не мешаем");
    send(WM_ENDSESSION, 0);
    assert_eq!(ended.get(), 0, "выключение отменили");
    send(WM_ENDSESSION, 1);
    assert_eq!(ended.get(), 1);

    // конец сеанса приходит окнам верхнего уровня; видеть его человеку незачем
    // SAFETY: своё окно этого потока
    unsafe {
        assert_eq!(GetAncestor(hwnd, GA_ROOT), hwnd);
        assert!(!IsWindowVisible(hwnd).as_bool());
    }
}
