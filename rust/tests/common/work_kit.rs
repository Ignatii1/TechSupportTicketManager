//! Сбой фоновой работы (1.19.0) для проверок `work_*.rs`: какая работа где проверяется, как устроить ей сбой и как дождаться, что поток с ним
//! кончился. Подключается `#[path = "common/work_kit.rs"] mod work_kit;` рядом с `mod common;`.

#![allow(dead_code)]

use crate::common::no_writes;
use crate::common::window::Jobs;
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, Once};
use std::thread::ThreadId;
use std::time::{Duration, Instant};
pub use ticketboard::app::work::{At, CRASHED, Job, crash_next};

/// Файл проверок, в котором у работы есть сценарий.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Suite {
    Board,
    Card,
    Reply,
    Finder,
    Palette,
}

/// Без `_`: новая работа не соберётся, пока ей не назначен файл, а там без сценария проверка упадёт (`scenarios`).
pub fn suite_of(job: Job) -> Suite {
    match job {
        Job::AutoExport
        | Job::Title
        | Job::Import
        | Job::Refresh
        | Job::AutoSync
        | Job::CentreLook
        | Job::Push
        | Job::Marking
        | Job::CheckConnection
        | Job::CheckMarking
        | Job::Update
        | Job::Install => Suite::Board,
        Job::SyncCard
        | Job::SyncNew
        | Job::QuietRead
        | Job::Conversation
        | Job::Probe
        | Job::Attachment
        | Job::NoteFiles
        | Job::NoteDrop
        | Job::AskBase
        | Job::ExportCard
        | Job::Similar
        | Job::SimilarText
        | Job::AnswerStamp => Suite::Card,
        Job::ReplyRead | Job::ReplyCheck | Job::ReplySend => Suite::Reply,
        Job::FindReferences
        | Job::Find
        | Job::FindMore
        | Job::FindPreview
        | Job::FindPlaces
        | Job::FindCopy
        | Job::FindExport
        | Job::FindAsk => Suite::Finder,
        Job::PaletteIndex
        | Job::PaletteBase
        | Job::PaletteFile
        | Job::PaletteSearch
        | Job::PalettePlaces
        | Job::PalettePreview
        | Job::PaletteCommand => Suite::Palette,
    }
}

pub type Scenario = (&'static str, fn(&Jobs));

/// Все сценарии этого файла по `Job::ALL`; у работы без сценариев — падение сразу. О просьбе показать часть — `only`.
pub fn scenarios(suite: Suite, of: fn(Job) -> Vec<Scenario>) -> Vec<Scenario> {
    let mut all = Vec::new();
    for &job in Job::ALL.iter().filter(|job| suite_of(**job) == suite) {
        let these = of(job);
        assert!(!these.is_empty(), "у работы {job:?} нет сценария сбоя");
        all.extend(these);
    }
    assert!(!all.is_empty(), "в Job::ALL нет ни одной работы этого файла");
    only(all)
}

/// Те, что просили: `WORK=часть названия`; не просили — все.
pub fn only(mut all: Vec<Scenario>) -> Vec<Scenario> {
    let part = std::env::var("WORK").unwrap_or_default();
    all.retain(|(name, _)| name.contains(&part));
    all
}

// ---------- сбой ----------

/// Сколько потоков с паникой кончилось за весь процесс.
static OVER: AtomicUsize = AtomicUsize::new(0);
static TEST_THREAD: Mutex<Option<ThreadId>> = Mutex::new(None);
/// Имена упавших потоков по порядку.
static NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct End;

impl Drop for End {
    fn drop(&mut self) {
        OVER.fetch_add(1, SeqCst);
    }
}

thread_local! {
    static END: End = const { End };
}

/// Считать паники чужих потоков: отметка ставится в самом упавшем и срабатывает, когда он кончился, — всё, что он слал окну, уже в очереди.
fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        *TEST_THREAD.lock().unwrap() = Some(std::thread::current().id());
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if Some(std::thread::current().id()) != *TEST_THREAD.lock().unwrap_or_else(|e| e.into_inner()) {
                END.with(|_| {});
                NAMES.lock().unwrap_or_else(|e| e.into_inner()).push(std::thread::current().name().unwrap_or("").to_string());
            }
            before(info);
        }));
    });
}

#[derive(Clone, Copy)]
pub struct Crash(usize, Job);

impl Crash {
    /// Упавший поток назван по работе: этим именем он записан в errors.log.
    #[track_caller]
    fn named(&self) {
        let names = NAMES.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert!(names.iter().any(|n| n == self.1.name()), "поток работы {:?} зовётся «{}», а упали: {names:?}", self.1, self.1.name());
    }

    /// Поток с паникой кончился.
    pub fn over(&self) -> bool {
        OVER.load(SeqCst) > self.0
    }
}

/// Следующий заход этой работы упадёт.
pub fn crash(job: Job, at: At) -> Crash {
    watch();
    NAMES.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let crash = Crash(OVER.load(SeqCst), job);
    crash_next(job, at);
    crash
}

// ---------- прежние окна ----------

thread_local! {
    static BOARDS: RefCell<Vec<slint::Weak<ticketboard::MainWindow>>> = const { RefCell::new(Vec::new()) };
}

/// Окна прежних сценариев живут до конца процесса, а с ними их паузы: открытая там панель через свои 400 мс начала бы поиск похожих и забрала
/// бы сбой, устроенный этому окну. Поэтому у прежних панель и быстрый поиск закрываются.
pub fn retire_earlier(now: &ticketboard::MainWindow) {
    BOARDS.with(|all| {
        let mut all = all.borrow_mut();
        for w in all.iter().filter_map(|w| w.upgrade()) {
            w.set_panel_open(false);
            w.set_palette_open(false);
        }
        all.push(w_of(now));
    });
}

fn w_of(w: &ticketboard::MainWindow) -> slint::Weak<ticketboard::MainWindow> {
    slint::ComponentHandle::as_weak(w)
}

// ---------- ожидание ----------

const WAIT: Duration = Duration::from_secs(5);

/// Выполнить, что потоки уже прислали окну, и сработавшие таймеры.
pub fn turn(jobs: &Jobs) {
    let pending = std::mem::take(&mut *jobs.lock().unwrap());
    for job in pending {
        job();
    }
    slint::platform::update_timers_and_animations();
}

/// Выполнять ответы окну, пока не выполнится; false — не дождались.
pub fn settles(jobs: &Jobs, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + WAIT;
    loop {
        no_writes();
        turn(jobs);
        if done() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[track_caller]
pub fn until(jobs: &Jobs, what: &str, done: impl Fn() -> bool) {
    assert!(settles(jobs, done), "не дождались: {what}");
}

/// На экране — эти слова; не дождались — что там вместо них.
#[track_caller]
pub fn says(jobs: &Jobs, what: &str, want: &str, got: impl Fn() -> String) {
    let found = settles(jobs, || got().contains(want));
    assert!(found, "{what}: ждали «{want}», на экране «{}»", got());
}

/// Поток упал и кончился, а всё, что он прислал, окно разобрало.
#[track_caller]
pub fn fell(jobs: &Jobs, crash: Crash) {
    until(jobs, "сбой: работа должна идти через `work` и упасть", || crash.over());
    crash.named();
    turn(jobs);
}

/// То же, но окно ещё не слышало ответа: можно успеть начать другое.
#[track_caller]
pub fn fell_unheard(crash: Crash) {
    let until = Instant::now() + WAIT;
    while !crash.over() {
        assert!(Instant::now() < until, "не дождались сбоя: работа должна идти через `work` и упасть");
        std::thread::sleep(Duration::from_millis(5));
    }
    crash.named();
}
