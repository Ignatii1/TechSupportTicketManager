//! Какое нажатие глобальной клавиши — наше (карточка А2-6, п. 1): обработчик событий `global-hotkey` ставится один раз на процесс
//! (второй `set_event_handler` ничего не меняет), поэтому он сверяется с ТЕКУЩИМ номером клавиши, который каждая регистрация
//! обновляет. Правило — `hotkey::Route`; `main.rs` только соединяет его с обработчиком (на Linux не запустить).

use ticketboard::hotkey::Route;

fn is_send_and_sync<T: Send + Sync>() {}

#[test]
fn the_route_follows_the_last_registered_key() {
    let route = Route::default();
    assert!(!route.is_ours(7), "ничего не зарегистрировано — ничьё нажатие не наше");
    route.set(7);
    assert!(route.is_ours(7), "зарегистрирована клавиша 7");
    route.set(9); // сохранили другую клавишу: старый обработчик остаётся, а номер — новый
    assert!(route.is_ours(9), "нажатие новой клавиши — наше");
    assert!(!route.is_ours(7), "нажатие прежней клавиши (её сняли) — не наше");
}

#[test]
fn the_route_is_shared_between_the_handler_and_the_registrations() {
    // обработчик живёт в другом потоке (поток событий global-hotkey) и держит общий номер
    is_send_and_sync::<Route>();
    let route = std::sync::Arc::new(Route::default());
    let handler = route.clone();
    route.set(1);
    assert!(handler.is_ours(1));
    route.set(2);
    assert!(handler.is_ours(2) && !handler.is_ours(1), "обработчик видит новый номер");
}
