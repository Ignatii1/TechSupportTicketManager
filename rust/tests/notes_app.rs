//! Заметка карточки доходит до файла заявки сама (1.13.0, карточка К2; docs/HISTORY.md, проверки 14 и 17): через пять секунд после
//! последней правки заметок окно начинает заход; где заходу нельзя или не о чем — не начинает; кнопка «В базу знаний» и окно поиска
//! раздел не теряют. Сервер поддельный (`finder_world.rs`), окно без экрана: сценарии под `catch_unwind`, у каждого своя программа.
//!
//! Часы окна — свои: стоят, пока проверка их не передвинет (`pass_time`), — пять секунд проходят сразу и ровно, а «ничего не
//! началось» видно по запросам и состоянию, а не по паузе.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Headless, Jobs};
use kit::{Setup, apply, boot, card, reopen};
use serde_json::json;
use slint::Model;
use slint::platform::{Clipboard, EventLoopProxy, Platform, WindowAdapter};
use std::cell::RefCell;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant, SystemTime};
use ticketboard::export::AttachmentScope;
use ticketboard::settings::Settings;
use world::{Env, Row, card_key, row};

// ---------- часы ----------

/// Сколько прошло на часах окна, мс.
static CLOCK: AtomicU64 = AtomicU64::new(1_000);

/// Окно без экрана (`window.rs`), но с часами проверки.
struct Clocked(Headless);

impl Platform for Clocked {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        self.0.create_window_adapter()
    }
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(CLOCK.load(SeqCst))
    }
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        self.0.new_event_loop_proxy()
    }
    fn set_clipboard_text(&self, text: &str, which: Clipboard) {
        self.0.set_clipboard_text(text, which);
    }
    fn clipboard_text(&self, which: Clipboard) -> Option<String> {
        self.0.clipboard_text(which)
    }
}

/// Передвинуть часы окна: таймеры, чей срок вышел, срабатывают здесь же.
fn pass_time(ms: u64) {
    CLOCK.fetch_add(ms, SeqCst);
    slint::platform::update_timers_and_animations();
}

/// Через столько после последней правки заметок начинается заход.
const PAUSE: u64 = 5_000;
const HOUR: u64 = 3_600_000;

// ---------- доска и заход ----------

fn board(name: &str, jobs: &Jobs, tickets: &[i32]) -> Env {
    let e = boot(name, jobs, Setup { cards: tickets.iter().map(|&n| card(n, "InProgress")).collect(), ..Setup::default() });
    quiet_panel(&e);
    e
}

/// Панель карточек сама ничего не читает: запросы — только захода.
fn quiet_panel(e: &Env) {
    e.app.use_panel_pause(Duration::from_secs(1_000_000));
}

fn select(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
}

/// Сохранить настройки, когда ни одна карточка не выбрана: переписку выбранной окно тут же перечитывает, и её запрос не отличить от захода.
fn settle(e: &Env, change: fn(&mut Settings)) {
    e.app.window.invoke_select("".into());
    apply(e, change);
}

fn note(e: &Env, n: i32, text: &str) {
    let before = {
        select(e, n);
        e.app.window.get_notes().row_count()
    };
    e.app.window.invoke_add_note(text.into());
    assert_eq!(e.app.window.get_notes().row_count(), before + 1, "проверка сама: заметка на карточке #{n}");
}

/// Удалить верхнюю (последнюю) заметку карточки.
fn unnote(e: &Env, n: i32) {
    select(e, n);
    let id = e.app.window.get_notes().row_data(0).expect("заметка есть").id;
    e.app.window.invoke_delete_note(id);
}

/// Заход (и автообновление перед ним) кончился, и окно разобрало, что он прислал.
#[track_caller]
fn landed(e: &Env) {
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    e.wait("присланное разобрано", || true);
}

/// Начинается ли заход, когда проходит столько времени: идёт — видно сразу, успел кончиться — видно по запросам.
fn begins(e: &Env, ms: u64) -> bool {
    e.fence();
    let before = e.paths().len();
    pass_time(ms);
    let running = e.app.auto_export_running() || e.app.auto_sync_running();
    e.fence();
    let asked = e.paths().split_off(before);
    if running || !asked.is_empty() {
        eprintln!("прошло {ms} мс: заход идёт — {running}, спрошено {asked:?}"); // упавшей проверке — что именно началось
    }
    running || !asked.is_empty()
}

#[track_caller]
fn starts(e: &Env, ms: u64, what: &str) {
    assert!(begins(e, ms), "{what}: заход начинается");
    landed(e);
}

#[track_caller]
fn stays(e: &Env, ms: u64, what: &str) {
    assert!(!begins(e, ms), "{what}: заход не начинается");
}

fn path(e: &Env, n: i32) -> Option<PathBuf> {
    let months = fs::read_dir(e.base.join("tickets")).into_iter().flatten().flatten();
    let files = months.flat_map(|m| fs::read_dir(m.path()).into_iter().flatten().flatten());
    files.map(|f| f.path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with(&format!("{n} — ")))
}

fn text(e: &Env, n: i32) -> String {
    path(e, n).map_or("(файла нет)".into(), |p| fs::read_to_string(p).unwrap())
}

/// Тексты заметок в файле заявки, старые первыми; None — раздела нет.
fn notes_in(e: &Env, n: i32) -> Option<Vec<String>> {
    let text = text(e, n);
    let (_, rest) = text.split_once("\n## Мои заметки\n")?;
    let (section, _) = rest.split_once("\n## Переписка\n").expect("раздел — перед перепиской");
    let mut notes = section.split("\n### ");
    notes.next();
    Some(notes.map(|note| note.split_once('\n').map_or("", |(_, words)| words).trim().to_string()).collect())
}

fn some(notes: &[&str]) -> Option<Vec<String>> {
    Some(notes.iter().map(|n| n.to_string()).collect())
}

fn long_ago() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
}

fn age(e: &Env, n: i32) {
    fs::OpenOptions::new().write(true).open(path(e, n).unwrap()).unwrap().set_modified(long_ago()).unwrap();
}

fn rewritten(e: &Env, n: i32) -> bool {
    fs::metadata(path(e, n).unwrap()).unwrap().modified().unwrap() != long_ago()
}

/// Заявка на сервере стала другой: новое название и `Changed`.
fn rename(e: &Env, n: i32, name: &str) {
    let mut rows = e.world.cards.lock().unwrap();
    rows.iter_mut()
        .filter(|r| r.id == n)
        .for_each(|r| *r = Row { name: name.into(), changed: "2026-10-15T12:00:00+03:00".into(), ..r.clone() });
}

// ---------- 17. заход сам ----------

fn a_pass_starts_five_seconds_after_the_last_edit_of_the_notes(jobs: &Jobs) {
    let e = board("na-after", jobs, &[901, 902]);
    note(&e, 901, "позвонить");
    stays(&e, PAUSE - 1, "пять секунд не прошли");
    note(&e, 901, "перезвонила");
    stays(&e, PAUSE - 1, "вторая заметка: пять секунд — с неё");
    starts(&e, 1, "пять секунд после последней");
    assert_eq!(notes_in(&e, 901), some(&["позвонить", "перезвонила"]), "обе в файле заявки, старая первой");
    assert!(path(&e, 902).is_some() && notes_in(&e, 902).is_none(), "у заявки без заметок раздела нет");
    let open = fs::read_to_string(e.base.join("OPEN.md")).unwrap_or_default();
    assert!(open.lines().any(|l| l.starts_with("  - заметка ") && l.ends_with("«перезвонила»")), "последняя — в OPEN.md:\n{open}");
    stays(&e, HOUR, "заход был — второго нет");

    unnote(&e, 901);
    stays(&e, PAUSE - 1, "удалили: пять секунд не прошли");
    starts(&e, 1, "удалили — пять секунд");
    assert_eq!(notes_in(&e, 901), some(&["позвонить"]));
    unnote(&e, 901);
    starts(&e, PAUSE, "удалили последнюю");
    assert_eq!(notes_in(&e, 901), None, "и раздела больше нет");
    stays(&e, HOUR, "больше незачем");
}

fn a_running_pass_is_waited_for(jobs: &Jobs) {
    let e = board("na-busy", jobs, &[901, 902]);
    let held = "/api/task/902?";
    e.world.holds.lock().unwrap().push(held.into());
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    e.wait("заход дошёл до карточки, что держит сервер", || e.count(held) > 0);
    note(&e, 901, "позвонить");
    let asked = e.paths().len();
    for _ in 0..3 {
        pass_time(PAUSE);
        e.fence();
        assert!(e.app.auto_export_running() && e.paths().len() == asked, "идёт тот же заход, второй рядом не начат");
    }
    e.world.holds.lock().unwrap().clear();
    landed(&e);
    assert_eq!(notes_in(&e, 901), None, "проверка сама: заход начат до заметки и о ней не знает");
    stays(&e, PAUSE - 1, "следующая попытка — через пять секунд после прежней");
    starts(&e, 1, "заход кончился — попытка удалась");
    assert_eq!(notes_in(&e, 901), some(&["позвонить"]));
    stays(&e, HOUR, "начался — попыток больше нет");
}

fn nothing_starts_where_the_pass_may_not_run(jobs: &Jobs) {
    type Change = fn(&mut Settings);
    let rows: [(&str, Change, Change); 3] = [
        // закрытые выгружаются, и заход сам по себе может идти, — но не ради заметок
        (
            "открытые заявки в базу не идут",
            |s| (s.knowledge_open_tickets, s.auto_export_closed) = (false, true),
            |s| (s.knowledge_open_tickets, s.auto_export_closed) = (true, false),
        ),
        ("автообновление выключено", |s| s.auto_sync_minutes = 0, |s| s.auto_sync_minutes = 15),
        ("Интрасервис выключен", |s| s.use_intraservice = false, |s| s.use_intraservice = true),
    ];
    let e = board("na-off", jobs, &[901]);
    let mut wrong = Vec::new();
    let mut count = 0;
    for (what, off, on) in rows {
        settle(&e, off);
        note(&e, 901, what);
        count += 1;
        if begins(&e, PAUSE) || begins(&e, HOUR) {
            wrong.push(format!("{what}: заход начался"));
            landed(&e);
        }
        settle(&e, on);
        note(&e, 901, "включили");
        count += 1;
        // та же доска, где заход можно, — иначе «не начался» ничего не доказывает
        if !begins(&e, PAUSE) {
            wrong.push(format!("{what}: включили — и заход не начался"));
        }
        landed(&e);
        let got = notes_in(&e, 901).map_or(0, |n| n.len());
        if got != count {
            wrong.push(format!("{what}: включили — в файле заметок {got} из {count}"));
        }
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

fn nothing_starts_without_a_note_for_a_ticket(jobs: &Jobs) {
    let own = json!({"Id": card_key(1), "Title": "Своя", "Status": "InProgress"});
    let mut e = boot("na-own", jobs, Setup { cards: vec![card(901, "InProgress"), own], ..Setup::default() });
    quiet_panel(&e);
    note(&e, 1, "купить картридж");
    stays(&e, HOUR, "карточка без номера");
    unnote(&e, 1);
    stays(&e, HOUR, "и удаление её заметки");
    select(&e, 901);
    e.app.window.invoke_add_note("  \n ".into());
    stays(&e, HOUR, "пустая заметка");
    e.app.window.invoke_edit_title("Другое".into());
    e.app.window.invoke_set_priority(0);
    stays(&e, HOUR, "другие правки карточки");
    // доска только для чтения: заметки в ней не пишутся, и базу она не трогает
    e.app.save_now();
    reopen(&mut e, false);
    quiet_panel(&e);
    select(&e, 901);
    e.app.window.invoke_add_note("мимо".into());
    stays(&e, HOUR, "только для чтения");
    reopen(&mut e, true);
    quiet_panel(&e);
    note(&e, 901, "позвонить");
    starts(&e, PAUSE, "а заметка заявки");
    assert_eq!(notes_in(&e, 901), some(&["позвонить"]));
}

// ---------- 15. любой заход несёт заметки ----------

fn any_pass_carries_the_notes_of_every_card(jobs: &Jobs) {
    let e = board("na-any", jobs, &[901, 902, 903]);
    assert!(e.app.auto_export_now());
    landed(&e);
    assert!([901, 902, 903].iter().all(|&n| path(&e, n).is_some() && notes_in(&e, n).is_none()), "заметок нет ни у кого — и разделов");
    [901, 902, 903].iter().for_each(|&n| age(&e, n));
    note(&e, 901, "позвонить");
    select(&e, 903);
    e.app.window.invoke_move_to(3);
    note(&e, 903, "проверить через неделю");
    assert!(e.app.auto_export_now(), "заход по таймеру: пять секунд ещё не прошли");
    landed(&e);
    assert_eq!(notes_in(&e, 901), some(&["позвонить"]));
    assert_eq!(notes_in(&e, 903), some(&["проверить через неделю"]), "и у карточки в «Готово»");
    assert!(!rewritten(&e, 902), "файл заявки без заметок не переписан");
}

// ---------- 14. кнопка и окно поиска ----------

fn the_button_and_the_search_window_keep_the_section(jobs: &Jobs) {
    let e = board("na-button", jobs, &[901, 902]);
    settle(&e, |s| s.knowledge_attachments = AttachmentScope::None);
    note(&e, 901, "позвонить");
    starts(&e, PAUSE, "проверка сама: заметка в файле");
    assert_eq!(notes_in(&e, 901), some(&["позвонить"]));

    [901, 902].iter().for_each(|&n| rename(&e, n, "Название из кнопки"));
    for n in [901, 902] {
        select(&e, n);
        e.app.window.invoke_export_to_base();
        e.wait("итог «В базу знаний»", || e.app.window.get_sync_message().starts_with("в базе знаний"));
    }
    assert!(
        [901, 902].iter().all(|&n| text(&e, n).contains("# ") && text(&e, n).contains("· Название из кнопки\n")),
        "проверка сама: переписаны"
    );
    assert_eq!((notes_in(&e, 901), notes_in(&e, 902)), (some(&["позвонить"]), None), "после «В базу знаний»");

    let found = |n: i32| Row { name: "Название из поиска".into(), changed: "2026-10-16T12:00:00+03:00".into(), ..row(n) };
    e.world.cards.lock().unwrap().clear();
    *e.world.rows.lock().unwrap() = vec![found(901), found(902)];
    e.app.window.invoke_open_search();
    e.listed("", 2);
    let f = &e.app.finder;
    f.invoke_pick(0, false, false);
    f.invoke_pick(1, true, false);
    f.invoke_export_selected();
    e.wait("итог выгрузки из окна поиска", || !f.get_working() && f.get_work_message().starts_with("Готово"));
    assert!([901, 902].iter().all(|&n| text(&e, n).contains("· Название из поиска\n")), "проверка сама: переписаны");
    assert_eq!((notes_in(&e, 901), notes_in(&e, 902)), (some(&["позвонить"]), None), "после выгрузки из окна поиска");
}

type Scenario = (&'static str, fn(&Jobs));

/// Один процесс — одна платформа окна: сценарии по очереди, упавший не прячет следующий.
#[test]
fn notes_app() {
    let jobs = Jobs::default();
    let headless = Headless { windows: Rc::new(RefCell::new(Vec::new())), start: Instant::now(), jobs: jobs.clone() };
    common::window::stand_on_day();
    slint::platform::set_platform(Box::new(Clocked(headless))).unwrap();
    let scenarios: [Scenario; 6] = [
        ("17: через пять секунд после последней правки", a_pass_starts_five_seconds_after_the_last_edit_of_the_notes),
        ("17: заход уже идёт", a_running_pass_is_waited_for),
        ("17: выключено", nothing_starts_where_the_pass_may_not_run),
        ("17: без номера, пустая, только для чтения", nothing_starts_without_a_note_for_a_ticket),
        ("15: любой заход", any_pass_carries_the_notes_of_every_card),
        ("14: кнопка и окно поиска", the_button_and_the_search_window_keep_the_section),
    ];
    let mut failed = Vec::new();
    for (name, scenario) in scenarios {
        if catch_unwind(AssertUnwindSafe(|| scenario(&jobs))).is_err() {
            eprintln!("УПАЛ: {name}");
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
