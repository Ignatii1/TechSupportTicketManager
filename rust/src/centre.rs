//! Окно «База знаний» (1.5.0): правила — что сказать о папке базы, об открытых заявках, о GitHub и о заходах. Здесь только слова и
//! числа; папку и git читает поток (`app/centre.rs`), рисует `ui/centre.slint`.

use crate::autoexport::{Part, Report, Written};
use crate::board::{Status, plural};
use crate::export::ask::Place;
use crate::export::closed::ExportReach;
use crate::export::files::{Volume, size};
use crate::export::one_line;
use crate::export::texts_queue::Outcome;
use crate::git::{GitOutcome, GitState};
use crate::intraservice::Date;
use crate::knowledge::OpenCard;
use crate::search::thousands;
use crate::settings::Settings;
use chrono::Datelike;
use std::collections::{HashMap, VecDeque};

/// Как звучит строка: серая (ничего не случилось), обычная, хорошая, беда.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Plain,
    Good,
    Trouble,
}

/// Строка журнала.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

/// Журнал: когда и что.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub at: Date,
    pub line: Line,
}

/// Столько строк журнала помним.
pub const KEPT: usize = 200;
/// Больше стольких записанных заявок — числом, а не по одной.
pub const NAMED: usize = 5;

fn line(tone: Tone, text: impl Into<String>) -> Line {
    Line { tone, text: text.into() }
}

/// Письма и таблицы названы, только если они в базе есть.
fn and_others(texts: &Outcome) -> &'static str {
    match (texts.letters > 0, texts.tables > 0) {
        (false, false) => "",
        (true, false) => " и письма",
        (false, true) => " и таблицы",
        (true, true) => ", письма и таблицы",
    }
}

/// Что говорит журнал об итоге захода: записанное, беды, отправка — в этом порядке; ничего нового — одна серая строка.
pub fn lines(report: &Report) -> Vec<Line> {
    let mut out = Vec::new();
    if let Some(part) = &report.closed {
        let (whose, closed) = if report.everything { ("Зеркало", "") } else { ("Закрытые", "закрыта, ") };
        tell_part(&mut out, part, whose, closed, "пропущено");
    }
    if let Some(part) = &report.open {
        tell_part(&mut out, part, "Открытые", "", "не прочитано");
    }
    if let Some(outcome @ (GitOutcome::Pushed { .. } | GitOutcome::Failed(_))) = &report.git {
        out.push(told_of_git(outcome));
    }
    if let Some(o) = report.texts.as_ref().filter(|o| o.read > 0) {
        let left = o.total.saturating_sub(o.done);
        let rest = if left == 0 { " — это все".to_string() } else { format!(", осталось {}", count(left)) };
        out.push(line(Tone::Quiet, format!("Скриншоты{}: прочитано {}{rest}", and_others(o), count(o.read))));
    }
    // «всё свежее» — только когда заявки и правда смотрели, и до конца
    if out.is_empty() && !report.cut {
        let looked = report.closed.is_some() || report.open.is_some();
        match (looked, report.git == Some(GitOutcome::Nothing)) {
            (true, true) => out.push(line(Tone::Quiet, "Всё свежее, отправлять нечего")),
            (true, false) => out.push(line(Tone::Quiet, "Всё свежее")),
            (false, true) => out.push(line(Tone::Quiet, "Отправлять нечего")),
            (false, false) => {}
        }
    }
    out
}

fn count(n: usize) -> String {
    thousands(n as i32)
}

fn tell_part(out: &mut Vec<Line>, part: &Part, whose: &str, closed: &str, skipped: &str) {
    if part.written.len() <= NAMED {
        for Written { id, title, new } in &part.written {
            let done = if *new { "добавлена" } else { "обновлена" };
            out.push(line(Tone::Plain, format!("#{id} {} — {closed}{done}", one_line(title))));
        }
    } else {
        let added = part.written.iter().filter(|w| w.new).count();
        let counts = [("добавлено", added), ("обновлено", part.written.len() - added)];
        let counts: Vec<String> = counts.iter().filter(|(_, n)| *n > 0).map(|(what, n)| format!("{what} {n}")).collect();
        out.push(line(Tone::Plain, format!("{whose}: {}", counts.join(", "))));
    }
    if part.skipped > 0 {
        out.push(line(Tone::Trouble, format!("{whose}: {skipped} {} — подробности в errors.log", part.skipped)));
    }
    if part.more {
        out.push(line(Tone::Plain, format!("{whose}: это ещё не все — догоняю")));
    }
    if !part.error.is_empty() {
        out.push(line(Tone::Trouble, format!("{whose}: не удалось — {}", one_line(&part.error))));
    }
}

/// Чем кончилась отправка — словами.
fn told_of_git(outcome: &GitOutcome) -> Line {
    match outcome {
        GitOutcome::Pushed { .. } => line(Tone::Good, "Отправлено в GitHub"),
        GitOutcome::Nothing => line(Tone::Quiet, "Отправлять нечего: в GitHub всё уже есть"),
        GitOutcome::NotRepo => line(Tone::Trouble, "Папка базы не в git-репозитории — отправлять некуда"),
        GitOutcome::Failed(why) => line(Tone::Trouble, format!("GitHub: не отправлено — {}", one_line(why))),
    }
}

/// Последний заход одной части базы.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Last {
    at: Date,
    failed: bool,
}

/// Что делали заходы с запуска: журнал, счёт выгруженных закрытых, последние заходы.
// ponytail: журнал — в памяти: ошибки остаются в errors.log, а что и когда ушло — в `git log` базы
#[derive(Clone, Debug, Default)]
pub struct Journal {
    /// Свежие — первыми.
    entries: VecDeque<Entry>,
    /// Сколько верхних строк сказал последний заход, что ничего не записал: скажет то же — сдвинется только время.
    repeats: usize,
    closed: Option<Last>,
    closed_written: usize,
    open: Option<Last>,
    git: Option<Last>,
    /// Чем кончилась последняя отправка, о которой сказано: та же ошибка второй раз в журнал не идёт.
    said_git: Option<GitOutcome>,
    /// Снимки по последнему заходу, что их читал.
    texts: Option<Outcome>,
}

impl Journal {
    /// Заход кончился.
    pub fn pass(&mut self, report: &Report, at: Date) {
        let of = |part: &Part| Last { at, failed: !part.error.is_empty() };
        self.closed = report.closed.as_ref().map(of).or(self.closed);
        self.open = report.open.as_ref().map(of).or(self.open);
        self.texts = report.texts.clone().or(self.texts.take());
        self.closed_written += report.closed.as_ref().map_or(0, |p| p.written.len());
        let all = lines(report);
        let mut said = all.clone();
        if let Some(outcome) = &report.git {
            if matches!(outcome, GitOutcome::Failed(_)) && self.said_git.as_ref() == Some(outcome) {
                said.retain(|l| *l != told_of_git(outcome));
            }
            self.keep_git(outcome, at);
        }
        // прочитанные снимки — тоже новость: два равных захода — две строки
        let wrote = [&report.closed, &report.open].into_iter().flatten().any(|p| !p.written.is_empty())
            || report.texts.as_ref().is_some_and(|o| o.read > 0)
            || matches!(report.git, Some(GitOutcome::Pushed { .. }));
        // наверху — прежние строки с ошибкой отправки (первый такой заход) или уже без неё (следующие)
        for lines in [&all, &said] {
            let same = self.repeats == lines.len() && self.entries.iter().zip(lines.iter().rev()).all(|(e, l)| e.line == *l);
            if same && !wrote {
                self.entries.iter_mut().take(lines.len()).for_each(|e| e.at = at);
                return;
            }
        }
        if said.is_empty() {
            return;
        }
        self.repeats = if wrote { 0 } else { said.len() };
        said.into_iter().for_each(|line| self.add(line, at));
    }

    /// Отправка по кнопке кончилась: сказать, и когда отправлять было нечего.
    pub fn pushed(&mut self, outcome: &GitOutcome, at: Date) {
        self.keep_git(outcome, at);
        self.repeats = 0;
        self.add(told_of_git(outcome), at);
    }

    /// Своё: «В базу знаний», выгрузка из окна поиска.
    pub fn tell(&mut self, tone: Tone, text: &str, at: Date) {
        self.repeats = 0;
        self.add(line(tone, one_line(text)), at);
    }

    /// Свежие — первыми.
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    fn keep_git(&mut self, outcome: &GitOutcome, at: Date) {
        self.said_git = Some(outcome.clone());
        if *outcome != GitOutcome::NotRepo {
            self.git = Some(Last { at, failed: matches!(outcome, GitOutcome::Failed(_)) });
        }
    }

    /// Что с чтением снимков; выключено или ни одного захода ещё не читал — None.
    fn pictures(&self, settings: &Settings) -> Option<&Outcome> {
        self.texts.as_ref().filter(|_| settings.knowledge_image_text)
    }

    fn add(&mut self, line: Line, at: Date) {
        self.entries.push_front(Entry { at, line });
        self.entries.truncate(KEPT);
    }
}

/// Что прочитал поток: папка, где чьи файлы, git.
#[derive(Clone, Debug)]
pub struct Look {
    pub volume: Volume,
    /// Номер открытой заявки → есть ли её файл и какой (путь от корня базы через «/»).
    pub places: HashMap<i32, (Place, String)>,
    pub git: GitState,
}

/// Плитка: название, крупное, пояснение и мелкая строка под ним.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub title: String,
    pub value: String,
    pub note: Line,
    pub detail: Line,
}

/// Четыре плитки обзора; `look` None — ещё не прочитано.
pub fn tiles(journal: &Journal, look: Option<&Look>, open: &[OpenCard], settings: &Settings, now: Date) -> Vec<Tile> {
    let tile = |title: &str, value: String, note: Line, detail: Line| Tile { title: title.into(), value, note, detail };
    let nothing = || line(Tone::Quiet, "");
    // мелкая строка: чем и когда кончился последний заход
    let went = |last: Option<Last>, done: &str, failed: &str| match last {
        None => line(Tone::Quiet, "захода ещё не было"),
        Some(Last { at, failed: true }) => line(Tone::Trouble, format!("{failed}: {}", moment(at, now))),
        Some(Last { at, failed: false }) => line(Tone::Quiet, format!("{done}: {}", moment(at, now))),
    };

    // мелкая строка «В базе»: снимки
    let pictures = || match journal.pictures(settings) {
        Some(o) if !o.problem.is_empty() => line(Tone::Trouble, "скриншоты не читаются"),
        Some(Outcome { total: 0, .. }) | None => nothing(),
        Some(o) if o.done >= o.total => line(Tone::Quiet, format!("скриншоты{}: все {}", and_others(o), count(o.total))),
        Some(o) => line(Tone::Quiet, format!("скриншоты{}: {} из {}", and_others(o), count(o.done), count(o.total))),
    };

    let (value, note, detail) = match look.map(|l| &l.volume) {
        None => ("…".into(), line(Tone::Quiet, "читаю папку…"), nothing()),
        Some(Volume::Missing) => ("0".into(), line(Tone::Quiet, "папки ещё нет"), nothing()),
        Some(Volume::Unreadable(why)) => ("—".into(), line(Tone::Trouble, "папка не читается"), line(Tone::Trouble, why)),
        Some(Volume::Read { tickets: 0, .. }) => ("0".into(), line(Tone::Quiet, "заявок пока нет"), pictures()),
        Some(Volume::Read { tickets, bytes }) => {
            let n = *tickets as i64;
            let note = format!("{} · {} с вложениями", plural(n, "заявка", "заявки", "заявок"), size(*bytes));
            (thousands(*tickets as i32), line(Tone::Plain, note), pictures())
        }
    };
    let base = tile("В базе", value, note, detail);

    let detail = match settings.knowledge_open_tickets {
        false => line(Tone::Quiet, "в базу сами не пишутся"),
        true => went(journal.open, "проверены", "не удалось"),
    };
    let open = tile("Открытые с доски", thousands(open.len() as i32), fresh(&rows(open, look), look.is_some()), detail);

    let (value, note) = match look.map(|l| &l.git) {
        None => ("…".into(), line(Tone::Quiet, "спрашиваю git…")),
        Some(GitState::NotRepo) => ("—".into(), line(Tone::Quiet, "папка не в git-репозитории")),
        Some(GitState::Refused(_)) => ("—".into(), line(Tone::Trouble, "отправка не выйдет")), // почему — `troubles`
        Some(GitState::Repo { waiting, sent, .. }) => {
            let note = match (waiting.len() as i64, sent) {
                (0, None) => line(Tone::Quiet, "отправлять нечего"),
                (0, Some(_)) => line(Tone::Good, "всё отправлено"),
                (n, _) => {
                    let (wait, files) = (plural(n, "ждёт", "ждут", "ждут"), plural(n, "файл", "файла", "файлов"));
                    line(Tone::Plain, format!("{wait} отправки {n} {files}"))
                }
            };
            (sent.map_or("—".into(), |at| moment(at, now)), note)
        }
    };
    let detail = match look.map(|l| &l.git) {
        Some(GitState::NotRepo) => nothing(),
        _ if !settings.knowledge_git_push && !journal.git.is_some_and(|last| last.failed) => line(Tone::Quiet, "отправляет не программа"),
        _ => went(journal.git, "проверено", "не отправлено"),
    };
    let github = tile("GitHub", value, note, detail);

    let title = match settings.auto_export_reach {
        ExportReach::Mine => "Мои закрытые",
        ExportReach::Closed => "Все закрытые",
        ExportReach::All => "Все заявки",
        ExportReach::Other(_) => "Закрытые",
    };
    let closed = if settings.auto_export_closed {
        let value = if journal.closed_written > 0 { format!("+{}", journal.closed_written) } else { "0".into() };
        tile(title, value, line(Tone::Plain, "с запуска"), went(journal.closed, "заход", "не удалось"))
    } else {
        tile(title, "—".into(), line(Tone::Quiet, "сами не выгружаются"), nothing())
    };
    vec![base, open, github, closed]
}

/// Свежи ли файлы открытых заявок — одной строкой; `read` — папку уже прочитали.
fn fresh(rows: &[OpenRow], read: bool) -> Line {
    if rows.is_empty() {
        return line(Tone::Quiet, "открытых на доске нет");
    }
    if !read {
        return line(Tone::Quiet, "проверяю…");
    }
    let count = |of: &[Option<Place>]| rows.iter().filter(|r| of.contains(&r.place)).count();
    let (stale, missing) = (count(&[Some(Place::Stale)]), count(&[Some(Place::Missing)]));
    let counts = [("устарело", stale), ("нет в базе", missing), ("не проверено", count(&[None, Some(Place::Unknown)]))];
    let said: Vec<String> = counts.iter().filter(|(_, n)| *n > 0).map(|(what, n)| format!("{what} {n}")).collect();
    match said.is_empty() {
        true => line(Tone::Good, if rows.len() == 1 { "свежая" } else { "все свежие" }),
        false => line(if stale + missing > 0 { Tone::Trouble } else { Tone::Quiet }, said.join(" · ")),
    }
}

/// Ушёл ли файл заявки в GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// Файла нет, базы нет в git или ещё не прочитано.
    Unknown,
    Yes,
    Waits,
}

/// Строка таблицы открытых.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenRow {
    pub id: i32,
    pub title: String,
    pub status: Status,
    /// None — ещё не прочитано.
    pub place: Option<Place>,
    pub sent: Sent,
}

/// Открытые заявки в порядке доски; `look` None — ещё не прочитано.
pub fn rows(open: &[OpenCard], look: Option<&Look>) -> Vec<OpenRow> {
    open.iter()
        .map(|c| {
            let file = look.and_then(|l| l.places.get(&c.id));
            let sent = match (file, look.map(|l| &l.git)) {
                (Some((Place::Present | Place::Stale, path)), Some(GitState::Repo { waiting, .. })) => {
                    if waiting.contains(path) {
                        Sent::Waits
                    } else {
                        Sent::Yes
                    }
                }
                _ => Sent::Unknown,
            };
            OpenRow { id: c.id, title: c.title.clone(), status: c.status, place: file.map(|f| f.0), sent }
        })
        .collect()
}

/// Почему база не обновляется; пусто — обновляется.
pub fn why_not(writable: bool, client: Result<(), &str>, settings: &Settings) -> String {
    if !writable {
        return "Доска только для чтения — база не обновляется".into();
    }
    let why = match client {
        Err(why) => why,
        Ok(()) if settings.auto_sync_minutes <= 0 => "автообновление выключено (период 0 минут в настройках)",
        Ok(()) if !settings.auto_export_closed && !settings.knowledge_open_tickets && !settings.knowledge_git_push => {
            "всё, что держит её свежей, выключено внизу"
        }
        Ok(()) => return String::new(),
    };
    format!("База не обновляется: {why}")
}

/// Что не так, по строке на беду: настройка не записалась (`refused`), база не обновляется (`why_not`), git не отправит — если
/// отправлять просили; последней — почему не читаются снимки.
pub fn troubles(refused: &str, why_not: &str, git: Option<&GitState>, settings: &Settings, journal: &Journal) -> String {
    let git = match git {
        Some(GitState::Refused(why)) if settings.knowledge_git_push => format!("GitHub: {why}"),
        _ => String::new(),
    };
    let pictures = journal.pictures(settings).map_or("", |o| o.problem.as_str());
    [refused, why_not, &git, pictures].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Время по часам этого компьютера (пояс — у `now`): сегодня — «12:05», в этом году — «22.12 18:40», раньше — «22.12.2025».
pub fn moment(at: Date, now: Date) -> String {
    let at = at.with_timezone(now.offset());
    let form = match () {
        () if at.date_naive() == now.date_naive() => "%H:%M",
        () if at.year() == now.year() => "%d.%m %H:%M",
        () => "%d.%m.%Y",
    };
    at.format(form).to_string()
}
