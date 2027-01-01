//! Уведомление о новой версии (карточка U2): полоса внизу доски «Вышла версия …» с «Что нового», «Пропустить эту версию» и ×; когда
//! программа спрашивает GitHub и когда молчит. GitHub — поддельный сервер на loopback (`use_update_api`): проверки в интернет не ходят.
//! «Ничего не случилось» смотрим по состоянию окна и по запросам, дошедшим до сервера. Платформа Slint ставится раз на процесс —
//! проверка окна одна, разделы идут под `catch_unwind` (`board_kit::run_sections`).

mod common;
#[path = "common/board_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use chrono::TimeDelta;
use common::window::{Jobs, posted, wait_for, wait_posted};
use common::{Reply, serve_paths};
use kit::{Kit, card, folder, id, json, launch, run_sections};
use look::Role;
use slint::ComponentHandle;
use slint::platform::Key;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::board::{Date, now};
use ticketboard::settings::{Settings, read_settings};

const WAIT: Duration = Duration::from_secs(8);
const NEW: &str = "999.0.0";
const NEWER: &str = "999.0.1";
const PATH: &str = "/repos/Ignatii1/TechSupportTicketManager/releases/latest";
const WHATS_NEW: &str = "Что нового";
const SKIP: &str = "Пропустить эту версию";
const HIDE: &str = "Скрыть до следующего запуска";

// ---------- поддельный GitHub ----------

/// Что отвечает: выпуск с этой версией или отказ 500.
#[derive(Clone)]
enum Latest {
    Version(&'static str),
    Broken,
}

struct Gh {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
    latest: Arc<Mutex<Latest>>,
    /// Придержать ответ, пока истинно.
    hold: Arc<AtomicBool>,
}

fn page(version: &str) -> String {
    format!("https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v{version}")
}

impl Gh {
    fn start(latest: Latest) -> Gh {
        let latest = Arc::new(Mutex::new(latest));
        let hold = Arc::new(AtomicBool::new(false));
        let (l, h) = (latest.clone(), hold.clone());
        let (url, seen) = serve_paths(move |_| {
            let since = Instant::now();
            while h.load(SeqCst) && since.elapsed() < Duration::from_secs(30) {
                std::thread::sleep(Duration::from_millis(5));
            }
            match l.lock().unwrap().clone() {
                Latest::Version(v) => {
                    Reply::json(&format!(r#"{{"tag_name":"v{v}","html_url":"{}","draft":false,"prerelease":false}}"#, page(v)))
                }
                Latest::Broken => Reply::new(500, "text/plain", "сбой"),
            }
        });
        Gh { url: url.trim_end_matches('/').to_string(), seen, latest, hold }
    }

    fn now_has(&self, latest: Latest) {
        *self.latest.lock().unwrap() = latest;
    }

    fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

// ---------- доска ----------

struct Board {
    k: Kit,
    gh: Gh,
    jobs: Jobs,
    t: Date,
}

fn tickets() -> String {
    json(&[card(1, "Первая", "Inbox", ""), card(2, "Вторая", "Inbox", ""), card(3, "Третья", "Inbox", "")])
}

fn run_jobs(jobs: &Jobs) {
    let pending = std::mem::take(&mut *jobs.lock().unwrap());
    for job in pending {
        job();
    }
    slint::platform::update_timers_and_animations();
}

impl Board {
    fn start(name: &str, settings: &str, owner: bool, latest: Latest, jobs: &Jobs) -> Board {
        let dir = folder(&format!("update-{name}"));
        std::fs::write(dir.join("tickets.json"), tickets()).unwrap();
        std::fs::write(dir.join("settings.json"), settings).unwrap();
        Board::launch(&dir, owner, Gh::start(latest), jobs)
    }

    /// Запуск программы из этой папки (и повторный — тоже).
    fn launch(dir: &std::path::Path, owner: bool, gh: Gh, jobs: &Jobs) -> Board {
        let k = launch(dir, owner, 1100, 720);
        k.app.use_update_api(&gh.url);
        Board { k, gh, jobs: jobs.clone(), t: now() }
    }

    fn usual(name: &str, latest: Latest, jobs: &Jobs) -> Board {
        Board::start(name, "{}", true, latest, jobs)
    }

    fn at(&self, hours: i64) -> Date {
        self.t + TimeDelta::hours(hours)
    }

    /// Спросить через `hours` часов после начала: вопрос дошёл до GitHub (всего их стало `total`) и ответ разобран окном.
    #[track_caller]
    fn asked(&self, hours: i64, total: usize) {
        self.asked_at(self.at(hours), total);
    }

    #[track_caller]
    fn asked_at(&self, at: Date, total: usize) {
        let since = posted();
        self.ask_until(at, total);
        self.answered(since);
    }

    /// Спрашивать, пока вопрос не уйдёт: прежний ответ может быть ещё в пути, и программа, как и в жизни, второй раз не спросит. Ушёл — тот же
    /// момент уже «не пора».
    #[track_caller]
    fn ask_until(&self, at: Date, total: usize) {
        wait_for(&self.jobs, &format!("вопрос № {total} дошёл до GitHub"), WAIT, || {
            self.k.app.ask_updates_at(at);
            self.gh.count() == total
        });
    }

    #[track_caller]
    fn answered(&self, since: usize) {
        wait_posted("ответ GitHub пришёл окну", since, 1, WAIT);
        run_jobs(&self.jobs);
    }

    fn version(&self) -> String {
        self.k.app.window.get_update_version().to_string()
    }

    fn has(&self, name: &str, role: Role) -> bool {
        !look::find(&self.k.app.window, name, role).is_empty()
    }

    /// Полоса на экране с этой версией: все четыре её части.
    #[track_caller]
    fn strip(&self, version: &str) {
        assert_eq!(self.version(), version, "в окне — вышедшая версия");
        assert!(self.has(&format!("Вышла версия {version}"), Role::Text), "на доске надпись «Вышла версия {version}»");
        for name in [WHATS_NEW, SKIP, HIDE] {
            assert!(self.has(name, Role::Button), "на полосе кнопка «{name}»");
        }
    }

    #[track_caller]
    fn no_strip(&self, when: &str) {
        assert_eq!(self.version(), "", "{when}: версии в окне нет");
        assert!(look::texts_starting(&self.k.app.window, "Вышла версия").is_empty(), "{when}: надписи о версии нет");
        for name in [WHATS_NEW, SKIP, HIDE] {
            assert!(!self.has(name, Role::Button), "{when}: кнопки «{name}» нет");
        }
    }

    #[track_caller]
    fn press(&self, name: &str) {
        look::click(self.k.w(), &self.k.app.window, name, Role::Button);
    }

    fn opener(&self) -> Rc<RefCell<Vec<String>>> {
        let opened = Rc::new(RefCell::new(Vec::new()));
        let sink = opened.clone();
        self.k.app.use_opener(move |url| sink.borrow_mut().push(url.to_string()));
        opened
    }

    fn change(&self, edit: impl FnOnce(&mut Settings)) {
        let mut s = read_settings(&self.k.dir).0;
        edit(&mut s);
        self.k.app.apply_settings(s);
        slint::platform::update_timers_and_animations();
    }

    fn log_lines_about_github(&self) -> Vec<String> {
        let log = std::fs::read_to_string(self.k.dir.join("errors.log")).unwrap_or_default();
        log.lines().filter(|l| l.contains("GitHub")).map(str::to_string).collect()
    }

    fn settings_file(&self) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(self.k.dir.join("settings.json")).unwrap()).unwrap()
    }

    /// Стрелка вниз от первой карточки выбирает вторую: клавиши слышит доска.
    #[track_caller]
    fn board_hears_arrows(&self, when: &str) {
        self.k.key(Key::DownArrow);
        assert_eq!(self.k.selected(), id(2), "{when}: стрелка вниз выбирает следующую карточку");
    }

    fn select_first(&self) {
        self.k.select(&id(1));
        self.k.app.window.set_panel_open(false);
        self.k.app.window.invoke_focus_board();
        slint::platform::update_timers_and_animations();
    }
}

// ---------- когда спрашивать ----------

fn a_newer_version_shows_the_strip(jobs: &Jobs) {
    let b = Board::usual("shows", Latest::Version(NEW), jobs);
    b.no_strip("до первого вопроса");
    let since = posted();
    b.k.app.ask_updates();
    wait_for(jobs, "первый же вызов спрашивает GitHub", WAIT, || b.gh.count() == 1);
    b.answered(since);
    assert_eq!(b.gh.seen.lock().unwrap()[0], PATH, "спрошен последний выпуск");
    b.strip(NEW);
}

fn asks_once_a_day(jobs: &Jobs) {
    let b = Board::usual("daily", Latest::Version(env!("CARGO_PKG_VERSION")), jobs);
    b.asked(0, 1);
    // без суток — не спрашивает: этот вызов смотрит на другой сервер, и до него ничего не должно дойти
    let early = Gh::start(Latest::Version(NEW));
    b.k.app.use_update_api(&early.url);
    b.k.app.ask_updates_at(b.t + TimeDelta::minutes(23 * 60 + 59));
    b.k.app.use_update_api(&b.gh.url);
    b.asked(24, 2);
    assert_eq!(early.count(), 0, "меньше суток после вопроса — не спрашивает");
}

fn never_two_questions_at_a_time(jobs: &Jobs) {
    let b = Board::usual("one", Latest::Version(env!("CARGO_PKG_VERSION")), jobs);
    b.gh.hold.store(true, SeqCst);
    let since = posted();
    b.k.app.ask_updates_at(b.at(0));
    wait_for(jobs, "первый вопрос дошёл до GitHub", WAIT, || b.gh.count() == 1);
    b.k.app.ask_updates_at(b.at(25));
    b.gh.hold.store(false, SeqCst);
    b.answered(since);
    // следующий вопрос — на другой сервер: лишний ушёл бы на прежний, и гораздо раньше
    let later = Gh::start(Latest::Version(NEW));
    b.k.app.use_update_api(&later.url);
    let since = posted();
    wait_for(jobs, "после ответа спрашивает снова", WAIT, || {
        b.k.app.ask_updates_at(b.at(50));
        later.count() == 1
    });
    b.answered(since);
    assert_eq!(b.gh.count(), 1, "пока ждали ответа, второго вопроса не было");
}

fn no_news_is_silent(jobs: &Jobs) {
    let b = Board::usual("same", Latest::Version(env!("CARGO_PKG_VERSION")), jobs);
    b.asked(0, 1);
    b.no_strip("вышедшая версия — та же");
    assert!(b.log_lines_about_github().is_empty(), "нет новости — не беда: в errors.log ни строки");
    b.gh.now_has(Latest::Version(NEW));
    b.asked(24, 2);
    b.strip(NEW);
}

fn a_failure_is_one_log_line_and_no_strip(jobs: &Jobs) {
    let b = Board::usual("broken", Latest::Broken, jobs);
    b.asked(0, 1);
    b.no_strip("GitHub отказал");
    let lines = b.log_lines_about_github();
    assert_eq!(lines.len(), 1, "сбой — одна строка в errors.log: {lines:?}");
    assert!(lines[0].contains("HTTP 500"), "в строке причина: {}", lines[0]);
    // неудача тоже «спросили»: через час не спрашивает
    let early = Gh::start(Latest::Version(NEW));
    b.k.app.use_update_api(&early.url);
    b.k.app.ask_updates_at(b.at(1));
    b.k.app.use_update_api(&b.gh.url);
    b.asked(24, 2);
    assert_eq!(early.count(), 0, "неудачный вопрос считается заданным");
    assert_eq!(b.log_lines_about_github().len(), 1, "второй сбой за запуск в errors.log не пишется");
    b.gh.now_has(Latest::Version(NEW));
    b.asked(48, 3);
    b.strip(NEW);
}

/// Выключено, личный режим, доска только для чтения — ни одного запроса; включили — спрашивает.
fn does_not_ask_when_not_allowed(jobs: &Jobs) {
    for (name, settings, why) in [
        ("off", r#"{"CheckUpdates": false}"#, "«Сообщать о новых версиях» выключено"),
        ("alone", r#"{"UseIntraservice": false}"#, "личный режим"),
    ] {
        let b = Board::start(name, settings, true, Latest::Version(NEW), jobs);
        b.k.app.ask_updates_at(b.at(0));
        let allowed = Gh::start(Latest::Version(NEW));
        b.k.app.use_update_api(&allowed.url);
        b.change(|s| {
            s.check_updates = true;
            s.use_intraservice = true;
        });
        let since = posted();
        b.k.app.ask_updates_at(b.at(0) + TimeDelta::minutes(1));
        wait_for(jobs, "разрешили — спрашивает", WAIT, || allowed.count() == 1);
        b.answered(since);
        b.strip(NEW);
        assert_eq!(b.gh.count(), 0, "{why}: ни одного запроса");
    }
}

fn a_read_only_board_does_not_ask(jobs: &Jobs) {
    let locked = Board::start("readonly", "{}", false, Latest::Version(NEW), jobs);
    locked.k.app.ask_updates_at(locked.at(0));
    // своя доска рядом спрашивает: к её вопросу запрос доски только для чтения уже дошёл бы
    let own = Board::usual("readonly-own", Latest::Version(NEW), jobs);
    own.asked(0, 1);
    own.strip(NEW);
    assert_eq!(locked.gh.count(), 0, "доска только для чтения не спрашивает");
    locked.no_strip("доска только для чтения");
}

/// Открытие окна «Настройки», минутный тик и заход автообновления GitHub не спрашивают — только `ask_updates`.
fn only_ask_updates_goes_to_github(jobs: &Jobs) {
    let b = Board::usual("quiet", Latest::Version(NEW), jobs);
    let (intraservice, hits) = serve_paths(|_| Reply::new(404, "text/plain", "нет"));
    b.k.app.use_client(Some(ticketboard::intraservice::Client::new(&intraservice, "me", "pw", Duration::from_secs(5))));
    b.k.app.window.invoke_open_settings();
    b.k.app.tick();
    b.k.app.tick_at(b.at(48));
    assert!(b.k.app.auto_sync_now(), "проверка сама: заход начался");
    wait_for(jobs, "заход кончился", WAIT, || !b.k.app.auto_sync_running() && !hits.lock().unwrap().is_empty());
    let asked = Gh::start(Latest::Version(NEW));
    b.k.app.use_update_api(&asked.url);
    let since = posted();
    b.k.app.ask_updates_at(b.at(48));
    wait_for(jobs, "ask_updates спрашивает", WAIT, || asked.count() == 1);
    b.answered(since);
    assert_eq!(b.gh.count(), 0, "настройки, тик и заход GitHub не спрашивали");
}

// ---------- кнопки полосы ----------

fn whats_new_opens_the_release_page(jobs: &Jobs) {
    let b = Board::usual("open", Latest::Version("1000.2.3"), jobs);
    let opened = b.opener();
    b.asked(0, 1);
    b.strip("1000.2.3");
    assert!(opened.borrow().is_empty(), "сама страница не открывается");
    b.press(WHATS_NEW);
    assert_eq!(*opened.borrow(), [page("1000.2.3")], "«Что нового» — страница выпуска из ответа");
    b.strip("1000.2.3");
}

fn the_cross_hides_until_the_next_start(jobs: &Jobs) {
    let b = Board::usual("hide", Latest::Version(NEW), jobs);
    b.asked(0, 1);
    b.strip(NEW);
    b.select_first();
    b.press(HIDE);
    b.no_strip("после ×");
    b.board_hears_arrows("после щелчка по ×");
    assert!(b.settings_file().get("SkippedVersion").is_none(), "× версию не пропускает насовсем");
    b.change(|s| s.wip_limit = 9);
    b.no_strip("после сохранения других настроек");
    b.asked(24, 2);
    b.no_strip("назавтра та же версия");
    b.gh.now_has(Latest::Version(NEWER));
    b.asked(48, 3);
    b.strip(NEWER);
}

fn the_cross_is_forgotten_after_a_restart(jobs: &Jobs) {
    let b = Board::usual("hide-restart", Latest::Version(NEW), jobs);
    b.asked(0, 1);
    b.press(HIDE);
    b.no_strip("после ×");
    let dir = b.k.dir.clone();
    b.k.app.window.hide().unwrap();
    drop(b);
    let b = Board::launch(&dir, true, Gh::start(Latest::Version(NEW)), jobs);
    b.asked(0, 1);
    b.strip(NEW);
}

fn skip_is_written_at_once(jobs: &Jobs) {
    let settings = r#"{"WipLimit": 7, "FieldOfTheFuture": 42}"#;
    let b = Board::start("skip", settings, true, Latest::Version(NEW), jobs);
    b.asked(0, 1);
    b.strip(NEW);
    b.press(SKIP);
    b.no_strip("после «Пропустить эту версию»");
    let file = b.settings_file();
    assert_eq!(file["SkippedVersion"], NEW, "записано сразу");
    assert_eq!((file["WipLimit"].clone(), file["FieldOfTheFuture"].clone()), (7.into(), 42.into()), "остальное в файле цело");
    b.asked(24, 2);
    b.no_strip("назавтра пропущенная версия");
    // сохранение настроек окном после пропуска его не стирает
    b.k.app.window.invoke_open_settings();
    b.k.app.settings.set_wip_limit("8".into());
    b.k.app.settings.invoke_edited();
    b.k.app.settings.invoke_save();
    assert_eq!(b.settings_file()["SkippedVersion"], NEW, "«Сохранить» в настройках не забывает пропущенную версию");
}

fn a_skipped_version_stays_skipped_after_a_restart(jobs: &Jobs) {
    let b = Board::usual("skip-restart", Latest::Version(NEW), jobs);
    b.asked(0, 1);
    b.press(SKIP);
    let dir = b.k.dir.clone();
    b.k.app.window.hide().unwrap();
    drop(b);
    let b = Board::launch(&dir, true, Gh::start(Latest::Version(NEW)), jobs);
    b.asked(0, 1);
    b.no_strip("после перезапуска пропущенная версия");
    b.gh.now_has(Latest::Version(NEWER));
    b.asked(24, 2);
    b.strip(NEWER);
}

// ---------- выключили ----------

type Switch = fn(&mut Settings, bool);

const SWITCHES: [(&str, Switch); 2] = [("updates", |s, on| s.check_updates = on), ("intraservice", |s, on| s.use_intraservice = on)];

fn switching_off_removes_the_strip_and_on_asks_again(jobs: &Jobs) {
    for (name, switch) in SWITCHES {
        let b = Board::usual(&format!("off-{name}"), Latest::Version(NEW), jobs);
        b.asked(0, 1);
        b.strip(NEW);
        b.change(|s| s.wip_limit = 9);
        b.strip(NEW);
        b.change(|s| switch(s, false));
        b.no_strip(&format!("выключили ({name})"));
        b.change(|s| switch(s, true));
        b.asked_at(b.t + TimeDelta::minutes(1), 2);
        b.strip(NEW);
    }
}

fn an_answer_after_switching_off_is_dropped(jobs: &Jobs) {
    for (name, switch) in SWITCHES {
        let b = Board::usual(&format!("late-{name}"), Latest::Version(NEW), jobs);
        b.gh.hold.store(true, SeqCst);
        let since = posted();
        b.k.app.ask_updates_at(b.at(0));
        wait_for(jobs, "вопрос дошёл до GitHub", WAIT, || b.gh.count() == 1);
        b.change(|s| switch(s, false));
        b.gh.hold.store(false, SeqCst);
        b.answered(since);
        b.change(|s| switch(s, true));
        // второй вопрос — другому серверу, и его ответ придержан: вопрос ушёл — значит, первый ответ уже разобран, и видно, что он сделал
        let later = Gh::start(Latest::Version(NEW));
        later.hold.store(true, SeqCst);
        b.k.app.use_update_api(&later.url);
        wait_for(jobs, "включили — спрашивает снова", WAIT, || {
            b.k.app.ask_updates_at(b.t + TimeDelta::minutes(1));
            later.count() == 1
        });
        b.no_strip(&format!("ответ после выключения ({name})"));
        later.hold.store(false, SeqCst);
        wait_for(jobs, "ответ на второй вопрос", WAIT, || b.version() == NEW);
        b.strip(NEW);
    }
}

fn the_settings_window_switches_the_strip_off(jobs: &Jobs) {
    let b = Board::usual("window-off", Latest::Version(NEW), jobs);
    b.asked(0, 1);
    b.strip(NEW);
    b.k.app.window.invoke_open_settings();
    b.k.app.settings.set_check_updates(false);
    b.k.app.settings.invoke_edited();
    b.k.app.settings.invoke_save();
    slint::platform::update_timers_and_animations();
    b.no_strip("сняли галочку и сохранили");
    assert_eq!(b.settings_file()["CheckUpdates"], false);
}

// ---------- клавиатура и место ----------

fn the_strip_does_not_take_the_focus(jobs: &Jobs) {
    let b = Board::usual("focus", Latest::Version(NEW), jobs);
    let opened = b.opener();
    b.select_first();
    b.asked(0, 1);
    b.strip(NEW);
    b.k.key(Key::Return);
    b.k.key(Key::Space);
    assert!(opened.borrow().is_empty(), "Enter и пробел после появления полосы её кнопок не нажимают");
    b.strip(NEW);
    b.select_first();
    b.board_hears_arrows("полоса появилась");

    // набор в поиске не прерывается
    let b = Board::usual("focus-search", Latest::Version(NEW), jobs);
    b.k.app.window.invoke_focus_board();
    b.k.key("/");
    b.k.key("а");
    b.asked(0, 1);
    b.strip(NEW);
    b.k.key("б");
    assert_eq!(b.k.app.window.get_search_text(), "аб", "полоса не забрала фокус из поля поиска");
}

/// Tab от доски `n` раз и `key`; true — полоса отозвалась: открыла страницу или ушла.
fn tab_and_press(b: &Board, n: usize, key: Key, opened: &Rc<RefCell<Vec<String>>>) -> bool {
    b.k.app.window.invoke_dialog_close();
    b.k.app.window.set_palette_open(false);
    let _ = b.k.app.settings.hide();
    let _ = b.k.app.capture.hide();
    let _ = b.k.app.finder.hide();
    let _ = b.k.app.centre.hide();
    b.k.app.window.set_search_text("".into());
    b.k.app.window.invoke_filter_text("".into());
    b.k.app.window.invoke_filter_priority(0);
    b.select_first();
    let before = opened.borrow().len();
    for _ in 0..n {
        b.k.key(Key::Tab);
    }
    b.k.key(key);
    opened.borrow().len() > before || b.version().is_empty()
}

fn the_buttons_work_from_the_keyboard(jobs: &Jobs) {
    for (name, key) in [("enter", Key::Return), ("space", Key::Space)] {
        let b = Board::usual(&format!("keys-{name}"), Latest::Version(NEW), jobs);
        let opened = b.opener();
        b.asked(0, 1);
        b.strip(NEW);
        let (mut open, mut skip, mut hide) = (false, false, false);
        let mut versions = ["999.0.1", "999.0.2", "999.0.3", "999.0.4"].into_iter();
        let mut asked = 1;
        for n in 1..60 {
            if open && skip && hide {
                break;
            }
            let version = b.version();
            if !tab_and_press(&b, n, key, &opened) {
                continue;
            }
            if !b.version().is_empty() {
                assert_eq!(opened.borrow().last(), Some(&page(&version)), "{name}: открыта страница этой версии");
                open = true;
                continue;
            }
            if read_settings(&b.k.dir).0.skipped_version == version {
                skip = true;
            } else {
                hide = true;
            }
            // кнопка ушла вместе с фокусом: клавиши снова слышит доска
            b.k.select(&id(1));
            b.k.app.window.set_panel_open(false);
            b.board_hears_arrows(&format!("{name}: полоса ушла из-под фокуса"));
            // полоса нужна снова — для остальных кнопок: вышла версия новее
            let next = versions.next().expect("кнопок, убирающих полосу, всего две");
            b.gh.now_has(Latest::Version(next));
            asked += 1;
            b.k.app.ask_updates_at(b.at(24 * asked as i64));
            wait_for(jobs, "полоса с новой версией", WAIT, || b.version() == next);
        }
        assert_eq!((open, skip, hide), (true, true, true), "{name}: по Tab доступны «Что нового», «Пропустить» и ×");
    }
}

/// Фокус на «Что нового», а полосу убрали настройками: клавиатура возвращается доске.
fn a_focused_strip_removed_by_settings_returns_the_keyboard(jobs: &Jobs) {
    let b = Board::usual("keys-off", Latest::Version(NEW), jobs);
    let opened = b.opener();
    b.asked(0, 1);
    b.strip(NEW);
    let n = (1..60).find(|&n| tab_and_press(&b, n, Key::Return, &opened) && !opened.borrow().is_empty());
    assert!(n.is_some(), "по Tab доступна «Что нового»");
    b.k.select(&id(1));
    b.k.app.window.set_panel_open(false);
    b.change(|s| s.check_updates = false);
    b.no_strip("выключили, пока фокус на кнопке полосы");
    b.board_hears_arrows("полоса ушла из-под фокуса");
}

fn cards_do_not_move(jobs: &Jobs) {
    let b = Board::usual("place", Latest::Version(NEW), jobs);
    let tops = |b: &Board| ["Первая", "Вторая", "Третья"].map(|t| b.k.card(t).y);
    let before = tops(&b);
    b.asked(0, 1);
    b.strip(NEW);
    assert_eq!(tops(&b), before, "полоса появилась — карточки на месте");
    let strip = look::place(&b.k.app.window, &format!("Вышла версия {NEW}"), Role::Text);
    assert!(strip.y >= b.k.col("Входящие").bottom(), "полоса — под доской, а не под шапкой: {strip:?}");
    // строка сообщений — ниже полосы
    b.k.app.add_notice("Клавиша занята");
    slint::platform::update_timers_and_animations();
    let notice = look::texts_with(&b.k.app.window, "Клавиша занята");
    assert!(!notice.is_empty(), "проверка сама: строка сообщений видна");
    let notice = look::place(&b.k.app.window, &notice[0], Role::Text);
    let strip = look::place(&b.k.app.window, &format!("Вышла версия {NEW}"), Role::Text);
    assert!(strip.bottom() <= notice.y, "полоса над строкой сообщений: {strip:?} и {notice:?}");
}

fn the_strip_fits_the_narrowest_window(jobs: &Jobs) {
    let b = Board::usual("narrow", Latest::Version(NEW), jobs);
    b.k.size(960, 480);
    b.asked(0, 1);
    b.strip(NEW);
    let w = &b.k.app.window;
    let parts = [
        look::place(w, &format!("Вышла версия {NEW}"), Role::Text),
        look::place(w, WHATS_NEW, Role::Button),
        look::place(w, SKIP, Role::Button),
        look::place(w, HIDE, Role::Button),
    ];
    for (i, r) in parts.iter().enumerate() {
        assert!(r.x >= 0.0 && r.right() <= 960.0 && r.y >= 0.0 && r.bottom() <= 480.0, "часть {i} внутри окна: {r:?}");
        for other in &parts[i + 1..] {
            assert!(!r.overlaps(other), "части полосы не налезают друг на друга: {r:?} и {other:?}");
        }
    }
}

// ---------- «Обновить» (1.22.0) ----------

const GO: &str = "Обновить";
const AGAIN: &str = "Перезапустить";

/// Доска, которой GitHub предлагает версию с файлом: он отдаёт `sent`, а обещает `promised`. `hold` держит только файл.
struct Offer {
    b: Board,
    exe: std::path::PathBuf,
    hold: Arc<AtomicBool>,
    downloads: Arc<Mutex<usize>>,
    /// Какую версию GitHub называет последней.
    version: Arc<Mutex<&'static str>>,
    /// Отдать столько байт и замолчать.
    part: Arc<Mutex<Option<usize>>>,
}

fn offer(name: &str, jobs: &Jobs, promised: &'static [u8], sent: &'static [u8]) -> Offer {
    let mut sum = ticketboard::update::sha256::Sha256::default();
    sum.update(promised);
    let sum: String = sum.finish().iter().map(|b| format!("{b:02x}")).collect();
    let site = "https://github.com/Ignatii1/TechSupportTicketManager/releases";
    let version = Arc::new(Mutex::new(NEW));
    let latest = version.clone();
    let answer = move || {
        let v = *latest.lock().unwrap();
        format!(
            r#"{{"tag_name":"v{v}","html_url":"{site}/tag/v{v}","assets":[{{"name":"TicketBoard.exe","size":{},"digest":"sha256:{sum}","browser_download_url":"{site}/download/v{v}/TicketBoard.exe"}}]}}"#,
            promised.len()
        )
    };
    let (hold, downloads) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(0)));
    let part = Arc::new(Mutex::new(None));
    let (held, count, cut) = (hold.clone(), downloads.clone(), part.clone());
    let (url, seen) = serve_paths(move |path| {
        if !path.contains("/download/") {
            return Reply::json(&answer());
        }
        *count.lock().unwrap() += 1;
        let since = Instant::now();
        while held.load(SeqCst) && since.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Reply { sent: *cut.lock().unwrap(), ..Reply::new(200, "application/octet-stream", sent) }
    });
    let url = url.trim_end_matches('/').to_string();
    let gh = Gh { url: url.clone(), seen, latest: Arc::new(Mutex::new(Latest::Version(NEW))), hold: Arc::new(AtomicBool::new(false)) };
    let dir = folder(&format!("update-{name}"));
    std::fs::write(dir.join("tickets.json"), tickets()).unwrap();
    std::fs::write(dir.join("settings.json"), "{}").unwrap();
    let exe = dir.join("TicketBoard.exe");
    std::fs::write(&exe, "прежняя").unwrap();
    let b = Board::launch(&dir, true, gh, jobs);
    b.k.app.use_update_site(&url, &exe);
    b.asked(0, 1);
    Offer { b, exe, hold, downloads, version, part }
}

impl Offer {
    #[track_caller]
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        wait_for(&self.b.jobs, what, WAIT, done);
    }

    fn words(&self) -> String {
        self.b.k.app.window.get_update_words().to_string()
    }

    fn is_former(&self) -> bool {
        std::fs::read(&self.exe).unwrap() == "прежняя".as_bytes()
    }
}

fn the_button_puts_the_new_version_in_place(jobs: &Jobs) {
    let o = offer("go", jobs, b"new program", b"new program");
    o.b.strip(NEW);
    assert!(o.b.has(GO, Role::Button));
    assert_eq!(*o.downloads.lock().unwrap(), 0, "сама программа ничего не качает");
    o.b.select_first();
    o.hold.store(true, SeqCst);
    o.b.press(GO);
    assert!(o.b.has("Скачиваю… 0 %", Role::Button), "видно, что качается");
    o.b.board_hears_arrows("кнопка погасла");
    // второй раз не начать
    o.b.k.app.window.invoke_update_go();
    o.until("файл попросили", || *o.downloads.lock().unwrap() > 0);
    o.hold.store(false, SeqCst);
    o.until("новая на месте", || o.b.has(AGAIN, Role::Button));
    assert_eq!(*o.downloads.lock().unwrap(), 1);
    assert_eq!(std::fs::read(&o.exe).unwrap(), b"new program");
    assert_eq!(std::fs::read(o.exe.with_file_name("TicketBoard.exe.old")).unwrap(), "прежняя".as_bytes());
    assert_eq!(o.words(), format!("Версия {NEW} на месте — заработает после перезапуска"));
    assert!(!o.b.has(SKIP, Role::Button) && o.b.has(WHATS_NEW, Role::Button), "пропускать уже нечего");
    // назавтра о той же версии не спорит
    o.b.asked(25, 3);
    assert!(o.b.has(AGAIN, Role::Button));
    assert_eq!(o.b.k.app.restart(), None, "пока не нажали — не перезапускаемся");
    o.b.press(AGAIN);
    assert_eq!(o.b.k.app.restart(), Some(o.exe.clone()), "запустить тот же файл: он уже новый");
}

/// Скачано 5 байт из 11, и сервер замолчал: видно, сколько уже есть.
fn the_button_says_how_much_is_loaded(jobs: &Jobs) {
    let o = offer("percent", jobs, b"new program", b"new program");
    *o.part.lock().unwrap() = Some(5);
    o.b.press(GO);
    o.until("доля видна", || o.b.has("Скачиваю… 45 %", Role::Button));
    o.b.press(HIDE);
}

fn a_failure_is_said_and_can_be_tried_again(jobs: &Jobs) {
    let o = offer("bad", jobs, b"new program", b"not the one");
    o.b.press(GO);
    o.until("сказано", || o.words().contains("не поставлена"));
    assert_eq!(o.words(), format!("Версия {NEW} не поставлена: скачанный файл не сошёлся с выпуском"));
    assert!(o.is_former() && o.b.has(GO, Role::Button) && o.b.has(SKIP, Role::Button));
    let log = std::fs::read_to_string(o.b.k.dir.join("errors.log")).unwrap_or_default();
    assert!(log.contains("Не обновиться: скачанный файл не сошёлся с выпуском"), "{log}");
    o.b.press(GO);
    o.until("ещё раз", || *o.downloads.lock().unwrap() == 2);
}

/// × и «Пропустить», пока качается, и выключенные обновления: файл не ставится.
fn leaving_the_strip_stops_the_download(jobs: &Jobs) {
    type Leave = fn(&Offer);
    let ways: [(&str, Leave); 3] =
        [("hide", |o| o.b.press(HIDE)), ("skip", |o| o.b.press(SKIP)), ("off", |o| o.b.change(|s| s.check_updates = false))];
    for (name, leave) in ways {
        let o = offer(&format!("stop-{name}"), jobs, b"new program", b"new program");
        o.hold.store(true, SeqCst);
        o.b.press(GO);
        o.until("файл попросили", || *o.downloads.lock().unwrap() > 0);
        let since = posted();
        leave(&o);
        o.b.no_strip(name);
        o.hold.store(false, SeqCst);
        wait_posted("поток кончил", since, 1, WAIT);
        run_jobs(jobs);
        o.b.no_strip(name);
        assert!(o.is_former(), "{name}: прежняя на месте");
        let log = std::fs::read_to_string(o.b.k.dir.join("errors.log")).unwrap_or_default();
        assert!(!log.contains("Не обновиться"), "{name}: остановили сами — это не сбой: {log}");
        assert!(!o.exe.with_file_name("TicketBoard.exe.new").exists(), "{name}: недокачанного нет");
    }
    // остановил человек: в отчёт о работе это не сбой (1.23.0)
    let last = ticketboard::diagnostics::tally().last.remove("обновление").unwrap();
    assert!(last.ok.is_some() && last.in_a_row == 0, "{last:?}");
}

/// Новая уже на месте, а полосу закрыли (или обновления выключали и включали): до перезапуска работает прежняя, и её файл — «….old» — Windows не
/// заменит. О следующей версии говорить рано.
fn a_version_in_place_waits_for_the_restart(jobs: &Jobs) {
    type Leave = fn(&Offer);
    let off_and_on: Leave = |o| {
        o.b.change(|s| s.check_updates = false);
        o.b.change(|s| s.check_updates = true);
    };
    for (name, leave, asked) in [("hide", (|o: &Offer| o.b.press(HIDE)) as Leave, 2), ("off-on", off_and_on, 2)] {
        let o = offer(&format!("ready-{name}"), jobs, b"new program", b"new program");
        o.b.press(GO);
        o.until("новая на месте", || o.b.has(AGAIN, Role::Button));
        leave(&o);
        o.b.no_strip(name);
        *o.version.lock().unwrap() = NEWER;
        let paths = |o: &Offer| o.b.gh.seen.lock().unwrap().iter().filter(|p| p.contains("latest")).count();
        let since = posted();
        o.until("спросили ещё раз", || {
            o.b.k.app.ask_updates_at(o.b.at(50));
            paths(&o) == asked
        });
        wait_posted("ответ пришёл", since, 1, WAIT);
        run_jobs(jobs);
        o.b.no_strip(name);
        assert_eq!(*o.downloads.lock().unwrap(), 1, "{name}");
    }
}

/// Пока качалось, Tab дошёл до «Пропустить»; скачалось — кнопка ушла вместе с фокусом, а клавиши снова слышит доска.
fn a_button_gone_from_under_the_focus_returns_the_keyboard(jobs: &Jobs) {
    let mut lost = Vec::new();
    // сколько раз нажать Tab, заранее не известно: где бы ни был фокус, глухим окно не остаётся
    for n in 1..60 {
        let o = offer(&format!("focus-{n}"), jobs, b"new program", b"new program");
        o.b.select_first();
        o.hold.store(true, SeqCst);
        o.b.press(GO);
        for _ in 0..n {
            o.b.k.key(Key::Tab);
        }
        // фокус на «Пропустить»: пробел её нажал бы — видно по такой же доске
        let on_skip = {
            let twin = offer(&format!("focus-twin-{n}"), jobs, b"new program", b"new program");
            twin.b.select_first();
            twin.hold.store(true, SeqCst);
            twin.b.press(GO);
            (0..n).for_each(|_| twin.b.k.key(Key::Tab));
            twin.b.k.key(Key::Space);
            let skipped = read_settings(&twin.b.k.dir).0.skipped_version == NEW;
            twin.hold.store(false, SeqCst);
            skipped
        };
        o.hold.store(false, SeqCst);
        o.until("новая на месте", || o.b.has(AGAIN, Role::Button));
        if on_skip {
            o.b.k.key(Key::DownArrow);
            if o.b.k.selected() != id(2) {
                lost.push(n);
            }
            assert!(lost.is_empty(), "после Tab ×{n} окно глухое");
            return;
        }
    }
    panic!("проверка сама: до «Пропустить» Tab не дошёл");
}

/// Файла в ответе нет — остаётся страница: так было до 1.22.0, и так будет у выпуска без суммы.
fn without_a_file_there_is_only_the_page(jobs: &Jobs) {
    let b = Board::usual("no-file", Latest::Version(NEW), jobs);
    b.asked(0, 1);
    b.strip(NEW);
    assert!(!b.has(GO, Role::Button));
    b.k.app.window.invoke_update_go();
    b.strip(NEW);
}

fn the_strip_with_all_its_words_fits_the_narrowest_window(jobs: &Jobs) {
    let o = offer("narrow-go", jobs, b"new program", b"not the one");
    o.b.k.size(960, 480);
    let w = &o.b.k.app.window;
    let fits = |o: &Offer, buttons: &[&str]| {
        let words = o.words();
        let mut parts = vec![look::place(w, &words, Role::Text)];
        parts.extend(buttons.iter().map(|name| look::place(w, name, Role::Button)));
        for (i, r) in parts.iter().enumerate() {
            assert!(r.x >= 0.0 && r.right() <= 960.0 && r.bottom() <= 480.0, "«{words}», часть {i} внутри окна: {r:?}");
            assert!(parts[i + 1..].iter().all(|other| !r.overlaps(other)), "«{words}»: части не налезают друг на друга");
        }
    };
    fits(&o, &[GO, WHATS_NEW, SKIP, HIDE]);
    o.b.press(GO);
    o.until("сказано", || o.words().contains("не поставлена"));
    fits(&o, &[GO, WHATS_NEW, SKIP, HIDE]);
}

#[test]
fn the_new_version_notice() {
    run_sections(&[
        ("новая версия — полоса", a_newer_version_shows_the_strip),
        ("раз в сутки", asks_once_a_day),
        ("не два вопроса сразу", never_two_questions_at_a_time),
        ("нет новости — тихо", no_news_is_silent),
        ("сбой — строка в errors.log", a_failure_is_one_log_line_and_no_strip),
        ("выключено и личный режим", does_not_ask_when_not_allowed),
        ("доска только для чтения", a_read_only_board_does_not_ask),
        ("только ask_updates", only_ask_updates_goes_to_github),
        ("«Что нового»", whats_new_opens_the_release_page),
        ("×", the_cross_hides_until_the_next_start),
        ("× и перезапуск", the_cross_is_forgotten_after_a_restart),
        ("«Пропустить эту версию»", skip_is_written_at_once),
        ("пропуск и перезапуск", a_skipped_version_stays_skipped_after_a_restart),
        ("выключение убирает полосу", switching_off_removes_the_strip_and_on_asks_again),
        ("ответ после выключения", an_answer_after_switching_off_is_dropped),
        ("выключение окном настроек", the_settings_window_switches_the_strip_off),
        ("фокус не забирает", the_strip_does_not_take_the_focus),
        ("клавиатура", the_buttons_work_from_the_keyboard),
        ("полоса ушла из-под фокуса", a_focused_strip_removed_by_settings_returns_the_keyboard),
        ("карточки не двигаются", cards_do_not_move),
        ("узкое окно", the_strip_fits_the_narrowest_window),
        ("«Обновить»", the_button_puts_the_new_version_in_place),
        ("сколько скачано", the_button_says_how_much_is_loaded),
        ("не вышло", a_failure_is_said_and_can_be_tried_again),
        ("полосу убрали, пока качается", leaving_the_strip_stops_the_download),
        ("на месте и ждёт перезапуска", a_version_in_place_waits_for_the_restart),
        ("кнопка ушла из-под фокуса", a_button_gone_from_under_the_focus_returns_the_keyboard),
        ("файла нет", without_a_file_there_is_only_the_page),
        ("«Обновить» в узком окне", the_strip_with_all_its_words_fits_the_narrowest_window),
    ]);
}

/// `main.rs` зовёт вопрос минутным таймером, а боевой адрес — GitHub: запустить это проверкой нельзя, смотрим исходники.
#[test]
fn the_program_asks_github_from_its_minute_timer() {
    assert!(include_str!("../src/main.rs").contains("ask_updates()"), "main.rs спрашивает о новой версии");
    let app = concat!(include_str!("../src/app.rs"), include_str!("../src/app/update.rs"));
    assert!(app.contains("\"https://api.github.com\""), "боевой адрес — https://api.github.com");
}
