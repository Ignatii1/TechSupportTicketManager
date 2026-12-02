//! Уведомление у значка трея (`notify.rs`, `App.ShowTrayNotification`): текст для полей Windows фиксированной длины и —
//! только на Windows — страховка от смены устройства трея в Slint.

use ticketboard::notify::fit;

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn fit_keeps_text_that_fits_whole_and_without_a_trailing_nul() {
    assert_eq!(fit("Новая заявка на вас", 63), units("Новая заявка на вас"), "короткий текст — целиком");
    assert_eq!(fit("abc", 3), units("abc"), "ровно по границе — целиком");
    assert_eq!(fit("", 10), Vec::<u16>::new(), "пустой — пустой");
    let got = fit("#106 Не работает VPN", 255);
    assert_ne!(got.last(), Some(&0), "завершающий нуль не добавляется: его ставит поле Windows: {got:?}");
}

#[test]
fn fit_cuts_to_the_limit_in_utf16_units() {
    assert_eq!(fit("abcdef", 3), units("abc"), "длиннее — первые max единиц");
    // русские буквы — по одной единице UTF-16: считаются единицами, а не байтами
    assert_eq!(fit("Заявка закрыта", 6), units("Заявка"));
}

#[test]
fn fit_drops_a_character_that_does_not_fit_whole_at_the_edge() {
    // «😀» — две единицы (суррогатная пара): на краю её не режут пополам
    assert_eq!(fit("ab😀", 3), units("ab"), "на краю пара не влезает — уходит вся");
    assert_eq!(fit("ab😀", 4), units("ab😀"), "влезает целиком — остаётся");
    assert_eq!(fit("😀", 1), Vec::<u16>::new(), "одной единицы на пару мало");
    assert_eq!(fit("😀😀", 3), units("😀"), "вторая пара не влезает");
    for max in 0..6 {
        let got = fit("a😀b😀c", max);
        assert!(got.len() <= max, "max {max}: {got:?}");
        assert!(String::from_utf16(&got).is_ok(), "max {max}: нет половинки пары: {got:?}");
    }
}

#[test]
fn fit_with_zero_room_is_empty() {
    assert!(fit("abc", 0).is_empty());
    assert!(fit("", 0).is_empty());
}

/// Платформа Slint — у каждого процесса одна; окно трея Slint создаёт сам при `Tray::new()`.
#[cfg(windows)]
#[test]
fn the_tray_window_of_slint_is_found_after_the_tray_is_made() {
    // страховка: обновили Slint — устройство его трея (класс окна `SlintSystemTrayWindow`) могло измениться, и уведомления
    // тихо пропали бы; здесь это видно сразу. Платформу не ставим: трей Windows — своё окно сообщений, не окно приложения
    assert!(ticketboard::notify::tray_window().is_none(), "до трея окна трея нет");
    let _tray = ticketboard::Tray::new().expect("трей создан");
    assert!(ticketboard::notify::tray_window().is_some(), "после Tray::new() окно трея Slint найдено в этом процессе");
}
