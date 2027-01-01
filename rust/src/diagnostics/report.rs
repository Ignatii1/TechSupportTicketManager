//! Отчёт программы о себе — `TICKETBOARD.md` в корне базы: читает его агент (и человек), пишет заход. Заголовки и порядок разделов
//! постоянные; меняются — растёт `FORM`.

use super::{Day, Tally, Use, VERSION, Work};
use crate::board::plural;
use crate::metrics::megabytes;
use chrono::{Days, NaiveDate, NaiveDateTime};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::Duration;

/// Имя отчёта в базе и номер его вида.
pub const REPORT_FILE: &str = "TICKETBOARD.md";
const FORM: u32 = 1;

/// За сколько дней считается «Что не так» и работы, за сколько — чем пользовались, и сколько дней в таблице «По дням».
const WEEK: u64 = 7;
const MONTH: u64 = 30;
const SHOWN_DAYS: usize = 14;
/// Столько неудач подряд — уже не случай.
const ROW: u32 = 3;

/// Беда: что это (по нему видно, нова ли она) и слова о ней.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub what: String,
    pub words: String,
}

fn times(n: u32) -> String {
    format!("{n} {}", plural(n.into(), "раз", "раза", "раз"))
}

fn at(when: NaiveDateTime) -> String {
    when.format("%d.%m.%Y %H:%M").to_string()
}

/// «0,8 с», «12 мс».
fn lasted(ms: u64) -> String {
    if ms < 1000 { format!("{ms} мс") } else { format!("{},{} с", ms / 1000, ms % 1000 / 100) }
}

/// Дни не старше `days`, сегодняшний — в счёт.
fn recent(tally: &Tally, now: NaiveDateTime, days: u64) -> impl Iterator<Item = &Day> {
    let from = now.date().checked_sub_days(Days::new(days - 1)).unwrap_or(NaiveDate::MIN);
    tally.days.range(from..=now.date()).map(|(_, day)| day)
}

/// Работы за эти дни вместе.
fn works(tally: &Tally, now: NaiveDateTime) -> BTreeMap<&str, Work> {
    let mut all: BTreeMap<&str, Work> = BTreeMap::new();
    for (name, work) in recent(tally, now, WEEK).flat_map(|day| &day.works) {
        let sum = all.entry(name).or_default();
        sum.runs += work.runs;
        sum.failed += work.failed;
        sum.crashed += work.crashed;
        sum.total_ms = sum.total_ms.saturating_add(work.total_ms);
        sum.longest_ms = sum.longest_ms.max(work.longest_ms);
    }
    all
}

/// Что не так за последнюю неделю; пусто — всё в порядке.
pub fn troubles(tally: &Tally, now: NaiveDateTime) -> Vec<Trouble> {
    let mut found = Vec::new();
    let mut say = |what: &str, words: String| found.push(Trouble { what: what.into(), words });
    let torn: u32 = recent(tally, now, WEEK).map(|day| day.torn).sum();
    if torn > 0 {
        say("оборвалась", format!("Программа закрылась не сама: {} за неделю (сбой без следа, снятая задача или питание)", times(torn)));
    }
    for (name, work) in works(tally, now).iter().filter(|(_, work)| work.crashed > 0) {
        say(&format!("упала: {name}"), format!("Работа «{name}» упала {} за неделю — подробности в errors.log", times(work.crashed)));
    }
    for (name, last) in &tally.last {
        // давно и не пробовали (отправку выключили, проверку нажали однажды) — уже не беда
        let fresh = last.failed.is_some_and(|failed| now - failed < chrono::TimeDelta::days(WEEK as i64));
        // ни разу не вышло — видно с первой неудачи: так бывает с тем, чего на этом компьютере ещё не пробовали
        if fresh && (last.in_a_row >= ROW || last.in_a_row > 0 && last.ok.is_none()) {
            let since = last.since.map_or(String::new(), |since| format!(" с {}", at(since)));
            say(&format!("не выходит: {name}"), format!("«{name}» не выходит {} подряд{since}: {}", times(last.in_a_row), last.why));
        }
    }
    let stalls: u32 = recent(tally, now, WEEK).map(|day| day.stalls).sum();
    if stalls > 0 {
        let longest = recent(tally, now, WEEK).map(|day| day.longest_stall_ms).max().unwrap_or_default();
        say("замирало", format!("Окно не отвечало {} за неделю, дольше всего {}", times(stalls), lasted(longest)));
    }
    found
}

/// По этому видно, сменилось ли что-то важное: версия и беды — без чисел, что растут сами.
pub fn print(tally: &Tally, now: NaiveDateTime) -> String {
    let what = troubles(tally, now).into_iter().map(|trouble| trouble.what);
    std::iter::once(VERSION.to_string()).chain(what).collect::<Vec<_>>().join("\n")
}

/// Пора ли переписать отчёт в базе: раз в сутки или когда сменилось важное. Чаще — каждый заход стал бы коммитом.
pub fn due(tally: &Tally, now: NaiveDateTime) -> bool {
    let fresh = |reported: NaiveDateTime| reported <= now && now - reported < chrono::TimeDelta::hours(24);
    !tally.reported.is_some_and(fresh) || tally.reported_as != print(tally, now)
}

/// Слова в ячейке таблицы: разметки и границ в них нет.
fn cell(words: &str) -> String {
    words.replace('\\', "\\\\").replace('|', "\\|").replace('<', "&lt;").replace('`', "'").replace("[[", "[ [").replace("[[", "[ [")
}

/// Отчёт целиком; `facts` — что программа знает о себе и компьютере сейчас.
pub fn text(tally: &Tally, facts: &[(String, String)], now: NaiveDateTime) -> String {
    let mut out = format!(
        "# TicketBoard о себе\n\n_Пишет программа раз в сутки, а раньше — когда что-то сломалось или сменилась версия: правки пропадут. Ни текстов \
         заявок, ни имён, ни паролей здесь нет. Вид отчёта: {FORM}._\n\n"
    );
    // запись в строку не кончается ошибкой
    let _ = write!(out, "- **Отчёт:** {}\n- **Версия:** {VERSION}", at(now));
    if let Some(since) = tally.versions.get(VERSION) {
        let _ = write!(out, ", с {}", at(*since));
    }
    if let Some((before, _)) = tally.versions.iter().filter(|(version, _)| *version != VERSION).max_by_key(|(_, since)| **since) {
        let _ = write!(out, "; до неё — {before}");
    }
    out.push('\n');
    for (name, value) in facts {
        let _ = writeln!(out, "- **{name}:** {}", cell(value));
    }

    out.push_str("\n## Что не так\n\n");
    let troubles = troubles(tally, now);
    if troubles.is_empty() {
        out.push_str("За неделю — ничего.\n");
    }
    for trouble in troubles {
        let _ = writeln!(out, "- {}", cell(&trouble.words));
    }

    out.push_str("\n## Работы за неделю\n\n| Работа | Раз | Не вышло | Упало | В среднем | Дольше всего | Вышло в последний раз | Почему не вышло в последний раз |\n|---|---|---|---|---|---|---|---|\n");
    for (name, work) in works(tally, now) {
        let last = tally.last.get(name).cloned().unwrap_or_default();
        let ok = last.ok.map_or("ни разу".into(), at);
        let why = last.failed.map_or(String::new(), |when| format!("{}: {}", at(when), cell(&last.why)));
        let mean = lasted(work.total_ms / u64::from(work.runs.max(1)));
        let (runs, failed, crashed, longest) = (work.runs, work.failed, work.crashed, lasted(work.longest_ms));
        let _ = writeln!(out, "| {} | {runs} | {failed} | {crashed} | {mean} | {longest} | {ok} | {why} |", cell(name));
    }

    out.push_str("\n## Ошибки из errors.log\n\n| Раз | Впервые | В последний раз | Версия | Что |\n|---|---|---|---|---|\n");
    for p in &tally.problems {
        let _ = writeln!(out, "| {} | {} | {} | {} | {} |", p.count, at(p.first), at(p.last), p.version, cell(&p.words));
    }

    out.push_str("\n## Чем пользовались\n\n| Что | За неделю | За месяц | В последний раз |\n|---|---|---|---|\n");
    for what in Use::ALL.map(Use::name) {
        let sum = |days| recent(tally, now, days).filter_map(|day| day.used.get(what)).sum::<u32>();
        let last = tally.days.iter().rev().find(|(_, day)| day.used.contains_key(what));
        let last = last.map_or("ни разу".into(), |(day, _)| day.format("%d.%m.%Y").to_string());
        let _ = writeln!(out, "| {what} | {} | {} | {last} |", sum(WEEK), sum(MONTH));
    }

    out.push_str("\n## По дням\n\n| День | Версия | Запусков | Оборвалась | Ошибок | Замираний | Дольше всего | Запуск | Память |\n|---|---|---|---|---|---|---|---|---|\n");
    for (date, day) in tally.days.iter().rev().take(SHOWN_DAYS) {
        let Day { version, starts, torn, errors, stalls, .. } = day;
        let (longest, start, memory) = (lasted(day.longest_stall_ms), lasted(day.slowest_start_ms), megabytes(day.most_memory));
        let date = date.format("%d.%m.%Y");
        let _ = writeln!(out, "| {date} | {version} | {starts} | {torn} | {errors} | {stalls} | {longest} | {start} | {memory} |");
    }
    out
}

/// Одной строкой — окну настроек.
pub fn line(tally: &Tally, now: NaiveDateTime) -> String {
    match &troubles(tally, now)[..] {
        [] => "За неделю всё в порядке".into(),
        [only] => only.words.clone(),
        [first, rest @ ..] => format!("{} — и ещё {}", first.words, rest.len()),
    }
}

/// Сколько прошло с `since`: «3 ч 12 мин».
pub fn running(passed: Duration) -> String {
    let minutes = passed.as_secs() / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m} мин"),
        (0, h, m) => format!("{h} ч {m} мин"),
        (d, h, _) => format!("{d} д {h} ч"),
    }
}
