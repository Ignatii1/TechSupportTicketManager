//! Автовыгрузка закрытых заявок без окна: таймер, файл отметки, строка трея, лог (`MainViewModel.AutoExport.cs`, карточка 4.5-3).
//! Сам заход — `export::pass::run_pass`, правила — `export::closed`; окно только зовёт `AutoExport::pass` в потоке и показывает
//! строку итога в подсказке трея (`app.rs`).

use crate::diagnostics;
use crate::export::ask::{Place, file_in_base};
use crate::export::closed::{BUDGET, ExportFailures, ExportMark, ExportReach, ExportScope, due, mark_serves, took};
use crate::export::files::ignore_temps_in_git;
use crate::export::notes::{self, CardNotes};
use crate::export::pass::{ClosedExportPass, run_pass};
pub use crate::export::run::Written;
use crate::export::run::{ExportResult, Options, export_rows};
use crate::export::texts_queue;
use crate::git::{Git, GitOutcome, GitState};
use crate::intraservice::{Client, Date, Found, User};
use crate::journal;
use crate::knowledge::{self, InBase, OPEN_FILE, Silent, Word};
use crate::rules::ClosedNames;
use crate::settings::Settings;
pub use crate::settings::account_key; // одна функция на всех (`settings/mod.rs`); путь `autoexport::` остаётся для вызывающих
use chrono::DateTime;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Первый заход — через столько после запуска (`ApplyAutoSync`).
pub const FIRST_PASS: Duration = Duration::from_secs(15);

/// Прежний файл отметки (до А1-2) — рядом с exe; теперь отметка в `settings.json` (`AutoExportSince`…), как у C#, а этот
/// файл читает и удаляет только перенос при запуске.
pub const MARK_FILE: &str = "autoexport-rs.json";

/// Период заходов: `max(1, минуты)` минут (таймер автообновления).
pub fn next_pass_in(minutes: i32) -> Duration {
    Duration::from_secs(minutes.max(1) as u64 * 60)
}

/// Та же папка выгрузки (`SameFolder`): пусто — «knowledge» рядом с данными; по полному пути, без учёта регистра и косой на конце.
pub fn same_folder(a: &str, b: &str, data_dir: &Path) -> bool {
    full_folder(a, data_dir) == full_folder(b, data_dir)
}

fn full_folder(setting: &str, data_dir: &Path) -> String {
    let path = match setting.trim() {
        "" => data_dir.join("knowledge"),
        dir => PathBuf::from(dir),
    };
    let path = std::path::absolute(&path).unwrap_or(path);
    // «..» и «.» разбираем сами: `GetFullPath` их убирает, а `absolute` — нет
    let mut full = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                full.pop();
            }
            Component::CurDir => {}
            part => full.push(part),
        }
    }
    full.to_string_lossy().to_lowercase()
}

/// Отметка на диске: папка как в настройках, учётная запись, охват, время, номера минуты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedMark {
    pub folder: String,
    pub account: String,
    pub reach: ExportReach,
    pub since: Date,
    pub seen: Vec<i32>,
}

/// Отметка из `autoexport-rs.json`; нет файла или он не читается — отметки нет (неделя назад).
pub fn read_mark(data_dir: &Path) -> Option<SavedMark> {
    let text = std::fs::read_to_string(data_dir.join(MARK_FILE)).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let seen = json.get("seen")?.as_array()?.iter().map(|n| n.as_i64().and_then(|n| i32::try_from(n).ok())).collect::<Option<Vec<_>>>()?;
    Some(SavedMark {
        folder: json.get("folder")?.as_str()?.to_string(),
        account: json.get("account")?.as_str()?.to_string(),
        reach: ExportReach::parse(json.get("reach")?.as_str()?)?,
        since: DateTime::parse_from_rfc3339(json.get("since")?.as_str()?).ok()?,
        seen,
    })
}

/// Забыть отметку (`ForgetExport`, поля настроек): следующий заход начнёт как первый — с недели назад.
pub fn forget_mark(settings: &mut Settings) {
    (settings.auto_export_since, settings.auto_export_seen, settings.auto_export_dir, settings.auto_export_mark_reach) =
        (None, None, None, None);
}

/// Перенос прежнего файла отметки в настройки (однократный, при запуске): только отметка этой учётной записи, этой папки и
/// этого охвата, и не раньше той, что в настройках уже стоит для той же папки и охвата. Остальное устарело.
pub fn move_mark(settings: &mut Settings, own: Option<&SavedMark>, data_dir: &Path) {
    let Some(own) = own else { return };
    if own.account != account_key(settings)
        || !same_folder(&own.folder, &settings.knowledge_dir, data_dir)
        || own.reach != settings.auto_export_reach
    {
        return;
    }
    let theirs_wins = settings.auto_export_since.is_some_and(|since| {
        settings.auto_export_dir.as_deref().is_none_or(|d| same_folder(d, &own.folder, data_dir))
            && settings.auto_export_mark_reach.unwrap_or(ExportReach::Mine) == own.reach
            && since >= own.since
    });
    if !theirs_wins {
        SavedMark { folder: settings.knowledge_dir.trim().to_string(), ..own.clone() }.put_into(settings);
    }
}

impl SavedMark {
    /// Отметка, что стоит в настройках; папка не записана — нынешняя.
    pub fn of(settings: &Settings) -> Option<SavedMark> {
        Some(SavedMark {
            folder: settings.auto_export_dir.clone().unwrap_or_else(|| settings.knowledge_dir.clone()),
            account: account_key(settings),
            reach: settings.auto_export_mark_reach.unwrap_or(ExportReach::Mine),
            since: settings.auto_export_since?,
            seen: settings.auto_export_seen.clone().unwrap_or_default(),
        })
    }

    /// Годится этим настройкам: та же учётная запись и папка, охват не шире.
    pub fn serves(&self, settings: &Settings, data_dir: &Path) -> bool {
        self.account == account_key(settings)
            && same_folder(&self.folder, &settings.knowledge_dir, data_dir)
            && mark_serves(Some(self.reach), settings.auto_export_reach)
    }

    /// Четыре поля отметки в настройках (`KeepMark`).
    pub fn put_into(&self, settings: &mut Settings) {
        (settings.auto_export_since, settings.auto_export_seen, settings.auto_export_dir, settings.auto_export_mark_reach) =
            (Some(self.since), Some(self.seen.clone()), Some(self.folder.clone()), Some(self.reach));
    }
}

/// Состояние автовыгрузки между заходами (поля `MainViewModel`: отметка, «не мои», сбойные, отдых зеркала, прежняя ошибка).
/// Настройки читаются один раз при запуске: окна настроек нет, а TicketBoard.exe параллельно не работает.
pub struct AutoExport {
    settings: Settings,
    data_dir: PathBuf,
    /// Папка `errors.log` — только у доски, что пишется.
    journal: Option<PathBuf>,
    mark: Option<SavedMark>,
    /// Отметка, которую окно ещё не получило: `settings.json` пишет одно окно, заход его не пишет (`take_unsent`).
    unsent: Option<SavedMark>,
    not_mine: BTreeMap<i32, Date>,
    failures: ExportFailures,
    /// Зеркало отдыхает: охват и начало его последнего захода, догнавшего без ошибок (`_exportRest`).
    rest: Option<(ExportReach, Date)>,
    me: Option<User>,
    /// В лог — только новая ошибка, а не одна и та же каждые 5 минут (`_autoExportError`).
    last_error: String,
    /// Ошибки .gitignore, что лог уже знает (`_gitignoreLogged`), в нижнем регистре.
    gitignore_logged: HashSet<String>,
    /// Свой git (шов проверок) и его прежняя ошибка — в лог только новая, как `last_error`.
    git: Git,
    last_git_error: String,
    /// То же для открытой части захода.
    last_open_error: String,
    /// Что сделал заход, что идёт или кончился последним (`take_report`).
    report: Report,
    /// Открытые заявки, что сервер не отдаёт по своей причине (удалена, нет доступа): в лог — по разу на заявку.
    unreadable_logged: HashSet<i32>,
    /// Заметки карточек, что уже сверены с файлами заявок (`notes::sync`).
    noted: HashMap<i32, CardNotes>,
}

impl AutoExport {
    /// Берёт отметку из настроек и не верит чужой: другая папка или охват, которому она не служит. Другую учётную запись и
    /// выключенную выгрузку забывает запуск окна (`ApplySettings`) — до этого отметки в настройках уже нет.
    pub fn new(settings: &Settings, data_dir: &Path, journal: Option<PathBuf>) -> AutoExport {
        // папка отметки не записана — годится любая (`AutoExportDir is { } markDir && …`); охват null — «мои»
        let mark = SavedMark::of(settings).filter(|mark| mark.serves(settings, data_dir));
        AutoExport {
            settings: settings.clone(),
            data_dir: data_dir.to_path_buf(),
            journal,
            mark,
            unsent: None,
            not_mine: BTreeMap::new(),
            failures: ExportFailures::default(),
            rest: None,
            me: None,
            last_error: String::new(),
            gitignore_logged: HashSet::new(),
            git: Git::default(),
            last_git_error: String::new(),
            last_open_error: String::new(),
            report: Report::default(),
            unreadable_logged: HashSet::new(),
            noted: HashMap::new(),
        }
    }

    /// Отметка, поставленная после прошлого вызова, — окну: оно положит её в свои настройки и запишет.
    pub fn take_unsent(&mut self) -> Option<SavedMark> {
        self.unsent.take()
    }

    /// Отметка начала для захода, у которого отметки ещё нет (первый заход, другая папка или охват): «неделя назад» решается
    /// и записывается до захода — окно кладёт её в `settings.json` сразу (`KeepMark` → `TrySave` у C#): выход посреди захода
    /// иначе сдвинул бы начало вперёд. Заход начнёт с неё же. Нет нужды в заходе — `None`.
    pub fn start_mark(&mut self, now: Date) -> Option<SavedMark> {
        let reach = self.settings.auto_export_reach;
        if self.mark.is_some() || !self.can_run(true) || !due(reach, self.rest, now) {
            return None;
        }
        self.keep_mark(ExportMark::start(now), reach);
        self.take_unsent()
    }

    /// Автовыгрузка может идти (`ExportCanRun`): включена, автообновление не на нуле, сервер задан; и доска пишется —
    /// иначе прототип нигде ничего не пишет.
    pub fn can_run(&self, has_client: bool) -> bool {
        self.settings.auto_export_closed && self.settings.auto_sync_minutes > 0 && has_client && self.journal.is_some()
    }

    /// Один заход, синхронно (окно гонит его в потоке): строка итога или None — пропущен (нельзя, зеркало отдыхает, остановили).
    /// `now` — часы: время в итоге и отдых зеркала считаются по ним.
    pub fn pass(&mut self, client: &Client, now: Date, stop: &AtomicBool, options: &Options) -> Option<String> {
        let start = Instant::now();
        let line = self.pass_at(client, now, &|| start.elapsed(), stop, options);
        // остановленный о себе не говорит: ни «вышло», ни «не вышло»
        if let Some(part) = self.report.closed.as_ref().filter(|_| !stop.load(Ordering::SeqCst)) {
            part_done("База: закрытые заявки", start, &part.error);
        }
        line
    }

    /// То же, но сколько прошло с начала захода — от `lapse` (шов часов: проверка не ждёт минуту по-настоящему); время в строке
    /// трея — конец захода, `now` + `lapse()`.
    pub fn pass_at(
        &mut self,
        client: &Client,
        now: Date,
        lapse: &dyn Fn() -> Duration,
        stop: &AtomicBool,
        options: &Options,
    ) -> Option<String> {
        self.report = Report::default();
        if !self.can_run(true) {
            return None;
        }
        // время в строке — конец захода (`DateTime.Now` после `RunAsync`); отдых зеркала и счёт пропущенных — от `now`
        let end = || now + chrono::Duration::from_std(lapse()).unwrap_or_default();
        let settings = self.settings.clone();
        let reach = settings.auto_export_reach;
        let dir = settings.knowledge_path(&self.data_dir);
        // зеркало после догнавшего захода отдыхает час; мои — каждым заходом. Отдых — от начала захода: от конца он пропускал бы
        // ближайший тик таймера
        if !due(reach, self.rest, now) {
            return None;
        }
        // отметка — первым делом: в первый заход «неделя назад» записывается сразу, а не после первого удачного: иначе, пока
        // заходы не удаются (папки нет), окно ползло бы вперёд
        let mark = match &self.mark {
            Some(m) => ExportMark { since: m.since, seen: m.seen.clone() },
            None => self.keep_mark(ExportMark::start(now), reach),
        };
        // папка — до любых запросов, одним шагом с .gitignore (строка *.tmp — до первого файла): папки нет и не создать (диск
        // без VPN) — сразу «не удалось», сервер не спрошен
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return self.failed(format!("{}: {e}", dir.display()), end(), stop);
        }
        self.keep_temp_files_out_of_git(&dir);
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        let me = match self.who_am_i(client) {
            Ok(me) => me,
            Err(e) => return self.failed(e, end(), stop),
        };
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        // закрытые статусы — справочник каждый раз; «всем заявкам» он ни к чему
        let closed_names = settings.closed_names();
        let closed = if reach == ExportReach::All { Ok(Vec::new()) } else { closed_ids(client, &closed_names) };
        // остановили, пока ждали справочник (сохранили настройки: другая учётная запись или папка, выгрузку выключили) —
        // дальше ни запроса, как `StillExporting` у C# сразу после `GetStatusesAsync`
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        let closed = match closed {
            Ok(closed) => closed,
            Err(e) => return self.failed(e, end(), stop),
        };
        self.report.everything = reach == ExportReach::All;
        let scope = ExportScope { closed_status_ids: closed, me, closed_names, attachments: settings.knowledge_attachments, reach };
        let clock = Instant::now();
        let url = |id: i32| settings.ticket_url(id);
        let pass = run_pass(client, &scope, &mark, &self.not_mine, &self.failures, &dir, &url, BUDGET, now, stop, options);
        // файл записан (бывает, что и с ошибкой — без вложения): заметки в нём сверяются заново
        for id in pass.written.iter().map(|w| &w.id).chain(pass.failures.items.keys()) {
            self.noted.remove(id);
        }
        // остановили (выход) — итог не пишется и в лог на свою остановку не жалуемся; записанное — в отчёте
        if stop.load(Ordering::SeqCst) {
            self.report.closed = Part::cut(pass.written);
            return None;
        }
        let took = took(clock.elapsed().saturating_sub(pass.waited));
        self.conclude(pass, &mark, now, end(), &took, stop)
    }

    /// Запомнить, чем кончился заход по закрытым, и сказать это одной строкой. `began` — его начало, `ended` — конец.
    fn conclude(
        &mut self,
        pass: ClosedExportPass,
        mark: &ExportMark,
        began: Date,
        ended: Date,
        took: &str,
        stop: &AtomicBool,
    ) -> Option<String> {
        let reach = self.settings.auto_export_reach;
        // зеркало догнало без ошибок — следующий через час; порция кончилась или сбой — следующим заходом, как у моих: иначе одна
        // сломанная заявка замедлила бы догон до раза в час на часы
        self.rest = (reach != ExportReach::Mine && !pass.more && pass.error.is_empty()).then_some((reach, began));
        self.not_mine = pass.not_mine;
        self.failures = pass.failures;
        for f in &pass.given_up {
            self.log(&format!(
                "Автовыгрузка: заявка #{} пропущена — не далась {} заходов подряд, с {}. Если она ваша — выгрузите её из окна «Поиск заявок»; \
                 изменится — автовыгрузка попробует снова. Последняя ошибка: {}",
                f.id,
                f.times,
                f.first.format("%d.%m %H:%M"),
                f.error
            ));
        }
        // отметка — с охватом этого захода: сменили охват посреди него — следующий решит, годится ли она (`MarkServes`)
        if pass.next != *mark {
            self.keep_mark(pass.next, reach);
        }
        self.report.closed = Some(Part { written: pass.written, error: String::new(), skipped: pass.given_up.len(), more: pass.more });
        if !pass.error.is_empty() {
            return self.failed(pass.error, ended, stop);
        }
        self.last_error.clear();
        let done = if pass.exported > 0 { format!("выгружено {}{took}", pass.exported) } else { "новых нет".into() };
        let given_up =
            if pass.given_up.is_empty() { String::new() } else { format!(", пропущено {} (errors.log)", pass.given_up.len()) };
        Some(format!("база знаний: {}, {done}{given_up}{}", ended.format("%H:%M"), if pass.more { ", догоняю" } else { "" }))
    }

    /// Отметку — в память и в `settings.json`, вместе с папкой и охватом, к которым она относится (`KeepMark`).
    fn keep_mark(&mut self, mark: ExportMark, reach: ExportReach) -> ExportMark {
        let saved = SavedMark {
            folder: self.settings.knowledge_dir.trim().to_string(),
            account: account_key(&self.settings),
            reach,
            since: mark.since,
            seen: mark.seen.clone(),
        };
        saved.put_into(&mut self.settings);
        self.unsent = Some(saved.clone());
        self.mark = Some(saved);
        mark
    }

    /// Итог «не удалось» и запись в лог — только новой ошибки (`AutoExportFailed`); остановленный заход молчит.
    fn failed(&mut self, error: String, now: Date, stop: &AtomicBool) -> Option<String> {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        self.report.closed.get_or_insert_default().error = error.clone();
        if error != self.last_error {
            self.log(&format!("Автовыгрузка: {error}")); // сервер лежит — одна запись в логе, а не каждые 5 минут
            self.last_error = error;
        }
        Some(format!("база знаний: не удалось ({}) — подробности в errors.log", now.format("%H:%M")))
    }

    /// *.tmp — в .gitignore папки базы, если она в git-репозитории; проверяется каждым заходом. Не вышло — в лог по разу на
    /// каждую причину, а пробуем каждым заходом (`KeepTempFilesOutOfGit`).
    fn keep_temp_files_out_of_git(&mut self, dir: &Path) {
        let why = ignore_temps_in_git(dir);
        if !why.is_empty() && self.gitignore_logged.insert(why.to_lowercase()) {
            self.log(&format!(
                "Автовыгрузка: {why}. Пробую каждым заходом; так и не выйдет — допишите строку *.tmp в этот .gitignore сами."
            ));
        }
    }

    fn log(&self, text: &str) {
        if let Some(dir) = &self.journal {
            journal::append(dir, text);
        }
    }
}

/// Закрытые статусы — справочник каждый раз. Пустой справочник и «ни одного закрытого» — разные беды: первая на сервере, вторую
/// чинит сам пользователь.
fn closed_ids(client: &Client, names: &ClosedNames) -> Result<Vec<i32>, String> {
    let statuses = client.get_statuses()?;
    if statuses.is_empty() {
        return Err("сервер не вернул ни одного статуса заявок".into());
    }
    let closed: Vec<i32> = statuses.iter().filter(|s| s.closed_by(names)).map(|s| s.id).collect();
    if closed.is_empty() {
        return Err("ни один статус не считается закрытым — проверьте ClosedStatusNames в settings.json".into());
    }
    Ok(closed)
}

/// Строки сервера открытых карточек: сколько не далось и на чём чтение встало.
#[derive(Default)]
struct OpenRows {
    rows: Vec<Found>,
    unreadable: usize,
    error: String,
}

/// Сбой — как у `run_pass`: заявка, чей файл не стал актуальным; `result.error` несёт и справки («Вложения: уже были 2»). Пусто — все
/// верны.
fn not_current(result: &ExportResult, rows: &[Found]) -> String {
    rows.iter().find(|r| !result.current.contains(&r.id)).map_or(String::new(), |row| {
        let why = result.errors.get(&row.id).map_or("файл не записан", String::as_str);
        format!("не выгружена #{}: {why}", row.id)
    })
}

/// Что база знает об этих заявках: только те, чей файл лежит.
fn in_base(dir: &Path, rows: &[Found], name: &str, closed: &ClosedNames) -> HashMap<i32, InBase> {
    let known = |row: &Found| {
        let (path, place) = file_in_base(dir, row);
        let read = |outdated| InBase { outdated, ..InBase::read(dir, row.id, path, name, closed) };
        match place {
            Place::Present => Some((row.id, read(false))),
            Place::Stale => Some((row.id, read(true))),
            Place::Missing | Place::Unknown => None,
        }
    };
    rows.iter().filter_map(known).collect()
}

/// `OPEN.md` — на диск, если он не такой же: лишняя запись была бы лишним коммитом.
fn keep_index(dir: &Path, text: &str) -> Result<(), String> {
    let file = dir.join(OPEN_FILE);
    if std::fs::read_to_string(&file).ok().as_deref() == Some(text) {
        return Ok(());
    }
    crate::disk::write_atomic(&file, text).map_err(|e| format!("{}: {e}", file.display()))
}

/// Открытая часть одной строкой.
fn open_line(none: bool, exported: usize, unreadable: usize) -> String {
    let done = if none {
        "открытых нет".to_string()
    } else if exported > 0 {
        format!("открытых обновлено {exported}")
    } else {
        "открытые свежие".to_string()
    };
    if unreadable > 0 { format!("{done}, не прочитано {unreadable} — подробности в errors.log") } else { done }
}

/// Что заход сделал с одной частью базы: закрытые или открытые.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub written: Vec<Written>,
    /// Почему не вышло; пусто — вышло.
    pub error: String,
    /// Сколько заявок пропущено (закрытые) или не прочитано (открытые): какие — в errors.log.
    pub skipped: usize,
    /// Это ещё не все: следующий заход продолжит.
    pub more: bool,
}

/// Что сделал заход — окну «База знаний»: строка трея говорит то же словами. None — эту часть заход не делал.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub closed: Option<Part>,
    pub open: Option<Part>,
    pub git: Option<GitOutcome>,
    /// Первая часть брала все заявки, и открытые (`ExportReach::All`): «закрытыми» их не назвать.
    pub everything: bool,
    /// Заход остановили посреди: что сделано — сделано, а «всё свежее» он сказать не может.
    pub cut: bool,
    /// Строки сервера открытых заявок этого захода: по ним окно смотрит, свежи ли файлы.
    pub rows: Vec<Found>,
    /// Номер заявки → что о ней знает база: только те, чей файл этот заход прочёл (по нему и `OPEN.md`).
    pub known: HashMap<i32, InBase>,
    /// Как пользователя зовут на сервере: по имени доска узнаёт его слова в переписке; None — заход его не узнал.
    pub me: Option<String>,
    /// Снимки базы: сколько прочитано; None — этот заход их не читал.
    pub texts: Option<texts_queue::Outcome>,
}

impl Part {
    /// Остановленный заход: что записал, то записал, а больше сказать нечего.
    fn cut(written: Vec<Written>) -> Option<Part> {
        (!written.is_empty()).then(|| Part { written, ..Part::default() })
    }
}

/// Снимок окна для захода: открытые карточки доски и строки, что про них уже знает автообновление
/// (список «моих открытых» и перечитанные заявки последнего захода) — по ним свежий файл не стоит запроса.
#[derive(Clone, Debug, Default)]
pub struct OpenWork {
    pub cards: Vec<crate::knowledge::OpenCard>,
    pub rows: Vec<Found>,
    /// Заметки всех карточек с номером (1.13.0) — в файлы их заявок.
    pub notes: Vec<CardNotes>,
}

/// Часть захода кончилась: в диагностику. Пустая причина — вышло.
fn part_done(name: &str, start: Instant, why: &str) {
    diagnostics::done(name, start.elapsed(), if why.is_empty() { Ok(()) } else { Err(why) });
}

const OPEN_FAILED: &str = "открытые: не удалось — подробности в errors.log";

impl AutoExport {
    /// Открытые/отправка могут идти: (knowledge_open_tickets || knowledge_git_push), автообновление не на нуле, сервер задан,
    /// доска пишется (journal есть).
    pub fn open_can_run(&self, has_client: bool) -> bool {
        (self.settings.knowledge_open_tickets || self.settings.knowledge_git_push)
            && self.settings.auto_sync_minutes > 0
            && has_client
            && self.journal.is_some()
    }

    /// Заход вообще нужен: закрытые (`can_run`) или `open_can_run`.
    pub fn any_can_run(&self, has_client: bool) -> bool {
        self.can_run(has_client) || self.open_can_run(has_client)
    }

    /// Вторая часть захода, после закрытых: открытые с доски — в базу, OPEN.md, git, затем снимки базы. Хвост строки трея (части
    /// через «, », о снимках — ничего) или None (ничего не включено, нельзя, остановили).
    pub fn open_pass(&mut self, client: &Client, work: &OpenWork, now: Date, stop: &AtomicBool, options: &Options) -> Option<String> {
        let line = self.open_and_push(client, work, now, stop, options);
        self.read_pictures(work, stop, options);
        line
    }

    /// Снимки базы — в тексты (`texts_queue`): последними, чтобы их минута не держала ни OPEN.md, ни отправку, и каждым заходом, даже
    /// если открытые не удались или идут одни закрытые, — картинки уже на диске.
    fn read_pictures(&mut self, work: &OpenWork, stop: &AtomicBool, options: &Options) {
        let stopped = || stop.load(Ordering::SeqCst);
        if !self.settings.knowledge_image_text || !self.any_can_run(true) || stopped() {
            return;
        }
        let dir = self.settings.knowledge_path(&self.data_dir);
        let board: Vec<i32> = work.cards.iter().map(|c| c.id).collect();
        let start = Instant::now();
        let texts = self.report.texts.insert(texts_queue::run(&dir, &board, &options.reader, options.texts, &stopped));
        if !stop.load(Ordering::SeqCst) || !texts.problem.is_empty() {
            part_done("База: текст снимков и писем", start, &texts.problem);
        }
    }

    fn open_and_push(&mut self, client: &Client, work: &OpenWork, now: Date, stop: &AtomicBool, options: &Options) -> Option<String> {
        let dir = self.settings.knowledge_path(&self.data_dir);
        if stop.load(Ordering::SeqCst) || !self.open_can_run(true) {
            self.keep_diagnostics(&dir, stop);
            return None;
        }
        let mut parts = Vec::new();
        if self.settings.knowledge_open_tickets {
            let start = Instant::now();
            parts.push(self.open_part(client, work, &dir, now, stop, options)?);
            part_done("База: открытые заявки", start, self.report.open.as_ref().map_or("", |part| &part.error));
        }
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        // до отправки: о себе программа докладывает и тогда, когда Интрасервис не отвечает
        self.keep_diagnostics(&dir, stop);
        // ошибка открытой части отправку не отменяет: в папке могло измениться и другое
        if self.settings.knowledge_git_push {
            let start = Instant::now();
            let outcome = self.send(now);
            match &outcome {
                GitOutcome::NotRepo => {}
                GitOutcome::Failed(why) => part_done("База: отправка в GitHub", start, why),
                GitOutcome::Pushed { .. } | GitOutcome::Nothing => part_done("База: отправка в GitHub", start, ""),
            }
            parts.extend(git_part(&outcome).map(String::from));
            self.report.git = Some(outcome);
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }

    /// Отчёт программы о себе — в базу, когда пора (`diagnostics::report_due`). Не записался — следующим заходом.
    fn keep_diagnostics(&self, dir: &Path, stop: &AtomicBool) {
        let wanted = self.settings.diagnostics_report && self.any_can_run(true) && !stop.load(Ordering::SeqCst);
        if !wanted || !dir.is_dir() || !diagnostics::report_due() {
            return;
        }
        let (text, print) = diagnostics::report();
        if crate::disk::write_atomic(&dir.join(diagnostics::report::REPORT_FILE), &text).is_ok() {
            diagnostics::reported(print);
        }
        diagnostics::save();
    }

    /// Открытая часть: текст для трея или None, если остановили.
    fn open_part(
        &mut self,
        client: &Client,
        work: &OpenWork,
        dir: &Path,
        now: Date,
        stop: &AtomicBool,
        options: &Options,
    ) -> Option<String> {
        let settings = self.settings.clone();
        if let Err(e) = std::fs::create_dir_all(dir) {
            return self.open_failed(format!("{}: {e}", dir.display()), stop);
        }
        self.keep_temp_files_out_of_git(dir);
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        let me = match self.who_am_i(client) {
            Ok(me) => me,
            Err(e) => return self.open_failed(e, stop),
        };
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        let OpenRows { rows, unreadable, error } = self.read_open(client, work, stop)?;
        let mut first_error = error;
        let (mut exported, mut written) = (0, Vec::new());
        if !rows.is_empty() {
            let result = self.export_open(client, &me, &rows, dir, stop, options);
            exported = result.created + result.updated;
            written = result.written_of(&rows);
            if first_error.is_empty() {
                first_error = not_current(&result, &rows);
            }
        }
        // заметки — в файлы, что уже лежат, и до OPEN.md: он читает их оттуда
        let (_, unnoted) = notes::sync(dir, &work.notes, &mut self.noted, &options.turn, stop);
        if stop.load(Ordering::SeqCst) {
            self.report.open = Part::cut(written);
            return None;
        }
        if first_error.is_empty() {
            first_error = unnoted.unwrap_or_default();
        }
        // OPEN.md — после выгрузки: ссылка только там, где файл заявки лежит. Файлы читаются один раз — и для него, и для доски
        let mut known = in_base(dir, &rows, &me.name, &settings.closed_names());
        let silent = Silent { after: settings.silent_days, today: now.date_naive() };
        let text = knowledge::open_index(&work.cards, &settings.columns(), &|id| known.get(&id).cloned(), silent);
        if let Err(e) = keep_index(dir, &text)
            && first_error.is_empty()
        {
            first_error = e;
        }
        // файл лежит, но не прочёлся: ссылка на него верна, а сказать доске нечего — у неё останется прежнее
        known.retain(|_, base| base.word != Word::Unknown);
        self.report.known = known;
        self.report.rows = rows;
        self.report.open = Some(Part { written, error: String::new(), skipped: unreadable, more: false });
        if !first_error.is_empty() {
            return self.open_failed(first_error, stop);
        }
        self.last_open_error.clear();
        Some(open_line(work.cards.is_empty(), exported, unreadable))
    }

    /// Строки сервера карточек доски: известные автообновлению — как есть, прочие читаются; None — остановили.
    /// ponytail: автообновление (`recheck_queue`) со временем заполняет известные строки, так что чтение карточек (до 30 за заход) —
    /// запасной путь; потолок — больше 30 чужих карточек доски без строки читались бы в том же порядке каждым заходом.
    fn read_open(&mut self, client: &Client, work: &OpenWork, stop: &AtomicBool) -> Option<OpenRows> {
        let mut open = OpenRows::default();
        let mut reads = 0;
        for c in &work.cards {
            if let Some(row) = work.rows.iter().find(|r| r.id == c.id) {
                open.rows.push(row.clone());
            } else if reads < BUDGET && open.error.is_empty() {
                reads += 1;
                let read = client.get_task(c.id);
                if stop.load(Ordering::SeqCst) {
                    return None;
                }
                match read {
                    Ok(task) => open.rows.push(crate::export::row_of(&task)),
                    // заявки нет (404) или нет к ней доступа (403) — её беда, не захода: остальные идут, в лог — раз. 500 и
                    // прочее — сбой сервера: иначе лежащий сервер выглядел бы списком «непрочитанных» заявок
                    Err(e) if matches!(crate::intraservice::http_code(&e), Some(404 | 403)) => {
                        open.unreadable += 1;
                        if self.unreadable_logged.insert(c.id) {
                            self.log(&format!("Открытые заявки: #{} не прочитана — {e}", c.id));
                        }
                    }
                    // сервер или сеть лежат: карточки больше не спрашиваем, но известные строки собираем дальше — иначе в OPEN.md
                    // пропали бы их ссылки
                    Err(e) => open.error = e,
                }
            }
        }
        Some(open)
    }

    fn export_open(
        &mut self,
        client: &Client,
        me: &User,
        rows: &[Found],
        dir: &Path,
        stop: &AtomicBool,
        options: &Options,
    ) -> ExportResult {
        let settings = &self.settings;
        let context =
            crate::export::Context { me: Some(me.clone()), closed: settings.closed_names(), attachments: settings.knowledge_attachments };
        let options = Options { listens: false, ..options.clone() };
        let result = export_rows(client, rows, dir, &|id| settings.ticket_url(id), &context, &|_| {}, stop, &options);
        for id in result.written.keys().chain(result.errors.keys()) {
            self.noted.remove(id); // как у закрытых
        }
        result
    }

    /// Кто я — раз за запуск (`MeAsync`): не ответил — спросим снова.
    fn who_am_i(&mut self, client: &Client) -> Result<User, String> {
        match &self.me {
            Some(me) => Ok(me.clone()),
            None => Ok(self.me.insert(client.get_current_user()?).clone()),
        }
    }

    /// Ошибка открытой части: в лог — только новая; остановленный заход молчит.
    fn open_failed(&mut self, error: String, stop: &AtomicBool) -> Option<String> {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        self.report.open.get_or_insert_default().error = error.clone();
        if error != self.last_open_error {
            self.log(&format!("Открытые заявки: {error}"));
            self.last_open_error = error;
        }
        Some(OPEN_FAILED.into())
    }

    /// Что сделал последний заход (`pass` и `open_pass`); отданное забывается.
    pub fn take_report(&mut self) -> Report {
        let me = self.me.as_ref().map(|me| me.name.clone()).filter(|name| !name.trim().is_empty());
        Report { me, ..std::mem::take(&mut self.report) }
    }

    /// Отправка по кнопке: только git, и когда «отправлять сами» выключено; доска только для чтения — None.
    pub fn push(&mut self, now: Date) -> Option<GitOutcome> {
        self.journal.as_ref()?;
        Some(self.send(now))
    }

    /// Отправить папку базы (`Git::sync`); сбой — в лог, если он новый.
    fn send(&mut self, now: Date) -> GitOutcome {
        let message = format!("TicketBoard: база знаний {}", now.format("%d.%m.%Y %H:%M"));
        let outcome = match git_folder(&self.settings, &self.data_dir) {
            Ok((dir, subfolder_ok)) => self.git.sync(&dir, &message, subfolder_ok),
            Err(why) => GitOutcome::Failed(why),
        };
        match &outcome {
            GitOutcome::Pushed { .. } | GitOutcome::Nothing => self.last_git_error.clear(),
            GitOutcome::NotRepo => {}
            GitOutcome::Failed(text) => {
                if *text != self.last_git_error {
                    self.log(&format!("Отправка базы в GitHub: {text}"));
                    self.last_git_error = text.clone();
                }
            }
        }
        outcome
    }

    /// Шов проверок: свой git (программа, срок). По умолчанию `Git::default()`.
    pub fn use_git(&mut self, git: Git) {
        self.git = git;
    }
}

/// Папка программы (`settings.json`, `tickets.json`) внутри папки базы или она сама: в GitHub ушли бы настройки и доска.
fn contains_program_folder(kb: &Path, data: &Path) -> bool {
    let full = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    full(data).starts_with(full(kb))
}

/// В строке захода — беда: что-то не выгрузилось или не ушло в GitHub (подробности — в errors.log). Слова — те, что пишут
/// `failed`, `open_pass` и `pass_line` этого же файла.
pub fn in_trouble(line: &str) -> bool {
    line.contains("errors.log")
}

const SENT: &str = "в GitHub ✓";
const NOT_SENT: &str = "GitHub: не отправлено — подробности в errors.log";

/// Что строка трея говорит об отправке; не репозиторий — ничего.
fn git_part(outcome: &GitOutcome) -> Option<&'static str> {
    match outcome {
        GitOutcome::Pushed { .. } | GitOutcome::Nothing => Some(SENT),
        GitOutcome::NotRepo => None,
        GitOutcome::Failed(_) => Some(NOT_SENT),
    }
}

/// Строка трея после отправки по кнопке: меняется только то, что в ней сказано о GitHub.
pub fn with_git(line: &str, outcome: &GitOutcome) -> String {
    match git_part(outcome) {
        Some(part) => line.replace(SENT, part).replace(NOT_SENT, part),
        None => line.to_string(),
    }
}

/// Папка базы для git и можно ли ей быть подпапкой: папку по умолчанию отправляем, только если она сама корень репозитория,
/// выбранная пользователем может быть подпапкой. Внутри неё папка программы — отказ.
fn git_folder(settings: &Settings, data_dir: &Path) -> Result<(PathBuf, bool), String> {
    let (dir, subfolder_ok) = knowledge_folder(settings, data_dir);
    if contains_program_folder(&dir, data_dir) {
        return Err(
            "папка базы содержит папку программы (settings.json, tickets.json) — не отправляю; выберите для базы другую папку".into()
        );
    }
    Ok((dir, subfolder_ok))
}

/// Папка базы и можно ли ей быть подпапкой — без отказа о папке программы.
fn knowledge_folder(settings: &Settings, data_dir: &Path) -> (PathBuf, bool) {
    (settings.knowledge_path(data_dir), !settings.knowledge_dir.trim().is_empty())
}

/// Состояние git папки базы из настроек. Только чтение. С теми же отказами, что у отправки; когда базу отправляет не программа
/// (`KnowledgeGitPush` выключен), папка программы внутри базы не помеха: отказ — об отправке, читать безопасно.
pub fn git_state(settings: &Settings, data_dir: &Path) -> GitState {
    let folder = match settings.knowledge_git_push {
        true => git_folder(settings, data_dir),
        false => Ok(knowledge_folder(settings, data_dir)),
    };
    match folder {
        Ok((dir, subfolder_ok)) => Git::default().state(&dir, subfolder_ok),
        Err(why) => GitState::Refused(why),
    }
}

/// Строка трея всего захода: закрытые (их строка как есть) и хвост открытых через «, »; закрытых нет — «база знаний: HH:mm,
/// <хвост>»; нет ничего — None.
pub fn pass_line(closed: Option<String>, open: Option<String>, at: Date) -> Option<String> {
    match (closed, open) {
        (Some(closed), Some(open)) => Some(format!("{closed}, {open}")),
        (Some(closed), None) => Some(closed),
        (None, Some(open)) => Some(format!("база знаний: {}, {open}", at.format("%H:%M"))),
        (None, None) => None,
    }
}
