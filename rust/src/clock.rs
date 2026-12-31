//! Часы программы — одни на всех: день, возраст карточки, «прочитано недавно» спрашивают здесь, а не у системы. Сама программа часы только
//! читает; ставят день и двигают время проверки — иначе их исход зависел бы от того, какого числа и как быстро их запустили (1.18.0:
//! проверка перерисовки была зелёной 29 декабря и красной 30-го). Настоящее ожидание — сеть, git, диск — идёт по системным часам:
//! сдвиг времени не должен обрывать запрос. Кто и где спрашивает время, держит `tests/architecture.rs`.

use crate::board::{Date, ticks};
use chrono::{Local, TimeDelta};
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::time::{Duration, Instant};

/// Насколько часы проверки впереди системных, нс: дата и секундомер. В программе оба — ноль.
static DATE: AtomicI64 = AtomicI64::new(0);
static STOPWATCH: AtomicI64 = AtomicI64::new(0);

/// Сейчас, по часам компьютера, — с точностью .NET (100 нс): что запишем, то C# и прочтёт.
pub fn now() -> Date {
    ticks((Local::now() + TimeDelta::nanoseconds(DATE.load(SeqCst))).fixed_offset())
}

/// Секундомер: от чего считать, давно ли прочитано.
pub fn instant() -> Instant {
    Instant::now() + passed()
}

/// Проверкам: сейчас — `at`, и время идёт дальше.
pub fn set(at: Date) {
    let ahead = at.signed_duration_since(Local::now()).num_nanoseconds();
    DATE.store(ahead.expect("часы проверки — не дальше трёх веков"), SeqCst);
}

/// Проверкам: прошло `by` — и на дате, и на секундомере.
pub fn advance(by: Duration) {
    let by = i64::try_from(by.as_nanos()).expect("часы проверки — не дальше трёх веков");
    DATE.fetch_add(by, SeqCst);
    STOPWATCH.fetch_add(by, SeqCst);
}

/// Проверкам: сколько прибавил `advance` — столько же прибавляют таймерам окна (`tests/common/window.rs`).
pub fn passed() -> Duration {
    Duration::from_nanos(STOPWATCH.load(SeqCst).unsigned_abs())
}
