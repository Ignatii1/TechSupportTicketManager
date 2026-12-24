//! Время без пояса — по смещению этого компьютера (`AssumeLocal`), и при переводе часов: двойное (осень) — по зимнему, как
//! .NET; в пропуске (весна) — смещение до него. Свой файл проверки: пояс задаётся переменной TZ до первого чтения часов
//! (на Windows TZ не действует — там пояс системы).

#[cfg(unix)]
#[test]
fn daylight_saving_edges() {
    use chrono::{TimeZone, Utc};
    use ticketboard::intraservice::parse;
    // SAFETY: в этом файле одна проверка, других потоков, читающих окружение, нет
    unsafe { std::env::set_var("TZ", "Europe/Berlin") };
    let utc = |mo, d, h, mi| Utc.with_ymd_and_hms(2026, mo, d, h, mi, 0).unwrap().fixed_offset();
    // 25.10.2026 в 03:00 летнего часы переводят на 02:00: 02:30 бывает дважды — берём зимнее (+01:00)
    assert_eq!(parse::date("25.10.2026 02:30"), Some(utc(10, 25, 1, 30)));
    // 29.03.2026 в 02:00 часы переводят на 03:00: 02:30 не бывает — смещение до перевода (+01:00)
    assert_eq!(parse::date("2026-03-29T02:30"), Some(utc(3, 29, 1, 30)));
    answers_are_dated_by_the_clock_of_this_computer();
    // обычное время — своё смещение
    assert_eq!(parse::date("12.10.2026 13:44"), Some(utc(10, 12, 11, 44)));
}

/// Файл разбора датирован по часам компьютера, а слова в заявке — по часам сервера (тот же пояс): сравнивать их можно только в одном.
#[cfg(unix)]
fn answers_are_dated_by_the_clock_of_this_computer() {
    use chrono::{TimeZone, Utc};
    use ticketboard::knowledge::{Answer, InBase};
    use ticketboard::rules::ClosedNames;
    let dir = std::env::temp_dir().join(format!("tb-local-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("answers")).unwrap();
    let text = "---\nid: 5\ncreator: \"А\"\nsource: intraservice\n---\n\n## Переписка\n\n### 12.10.2026 13:44 — А\n\nНе печатает\n";
    std::fs::write(dir.join("5.md"), text).unwrap();
    std::fs::write(dir.join("answers/5.md"), "Суть.").unwrap();
    // 13:44 в Берлине — 11:44 UTC
    for (minute, stale) in [(43, true), (45, false)] {
        let at = Utc.with_ymd_and_hms(2026, 10, 12, 11, minute, 0).unwrap();
        std::fs::File::options().write(true).open(dir.join("answers/5.md")).unwrap().set_modified(at.into()).unwrap();
        let base = InBase::read(&dir, 5, "5.md".into(), "", &ClosedNames::default());
        assert_eq!(base.answer, Some(Answer { stale }), "разбор в 11:{minute} UTC");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
