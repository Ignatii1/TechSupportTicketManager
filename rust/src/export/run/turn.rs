//! Очередь пишущих выгрузок и места для запросов к серверу (`KnowledgeExport.Writer`, `Gate`).

use super::locked;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

/// Как часто ждущая очереди выгрузка смотрит, не остановили ли её.
const TURN_POLL: Duration = Duration::from_millis(20);

/// Очередь пишущих выгрузок (`KnowledgeExport.Writer`): окно «Поиск заявок» и автовыгрузка пишут в одну папку, и вместе их
/// временные файлы и оглавления мешали бы друг другу — вторая ждёт первую.
#[derive(Clone, Debug, Default)]
pub struct Turn(Arc<TurnState>);

#[derive(Debug, Default)]
struct TurnState {
    busy: Mutex<bool>,
    freed: Condvar,
}

/// Очередь у выгрузки в руках; отдаётся, чем бы выгрузка ни кончилась (и паникой тоже).
pub(super) struct Held<'a>(&'a TurnState);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        *locked(&self.0.busy) = false;
        self.0.freed.notify_one();
    }
}

impl Turn {
    /// Общая очередь процесса.
    pub fn shared() -> Turn {
        static SHARED: OnceLock<Turn> = OnceLock::new();
        SHARED.get_or_init(Turn::default).clone()
    }

    /// Своя очередь — для проверок одного двоичного файла, чтобы они не стояли друг за другом.
    pub fn private() -> Turn {
        Turn::default()
    }

    /// Очередь занята сейчас (`Writer.CurrentCount == 0`) — проверка до чтения карточки.
    // заглушка карточки Б2-3
    pub fn busy(&self) -> bool {
        false
    }

    /// Занять очередь, если она свободна (`Writer.Wait(0)`).
    pub(super) fn try_take(&self) -> Option<Held<'_>> {
        let mut busy = locked(&self.0.busy);
        if *busy {
            return None;
        }
        *busy = true;
        Some(Held(&self.0))
    }

    /// Дождаться очереди; None — остановили, пока ждали. «Остановить» слышно не позже чем через `TURN_POLL`.
    pub(super) fn wait(&self, stop: &AtomicBool) -> Option<Held<'_>> {
        let mut busy = locked(&self.0.busy);
        loop {
            if stop.load(SeqCst) {
                return None;
            }
            if !*busy {
                *busy = true;
                return Some(Held(&self.0));
            }
            busy = self.0.freed.wait_timeout(busy, TURN_POLL).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// Места для запросов к серверу — их `MAX_PARALLEL`, и страница списка занимает одно, как запрос по заявке: «не больше четырёх
/// разом» держится и когда следующая страница запрошена заранее (`Gate`). Очередь честная: четыре работника, вернув место и тут
/// же взяв следующую заявку, не оставят страницу без места.
pub(super) struct Gate {
    pub(super) state: Mutex<GateState>,
    changed: Condvar,
}

pub(super) struct GateState {
    free: usize,
    next: u64,
    pub(super) queue: VecDeque<u64>,
}

impl Gate {
    pub(super) fn new(places: usize) -> Gate {
        Gate { state: Mutex::new(GateState { free: places, next: 0, queue: VecDeque::new() }), changed: Condvar::new() }
    }

    /// Занять место; false — остановили, пока ждали.
    pub(super) fn enter(&self, cancelled: impl Fn() -> bool) -> bool {
        let mut state = locked(&self.state);
        let ticket = state.next;
        state.next += 1;
        state.queue.push_back(ticket);
        loop {
            if state.queue.front() == Some(&ticket) && state.free > 0 {
                state.queue.pop_front();
                state.free -= 1;
                self.changed.notify_all();
                return true;
            }
            if cancelled() {
                state.queue.retain(|t| *t != ticket);
                self.changed.notify_all();
                return false;
            }
            state = self.changed.wait_timeout(state, Duration::from_millis(10)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub(super) fn leave(&self) {
        locked(&self.state).free += 1;
        self.changed.notify_all();
    }
}
