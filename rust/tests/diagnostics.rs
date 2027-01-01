//! Диагностика (1.23.0, docs/HISTORY.md «1.23.0»): как складывается посчитанное, что считается бедой, когда отчёт пора переписать и чего в нём
//! нет. Окно и заход — `diagnostics_app.rs`.

use chrono::{Days, NaiveDate, NaiveDateTime, TimeDelta};
use std::fs;
use std::time::Duration;
use ticketboard::diagnostics::report::{Trouble, due, line, print, running, text, troubles};
use ticketboard::diagnostics::{FILE, Problem, Tally, UNKNOWN, Use, VERSION, public};
use ticketboard::metrics::windows_name;

const SEC: Duration = Duration::from_secs(1);

fn now() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2027, 1, 12).unwrap().and_hms_opt(9, 15, 0).unwrap()
}

fn ago(days: u64) -> NaiveDateTime {
    now().checked_sub_days(Days::new(days)).unwrap()
}

fn what(tally: &Tally) -> Vec<String> {
    troubles(tally, now()).into_iter().map(|t| t.what).collect()
}

fn words(tally: &Tally) -> Vec<String> {
    troubles(tally, now()).into_iter().map(|t| t.words).collect()
}

/// Раздел отчёта без заголовка.
fn section(report: &str, name: &str) -> String {
    let from = report.find(&format!("\n## {name}\n")).unwrap_or_else(|| panic!("нет раздела «{name}»:\n{report}")) + 1;
    let body = &report[from + name.len() + 4..];
    body[..body.find("\n## ").unwrap_or(body.len())].trim().to_string()
}

// ---------- счёт ----------

#[test]
fn a_work_is_counted_by_days_and_remembers_how_it_ended() {
    let mut t = Tally::default();
    t.done("Поиск", Duration::from_millis(300), Ok(()), false, ago(1));
    t.done("Поиск", Duration::from_millis(900), Err("сервер недоступен:\nпорт"), false, now() - TimeDelta::hours(1));
    assert_eq!(t.last["Поиск"].why, "сервер недоступен …", "слова отказа — только знакомые");
    t.done("Поиск", Duration::from_millis(100), Err("сбой программы"), true, now());
    let today = &t.days[&now().date()].works["Поиск"];
    assert_eq!((today.runs, today.failed, today.crashed, today.total_ms, today.longest_ms), (2, 2, 1, 1000, 900));
    assert_eq!(t.days[&ago(1).date()].works["Поиск"].runs, 1);
    let last = &t.last["Поиск"];
    assert_eq!((last.ok, last.failed, last.in_a_row, last.since), (Some(ago(1)), Some(now()), 2, Some(now() - TimeDelta::hours(1))));
    assert_eq!(last.why, "сбой программы");
    t.done("Поиск", SEC, Ok(()), false, now());
    let last = &t.last["Поиск"];
    assert_eq!((last.ok, last.in_a_row, last.since), (Some(now()), 0, None), "вышло — счёт неудач с начала");
}

#[test]
fn errors_that_differ_in_numbers_are_one() {
    let mut t = Tally::default();
    t.problem("«В базу знаний» #702180: HTTP 500\nдлинный ответ", "1.22.0", ago(3));
    t.problem("git push: rejected", "1.22.0", ago(2));
    t.problem("«В базу знаний» #7021: HTTP 500\nдругой ответ", "1.23.0", now());
    let first = Problem {
        words: "В базу знаний #7021: HTTP 500 …".into(), count: 2, first: ago(3), last: now(), version: "1.23.0".into()
    };
    assert_eq!(t.problems.len(), 2);
    assert_eq!(t.problems[0], first, "последняя — сверху, со своими словами, а началась — когда впервые");
    assert_eq!((t.days[&now().date()].errors, t.days[&ago(3).date()].errors), (1, 1));
    t.problem("диск полон", "1", now());
    t.problem("диск полон #5", "1", now());
    assert_eq!(t.problems.len(), 4, "число есть и числа нет — разное");
}

#[test]
fn only_the_last_sixty_days_and_fifty_errors_are_kept() {
    let mut t = Tally::default();
    for day in (0..70).rev() {
        t.used(Use::Palette, ago(day));
    }
    assert_eq!((t.days.len(), t.days.keys().next().copied()), (60, Some(ago(59).date())));
    for i in 0..55 {
        // повтором: числом они были бы одной и той же
        t.problem(&"git push, ".repeat(i + 1), "1", now());
    }
    assert_eq!(t.problems.len(), 50);
    assert_eq!(t.problems[0].words.matches("git push").count(), 55, "забыты самые старые");
}

#[test]
fn a_start_after_a_start_means_the_program_did_not_leave() {
    let mut t = Tally::default();
    t.started("1.22.0", ago(2));
    t.left();
    t.started("1.23.0", ago(1));
    assert_eq!(what(&t), Vec::<String>::new(), "вышли сами");
    t.started("1.23.0", now());
    let today = &t.days[&now().date()];
    assert_eq!((today.starts, today.torn, today.version.as_str()), (1, 1, "1.23.0"));
    assert_eq!(t.versions["1.23.0"], ago(1), "с какого времени версия стоит");
    t.used(Use::Note, now() + TimeDelta::days(1));
    assert_eq!(t.days.values().next_back().unwrap().version, "1.23.0", "программа живёт в трее днями");
    assert_eq!(words(&t), ["Программа закрылась не сама: 1 раз за неделю (сбой без следа, снятая задача или питание)"]);
}

#[test]
fn a_frozen_window_is_noticed_and_a_sleeping_computer_is_not() {
    let mut t = Tally::default();
    let every = 2 * SEC;
    for passed in [2, 3] {
        t.looked(passed * SEC, every, now());
    }
    t.looked(Duration::from_millis(3_999), every, now());
    t.looked(122 * SEC, every, now());
    t.looked(SEC, every, now());
    assert!(t.days.is_empty(), "чуть опоздал или компьютер спал — не в счёт: {:?}", t.days);
    t.looked(4 * SEC, every, now());
    t.looked(9 * SEC + Duration::from_millis(500), every, now());
    t.looked(5 * SEC, every, now());
    let day = &t.days[&now().date()];
    assert_eq!((day.stalls, day.longest_stall_ms), (3, 7_500));
    assert_eq!(words(&t), ["Окно не отвечало 3 раза за неделю, дольше всего 7,5 с"]);
}

#[test]
fn the_day_keeps_the_slowest_start_and_the_most_memory() {
    let mut t = Tally::default();
    for ms in [900, 1_400, 300] {
        t.shown(Duration::from_millis(ms), now());
        t.memory(ms * 1_000_000, now());
    }
    let day = &t.days[&now().date()];
    assert_eq!((day.slowest_start_ms, day.most_memory), (1_400, 1_400_000_000));
}

// ---------- слова ----------

/// «Слова ошибки — что от них остаётся»: знакомое программе и коды, чужое — «…».
#[test]
fn only_known_words_get_into_the_report() {
    let pairs = [
        ("Автовыгрузка: сервер недоступен:\nio: Connection refused (os error 10061)", "Автовыгрузка: сервер недоступен … os error 10061"),
        (
            r"D:\kb\tickets\2026-11\702180 — Не проходит «Акт» у Иванова.md: Отказано в доступе. (os error 5)",
            "… Отказано в доступе. (os error 5)",
        ),
        ("Договор Иванова.pdf: Отказано в доступе. (os error 5)", "… Отказано в доступе. (os error 5)"),
        (r"\\fs01.corp.local\Иванов\kb: Не найден сетевой путь. (os error 53)", "… Не найден сетевой путь. (os error 53)"),
        (
            r#"Файл к заявке #702180: Заявку #702180 не прочитать — файл положить некуда: непонятный ответ сервера — {"Creator":"Петрова Анна"}"#,
            "Файл к заявке #702180 … #702180 … непонятный ответ сервера …",
        ),
        ("git push: remote: Permission to petrov/kb.git denied to ivanov.", "git push … Permission to … denied to …"),
        (
            "git push: fatal: unable to access 'https://t:ghp_1@github.com/p/kb/': Failed to connect to proxy.corp.local port 8080",
            "git push … unable to access … Failed to connect …",
        ),
        ("git push: ssh: Could not resolve host: git.corp.local", "git push … Could not resolve host …"),
        ("неверный логин или пароль (HTTP 401)", "неверный логин или пароль (HTTP 401)"),
        ("«В базу знаний» #7021: сервер не ответил за 20 с", "В базу знаний #7021: сервер не ответил за 20 с"),
        (
            "Программа упала: src/app/board.rs:12: index out of bounds: the len is 3",
            "Программа упала: src/app/board.rs:12: index out of bounds …",
        ),
        (r"Сбой в фоне (поиск): src\app\finder.rs:459: explicit panic", r"Сбой в фоне … src\app\finder.rs:459 …"),
        (
            r"Не удалось сохранить settings.json: C:\Users\ivanov\TB\settings.json: нет места",
            "Не удалось сохранить settings.json … settings.json: нет места",
        ),
        ("get_tasks: HTTP 500 на api/task?search=%D0%98&page=1", "… HTTP 500 …"),
        // слово внутри чужого слова — чужое; длинное число — не код
        ("сервер недоступенный, нет доступа", "… нет доступа"),
        ("позвоните #79161234567 или HTTP 5001234567890", UNKNOWN),
        ("за 5 суток", UNKNOWN),
        ("Петрова Анна", UNKNOWN),
        ("", ""),
        (" : —", ""),
    ];
    for (said, left) in pairs {
        assert_eq!(public(said), left, "{said}");
    }
    let long = format!("{}нет доступа", "я".repeat(1_999));
    assert_eq!(public(&long), UNKNOWN, "дальше двух тысяч знаков не смотрим");
    assert_eq!(public(&format!("{} нет доступа", "я".repeat(1_900))), "… нет доступа");
}

/// Начало каждой записи журнала отчёт знает — иначе о новой ошибке в нём не сказано ничего.
#[test]
fn every_line_of_the_journal_begins_with_known_words() {
    let call = regex_lite::Regex::new(r#"\b(?:log|journal::append)\((?:[^";]|\n)*?"((?:[^"\\]|\\.)*)""#).unwrap();
    let mut labels = Vec::new();
    let mut folders = vec![std::path::PathBuf::from("src")];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
            if entry.is_dir() {
                folders.push(entry);
            } else if entry.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&entry).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap();
                let begins = |c: regex_lite::Captures| c[1].split('{').next().unwrap().to_string();
                labels.extend(call.captures_iter(code).map(begins).filter(|l| l.chars().any(|c| matches!(c, 'А'..='я'))));
            }
        }
    }
    assert!(labels.len() >= 15, "записи журнала не нашлись: {labels:#?}");
    labels.extend(["Сбой в фоне (".to_string(), "Программа упала: ".to_string()]); // `crash.rs`
    let foreign: Vec<&String> = labels.iter().filter(|label| public(label).contains('…') || public(label) == UNKNOWN).collect();
    assert!(foreign.is_empty(), "допишите в `PHRASES` (src/diagnostics/words.rs): {foreign:#?}");
}

// ---------- что не так ----------

#[test]
fn a_work_that_fails_in_a_row_is_a_trouble() {
    let mut t = Tally::default();
    t.done("Автообновление", SEC, Ok(()), false, ago(9));
    for hour in [3, 2] {
        t.done("Автообновление", SEC, Err("сервер недоступен"), false, now() - TimeDelta::hours(hour));
    }
    assert_eq!(what(&t), Vec::<String>::new(), "два раза — ещё случай");
    t.done("Автообновление", SEC, Err("не ответил за 20 с"), false, now());
    assert_eq!(words(&t), ["«Автообновление» — не выходит 3 раза подряд с 12.01.2027 06:15: не ответил за 20 с"]);
    // беда старая, а всё ещё не выходит
    t.last.get_mut("Автообновление").unwrap().since = Some(ago(20));
    assert_eq!(what(&t), ["не выходит: Автообновление"]);
    // а перестали и пробовать — уже не беда
    t.last.get_mut("Автообновление").unwrap().failed = Some(ago(7));
    assert_eq!(what(&t), Vec::<String>::new());
    t.last.get_mut("Автообновление").unwrap().failed = Some(ago(7) + TimeDelta::minutes(1));
    assert_eq!(what(&t), ["не выходит: Автообновление"]);
    // а это не выходило ни разу: видно сразу
    let mut t = Tally::default();
    t.done("Отправка ответа", SEC, Err("HTTP 403"), false, now());
    assert_eq!(words(&t), ["«Отправка ответа» — не выходит 1 раз подряд с 12.01.2027 09:15: HTTP 403"]);
}

#[test]
fn a_crash_is_a_trouble_for_a_week() {
    let mut t = Tally::default();
    t.done("Поиск", SEC, Err("сбой"), true, ago(6));
    t.done("Поиск", SEC, Ok(()), false, now());
    assert_eq!(words(&t), ["Работа «Поиск» упала 1 раз за неделю — подробности в errors.log"]);
    let mut t = Tally::default();
    t.done("Поиск", SEC, Err("сбой"), true, ago(7));
    t.done("Поиск", SEC, Ok(()), false, now());
    assert_eq!(what(&t), Vec::<String>::new(), "неделя прошла");
}

#[test]
fn one_line_for_the_settings() {
    let mut t = Tally::default();
    assert_eq!(line(&t, now()), "За неделю всё в порядке");
    t.done("А", SEC, Err("диск полон"), false, now());
    assert_eq!(line(&t, now()), "«А» — не выходит 1 раз подряд с 12.01.2027 09:15: диск полон");
    t.done("Б", SEC, Err("два"), true, now());
    assert_eq!(line(&t, now()), "Работа «Б» упала 1 раз за неделю — подробности в errors.log — и ещё 2");
}

// ---------- когда писать ----------

#[test]
fn the_report_is_rewritten_once_a_day_or_when_something_has_changed() {
    let mut t = Tally::default();
    t.done("А", SEC, Ok(()), false, now());
    assert!(due(&t, now()), "ещё не писали");
    (t.reported, t.reported_as) = (Some(now() - TimeDelta::hours(23)), print(&t, now()));
    assert!(!due(&t, now()), "сутки не прошли, нового нет");
    for _ in 0..40 {
        t.done("А", SEC, Ok(()), false, now());
        t.used(Use::Note, now());
        t.problem("мелочь", "1", now());
    }
    assert!(!due(&t, now()), "числа растут — это не новость");
    t.done("Б", SEC, Err("нет"), false, now());
    assert!(due(&t, now()), "новая беда");
    t.reported_as = print(&t, now());
    t.done("Б", SEC, Err("нет"), false, now());
    assert!(!due(&t, now()), "та же беда ещё раз — не новость");
    t.done("Б", SEC, Ok(()), false, now());
    assert!(due(&t, now()), "беда ушла — тоже новость");
    t.reported_as = print(&t, now()).replace(VERSION, "1.0.0");
    assert!(due(&t, now()), "другая версия");
    t.reported_as = print(&t, now());
    t.reported = Some(now() - TimeDelta::hours(24));
    assert!(due(&t, now()), "сутки прошли");
    t.reported = Some(now() + TimeDelta::hours(1));
    assert!(due(&t, now()), "часы перевели назад");
}

// ---------- отчёт ----------

fn full() -> Tally {
    let mut t = Tally::default();
    t.started("1.12.0", ago(20));
    t.left();
    t.started(VERSION, ago(1));
    t.shown(Duration::from_millis(1_250), ago(1));
    t.memory(66_000_000, ago(1));
    t.done("Поиск", Duration::from_millis(1_000), Ok(()), false, ago(1));
    t.done("Поиск", Duration::from_millis(998), Ok(()), false, ago(1));
    t.done("Автообновление", Duration::from_millis(400), Ok(()), false, ago(1));
    t.done("Автообновление", Duration::from_millis(800), Ok(()), false, now());
    t.done("Отправка в GitHub", 3 * SEC, Err("нет доступа | <b>"), false, now());
    t.problem("Отправка базы в GitHub: нет доступа", VERSION, now());
    t.used(Use::Palette, ago(10));
    t.used(Use::Palette, now());
    t
}

#[test]
fn the_report_says_what_runs_what_is_wrong_and_what_is_used() {
    let facts = [("Система".to_string(), r"Win\d | `a` [[[b]] <i>".to_string())];
    let report = text(&full(), &facts, now());
    assert!(report.starts_with("# TicketBoard о себе\n\n_Пишет программа"), "{report}");
    assert!(report.contains("Вид отчёта: 1."));
    assert!(
        report.contains(&format!("- **Отчёт:** 12.01.2027 09:15\n- **Версия:** {VERSION}, с 11.01.2027 09:15; до неё — 1.12.0\n")),
        "{report}"
    );
    assert!(report.contains("- **Система:** Win\\\\d \\| 'a' [ [ [b]] &lt;i>\n"), "{report}");
    let wrong = "- «Отправка в GitHub» — не выходит 1 раз подряд с 12.01.2027 09:15: нет доступа …";
    assert_eq!(section(&report, "Что не так"), wrong);
    let works = section(&report, "Работы за неделю");
    assert!(works.contains("| Автообновление | 2 | 0 | 0 | 600 мс | 800 мс | 12.01.2027 09:15 |  |"), "{works}");
    assert!(works.contains("| Отправка в GitHub | 1 | 1 | 0 | 3,0 с | 3,0 с | ни разу | 12.01.2027 09:15: нет доступа … |"), "{works}");
    assert!(works.contains("| Поиск | 2 | 0 | 0 | 999 мс | 1,0 с |"), "{works}");
    let errors = section(&report, "Ошибки из errors.log");
    assert!(
        errors.contains(&format!("| 1 | 12.01.2027 09:15 | 12.01.2027 09:15 | {VERSION} | Отправка базы в GitHub: нет доступа |")),
        "{errors}"
    );
    let used = section(&report, "Чем пользовались");
    assert!(used.contains("| Ctrl+K | 1 | 2 | 12.01.2027 |"), "{used}");
    assert!(used.contains("| ответ 1С вставлен | 0 | 0 | ни разу |"), "чем не пользовались — тоже видно: {used}");
    assert_eq!(used.lines().count(), 2 + Use::ALL.len());
    let days = section(&report, "По дням");
    assert!(days.contains(&format!("| 11.01.2027 | {VERSION} | 1 | 0 | 0 | 0 | 0 мс | 1,2 с | 66,0 МБ |")), "{days}");
    assert!(days.find("12.01.2027").unwrap() < days.find("11.01.2027").unwrap(), "свежие сверху");
}

#[test]
fn a_report_about_nothing_is_still_a_report() {
    let report = text(&Tally::default(), &[], now());
    assert_eq!(section(&report, "Что не так"), "За неделю — ничего.");
    assert!(report.contains(&format!("- **Версия:** {VERSION}\n")), "{report}");
}

#[test]
fn two_weeks_of_days_are_shown() {
    let mut t = Tally::default();
    (0..20).for_each(|day| t.used(Use::Note, ago(day)));
    assert_eq!(section(&text(&t, &[], now()), "По дням").lines().count(), 2 + 14);
    let used = section(&text(&t, &[], now()), "Чем пользовались");
    assert!(used.contains("| заметка | 7 | 20 | 12.01.2027 |"), "{used}");
}

#[test]
fn windows_is_named_by_its_build() {
    assert_eq!(windows_name("26200", "25H2"), "Windows 11 25H2, сборка 26200");
    assert_eq!(windows_name("22000", ""), "Windows 11, сборка 22000");
    assert_eq!(windows_name("19045", "22H2"), "Windows 10 22H2, сборка 19045");
}

/// Антивирус держит файл при запуске: подождать, а не начать счёт заново. Файла нет — ждать нечего.
#[test]
fn a_busy_file_is_read_a_little_later() {
    use std::cell::Cell;
    use std::io::{Error, ErrorKind};
    let whole = serde_json::to_vec(&full()).unwrap();
    for (kind, busy, calls, read) in [
        (ErrorKind::PermissionDenied, 2, 3, (full(), false)),
        (ErrorKind::PermissionDenied, 9, 4, (Tally::default(), true)),
        (ErrorKind::NotFound, 9, 1, (Tally::default(), false)),
    ] {
        let asked = Cell::new(0);
        let got = Tally::read_by(|| {
            asked.set(asked.get() + 1);
            if asked.get() > busy { Ok(whole.clone()) } else { Err(Error::from(kind)) }
        });
        assert_eq!((got, asked.get()), (read, calls), "{kind:?}");
    }
}

#[test]
fn how_long_it_runs() {
    let said = |secs: u64| running(Duration::from_secs(secs));
    assert_eq!([said(59), said(3_599), said(3_600), said(90_000)], ["0 мин", "59 мин", "1 ч 0 мин", "1 д 1 ч"]);
}

/// Имена — ключи файла и слова отчёта: повторилось бы одно — два счёта слились бы.
#[test]
fn every_use_has_a_name_of_its_own() {
    let names: std::collections::HashSet<&str> = Use::ALL.map(Use::name).into();
    assert_eq!(names.len(), Use::ALL.len());
}

// ---------- файл ----------

#[test]
fn the_file_comes_back_as_it_was_and_a_broken_one_starts_anew() {
    let dir = std::env::temp_dir().join(format!("tb-rs-diagnostics-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    assert_eq!(Tally::read(&dir), (Tally::default(), false), "файла нет");
    let whole = full();
    fs::write(dir.join(FILE), serde_json::to_string(&whole).unwrap()).unwrap();
    assert_eq!(Tally::read(&dir), (whole, false));
    // файл другой версии: чего в нём нет — пусто, чего не знаем — мимо
    fs::write(dir.join(FILE), r#"{"days":{"2027-01-12":{"starts":2,"future":1}},"more":[]}"#).unwrap();
    let (tally, broken) = Tally::read(&dir);
    assert!(!broken && tally.days[&now().date()].starts == 2);
    fs::write(dir.join(FILE), "{\"days\": 5").unwrap();
    assert_eq!(Tally::read(&dir), (Tally::default(), true));
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(troubles(&Tally::default(), now()), Vec::<Trouble>::new());
}
