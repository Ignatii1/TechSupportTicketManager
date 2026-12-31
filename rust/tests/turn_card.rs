//! Ход в карточке (1.17.0, docs/HISTORY.md «1.17.0», решения 5–7, проверки 18–22): строка «Ход» панели говорит, чей ход и кто это сказал, —
//! то же, что отметка на карточке, что бы её ни сдвинуло; ход и день возврата называют в ней и в меню карточки; в этот день программа один
//! раз скажет об этом. Слова строки и сами дни проверяет `tests/turns.rs`, место на экране — `turn_card_look.rs`.
//!
//! Сервер поддельный (`finder_world.rs`; где нужна запись — `reply_kit.rs`), окно без экрана; часы окна проверка переводит вперёд
//! (`reply::pass_time`). Один `#[test]`, сценарии под `catch_unwind`; `REPLY=часть имени` — только эти. Имена и заявки придуманы.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/reply_kit.rs"]
mod reply;
#[path = "common/turn_kit.rs"]
mod turn;
#[path = "common/finder_world.rs"]
mod world;

use chrono::{Datelike, Days, Local, NaiveDate};
use common::window::{Jobs, conversation_text};
use i_slint_backend_testing::ElementQuery;
use kit::{apply, reopen, size};
use look::{Role, rect};
use reply::{A, pass_time, run};
use serde_json::{Value, json};
use slint::platform::{Key, PointerEventButton};
use slint::{ComponentHandle, Model, SharedString};
use std::cell::RefCell;
use std::fmt::{Debug, Display};
use std::fs;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::board::Date;
use ticketboard::turns::days_ahead;
use turn::*;
use world::{Env, card_key};

// ---------- сверка ----------

/// Не то — в список: одна неудача не прячет следующих.
fn same<T: PartialEq + Debug>(out: &mut Vec<String>, what: impl Display, got: T, want: T) {
    if got != want {
        out.push(format!("{what}:\n      вышло {got:?}\n      ждали {want:?}"));
    }
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

fn says(out: &mut Vec<String>, e: &Env, what: impl Display, want: Shown) {
    same(out, what, shown(&e.app.window), want);
}

fn text(e: &Env, name: &str) -> String {
    fs::read_to_string(e.dir.join(name)).unwrap_or_else(|err| format!("({name}: {err})"))
}

/// `tickets.json`, каким доску записывают: карточка с этим ключом.
fn saved(e: &Env, n: i32) -> Value {
    e.app.save_now();
    let all: Vec<Value> = serde_json::from_str(&text(e, "tickets.json")).unwrap();
    all.into_iter().find(|t| t["Id"] == card_key(n)).unwrap_or_else(|| panic!("карточки {n} нет в tickets.json"))
}

/// Чей ход назван рукой и до какого дня: (наш ли, день); None — не назван.
fn hand_of(e: &Env, n: i32) -> Option<(bool, Option<String>)> {
    let card = saved(e, n);
    let turn = card.get("HandTurn")?;
    Some((turn["Ours"].as_bool()?, turn.get("Until").and_then(Value::as_str).map(String::from)))
}

/// `tickets.json` — уже такой, каким его пишет программа: сверять файлы до и после можно слово в слово.
fn rewrite(e: &Env, n: i32) {
    select(e, n);
    let title = e.app.window.get_title_text();
    for title in ["Другое".into(), title] {
        e.app.window.invoke_edit_title(title);
    }
    e.app.save_now();
}

/// Ничего не сделано: записывать нечего, доска в файле прежняя.
fn untouched(out: &mut Vec<String>, e: &Env, what: impl Display, before: &str) {
    same(out, format!("{what}: записывать нечего"), e.app.dirty(), false);
    e.app.save_now();
    same(out, format!("{what}: tickets.json цел"), text(e, "tickets.json") == before, true);
}

// ---------- дни ----------

fn noon(days: u64) -> Date {
    (t0() + Days::new(days)).and_hms_opt(12, 0, 0).unwrap().and_local_timezone(Local).unwrap().fixed_offset()
}

fn day(days: i64) -> NaiveDate {
    t0() + chrono::Duration::days(days)
}

/// «26.12» — `ago` дней назад.
fn ago(ago: i64) -> String {
    day(-ago).format("%d.%m").to_string()
}

fn today() -> String {
    ticketboard::clock::now().format("%d.%m").to_string()
}

fn spoken(day: NaiveDate) -> String {
    let months = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
    format!("{} {}", day.day(), months[day.month0() as usize])
}

/// «ждём до дня»: строка и кнопка.
fn put_off(until: NaiveDate, named: String) -> Shown {
    let line = format!("вернуться {} — отмечено вами {named}", spoken(until));
    Shown { back: format!("до {}", until.format("%d.%m")), ..row_by_hand("ждём", line) }
}

// ---------- доска ----------

/// Поле «HandTurn»: ход, названный рукой `ago` дней назад; `until` — через сколько дней вернуться (меньше нуля — день прошёл).
fn hand(ours: bool, ago: u64, until: Option<i64>) -> Value {
    let at = (t0() - Days::new(ago)).and_hms_opt(10, 5, 33).unwrap().and_local_timezone(Local).unwrap();
    let mut turn = json!({"Ours": ours, "At": at.to_rfc3339()});
    if let Some(days) = until {
        turn["Until"] = day(days).to_string().into();
    }
    json!({"HandTurn": turn})
}

fn by_hand(n: i32, status: &'static str, ours: bool, ago: u64, until: Option<i64>) -> Ticket {
    Ticket { extra: hand(ours, ago, until), ..ticket(n, status, Vec::new()) }
}

/// Последним писал я, `ago` дней назад.
fn told(n: i32, status: &'static str, ago: u64) -> Ticket {
    ticket(n, status, vec![said(ME, ago, "Проверьте")])
}

fn asked(n: i32, status: &'static str, ago: u64) -> Ticket {
    ticket(n, status, vec![said(REQUESTER, ago, "Не печатает")])
}

/// Карточка без номера.
fn own(t: Ticket) -> Ticket {
    let mut extra = t.extra;
    extra["IntraserviceId"] = Value::Null;
    Ticket { extra, ..t }
}

/// Все виды хода разом, заход уже был. О 909 и 910 ничего не известно (404), 912 — без номера.
#[track_caller]
fn kinds(name: &str, jobs: &Jobs, settings: Value) -> Env {
    let tickets = vec![
        asked(901, "InProgress", 12),
        nobodys(903),
        told(904, "Inbox", 1),
        told(905, "Waiting", 12),
        silent(906, 12),
        by_hand(907, "Waiting", false, 9, Some(5)),
        by_hand(908, "Inbox", false, 9, Some(-1)),
        ticket(909, "InProgress", Vec::new()),
        ticket(910, "Waiting", Vec::new()),
        ticket(911, "Done", vec![said(REQUESTER, 3, "Не печатает")]),
        own(by_hand(912, "InProgress", true, 2, None)),
        silent(913, 3),
    ];
    let e = board(name, jobs, tickets, settings);
    answer(&e, 906, &format!("Петрова {}", dated(6)));
    answer(&e, 913, &format!("мы, проверить журнал {}", dated(2)));
    e.world.errors.lock().unwrap().extend([909, 910].map(|n| (n, 404)));
    pass(&e);
    e
}

/// Что говорит строка у карточек `kinds`.
fn kinds_say() -> Vec<(i32, Shown)> {
    vec![
        (901, row("мой", format!("заявитель ждёт ответа с {}", ago(12)))),
        (903, row("мой", format!("пишет: Кузнецова О., {}", ago(12)))),
        (904, row("ждём", format!("последнее слово — ваше, {}", ago(1)))),
        (905, row("ждём", format!("молчат {} дней", days(12)))),
        (906, row("ждём", format!("ждём {} дней — из разбора: Петрова {}", days(6), dated(6)))),
        (907, put_off(day(5), ago(9))),
        (
            908,
            Shown {
                back: shown_back(-1), ..row_by_hand("мой", format!("пора вернуться: {} — отмечено вами {}", spoken(day(-1)), ago(9)))
            },
        ),
        (909, row("мой", "")),
        (910, row("ждём", "")),
        (911, Shown::default()),
        (912, row_by_hand("мой", format!("мой ход — отмечено вами {}", ago(2)))),
        (913, row("мой", format!("мой ход — из разбора: мы, проверить журнал {}", dated(2)))),
    ]
}

fn shown_back(until: i64) -> String {
    format!("до {}", day(until).format("%d.%m"))
}

// ---------- руки ----------

fn press(e: &Env, text: impl Into<SharedString>) {
    look::key(e.app.window.window(), text, false);
    update();
}

fn focus_board(e: &Env) {
    e.app.window.invoke_focus_board();
    update();
}

fn select(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
    update();
}

/// Щелчок по кнопке или отрезку строки «Ход»; нет её — так и сказать.
fn click(out: &mut Vec<String>, e: &Env, name: &str) {
    let w = &e.app.window;
    let role = if name.starts_with("Ход: ") { Role::RadioButton } else { Role::Button };
    match look::find(w, name, role).as_slice() {
        [one] => {
            let (x, y) = rect(one).centre();
            look::click_at(w.window(), x, y);
            update();
        }
        found => out.push(format!("щёлкнуть «{name}»: таких на экране {}", found.len())),
    }
}

/// Открыть или закрыть линию дней кнопкой, что бы на ней ни было написано.
fn toggle_days(out: &mut Vec<String>, e: &Env) {
    let name = shown(&e.app.window).back;
    click(out, e, &name);
}

/// Подписи дней — какие есть сегодня.
fn offered() -> Vec<String> {
    days_ahead(ticketboard::clock::now().date_naive()).into_iter().map(|d| d.label).collect()
}

/// Кнопка «завтра» — чем бы она ни была названа сегодня.
fn tomorrow_button() -> String {
    format!("Вернуться: {}", offered().first().map_or("завтра", |label| label.as_str()))
}

fn days_open(e: &Env) -> bool {
    !days_shown(&e.app.window).is_empty() || day_field(&e.app.window).is_some()
}

/// Набрать свой день и Enter.
fn type_day(out: &mut Vec<String>, e: &Env, text: &str) {
    let Some(field) = day_field(&e.app.window) else {
        return out.push(format!("набрать «{text}»: поля «{DAY_FIELD}» нет"));
    };
    let (x, y) = field.centre();
    look::click_at(e.app.window.window(), x, y);
    for c in text.chars() {
        press(e, c.to_string());
    }
    press(e, Key::Return);
}

/// Клавиши слышит доска: ↓ ведёт от карточки `n` к `next`.
fn board_hears(out: &mut Vec<String>, e: &Env, what: impl Display, next: i32) {
    press(e, Key::DownArrow);
    same(out, format!("{what}: ↓ слышит доска"), e.app.window.get_selected_key().to_string(), card_key(next));
}

/// Пауза панели перед чтением — не ноль: выбор карточки и открытие панели, как в программе, сливаются в одно чтение.
const READING: Duration = Duration::from_millis(20);

/// Открыть заявку: панель читает её сразу, и переписка с такими словами пришла.
#[track_caller]
fn read(e: &Env, n: i32, words: &str) {
    e.app.use_panel_pause(READING);
    select(e, n);
    e.wait(&format!("в панели переписка заявки {n}: «{words}»"), || {
        conversation_text(&e.app.window).contains(words)
    });
    e.app.use_panel_pause(Duration::from_secs(1_000_000));
}

#[track_caller]
fn reread(e: &Env, words: &str) {
    e.app.window.invoke_refresh_comments();
    e.wait(&format!("переписка пришла: «{words}»"), || conversation_text(&e.app.window).contains(words));
}

#[track_caller]
fn landed(e: &Env) {
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    e.wait("присланное разобрано", || true);
}

/// Началось ли что-то за это время: идёт — видно сразу, успело кончиться — видно по запросам.
fn begins(e: &Env, ms: u64) -> bool {
    e.fence();
    let before = e.paths().len();
    pass_time(ms);
    let running = e.app.auto_export_running() || e.app.auto_sync_running();
    e.fence();
    running || e.paths().len() > before
}

/// Пять секунд после последней правки — как у заметок.
const PAUSE: u64 = 5_000;

// ---------- 18. строка: где стоит и что говорит ----------

/// Подписи строк панели, сверху вниз.
fn labels(e: &Env) -> Vec<String> {
    let all = ["Статус", "Приоритет", "Ход", "Добавлена", "В колонке", "Интрасервис", "Исполнители"];
    let left = look::place(&e.app.window, "Статус", Role::Text).x;
    let mut found: Vec<(f32, String)> = Vec::new();
    for name in all {
        let here = look::find(&e.app.window, name, Role::Text);
        found.extend(here.iter().map(rect).filter(|r| (r.x - left).abs() < 0.5).map(|r| (r.y, name.to_string())));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|(_, name)| name).collect()
}

fn the_row_stands_right_under_the_priority(jobs: &Jobs) {
    let e = kinds("tc-place", jobs, json!({}));
    let mut out = Vec::new();
    let with = ["Статус", "Приоритет", "Ход", "Добавлена", "В колонке", "Интрасервис", "Исполнители"].map(String::from);
    let without = |gone: &[&str]| with.iter().filter(|l| !gone.contains(&l.as_str())).cloned().collect::<Vec<_>>();
    // 906 и 913 — ход назван разбором: прежней строки «Ход» под «Интрасервис» больше нет
    for n in [901, 906, 907, 909, 913] {
        select(&e, n);
        same(&mut out, format!("#{n}"), labels(&e), with.to_vec());
    }
    select(&e, 912);
    same(&mut out, "без номера", labels(&e), without(&["Интрасервис", "Исполнители"]));
    select(&e, 911);
    same(&mut out, "«Готово»", labels(&e), without(&["Ход"]));
    // отрезки и кнопка — в одну линию с подписью, слева направо
    select(&e, 907);
    let w = &e.app.window;
    let label = look::find(w, "Ход", Role::Text).first().map(rect);
    let parts = [(MINE_SEGMENT, Role::RadioButton), (WAIT_SEGMENT, Role::RadioButton), (shown_back(5).as_str(), Role::Button)]
        .map(|(name, role)| look::find(w, name, role).first().map(rect));
    match (label, parts) {
        (Some(label), [Some(my), Some(wait), Some(back)]) => {
            let level = [my, wait, back].iter().all(|r| (r.centre().1 - label.centre().1).abs() < 4.0);
            let order = label.right() <= my.x && my.right() <= wait.x && wait.right() <= back.x;
            same(&mut out, format!("в одну линию, слева направо: {label:?} {my:?} {wait:?} {back:?}"), (level, order), (true, true));
        }
        missing => out.push(format!("строки не хватает: {missing:?}")),
    }
    none_of(out);
}

/// В обоих видах доски — одно и то же, и с отметкой на карточке строка согласна.
fn the_row_says_whose_turn_it_is_and_who_said_so(jobs: &Jobs) {
    let mut out = Vec::new();
    for by_turn in [false, true] {
        let e = kinds("tc-kinds", jobs, json!({"BoardByTurn": by_turn}));
        for (n, want) in kinds_say() {
            select(&e, n);
            says(&mut out, &e, format!("по ходу {by_turn}, #{n}"), want);
        }
    }
    none_of(out);
}

/// Захода ещё не было — о ходе ничего не известно, но названное рукой строка знает.
fn before_the_first_pass_only_the_hand_is_known(jobs: &Jobs) {
    let e = board(
        "tc-early",
        jobs,
        vec![asked(901, "InProgress", 3), told(902, "Waiting", 12), by_hand(903, "Inbox", true, 2, None)],
        json!({}),
    );
    let mut out = Vec::new();
    for (n, want) in
        [(901, row("мой", "")), (902, row("ждём", "")), (903, row_by_hand("мой", format!("мой ход — отмечено вами {}", ago(2))))]
    {
        select(&e, n);
        says(&mut out, &e, format!("#{n}"), want);
    }
    none_of(out);
}

// ---------- 18. назвать и снять ----------

/// В какой колонке доски карточка.
fn column_of(e: &Env, n: i32) -> Option<usize> {
    let columns = e.app.window.get_columns();
    columns.iter().position(|c| c.cards.iter().any(|c| c.key == card_key(n).as_str()))
}

/// Дни в углу карточки: на доске по ходу — сколько он длится (решение 11); уже сказала отметка — пусто.
fn corner(e: &Env, n: i32) -> Option<String> {
    let columns = e.app.window.get_columns();
    columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>()).find(|c| c.key == card_key(n).as_str()).map(|c| c.age.to_string())
}

/// Нажали — что стало с ходом: `ours`, строка и место; прочее в карточке прежнее, другие карточки не тронуты.
fn named(out: &mut Vec<String>, e: &Env, what: &str, n: i32, act: impl FnOnce(&mut Vec<String>), ours: bool, line: &str) {
    let others = |e: &Env| -> Vec<Value> {
        e.app.save_now();
        let all: Vec<Value> = serde_json::from_str(&text(e, "tickets.json")).unwrap();
        all.into_iter().filter(|t| t["Id"] != card_key(n)).collect()
    };
    let without_turn = |mut card: Value| {
        card.as_object_mut().unwrap().remove("HandTurn");
        card
    };
    select(e, n);
    let (was, before, column) = (without_turn(saved(e, n)), others(e), column_of(e, n));
    act(out);
    same(out, format!("{what}: правка — её надо записать"), e.app.dirty(), true);
    same(out, format!("{what}: ход в файле"), hand_of(e, n), Some((ours, None)));
    says(out, e, what, row_by_hand(if ours { "мой" } else { "ждём" }, format!("{line} — отмечено вами {}", today())));
    same(out, format!("{what}: прочее в карточке"), without_turn(saved(e, n)), was);
    same(out, format!("{what}: другие карточки целы"), others(e) == before, true);
    let stands = if e.app.window.get_by_turn() { Some(usize::from(!ours)) } else { column };
    same(out, format!("{what}: колонка"), column_of(e, n), stands);
    if e.app.window.get_by_turn() {
        same(out, format!("{what}: дни в углу — о названном сейчас"), corner(e, n), Some("сегодня".into()));
    }
    same(out, format!("{what}: выбрана, панель открыта"), e.app.window.get_panel_open(), true);
}

/// Нажатие значит то же, что перенос по ходу: свой отрезок у «Мой ход» и «Ждём» — ничего, а из «Молчат» «Ждём» — ждать дальше.
fn a_press_names_the_turn(jobs: &Jobs) {
    // день у 907 остаётся; у 908 он настал, и ход и так мой
    let nothing = [
        (901, MINE_SEGMENT),
        (903, MINE_SEGMENT),
        (904, WAIT_SEGMENT),
        (907, WAIT_SEGMENT),
        (908, MINE_SEGMENT),
        (909, MINE_SEGMENT),
        (910, WAIT_SEGMENT),
        (912, MINE_SEGMENT),
        (913, MINE_SEGMENT),
    ];
    let first: &[(i32, bool, &str)] = &[
        (901, false, "ждём"),
        (903, false, "ждём"),
        (904, true, "мой ход"),
        (905, false, "ждём"), // молчат — и ждём дальше: дни заново
        (906, false, "ждём: Петрова"),
        (907, true, "мой ход"),
        (908, false, "ждём"),
        (909, false, "ждём"),
        (910, true, "мой ход"),
        (912, false, "ждём"),
        (913, false, "ждём"),
    ];
    let second: &[(i32, bool, &str)] = &[(905, true, "мой ход"), (906, true, "мой ход"), (904, true, "мой ход"), (904, false, "ждём")];
    let mut out = Vec::new();
    for by_turn in [false, true] {
        for (steps, quiet) in [(first, &nothing[..]), (second, &[])] {
            let e = kinds("tc-press", jobs, json!({"BoardByTurn": by_turn}));
            rewrite(&e, 901);
            let (before, says_now) = (text(&e, "tickets.json"), kinds_say());
            for &(n, name) in quiet {
                select(&e, n);
                click(&mut out, &e, name);
                let what = format!("по ходу {by_turn}, #{n} и так «{name}»");
                untouched(&mut out, &e, &what, &before);
                says(&mut out, &e, &what, says_now.iter().find(|(of, _)| *of == n).unwrap().1.clone());
            }
            for &(n, ours, line) in steps {
                let name = if ours { MINE_SEGMENT } else { WAIT_SEGMENT };
                let what = format!("по ходу {by_turn}, #{n} «{name}»");
                named(&mut out, &e, &what, n, |out| click(out, &e, name), ours, line);
            }
        }
    }
    none_of(out);
}

/// «×» возвращает то, что говорят слова заявки, разбор или сама карточка; нажимать его больше нечего.
fn the_cross_takes_the_hand_turn_off(jobs: &Jobs) {
    let mut out = Vec::new();
    for by_turn in [false, true] {
        let e = kinds("tc-cross", jobs, json!({"BoardByTurn": by_turn}));
        let says_now = kinds_say();
        let of = |n: i32| says_now.iter().find(|(of, _)| *of == n).unwrap().1.clone();
        // названное поверх слов и разбора снято — снова они
        for (n, name) in [(901, WAIT_SEGMENT), (905, MINE_SEGMENT), (906, MINE_SEGMENT), (909, WAIT_SEGMENT)] {
            select(&e, n);
            click(&mut out, &e, name);
            says_named(&mut out, &e, n);
            click(&mut out, &e, TAKE_OFF);
            let what = format!("по ходу {by_turn}, #{n}: назвали и сняли");
            same(&mut out, format!("{what}: правка"), e.app.dirty(), true);
            same(&mut out, format!("{what}: в файле"), hand_of(&e, n), None);
            says(&mut out, &e, &what, of(n));
        }
        // и день, что впереди или настал, и ход карточки без номера: о них больше ничего не известно
        for (n, want) in [
            (907, row("мой", "заявителю ещё никто не ответил")),
            (908, row("мой", "заявителю ещё никто не ответил")),
            (912, row("мой", "")),
        ] {
            select(&e, n);
            click(&mut out, &e, TAKE_OFF);
            let what = format!("по ходу {by_turn}, #{n}: сняли");
            same(&mut out, format!("{what}: в файле"), hand_of(&e, n), None);
            says(&mut out, &e, &what, want);
        }
    }
    none_of(out);
}

/// Проверка сама: ход назван рукой.
fn says_named(out: &mut Vec<String>, e: &Env, n: i32) {
    if !shown(&e.app.window).off {
        out.push(format!("#{n}: назвали ход, а снять его нечем"));
    }
}

/// Рукой назван давно, а решает уже не рука: снимать нечего, и день на кнопке не стоит.
fn a_hand_turn_that_is_over_has_nothing_to_take_off(jobs: &Jobs) {
    let with = |t: Ticket, who: &str, ago: u64| Ticket { words: vec![said(who, ago, "Слово")], ..t };
    let tickets = vec![
        with(by_hand(901, "InProgress", false, 6, None), REQUESTER, 2),
        with(by_hand(902, "InProgress", false, 6, Some(5)), REQUESTER, 2),
        with(by_hand(903, "InProgress", true, 6, None), ME, 2),
        // в свой день я написал: ждём с него, без дня
        with(by_hand(904, "InProgress", false, 6, Some(-2)), ME, 2),
        by_hand(905, "InProgress", false, 6, None),
    ];
    let e = board("tc-over", jobs, tickets, json!({}));
    answer(&e, 905, &format!("мы {}", dated(1)));
    pass(&e);
    let asked = row("мой", format!("заявитель ждёт ответа с {}", ago(2)));
    let wants = [
        (901, asked.clone()),
        (902, asked),
        (903, row("ждём", format!("последнее слово — ваше, {}", ago(2)))),
        (904, row_by_hand("ждём", format!("ждём — отмечено вами {}", ago(6)))),
        (905, row("мой", format!("мой ход — из разбора: мы {}", dated(1)))),
    ];
    let mut out = Vec::new();
    for (n, want) in wants {
        select(&e, n);
        says(&mut out, &e, format!("#{n}"), want);
    }
    none_of(out);
}

/// Правка: пишется через ту же паузу и начинает заход, как заметка, — `OPEN.md` скажет то же. Прочего — ни запроса, ни формы.
fn an_edit_is_saved_and_starts_a_pass(jobs: &Jobs) {
    let e = board("tc-pass", jobs, vec![asked(901, "InProgress", 3), own(ticket(902, "InProgress", Vec::new()))], json!({}));
    pass(&e);
    let open = || fs::read_to_string(e.base.join("OPEN.md")).unwrap_or_default();
    let mut out = Vec::new();
    type Step<'a> = (&'a str, &'a dyn Fn(&mut Vec<String>), &'a str);
    let until = (ticketboard::clock::now().date_naive() + Days::new(1)).format("ждём до %d.%m.%Y — отмечено на карточке").to_string();
    let steps: [Step; 5] = [
        ("отрезок", &|out| click(out, &e, WAIT_SEGMENT), "ждём — отмечено на карточке"),
        ("снова мой", &|out| click(out, &e, MINE_SEGMENT), "ход за нами — отмечено на карточке"),
        (
            "день кнопкой",
            &|out| {
                toggle_days(out, &e);
                click(out, &e, &tomorrow_button());
            },
            &until,
        ),
        ("сняли", &|out| click(out, &e, TAKE_OFF), "ход за нами: заявитель"),
        (
            "день набран",
            &|out| {
                toggle_days(out, &e);
                type_day(out, &e, &(ticketboard::clock::now() + Days::new(1)).format("%d.%m").to_string());
            },
            &until,
        ),
    ];
    for (what, act, line) in steps {
        select(&e, 901);
        act(&mut out);
        same(&mut out, format!("{what}: правка"), e.app.dirty(), true);
        same(&mut out, format!("{what}: заход — не сразу, и других запросов нет"), begins(&e, 0), false);
        pass_time(700);
        same(&mut out, format!("{what}: записано само"), e.app.dirty(), false);
        same(&mut out, format!("{what}: заход начался"), begins(&e, PAUSE), true);
        landed(&e);
        same(&mut out, format!("{what}: OPEN.md, строка «{line}»"), open().contains(line), true);
    }
    // открытая линия дней — ещё не правка
    select(&e, 901);
    toggle_days(&mut out, &e);
    same(&mut out, "открыли дни: записывать нечего", (e.app.dirty(), begins(&e, PAUSE)), (false, false));
    // у карточки без номера файла в базе нет — и заходу не с чего
    select(&e, 902);
    click(&mut out, &e, WAIT_SEGMENT);
    same(&mut out, "без номера: ход назван", hand_of(&e, 902), Some((false, None)));
    same(&mut out, "без номера: захода нет", begins(&e, PAUSE), false);
    // открытые в базу не идут — и заходу не с чего, как бы ход ни назвали
    e.app.window.invoke_select("".into());
    apply(&e, |s| (s.knowledge_open_tickets, s.auto_export_closed) = (false, true));
    for name in [TAKE_OFF.to_string(), WAIT_SEGMENT.to_string(), tomorrow_button()] {
        select(&e, 901);
        if name.starts_with("Вернуться: ") {
            toggle_days(&mut out, &e);
        }
        click(&mut out, &e, &name);
        same(
            &mut out,
            format!("открытые не выгружаются, «{name}»: правка есть, захода нет"),
            (e.app.dirty(), begins(&e, PAUSE)),
            (true, false),
        );
        e.app.save_now();
    }
    none_of(out);
}

/// Статус в Интрасервисе ход не трогает: форма, что предлагает его после переноса рукой, не открывается.
fn naming_a_turn_offers_no_status(jobs: &Jobs) {
    let status = |id: i32, name: &str| json!({"Id": id, "Name": name});
    let map = json!({"Inbox": status(reply::OPENED, "Открыта"), "InProgress": status(reply::CANCELLED, "Отменена"),
        "Waiting": status(reply::WAITS, reply::WAITS_NAME), "Done": status(reply::DONE, "Выполнена")});
    let mut out = Vec::new();
    for by_turn in [false, true] {
        let e = reply::boot("card-offer", jobs, json!({"AllowStatusWrite": true, "StatusOnMove": map, "BoardByTurn": by_turn}));
        e.select(A);
        let (column, before) = (e.column(A), e.paths());
        for name in [WAIT_SEGMENT, MINE_SEGMENT, BACK, "Вернуться: завтра", TAKE_OFF] {
            let role = if name.starts_with("Ход: ") { Role::RadioButton } else { Role::Button };
            let name = if name.starts_with("Вернуться: ") { tomorrow_button() } else { name.to_string() };
            match look::find(e.w(), &name, role).first().map(rect) {
                Some(r) => look::click_at(e.w().window(), r.centre().0, r.centre().1),
                None => out.push(format!("по ходу {by_turn}: «{name}» на экране нет")),
            }
            e.turn();
            same(&mut out, format!("по ходу {by_turn}, «{name}»: формы ответа нет"), e.is_open(), false);
        }
        if !by_turn {
            same(&mut out, "колонка прежняя", e.column(A), column);
        }
        same(&mut out, format!("по ходу {by_turn}: запросов нет"), e.paths(), before);
        e.puts(0, "ход — не запись в Интрасервис");
    }
    none_of(out);
}

// ---------- 19. дни ----------

fn the_days_open_and_close(jobs: &Jobs) {
    let e = board("tc-days", jobs, vec![mine_turn(901), mine_turn(902)], json!({}));
    rewrite(&e, 901);
    let before = text(&e, "tickets.json");
    let w = &e.app.window;
    let mut out = Vec::new();
    let mut open = |what: &str, want: bool| {
        let want = if want { (offered(), true) } else { (Vec::new(), false) };
        same(&mut out, what, (days_shown(w), day_field(w).is_some()), want);
    };
    let nothing = &mut Vec::new();
    focus_board(&e);
    open("сразу закрыты", false);
    toggle_days(nothing, &e);
    open("нажали «Вернуться…»", true);
    toggle_days(nothing, &e);
    open("нажали ещё раз", false);
    // Esc: сначала дни, потом панель
    toggle_days(nothing, &e);
    open("снова открыли", true);
    press(&e, Key::Escape);
    open("Esc", false);
    let panel = |what: &str, want: bool| assert_eq!(w.get_panel_open(), want, "{what}");
    panel("Esc закрыл дни, а не панель", true);
    // то же из поля
    toggle_days(nothing, &e);
    if let Some(field) = day_field(w) {
        look::click_at(w.window(), field.centre().0, field.centre().1);
        press(&e, "5");
    }
    open("пишут в поле", true);
    press(&e, Key::Escape);
    open("Esc из поля", false);
    panel("Esc из поля закрыл дни, а не панель", true);
    none_of(out);
    let mut out = Vec::new();
    untouched(&mut out, &e, "открывали и закрывали", &before);
    press(&e, Key::Escape);
    same(
        &mut out,
        "следующий Esc — панель: доска клавиши слышит",
        (w.get_panel_open(), w.get_selected_key() == card_key(901).as_str()),
        (false, true),
    );
    // открыли заново — поле пустое, а не с тем, что бросили
    select(&e, 901);
    toggle_days(&mut out, &e);
    let field = day_field(w);
    let typed = look::inputs(w).into_iter().find(|(_, r)| Some(*r) == field).map(|(text, _)| text);
    same(&mut out, "поле — пустое", typed, Some(String::new()));
    // выбрали другую карточку — дни были не о ней
    select(&e, 902);
    same(&mut out, "у другой карточки дни закрыты", days_open(&e), false);
    none_of(out);
}

/// Каждый предложенный день: «ждём» до него, линия закрыта, клавиши — у доски.
fn a_day_from_the_line_is_set(jobs: &Jobs) {
    let mut out = Vec::new();
    for by_turn in [false, true] {
        // другая карточка — следующая и в колонке, и в «Ждём»
        let e = board(
            "tc-choose",
            jobs,
            vec![mine_turn(901), by_hand(902, "InProgress", false, 1, Some(300))],
            json!({"BoardByTurn": by_turn}),
        );
        pass(&e);
        for d in days_ahead(ticketboard::clock::now().date_naive()) {
            let what = format!("по ходу {by_turn}, «{}»", d.label);
            select(&e, 901);
            toggle_days(&mut out, &e);
            click(&mut out, &e, &format!("Вернуться: {}", d.label));
            same(&mut out, format!("{what}: правка"), e.app.dirty(), true);
            same(&mut out, format!("{what}: в файле"), hand_of(&e, 901), Some((false, Some(d.day.to_string()))));
            same(&mut out, format!("{what}: линия закрылась"), days_open(&e), false);
            says(&mut out, &e, &what, put_off(d.day, today()));
            same(&mut out, format!("{what}: отметка"), mark(&e, 901).0, format!("ждём до {}", d.day.format("%d.%m")));
            same(&mut out, format!("{what}: колонка в файле"), saved(&e, 901)["Status"].clone(), json!("InProgress"));
            if by_turn {
                let got = (column_of(&e, 901), corner(&e, 901));
                same(&mut out, format!("{what}: где стоит, и в углу дней нет: день — в отметке"), got, (Some(1), Some(String::new())));
            }
            board_hears(&mut out, &e, &what, 902);
        }
        if days_shown(&e.app.window).is_empty() && offered().is_empty() {
            out.push("проверка сама: дней не предложено".into());
        }
    }
    none_of(out);
}

fn a_typed_day_is_set_by_enter(jobs: &Jobs) {
    let e = board("tc-typed", jobs, vec![mine_turn(901), mine_turn(902)], json!({}));
    let mut out = Vec::new();
    let tomorrow = ticketboard::clock::now().date_naive() + Days::new(1);
    let far = ticketboard::clock::now().date_naive() + Days::new(100);
    for (typed, want) in [
        (tomorrow.format("%d.%m").to_string(), tomorrow),
        (far.format(" %d.%m.%y ").to_string(), far),
        (tomorrow.format("%-d.%-m").to_string(), tomorrow),
        (far.format("%d.%m.%Y").to_string(), far),
    ] {
        let what = format!("набрали «{typed}»");
        select(&e, 901);
        toggle_days(&mut out, &e);
        type_day(&mut out, &e, &typed);
        same(&mut out, format!("{what}: в файле"), hand_of(&e, 901), Some((false, Some(want.to_string()))));
        same(&mut out, format!("{what}: линия закрылась"), days_open(&e), false);
        says(&mut out, &e, &what, put_off(want, today()));
        // цифры — в поле, а не клавиши приоритета; Enter — дню, а не панели
        same(
            &mut out,
            format!("{what}: приоритет и панель"),
            (e.app.window.get_panel().priority_level, e.app.window.get_panel_open()),
            (1, true),
        );
        board_hears(&mut out, &e, &what, 902);
    }
    none_of(out);
}

fn a_wrong_day_is_said_and_nothing_is_set(jobs: &Jobs) {
    let e = board("tc-wrong", jobs, vec![mine_turn(901), by_hand(902, "Waiting", false, 3, Some(5))], json!({}));
    pass(&e);
    rewrite(&e, 901);
    let before = text(&e, "tickets.json");
    let w = &e.app.window;
    let now = ticketboard::clock::now().date_naive();
    let messages = ["Такого дня нет. Например: 12.01", "Нужен день позже сегодняшнего", "Не дальше года"];
    let said = || messages.map(|message| words_at(w, message).is_some());
    let mut out = Vec::new();
    for n in [901, 902] {
        select(&e, n);
        let was = shown(w);
        for (typed, wrong) in [
            ("31.02".to_string(), 0),
            (now.format("%d.%m.%Y").to_string(), 1),
            ("завтра".into(), 0),
            ((now + Days::new(400)).format("%d.%m.%Y").to_string(), 2),
            (String::new(), 0),
        ] {
            let what = format!("#{n}, набрали «{typed}»");
            toggle_days(&mut out, &e);
            type_day(&mut out, &e, &typed);
            same(&mut out, format!("{what}: сказано"), said(), std::array::from_fn(|i| i == wrong));
            if let (Some(field), Some(message)) = (day_field(w), words_at(w, messages[wrong])) {
                same(&mut out, format!("{what}: слова под полем: {field:?} {message:?}"), message.y >= field.bottom() - 1.0, true);
            }
            same(&mut out, format!("{what}: линия открыта"), days_open(&e), true);
            untouched(&mut out, &e, &what, &before);
            press(&e, Key::Escape);
            same(
                &mut out,
                format!("{what}: Esc закрыл дни, а не панель, и слова ушли"),
                (days_open(&e), w.get_panel_open(), said()),
                (false, true, [false; 3]),
            );
            says(&mut out, &e, &what, was.clone());
        }
    }
    // ошиблись, поправили — слова ушли, день назван
    select(&e, 901);
    toggle_days(&mut out, &e);
    type_day(&mut out, &e, "31.02");
    (0..5).for_each(|_| press(&e, Key::Backspace));
    let tomorrow = now + Days::new(1);
    for c in tomorrow.format("%d.%m").to_string().chars() {
        press(&e, c.to_string());
    }
    press(&e, Key::Return);
    same(&mut out, "поправили: в файле", hand_of(&e, 901), Some((false, Some(tomorrow.to_string()))));
    same(&mut out, "поправили: слов об ошибке нет", said(), [false; 3]);
    // выбрали день кнопкой вместо набранного
    toggle_days(&mut out, &e);
    type_day(&mut out, &e, "31.02");
    let last = days_ahead(now).pop();
    click(&mut out, &e, &format!("Вернуться: {}", last.as_ref().map_or("", |d| d.label.as_str())));
    same(&mut out, "кнопкой после ошибки", hand_of(&e, 901), last.map(|d| (false, Some(d.day.to_string()))));
    toggle_days(&mut out, &e);
    same(&mut out, "открыли снова — ошибки нет", said(), [false; 3]);
    none_of(out);
}

/// Клавиатурой: дни — по порядку, за ними поле; перед ними — отрезки и кнопка. Пробел нажимает.
fn tab_goes_through_the_row_in_order(jobs: &Jobs) {
    // о них ничего не известно: строки под отрезками нет, и между ними и днями — ничего
    let e = board("tc-tab", jobs, vec![own(ticket(901, "InProgress", Vec::new())), own(ticket(902, "Waiting", Vec::new()))], json!({}));
    let w = &e.app.window;
    let mut out = Vec::new();
    // от поля дня — назад, на столько шагов, и пробел
    let back = |out: &mut Vec<String>, n: i32, steps: usize| {
        select(&e, n);
        if !days_open(&e) {
            toggle_days(out, &e);
        }
        let Some(field) = day_field(w) else { return out.push(format!("#{n}: поля дня нет")) };
        look::click_at(w.window(), field.centre().0, field.centre().1);
        (0..steps).for_each(|_| press(&e, Key::Backtab));
        press(&e, " ");
    };
    let days = days_ahead(ticketboard::clock::now().date_naive());
    for (i, d) in days.iter().rev().enumerate() {
        back(&mut out, 901, i + 1);
        same(&mut out, format!("{} назад от поля — «{}»", i + 1, d.label), hand_of(&e, 901), Some((false, Some(d.day.to_string()))));
        click(&mut out, &e, TAKE_OFF);
    }
    back(&mut out, 901, days.len() + 1);
    same(&mut out, "ещё шаг — сама кнопка: дни закрылись", (days_open(&e), hand_of(&e, 901)), (false, None));
    back(&mut out, 901, days.len() + 2);
    same(&mut out, "ещё шаг — «Ждём»", hand_of(&e, 901), Some((false, None)));
    back(&mut out, 902, days.len() + 3);
    same(&mut out, "ещё шаг — «Мой ход»", hand_of(&e, 902), Some((true, None)));
    none_of(out);
}

// ---------- 20. меню карточки ----------

/// Пункты открытого меню (и раскрытого в нём), как они нарисованы; черта — «---».
fn entries(e: &Env) -> Vec<String> {
    let items = ElementQuery::from_root(&e.app.window).match_type_name("MenuItem").find_all();
    items
        .iter()
        .map(|item| {
            let words = item.query_descendants().match_accessible_role(Role::Text).find_all();
            words.iter().filter_map(|t| t.accessible_label()).find(|t| !t.is_empty()).map_or("---".to_string(), String::from)
        })
        .collect()
}

/// Правая кнопка по карточке: её меню.
#[track_caller]
fn menu(e: &Env, n: i32) -> Vec<String> {
    let title = columns_title(e, n);
    let (x, y) = look::place(&e.app.window, &title, Role::ListItem).centre();
    let w = e.app.window.window();
    look::move_to(w, x, y);
    look::button(w, x, y, PointerEventButton::Right, true);
    look::button(w, x, y, PointerEventButton::Right, false);
    update();
    entries(e)
}

fn columns_title(e: &Env, n: i32) -> String {
    let columns = e.app.window.get_columns();
    let card =
        columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>()).find(|c| c.key == card_key(n).as_str()).expect("карточка на доске");
    if card.has_number { format!("{} {}", card.number, card.title) } else { card.title.into() }
}

/// Нажать пункт клавишами: ↓ до него — мимо черт — и Enter.
fn pick(out: &mut Vec<String>, e: &Env, items: &[String], name: &str) {
    let Some(at) = items.iter().position(|item| item == name) else {
        press(e, Key::Escape);
        return out.push(format!("в меню нет «{name}»: {items:?}"));
    };
    items[..=at].iter().filter(|item| *item != "---").for_each(|_| press(e, Key::DownArrow));
    press(e, Key::Return);
}

/// Меню карточки `n`: пункт, а в нём — ещё один.
fn choose(out: &mut Vec<String>, e: &Env, n: i32, path: &[&str]) {
    let mut seen = 0;
    let mut items = menu(e, n);
    for name in path {
        pick(out, e, &items[seen..], name);
        seen = items.len();
        items = entries(e);
        if items.len() < seen {
            return; // пункт нажат, меню закрылось
        }
    }
    if !entries(e).is_empty() {
        out.push(format!("#{n}, {path:?}: меню осталось открытым"));
        press(e, Key::Escape);
        press(e, Key::Escape);
    }
}

const FORMER_MENU: [&str; 10] = [
    "Во входящие",
    "В работу",
    "Ждёт ответа",
    "Готово",
    "---",
    "Открыть в Интрасервисе",
    "Копировать ссылку",
    "Обновить из Интрасервиса",
    "---",
    "Удалить",
];
const TURN_MENU: [&str; 4] = ["Мой ход", "Ждём", "Вернуться", TAKE_OFF];

fn the_menu_has_the_turn_beside_the_former_items(jobs: &Jobs) {
    let mut out = Vec::new();
    for by_turn in [false, true] {
        let e = kinds("tc-menu", jobs, json!({"BoardByTurn": by_turn}));
        size(e.app.window.window(), 1280, 1500);
        // снять есть что — у той, чей ход назван рукой; выбрана при этом другая
        for (n, chosen, off) in [
            (901, 907, false),
            (906, 908, false),
            (907, 901, true),
            (908, 906, true),
            (912, 901, true),
            (910, 912, false),
            (911, 901, false),
        ] {
            select(&e, chosen);
            let items = menu(&e, n);
            let what = format!("по ходу {by_turn}, #{n}");
            let former: Vec<&str> = items.iter().map(String::as_str).filter(|i| !TURN_MENU.contains(i)).collect();
            // черта вокруг новых пунктов — дело вкуса, прежние — на своих местах
            let words = |all: &[&str]| all.iter().filter(|i| **i != "---").map(|i| i.to_string()).collect::<Vec<_>>();
            // колонок «Входящие», «В работе», «Ждёт ответа» по ходу не видно — и переносить в них нечем
            same(&mut out, format!("{what}: прежние пункты"), words(&former), words(&FORMER_MENU[if by_turn { 3 } else { 0 }..]));
            let turn: Vec<&str> = items.iter().map(String::as_str).filter(|i| TURN_MENU.contains(i)).collect();
            // «Готово»: ждать нечего; по ходу «Мой ход» и «Ждём» возвращают из неё, в прежнем виде это делают колонки
            let many = match (n, by_turn) {
                (911, true) => 2,
                (911, false) => 0,
                _ => 3 + usize::from(off),
            };
            same(&mut out, format!("{what}: пункты хода"), turn, TURN_MENU[..many].to_vec());
            if n == 911 {
                press(&e, Key::Escape);
                continue;
            }
            // в «Вернуться» — те же дни
            pick(&mut out, &e, &items, "Вернуться");
            same(&mut out, format!("{what}: дни"), entries(&e).split_off(items.len().min(entries(&e).len())), offered());
            (0..3).for_each(|_| press(&e, Key::Escape));
            same(&mut out, format!("{what}: проверка сама: меню закрыто"), entries(&e), vec![]);
            select(&e, chosen);
            e.app.window.set_panel_open(true);
        }
    }
    none_of(out);
}

/// Пункт — о карточке под мышью, хоть выбрана другая; значит он то же, что отрезки и дни в панели.
fn the_menu_acts_on_the_clicked_card(jobs: &Jobs) {
    let mut out = Vec::new();
    for by_turn in [false, true] {
        let e = kinds("tc-menu-act", jobs, json!({"BoardByTurn": by_turn}));
        size(e.app.window.window(), 1280, 1500);
        let mut act = |chosen: i32, n: i32, path: &[&str], want: Option<(bool, Option<String>)>| {
            select(&e, chosen);
            let (was, before) = (hand_of(&e, chosen), saved(&e, n));
            choose(&mut out, &e, n, path);
            let what = format!("по ходу {by_turn}, выбрана #{chosen}, меню #{n}: {path:?}");
            same(&mut out, format!("{what}: под мышью"), hand_of(&e, n), want.clone());
            same(&mut out, format!("{what}: выбранная прежде"), hand_of(&e, chosen), was);
            same(&mut out, format!("{what}: колонка"), saved(&e, n)["Status"].clone(), before["Status"].clone());
            let ours = matches!(want, Some((true, _)));
            if by_turn && want.is_some() {
                same(&mut out, format!("{what}: где стоит"), column_of(&e, n), Some(usize::from(!ours)));
            }
        };
        act(907, 904, &["Мой ход"], Some((true, None)));
        act(912, 901, &["Ждём"], Some((false, None)));
        // молчат — и ждём дальше
        act(901, 905, &["Ждём"], Some((false, None)));
        act(907, 908, &[TAKE_OFF], None);
        act(904, 912, &["Ждём"], Some((false, None)));
        for d in days_ahead(ticketboard::clock::now().date_naive()) {
            act(904, 906, &["Вернуться", d.label.as_str()], Some((false, Some(d.day.to_string()))));
        }
        act(
            906,
            912,
            &["Вернуться", offered().first().map_or("завтра", |l| l.as_str())],
            Some((false, Some((ticketboard::clock::now().date_naive() + Days::new(1)).to_string()))),
        );
        // у «Мой ход» по слову заявителя пункт ничего не добавит; «ждём» со днём — тоже
        rewrite(&e, 903);
        let before = text(&e, "tickets.json");
        for (n, name) in [(903, "Мой ход"), (909, "Мой ход"), (907, "Ждём"), (910, "Ждём")] {
            choose(&mut out, &e, n, &[name]);
            untouched(&mut out, &e, format!("по ходу {by_turn}, меню #{n}: и так «{name}»"), &before);
        }
        select(&e, 907);
        says(&mut out, &e, "панель говорит о той, что под мышью", put_off(day(5), ago(9)));
    }
    none_of(out);
}

/// Меню — та же правка: пишется, начинает заход, в Интрасервис не идёт.
fn a_turn_from_the_menu_is_an_edit_too(jobs: &Jobs) {
    let e = board("tc-menu-pass", jobs, vec![asked(901, "InProgress", 3)], json!({}));
    pass(&e);
    let mut out = Vec::new();
    let label = offered().first().cloned().unwrap_or_default();
    for path in [vec!["Ждём"], vec!["Мой ход"], vec!["Вернуться", label.as_str()], vec![TAKE_OFF]] {
        choose(&mut out, &e, 901, &path);
        same(&mut out, format!("{path:?}: правка, а запросов пока нет"), (e.app.dirty(), begins(&e, 0)), (true, false));
        same(&mut out, format!("{path:?}: заход начался"), begins(&e, PAUSE), true);
        landed(&e);
        e.app.save_now();
    }
    none_of(out);
}

// ---------- 21. уведомление ----------

type Notes = Rc<RefCell<Vec<(String, String)>>>;

/// Что программа сказала у значка: заголовок и текст.
fn listen(e: &Env) -> Notes {
    let notes = Notes::default();
    let sink = notes.clone();
    e.app.use_notify(move |note| {
        sink.borrow_mut().push((note.title.clone(), note.text.clone()));
        true
    });
    notes
}

/// Сказанное с прошлого раза.
fn heard(notes: &Notes) -> Vec<(String, String)> {
    std::mem::take(&mut *notes.borrow_mut())
}

fn note(title: &str, text: &str) -> Vec<(String, String)> {
    vec![(title.to_string(), text.to_string())]
}

/// Один раз за запуск: на первой минуте — о днях, что настали или прошли, после полуночи — о новых.
fn the_day_is_said_once(jobs: &Jobs) {
    let tickets = [
        by_hand(901, "InProgress", false, 9, Some(0)),
        by_hand(902, "Inbox", false, 9, Some(1)),
        by_hand(903, "Waiting", false, 9, Some(3)),
        by_hand(904, "Waiting", false, 1, None),
        by_hand(905, "Waiting", true, 1, None),
    ];
    let mut out = Vec::new();
    for by_turn in [false, true] {
        let mut e = board("tc-note", jobs, tickets.iter().map(again).collect(), json!({"BoardByTurn": by_turn}));
        let notes = listen(&e);
        let (first, second) = (note("Вернуться к заявке #901", "Заявка 901"), note("Вернуться к заявке #902", "Заявка 902"));
        same(&mut out, "ещё не минута", heard(&notes), vec![]);
        let asked = (e.app.dirty(), e.paths());
        for (when, want) in [
            (0, first.clone()),
            (0, vec![]),
            (1, second.clone()),
            (1, vec![]),
            (2, vec![]),
            (3, note("Вернуться к заявке #903", "Заявка 903")),
            (4, vec![]),
        ] {
            e.app.tick_at(noon(when));
            same(&mut out, format!("по ходу {by_turn}, через {when} д"), heard(&notes), want);
        }
        e.fence();
        same(&mut out, "ни правки, ни запроса", (e.app.dirty(), e.paths()), asked);
        // следующий запуск скажет снова — если к карточке так и не вернулись
        reopen(&mut e, true);
        let notes = listen(&e);
        e.app.tick_at(noon(0));
        same(&mut out, "запустили заново", heard(&notes), first);
    }
    none_of(out);
}

fn again(t: &Ticket) -> Ticket {
    Ticket { n: t.n, status: t.status, words: t.words.clone(), extra: t.extra.clone() }
}

/// `tick` — тот же путь, что и в программе раз в минуту: настоящие часы.
fn the_minute_tick_says_it(jobs: &Jobs) {
    let e = board("tc-tick", jobs, vec![by_hand(901, "InProgress", false, 9, Some(-1))], json!({}));
    let notes = listen(&e);
    let mut out = Vec::new();
    e.app.tick();
    same(&mut out, "первая минута: день прошёл вчера", heard(&notes), note("Вернуться к заявке #901", "Заявка 901"));
    e.app.tick();
    same(&mut out, "вторая", heard(&notes), vec![]);
    none_of(out);
}

fn several_days_are_said_together(jobs: &Jobs) {
    // порядок один и тот же и по дням, и на доске
    let tickets = vec![
        by_hand(901, "Inbox", false, 9, Some(-2)),
        by_hand(902, "Inbox", false, 9, Some(-1)),
        by_hand(903, "Inbox", false, 9, Some(0)),
        own(by_hand(904, "Waiting", false, 9, Some(1))),
        by_hand(905, "Waiting", false, 9, Some(2)),
        own(by_hand(906, "Waiting", false, 9, Some(2))),
    ];
    let e = board("tc-several", jobs, tickets, json!({}));
    let notes = listen(&e);
    let mut out = Vec::new();
    e.app.tick_at(noon(0));
    same(&mut out, "три сразу", heard(&notes), note("Вернуться к заявкам: 3", "#901, #902, #903"));
    e.app.tick_at(noon(1));
    same(&mut out, "у карточки без номера — её название", heard(&notes), note("Вернуться к задаче", "Заявка 904"));
    e.app.tick_at(noon(2));
    let both = heard(&notes);
    let named = both.len() == 1 && both[0].0.starts_with("Вернуться к ") && both[0].0.ends_with(": 2");
    let listed = both.iter().any(|(_, text)| text.contains("#905") && text.contains("Заявка 906"));
    same(&mut out, format!("с номером и без — названы обе: {both:?}"), (named, listed), (true, true));
    none_of(out);
}

/// Молчит: «Готово», день впереди, снят, уже не в счёт, доска только для чтения.
fn no_day_no_words(jobs: &Jobs) {
    let done = Ticket { extra: by_hand(901, "Done", false, 9, Some(-1)).extra, ..ticket(901, "Done", Vec::new()) };
    let over = |n, who: &str| Ticket { words: vec![said(who, 1, "Слово")], ..by_hand(n, "InProgress", false, 9, Some(-1)) };
    let tickets = vec![
        done,
        by_hand(902, "Inbox", false, 9, Some(5)),
        by_hand(903, "Inbox", false, 9, Some(-1)),
        over(904, REQUESTER), // написали раньше — ждать нечего, день снят
        over(905, ME),        // в тот день я и написал
    ];
    let mut e = board("tc-silence", jobs, tickets, json!({}));
    pass(&e);
    let notes = listen(&e);
    let mut out = Vec::new();
    select(&e, 903);
    click(&mut out, &e, WAIT_SEGMENT);
    e.app.save_now();
    e.app.tick_at(noon(0));
    same(&mut out, "сказать не о ком", heard(&notes), vec![]);
    // доску держит другая копия: скажет она
    fs::write(e.dir.join("tickets.json"), Value::from(vec![json!({"Id": card_key(903), "Title": "Заявка 903", "Status": "Inbox", "IntraserviceId": 903, "HandTurn": hand(false, 9, Some(-1))["HandTurn"]})]).to_string()).unwrap();
    reopen(&mut e, false);
    let notes = listen(&e);
    [0, 1].iter().for_each(|d| e.app.tick_at(noon(*d)));
    same(&mut out, "только для чтения", heard(&notes), vec![]);
    reopen(&mut e, true);
    let notes = listen(&e);
    e.app.tick_at(noon(0));
    same(&mut out, "проверка сама: на своей доске — сказано", heard(&notes).len(), 1);
    none_of(out);
}

/// В том же запуске назвали новый день — о нём скажут тоже: программа живёт в трее неделями.
fn a_new_day_is_said_again(jobs: &Jobs) {
    let e = board("tc-anew", jobs, vec![by_hand(901, "Inbox", false, 9, Some(0))], json!({}));
    let notes = listen(&e);
    let mut out = Vec::new();
    e.app.tick_at(noon(0));
    same(&mut out, "первый день", heard(&notes).len(), 1);
    select(&e, 901);
    toggle_days(&mut out, &e);
    click(&mut out, &e, &tomorrow_button());
    e.app.tick_at(noon(0));
    same(&mut out, "новый впереди", heard(&notes), vec![]);
    e.app.tick_at(noon(1));
    same(&mut out, "новый настал", heard(&notes), note("Вернуться к заявке #901", "Заявка 901"));
    e.app.tick_at(noon(2));
    same(&mut out, "и больше ничего", heard(&notes), vec![]);
    none_of(out);
}

fn a_click_opens_the_card_or_the_board(jobs: &Jobs) {
    let mut out = Vec::new();
    let state = |e: &Env| {
        let w = &e.app.window;
        (w.get_selected_key().to_string(), w.get_panel_open(), w.get_dialog_open())
    };
    // одна: она выбрана и на виду, хоть и стоит далеко внизу; без номера — так же
    for (what, by_turn, bare) in [("прежний вид", false, false), ("по ходу", true, false), ("без номера", false, true)]
    {
        let mut tickets: Vec<Ticket> = (1001..1031).map(|n| ticket(n, "Inbox", Vec::new())).collect();
        let due = by_hand(901, "Inbox", false, 9, Some(-1));
        tickets.push(if bare { own(due) } else { due });
        let e = board("tc-click", jobs, tickets, json!({"BoardByTurn": by_turn}));
        let notes = listen(&e);
        e.app.tick_at(noon(0));
        same(&mut out, format!("{what}: проверка сама: сказано"), heard(&notes).len(), 1);
        e.app.window.invoke_notification_clicked();
        same(&mut out, format!("{what}: щелчок открыл карточку"), state(&e), (card_key(901), true, false));
        for _ in 0..5 {
            pass_time(20);
            let _ = look::inputs(&e.app.window);
        }
        let title = columns_title(&e, 901);
        same(&mut out, format!("{what}: она на виду"), look::find(&e.app.window, &title, Role::ListItem).len(), 1);
    }
    // несколько: ничего не выбрано — доску показал сам щелчок
    let e =
        board("tc-click-many", jobs, vec![by_hand(901, "Inbox", false, 9, Some(-1)), by_hand(902, "Inbox", false, 9, Some(-1))], json!({}));
    let notes = listen(&e);
    e.app.tick_at(noon(0));
    same(&mut out, "проверка сама: сказано о двух", heard(&notes).len(), 1);
    e.app.window.invoke_notification_clicked();
    same(&mut out, "щелчок по «заявкам: 2»", state(&e), (String::new(), false, false));
    none_of(out);
}

/// У значка одно уведомление, и щелчок — по последнему: и о дне, и о новостях автообновления сказано, а делает щелчок то, что сказано позже.
fn the_later_notification_wins_the_click(jobs: &Jobs) {
    let mut out = Vec::new();
    // закрытая на сервере — новость автообновления: щелчок спросит о переносе
    let news = |e: &Env| {
        e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 910).for_each(|r| r.status = 28);
        assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
        landed(e);
    };
    let closed = "Заявка закрыта в Интрасервисе".to_string();
    let titles = |notes: &Notes| heard(notes).into_iter().map(|n| n.0).collect::<Vec<_>>();
    let start = |name: &str, due: &[i32]| {
        let mut tickets: Vec<Ticket> = due.iter().map(|n| by_hand(*n, "Inbox", false, 9, Some(-1))).collect();
        tickets.push(ticket(910, "InProgress", Vec::new()));
        let e = board(name, jobs, tickets, json!({"AutoSyncSkipIds": []}));
        let notes = listen(&e);
        (e, notes)
    };
    let (e, notes) = start("tc-later-news", &[901]);
    e.app.tick_at(noon(0));
    news(&e);
    same(&mut out, "день, потом новости", titles(&notes), vec!["Вернуться к заявке #901".to_string(), closed.clone()]);
    e.app.window.invoke_notification_clicked();
    let state = |e: &Env| (e.app.window.get_selected_key().to_string(), e.app.window.get_dialog_open());
    same(&mut out, "щелчок — о новостях", state(&e), (String::new(), true));
    for (due, title, wanted) in
        [(&[901][..], "Вернуться к заявке #901", card_key(901)), (&[901, 902], "Вернуться к заявкам: 2", String::new())]
    {
        let (e, notes) = start("tc-later-day", due);
        news(&e);
        e.app.tick_at(noon(0));
        same(&mut out, "новости, потом день", titles(&notes), vec![closed.clone(), title.to_string()]);
        e.app.window.invoke_notification_clicked();
        same(&mut out, format!("щелчок — о дне, а не о новостях: «{title}»"), state(&e), (wanted, false));
    }
    none_of(out);
}

// ---------- 22. свой режим, только чтение, «Готово» ----------

/// Интрасервис выключен: слов «заявитель», «разбор» и «последнее слово» нет — только названное рукой, и назвать можно всё то же.
fn the_own_mode_knows_only_the_hand(jobs: &Jobs) {
    let mut e = kinds("tc-own", jobs, json!({}));
    apply(&e, |s| s.use_intraservice = false);
    update();
    let mut out = Vec::new();
    for reopened in [false, true] {
        if reopened {
            reopen(&mut e, true);
            e.app.use_client(None); // `reopen` даёт клиента всегда, а в своём режиме его нет
        }
        for (n, want) in kinds_say() {
            let want = match n {
                907 | 908 | 911 | 912 => want,
                905 | 910 => row("ждём", ""),
                _ => row("мой", ""),
            };
            select(&e, n);
            says(&mut out, &e, format!("запустили заново {reopened}, #{n}"), want);
        }
    }
    rewrite(&e, 901);
    let asked = e.paths();
    named(&mut out, &e, "«Ждём»", 912, |out| click(out, &e, WAIT_SEGMENT), false, "ждём");
    named(&mut out, &e, "«Мой ход»", 910, |out| click(out, &e, MINE_SEGMENT), true, "мой ход");
    select(&e, 901);
    toggle_days(&mut out, &e);
    let first = days_ahead(ticketboard::clock::now().date_naive()).into_iter().next();
    click(&mut out, &e, &format!("Вернуться: {}", first.as_ref().map_or("", |d| d.label.as_str())));
    says(&mut out, &e, "отложили", put_off(ticketboard::clock::now().date_naive() + Days::new(1), today()));
    click(&mut out, &e, TAKE_OFF);
    says(&mut out, &e, "сняли", row("мой", ""));
    // и из меню
    let day = days_ahead(ticketboard::clock::now().date_naive()).pop();
    choose(&mut out, &e, 903, &["Ждём"]);
    same(&mut out, "меню: «Ждём»", hand_of(&e, 903), Some((false, None)));
    choose(&mut out, &e, 903, &["Вернуться", day.as_ref().map_or("", |d| d.label.as_str())]);
    same(&mut out, "меню: день", hand_of(&e, 903), day.map(|d| (false, Some(d.day.to_string()))));
    choose(&mut out, &e, 903, &[TAKE_OFF]);
    same(&mut out, "меню: сняли", hand_of(&e, 903), None);
    same(&mut out, "заходить некуда", begins(&e, PAUSE), false);
    same(&mut out, "запросов не было", e.paths(), asked);
    // и о дне говорит
    let notes = listen(&e);
    e.app.tick_at(noon(0));
    same(&mut out, "день настал", heard(&notes), note("Вернуться к заявке #908", "Заявка 908"));
    apply(&e, |s| s.use_intraservice = true);
    update();
    pass(&e);
    select(&e, 905);
    says(&mut out, &e, "включили, заход", kinds_say().swap_remove(3).1);
    none_of(out);
}

fn a_read_only_board_shows_the_row_and_presses_nothing(jobs: &Jobs) {
    let mut e =
        board("tc-readonly", jobs, vec![by_hand(901, "InProgress", false, 2, None), by_hand(902, "Inbox", false, 2, Some(5))], json!({}));
    let before = text(&e, "tickets.json");
    reopen(&mut e, false);
    let mut out = Vec::new();
    for (n, want) in [(901, row_by_hand("ждём", format!("ждём — отмечено вами {}", ago(2)))), (902, put_off(day(5), ago(2)))]
    {
        select(&e, n);
        let now = shown(&e.app.window);
        // «×» может и не стоять вовсе
        same(&mut out, format!("#{n}: строка"), Shown { off: true, ..now.clone() }, want.clone());
        let mut names = vec![(MINE_SEGMENT, Role::RadioButton), (WAIT_SEGMENT, Role::RadioButton), (want.back.as_str(), Role::Button)];
        if now.off {
            names.push((TAKE_OFF, Role::Button));
        }
        for (name, role) in names {
            let Some(part) = look::find(&e.app.window, name, role).pop() else {
                out.push(format!("#{n}: «{name}» на экране нет"));
                continue;
            };
            same(&mut out, format!("#{n}: «{name}» недоступна"), part.accessible_enabled(), Some(false));
            let (x, y) = rect(&part).centre();
            look::click_at(e.app.window.window(), x, y);
            part.invoke_accessible_default_action();
            update();
            same(&mut out, format!("#{n}, «{name}»: дни не открылись"), days_open(&e), false);
        }
        for path in [&["Мой ход"][..], &["Ждём"], &[TAKE_OFF], &["Вернуться", offered().first().map_or("завтра", |l| l.as_str())]]
        {
            // пункт меню может быть, может не быть — но не сделает ничего
            choose(&mut Vec::new(), &e, n, path);
            (0..2).for_each(|_| {
                if !entries(&e).is_empty() {
                    press(&e, Key::Escape)
                }
            });
        }
        select(&e, n);
        same(&mut out, format!("#{n}: строка после всего"), shown(&e.app.window), now);
    }
    same(&mut out, "записывать нечего", e.app.dirty(), false);
    e.app.save_now();
    same(&mut out, "файл цел", text(&e, "tickets.json") == before, true);
    none_of(out);
}

/// «Готово» — хода нет; вернули — он снова по словам: названное и день «Готово» стёрло.
fn a_finished_card_has_no_row(jobs: &Jobs) {
    let e = kinds("tc-done", jobs, json!({}));
    let mut out = Vec::new();
    select(&e, 907);
    toggle_days(&mut out, &e);
    same(&mut out, "проверка сама: дни открыты", days_open(&e), true);
    e.app.window.invoke_move_to(3);
    update();
    says(&mut out, &e, "перенесли в «Готово»", Shown::default());
    same(&mut out, "и линии дней нет", days_open(&e), false);
    e.app.window.invoke_move_to(1);
    update();
    says(&mut out, &e, "вернули", row("мой", "заявителю ещё никто не ответил"));
    same(&mut out, "дни закрыты", days_open(&e), false);
    select(&e, 911);
    says(&mut out, &e, "давно готовая", Shown::default());
    none_of(out);
}

// ---------- всё, что сдвигает отметку, перерисовывает строку открытой панели ----------

/// Одна карточка открыта всё время; меняется то, что о ней известно.
fn the_open_panel_follows_the_mark(jobs: &Jobs) {
    let e = board("tc-follow", jobs, vec![told(901, "InProgress", 12), told(902, "InProgress", 1)], json!({"KnowledgeOpenTickets": true}));
    let mut out = Vec::new();
    read(&e, 901, "Проверьте"); // теперь на карточке есть и заявитель: по нему видно, чьё слово
    let mut then = |what: &str, act: &dyn Fn(), want: Shown| {
        act();
        update();
        says(&mut out, &e, what, want);
        same(
            &mut out,
            format!("{what}: панель — та же"),
            (e.app.window.get_panel_open(), e.app.window.get_selected_key() == card_key(901).as_str()),
            (true, true),
        );
    };
    let words = |events: &[Value], last: &str| {
        whisper(&e, 901, events);
        reread(&e, last);
    };
    let old = said(ME, 12, "Проверьте");
    then("захода не было", &|| (), row("мой", ""));
    then("заход", &|| pass(&e), row("ждём", format!("молчат {} дней", days(12))));
    then("порог 20", &|| apply(&e, |s| s.silent_days = 20), row("ждём", format!("последнее слово — ваше, {}", ago(12))));
    then("порог 5", &|| apply(&e, |s| s.silent_days = 5), row("ждём", format!("молчат {} дней", days(12))));
    then(
        "разбор",
        &|| {
            answer(&e, 901, &format!("Петрова: акт {}", dated(6)));
            pass(&e);
        },
        row("ждём", format!("ждём {} дней — из разбора: Петрова: акт {}", days(6), dated(6))),
    );
    then(
        "другой разбор",
        &|| {
            answer(&e, 901, &format!("мы, проверить {}", dated(6)));
            pass(&e);
        },
        row("мой", format!("мой ход — из разбора: мы, проверить {}", dated(6))),
    );
    then(
        "услышали моё слово",
        &|| words(&[old.clone(), said(ME, 4, "Проверил")], "Проверил"),
        row("ждём", format!("последнее слово — ваше, {}", ago(4))),
    );
    then(
        "услышали третьего",
        &|| words(&[old.clone(), said(ME, 4, "Проверил"), said(COLLEAGUE, 3, "Посмотрю")], "Посмотрю"),
        row("мой", format!("пишет: Кузнецова О., {}", ago(3))),
    );
    then(
        "услышали заявителя",
        &|| words(&[old.clone(), said(COLLEAGUE, 3, "Посмотрю"), said(REQUESTER, 2, "Не помогло")], "Не помогло"),
        row("мой", format!("заявитель ждёт ответа с {}", ago(2))),
    );
    // заявитель пишет в тот же день ещё раз: отметка та же — и строка та же; завтра — другой день
    then(
        "отметка прежняя, день другой",
        &|| words(&[old.clone(), said(REQUESTER, 2, "Не помогло"), said(REQUESTER, 1, "Так и не помогло")], "Так и не помогло"),
        row("мой", format!("заявитель ждёт ответа с {}", ago(1))),
    );
    then("заход по прежнему файлу", &|| pass(&e), row("мой", format!("заявитель ждёт ответа с {}", ago(1))));
    then("другая учётная запись: всё забыто", &|| apply(&e, |s| s.login = "other".into()), row("мой", ""));
    none_of(out);
}

/// Кто я, до захода неизвестно: новое слово снимает отметку — и строку, чья бы она ни была; карточка стоит по самой себе.
fn a_nameless_word_takes_the_line_away_too(jobs: &Jobs) {
    let with = |t: Ticket, who: &str| Ticket { words: vec![said(who, 1, "Слово")], ..t };
    let tickets = vec![
        with(by_hand(901, "InProgress", false, 4, None), REQUESTER),
        with(by_hand(902, "Waiting", true, 4, None), ME),
        with(by_hand(903, "InProgress", false, 4, Some(5)), REQUESTER),
    ];
    let e = board("tc-nameless", jobs, tickets, json!({}));
    let mut out = Vec::new();
    for (n, side) in [(901, "мой"), (902, "ждём"), (903, "мой")] {
        select(&e, n);
        same(&mut out, format!("#{n}: проверка сама: назван рукой"), shown(&e.app.window).off, true);
        e.app.window.invoke_select("".into());
        read(&e, n, "Слово");
        same(&mut out, format!("#{n}: отметка"), mark(&e, n).0, String::new());
        says(&mut out, &e, format!("#{n}: услышали слово"), row(side, ""));
    }
    pass(&e);
    for (n, want) in [
        (901, row("мой", format!("заявитель ждёт ответа с {}", ago(1)))),
        (902, row("ждём", format!("последнее слово — ваше, {}", ago(1)))),
        (903, row("мой", format!("заявитель ждёт ответа с {}", ago(1)))),
    ] {
        select(&e, n);
        says(&mut out, &e, format!("#{n}: заход"), want);
    }
    none_of(out);
}

/// Как о заявке узнают: что нажать и чего дождаться.
type Way = (&'static str, fn(&Env));
const WAYS: [Way; 3] = [
    ("F5", |e| {
        e.app.window.invoke_refresh_all();
        e.wait("F5 кончился", || !e.app.window.get_refreshing());
        e.app.window.invoke_dialog_close();
    }),
    ("⟳", |e| {
        e.app.window.invoke_sync();
        e.wait("⟳ кончился", || !e.app.window.get_syncing());
    }),
    ("автообновление", |e| {
        assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
        landed(e);
    }),
];

/// О ходе ничего не известно, и отметки нет — а сторона по статусу стала другой: отрезок в открытой панели — тоже.
fn a_new_status_changes_the_side(jobs: &Jobs) {
    let mut out = Vec::new();
    for (what, way) in WAYS {
        let e = board("tc-status", jobs, vec![ticket(901, "InProgress", Vec::new())], json!({"KnowledgeOpenTickets": false}));
        let turn = |status: i32| e.world.cards.lock().unwrap().iter_mut().for_each(|r| r.status = status);
        select(&e, 901);
        for (status, side) in [(31, "мой"), (38, "ждём"), (31, "мой")] {
            turn(status);
            way(&e);
            update();
            says(&mut out, &e, format!("{what}, статус {status}"), row(side, ""));
        }
        // перенесли из панели в «Ждёт ответа» — тоже по карточке
        e.app.window.invoke_move_to(2);
        update();
        says(&mut out, &e, format!("{what}: колонка «Ждёт ответа»"), row("ждём", ""));
    }
    none_of(out);
}

/// F5, ⟳ и автообновление приносят слово — строка в открытой панели о нём.
fn a_heard_word_reaches_the_row_by_every_way(jobs: &Jobs) {
    let mut out = Vec::new();
    for (what, way) in WAYS {
        let e = board("tc-ways", jobs, vec![told(901, "InProgress", 1)], json!({}));
        e.app.auto_sync_now(); // первая встреча автообновления с карточкой: переписку оно читает со второй
        landed(&e);
        pass(&e);
        read(&e, 901, "Проверьте");
        says(&mut out, &e, format!("{what}: проверка сама: заход"), row("ждём", format!("последнее слово — ваше, {}", ago(1))));
        talk(&e, 901, &[said(ME, 1, "Проверьте"), said(REQUESTER, 0, "Не помогло")]);
        way(&e);
        update();
        says(&mut out, &e, what, row("мой", format!("заявитель ждёт ответа с {}", ago(0))));
    }
    none_of(out);
}

fn midnight_reaches_the_row(jobs: &Jobs) {
    let e = board("tc-midnight", jobs, vec![by_hand(901, "Inbox", false, 2, Some(3)), by_hand(902, "Inbox", false, 2, None)], json!({}));
    let mut out = Vec::new();
    let waited = |line: &str| row_by_hand("ждём", format!("{line} — отмечено вами {}", ago(2)));
    let due = Shown {
        back: shown_back(3), ..row_by_hand("мой", format!("пора вернуться: {} — отмечено вами {}", spoken(day(3)), ago(2)))
    };
    let days: [(u64, i32, Shown); 6] = [
        (0, 901, put_off(day(3), ago(2))),
        (2, 901, put_off(day(3), ago(2))),
        (3, 901, due.clone()),
        (4, 901, due),
        (5, 902, waited("ждём 7 дней")),
        (6, 902, waited("ждём 8 дней")),
    ];
    let mut last = 0;
    for (when, n, want) in days {
        if last != n {
            select(&e, n); // дальше панель открыта, и трогает её только полночь
        }
        last = n;
        e.app.tick_at(noon(when));
        update();
        says(&mut out, &e, format!("через {when} д, #{n}"), want);
    }
    none_of(out);
}

/// Доска по ходу: клавиши и мышь называют ход — строка открытой панели о том же.
fn moving_the_card_in_the_view_reaches_the_row(jobs: &Jobs) {
    let e = board(
        "tc-move",
        jobs,
        vec![by_hand(901, "Inbox", true, 3, None), by_hand(902, "Inbox", false, 3, Some(5))],
        json!({"BoardByTurn": true}),
    );
    let mut out = Vec::new();
    let by_me = |ours: bool| {
        row_by_hand(if ours { "мой" } else { "ждём" }, format!("{} — отмечено вами {}", if ours { "мой ход" } else { "ждём" }, today()))
    };
    select(&e, 901);
    focus_board(&e);
    for (key, ours) in [(Key::RightArrow, false), (Key::LeftArrow, true)] {
        press(&e, key);
        says(&mut out, &e, format!("клавиша, мой {ours}"), by_me(ours));
    }
    let from = look::place(&e.app.window, &label(901), Role::ListItem).centre();
    let to = look::place(&e.app.window, "Ждём", Role::List);
    look::drag(e.app.window.window(), from, (to.centre().0, to.bottom() - 20.0));
    update();
    says(&mut out, &e, "мышью в «Ждём»", by_me(false));
    // чужую карточку унесли — строка о своей
    let from = look::place(&e.app.window, &label(902), Role::ListItem).centre();
    let to = look::place(&e.app.window, "Мой ход", Role::List);
    look::drag(e.app.window.window(), from, (to.centre().0, to.bottom() - 20.0));
    update();
    same(&mut out, "проверка сама: 902 — «Мой ход»", hand_of(&e, 902), Some((true, None)));
    if e.app.window.get_selected_key() == card_key(901).as_str() {
        says(&mut out, &e, "унесли другую", by_me(false));
    }
    none_of(out);
}

/// Назвали ход в карточке — на доске по ходу она переехала за край колонки: это рука, как ←/→, и доска едет за ней.
fn a_card_named_from_the_panel_is_brought_into_view(jobs: &Jobs) {
    // обе колонки длиннее экрана, и названная сейчас встаёт в конец
    let mut tickets: Vec<Ticket> = (0..30).map(|i| by_hand(1001 + i, "Inbox", true, 60 - i as u64, None)).collect();
    tickets.extend((0..30).map(|i| by_hand(2001 + i, "InProgress", false, 60 - i as u64, None)));
    let e = board("tc-reveal", jobs, tickets, json!({"BoardByTurn": true, "SilentDays": 300}));
    let mut out = Vec::new();
    let seen = |n: i32| {
        for _ in 0..5 {
            pass_time(20); // колонка прокручивается следующим шагом цикла событий
            let _ = look::inputs(&e.app.window);
        }
        let bottom = look::place(&e.app.window, "Готово", Role::List).bottom();
        look::find(&e.app.window, &label(n), Role::ListItem).iter().map(rect).any(|c| c.y >= 60.0 && c.bottom() <= bottom + 0.5)
    };
    select(&e, 1001);
    same(&mut out, "проверка сама: до нажатия видна", (seen(1001), column_of(&e, 1001)), (true, Some(0)));
    let tomorrow = tomorrow_button();
    type Step<'a> = (&'a str, &'a dyn Fn(&mut Vec<String>), usize);
    let steps: [Step; 4] = [
        ("«Ждём»", &|out| click(out, &e, WAIT_SEGMENT), 1),
        ("«Мой ход»", &|out| click(out, &e, MINE_SEGMENT), 0),
        (
            "завтра",
            &|out| {
                toggle_days(out, &e);
                click(out, &e, &tomorrow);
            },
            1,
        ),
        ("«×»", &|out| click(out, &e, TAKE_OFF), 0),
    ];
    for (what, act, column) in steps {
        act(&mut out);
        same(&mut out, format!("{what}: где стоит и видна ли"), (column_of(&e, 1001), seen(1001)), (Some(column), true));
    }
    none_of(out);
}

/// Ответил из карточки — строка говорит о моём слове, хотя захода ещё не было.
fn an_answer_from_the_card_reaches_the_row(jobs: &Jobs) {
    let e = reply::boot("card-answer", jobs, json!({"KnowledgeOpenTickets": true}));
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    e.wait("конец захода", || !e.app.auto_export_running());
    e.turn();
    let mut out = Vec::new();
    e.open(A);
    same(&mut out, "проверка сама: ждут меня", shown(e.w()).side, "мой");
    e.write("Лоток отрегулирован, проверьте печать");
    e.send();
    e.sent();
    e.wait("отметка сменилась", || e.card(A).mark.is_empty());
    same(&mut out, "ответил", shown(e.w()), row("ждём", format!("последнее слово — ваше, {}", today())));
    e.puts(1, "один ответ");
    none_of(out);
}

#[test]
fn turn_card() {
    run(&[
        ("18: место строки", the_row_stands_right_under_the_priority),
        ("18: что говорит", the_row_says_whose_turn_it_is_and_who_said_so),
        ("18: до первого захода", before_the_first_pass_only_the_hand_is_known),
        ("18: назвать", a_press_names_the_turn),
        ("18: снять", the_cross_takes_the_hand_turn_off),
        ("18: снимать нечего", a_hand_turn_that_is_over_has_nothing_to_take_off),
        ("18: правка", an_edit_is_saved_and_starts_a_pass),
        ("18: статус не предлагается", naming_a_turn_offers_no_status),
        ("19: открыть и закрыть", the_days_open_and_close),
        ("19: день с кнопки", a_day_from_the_line_is_set),
        ("19: свой день", a_typed_day_is_set_by_enter),
        ("19: не тот день", a_wrong_day_is_said_and_nothing_is_set),
        ("19: Tab", tab_goes_through_the_row_in_order),
        ("20: пункты меню", the_menu_has_the_turn_beside_the_former_items),
        ("20: меню — о той, что под мышью", the_menu_acts_on_the_clicked_card),
        ("20: меню — правка", a_turn_from_the_menu_is_an_edit_too),
        ("21: один раз", the_day_is_said_once),
        ("21: минута", the_minute_tick_says_it),
        ("21: несколько", several_days_are_said_together),
        ("21: сказать не о ком", no_day_no_words),
        ("21: новый день", a_new_day_is_said_again),
        ("21: щелчок", a_click_opens_the_card_or_the_board),
        ("21: последнее уведомление", the_later_notification_wins_the_click),
        ("22: свой режим", the_own_mode_knows_only_the_hand),
        ("22: только чтение", a_read_only_board_shows_the_row_and_presses_nothing),
        ("22: «Готово»", a_finished_card_has_no_row),
        ("панель: идёт за отметкой", the_open_panel_follows_the_mark),
        ("панель: слово до захода", a_nameless_word_takes_the_line_away_too),
        ("панель: новый статус", a_new_status_changes_the_side),
        ("панель: слово тремя путями", a_heard_word_reaches_the_row_by_every_way),
        ("панель: полночь", midnight_reaches_the_row),
        ("панель: перенос по ходу", moving_the_card_in_the_view_reaches_the_row),
        ("панель: названная — на виду", a_card_named_from_the_panel_is_brought_into_view),
        ("панель: ответ из карточки", an_answer_from_the_card_reaches_the_row),
    ]);
}
