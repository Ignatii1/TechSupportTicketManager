//! Уведомление у значка трея (`notify.rs`, `App.ShowTrayNotification`): текст для полей Windows фиксированной длины и —
//! только на Windows — страховка от смены устройства трея в Slint.

use ticketboard::notify::{clip, fit};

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

// ---------- clip: `Cut` у C# (`App.xaml.cs`: `s.Length <= max ? s : s[..(max - 1)] + "…"`) ----------

fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

#[test]
fn clip_keeps_a_title_of_63_units_and_cuts_one_of_64() {
    let fits = "а".repeat(63);
    assert_eq!(clip(&fits, 63), fits, "ровно 63 единицы — целиком, без «…»");
    let long = "а".repeat(64);
    assert_eq!(clip(&long, 63), format!("{}…", "а".repeat(62)), "64 единицы — 62 и «…»");
    assert_eq!(len16(&clip(&long, 63)), 63, "в итоге ровно 63 единицы");
}

#[test]
fn clip_keeps_a_text_of_250_units_and_cuts_one_of_251() {
    let fits = "б".repeat(250);
    assert_eq!(clip(&fits, 250), fits, "250 единиц — целиком");
    assert_eq!(clip(&"б".repeat(251), 250), format!("{}…", "б".repeat(249)), "251 единица — 249 и «…»");
}

#[test]
fn clip_of_empty_and_of_tiny_limits() {
    assert_eq!(clip("", 63), "", "пустой — пустой");
    assert_eq!(clip("abc", 1), "…", "max 1: ноль знаков и «…» (s[..0] + «…»)");
    assert_eq!(clip("a", 1), "a", "влезает — целиком");
}

#[test]
fn clip_removes_invisible_characters_before_counting() {
    // RLO и нулевой пробел в заголовке уведомления — сервером присланный текст не должен выдать exe за pdf
    let rlo = "\u{202E}";
    let zwsp = "\u{200B}";
    assert_eq!(clip(&format!("Отчёт{rlo}fdp.exe"), 63), "Отчётfdp.exe", "RLO убран");
    assert_eq!(clip(&format!("Заяв{zwsp}ка"), 63), "Заявка", "нулевой пробел убран");
    // считается уже без них: 63 видимых знака и три невидимых — не длиннее предела, «…» нет
    let padded = format!("{}{zwsp}{}{rlo}{zwsp}{}", "в".repeat(20), "в".repeat(20), "в".repeat(23));
    assert_eq!(clip(&padded, 63), "в".repeat(63), "невидимые убраны до подсчёта длины");
    // и обрезка — по видимым
    let padded = format!("{}{zwsp}{}", "в".repeat(40), "в".repeat(24));
    assert_eq!(clip(&padded, 63), format!("{}…", "в".repeat(62)), "64 видимых — 62 и «…»");
}

#[test]
fn clip_never_cuts_an_emoji_in_half_it_goes_whole() {
    // «😀» — две единицы; от границы 62 единиц (max − 1) она не влезает целой — уходит вся
    let text = format!("{}😀bbb", "a".repeat(61));
    let got = clip(&text, 63);
    assert_eq!(got, format!("{}…", "a".repeat(61)), "пара на краю — вся долой");
    assert!(len16(&got) <= 63 && String::from_utf16(&got.encode_utf16().collect::<Vec<_>>()).is_ok());
    // влезает целой в 62 единицы — остаётся
    let text = format!("{}😀bbb", "a".repeat(60));
    assert_eq!(clip(&text, 63), format!("{}😀…", "a".repeat(60)), "пара влезла — остаётся");
    // и ровно по границе предела — без «…»
    let text = format!("{}😀", "a".repeat(61));
    assert_eq!(clip(&text, 63), text, "63 единицы вместе с парой — целиком");
}

/// Платформа Slint — у каждого процесса одна; окно трея Slint создаёт сам при `Tray::new()`.
#[cfg(windows)]
#[test]
fn the_tray_window_of_slint_is_found_after_the_tray_is_made() {
    // страховка: обновили Slint — устройство его трея (класс окна `SlintSystemTrayWindow`) могло измениться, и уведомления
    // тихо пропали бы; здесь это видно сразу. Платформу не ставим: трей Windows — своё окно сообщений, не окно приложения.
    // Окно значка Slint создаёт не в `Tray::new()`, а обработчиком изменений на первом проходе цикла событий (у приложения
    // цикл идёт задолго до первого уведомления) — здесь этот проход делается руками
    assert!(ticketboard::notify::tray_window().is_none(), "до трея окна трея нет");
    let _tray = ticketboard::Tray::new().expect("трей создан");
    slint::platform::update_timers_and_animations();
    assert!(ticketboard::notify::tray_window().is_some(), "после первого прохода цикла окно трея Slint найдено в этом процессе");
}
