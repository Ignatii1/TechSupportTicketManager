//! Автовыгрузка закрытых заявок без окна: таймер, файл отметки, строка трея, лог (`MainViewModel.AutoExport.cs`, карточка 4.5-3).
//! Сам заход — `export::pass::run_pass`, правила — `export::closed`; окно только зовёт `AutoExport::pass` в потоке и показывает
//! строку итога в подсказке трея (`app.rs`).

use crate::export::closed::{BUDGET, ExportFailures, ExportMark, ExportReach, ExportScope, due, mark_serves, took};
use crate::export::files::{self, ignore_temps_in_git};
use crate::export::pass::run_pass;
use crate::export::run::Options;
use crate::intraservice::{Client, Date, User};
use crate::journal;
use crate::settings::Settings;
pub use crate::settings::account_key; // одна функция на всех (`settings/mod.rs`); путь `autoexport::` остаётся для вызывающих
use chrono::DateTime;
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Первый заход — через столько после запуска (`ApplyAutoSync`).
pub const FIRST_PASS: Duration = Duration::from_secs(15);

/// Прежний файл отметки (до А1-2) — рядом с exe; теперь отметка в `settings.json` (`AutoExportSince`…), как у C#, а этот
/// файл читает и удаляет только перенос при запуске.
pub const MARK_FILE: &str = "autoexport-rs.json";

/// Заголовок подсказки трея.
const TRAY_HEAD: &str = "Заявки — прототип на Rust";

/// Период заходов: `max(1, минуты)` минут (таймер автообновления).
pub fn next_pass_in(minutes: i32) -> Duration {
    Duration::from_secs(minutes.max(1) as u64 * 60)
}

/// Подсказка трея: заголовок и строка автовыгрузки, не длиннее 127 единиц UTF-16, иначе первые 126 и «…» (`UpdateTrayIcon`).
pub fn tray_tip(state: &str) -> String {
    let tip = if state.is_empty() { TRAY_HEAD.to_string() } else { format!("{TRAY_HEAD}\n{state}") };
    if files::u16len(&tip) <= 127 {
        return tip;
    }
    // знак, что не влезает в 126 единиц целиком, не режем пополам
    format!("{}…", files::cut(&tip, 126))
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
}

impl AutoExport {
    /// Берёт отметку из настроек и не верит чужой: другая папка или охват, которому она не служит. Другую учётную запись и
    /// выключенную выгрузку забывает запуск окна (`ApplySettings`) — до этого отметки в настройках уже нет.
    pub fn new(settings: &Settings, data_dir: &Path, journal: Option<PathBuf>) -> AutoExport {
        // папка отметки не записана — годится любая (`AutoExportDir is { } markDir && …`); охват null — «мои»
        let mark = settings.auto_export_since.filter(|_| {
            settings.auto_export_dir.as_deref().is_none_or(|d| same_folder(d, &settings.knowledge_dir, data_dir))
                && mark_serves(Some(settings.auto_export_mark_reach.unwrap_or(ExportReach::Mine)), settings.auto_export_reach)
        });
        let mark = mark.map(|since| SavedMark {
            folder: settings.auto_export_dir.clone().unwrap_or_default(),
            account: account_key(settings),
            reach: settings.auto_export_mark_reach.unwrap_or(ExportReach::Mine),
            since,
            seen: settings.auto_export_seen.clone().unwrap_or_default(),
        });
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
        self.pass_at(client, now, &|| start.elapsed(), stop, options)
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
        // кто я — раз за запуск (`MeAsync`): не ответил — спросим снова
        let me = match &self.me {
            Some(me) => me.clone(),
            None => match client.get_current_user() {
                Ok(me) => self.me.insert(me).clone(),
                Err(e) => return self.failed(e, end(), stop),
            },
        };
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        // закрытые статусы — справочник каждый раз; «всем заявкам» он ни к чему
        let closed_names = settings.closed_names();
        let mut closed = Vec::new();
        if reach != ExportReach::All {
            let statuses = client.get_statuses();
            // остановили, пока ждали справочник (сохранили настройки: другая учётная запись или папка, выгрузку выключили) —
            // дальше ни запроса, как `StillExporting` у C# сразу после `GetStatusesAsync`
            if stop.load(Ordering::SeqCst) {
                return None;
            }
            let statuses = match statuses {
                Ok(statuses) => statuses,
                Err(e) => return self.failed(e, end(), stop),
            };
            // пустой справочник и «ни одного закрытого» — разные беды: первая на сервере, вторую чинит сам пользователь
            if statuses.is_empty() {
                return self.failed("сервер не вернул ни одного статуса заявок".into(), end(), stop);
            }
            closed = statuses.iter().filter(|s| s.closed_by(&closed_names)).map(|s| s.id).collect();
            if closed.is_empty() {
                return self.failed(
                    "ни один статус не считается закрытым — проверьте ClosedStatusNames в settings.json".into(),
                    end(),
                    stop,
                );
            }
        }

        let scope = ExportScope { closed_status_ids: closed, me, closed_names, attachments: settings.knowledge_attachments, reach };
        let clock = Instant::now();
        let url = |id: i32| settings.ticket_url(id);
        let pass = run_pass(client, &scope, &mark, &self.not_mine, &self.failures, &dir, &url, BUDGET, now, stop, options);
        // остановили (выход) — итог не пишется и в лог на свою остановку не жалуемся
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        // зеркало догнало без ошибок — следующий через час; порция кончилась или сбой — следующим заходом, как у моих: иначе одна
        // сломанная заявка замедлила бы догон до раза в час на часы
        self.rest = (reach != ExportReach::Mine && !pass.more && pass.error.is_empty()).then_some((reach, now));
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
        if pass.next != mark {
            self.keep_mark(pass.next, reach);
        }
        if !pass.error.is_empty() {
            return self.failed(pass.error, end(), stop);
        }
        self.last_error.clear();
        let done = if pass.exported > 0 {
            format!("выгружено {}{}", pass.exported, took(clock.elapsed().saturating_sub(pass.waited)))
        } else {
            "новых нет".into()
        };
        let given_up =
            if pass.given_up.is_empty() { String::new() } else { format!(", пропущено {} (errors.log)", pass.given_up.len()) };
        Some(format!("база знаний: {}, {done}{given_up}{}", end().format("%H:%M"), if pass.more { ", догоняю" } else { "" }))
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
