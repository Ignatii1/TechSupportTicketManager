//! Выгрузка выбранных заявок файлами (`KnowledgeExport.ExportRowsAsync`, `Job`, `Conclude`, `Retrying`; `SearchViewModel.Summary`):
//! по четыре заявки разом, не менявшиеся пропускаются без запросов, остальные читаются целиком (карточка и вся история, сбои
//! сети и сервера — с повторами) и ложатся файлом на место; выключатель при серии сбоев, ход для окна, «Остановить», проверка,
//! что записанное не пропало, оглавления в конце. Вложения — по настройке и роли: лежащие в базе — ссылкой, недостающие докачиваются.

mod found;
mod turn;

use super::files::{self, FilesSeen, Known};
use super::notes::{self, Noted};
use super::{
    Attachment, AttachmentScope, AttachmentState, Context, MAX_LIFETIME_PAGES, downloads, format_with, is_html, role_of, with_details,
};
use crate::disk;
use crate::intraservice::query::{CHANGED_ASC_SORT, DEFAULT_SORT, STABLE_SORT, TaskQuery};
use crate::intraservice::{
    Client, Event, Found, LIFETIME_PAGE_SIZE, LifetimePage, SearchPage, Task, TaskFile, brief, capped, headline, http_code, is_transient,
};
pub use found::{FoundRun, LIST_PAGE_SIZE, export_found, found_notes, invalid_limit};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use turn::Gate;
pub use turn::Turn;

pub const STARTING: &str = "Начинаю…";

/// С какого размера файл вложения кладётся в files-lfs: GitHub предупреждает о файлах от 50 МБ и не принимает больше 100 МБ
/// (`LargeFile`; его называет и SCHEMA.md).
pub const LARGE_FILE: u64 = 50 * 1024 * 1024;

/// Запросов к серверу разом: он общий, с остальными пользователями (`MaxParallel`).
const MAX_PARALLEL: usize = 4;
/// Подряд столько заявок не прочиталось из-за сети или сервера, и ни одной удачной между ними — сервер лёг или пропала сеть
/// (`TransientLimit`).
const TRANSIENT_LIMIT: usize = 30;
/// Подряд столько ответов 500 без единой удачи — сервер сломался (`ServerErrorLimit`). Заявке с 500 повтор один, не три.
const SERVER_ERROR_LIMIT: usize = 100;
/// Столько отказов (не сеть), а ни одна заявка не записалась и не оказалась готовой с прошлого раза — нет доступа к карточкам,
/// сменился адрес (`NothingWorksLimit`).
const NOTHING_WORKS_LIMIT: usize = 25;
/// Подряд столько файлов не записалось — диск полон или папка недоступна (`WriteFailLimit`).
const WRITE_FAIL_LIMIT: usize = 10;
/// Ход для окна — не чаще, чем раз в столько мс (четыре раза в секунду).
const REPORT_EVERY_MS: u64 = 250;
/// Скорость в ходе — не раньше стольких мс от первого замера (и десяти заявок) (`RateWarmup`).
const RATE_WARMUP_MS: u64 = 5_000;
/// Окно скорости — полминуты (`RateMeter.Window`).
const RATE_WINDOW_MS: u64 = 30_000;

const STOPPED_BEFORE_START: &str = "Остановлено до начала — ничего не записано.";
const STOPPED_WAITING: &str = "Остановлено, пока ждали другую выгрузку, — ничего не записано.";
const CHECKING: &str = "Проверяю, что файлы на месте…";

/// «Выгрузка пошла» (`started` у `InTurnAsync`): окно запоминает папку, только когда в неё что-то легло. Один раз за выгрузку —
/// у первой заявки, чей файл верен или лёг с ошибкой вложения; из потока выгрузки.
#[derive(Clone)]
pub struct Started {
    tell: Arc<dyn Fn() + Send + Sync>,
    told: Arc<AtomicBool>,
}

impl Started {
    pub fn new(tell: impl Fn() + Send + Sync + 'static) -> Started {
        Started { tell: Arc::new(tell), told: Arc::default() }
    }

    fn tell(&self) {
        if !self.told.swap(true, SeqCst) {
            (self.tell)();
        }
    }
}

impl std::fmt::Debug for Started {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Started")
    }
}

/// Паузы перед повторами сбойного запроса (сеть, 5xx): 2, 5 и 15 секунд (`RetryDelays`); и сколько ждать, прежде чем проверять,
/// что записанные файлы на месте: антивирус удаляет не в ту же миллисекунду (`VanishWait`).
#[derive(Clone, Debug)]
pub struct Options {
    pub retry_delays: Vec<Duration>,
    pub vanish_wait: Duration,
    /// Срок одной страницы списка при выгрузке по отбору (`ListTimeout`): сервер сортирует и считает весь список.
    pub list_timeout: Duration,
    /// С какого размера файл вложения — в files-lfs (`LfsFrom`); меняют только проверки.
    pub lfs_from: u64,
    /// Подмена временного закачки настоящим (`MoveFile` C#): занятый антивирусом файл на Linux не устроить.
    pub move_file: fn(&Path, &Path) -> io::Result<()>,
    /// Создание временного файла закачки: ошибку диска на Linux от root не устроить.
    pub create_temp: fn(&Path) -> io::Result<fs::File>,
    /// Очередь писать (`Writer`): по умолчанию одна на процесс; проверкам одного двоичного файла — своя, чтобы они не стояли друг за другом.
    pub turn: Turn,
    /// За выгрузкой следит окно (`Progress is not null` у C#): только тогда в итог идёт объём папки вложений. Заход автовыгрузки не
    /// слушает — ему обход всей папки ни к чему.
    pub listens: bool,
    /// Список файлов в папке вложений заявки (`FileList` C#): папку, что не читается, на Linux от root не устроить.
    pub list_files: fn(&Path) -> io::Result<Vec<PathBuf>>,
    /// Что сделать, когда выгрузка пошла; None — ничего (автовыгрузка папку не запоминает).
    pub started: Option<Started>,
    /// Встать в очередь, если пишет другая выгрузка (`queue` C#); `false` — сразу `ExportResult { busy: true, .. }`, ничего не
    /// прочитано и не записано (кнопка «В базу знаний»).
    pub queue: bool,
    /// Чем читать снимки базы и сколько за заход (`texts_queue`).
    pub reader: crate::ocr::Reader,
    pub texts: super::texts_queue::Budget,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            retry_delays: vec![Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15)],
            vanish_wait: Duration::from_secs(3),
            list_timeout: Duration::from_secs(60),
            lfs_from: LARGE_FILE,
            move_file: |from, to| fs::rename(from, to),
            create_temp: |path| fs::OpenOptions::new().write(true).create_new(true).open(path),
            turn: Turn::shared(),
            listens: true,
            list_files: files::list_files,
            started: None,
            queue: true,
            reader: Default::default(),
            texts: Default::default(),
        }
    }
}

/// Итог выгрузки (`ExportResult`).
#[derive(Clone, Debug, Default)]
pub struct ExportResult {
    pub found: usize,
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub failed: usize,
    pub first_error: String,
    pub error: String,
    pub complete: bool,
    /// Номера заявок, чей файл теперь соответствует серверу: записан или не менялся — и не пропал после записи. Только у `export_rows`.
    pub current: BTreeSet<i32>,
    /// Из `current` — те, чей файл записан сейчас: true — его не было. Только у `export_rows`.
    pub written: BTreeMap<i32, bool>,
    /// Почему не выгружена — у каждой заявки своя ошибка (и у пропавшей после записи). Только у `export_rows`.
    pub errors: BTreeMap<i32, String>,
    /// Номера заявок, чей файл не записался (прочитать заявку удалось). Только у `export_rows`.
    pub not_written: BTreeSet<i32>,
    /// Номера заявок, чей файл не дало записать то, что лежит на его месте (временный рядом записался). Только у `export_rows`.
    pub path_blocked: BTreeSet<i32>,
    /// Сколько выгрузка ждала очереди писать: у `export_rows` и `export_found`.
    pub waited: Duration,
    /// Пишет другая выгрузка, а эта в очередь не встала (`Options::queue == false`): ничего не прочитано и не записано.
    pub busy: bool,
}

/// Заявка, чей файл записан.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub id: i32,
    pub title: String,
    /// Файла в базе не было.
    pub new: bool,
}

impl ExportResult {
    /// Записанные из этих строк, по их порядку.
    pub fn written_of(&self, rows: &[Found]) -> Vec<Written> {
        rows.iter().filter_map(|r| self.written.get(&r.id).map(|new| Written { id: r.id, title: r.name.clone(), new: *new })).collect()
    }
}

/// Что сказать, когда пишет другая выгрузка, а эта в очередь не встаёт (`KnowledgeExport.Busy`).
pub const BUSY: &str = "сейчас пишет другая выгрузка (окно «Поиск заявок» или автовыгрузка) — нажмите, когда она закончится";

/// Ход выгрузки, пока она ждёт очереди писать (`Waiting`).
pub const WAITING: &str = "Жду: сейчас пишет другая выгрузка…";

/// Вся история заявки: страницу даёт `page` (None — остановили). Сервер присылает номера страниц — верим ему; не присылает —
/// конец по неполной странице; та же страница снова — новых записей нет, стоп. Дошли до `MAX_LIFETIME_PAGES`, а страницы ещё
/// есть, — история урезана. Записи, что успели прочесть, отдаются и при ошибке (`ReadLifetimeAsync`).
fn lifetime_with(page: impl Fn(i32) -> Option<Result<LifetimePage, String>>) -> Option<(Vec<Event>, Result<bool, String>)> {
    let mut all: Vec<Event> = Vec::new();
    let mut keys = HashSet::new();
    for n in 1..=MAX_LIFETIME_PAGES {
        let got = match page(n)? {
            Ok(got) => got,
            Err(e) => return Some((all, Err(e))),
        };
        let (before, count) = (all.len(), got.events.len());
        for e in got.events {
            if keys.insert((e.date, e.author.clone(), e.status.clone(), e.comment.clone())) {
                all.push(e);
            }
        }
        let more = if got.paged { got.has_more } else { count >= LIFETIME_PAGE_SIZE as usize };
        if all.len() == before || !more {
            break;
        }
        if n == MAX_LIFETIME_PAGES {
            return Some((all, Ok(true)));
        }
    }
    Some((all, Ok(false)))
}

/// Вся история заявки без повторов (`ReadLifetimeAsync(client, id, ct)`): заход сам решает, что делать со сбоем сети. Записи,
/// ошибка («» — прочитана), урезана ли.
pub fn read_lifetime(client: &Client, id: i32) -> (Vec<Event>, String, bool) {
    let Some((events, result)) = lifetime_with(|n| Some(client.get_lifetime_page(id, n))) else {
        unreachable!("страницу дают всегда — остановить нечем")
    };
    match result {
        Ok(truncated) => (events, String::new(), truncated),
        Err(error) => (events, error, false),
    }
}

/// «Файл этой строки уже верен при таких вложениях» (`KnowledgeExport.Unchanged`): правило пропуска самой выгрузки, по строке и
/// лениво — папка месяца читается по именам один раз, когда спросили о первой её строке, свойства файла — когда спросили о его
/// заявке. Папки нет, не прочитать — «не верен»: решит сама выгрузка, это лишь сбережение порции. Только чтение.
pub fn unchanged<'a>(dir: &'a Path, rows: &[Found]) -> impl FnMut(&Found, AttachmentScope) -> bool + 'a {
    let tickets = dir.join(files::TICKETS_FOLDER);
    let mut wanted: HashMap<String, HashSet<i32>> = HashMap::new();
    for r in rows {
        wanted.entry(crate::rules::fold(&files::shard_of(r.created.as_ref()))).or_default().insert(r.id);
    }
    let mut listed: HashMap<String, HashMap<i32, Known>> = HashMap::new();
    move |f, scope| {
        let shard = files::shard_of(f.created.as_ref());
        let existing = listed.entry(crate::rules::fold(&shard)).or_insert_with(|| {
            let ids = wanted.get(&crate::rules::fold(&shard)).cloned().unwrap_or_else(|| HashSet::from([f.id]));
            files::scan_names(&tickets, &ids, std::slice::from_ref(&shard))
        });
        files::ours_of(dir, &tickets, existing, f, scope).1
    }
}

fn not_started(why: String) -> ExportResult {
    ExportResult { error: why, ..ExportResult::default() }
}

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

/// Что прочиталось о заявке: карточка, вся история и урезана ли она.
type Read = (Task, Vec<Event>, bool);

/// Одна выгрузка: общие счётчики, выключатель и всё, что нужно шагу одной заявки (`Job`). Счётчики трогают до четырёх заявок
/// разом; `existing` после подготовки только читается.
struct Job<'a> {
    client: &'a Client,
    root: &'a Path,
    tickets: PathBuf,
    ticket_url: &'a (dyn Fn(i32) -> String + Sync),
    context: &'a Context,
    progress: &'a (dyn Fn(String) + Sync),
    stop: &'a AtomicBool,
    options: &'a Options,
    gate: Gate,
    /// Выключатель: ставится и пользователем (`stop`), и серией сбоев (`trip`) — всё, что идёт к серверу, смотрит на него.
    abort: AtomicBool,
    /// Сколько заявок будет всего; 0 — неизвестно (при выгрузке по отбору узнаётся по ходу списка).
    target: AtomicUsize,
    clock: Instant,
    /// Месяцы, где что-то записано или убрано, — их оглавления перепишутся.
    touched: Mutex<Vec<String>>,
    /// Записанные файлы: номер, путь и когда записан (мс от начала): на месте ли они, проверяется в конце.
    written: Mutex<Vec<(i32, PathBuf, u64)>>,
    /// Записанное, чего на месте уже нет (`Vanished`).
    vanished: Mutex<Vec<i32>>,
    /// Что выгрузка говорит каждой заявке: чей файл верен, у кого своя ошибка, чей файл не записался и почему (`Current`, `Errors`,
    /// `NotWritten`, `PathBlocked`). Ведётся, только когда `track` — у выгрузки строк; массовой хватит счёта и первой ошибки.
    track: bool,
    current: Mutex<BTreeSet<i32>>,
    /// Чьи файлы легли: true — файла не было.
    wrote: Mutex<BTreeMap<i32, bool>>,
    errors: Mutex<BTreeMap<i32, String>>,
    not_written: Mutex<BTreeSet<i32>>,
    path_blocked: Mutex<BTreeSet<i32>>,
    /// Ошибка не скачавшегося вложения целиком: в состоянии вложения — только строка для файла заявки (`Attachment.Error`).
    file_errors: Mutex<HashMap<(i32, i32), String>>,
    /// Месяцы, чьи оборванные записи уже убраны, — раз за выгрузку.
    swept: Mutex<HashSet<String>>,
    created: AtomicUsize,
    updated: AtomicUsize,
    unchanged: AtomicUsize,
    failed: AtomicUsize,
    done: AtomicUsize,
    /// Подряд сбоев сети и сервера; подряд ответов 500; отказов за всю выгрузку; подряд ошибок записи.
    transient: AtomicUsize,
    server_errors: AtomicUsize,
    refused: AtomicUsize,
    write_fails: AtomicUsize,
    tripped: AtomicBool,
    first_error: Mutex<String>,
    fatal: Mutex<String>,
    files: Mutex<FilesSeen>,
    /// Скачано (сколько файлов, из них крупных, сколько байт) и сколько байт пришло по сети, с оборванными и повторами (для
    /// хода); `lfs_note` — почему нет правила LFS (пусто — есть) (`FilesSaved`, `FilesLarge`, `FilesBytes`, `BytesSeen`, `LfsNote`).
    files_saved: AtomicUsize,
    files_large: AtomicUsize,
    files_bytes: AtomicU64,
    bytes_seen: AtomicU64,
    lfs_note: String,
    last_report: AtomicU64,
    rate: Mutex<RateMeter>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Job<'_> {
    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    /// Остановили — или выключили Интрасервис: клиент закрыт, и его отказы — не сбои.
    fn cancelled(&self) -> bool {
        self.abort.load(SeqCst) || self.stop.load(SeqCst) || self.client.is_closed()
    }

    /// Подождать, но не дольше, чем идёт выгрузка; false — остановили.
    fn sleep(&self, pause: Duration) -> bool {
        disk::pause_unless(pause, &|| self.cancelled()) && !self.cancelled()
    }

    fn touch(&self, shard: &str) {
        let mut touched = locked(&self.touched);
        if !shard.is_empty() && !touched.iter().any(|t| crate::rules::fold(t) == crate::rules::fold(shard)) {
            touched.push(shard.to_string());
        }
    }

    /// Выключатель: останавливает выгрузку по причине (первая причина остаётся, как бы ни совпали две заявки).
    fn trip(&self, reason: String) {
        if self.tripped.swap(true, SeqCst) {
            return;
        }
        *locked(&self.fatal) = reason;
        self.abort.store(true, SeqCst);
    }

    /// Заявка не прочиталась. Неверный логин — сразу стоп; серия сбоев сети без единого успеха, или ни одной удачной из первых
    /// многих — тоже: так выгрузка не долбит лежащий сервер и не жжёт часы впустую (`Fail`).
    fn fail(&self, id: i32, error: &str) {
        if self.track {
            locked(&self.errors).insert(id, error.to_string()); // по заявкам — только выбранным строкам: массовой выгрузке хватит счёта
        }
        if self.failed.fetch_add(1, SeqCst) == 0 {
            *locked(&self.first_error) = format!("#{id}: {error}");
        }
        let code = http_code(error);
        if code == Some(401) {
            self.trip("Выгрузка прервана: сервер не принимает логин и пароль (HTTP 401) — проверьте их в настройках.".into());
        } else if is_transient(error) {
            if code == Some(500) {
                if self.server_errors.fetch_add(1, SeqCst) + 1 >= SERVER_ERROR_LIMIT {
                    self.trip(format!(
                        "Выгрузка прервана: {SERVER_ERROR_LIMIT} заявок подряд сервер ответил ошибкой 500 (последняя — #{id}: {}). Похоже, он не справляется или сломан: подождите и запустите выгрузку снова.",
                        brief(error)
                    ));
                }
            } else if self.transient.fetch_add(1, SeqCst) + 1 >= TRANSIENT_LIMIT {
                self.trip(format!(
                    "Выгрузка прервана: {TRANSIENT_LIMIT} заявок подряд не прочитались из-за сети или сервера (последняя — #{id}: {}). Проверьте связь; если компьютер засыпал — не давайте ему.",
                    brief(error)
                ));
            }
        } else if self.refused.fetch_add(1, SeqCst) + 1 >= NOTHING_WORKS_LIMIT
            && self.created.load(SeqCst) + self.updated.load(SeqCst) + self.unchanged.load(SeqCst) == 0
        {
            // в причине — отказ, на котором оборвалось: первая ошибка выгрузки могла быть и записью файла
            self.trip(format!(
                "Выгрузка прервана: ни одна из {NOTHING_WORKS_LIMIT} заявок не прочиталась (последняя — #{id}: {}).",
                brief(error)
            ));
        }
    }

    /// Файл заявки соответствует серверу (`Ready`).
    fn ready(&self, id: i32) {
        if self.track {
            locked(&self.current).insert(id);
        }
        self.options.started.iter().for_each(Started::tell);
    }

    /// Файл заявки лёг, но верным ещё не стал (не скачалось вложение): выгрузка в папку пошла, а заявка — в ошибках (`Landed`).
    fn landed(&self, id: i32, error: String) {
        if self.track {
            locked(&self.errors).insert(id, error);
        }
        self.options.started.iter().for_each(Started::tell);
    }

    /// Файл не записался; `path_blocked` — временный рядом записался, а подмена нет: мешает то, что лежит на месте самого файла.
    fn write_failed(&self, id: i32, message: &str, path_blocked: bool) {
        if self.track {
            if path_blocked {
                locked(&self.path_blocked).insert(id);
            }
            locked(&self.errors).insert(id, format!("файл не записан: {message}"));
            locked(&self.not_written).insert(id);
        }
        if self.failed.fetch_add(1, SeqCst) == 0 {
            *locked(&self.first_error) = format!("#{id}: файл не записан: {message}");
        }
        if self.write_fails.fetch_add(1, SeqCst) + 1 >= WRITE_FAIL_LIMIT {
            self.trip(format!(
                "Выгрузка прервана: файлы не записываются ({WRITE_FAIL_LIMIT} подряд) — {message}. Проверьте место на диске, доступ к папке и длину пути к ней."
            ));
        }
    }

    /// Ход для окна: «Выгружено 1250 из 98000 · осталось ~3 ч 12 мин», не чаще четырёх раз в секунду; сколько всего,
    /// неизвестно — вместо «осталось» скорость (`Report`).
    fn report(&self, force: bool) {
        let now = self.now();
        if !force && now.saturating_sub(self.last_report.load(SeqCst)) < REPORT_EVERY_MS {
            return;
        }
        self.last_report.store(now, SeqCst);
        let (done, target) = (self.done.load(SeqCst), self.target.load(SeqCst));
        let landed = self.created.load(SeqCst) + self.updated.load(SeqCst) + self.unchanged.load(SeqCst);
        let line = progress_line(landed, done, target, self.failed.load(SeqCst), self.bytes_seen.load(SeqCst), |n| {
            locked(&self.rate).per_second(now, n)
        });
        (self.progress)(line);
    }

    /// Вызвать `call`; сбой сети или сервера повторить после пауз из `retry_delays`: 500 — один раз, остальное — все паузы.
    /// Логин, доступ, «нет такой», непонятный ответ повтор не лечит — ответ возвращается сразу. None — остановили (`Retrying`).
    fn retrying<T>(&self, call: impl Fn() -> Result<T, String>) -> Option<Result<T, String>> {
        self.retrying_noting(call, |_| {})
    }

    /// То же; `noting` — что сказать перед паузой (ход для окна: «Список: … — повторяю…»).
    fn retrying_noting<T>(&self, call: impl Fn() -> Result<T, String>, noting: impl Fn(&str)) -> Option<Result<T, String>> {
        for attempt in 0.. {
            if self.cancelled() {
                return None;
            }
            let result = call();
            if self.cancelled() {
                return None;
            }
            let Err(error) = &result else { return Some(result) };
            let delays = &self.options.retry_delays;
            let limit = if http_code(error) == Some(500) { delays.len().min(1) } else { delays.len() };
            if !is_transient(error) || attempt >= limit {
                return Some(result);
            }
            noting(error);
            if !self.sleep(delays[attempt]) {
                return None;
            }
        }
        None
    }

    /// Карточка и вся история заявки (с повторами) — из них пишется файл; не прочиталось одно из двух — ошибка (`ReadAsync`).
    fn read(&self, id: i32) -> Option<Result<Read, String>> {
        let task = match self.retrying(|| self.client.get_task(id))? {
            Ok(task) => task,
            Err(e) => return Some(Err(e)),
        };
        let (all, result) = lifetime_with(|page| self.retrying(|| self.client.get_lifetime_page(id, page)))?;
        Some(result.map(|truncated| (task, all, truncated)))
    }

    /// Одна заявка: не менялась — пропуск; иначе карточка и переписка с сервера и файл на место. Сбой одной заявки считается
    /// и не останавливает остальные (до выключателя). false — остановили: заявка не обработана и не считается (`ExportCoreAsync`).
    fn export_core(&self, f: &Found, existing: &HashMap<i32, Known>) -> bool {
        let (shard, name) = files::place_of(&self.tickets, f);
        // наши файлы с номером этой заявки; заметка пользователя с номером в имени не удаляется и не мешает заявке считаться
        // неизменной; не менялась с прошлой выгрузки — переписку не перечитываем
        let (ours, unchanged) = files::ours_of(self.root, &self.tickets, existing, f, self.context.attachments);
        if unchanged {
            self.unchanged.fetch_add(1, SeqCst);
            self.ready(f.id);
            return true;
        }
        let (task, events, truncated) = match self.read(f.id) {
            None => return false,
            Some(Err(error)) => {
                self.fail(f.id, &error);
                return true;
            }
            Some(Ok(read)) => read,
        };
        self.transient.store(0, SeqCst); // сервер отвечает — серии сбоев прервались
        self.server_errors.store(0, SeqCst);
        let row = with_details(f, &task);
        // вложения — до файла заявки: ссылки в нём ведут на уже лежащие файлы
        let mut seen = FilesSeen::default();
        let mut fetch = |file: &TaskFile, name: &str, plain: &Path, large: &Path| self.download(f.id, file, name, plain, large);
        let download: Option<files::Download<'_>> =
            if downloads(self.context.attachments, &role_of(&row, &events, self.context)) { Some(&mut fetch) } else { None };
        // папку вложений не прочитать — полная ошибка диска нужна итогу (`FileFailed(…, ex.Message, …)`), а в состоянии вложения — только
        // короткая строка для файла заявки
        let unreadable = Mutex::new(String::new());
        let list = |folder: &Path| {
            (self.options.list_files)(folder).inspect_err(|e| *locked(&unreadable) = format!("папка вложений не читается: {e}"))
        };
        let attachments: Vec<Attachment> = files::save_files_with(self.root, &row, &shard, &mut seen, &list, download);
        let unreadable = locked(&unreadable).clone();
        if self.track && !unreadable.is_empty() {
            for a in attachments.iter().filter(|a| matches!(a.state, AttachmentState::Failed { .. })) {
                locked(&self.file_errors).insert((f.id, a.file.id), unreadable.clone());
            }
        }
        self.add_files(seen);
        // ponytail: остановили — файл заявки не пишется, следующая выгрузка перечитает её. C# не пишет его, только если
        // остановка прервала закачку (`ct` смотрят перед вызовом), а `retrying` здесь смотрит и после: заявка, дочитанная в миг
        // остановки, не пишется и у той, что вложений не качала
        if self.cancelled() {
            return false;
        }
        let rel = format!("{shard}/{name}");
        let noted = match self.former_notes(existing.get(&f.id), &rel) {
            Ok(noted) => noted,
            Err(why) => {
                self.write_failed(f.id, &why, true); // беда этой заявки, а не папки
                return true;
            }
        };
        let text = format_with(&row, &events, &(self.ticket_url)(f.id), &crate::board::now(), truncated, self.context, Some(&attachments));
        let text = notes::put(&text, &noted);
        let path = self.tickets.join(&shard).join(&name);
        let wrote = match path.parent() {
            Some(folder) => fs::create_dir_all(folder).and_then(|()| disk::write_atomic(&path, &text)),
            None => disk::write_atomic(&path, &text),
        };
        if let Err(e) = wrote {
            self.write_failed(f.id, &format!("{e}: '{}'", path.display()), disk::is_path_blocked(&e)); // занят редактором, антивирусом — в следующий раз; много подряд — диск
            return true;
        }
        locked(&self.written).push((f.id, path, self.now()));
        self.touch(&shard);
        // переименовали заявку (или остался дубль) — прежние наши файлы с этим номером больше не нужны
        for stale in ours.iter().filter(|s| !files::same_path(s, &rel)) {
            // занят — уберёт следующая запись этой заявки
            let _ = fs::remove_file(self.tickets.join(stale));
            if let Some(folder) = Path::new(stale).parent().and_then(Path::file_name) {
                self.touch(&folder.to_string_lossy());
            }
        }
        self.write_fails.store(0, SeqCst);
        if self.track {
            locked(&self.wrote).insert(f.id, ours.is_empty());
        }
        if ours.is_empty() {
            self.created.fetch_add(1, SeqCst)
        } else {
            self.updated.fetch_add(1, SeqCst)
        };
        files::prune_files(self.root, &row, &shard, &attachments);
        // вложение не скачалось — файл заявки записан без ревизии (следующая выгрузка перечитает её), но ещё не верный. Это беда
        // самой заявки, даже сетевой сбой или 401 (к файлам, может, не пускает вход API): автовыгрузка повторит её несколько
        // заходов и пропустит, а не встанет на ней навсегда — первая строка постоянная, без кода и не «сеть» (`OfTicket`)
        match attachments.iter().find(|a| matches!(a.state, AttachmentState::Failed { .. })) {
            Some(failed) => {
                let AttachmentState::Failed { note } = &failed.state else { unreachable!("найдено по состоянию") };
                let error = locked(&self.file_errors).get(&(f.id, failed.file.id)).cloned().unwrap_or_else(|| note.clone());
                self.landed(
                    f.id,
                    format!("не скачалось вложение — файл заявки записан без него\n«{}»: {error}", super::attachment_title(&failed.file)),
                );
            }
            None => self.ready(f.id),
        }
        true
    }

    /// Заметки карточки из прежних файлов заявки, и под другими именами, — новый их перенесёт (1.13.0). Прежний не прочёлся — ошибка:
    /// запись поверх потеряла бы их. `rel` — место нового: там ищем, даже если просмотр папки файла не показал.
    fn former_notes(&self, former: Option<&Known>, rel: &str) -> Result<Vec<Noted>, String> {
        let listed: Vec<&str> = former.iter().flat_map(|k| k.rel.iter().chain(&k.others)).map(String::as_str).collect();
        let own = Some(rel).filter(|rel| !listed.iter().any(|p| files::same_path(p, rel)));
        let mut all: Vec<Noted> = Vec::new();
        for path in listed.into_iter().chain(own).map(|p| self.tickets.join(p)) {
            match fs::read(&path) {
                Ok(bytes) => {
                    let mut more = notes::read(&String::from_utf8_lossy(&bytes));
                    more.retain(|n| !all.contains(n)); // одна заметка в двух файлах — одна
                    all.extend(more);
                }
                // файла нет или на его месте папка: что мешает, скажет сама запись
                Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) || path.is_dir() => {}
                Err(e) => return Err(format!("прежний не читается: {e}: '{}'", path.display())),
            }
        }
        all.sort_by_key(|n| n.when);
        Ok(all)
    }

    /// Пришло байт вложения (для хода) (`Received`).
    fn received(&self, bytes: u64) {
        self.bytes_seen.fetch_add(bytes, SeqCst);
        self.report(false);
    }

    fn file_failed(&self, ticket: i32, file: &TaskFile, error: &str, note: &str) -> Attachment {
        if self.track {
            locked(&self.file_errors).insert((ticket, file.id), error.to_string());
        }
        files::failed(ticket, file, error, note, &mut locked(&self.files))
    }

    /// Один файл: во временный рядом с местом в files/ (сбой сети и 5xx — повтор с начала), дорос до `lfs_from` — переезжает в
    /// files-lfs/ (без правила LFS — не кладётся). Временный не остаётся ни при сбое, ни при «Остановить» (`DownloadAsync`).
    fn download(&self, ticket: i32, file: &TaskFile, name: &str, plain: &Path, large_dir: &Path) -> Attachment {
        // ponytail: остановили — вложение не считается и в файл заявки не попадёт (его не пишут): состояние для вида
        let stopped = Attachment { file: file.clone(), state: AttachmentState::Skipped };
        if self.cancelled() {
            return stopped;
        }
        let (target, lfs_from) = (plain.join(name), self.options.lfs_from);
        // правила LFS нет — крупный не положить: дальше порога его и не качаем
        let limit = if self.lfs_note.is_empty() { u64::MAX } else { lfs_from };
        // html ждём только у html-вложения: у безымянного страницу входа не отличить от файла, а сочтённая файлом, она осталась
        // бы в базе навсегда — лучше видимый сбой
        let html = is_html(name);
        let (tmp, disk) = (RefCell::new(None::<PathBuf>), RefCell::new(None::<io::Error>));
        let written = |e: &dyn std::fmt::Display| self.file_failed(ticket, file, &format!("файл не записан: {e}"), "файл не записан");
        let run = || -> Option<Attachment> {
            if let Err(e) = fs::create_dir_all(plain) {
                return Some(written(&e));
            }
            let got = self.retrying(|| {
                if let Some(old) = tmp.borrow_mut().take() {
                    // временный прошлой попытки: уберёт `sweep_temps`
                    let _ = fs::remove_file(old);
                }
                let path = disk::file_temp(&target);
                let mut out = match (self.options.create_temp)(&path) {
                    Ok(out) => out,
                    Err(e) => {
                        *disk.borrow_mut() = Some(e);
                        return Err(String::new()); // не сеть — повтор не лечит
                    }
                };
                *tmp.borrow_mut() = Some(path);
                let mut seen = 0;
                let got = self.client.download_file(
                    file.id,
                    &mut out,
                    &mut |n| {
                        self.received(n - seen);
                        seen = n;
                    },
                    &|| self.cancelled(),
                    limit,
                    html,
                );
                match got {
                    Ok(done) if done.error.is_empty() => Ok(done.bytes),
                    Ok(done) => Err(done.error),
                    Err(e) => {
                        *disk.borrow_mut() = Some(e); // остановка тоже тут: `retrying` увидит её и ответит None
                        Err(String::new())
                    }
                }
            })?;
            let bytes = match got {
                Ok(bytes) => bytes,
                Err(error) => {
                    return Some(match disk.borrow_mut().take() {
                        Some(e) => written(&e),
                        None => self.file_failed(ticket, file, &error, &headline(&error)),
                    });
                }
            };
            let large = bytes >= lfs_from;
            if large && !self.lfs_note.is_empty() {
                return Some(self.file_failed(
                    ticket,
                    file,
                    &format!("крупный файл (от {}) не сохранён: {}", files::size(lfs_from), self.lfs_note),
                    &format!("крупный файл (от {}): нет правила Git LFS в .gitattributes", files::size(lfs_from)),
                ));
            }
            let place = if large { large_dir.join(name) } else { target.clone() };
            let from = tmp.borrow().clone().unwrap_or_default();
            if let Err(e) = (if large { fs::create_dir_all(large_dir) } else { Ok(()) })
                .and_then(|()| disk::move_into_place(&from, &place, self.options.move_file, &|| self.cancelled()))
            {
                // остановили, пока ждали занятый файл, — как остановка посреди файла: не считается, файл заявки не пишется
                return (e.kind() != io::ErrorKind::Interrupted).then(|| written(&e));
            }
            *tmp.borrow_mut() = None;
            self.files_saved.fetch_add(1, SeqCst);
            self.files_bytes.fetch_add(bytes, SeqCst);
            if large {
                self.files_large.fetch_add(1, SeqCst);
            }
            // на месте ли (антивирус удаляет через миг) — проверит `check_written`
            locked(&self.written).push((ticket, place.clone(), self.now()));
            Some(Attachment { file: file.clone(), state: AttachmentState::Saved { path: files::in_base(self.root, &place), size: bytes } })
        };
        let result = run();
        if let Some(left) = tmp.take() {
            // временный: уберёт `sweep_temps`
            let _ = fs::remove_file(left);
        }
        result.unwrap_or(stopped)
    }

    fn add_files(&self, seen: FilesSeen) {
        let mut all = locked(&self.files);
        all.present += seen.present;
        all.skipped += seen.skipped;
        all.failed += seen.failed;
        if all.first_error.is_empty() {
            all.first_error = seen.first_error;
        }
    }

    /// Проверить записанные файлы, которым уже `vanish_wait` (all — все): на месте ли они. Зовётся между страницами и в конце
    /// (`CheckWritten`); проверенные из списка уходят — на сотнях тысяч заявок он не растёт.
    fn check_written(&self, all: bool) {
        let ripe = self.now() as i64 - self.options.vanish_wait.as_millis() as i64;
        let mut written = locked(&self.written);
        let n = written.iter().take_while(|w| all || w.2 as i64 <= ripe).count();
        let gone: Vec<i32> = written.drain(..n).filter(|w| !w.1.exists()).map(|w| w.0).collect();
        locked(&self.vanished).extend(gone);
    }

    /// Дождаться, пока последнему записанному файлу исполнится `vanish_wait`; остановили — не ждать (`SettleAsync`).
    fn settle(&self) {
        let last = locked(&self.written).iter().map(|w| w.2).max();
        let Some(last) = last else { return };
        let until = last + self.options.vanish_wait.as_millis() as u64;
        if until <= self.now() {
            return;
        }
        (self.progress)(CHECKING.to_string());
        disk::pause_unless(Duration::from_millis(until.saturating_sub(self.now())), &|| self.stop.load(SeqCst));
        self.report(true); // ход — снова «выгружено N»
    }

    /// Строка итога о вложениях этой выгрузки; ничего с ними не было — пусто (`FilesNote`).
    fn files_note(&self) -> String {
        let seen = locked(&self.files);
        files_note(
            self.files_saved.load(SeqCst),
            self.files_bytes.load(SeqCst),
            seen.present,
            self.files_large.load(SeqCst),
            seen.skipped,
            seen.failed,
            &seen.first_error,
        )
    }

    /// Конец любой выгрузки: оглавления тронутых месяцев (даже если остановили или прервали — файлы уже лежат) и строки итога
    /// о том, как она кончилась (`Conclude`).
    fn conclude(&self, dir: &Path, stopped: bool, mut complete: bool, git_note: &str, mut notes: Vec<String>) -> ExportResult {
        // записанное, которого уже нет: файл удалили после записи — обычно антивирус (карантин) по содержимому переписки
        self.check_written(true);
        let mut vanished: Vec<i32> = locked(&self.vanished).clone();
        vanished.sort_unstable();
        vanished.dedup();
        if !vanished.is_empty() {
            let ids: Vec<String> = vanished.iter().take(10).map(|id| format!("#{id}")).collect();
            let more = if vanished.len() > 10 { format!(" и ещё {}", vanished.len() - 10) } else { String::new() };
            notes.push(format!(
                "Записано, но уже нет на диске: {} ({}{more}). Похоже, их удаляет антивирус — посмотрите его журнал или карантин («Безопасность Windows» → «Журнал защиты»), добавьте папку выгрузки в исключения и выгрузите снова.",
                vanished.len(),
                ids.join(", ")
            ));
            complete = false;
        }
        let done = self.done.load(SeqCst);
        let target = self.target.load(SeqCst);
        let how_many = if target > 0 { format!("{done} из {target}") } else { done.to_string() };
        if stopped {
            notes.insert(0, format!("Остановлено — что успели, сохранено (обработано {how_many}). Запустите выгрузку снова: готовое пропустится, она продолжится с этого места."));
        }
        let fatal = locked(&self.fatal).clone();
        if !fatal.is_empty() {
            notes.insert(0, format!("{fatal} Что успели, сохранено (обработано {how_many}); исправьте причину и запустите выгрузку снова — она продолжится с этого места."));
        }
        if !git_note.is_empty() {
            notes.push(format!(
                "Папка — в git-репозитории, а {git_note}: допишите строку *.tmp в этот .gitignore сами, иначе коммит может поймать недописанный файл."
            ));
        }
        if !self.lfs_note.is_empty() {
            notes.push(format!(
                "Вложения: {} — крупные файлы (от {}) не сохраняются, пока в .gitattributes нет строки «{}»: допишите её сами.",
                self.lfs_note,
                files::size(self.options.lfs_from),
                files::LFS_RULE
            ));
        }
        notes.push(self.files_note());
        // объём — обходом всей папки: только когда что-то скачано и есть кому его показать (у C# — `job.Progress is not null`)
        if self.options.listens && self.files_saved.load(SeqCst) > 0 {
            notes.push(files::volume_note(dir));
        }
        let current: BTreeSet<i32> = locked(&self.current).difference(&vanished.iter().copied().collect()).copied().collect();
        let mut errors = locked(&self.errors).clone();
        if self.track {
            for id in &vanished {
                errors.insert(*id, "записанный файл (заявки или вложения) пропал с диска — похоже, его удалил антивирус".into());
            }
        }
        let index_error = files::write_indexes(dir, &locked(&self.touched), &|| self.cancelled(), self.progress);
        let elapsed = self.clock.elapsed();
        ExportResult {
            found: done,
            created: self.created.load(SeqCst),
            updated: self.updated.load(SeqCst),
            unchanged: self.unchanged.load(SeqCst),
            failed: self.failed.load(SeqCst),
            first_error: locked(&self.first_error).clone(),
            error: {
                let mut all = notes;
                all.push(index_error);
                if !stopped && elapsed >= Duration::from_secs(60) {
                    all.push(format!("Заняло {}.", human_span(elapsed)));
                }
                all
            }
            .into_iter()
            .filter(|n| !n.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
            complete,
            written: locked(&self.wrote).iter().filter(|(id, _)| current.contains(id)).map(|(id, new)| (*id, *new)).collect(),
            current,
            errors,
            not_written: locked(&self.not_written).clone(),
            path_blocked: locked(&self.path_blocked).clone(),
            waited: Duration::ZERO,
            busy: false,
        }
    }
}

impl<'a> Job<'a> {
    /// Начало любой выгрузки в папку: остановили до начала — не идём; оборванные записи убраны; папка tickets есть; `*.tmp` — в
    /// .gitignore до первого файла, не вышло — строка для итога. Ошибка — готовый итог «не начата» (`InTurnAsync`, `Job.Begin`).
    #[allow(clippy::too_many_arguments, clippy::result_large_err, reason = "ошибка — готовый итог: один раз за выгрузку")]
    fn begin(
        client: &'a Client,
        dir: &'a Path,
        ticket_url: &'a (dyn Fn(i32) -> String + Sync),
        context: &'a Context,
        progress: &'a (dyn Fn(String) + Sync),
        stop: &'a AtomicBool,
        options: &'a Options,
        target: usize,
        track: bool,
    ) -> Result<(Job<'a>, String), ExportResult> {
        if stop.load(SeqCst) {
            return Err(not_started(STOPPED_BEFORE_START.into()));
        }
        let tickets = dir.join(files::TICKETS_FOLDER);
        // оборванные записи: в корне — только оглавления (корень — хранилище пользователя), в tickets — и заявки
        files::sweep_index_temps(dir);
        files::sweep_temps(&tickets);
        if stop.load(SeqCst) {
            return Err(not_started(STOPPED_BEFORE_START.into())); // остановили, пока убирали, — дальше не идём
        }
        if let Err(e) = fs::create_dir_all(&tickets) {
            return Err(not_started(format!("Не удалось записать в папку {}:\n{e}", dir.display())));
        }
        // *.tmp — в .gitignore до первого файла; не вышло — в итоге выгрузки
        let git_note = files::ignore_temps_in_git(dir);
        // правило LFS — раньше любого вложения: крупный файл без него ушёл бы в git как есть
        let lfs_note = if context.attachments == AttachmentScope::None { String::new() } else { files::keep_large_in_lfs(dir) };
        let job = Job {
            client,
            root: dir,
            tickets,
            ticket_url,
            context,
            progress,
            stop,
            options,
            gate: Gate::new(MAX_PARALLEL),
            abort: AtomicBool::new(false),
            target: AtomicUsize::new(target),
            clock: Instant::now(),
            touched: Mutex::new(Vec::new()),
            written: Mutex::new(Vec::new()),
            vanished: Mutex::new(Vec::new()),
            track,
            current: Mutex::new(BTreeSet::new()),
            wrote: Mutex::new(BTreeMap::new()),
            errors: Mutex::new(BTreeMap::new()),
            not_written: Mutex::new(BTreeSet::new()),
            path_blocked: Mutex::new(BTreeSet::new()),
            file_errors: Mutex::new(HashMap::new()),
            swept: Mutex::new(HashSet::new()),
            created: AtomicUsize::new(0),
            updated: AtomicUsize::new(0),
            unchanged: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            transient: AtomicUsize::new(0),
            server_errors: AtomicUsize::new(0),
            refused: AtomicUsize::new(0),
            write_fails: AtomicUsize::new(0),
            tripped: AtomicBool::new(false),
            first_error: Mutex::new(String::new()),
            fatal: Mutex::new(String::new()),
            files: Mutex::new(FilesSeen::default()),
            files_saved: AtomicUsize::new(0),
            files_large: AtomicUsize::new(0),
            files_bytes: AtomicU64::new(0),
            bytes_seen: AtomicU64::new(0),
            lfs_note,
            last_report: AtomicU64::new(0),
            rate: Mutex::new(RateMeter::default()),
        };
        Ok((job, git_note))
    }

    /// Страница (или весь выбранный список): по четыре заявки разом, каждая — на месте из четырёх. false — остановили или
    /// прервал выключатель, часть заявок осталась необработанной (`ExportBatchAsync`).
    fn export_batch(&self, rows: &[Found], existing: &HashMap<i32, Known>) -> bool {
        // оборванные записи в папках месяцев — раз за выгрузку
        for shard in rows.iter().map(|f| files::shard_of(f.created.as_ref())) {
            if locked(&self.swept).insert(crate::rules::fold(&shard)) {
                files::sweep_temps(&self.tickets.join(shard));
            }
        }
        let (next, cancelled) = (AtomicUsize::new(0), AtomicBool::new(false));
        std::thread::scope(|scope| {
            for _ in 0..MAX_PARALLEL.min(rows.len()) {
                scope.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, SeqCst);
                        if i >= rows.len() {
                            return;
                        }
                        // не обработанная остановкой заявка не считается — как отменённая у C#
                        let place = if self.cancelled() { None } else { self.gate.enter(|| self.cancelled()) };
                        let handled = place.is_some() && self.export_core(&rows[i], existing);
                        drop(place);
                        if !handled {
                            cancelled.store(true, SeqCst);
                            return;
                        }
                        self.done.fetch_add(1, SeqCst);
                        self.report(false);
                    }
                });
            }
        });
        !cancelled.load(SeqCst)
    }

    /// Страница выгрузки по отбору: что из неё уже лежит, смотрим по номерам страницы — во всех папках месяцев (дубль заявки в
    /// чужом месяце находится и убирается). ponytail: папки читаются заново на каждой странице — на сотне тысяч файлов это
    /// десятки миллисекунд против минуты на сами карточки; одним проходом по всем именам мешает другое: карту имён пришлось бы держать верной, пока файлы пишутся.
    fn export_listed(&self, rows: &[Found]) -> bool {
        let wanted: HashSet<i32> = rows.iter().map(|f| f.id).collect();
        self.export_batch(rows, &files::scan_names(&self.tickets, &wanted, &folders(&self.tickets)))
    }

    /// Найденное вторым проходом — выгрузить и прибавить к ходу (его цель — сколько всего, если известно) (`ExportFoundAsync`).
    fn export_recovered(&self, rows: &[Found]) -> bool {
        if self.target.load(SeqCst) > 0 {
            self.target.fetch_max(self.done.load(SeqCst) + rows.len(), SeqCst);
        }
        if !self.export_listed(rows) {
            return false;
        }
        self.check_written(false);
        self.report(true);
        true
    }
}

/// Папки месяцев в tickets — по именам.
pub(super) fn folders(tickets: &Path) -> Vec<String> {
    fs::read_dir(tickets)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Выгрузка `run` в свою очередь писать, с уборкой оборванных записей (`Job.Begin`): ждёт — так и говорит, а не молчит на
/// «Начинаю…»; остановили до начала, пока ждала, в миг, когда очередь дали, или пока убирала, — дальше не идёт и ничего не пишет.
/// Очередь отдаётся, чем бы всё ни кончилось (`InTurnAsync`; `queue: false` — занято, сразу `busy`; `started` — у `Options`).
#[allow(clippy::too_many_arguments, reason = "как у C#: всё, от чего зависит заход, названо по одному")]
fn in_turn(
    client: &Client,
    dir: &Path,
    ticket_url: &(dyn Fn(i32) -> String + Sync),
    context: &Context,
    progress: &(dyn Fn(String) + Sync),
    stop: &AtomicBool,
    options: &Options,
    target: usize,
    track: bool,
    run: impl FnOnce(&Job, &str) -> ExportResult,
) -> ExportResult {
    if stop.load(SeqCst) {
        return not_started(STOPPED_BEFORE_START.into()); // и в очередь не встаём
    }
    let clock = Instant::now();
    let (held, waited) = match options.turn.try_take() {
        Some(held) => (held, false),
        None if !options.queue => return ExportResult { busy: true, error: BUSY.into(), ..ExportResult::default() },
        None => {
            progress(WAITING.to_string());
            match options.turn.wait(stop) {
                Some(held) => (held, true),
                None => return not_started(STOPPED_WAITING.into()),
            }
        }
    };
    let waited_for = if waited { clock.elapsed() } else { Duration::ZERO };
    if stop.load(SeqCst) {
        // в миг, когда дали очередь
        return not_started(if waited { STOPPED_WAITING } else { STOPPED_BEFORE_START }.into());
    }
    if waited {
        progress(STARTING.to_string()); // дождалась — «Жду…» больше не правда
    }
    let result = match Job::begin(client, dir, ticket_url, context, progress, stop, options, target, track) {
        Ok((job, git_note)) => run(&job, &git_note),
        Err(not_begun) => not_begun,
    };
    drop(held);
    ExportResult { waited: waited_for, ..result }
}

/// Файлы по готовому списку заявок (выбранные в окне и заходы автовыгрузки): по четыре разом; не менявшиеся с прошлой выгрузки
/// пропускаются без запросов. Остановили, прервалась или оборвалась сеть — что записано, остаётся, повторный запуск продолжит
/// (готовое пропускается). `stop` — «Остановить»; одна пишущая выгрузка за раз на процесс (`Options::turn`): вторая ждёт первую.
/// Только эта выгрузка говорит по заявкам: чьи файлы верны, чья ошибка своя, что не записалось (`trackCurrent`).
#[allow(clippy::too_many_arguments, reason = "как у C#: всё, от чего зависит заход, названо по одному")]
pub fn export_rows(
    client: &Client,
    rows: &[Found],
    dir: &Path,
    ticket_url: &(dyn Fn(i32) -> String + Sync),
    context: &Context,
    progress: &(dyn Fn(String) + Sync),
    stop: &AtomicBool,
    options: &Options,
) -> ExportResult {
    in_turn(client, dir, ticket_url, context, progress, stop, options, rows.len(), true, |job, git_note| {
        let shards: Vec<String> = rows.iter().map(|f| files::shard_of(f.created.as_ref())).collect();
        let wanted: HashSet<i32> = rows.iter().map(|f| f.id).collect();
        let finished = job.export_batch(rows, &files::scan_names(&job.tickets, &wanted, &shards));
        if finished {
            job.settle(); // антивирус удаляет не сразу
        }
        let complete = finished && locked(&job.fatal).is_empty();
        job.conclude(dir, stop.load(SeqCst) && !finished, complete, git_note, Vec::new())
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::ClosedNames;

    /// Выгрузка без сети и диска: проверяются правила самого `Job` (выключатель, итог, оглавления тронутых месяцев).
    fn job(target: usize) -> Job<'static> {
        let ticket_url: &'static (dyn Fn(i32) -> String + Sync) = Box::leak(Box::new(|id: i32| format!("https://hd/Task/View/{id}")));
        let progress: &'static (dyn Fn(String) + Sync) = Box::leak(Box::new(|_: String| {}));
        Job {
            client: Box::leak(Box::new(Client::new("http://127.0.0.1:9/", "u", "p", Duration::from_secs(1)))),
            root: Path::new("/нет-такой-папки"),
            tickets: PathBuf::from("/нет-такой-папки/tickets"),
            ticket_url,
            context: Box::leak(Box::new(Context {
                me: None,
                closed: ClosedNames::default(),
                attachments: crate::export::AttachmentScope::None,
            })),
            progress,
            stop: Box::leak(Box::new(AtomicBool::new(false))),
            options: Box::leak(Box::new(Options::default())),
            gate: Gate::new(MAX_PARALLEL),
            abort: AtomicBool::new(false),
            target: AtomicUsize::new(target),
            clock: Instant::now(),
            touched: Mutex::new(Vec::new()),
            written: Mutex::new(Vec::new()),
            vanished: Mutex::new(Vec::new()),
            track: false,
            current: Mutex::new(BTreeSet::new()),
            wrote: Mutex::new(BTreeMap::new()),
            errors: Mutex::new(BTreeMap::new()),
            not_written: Mutex::new(BTreeSet::new()),
            path_blocked: Mutex::new(BTreeSet::new()),
            file_errors: Mutex::new(HashMap::new()),
            swept: Mutex::new(HashSet::new()),
            created: AtomicUsize::new(0),
            updated: AtomicUsize::new(0),
            unchanged: AtomicUsize::new(0),
            failed: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            transient: AtomicUsize::new(0),
            server_errors: AtomicUsize::new(0),
            refused: AtomicUsize::new(0),
            write_fails: AtomicUsize::new(0),
            tripped: AtomicBool::new(false),
            first_error: Mutex::new(String::new()),
            fatal: Mutex::new(String::new()),
            files: Mutex::new(FilesSeen::default()),
            files_saved: AtomicUsize::new(0),
            files_large: AtomicUsize::new(0),
            files_bytes: AtomicU64::new(0),
            bytes_seen: AtomicU64::new(0),
            lfs_note: String::new(),
            last_report: AtomicU64::new(0),
            rate: Mutex::new(RateMeter::default()),
        }
    }

    const REFUSED: &str = "заявка не найдена (HTTP 404)";

    fn refuse(job: &Job, times: usize) {
        for id in 1..=times as i32 {
            job.fail(id, REFUSED);
        }
    }

    #[test]
    fn a_month_is_touched_once_and_an_empty_name_is_not_a_month() {
        let j = job(3);
        for shard in ["2026-09", "2026-10", "2026-09", "", "2026-09", "2026-10"] {
            j.touch(shard);
        }
        assert_eq!(*locked(&j.touched), vec!["2026-09".to_string(), "2026-10".to_string()]);
    }

    #[test]
    fn twenty_five_refusals_with_nothing_landed_trip_the_breaker() {
        let j = job(100);
        refuse(&j, 24);
        assert!(!j.tripped.load(SeqCst), "двадцать четыре отказа — ещё не выключатель");
        refuse(&j, 1);
        assert!(j.tripped.load(SeqCst), "двадцать пятый — выключатель");
        assert!(locked(&j.fatal).starts_with("Выгрузка прервана: ни одна из 25 заявок не прочиталась"), "{}", locked(&j.fatal));
    }

    #[test]
    fn a_single_landed_ticket_of_any_kind_keeps_the_breaker_off_however_many_refusals_follow() {
        // «ни одной удачной»: хоть одна новая, хоть одна обновлённая, хоть одна без изменений — и вместе тоже
        for (created, updated, unchanged) in [(1, 0, 0), (0, 1, 0), (0, 0, 1), (1, 1, 0), (1, 0, 1), (0, 1, 1), (1, 1, 1)] {
            let j = job(200);
            j.created.store(created, SeqCst);
            j.updated.store(updated, SeqCst);
            j.unchanged.store(unchanged, SeqCst);
            refuse(&j, 100);
            assert!(
                !j.tripped.load(SeqCst),
                "легло: новых {created}, обновлено {updated}, без изменений {unchanged} — выключатель не нужен"
            );
        }
    }

    #[test]
    fn attachment_counters_add_up_over_tickets_and_the_note_names_each_kind() {
        let j = job(2);
        j.add_files(FilesSeen { present: 2, skipped: 1, failed: 1, first_error: "A".into() });
        j.add_files(FilesSeen { present: 1, skipped: 2, failed: 2, first_error: "B".into() });
        assert_eq!(
            j.files_note(),
            "Вложения: уже были 3, не скачано (настройка «Вложения в базу знаний»): 3; не скачались 3 — повторная выгрузка попробует их снова: A."
        );
        let only_failed = job(1);
        only_failed.add_files(FilesSeen { failed: 2, first_error: "A".into(), ..FilesSeen::default() });
        assert_eq!(only_failed.files_note(), "Вложения: не скачались 2 — повторная выгрузка попробует их снова: A.");
        let only_present = job(1);
        only_present.add_files(FilesSeen { present: 4, ..FilesSeen::default() });
        assert_eq!(only_present.files_note(), "Вложения: уже были 4.");
        assert_eq!(job(1).files_note(), "", "с вложениями ничего не было — строки нет");
    }

    fn vanished(j: &Job, n: i32) {
        let mut written = locked(&j.written);
        for id in 1..=n {
            written.push((id, PathBuf::from(format!("/нет-такой-папки/{id}.md")), 0));
        }
    }

    #[test]
    fn ten_vanished_files_are_named_and_the_eleventh_is_counted() {
        let ten = job(10);
        vanished(&ten, 10);
        let r = ten.conclude(Path::new("/нет-такой-папки"), false, true, "", Vec::new());
        assert!(r.error.starts_with("Записано, но уже нет на диске: 10 (#1, #2, #3, #4, #5, #6, #7, #8, #9, #10). "), "{}", r.error);
        let eleven = job(11);
        vanished(&eleven, 11);
        let r = eleven.conclude(Path::new("/нет-такой-папки"), false, true, "", Vec::new());
        assert!(
            r.error.starts_with("Записано, но уже нет на диске: 11 (#1, #2, #3, #4, #5, #6, #7, #8, #9, #10 и ещё 1). "),
            "{}",
            r.error
        );
        assert!(!r.complete);
    }

    #[test]
    fn the_time_is_told_for_a_run_of_a_minute_or_more_but_not_for_a_stopped_one() {
        let long_ago = |secs| Instant::now().checked_sub(Duration::from_secs(secs)).expect("часы идут дольше");
        let dir = Path::new("/нет-такой-папки");
        let mut j = job(1);
        j.clock = long_ago(61);
        assert_eq!(j.conclude(dir, false, true, "", Vec::new()).error, "Заняло 1 мин.");
        let mut j = job(1);
        j.clock = long_ago(3 * 3600 + 5 * 60 + 10);
        assert_eq!(j.conclude(dir, false, true, "", Vec::new()).error, "Заняло 3 ч 05 мин.");
        let mut j = job(1);
        j.clock = long_ago(61);
        assert!(!j.conclude(dir, true, false, "", Vec::new()).error.contains("Заняло"), "остановленной — не говорим");
        let mut j = job(1);
        j.clock = long_ago(30);
        assert_eq!(j.conclude(dir, false, true, "", Vec::new()).error, "", "полминуты — не срок");
    }

    #[test]
    fn a_stop_names_how_many_were_handled_with_the_total_when_it_is_known() {
        let dir = Path::new("/нет-такой-папки");
        let j = job(8);
        j.done.store(5, SeqCst);
        assert!(
            j.conclude(dir, true, false, "", Vec::new()).error.starts_with("Остановлено — что успели, сохранено (обработано 5 из 8). ")
        );
        let j = job(0);
        j.done.store(5, SeqCst);
        assert!(j.conclude(dir, true, false, "", Vec::new()).error.starts_with("Остановлено — что успели, сохранено (обработано 5). "));
    }

    #[test]
    fn the_gate_lets_waiters_in_by_arrival() {
        // ворота на одно место заняты; в очередь первым встал B, потом C — место освободилось: входит B (по приходу: страница
        // списка не ждёт дольше карточек, вставших после неё)
        let gate = Gate::new(1);
        let taken = gate.enter(|| false);
        assert!(taken.is_some());
        let order = Mutex::new(Vec::new());
        let queued = |n: usize| {
            let until = Instant::now() + Duration::from_secs(5);
            while locked(&gate.state).queue.len() < n && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let tickets = std::thread::scope(|s| {
            for (name, ahead) in [("B", 1), ("C", 2)] {
                let (gate, order) = (&gate, &order);
                s.spawn(move || {
                    let place = gate.enter(|| false);
                    locked(order).push(name);
                    drop(place);
                });
                queued(ahead);
            }
            let tickets = Vec::from(locked(&gate.state).queue.clone());
            drop(taken); // до проверок: упавшая проверка не должна оставить B и C ждать вечно
            tickets
        });
        assert_eq!(tickets, vec![1, 2], "оба в очереди, у каждого свой номер, по приходу");
        assert_eq!(*locked(&order), vec!["B", "C"]);
    }

    #[test]
    fn a_crash_gives_the_place_back() {
        let gate = Gate::new(1);
        let crashed = std::thread::scope(|s| {
            let ticket = s.spawn(|| {
                let _place = gate.enter(|| false);
                panic!("сбой устроен проверкой");
            });
            ticket.join().is_err()
        });
        assert!(crashed, "проверка сама: поток упал");
        assert!(gate.enter(|| true).is_some(), "место свободно: страница списка не ждёт упавшую заявку");
    }
}
