//! Чем выгрузка говорит о себе: ход, скорость, вложения, время, итог одной строкой.

use super::*;

/// Скорость выгрузки, заявок в секунду: за последние полминуты, а пока их не прошло — средняя с первого замера, не раньше
/// десяти заявок и `RATE_WARMUP_MS`. Полминуты без прибавки — ноль: выгрузка стоит (`RateMeter`).
#[derive(Default)]
pub struct RateMeter {
    start: Option<(i64, i64)>,
    window: (i64, i64),
    window_rate: Option<f64>,
}

impl RateMeter {
    /// Время и счёт — со знаком, как `long` у C#: два работника, прошедшие отсечку хода разом, берут замок не по порядку.
    pub fn per_second(&mut self, now: u64, count: usize) -> f64 {
        let (now, count) = (now as i64, count as i64);
        let Some((start_at, start_count)) = self.start else {
            self.start = Some((now, count));
            self.window = (now, count);
            return 0.0;
        };
        if now - self.window.0 >= RATE_WINDOW_MS as i64 {
            self.window_rate = Some((count - self.window.1) as f64 / ((now - self.window.0) as f64 / 1000.0));
            self.window = (now, count);
        }
        if let Some(rate) = self.window_rate {
            return rate;
        }
        let (counted, elapsed) = (count - start_count, now - start_at);
        if counted >= 10 && elapsed >= RATE_WARMUP_MS as i64 { counted as f64 / (elapsed.max(1) as f64 / 1000.0) } else { 0.0 }
    }
}

/// Строка хода (`ProgressLine`): легло, из скольких, не выгружено и «осталось» либо скорость. Скорость — `rate(сколько)`:
/// по прошедшим, когда общее число известно, по легшим, когда нет; прошли все — без неё.
pub fn progress_line(landed: usize, done: usize, target: usize, failed: usize, bytes: u64, rate: impl FnOnce(usize) -> f64) -> String {
    let mut line = if target > 0 && target >= done {
        format!("Выгружено {landed} из {target}")
    } else {
        format!("Выгружено {landed}")
    };
    if failed > 0 {
        line.push_str(&format!(" · не выгружено {failed}"));
    }
    if bytes > 0 {
        line.push_str(&format!(" · вложения {}", files::size(bytes)));
    }
    // «осталось» — по прошедшим (их и ждём); скорость без общего числа — по легшим, как «выгружено» рядом с ней
    let speed = if target == 0 {
        rate(landed)
    } else if target > done {
        rate(done)
    } else {
        0.0
    };
    if speed > 0.0 {
        if target > done {
            let left = ((target - done) as f64 / speed).min(1e9);
            line.push_str(&format!(" · осталось ~{}", human_span(Duration::from_secs_f64(left))));
        } else {
            line.push_str(&format!(" · ~{} в минуту", (speed * 60.0).round_ties_even() as i64));
        }
    }
    line
}

/// Строка итога о вложениях по числам (`FilesNote`): скачано (и сколько байт), уже лежали, крупных, не скачано по настройке, не
/// скачались и первая ошибка; ничего — пусто.
pub fn files_note(saved: usize, bytes: u64, present: usize, large: usize, skipped: usize, failed: usize, first_error: &str) -> String {
    let mut parts = Vec::new();
    if saved > 0 {
        parts.push(format!("скачано {saved} ({})", files::size(bytes)));
    }
    if present > 0 {
        parts.push(format!("уже были {present}"));
    }
    if large > 0 {
        parts.push(format!("крупных — в {} (Git LFS): {large}", files::LFS_FOLDER));
    }
    if skipped > 0 {
        parts.push(format!("не скачано (настройка «Вложения в базу знаний»): {skipped}"));
    }
    let failed = if failed > 0 {
        format!("не скачались {failed} — повторная выгрузка попробует их снова: {first_error}")
    } else {
        String::new()
    };
    if parts.is_empty() && failed.is_empty() {
        return String::new();
    }
    let both = !parts.is_empty() && !failed.is_empty();
    format!("Вложения: {}{}{failed}.", parts.join(", "), if both { "; " } else { "" })
}

/// Срок для человека: «меньше минуты», «42 мин», «3 ч 05 мин» (`HumanSpan`).
pub fn human_span(t: Duration) -> String {
    let minutes = t.as_secs() / 60;
    match minutes {
        0 => "меньше минуты".to_string(),
        1..=59 => format!("{minutes} мин"),
        _ => format!("{} ч {:02} мин", minutes / 60, minutes % 60),
    }
}

/// Итог выгрузки для строки под кнопками: «Готово» или «Не закончено» (остановили, прервалась — повтор продолжит)
/// (`SearchViewModel.Summary`).
pub fn summary(r: &ExportResult, what: &str) -> String {
    let num = |n: usize| crate::search::thousands(n as i32);
    if r.found == 0 {
        return if r.error.is_empty() {
            "Под отбор не попало ни одной заявки.".to_string()
        } else {
            r.error.clone()
        };
    }
    let head = if r.complete {
        format!("Готово. {what} — {}", num(r.found))
    } else {
        format!("Не закончено. {what}, обработано — {}", num(r.found))
    };
    let mut text = format!("{head}: новых файлов {}, обновлено {}, без изменений {}.", num(r.created), num(r.updated), num(r.unchanged));
    // без догадок о причине и средстве: что случилось, говорит сама первая ошибка
    if r.failed > 0 {
        text.push_str(&format!(
            "\nНе выгружены: {} — повторная выгрузка попробует их снова. Первая ошибка — {}",
            num(r.failed),
            r.first_error
        ));
    }
    if !r.error.is_empty() {
        text.push_str(&format!("\n{}", r.error));
    }
    text
}
