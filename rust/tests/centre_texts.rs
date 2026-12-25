//! Окно «База знаний» (1.12.0, карточка O5): сколько снимков базы прочитано, чего не хватает, когда они не читаются, и галочка
//! «Текст снимков» — та же настройка, что «Читать текст на снимках» в «Настройках». Распознавание подменено: отвечает содержимым
//! файла, а когда сломано — говорит почему. Окно без экрана: сценарии под `catch_unwind`, у каждого своя программа и папка.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::*;
use look::Role;
use serde_json::{Value, json};
use slint::ComponentHandle;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticketboard::export::run::{Options, Turn};
use ticketboard::export::texts_queue::Budget;
use ticketboard::ocr::Reader;
use world::{Env, run};

const BOX: &str = "Текст снимков";
const OPEN: &str = "Открытые с доски";
const CLOSED: &str = "Мои закрытые";
const PUSH: &str = "В GitHub — сами";
const REFRESH: &str = "Обновить базу (F5)";
const BROKEN: &str = "Распознавалка заснула: разбудите её в параметрах";
const QUIET: i32 = 0;
const TROUBLE: i32 = 3;

/// Подменное распознавание: сколько снимков прочитано и чем оно сломано (пусто — работает).
#[derive(Clone, Default)]
struct Fake {
    reads: Arc<AtomicUsize>,
    broken: Arc<Mutex<String>>,
}

impl Fake {
    fn reads(&self) -> usize {
        self.reads.load(SeqCst)
    }

    fn break_with(&self, why: &str) {
        *self.broken.lock().unwrap() = why.into();
    }
}

/// Подменить чтение: не больше `portion` снимков за заход.
fn fake(e: &Env, portion: usize) -> Fake {
    let fake = Fake::default();
    let (broken, reads) = (fake.broken.clone(), fake.reads.clone());
    let reader = Reader {
        ready: Arc::new(move || {
            let why = broken.lock().unwrap().clone();
            if why.is_empty() { Ok(()) } else { Err(why) }
        }),
        read: Arc::new(move |path| {
            reads.fetch_add(1, SeqCst);
            Ok(vec![fs::read_to_string(path).unwrap_or_default()])
        }),
    };
    let texts = Budget { pictures: portion, time: Duration::from_secs(600) };
    e.app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), reader, texts, ..Options::default() });
    fake
}

/// Снимки №1…`count` заявки, что уже лежит в базе.
fn put_pictures(e: &Env, count: usize) {
    let folder = e.base.join("files").join("2026-12").join("700");
    fs::create_dir_all(&folder).unwrap();
    for n in 1..=count {
        fs::write(folder.join(format!("{n} — a.png")), format!("слово{n}")).unwrap();
    }
}

/// Программа с тремя снимками в базе и окном «База знаний»; порция захода — `portion`.
#[track_caller]
fn started(name: &str, jobs: &Jobs, s: Setup, portion: usize) -> (Env, Fake) {
    let e = boot(name, jobs, s);
    let f = fake(&e, portion);
    put_pictures(&e, 3);
    opened(&e);
    (e, f)
}

/// Мелкая строка плитки «В базе» и её тон.
fn below(e: &Env) -> (String, i32) {
    tiles(e).first().map(|t| (t.3.clone(), t.4)).unwrap_or_default()
}

fn trouble(e: &Env) -> String {
    e.app.centre.get_trouble().to_string()
}

#[track_caller]
fn refresh(e: &Env) {
    e.wait("кнопка «Обновить базу» доступна", || e.app.centre.get_can_refresh());
    click(e, REFRESH);
    assert!(e.app.centre.get_busy(), "проверка сама: заход начат");
    pass_over(e);
}

#[track_caller]
fn shows(e: &Env, line: &str, tone: i32) {
    e.wait(&format!("под «В базе» — «{line}»"), || below(e) == (line.to_string(), tone));
}

// ---------- плитка и журнал ----------

fn passes_are_told_in_the_tile_and_the_journal(jobs: &Jobs) {
    let (e, f) = started("tx-read", jobs, Setup::default(), 2);
    assert_eq!(below(&e).0, "", "с запуска никто не читал — пусто");
    refresh(&e);
    shows(&e, "снимки: прочитано 2 из 3", QUIET);
    assert!(!look::texts_with(&e.app.centre, "снимки: прочитано 2 из 3").is_empty(), "строка на экране");
    assert!(journal(&e).contains(&("Снимки: прочитано 2, осталось 1".to_string(), QUIET)), "журнал: {:?}", journal(&e));
    refresh(&e);
    shows(&e, "снимки прочитаны: 3", QUIET);
    let said_now = said(&e);
    assert_eq!(said_now[0], "Снимки: прочитано 1 — это все", "{said_now:?}");
    assert!(!said_now.iter().any(|l| l.starts_with("Всё свежее")), "новости снимков — не «всё свежее»: {said_now:?}");
    refresh(&e);
    e.wait("тихий заход сказал своё", || said(&e)[0] == "Всё свежее");
    assert_eq!(said(&e).iter().filter(|l| l.starts_with("Снимки:")).count(), 2, "нечего читать — строки нет: {:?}", said(&e));
    assert_eq!(below(&e), ("снимки прочитаны: 3".to_string(), QUIET));
    assert_eq!(f.reads(), 3, "проверка сама: каждый снимок прочитан раз");
}

fn what_cannot_be_read_is_said_until_it_can(jobs: &Jobs) {
    let (e, f) = started("tx-broken", jobs, Setup::default(), 100);
    f.break_with(BROKEN);
    refresh(&e);
    shows(&e, "снимки не читаются", TROUBLE);
    assert_eq!(trouble(&e), BROKEN, "вся причина — в строке бед");
    assert!(!look::texts_with(&e.app.centre, BROKEN).is_empty(), "и на экране");
    assert!(!said(&e).iter().any(|l| l.contains("Снимки") || l.contains("Распознавалка")), "в журнале ни слова: {:?}", said(&e));
    f.break_with("");
    refresh(&e);
    shows(&e, "снимки прочитаны: 3", QUIET);
    assert_eq!(trouble(&e), "", "следующий заход без беды её снимает");
}

// ---------- галочка ----------

fn the_tick_shows_the_setting(jobs: &Jobs) {
    for (tag, settings, on) in [("tx-shown", json!({}), true), ("tx-shown-off", json!({"KnowledgeImageText": false}), false)] {
        let e = boot(tag, jobs, Setup { settings, ..Setup::default() });
        opened(&e);
        assert_eq!(ticked(&e, BOX), on, "«{BOX}» — как сохранено");
        assert_eq!(e.app.centre.get_read_images(), on);
        assert!(enabled(&e, BOX, Role::Checkbox), "галочка доступна");
    }
}

fn the_tick_off_stops_reading_and_takes_the_line_away(jobs: &Jobs) {
    let settings = json!({"FieldOfTheFuture": 42});
    let (e, f) = started("tx-off", jobs, Setup { settings, ..Setup::default() }, 1);
    // файл в том виде, в каком его пишет программа: дальше сравниваются все поля
    apply(&e, |_| {});
    refresh(&e);
    shows(&e, "снимки: прочитано 1 из 3", QUIET);
    let before = e.settings();
    tick_box(&e, BOX);
    assert!(!ticked(&e, BOX));
    assert_eq!(below(&e).0, "", "строка пропала сразу");
    let after = e.settings();
    assert_eq!(after["KnowledgeImageText"], json!(false), "записано сразу");
    for (key, value) in before.as_object().unwrap() {
        if key != "KnowledgeImageText" {
            assert_eq!(&after[key], value, "поле {key} не тронуто");
        }
    }
    assert_eq!(f.reads(), 1, "проверка сама");
    // что заход дошёл до конца и снимков не тронул: он берёт и новую карточку базы
    put_ticket(&e.base, 1);
    refresh(&e);
    e.wait("заход кончился: обе заявки в плитке", || value(&e, 0) == "2");
    assert_eq!((f.reads(), below(&e).0.as_str()), (1, ""), "выключено — следующий заход не читает");
    tick_box(&e, BOX);
    assert_eq!(e.settings()["KnowledgeImageText"], json!(true), "и обратно");
    refresh(&e);
    e.wait("включили — читает дальше", || f.reads() == 2);
    shows(&e, "снимки: прочитано 2 из 3", QUIET);
}

fn the_tick_off_takes_the_trouble_away(jobs: &Jobs) {
    let (e, f) = started("tx-off-broken", jobs, Setup::default(), 100);
    f.break_with(BROKEN);
    refresh(&e);
    shows(&e, "снимки не читаются", TROUBLE);
    assert_eq!(trouble(&e), BROKEN, "проверка сама");
    tick_box(&e, BOX);
    assert_eq!((below(&e).0.as_str(), trouble(&e).as_str()), ("", ""), "выключили — ни строки, ни беды");
}

fn a_tick_that_cannot_be_written_goes_back(jobs: &Jobs) {
    let (e, _f) = started("tx-denied", jobs, Setup::default(), 1);
    refresh(&e);
    shows(&e, "снимки: прочитано 1 из 3", QUIET);
    let file = e.dir.join("settings.json");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    tick_box(&e, BOX);
    assert!(ticked(&e, BOX) && e.app.centre.get_read_images(), "не записалось — галочка назад");
    assert!(trouble(&e).starts_with("Не удалось сохранить: "), "причина словами: «{}»", trouble(&e));
    assert_eq!(below(&e).0, "снимки: прочитано 1 из 3", "в работе — прежнее");
    fs::remove_dir(&file).unwrap();
    tick_box(&e, BOX);
    assert!(!ticked(&e, BOX), "записалось — галочка снята");
    assert_eq!(e.settings()["KnowledgeImageText"], json!(false));
}

fn a_read_only_board_has_a_grey_tick(jobs: &Jobs) {
    let e = boot("tx-ro", jobs, Setup { owner: false, ..Setup::default() });
    opened(&e);
    let file = fs::read(e.dir.join("settings.json")).unwrap();
    assert!(!enabled(&e, BOX, Role::Checkbox), "доска только для чтения — галочка серая");
    assert!(ticked(&e, BOX), "но показывает сохранённое");
    tick_box(&e, BOX);
    assert!(ticked(&e, BOX), "серая не переключается");
    assert_eq!(fs::read(e.dir.join("settings.json")).unwrap(), file, "settings.json не тронут");
}

fn the_personal_mode_tick_is_like_its_neighbours(jobs: &Jobs) {
    let e = boot("tx-alone", jobs, Setup { settings: json!({"UseIntraservice": false}), ..Setup::default() });
    opened(&e);
    assert_eq!(enabled(&e, BOX, Role::Checkbox), enabled(&e, OPEN, Role::Checkbox), "доступна как соседние");
    assert!(ticked(&e, BOX));
    tick_box(&e, BOX);
    assert!(!ticked(&e, BOX));
    assert_eq!(e.settings()["KnowledgeImageText"], json!(false), "пишется, как соседние");
}

// ---------- две формы ----------

fn an_open_settings_form_gets_the_value_and_keeps_it(jobs: &Jobs) {
    let e = boot("tx-form", jobs, Setup::default());
    opened(&e);
    e.app.show_settings();
    let s = &e.app.settings;
    assert!(s.get_knowledge_image_text(), "проверка сама: в форме включено");
    s.set_wip_limit("9".into());
    s.invoke_edited();
    tick_box(&e, BOX);
    assert!(!s.get_knowledge_image_text(), "открытая форма показывает то же");
    assert_eq!(s.get_wip_limit().as_str(), "9", "набранное в форме не пропало");
    s.invoke_save();
    let file: Value = e.settings();
    assert_eq!((&file["KnowledgeImageText"], &file["WipLimit"]), (&json!(false), &json!(9)), "«Сохранить» не вернуло прежнего");
}

fn the_window_follows_what_the_settings_form_saved(jobs: &Jobs) {
    let e = boot("tx-from-form", jobs, Setup::default());
    opened(&e);
    assert!(ticked(&e, BOX), "проверка сама");
    e.app.show_settings();
    let s = &e.app.settings;
    s.set_knowledge_image_text(false);
    s.invoke_edited();
    s.invoke_save();
    assert!(!ticked(&e, BOX), "окно «База знаний» показывает сохранённое в «Настройках»");
    tick_box(&e, OPEN);
    assert_eq!(e.settings()["KnowledgeImageText"], json!(false), "соседняя галочка прежнего не возвращает");
}

// ---------- другая база ----------

fn another_folder_or_account_forgets_the_pictures(jobs: &Jobs) {
    for moved in ["папка", "учётная запись"] {
        let tag = if moved == "папка" { "tx-folder" } else { "tx-account" };
        let (e, f) = started(tag, jobs, Setup::default(), 100);
        let other = e.dir.join("other-base");
        put_ticket(&other, 1);
        put_ticket(&other, 2);
        f.break_with(BROKEN);
        refresh(&e);
        shows(&e, "снимки не читаются", TROUBLE);
        assert_eq!(trouble(&e), BROKEN, "проверка сама");
        apply(&e, |s| match moved {
            "папка" => s.knowledge_dir = other.display().to_string(),
            _ => s.login = "other".into(),
        });
        loaded(&e);
        let tickets = if moved == "папка" { "2" } else { "1" };
        e.wait("папка прочитана заново", || value(&e, 0) == tickets);
        assert_eq!((below(&e).0.as_str(), trouble(&e).as_str()), ("", ""), "{moved} другая — о прежних снимках ни слова");
    }
}

// ---------- узкое окно ----------

/// Все четыре галочки внизу — внутри окна и не налезают друг на друга.
#[track_caller]
fn ticks_fit(e: &Env, width: f32, height: f32) {
    let places: Vec<_> = [OPEN, CLOSED, PUSH, BOX].map(|name| (name, look::place(&e.app.centre, name, Role::Checkbox))).into();
    for (i, (name, r)) in places.iter().enumerate() {
        assert!(r.x >= 0.0 && r.y >= 0.0 && r.right() <= width && r.bottom() <= height, "«{name}» внутри окна: {r:?}");
        for (other, o) in &places[i + 1..] {
            assert!(!r.overlaps(o), "«{name}» и «{other}» не налезают: {r:?} {o:?}");
        }
    }
}

fn the_narrowest_window_holds_all_four_ticks_and_a_long_trouble(jobs: &Jobs) {
    let (e, f) = started("tx-narrow", jobs, Setup::default(), 100);
    size(e.app.centre.window(), 900, 560);
    ticks_fit(&e, 900.0, 560.0);
    let long = "Распознавалка заснула и не отзывается, разбудите её в параметрах. ".repeat(6).trim().to_string();
    f.break_with(&long);
    refresh(&e);
    shows(&e, "снимки не читаются", TROUBLE);
    let found = look::named(&e.app.centre, &long);
    assert_eq!(found.len(), 1, "вся причина на экране");
    let r = look::rect(&found[0]);
    assert!(r.x >= 0.0 && r.right() <= 900.0 && r.bottom() <= 560.0, "причина внутри окна: {r:?}");
    assert!(r.h > 30.0, "длинная — в несколько строк: {r:?}");
    ticks_fit(&e, 900.0, 560.0);
}

#[test]
fn centre_texts() {
    run(&[
        ("плитка и журнал по заходам", passes_are_told_in_the_tile_and_the_journal),
        ("не читаются — и снова читаются", what_cannot_be_read_is_said_until_it_can),
        ("галочка показывает настройку", the_tick_shows_the_setting),
        ("галочку сняли", the_tick_off_stops_reading_and_takes_the_line_away),
        ("галочку сняли при беде", the_tick_off_takes_the_trouble_away),
        ("галочка: отказ записи", a_tick_that_cannot_be_written_goes_back),
        ("галочка: только для чтения", a_read_only_board_has_a_grey_tick),
        ("галочка: личный режим", the_personal_mode_tick_is_like_its_neighbours),
        ("открытая форма настроек", an_open_settings_form_gets_the_value_and_keeps_it),
        ("сохранили в «Настройках»", the_window_follows_what_the_settings_form_saved),
        ("другая папка или учётная запись", another_folder_or_account_forgets_the_pictures),
        ("узкое окно", the_narrowest_window_holds_all_four_ticks_and_a_long_trouble),
    ]);
}
