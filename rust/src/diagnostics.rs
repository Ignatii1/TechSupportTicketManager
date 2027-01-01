//! Диагностика (1.23.0): как программа работает на этом компьютере — чтобы видеть это без снимков экрана. Считают те места, через которые
//! проходит всё: обёртка фоновых работ (`app/work.rs`), журнал ошибок, клиент Интрасервиса, заход базы. Здесь — что посчитано и как оно
//! хранится (`diagnostics.json` рядом с программой), отчёт словами — `report`.
//!
//! Ни текстов заявок, ни имён, ни паролей: слова ошибок — одной строкой через `public`.

pub mod report;
mod words;

pub use words::{UNKNOWN, public};

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const FILE: &str = "diagnostics.json";

/// Сколько дней и разных ошибок помнится.
const DAYS: usize = 60;
const PROBLEMS: usize = 50;

/// Чем в программе пользуются: нажатие или клавиша человека. Фоновые работы сюда не входят — их считает обёртка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Capture,
    Palette,
    Finder,
    Centre,
    Settings,
    ByTurn,
    HandTurn,
    PutOff,
    Moved,
    Note,
    Reply,
    Reminder,
    Phrase,
    NextSilent,
    QueryCopied,
    QueryAnswer,
    Page,
    Similar,
    News,
}

impl Use {
    pub const ALL: [Use; 19] = [
        Use::Capture,
        Use::Palette,
        Use::Finder,
        Use::Centre,
        Use::Settings,
        Use::ByTurn,
        Use::HandTurn,
        Use::PutOff,
        Use::Moved,
        Use::Note,
        Use::Reply,
        Use::Reminder,
        Use::Phrase,
        Use::NextSilent,
        Use::QueryCopied,
        Use::QueryAnswer,
        Use::Page,
        Use::Similar,
        Use::News,
    ];

    /// Под этим именем оно хранится и стоит в отчёте.
    pub fn name(self) -> &'static str {
        match self {
            Use::Capture => "быстрое добавление",
            Use::Palette => "Ctrl+K",
            Use::Finder => "окно поиска",
            Use::Centre => "окно «База знаний»",
            Use::Settings => "настройки",
            Use::ByTurn => "вид «По ходу» включён",
            Use::HandTurn => "ход назван рукой",
            Use::PutOff => "отложено до дня",
            Use::Moved => "карточка перенесена",
            Use::Note => "заметка",
            Use::Reply => "форма «Ответить…»",
            Use::Reminder => "«Напомнить»",
            Use::Phrase => "готовая фраза",
            Use::NextSilent => "«Следующая» молчащая",
            Use::QueryCopied => "запрос 1С скопирован",
            Use::QueryAnswer => "ответ 1С вставлен",
            Use::Page => "разбор или статья раскрыты",
            Use::Similar => "похожая раскрыта",
            Use::News => "щелчок по уведомлению",
        }
    }
}

/// Одна работа за день.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Work {
    pub runs: u32,
    pub failed: u32,
    pub crashed: u32,
    /// Сколько длились все и самая долгая, мс.
    pub total_ms: u64,
    pub longest_ms: u64,
}

/// Чем работа кончалась в последний раз.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Last {
    pub ok: Option<NaiveDateTime>,
    pub failed: Option<NaiveDateTime>,
    /// Почему не вышло в последний раз.
    pub why: String,
    /// Сколько раз подряд не выходит; вышло — ноль.
    pub in_a_row: u32,
    /// С какого времени не выходит.
    pub since: Option<NaiveDateTime>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub version: String,
    pub starts: u32,
    /// Прежний запуск кончился без выхода: сбой без следа, снятая задача, выключенное питание.
    pub torn: u32,
    pub errors: u32,
    pub works: BTreeMap<String, Work>,
    pub used: BTreeMap<String, u32>,
    /// Окно не отвечало дольше `STALL`.
    pub stalls: u32,
    pub longest_stall_ms: u64,
    /// Самый долгий запуск до окна на экране, мс, и больше всего памяти, байт.
    pub slowest_start_ms: u64,
    pub most_memory: u64,
}

/// Ошибка из журнала; отличается только числами — та же самая.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub words: String,
    pub count: u32,
    pub first: NaiveDateTime,
    pub last: NaiveDateTime,
    /// В какой версии встретилась в последний раз.
    pub version: String,
}

/// Всё, что посчитано.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tally {
    pub days: BTreeMap<NaiveDate, Day>,
    pub last: BTreeMap<String, Last>,
    pub problems: Vec<Problem>,
    /// Версия → когда её запустили впервые.
    pub versions: BTreeMap<String, NaiveDateTime>,
    /// Идущий запуск; после выхода — None. Осталось с прошлого раза — тот запуск оборвался.
    pub running: Option<NaiveDateTime>,
    /// Когда отчёт писали в базу и что в нём было «не так».
    pub reported: Option<NaiveDateTime>,
    pub reported_as: String,
}

/// Окно не отвечало столько — это заметно. Дольше `ASLEEP` — компьютер спал.
pub const STALL: Duration = Duration::from_secs(2);
pub const ASLEEP: Duration = Duration::from_secs(120);

/// Одинаковы ли две ошибки: номера заявок, сроки и порты в них разные, а беда одна.
fn same_problem(a: &str, b: &str) -> bool {
    let bare = |text: &str| -> Vec<char> {
        let mut out: Vec<char> = Vec::new();
        for c in text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }) {
            if c != '0' || out.last() != Some(&'0') {
                out.push(c);
            }
        }
        out
    };
    bare(a) == bare(b)
}

fn millis(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

impl Tally {
    /// Сегодняшний день; лишние старые забываются.
    fn day(&mut self, now: NaiveDateTime) -> &mut Day {
        let today = now.date();
        // программа живёт в трее днями: версия — та же, пока её не запустят заново
        let version = self.days.range(..today).next_back().map_or(String::new(), |(_, day)| day.version.clone());
        self.days.entry(today).or_insert_with(|| Day { version, ..Day::default() });
        while self.days.len() > DAYS {
            let oldest = self.days.keys().copied().find(|day| *day != today);
            oldest.and_then(|day| self.days.remove(&day));
        }
        self.days.entry(today).or_default()
    }

    /// Программа запущена.
    pub fn started(&mut self, version: &str, now: NaiveDateTime) {
        let torn = self.running.replace(now).is_some();
        self.versions.entry(version.to_string()).or_insert(now);
        let day = self.day(now);
        day.version = version.to_string();
        day.starts += 1;
        day.torn += u32::from(torn);
    }

    /// Вышли сами.
    pub fn left(&mut self) {
        self.running = None;
    }

    /// Работа кончилась; `outcome` — почему не вышло.
    pub fn done(&mut self, name: &str, took: Duration, outcome: Result<(), &str>, crashed: bool, now: NaiveDateTime) {
        let work = self.day(now).works.entry(name.to_string()).or_default();
        work.runs += 1;
        work.failed += u32::from(outcome.is_err());
        work.crashed += u32::from(crashed);
        work.total_ms = work.total_ms.saturating_add(millis(took));
        work.longest_ms = work.longest_ms.max(millis(took));
        let last = self.last.entry(name.to_string()).or_default();
        match outcome {
            Ok(()) => (last.ok, last.in_a_row, last.since) = (Some(now), 0, None),
            Err(why) => {
                (last.failed, last.why) = (Some(now), public(why));
                last.in_a_row += 1;
                last.since.get_or_insert(now);
            }
        }
    }

    pub fn used(&mut self, what: Use, now: NaiveDateTime) {
        *self.day(now).used.entry(what.name().to_string()).or_default() += 1;
    }

    /// Запись в журнал ошибок.
    pub fn problem(&mut self, text: &str, version: &str, now: NaiveDateTime) {
        self.day(now).errors += 1;
        let words = public(text);
        if let Some(at) = self.problems.iter().position(|p| same_problem(&p.words, &words)) {
            let known = self.problems.remove(at);
            self.problems.insert(0, Problem { words, count: known.count + 1, last: now, version: version.to_string(), ..known });
        } else {
            self.problems.insert(0, Problem { words, count: 1, first: now, last: now, version: version.to_string() });
            self.problems.truncate(PROBLEMS);
        }
    }

    /// Между двумя взглядами окна, которым положено идти через `every`, прошло `passed`.
    pub fn looked(&mut self, passed: Duration, every: Duration, now: NaiveDateTime) {
        let stall = passed.saturating_sub(every);
        if (STALL..ASLEEP).contains(&stall) {
            let day = self.day(now);
            day.stalls += 1;
            day.longest_stall_ms = day.longest_stall_ms.max(millis(stall));
        }
    }

    pub fn shown(&mut self, after: Duration, now: NaiveDateTime) {
        let day = self.day(now);
        day.slowest_start_ms = day.slowest_start_ms.max(millis(after));
    }

    pub fn memory(&mut self, bytes: u64, now: NaiveDateTime) {
        let day = self.day(now);
        day.most_memory = day.most_memory.max(bytes);
    }

    /// Посчитанное раньше; файла нет — пусто. Второе — файл есть, да не наш, испорчен или не читается.
    pub fn read(dir: &Path) -> (Tally, bool) {
        match read_patiently(&dir.join(FILE)) {
            Err(e) => (Tally::default(), e.kind() != std::io::ErrorKind::NotFound),
            Ok(bytes) => serde_json::from_slice(&bytes).map_or((Tally::default(), true), |tally| (tally, false)),
        }
    }
}

/// Файл на миг занят другой программой (антивирус при запуске) — это не «файла нет»: 60 дней счёта пропали бы.
fn read_patiently(path: &Path) -> std::io::Result<Vec<u8>> {
    let busy = |e: &std::io::Error| e.kind() != std::io::ErrorKind::NotFound;
    for pause in [50, 100, 200] {
        match std::fs::read(path) {
            Err(e) if busy(&e) => std::thread::sleep(Duration::from_millis(pause)),
            read => return read,
        }
    }
    std::fs::read(path)
}

// ---------------------------------------------------------------------------------------------------------------------
// Один счёт на программу
// ---------------------------------------------------------------------------------------------------------------------

/// Счёт идущей программы. Пока папка не названа (доска только для чтения, проверки правил), никуда не пишется.
#[derive(Default)]
struct Keeper {
    tally: Tally,
    dir: Option<PathBuf>,
    /// С прошлой записи что-то изменилось.
    dirty: bool,
    /// Что программа знает о себе и компьютере сейчас — строками отчёта.
    facts: Vec<(String, String)>,
    /// Когда окно отвечало в последний раз; None — ждать нечего.
    alive: Option<Instant>,
}

static KEEPER: Mutex<Option<Keeper>> = Mutex::new(None);

fn keeper() -> MutexGuard<'static, Option<Keeper>> {
    KEEPER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Добавить к счёту.
fn count(change: impl FnOnce(&mut Tally, NaiveDateTime)) {
    let now = crate::clock::now().naive_local();
    let mut keeper = keeper();
    let keeper = keeper.get_or_insert_default();
    change(&mut keeper.tally, now);
    keeper.dirty = true;
}

/// То же, но часто и обычно без перемен: записывать нечего, если сегодняшний день остался прежним.
fn glance(change: impl FnOnce(&mut Tally, NaiveDateTime)) {
    let now = crate::clock::now().naive_local();
    let mut keeper = keeper();
    let keeper = keeper.get_or_insert_default();
    let before = keeper.tally.days.get(&now.date()).cloned();
    change(&mut keeper.tally, now);
    keeper.dirty |= before.as_ref() != keeper.tally.days.get(&now.date());
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Программа запущена, и доска её: считать дальше с того, что посчитано раньше. Испорченный файл откладывается.
pub fn start(dir: &Path) {
    let (mut tally, broken) = Tally::read(dir);
    // о чём журнал сказал до этого места — тоже этот запуск
    let early = keeper().take().filter(|keeper| keeper.dir.is_none()).map_or(Vec::new(), |keeper| keeper.tally.problems);
    early.iter().rev().for_each(|p| tally.problem(&p.words, VERSION, p.last));
    if broken {
        // не отложился — перезапишется: в нём только числа
        let _ = std::fs::rename(dir.join(FILE), dir.join(format!("{FILE}.corrupt")));
    }
    *keeper() = Some(Keeper { tally, dir: Some(dir.to_path_buf()), ..Keeper::default() });
    count(|tally, now| tally.started(VERSION, now));
    save();
}

/// Только для проверок: сбой посреди счёта.
pub fn fall_while_counting() {
    let _held = keeper();
    panic!("посреди счёта");
}

/// Только для проверок: счёт — как до запуска.
pub fn forget() {
    *keeper() = None;
}

/// Вышли сами — и записать.
pub fn stop() {
    count(|tally, _| tally.left());
    save();
}

/// Запись идёт без замка счёта: диск бывает медленным, а считает и поток окна.
static WRITING: Mutex<()> = Mutex::new(());

/// Записать, если что-то изменилось: раз в минуту, в конце захода и при выходе.
pub fn save() {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let file = unwritten(&mut keeper());
    let Some((path, text)) = file else { return };
    // не записалось — посчитанное в памяти, через минуту ещё раз; ждать здесь нельзя: зовёт и поток окна. В журнал об этом — тоже: он сам
    // считается здесь
    let written = crate::disk::write_atomic_with(
        &path,
        text.as_bytes(),
        |tmp, bytes| std::fs::write(tmp, bytes),
        |from, to| std::fs::rename(from, to),
        &[],
    );
    if written.is_err() {
        keeper().iter_mut().for_each(|keeper| keeper.dirty = true);
    }
}

/// Что и куда записать; None — нечего.
fn unwritten(keeper: &mut Option<Keeper>) -> Option<(PathBuf, String)> {
    let keeper = keeper.as_mut()?;
    let path = keeper.dir.as_ref()?.join(FILE);
    std::mem::take(&mut keeper.dirty).then(|| (path, serde_json::to_string(&keeper.tally).unwrap_or_default()))
}

/// Программа упала: посчитать и записать — если счёт свободен. Упасть она могла и посреди него, и ждать своего же замка значило бы повиснуть без
/// единого слова.
pub fn fell(text: &str) {
    let now = crate::clock::now().naive_local();
    let Ok(mut keeper) = KEEPER.try_lock() else { return };
    let Some(known) = keeper.as_mut() else { return };
    known.tally.problem(text, VERSION, now);
    known.dirty = true;
    if let Some((path, text)) = unwritten(&mut keeper) {
        // и так падаем: не записалось — говорит журнал
        let _ = std::fs::write(path, text);
    }
}

/// Посчитанное сейчас.
pub fn tally() -> Tally {
    keeper().get_or_insert_default().tally.clone()
}

/// Что сказать в отчёте о себе и компьютере.
pub fn know(facts: Vec<(String, String)>) {
    keeper().get_or_insert_default().facts = facts;
}

/// Отчёт о том, что посчитано к этому мигу, и по чему узнают, что он устарел (`report::print`).
pub fn report() -> (String, String) {
    let now = crate::clock::now().naive_local();
    let mut keeper = keeper();
    let keeper = keeper.get_or_insert_default();
    (report::text(&keeper.tally, &keeper.facts, now), report::print(&keeper.tally, now))
}

/// Пора ли переписать отчёт в базе. Счёт никуда не пишется (доска чужая, проверка) — не пора никогда.
pub fn report_due() -> bool {
    let now = crate::clock::now().naive_local();
    keeper().as_ref().is_some_and(|keeper| keeper.dir.is_some() && report::due(&keeper.tally, now))
}

/// Отчёт записан в базу: чем он был, сказал `report`.
pub fn reported(print: String) {
    count(|tally, now| (tally.reported_as, tally.reported) = (print, Some(now)));
}

pub fn done(name: &str, took: Duration, outcome: Result<(), &str>) {
    count(|tally, now| tally.done(name, took, outcome, false, now));
}

pub fn crashed(name: &str, took: Duration, why: &str) {
    count(|tally, now| tally.done(name, took, Err(why), true, now));
}

pub fn used(what: Use) {
    count(|tally, now| tally.used(what, now));
}

pub fn problem(text: &str) {
    count(|tally, now| tally.problem(text, VERSION, now));
}

/// Окно ответило; отвечает оно каждые `every` — позже значит, что было занято.
pub fn look(every: Duration) {
    let now = crate::clock::instant();
    let before = keeper().get_or_insert_default().alive.replace(now);
    if let Some(before) = before {
        glance(|tally, at| tally.looked(now.saturating_duration_since(before), every, at));
    }
}

pub fn shown(after: Duration) {
    count(|tally, now| tally.shown(after, now));
}

pub fn memory(bytes: u64) {
    glance(|tally, now| tally.memory(bytes, now));
}
