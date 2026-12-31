//! «Молчат» на доске (1.11.0, карточка S3 из docs/PLAN.md): отметка на карточке и переключатель «Молчат · N» в панели кнопок.
//! Отметки приходят, как в программе, заходом выгрузки с поддельного сервера (`finder_world.rs`); смотрим на экран — по доступным
//! именам, местам и пикселям, а не только на модель. Один `#[test]` — платформа окна одна; разделы под `catch_unwind`.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/repaint_kit.rs"]
mod repaint;
#[path = "common/finder_world.rs"]
mod world;

use chrono::{Days, NaiveDate};
use common::window::{Jobs, Windows, install};
use i_slint_backend_testing::ElementQuery;
use kit::{Setup, apply, boot, card, reopen, size};
use look::{Rect, Role, rect};
use serde_json::{Value, json};
use slint::platform::Key;
use slint::platform::software_renderer::PremultipliedRgbaColor;
use slint::{ComponentHandle, Model, PhysicalSize};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::time::Duration;
use ticketboard::app::App;
use world::{Env, card_key};

// ---------- окна (для картинок) ----------

thread_local! {
    static WINDOWS: RefCell<Option<Windows>> = const { RefCell::new(None) };
}

fn windows() -> Windows {
    WINDOWS.with(|w| w.borrow().clone().expect("окна ставит тест"))
}

/// Окно доски последнего приложения (у каждого пять окон, доска — первая), нарисованное сейчас.
fn picture() -> (Vec<PremultipliedRgbaColor>, usize) {
    let window = {
        let all = windows();
        let all = all.borrow();
        all[all.len() - 5].clone()
    };
    let size = slint::platform::WindowAdapter::size(&*window);
    let mut picture = vec![Default::default(); (size.width * size.height) as usize];
    window.request_redraw();
    window.draw_if_needed(|r| {
        r.render(&mut picture, size.width as usize);
    });
    (picture, size.width as usize)
}

fn colours(picture: &[PremultipliedRgbaColor]) -> Vec<(u8, u8, u8)> {
    picture.iter().map(|p| (p.red, p.green, p.blue)).collect()
}

/// Точки прямоугольника (масштаб 1).
fn cut(r: Rect) -> Vec<(u8, u8, u8)> {
    let (picture, width) = picture();
    let (x0, y0, x1, y1) = (r.x as usize, r.y as usize, r.right() as usize, r.bottom() as usize);
    let picture = colours(&picture);
    (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| picture[y * width + x]).collect()
}

// ---------- переписка и заход (как в silent_board.rs) ----------

const ME: &str = "Я Сам";
const REQUESTER: &str = "Петрова Анна";
const COLLEAGUE: &str = "Кузнецова Ольга";

fn t0() -> NaiveDate {
    static DAY: OnceLock<NaiveDate> = OnceLock::new();
    *DAY.get_or_init(|| ticketboard::clock::now().date_naive())
}

fn said(who: &str, days: u64, text: &str) -> Value {
    json!({"Date": format!("{}T10:05:33.25", t0() - Days::new(days)), "Editor": who, "Comments": text, "IsPublic": true})
}

fn mine(days: u64) -> Value {
    said(ME, days, "Проверьте")
}

fn whisper(e: &Env, n: i32, events: &[Value]) {
    let fresh_first: Vec<&Value> = events.iter().rev().collect();
    let page = json!({"TaskLifetimes": fresh_first, "Statuses": [{"Id": 31, "Name": "Открыта"}],
        "Paginator": {"Count": events.len(), "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(n, page.to_string());
}

/// Написали, как на настоящем сервере: переписка и `Changed` — ближайший заход перепишет файл.
fn talk(e: &Env, n: i32, events: &[Value]) {
    static MINUTE: AtomicI64 = AtomicI64::new(1);
    whisper(e, n, events);
    let changed = chrono::DateTime::parse_from_rfc3339(world::CHANGED).unwrap() + chrono::Duration::minutes(MINUTE.fetch_add(1, SeqCst));
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == n).for_each(|r| r.changed = changed.to_rfc3339());
}

/// Заход выгрузки от начала до конца.
#[track_caller]
fn pass(e: &Env) {
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    e.wait("присланное разобрано", || true);
}

/// «12 д» с поправкой на прогон через полночь.
fn days(d: i64) -> i64 {
    d + (ticketboard::clock::now().date_naive() - t0()).num_days()
}

fn words(d: i64) -> String {
    format!("молчат {} д", days(d))
}

// ---------- доска ----------

/// Заявка `n`: колонка, сколько дней я жду ответа (None — последним писал участник: «пишет: …», а не «молчат» и не «ваш ход»), прочие поля
/// карточки.
type Ticket = (i32, &'static str, Option<u64>, Value);

fn t(n: i32, status: &'static str, waiting: Option<u64>) -> Ticket {
    (n, status, waiting, json!({}))
}

fn board(name: &str, jobs: &Jobs, tickets: &[Ticket], settings: Value) -> Env {
    let cards = tickets
        .iter()
        .map(|(n, status, _, extra)| {
            let mut c = card(*n, status);
            for (k, v) in extra.as_object().unwrap() {
                c[k] = v.clone();
            }
            c
        })
        .collect();
    let e = boot(name, jobs, Setup { cards, settings, ..Setup::default() });
    e.app.use_panel_pause(Duration::from_secs(3600));
    for (n, _, waiting, _) in tickets {
        whisper(&e, *n, &[waiting.map_or_else(|| said(COLLEAGUE, 12, "Посмотрю"), mine)]);
    }
    e
}

fn update() {
    slint::platform::update_timers_and_animations();
}

fn label(n: i32) -> String {
    format!("#{n} Заявка {n}")
}

#[track_caller]
fn card_at(e: &Env, n: i32) -> Rect {
    look::place(&e.app.window, &label(n), Role::ListItem)
}

/// Элементы с этим именем (любой роли) внутри карточки заявки `n`.
#[track_caller]
fn inside(e: &Env, n: i32, name: &str) -> Vec<Rect> {
    let card = card_at(e, n);
    look::named(&e.app.window, name).iter().map(rect).filter(|r| card.holds(r.centre().0, r.centre().1)).collect()
}

#[track_caller]
fn only(e: &Env, n: i32, name: &str) -> Rect {
    let found = inside(e, n, name);
    assert_eq!(found.len(), 1, "на карточке #{n} ровно один «{name}»: {found:?}");
    found[0]
}

/// Дни отметки в модели: для короткой формы.
fn model_days(e: &Env, n: i32) -> Option<i32> {
    let number = format!("#{n}");
    let columns = e.app.window.get_columns();
    columns
        .iter()
        .flat_map(|c| c.cards.iter().collect::<Vec<_>>())
        .find(|c| c.number == number.as_str())
        .map(|c| c.mark_short.trim_end_matches(" д").parse().unwrap_or(0))
}

/// Номера карточек на доске по колонкам (и на экране — `shown`).
fn ids(e: &Env) -> [Vec<i32>; 4] {
    let columns = e.app.window.get_columns();
    std::array::from_fn(|i| columns.row_data(i).unwrap().cards.iter().map(|c| c.number.trim_start_matches('#').parse().unwrap()).collect())
}

fn counts(e: &Env) -> [i32; 4] {
    let columns = e.app.window.get_columns();
    std::array::from_fn(|i| columns.row_data(i).unwrap().count)
}

/// Что на экране: номера карточек по порядку номеров.
fn on_screen(e: &Env, all: &[i32]) -> Vec<i32> {
    all.iter().copied().filter(|&n| !look::find(&e.app.window, &label(n), Role::ListItem).is_empty()).collect()
}

// ---------- переключатель ----------

/// Имена кнопок «Молчат…», что видны в окне.
fn toggles(e: &Env) -> Vec<String> {
    let mut out: Vec<String> = ElementQuery::from_root(&e.app.window)
        .match_predicate(|el| el.accessible_role() == Some(Role::Button) && el.accessible_label().is_some_and(|l| l.starts_with("Молчат")))
        .find_all()
        .iter()
        .filter(|el| el.size().width > 0.0 && el.size().height > 0.0)
        .map(|el| el.accessible_label().unwrap().to_string())
        .collect();
    out.dedup();
    out
}

#[track_caller]
fn toggle(e: &Env, n: usize) -> i_slint_backend_testing::ElementHandle {
    look::one(&e.app.window, &format!("Молчат · {n}"), Role::Button)
}

#[track_caller]
fn pressed(e: &Env, n: usize) -> bool {
    toggle(e, n).accessible_checked().expect("переключатель отмечаемый: сказано, нажат ли")
}

#[track_caller]
fn click_toggle(e: &Env, n: usize) {
    let (x, y) = rect(&toggle(e, n)).centre();
    look::click_at(e.app.window.window(), x, y);
}

/// Клавиша доски: фокус — ей.
fn board_key(e: &Env, key: Key) {
    look::key(e.app.window.window(), key, false);
    update();
}

// ---------- 1. отметка на карточке ----------

fn notes(n: u32) -> Value {
    Value::from((0..n).map(|i| json!({"Id": format!("00000000-0000-4000-8000-{:012}", 100 + i), "Text": "звонок"})).collect::<Vec<_>>())
}

fn a_mark_stands_after_priority_and_unread_and_before_the_counters(jobs: &Jobs) {
    let extra = json!({"Notes": notes(3), "UnreadComments": 2, "Url": "https://hd.example/1"});
    let e = board("sl-place", jobs, &[(901, "InProgress", Some(12), extra.clone()), (902, "InProgress", Some(0), extra)], json!({}));
    // где что стоит в карточке: от её левого края
    let off = |n: i32, name: &str| only(&e, n, name).x - card_at(&e, n).x;
    let before = [off(901, "3"), off(902, "3")];
    assert!(inside(&e, 901, &words(12)).is_empty(), "проверка сама: до захода отметки нет");
    pass(&e);
    let mark = only(&e, 901, &words(12));
    let (badge, unread, notes_count) = (only(&e, 901, "Средний"), only(&e, 901, "2"), only(&e, 901, "3"));
    assert!(
        mark.x >= unread.right() && unread.x >= badge.right(),
        "порядок: приоритет, непрочитанные, отметка: {badge:?} {unread:?} {mark:?}"
    );
    assert!(mark.right() <= notes_count.x, "счётчики — за отметкой: {mark:?}, {notes_count:?}");
    assert!((mark.centre().1 - badge.centre().1).abs() <= 4.0, "в нижней строке: {mark:?} и {badge:?}");
    assert_eq!(model_days(&e, 901), Some(days(12) as i32), "дни отметки для короткой формы");
    assert_eq!(model_days(&e, 902), Some(0), "не молчат — 0");
    assert!(inside(&e, 902, &words(12)).is_empty(), "у соседней отметки нет");
    assert!((off(902, "3") - before[1]).abs() <= 0.5, "без отметки и пустого места нет: {} и {}", off(902, "3"), before[1]);
    assert!(off(901, "3") >= before[0] + mark.w, "счётчики уступили место отметке: {} и {}", off(901, "3"), before[0]);

    // напомнил вчера: молчат ещё недолго — отметки нет вовсе (ответ заявителя дал бы «ваш ход», коллеги — «пишет»)
    talk(&e, 901, &[mine(12), mine(1)]);
    pass(&e);
    assert!(inside(&e, 901, &words(12)).is_empty(), "напомнил — отметки нет");
    assert!((off(901, "3") - before[0]).abs() <= 0.5, "и пустого места на её месте нет: {} и {}", off(901, "3"), before[0]);
    assert_eq!(model_days(&e, 901), Some(0), "и дней нет");
}

// ---------- 2. тесная карточка ----------

/// Ширины окна и панель: колонка бывает и шире 220 (обычная карточка), и уже (тесная).
const PLACES: [(u32, bool); 8] =
    [(1920, false), (1920, true), (1280, false), (1280, true), (1100, false), (1100, true), (960, false), (960, true)];

fn open_panel(e: &Env, width: u32, open: bool) {
    size(e.app.window.window(), width, 720);
    e.app.window.invoke_select(if open { card_key(902).into() } else { "".into() });
    e.app.window.set_panel_open(open);
    update();
}

fn a_tight_card_says_only_the_days_and_the_reader_hears_the_words(jobs: &Jobs) {
    let extra = json!({"Url": "https://hd.example/1", "Priority": "High"});
    let e = board("sl-tight", jobs, &[(901, "InProgress", Some(12), extra), t(902, "InProgress", None)], json!({}));
    let badge_width = only(&e, 901, "Высокий").w;
    pass(&e);
    let (mut full, mut short) = (Vec::new(), Vec::new());
    for (width, panel) in PLACES {
        open_panel(&e, width, panel);
        let at = format!("окно {width}, панель {}", if panel { "открыта" } else { "закрыта" });
        let column = look::place(&e.app.window, "В работе", Role::List).w;
        let card = card_at(&e, 901);
        // чтец слышит полные слова в обеих формах
        let mark = only(&e, 901, &words(12));
        let (badge, link) = (only(&e, 901, "Высокий"), only(&e, 901, "Открыть в Интрасервисе"));
        assert!(
            mark.x >= badge.right() && mark.right() <= link.x + 0.5,
            "{at}: отметка между приоритетом и ↗: {badge:?} {mark:?} {link:?}"
        );
        assert!(mark.x >= card.x && mark.right() <= card.right(), "{at}: внутри карточки");
        assert!((badge.w - badge_width).abs() <= 0.5 && (link.w - 24.0).abs() <= 0.5, "{at}: приоритет и ↗ целы");
        if column < 220.0 { &mut short } else { &mut full }.push((at, mark.w));
    }
    assert!(!full.is_empty() && !short.is_empty(), "проверка сама: есть обычные и тесные колонки: {full:?} {short:?}");
    for (at, w) in &full {
        assert!((w - full[0].1).abs() <= 0.5, "{at}: обычная отметка одной ширины: {w} и {}", full[0].1);
    }
    for (at, w) in &short {
        // «12 д» вместо «молчат 12 д», часы на месте
        assert!(*w <= full[0].1 - 30.0, "{at}: в тесной карточке коротко («12 д»): {w}, а целиком {}", full[0].1);
        assert!(*w >= 30.0, "{at}: часы и «12 д»: {w}");
    }
}

fn the_narrowest_card_keeps_priority_bubble_and_link_whole(jobs: &Jobs) {
    let extra = json!({"Url": "https://hd.example/1", "Priority": "High", "UnreadComments": 99, "Notes": notes(3)});
    let e = board("sl-narrow", jobs, &[(901, "InProgress", Some(12), extra), t(902, "InProgress", None)], json!({}));
    let mut places = Vec::new();
    let parts = ["Высокий", "99", "Открыть в Интрасервисе"];
    for (width, panel) in [(1100, true), (960, true), (960, false)] {
        open_panel(&e, width, panel);
        let rects = parts.map(|p| only(&e, 901, p));
        places.push((width, panel, rects, rects.map(cut)));
    }
    pass(&e);
    for (width, panel, before, drawn) in places {
        open_panel(&e, width, panel);
        let at = format!("окно {width}, панель {panel}");
        let now = parts.map(|p| only(&e, 901, p));
        assert_eq!(now, before, "{at}: приоритет, непрочитанные и ↗ на своих местах");
        // нарисованы так же — ничего на них не налезло (что бы ни обрезалось за ними)
        for ((name, r), pixels) in parts.iter().zip(now).zip(&drawn) {
            assert!(&cut(r) == pixels, "{at}: «{name}» нарисовано иначе — на него налезла отметка");
        }
        let marks = inside(&e, 901, &words(12));
        // в самой узкой (163 px) рядом с непрочитанными ей не поместиться: обрезок «1» от «12 д» соврал бы — отметки нет вовсе
        assert_eq!(marks.len(), if (width, panel) == (1100, true) { 0 } else { 1 }, "{at}: {marks:?}");
        for mark in marks {
            let link = now[2];
            assert!(
                mark.x >= now[1].right() && mark.right() <= link.x,
                "{at}: отметка целиком между непрочитанными и ↗: {mark:?}, {link:?}"
            );
        }
    }
}

// ---------- 3. переключатель ----------

fn four(name: &str, jobs: &Jobs) -> Env {
    let high = json!({"Priority": "High"});
    board(
        name,
        jobs,
        &[
            (901, "InProgress", Some(12), high.clone()),
            t(903, "InProgress", None),
            t(902, "InProgress", Some(7)),
            (904, "Done", Some(9), high.clone()),
            (905, "Waiting", Some(12), json!({})),
            (906, "Inbox", None, high),
        ],
        json!({"WipLimit": 1}),
    )
}

const ALL: [i32; 6] = [901, 902, 903, 904, 905, 906];

fn the_toggle_counts_the_marked_cards_of_the_whole_board(jobs: &Jobs) {
    let e = four("sl-count", jobs);
    assert_eq!(toggles(&e), [""; 0], "без отметок переключателя нет");
    pass(&e);
    assert_eq!(toggles(&e), ["Молчат · 3"], "три молчащие; «Готово» — не в счёт");
    let combo = look::place(&e.app.window, "Приоритет на доске", Role::Combobox);
    let button = rect(&toggle(&e, 3));
    assert!(button.x >= combo.right() && button.y >= 0.0 && button.bottom() <= 48.5, "после приоритета, в панели кнопок: {button:?}");
    assert_eq!(toggle(&e, 3).accessible_checkable(), Some(true), "переключатель");
    assert!(!pressed(&e, 3), "не нажат");
    assert_eq!(e.app.window.get_silent_count(), 3);
    assert!(!e.app.window.get_silent_only());
    e.app.window.invoke_filter_text("903".into());
    update();
    assert_eq!(toggles(&e), ["Молчат · 3"], "число — по всей доске, что бы ни прятал поиск");
    e.app.window.invoke_filter_text("".into());
    e.app.window.invoke_filter_priority(3);
    update();
    assert_eq!(on_screen(&e, &ALL), [0i32; 0], "проверка сама: приоритет «низкий» прячет всё");
    assert_eq!(toggles(&e), ["Молчат · 3"], "и приоритет");
}

fn pressed_it_leaves_only_the_marked_cards_and_again_brings_all_back(jobs: &Jobs) {
    let e = four("sl-press", jobs);
    pass(&e);
    let all = ids(&e);
    let shown = on_screen(&e, &ALL);
    click_toggle(&e, 3);
    assert!(pressed(&e, 3), "нажат");
    assert!(e.app.window.get_silent_only());
    assert_eq!(ids(&e), [vec![], vec![901, 902], vec![905], vec![]], "только молчащие");
    assert_eq!(on_screen(&e, &ALL), [901, 902, 905], "и на экране");
    assert_eq!(counts(&e), [0, 2, 1, 0], "счётчики колонок — по видимым");
    click_toggle(&e, 3);
    assert!(!pressed(&e, 3), "отпущен");
    assert_eq!((ids(&e), on_screen(&e, &ALL)), (all, shown), "всё на месте");
}

fn the_toggle_narrows_together_with_the_search_line_and_the_priority(jobs: &Jobs) {
    let e = four("sl-together", jobs);
    pass(&e);
    click_toggle(&e, 3);
    e.app.window.invoke_filter_text("902".into());
    update();
    assert_eq!(on_screen(&e, &ALL), [902], "поиск и отметка");
    e.app.window.invoke_filter_text("903".into());
    update();
    assert_eq!(on_screen(&e, &ALL), [0i32; 0], "найдено, но не молчит");
    assert_eq!(toggles(&e), ["Молчат · 3"], "переключатель на месте и при пустой доске");
    e.app.window.invoke_filter_text("".into());
    e.app.window.invoke_filter_priority(1);
    update();
    assert_eq!(on_screen(&e, &ALL), [901], "приоритет и отметка");
    click_toggle(&e, 3);
    assert_eq!(on_screen(&e, &ALL), [901, 904, 906], "отпустили — приоритет остался");
}

fn the_overload_sign_goes_by_the_visible_cards(jobs: &Jobs) {
    // как при поиске по доске: «перегруз» — по видимым
    let e = board("sl-load", jobs, &[t(901, "InProgress", Some(12)), t(903, "InProgress", None)], json!({"WipLimit": 1}));
    pass(&e);
    let overloaded = || e.app.window.get_columns().row_data(1).unwrap().overloaded;
    assert!(overloaded(), "проверка сама: 2 при лимите 1");
    click_toggle(&e, 1);
    assert!(!overloaded(), "видна одна — как при поиске");
    click_toggle(&e, 1);
    assert!(overloaded(), "все — снова");
}

fn the_toggle_is_reached_by_tab_and_pressed_by_space_and_enter(jobs: &Jobs) {
    let e = four("sl-keys", jobs);
    pass(&e);
    look::click(e.app.window.window(), &e.app.window, "Поиск по доске", Role::TextInput);
    // поиск → приоритет → «По ходу» → переключатель
    (0..3).for_each(|_| board_key(&e, Key::Tab));
    look::key(e.app.window.window(), " ", false);
    update();
    assert!(pressed(&e, 3), "пробел нажимает");
    assert_eq!(on_screen(&e, &ALL), [901, 902, 905]);
    board_key(&e, Key::Return);
    assert!(!pressed(&e, 3), "Enter отпускает");
    assert_eq!(on_screen(&e, &ALL), ALL);
}

fn a_screen_reader_presses_the_toggle(jobs: &Jobs) {
    let e = four("sl-reader", jobs);
    pass(&e);
    toggle(&e, 3).invoke_accessible_default_action();
    update();
    assert!(pressed(&e, 3));
    assert_eq!(on_screen(&e, &ALL), [901, 902, 905]);
}

// ---------- 4. набор идёт за отметками ----------

fn while_pressed_the_board_follows_the_marks(jobs: &Jobs) {
    let e = four("sl-follow", jobs);
    pass(&e);
    click_toggle(&e, 3);
    assert_eq!(on_screen(&e, &ALL), [901, 902, 905], "проверка сама: отбор");
    talk(&e, 901, &[mine(12), said(REQUESTER, 1, "Не помогло")]);
    pass(&e);
    assert_eq!(on_screen(&e, &ALL), [902, 905], "ответили — карточка ушла с доски");
    assert!(pressed(&e, 2), "число сменилось, нажат");
    talk(&e, 903, &[mine(8)]);
    pass(&e);
    assert_eq!(on_screen(&e, &ALL), [902, 903, 905], "появилась отметка — карточка появилась");
    assert!(pressed(&e, 3));
    assert_eq!(counts(&e), [0, 2, 1, 0]);
}

fn when_the_last_mark_goes_the_toggle_releases_itself(jobs: &Jobs) {
    let e = four("sl-last", jobs);
    pass(&e);
    let all = ids(&e);
    click_toggle(&e, 3);
    apply(&e, |s| s.silent_days = 100);
    update();
    assert_eq!(toggles(&e), [""; 0], "отметок нет — переключателя нет");
    assert!(!e.app.window.get_silent_only(), "отпущен сам");
    assert_eq!(ids(&e), all, "вся доска");
    apply(&e, |s| s.silent_days = 5);
    update();
    assert!(!pressed(&e, 3), "отметки вернулись — переключатель не нажат");
    assert_eq!(ids(&e), all, "и ничего не спрятано");
}

/// Переключатель ушёл вместе с фокусом: стрелки снова слышит доска.
fn the_keyboard_returns_to_the_board_when_the_focused_toggle_goes(jobs: &Jobs) {
    let e = four("sl-focus", jobs);
    pass(&e);
    look::click(e.app.window.window(), &e.app.window, "Поиск по доске", Role::TextInput);
    (0..3).for_each(|_| board_key(&e, Key::Tab));
    look::key(e.app.window.window(), " ", false);
    update();
    assert!(pressed(&e, 3), "проверка сама: фокус на переключателе");
    for n in [901, 902, 905] {
        talk(&e, n, &[mine(12), said(REQUESTER, 1, "Не помогло")]);
    }
    pass(&e);
    update();
    assert_eq!(toggles(&e), [""; 0], "ответили во всех");
    board_key(&e, Key::DownArrow);
    assert_ne!(e.app.window.get_selected_key(), "", "стрелка выбирает карточку");
}

// ---------- 5. Esc ----------

fn esc_closes_the_panel_then_releases_the_toggle_then_the_selection(jobs: &Jobs) {
    let e = four("sl-esc", jobs);
    pass(&e);
    click_toggle(&e, 3);
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.set_panel_open(true);
    e.app.window.invoke_focus_board();
    update();
    board_key(&e, Key::Escape);
    assert!(!e.app.window.get_panel_open(), "сначала панель");
    assert!(pressed(&e, 3), "переключатель ещё нажат");
    board_key(&e, Key::Escape);
    assert!(!pressed(&e, 3), "потом переключатель");
    assert_eq!(on_screen(&e, &ALL), ALL);
    assert_eq!(e.app.window.get_selected_key(), card_key(901).as_str(), "выбор пока на месте");
    board_key(&e, Key::Escape);
    assert_eq!(e.app.window.get_selected_key(), "", "потом выбор");
}

fn esc_in_the_search_field_only_clears_it(jobs: &Jobs) {
    let e = four("sl-esc-search", jobs);
    pass(&e);
    click_toggle(&e, 3);
    look::click(e.app.window.window(), &e.app.window, "Поиск по доске", Role::TextInput);
    look::key(e.app.window.window(), "9", false);
    update();
    board_key(&e, Key::Escape);
    assert_eq!(e.app.window.get_search_text(), "");
    assert!(pressed(&e, 3), "Esc в поиске переключатель не трогает");
    board_key(&e, Key::Escape);
    assert!(!pressed(&e, 3), "следующий Esc — уже на доске");
}

// ---------- 6. стрелки и перенос под отбором ----------

fn arrows_and_dragging_work_under_the_toggle(jobs: &Jobs) {
    let e = four("sl-move", jobs);
    pass(&e);
    click_toggle(&e, 3);
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.invoke_focus_board();
    update();
    board_key(&e, Key::DownArrow);
    assert_eq!(e.app.window.get_selected_key(), card_key(902).as_str(), "через спрятанную 903");
    board_key(&e, Key::RightArrow);
    assert_eq!(ids(&e)[2], [902, 905], "стрелкой в «Ждёт ответа» — видна, пока молчат");

    let w = e.app.window.window();
    let from = card_at(&e, 901).centre();
    let column = look::place(&e.app.window, "Ждёт ответа", Role::List);
    look::drag(w, from, (column.centre().0, column.bottom() - 20.0));
    update();
    assert_eq!(ids(&e)[1], [0i32; 0], "901 унесли");
    assert_eq!(ids(&e)[2], [902, 905, 901], "легла в конец и видна");
    assert!(pressed(&e, 3));

    let from = card_at(&e, 901).centre();
    let done = look::place(&e.app.window, "Готово", Role::List);
    look::drag(w, from, (done.centre().0, done.bottom() - 20.0));
    update();
    assert_eq!(ids(&e)[3], [0i32; 0], "в «Готово» отметки нет — карточка ушла с отобранной доски");
    assert_eq!(on_screen(&e, &ALL), [902, 905]);
    assert!(pressed(&e, 2), "число уменьшилось");
    click_toggle(&e, 2);
    assert!(ids(&e)[3].contains(&901), "а на доске она в «Готово»");
}

// ---------- 7. свой режим и только чтение ----------

fn the_own_mode_has_no_toggle_and_no_marks(jobs: &Jobs) {
    let e = four("sl-own", jobs);
    pass(&e);
    click_toggle(&e, 3);
    assert_eq!(on_screen(&e, &ALL), [901, 902, 905], "проверка сама: нажат");
    apply(&e, |s| s.use_intraservice = false);
    update();
    assert_eq!(toggles(&e), [""; 0], "в своём режиме переключателя нет");
    assert!(!e.app.window.get_silent_only());
    assert_eq!(ids(&e).concat().len(), 6, "вся доска");
    assert!(inside(&e, 901, &words(12)).is_empty(), "и отметок нет");
    apply(&e, |s| s.use_intraservice = true);
    update();
    pass(&e);
    assert!(!pressed(&e, 3), "включили обратно — переключатель не нажат");
}

fn a_read_only_board_has_no_toggle_and_no_marks(jobs: &Jobs) {
    let mut e = four("sl-readonly", jobs);
    pass(&e);
    assert_eq!(toggles(&e), ["Молчат · 3"], "проверка сама: своя доска");
    only(&e, 901, &words(12));
    reopen(&mut e, false);
    update();
    assert_eq!(toggles(&e), [""; 0], "только чтение — переключателя нет");
    assert!(inside(&e, 901, &words(12)).is_empty(), "и отметок");
}

// ---------- 8. ширина окна ----------

const TOOLBAR: [(&str, Role); 7] = [
    ("Новая заявка", Role::Button),
    ("Поиск заявок", Role::Button),
    ("Импорт моих заявок", Role::Button),
    ("Обновить статусы (F5)", Role::Button),
    ("Настройки", Role::Button),
    ("Поиск по доске", Role::TextInput),
    ("Приоритет на доске", Role::Combobox),
];

fn the_toolbar_with_the_toggle_fits_960_and_says_the_word_at_1280(jobs: &Jobs) {
    let tickets: Vec<Ticket> = (1001..1016).map(|n| t(n, "InProgress", Some(12))).collect();
    let e = board("sl-width", jobs, &tickets, json!({}));
    pass(&e);
    let mut widths = Vec::new();
    for width in [960u32, 1280, 1920] {
        for panel in [false, true] {
            size(e.app.window.window(), width, 720);
            e.app.window.invoke_select(if panel { card_key(1001).into() } else { "".into() });
            e.app.window.set_panel_open(panel);
            update();
            let at = format!("окно {width}, панель {panel}");
            // имя — полное и в узком окне
            let button = rect(&toggle(&e, 15));
            let mut all: Vec<(&str, Rect)> = TOOLBAR.iter().map(|(n, r)| (*n, look::place(&e.app.window, n, *r))).collect();
            all.push(("Найти везде", look::place(&e.app.window, "Найти везде (Ctrl+K)", Role::Button)));
            all.push(("Молчат", button));
            for (i, (name, r)) in all.iter().enumerate() {
                assert!(r.x >= 0.0 && r.right() <= width as f32 + 0.5 && r.bottom() <= 48.5, "{at}: «{name}» вне панели: {r:?}");
                for (other, o) in &all[i + 1..] {
                    assert!(!r.overlaps(o), "{at}: «{name}» {r:?} налез на «{other}» {o:?}");
                }
            }
            // мерится место для набора; лупа и клавиша `/` — ещё 64
            assert!(all[5].1.w + 64.0 >= 160.0, "{at}: поле поиска не уже 160: {:?}", all[5].1);
            widths.push((width, button.w));
        }
    }
    let at = |width: u32| widths.iter().find(|(w, _)| *w == width).unwrap().1;
    assert!(at(960) <= at(1280) - 30.0, "на 960 — только часы и «15», на 1280 — со словом: {widths:?}");
    assert!(at(960) >= 32.0, "значок и число: {widths:?}");
    assert!((at(1280) - at(1920)).abs() <= 0.5, "на 1280 — уже целиком: {widths:?}");
}

// ---------- 9. перерисовка на месте ----------

fn set_mark(app: &App, key: &str, days: i32) {
    for column in app.window.get_columns().iter() {
        for i in 0..column.cards.row_count() {
            let mut card = column.cards.row_data(i).unwrap();
            if card.key == key {
                card.mark = if days > 0 { format!("молчат {days} д").into() } else { "".into() };
                card.mark_short = if days > 0 { format!("{days} д").into() } else { "".into() };
                card.mark_kind = if days > 0 { 3 } else { 0 };
                column.cards.set_row_data(i, card);
            }
        }
    }
    app.window.set_silent_count(i32::from(days > 0));
}

fn the_mark_is_repainted_where_it_stands(_: &Jobs) {
    let mut runs = repaint::three_boards(&windows());
    for scale in [1.0f32, 1.25, 1.5] {
        let size = PhysicalSize::new((1100.0 * scale) as u32, (720.0 * scale) as u32);
        repaint::resize(&mut runs, scale, size);
        for panel in [false, true] {
            let key = card_key(10);
            for r in &runs {
                r.app.window.invoke_select(if panel { card_key(3).into() } else { "".into() });
                r.app.window.set_panel_open(panel);
            }
            update();
            repaint::same_everywhere(&mut runs, size, &format!("масштаб {scale}, панель {panel}: до отметки"));
            let clean = colours(runs[0].draw(size));
            for days in [12, 0] {
                for r in &runs {
                    set_mark(&r.app, &key, days);
                }
                update();
                repaint::same_everywhere(&mut runs, size, &format!("масштаб {scale}, панель {panel}: отметка {days}"));
                if days > 0 {
                    assert!(colours(runs[0].draw(size)) != clean, "масштаб {scale}: отметка нарисована");
                }
            }
        }
    }
}

// ---------- все разделы ----------

type Section = (&'static str, fn(&Jobs));

#[test]
fn silent_look() {
    let (windows, jobs) = install();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows));
    let sections: &[Section] = &[
        ("1: место отметки", a_mark_stands_after_priority_and_unread_and_before_the_counters),
        ("2: тесная карточка", a_tight_card_says_only_the_days_and_the_reader_hears_the_words),
        ("2: самая узкая", the_narrowest_card_keeps_priority_bubble_and_link_whole),
        ("3: число", the_toggle_counts_the_marked_cards_of_the_whole_board),
        ("3: нажатие мышью", pressed_it_leaves_only_the_marked_cards_and_again_brings_all_back),
        ("3: вместе с поиском и приоритетом", the_toggle_narrows_together_with_the_search_line_and_the_priority),
        ("3: перегруз", the_overload_sign_goes_by_the_visible_cards),
        ("3: клавиатура", the_toggle_is_reached_by_tab_and_pressed_by_space_and_enter),
        ("3: чтец экрана", a_screen_reader_presses_the_toggle),
        ("4: набор идёт за отметками", while_pressed_the_board_follows_the_marks),
        ("4: последняя отметка", when_the_last_mark_goes_the_toggle_releases_itself),
        ("4: фокус после последней", the_keyboard_returns_to_the_board_when_the_focused_toggle_goes),
        ("5: Esc", esc_closes_the_panel_then_releases_the_toggle_then_the_selection),
        ("5: Esc в поиске", esc_in_the_search_field_only_clears_it),
        ("6: стрелки и перенос", arrows_and_dragging_work_under_the_toggle),
        ("7: свой режим", the_own_mode_has_no_toggle_and_no_marks),
        ("7: только для чтения", a_read_only_board_has_no_toggle_and_no_marks),
        ("8: ширина окна", the_toolbar_with_the_toggle_fits_960_and_says_the_word_at_1280),
        ("9: перерисовка", the_mark_is_repainted_where_it_stands),
    ];
    let mut failed = Vec::new();
    for &(name, section) in sections {
        eprintln!("=== {name}");
        if catch_unwind(AssertUnwindSafe(|| section(&jobs))).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "упали разделы ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
