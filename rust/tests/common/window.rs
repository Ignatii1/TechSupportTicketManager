//! Окно без экрана для проверок окон (`tests/ui.rs`, `tests/finder.rs`): программная отрисовка
//! (`MinimalSoftwareWindow`), ответы потоков — очередь, которую `pump_until` выполняет, как цикл событий. Платформа Slint
//! ставится один раз на процесс — поэтому в файле проверок окна одна проверка на всё.
//!
//! Каждое ожидание заодно смотрит, не послала ли программа запись, которой проверка не разрешала (`super::no_writes`).

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Jobs = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
pub type Windows = Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>;

/// Окна без экрана: у каждого компонента своё (доска, быстрое добавление), по порядку создания.
pub struct Headless {
    pub windows: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
    pub start: Instant,
    /// Что потоки прислали в окно (`upgrade_in_event_loop`): выполняет `pump`, как цикл событий.
    pub jobs: Jobs,
}

struct Queue(Jobs);

/// Сколько раз потоки за весь процесс слали что-то окну (`invoke_from_event_loop`). Одно число на всех: проверка берёт его до того,
/// как отпустила свой запрос, и ждёт, пока оно вырастет на столько, сколько потоков она отпустила (`wait_posted`).
static POSTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn posted() -> usize {
    POSTED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Дождаться ответов, которых ждёт эта проверка, — своих, а не любых: с `since` (`posted()` до того, как запрос отпущен) потоки
/// прислали окну ещё `n` раз. Ничего не выполняет — окно «не знает» ответов, как и надо проверке, что ловит поздний ответ.
/// Чужая работа, лежавшая в очереди раньше, в счёт не идёт (`queue.len()` её считал и пускал проверку к ответу раньше времени).
/// Годится, пока потоки, что могут прислать что-то ещё, у проверки известны: остальные ею держатся (`hold`) или их нет.
#[track_caller]
pub fn wait_posted(what: &str, since: usize, n: usize, limit: Duration) {
    let until = Instant::now() + limit;
    while posted() < since + n {
        super::no_writes();
        assert!(Instant::now() < until, "не дождались: {what} (потоки прислали {} из {n})", posted().saturating_sub(since));
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl EventLoopProxy for Queue {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, event: Box<dyn FnOnce() + Send>) -> Result<(), slint::EventLoopError> {
        self.0.lock().unwrap().push(event);
        POSTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

/// Буфер обмена окон (вставка и копирование в полях Slint); у настоящего окна — буфер Windows.
static CLIPBOARD: Mutex<Option<String>> = Mutex::new(None);

pub fn set_clipboard(text: &str) {
    *CLIPBOARD.lock().unwrap() = Some(text.to_string());
}

pub fn clipboard() -> Option<String> {
    CLIPBOARD.lock().unwrap().clone()
}

impl Platform for Headless {
    fn set_clipboard_text(&self, text: &str, which: slint::platform::Clipboard) {
        if which == slint::platform::Clipboard::DefaultClipboard {
            set_clipboard(text);
        }
    }
    fn clipboard_text(&self, which: slint::platform::Clipboard) -> Option<String> {
        (which == slint::platform::Clipboard::DefaultClipboard).then(clipboard).flatten()
    }
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.windows.borrow_mut().push(w.clone());
        Ok(w)
    }
    fn duration_since_start(&self) -> Duration {
        self.start.elapsed() + ticketboard::clock::passed()
    }
    /// Курсор в поле не мигает: картинки, снятые в разное время, иначе отличались бы на него (`repaint_palette.rs`).
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Queue(self.jobs.clone())))
    }
}

/// Выполнять, что потоки присылают в окно, как цикл событий, пока не выполнится условие (до 15 с): отвечает и тихое чтение
/// панели — ждать «первого попавшегося» ответа нельзя.
#[track_caller]
pub fn pump_until(jobs: &Jobs, done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        super::no_writes();
        let pending = std::mem::take(&mut *jobs.lock().unwrap());
        for job in pending {
            job();
        }
        if done() {
            return;
        }
        assert!(Instant::now() < until, "поток так и не ответил");
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
    }
}

/// То же с названием условия и своим сроком: не дождались за `limit` — упасть, сказав, чего. У `pump_until` общий срок и общие
/// слова; проверкам окон нужно и то и другое покороче: красная проверка не должна стоить четверти минуты.
#[track_caller]
pub fn wait_for(jobs: &Jobs, what: &str, limit: Duration, done: impl Fn() -> bool) {
    let until = Instant::now() + limit;
    loop {
        super::no_writes();
        let pending = std::mem::take(&mut *jobs.lock().unwrap());
        for job in pending {
            job();
        }
        if done() {
            return;
        }
        assert!(Instant::now() < until, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(10));
        slint::platform::update_timers_and_animations();
    }
}

/// Подождать по-настоящему и дать сработать таймерам окна.
#[track_caller]
pub fn wait(d: Duration) {
    std::thread::sleep(d);
    super::no_writes();
    slint::platform::update_timers_and_animations();
}

/// День, на котором идут проверки окон: полдень 17 марта 2027 года, среды. Другой ставит `TB_DAY=2027-02-28` — так gate проверяет, что исход не
/// зависит от того, какого числа их запустили.
pub fn stand_on_day() {
    let day = std::env::var("TB_DAY").unwrap_or_else(|_| "2027-03-17".into());
    let noon = day.parse::<chrono::NaiveDate>().expect("TB_DAY — гггг-мм-дд").and_hms_opt(12, 0, 0).unwrap();
    ticketboard::clock::set(noon.and_local_timezone(chrono::Local).unwrap().fixed_offset());
}

/// Файл, который пишет не программа (разбор агента): дата на диске — по часам проверки, как была бы в тот день.
pub fn write_that_day(file: &std::path::Path, text: &str) {
    std::fs::write(file, text).unwrap();
    std::fs::File::options().write(true).open(file).unwrap().set_modified(ticketboard::clock::now().into()).unwrap();
}

/// Поставить платформу без экрана; окна — по порядку создания, очередь ответов потоков.
pub fn install() -> (Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>, Jobs) {
    stand_on_day();
    let windows = Rc::new(RefCell::new(Vec::new()));
    let jobs = Jobs::default();
    slint::platform::set_platform(Box::new(Headless { windows: windows.clone(), start: Instant::now(), jobs: jobs.clone() })).unwrap();
    (windows, jobs)
}

/// Переписка в панели строками (`comments`): у каждой — автор и текст («Сидоров С. Проверил, бумага есть»; у голой смены статуса
/// — один автор). Окна читают её вместо прежнего одного текста `conversation`.
pub fn conversation_texts(w: &ticketboard::MainWindow) -> Vec<String> {
    use slint::Model;
    w.get_comments().iter().map(|r| format!("{} {}", r.author, r.text).trim_end().to_string()).collect()
}

/// Те же строки одним текстом, по строке на запись: «содержит ли переписка …».
pub fn conversation_text(w: &ticketboard::MainWindow) -> String {
    conversation_texts(w).join("\n")
}
