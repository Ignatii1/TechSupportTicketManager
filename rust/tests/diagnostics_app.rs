//! Диагностика на деле (1.23.0, docs/HISTORY.md «1.23.0»): окно и заход базы считаются сами, отчёт ложится в базу, когда пора, и не ложится, когда
//! нельзя. Правила счёта и слова — `diagnostics.rs`. Счёт у процесса один, и платформа Slint тоже — проверка одна, разделы по порядку.

mod common;
#[path = "common/board_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::base::{self, Env};
use common::serve_paths;
use common::window::Jobs;
use kit::run_sections;
use slint::ComponentHandle;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;
use ticketboard::app::work::{At, Job, crash_next};
use ticketboard::autoexport::{AutoExport, OpenWork};
use ticketboard::diagnostics::report::REPORT_FILE;
use ticketboard::diagnostics::{self, FILE, Last, Tally, Use, VERSION};
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;
use ticketboard::journal;
use ticketboard::settings::Settings;

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tb-rs-diagnosis-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn last(name: &str) -> Last {
    diagnostics::tally().last.get(name).cloned().unwrap_or_default()
}

/// Сколько раз за сегодня.
fn used(what: Use) -> u32 {
    diagnostics::tally().days.values().filter_map(|day| day.used.get(what.name())).sum()
}

fn runs(name: &str) -> (u32, u32, u32) {
    let tally = diagnostics::tally();
    let works = tally.days.values().filter_map(|day| day.works.get(name));
    works.fold((0, 0, 0), |sum, w| (sum.0 + w.runs, sum.1 + w.failed, sum.2 + w.crashed))
}

const SYNC: &str = "обновление карточки";
const SERVER: &str = "Запросы к Интрасервису";

// ---------- окно ----------

fn works_of_the_window_are_counted(jobs: &Jobs) {
    let e = base::open("works", jobs, true, true);
    diagnostics::start(&e.dir);
    e.open_card(70114);
    let quiet = runs("тихое чтение карточки");
    assert!(quiet.0 >= 1 && quiet.1 == 0, "{quiet:?}");
    let synced = |n: u32| e.wait("карточка перечитана", || runs(SYNC).0 == n);
    e.app.window.invoke_sync();
    synced(1);
    assert_eq!((runs(SYNC), last(SYNC).in_a_row), ((1, 0, 0), 0));
    let (asked, failed, _) = runs(SERVER);
    assert!(asked >= 3 && failed == 0, "{asked} {failed}");
    // базы на компьютере нет — это не сбой, а есть, да не читается — сбой
    const SIMILAR: &str = "похожие заявки";
    ticketboard::clock::advance(Duration::from_millis(1));
    e.wait("базу поискали", || runs(SIMILAR).0 >= 1);
    assert_eq!((runs(SIMILAR).1, e.base().exists()), (0, false));
    fs::create_dir_all(e.base().join("tickets.csv")).unwrap();
    e.open_card(70115);
    e.wait("таблица не прочиталась", || runs(SIMILAR).1 == 1);
    fs::remove_dir_all(e.base()).unwrap();
    e.open_card(70114);

    // сервер ответил отказом — беда сервера, а не программы
    e.wait("карточка свободна", || !e.app.window.get_syncing());
    e.world.card_fails.store(true, SeqCst);
    e.app.window.invoke_sync();
    synced(2);
    assert_eq!((runs(SYNC), last(SYNC).why.as_str()), ((2, 1, 0), "ошибка сервера (HTTP 500)"), "отказ — в счёт работы");
    assert!(runs(SERVER).1 >= 1 && last(SERVER).why.contains("500"), "{:?}", last(SERVER));
    e.world.card_fails.store(false, SeqCst);

    // заявки нет — ответ о заявке, а не о сервере
    e.wait("карточка свободна", || !e.app.window.get_syncing());
    let failed = runs(SERVER).1;
    let client = Client::new(&e.url, "me", "p", Duration::from_secs(10));
    assert!(client.get_task(1).is_err());
    assert_eq!(runs(SERVER).1, failed);

    crash_next(Job::SyncCard, At::Start);
    e.app.window.invoke_sync();
    synced(3);
    assert_eq!(runs(SYNC), (3, 2, 1));
    assert!(last(SYNC).why.contains("сбой программы"), "{:?}", last(SYNC));
    assert!(diagnostics::tally().problems.is_empty(), "обработчик паники здесь не стоит — и в журнале ничего");
}

/// Каждая работа говорит, вышла ли она; заявки нет — это ответ, а не отказ.
fn a_refusal_is_counted_where_it_happened(jobs: &Jobs) {
    let e = base::open("refusals", jobs, true, true);
    diagnostics::start(&e.dir);
    let w = &e.app.window;
    e.open_card(70114);
    let quiet = |failed| (runs("тихое чтение карточки").1, last("тихое чтение карточки").in_a_row) == (failed, failed.min(1));
    assert!(quiet(0));
    e.world.life_fails.store(true, SeqCst);
    w.invoke_refresh_comments();
    e.wait("переписка не прочитана", || runs("переписка").1 == 1);
    e.world.life_fails.store(false, SeqCst);
    e.world.card_fails.store(true, SeqCst);
    w.invoke_refresh_all();
    e.wait("F5 не вышло", || runs("обновление по F5").1 == 1);
    w.invoke_import_mine();
    e.wait("импорт не вышел", || runs("импорт моих заявок").1 == 1);
    let (_, failed, _) = runs("заявка в базу знаний");
    w.invoke_export_to_base();
    e.wait("выгрузка не вышла", || runs("заявка в базу знаний").1 == failed + 1);
    e.world.card_fails.store(false, SeqCst);
    // занято другой выгрузкой — не сбой, и удача — не сбой
    let counted = |n: u32| e.wait("выгрузка ответила", || runs("заявка в базу знаний").0 == n);
    let mut other = e.hold_the_turn();
    w.invoke_export_to_base();
    counted(2);
    other.release();
    w.invoke_export_to_base();
    counted(3);
    assert_eq!(runs("заявка в базу знаний"), (3, failed + 1, 0), "{:?}", last("заявка в базу знаний"));
    w.invoke_ask_base();
    e.wait("запрос готов", || runs("запрос к базе знаний").0 == 1);
    assert_eq!(runs("запрос к базе знаний").1, 0);
    // нажали снова, и вышло
    w.invoke_refresh_comments();
    e.wait("переписка прочитана", || last("переписка").ok.is_some());
    assert_eq!((runs("переписка"), last("переписка").in_a_row), ((2, 1, 0), 0));
    // набрали номер, которого нет
    e.app.capture.invoke_edited("#999999".into());
    e.wait("названия нет", || runs("название заявки").0 == 1);
    assert_eq!(runs("название заявки"), (1, 0, 0), "такой заявки нет — это ответ");
}

fn what_is_used_is_counted(jobs: &Jobs) {
    let e = base::open("used", jobs, true, true);
    diagnostics::start(&e.dir);
    let w = &e.app.window;
    e.open_card(70114);
    w.invoke_open_palette();
    w.invoke_open_palette(); // закрыть — не в счёт
    e.app.show_capture();
    w.invoke_open_settings();
    w.invoke_open_settings(); // открытое — вперёд, не в счёт
    w.invoke_open_centre();
    w.invoke_open_search();
    w.invoke_move_to(2);
    w.invoke_toggle_by_turn();
    w.invoke_toggle_by_turn(); // обратно — не в счёт
    w.invoke_add_note("слова".into());
    let count = |what: Use| used(what);
    let seen = [Use::Palette, Use::Capture, Use::Settings, Use::Centre, Use::Finder, Use::Moved, Use::ByTurn, Use::Note].map(count);
    assert_eq!(seen, [1; 8]);
    assert_eq!(used(Use::PutOff) + used(Use::HandTurn) + used(Use::Reply), 0);
    let turn = w.global::<ticketboard::CardTurn>();
    turn.invoke_name(true);
    let tomorrow = ticketboard::board::now() + chrono::TimeDelta::days(1);
    assert_eq!(turn.invoke_put_off(tomorrow.format("%d.%m.%Y").to_string().into()), "");
    assert_eq!((used(Use::HandTurn), used(Use::PutOff)), (1, 1));
    let _ = e.app.settings.hide();
    let _ = e.app.centre.hide();
    let _ = e.app.finder.hide();
}

fn a_report_by_the_button_has_no_secrets(jobs: &Jobs) {
    let e = base::open("copy", jobs, true, true);
    diagnostics::start(&e.dir);
    e.open_card(70114);
    let s = &e.app.settings;
    e.app.window.invoke_open_settings();
    assert_eq!(s.get_diagnosis(), "За неделю всё в порядке");
    assert!(s.get_diagnostics_report(), "по умолчанию отчёт в базу кладётся");
    // беда со словами, которым в отчёте не место
    let why = format!("{} {}: Заявка с номером, Петрова — пароль: Zq81xk", e.url, e.dir.display());
    diagnostics::done("Автовыгрузка", Duration::ZERO, Err(&format!("сервер недоступен: {why}")));
    journal::append(&e.dir, &format!("Автовыгрузка: {why}"));
    s.invoke_copy_report();
    assert!(s.get_diagnosis_copied().starts_with("Скопирован"), "{}", s.get_diagnosis_copied());
    let report = e.last();
    assert!(report.starts_with("# TicketBoard о себе\n"), "{report}");
    for fact in [
        "**Система:** ",
        "**Экран:** масштаб 100 %",
        "**Цифры:** TicketBoard ",
        "**Доска:** Входящие 0, В работе 4, Ждёт ответа 0, Готово 0",
    ] {
        assert!(report.contains(fact), "нет «{fact}»:\n{report}");
    }
    assert!(report.contains("закрытые в базу: нет; открытые в базу: да; вложения: моих заявок;"), "{report}");
    let (host, title) = (e.url.trim_start_matches("http://"), "Заявка с номером");
    let here = e.dir.file_name().unwrap().to_string_lossy().into_owned();
    let secret = [host.trim_end_matches('/'), title, "Другая заявка", "AQAA", "Петрова", "Zq81xk", "70114", here.as_str()];
    assert!(report.contains("| сервер недоступен … |") || report.contains(": сервер недоступен …"), "{report}");
    assert_eq!(secret.iter().filter(|s| report.contains(**s)).collect::<Vec<_>>(), Vec::<&&str>::new(), "{report}");
    e.clip_free.set(false);
    s.invoke_copy_report();
    assert!(s.get_diagnosis_copied().starts_with("Буфер обмена занят"), "{}", s.get_diagnosis_copied());

    // открыли снова — прежнее «Скопирован» забыто, а беда видна
    let _ = s.hide();
    diagnostics::done("Автовыгрузка", Duration::ZERO, Ok(()));
    diagnostics::done("Отправка в GitHub", Duration::ZERO, Err("нет доступа"));
    e.app.window.invoke_open_settings();
    assert!(s.get_diagnosis().starts_with("«Отправка в GitHub» — не выходит 1 раз подряд"), "{}", s.get_diagnosis());
    assert_eq!(s.get_diagnosis_copied(), "");
    let _ = s.hide();
}

// ---------- заход ----------

struct Pass {
    dir: PathBuf,
    export: AutoExport,
    client: Client,
    stop: AtomicBool,
}

impl Pass {
    /// Сервер лежит: ничего от него не добиться.
    fn new(tag: &str, journal: bool, change: impl FnOnce(&mut Settings)) -> Pass {
        let dir = folder(tag);
        let (url, _) = serve_paths(|_| common::Reply::new(503, "text/plain", ""));
        let mut settings = Settings { auto_sync_minutes: 15, knowledge_git_push: false, ..Settings::default() };
        change(&mut settings);
        let export = AutoExport::new(&settings, &dir, journal.then(|| dir.clone()));
        Pass { dir, export, client: Client::new(&url, "me", "p", Duration::from_secs(5)), stop: AtomicBool::new(false) }
    }

    fn report(&self) -> PathBuf {
        self.dir.join("knowledge").join(REPORT_FILE)
    }

    fn run(&mut self) {
        let options = Options { turn: Turn::private(), vanish_wait: Duration::ZERO, retry_delays: Vec::new(), ..Options::default() };
        let now = ticketboard::board::now();
        self.export.pass(&self.client, now, &self.stop, &options);
        self.export.open_pass(&self.client, &OpenWork::default(), now, &self.stop, &options);
    }
}

fn the_report_goes_to_the_base_even_when_the_server_is_down(_: &Jobs) {
    let mut p = Pass::new("down", true, |_| {});
    diagnostics::start(&p.dir);
    p.run();
    let report = fs::read_to_string(p.report()).unwrap();
    assert!(report.contains("| База: открытые заявки | 1 | 1 | 0 |"), "{report}");
    assert_eq!(runs("База: текст снимков и писем"), (1, 0, 0), "снимки уже на диске: сервер им не нужен");
    assert!(report.contains("- «База: открытые заявки» — не выходит 1 раз подряд"), "{report}");
    // пока нового нет, файл не трогают: каждая запись — коммит
    fs::write(p.report(), "нетронут").unwrap();
    p.run();
    assert_eq!(fs::read_to_string(p.report()).unwrap(), "нетронут");
    diagnostics::crashed("Поиск", Duration::ZERO, "сбой");
    p.run();
    assert!(fs::read_to_string(p.report()).unwrap().contains("Работа «Поиск» упала 1 раз"), "новая беда — новый отчёт");
    fs::remove_dir_all(&p.dir).unwrap();
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Отчёт ложится до отправки: уходит тем же заходом, каким записан.
fn the_report_is_pushed_by_the_same_pass(_: &Jobs) {
    let mut p = Pass::new("push", true, |s| s.knowledge_git_push = true);
    let kb = p.dir.join("knowledge");
    git(&p.dir, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
    git(&p.dir, &["clone", "-q", "remote.git", "knowledge"]);
    for (name, value) in [("user.name", "Т"), ("user.email", "t@example.org")] {
        git(&kb, &["config", name, value]);
    }
    fs::write(kb.join("первый.txt"), "1").unwrap();
    git(&kb, &["add", "-A"]);
    git(&kb, &["commit", "-qm", "первый"]);
    git(&kb, &["push", "-q", "origin", "HEAD:main"]);
    diagnostics::start(&p.dir);
    p.run();
    assert!(git(&p.dir.join("remote.git"), &["ls-tree", "--name-only", "main"]).lines().any(|name| name == REPORT_FILE));
    assert_eq!((runs("База: отправка в GitHub"), runs("База: открытые заявки").1), ((1, 0, 0), 1));
    fs::remove_dir_all(&p.dir).unwrap();
}

/// Остановленный заход о себе не говорит: ни «вышло», ни «не вышло».
fn a_stopped_pass_says_nothing_of_itself(_: &Jobs) {
    let mut p = Pass::new("cut", true, |s| s.auto_export_closed = true);
    diagnostics::start(&p.dir);
    p.stop.store(true, SeqCst);
    p.run();
    let works = diagnostics::tally().last;
    assert!(!works.keys().any(|name| name.starts_with("База: ")), "{works:?}");
    fs::remove_dir_all(&p.dir).unwrap();
}

fn only_closed_tickets_go_to_the_base_and_the_report_with_them(_: &Jobs) {
    let mut p = Pass::new("closed", true, |s| (s.auto_export_closed, s.knowledge_open_tickets) = (true, false));
    diagnostics::start(&p.dir);
    p.run();
    let report = fs::read_to_string(p.report()).unwrap();
    assert!(report.contains("| База: закрытые заявки | 1 | 1 | 0 |"), "{report}");
    assert!(!report.contains("База: открытые заявки"), "{report}");
    fs::remove_dir_all(&p.dir).unwrap();
}

fn there_is_no_report_when_it_is_not_wanted(_: &Jobs) {
    let run = |tag: &str, journal: bool, ready: bool, change: fn(&mut Settings)| {
        let mut p = Pass::new(tag, journal, change);
        fs::create_dir_all(p.dir.join("knowledge")).unwrap();
        if ready {
            diagnostics::start(&p.dir);
        } else {
            diagnostics::forget();
        }
        p.run();
        let there = p.report().exists();
        let _ = fs::remove_dir_all(&p.dir);
        there
    };
    assert!(run("on", true, true, |_| {}), "проверка меряет: обычно отчёт есть");
    assert!(!run("off", true, true, |s| s.diagnostics_report = false), "выключено в настройках");
    assert!(!run("readonly", false, true, |_| {}), "доска только для чтения");
    assert!(!run("foreign", true, false, |_| {}), "счёт не начат: доска чужая");
    assert!(!run("no base", true, true, |s| (s.knowledge_open_tickets, s.auto_export_closed) = (false, false)), "в базу не пишут");
    assert!(!run("never", true, true, |s| s.auto_sync_minutes = 0), "заходов нет");
    let mut p = Pass::new("stopped", true, |_| {});
    fs::create_dir_all(p.dir.join("knowledge")).unwrap();
    diagnostics::start(&p.dir);
    p.stop.store(true, SeqCst);
    p.run();
    assert!(!p.report().exists(), "заход остановили");
    fs::remove_dir_all(&p.dir).unwrap();
}

// ---------- файл счёта и журнал ----------

fn what_is_counted_lives_from_start_to_start(_: &Jobs) {
    let dir = folder("file");
    diagnostics::forget();
    diagnostics::save();
    assert!(!dir.join(FILE).exists());
    // журнал сказал о беде раньше, чем счёт начался
    journal::append(&dir, "Автовыгрузка: диск полон");
    diagnostics::start(&dir);
    let problems = |dir: &Path| Tally::read(dir).0.problems.iter().map(|p| (p.words.clone(), p.count)).collect::<Vec<_>>();
    assert_eq!(problems(&dir), [("Автовыгрузка: диск полон".to_string(), 1)]);
    assert!(Tally::read(&dir).0.running.is_some());
    diagnostics::used(Use::Note);
    assert_eq!(Tally::read(&dir).0.days.values().next().unwrap().used.len(), 0, "пишется не на каждое нажатие");
    diagnostics::stop();
    let (left, _) = Tally::read(&dir);
    assert_eq!((left.running, left.days.values().next().unwrap().used["заметка"]), (None, 1));

    // второй запуск помнит первый; третий видит, что второй оборвался
    diagnostics::start(&dir);
    diagnostics::start(&dir);
    let day = Tally::read(&dir).0.days.into_values().next().unwrap();
    assert_eq!((day.starts, day.torn, day.version.as_str()), (3, 1, VERSION));
    assert_eq!(problems(&dir), [("Автовыгрузка: диск полон".to_string(), 1)]);

    // испорченный — отложен, счёт начат заново
    fs::write(dir.join(FILE), "не json").unwrap();
    diagnostics::forget();
    diagnostics::start(&dir);
    assert_eq!(fs::read_to_string(dir.join(format!("{FILE}.corrupt"))).unwrap(), "не json");
    assert_eq!(Tally::read(&dir).0.days.values().next().unwrap().starts, 1);

    // файл не пишется (на его месте папка): посчитанное остаётся и запишется, когда место освободится
    fs::remove_file(dir.join(FILE)).unwrap();
    fs::create_dir_all(dir.join(FILE).join("занято")).unwrap();
    diagnostics::used(Use::Note);
    let began = std::time::Instant::now();
    diagnostics::save();
    assert!(began.elapsed() < Duration::from_millis(300), "зовёт и поток окна: ждать повторов нельзя");
    fs::remove_dir_all(dir.join(FILE)).unwrap();
    diagnostics::save();
    assert_eq!(Tally::read(&dir).0.days.values().next().unwrap().used["заметка"], 1);
    fs::remove_dir_all(&dir).unwrap();
}

fn a_big_journal_is_put_aside_once(_: &Jobs) {
    let dir = folder("journal");
    journal::rotate(&dir);
    let (file, old) = (dir.join(journal::FILE), dir.join(journal::OLD_FILE));
    fs::write(&file, vec![b'x'; 1_000_000]).unwrap();
    journal::rotate(&dir);
    assert!(file.exists() && !old.exists(), "ровно миллион — ещё не много");
    fs::write(&old, "прежний").unwrap();
    fs::write(&file, vec![b'x'; 1_000_001]).unwrap();
    journal::rotate(&dir);
    assert!(!file.exists() && fs::metadata(&old).unwrap().len() == 1_000_001);
    fs::remove_dir_all(&dir).unwrap();
}

fn a_window_that_does_not_answer_is_noticed(jobs: &Jobs) {
    let e: Env = base::open("stall", jobs, true, false);
    diagnostics::start(&e.dir);
    let stalls = || diagnostics::tally().days.values().map(|day| day.stalls).sum::<u32>();
    let every = Duration::from_secs(2);
    diagnostics::look(every);
    for (secs, seen) in [(2, 0), (10, 1), (3, 1)] {
        ticketboard::clock::advance(Duration::from_secs(secs));
        diagnostics::look(every);
        assert_eq!(stalls(), seen, "через {secs} с");
    }
    e.app.look();
    assert!(diagnostics::tally().days.values().all(|day| day.most_memory > 1_000_000));
    // раз в минуту: что сейчас — в отчёт, что посчитано — на диск
    diagnostics::used(Use::Note);
    assert!(!diagnostics::report().0.contains("**Доска:**"));
    e.app.note_facts();
    assert!(diagnostics::report().0.contains("**Доска:** Входящие 0"));
    assert!(Tally::read(&e.dir).0.days.values().any(|day| day.used.contains_key("заметка")));
    // память меряется каждые две секунды: на диск — только когда её стало больше, чем за весь день
    let most = || Tally::read(&e.dir).0.days.values().map(|day| day.most_memory).max().unwrap_or_default();
    diagnostics::memory(9_000_000_000_000);
    diagnostics::save();
    assert_eq!(most(), 9_000_000_000_000);
    fs::write(e.dir.join(FILE), "{}").unwrap();
    diagnostics::memory(1);
    diagnostics::save();
    assert_eq!(most(), 0, "меньшая — не новость: файл не переписан");
    // не новость и не повод забыть о новости, что ещё не записана
    diagnostics::shown(Duration::from_millis(1_500));
    diagnostics::memory(1);
    diagnostics::save();
    assert!(Tally::read(&e.dir).0.days.values().any(|day| day.slowest_start_ms == 1_500 && day.most_memory > 1_000_000));
}

#[test]
fn the_program_reports_about_itself() {
    run_sections(&[
        ("работы окна", works_of_the_window_are_counted),
        ("отказы", a_refusal_is_counted_where_it_happened),
        ("чем пользуются", what_is_used_is_counted),
        ("отчёт по кнопке", a_report_by_the_button_has_no_secrets),
        ("сервер лежит", the_report_goes_to_the_base_even_when_the_server_is_down),
        ("отправка", the_report_is_pushed_by_the_same_pass),
        ("заход остановлен", a_stopped_pass_says_nothing_of_itself),
        ("одни закрытые", only_closed_tickets_go_to_the_base_and_the_report_with_them),
        ("отчёта не хотят", there_is_no_report_when_it_is_not_wanted),
        ("от запуска к запуску", what_is_counted_lives_from_start_to_start),
        ("большой журнал", a_big_journal_is_put_aside_once),
        ("окно молчит", a_window_that_does_not_answer_is_noticed),
    ]);
}
