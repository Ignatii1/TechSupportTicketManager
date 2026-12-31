//! «Чей ход» на доске (1.13.0) для проверок `turn_board` и `turn_look`: переписка на поддельном сервере, разбор заявки в папке
//! базы (`answers/<номер>.md`), заход выгрузки и что о ходе сказано на карточке и в строке «Ход» её панели (1.17.0). Подключается
//! `#[path = "common/turn_kit.rs"]` рядом с `mod common;`, `mod kit;`, `mod look;` и `mod world;`. Имена и заявки придуманы.

#![allow(dead_code)]

use crate::common::window::Jobs;
use crate::kit::{Setup, boot, card};
use crate::look::{self, Role};
use crate::world::{self, Env};
use chrono::{Days, NaiveDate};
use i_slint_backend_testing::ElementQuery;
use serde_json::{Value, json};
use slint::Model;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::time::Duration;
use ticketboard::MainWindow;

pub const ME: &str = "Я Сам";
pub const REQUESTER: &str = "Петрова Анна";
pub const COLLEAGUE: &str = "Кузнецова Ольга";
pub const EXECUTOR: &str = "Сидоров Семён";

/// «Сегодня» — одно на весь файл: от него считаются даты слов и разборов.
pub fn t0() -> NaiveDate {
    static DAY: OnceLock<NaiveDate> = OnceLock::new();
    *DAY.get_or_init(|| ticketboard::clock::now().date_naive())
}

/// «12 дней назад» с поправкой на прогон через полночь.
pub fn days(d: i64) -> i64 {
    d + (ticketboard::clock::now().date_naive() - t0()).num_days()
}

/// Открытое слово: кто и сколько дней назад.
pub fn said(who: &str, ago: u64, text: &str) -> Value {
    json!({"Date": format!("{}T10:05:33.25", t0() - Days::new(ago)), "Editor": who, "Comments": text, "IsPublic": true})
}

/// Переписка заявки на сервере — `events` по времени.
pub fn whisper(e: &Env, n: i32, events: &[Value]) {
    let fresh_first: Vec<&Value> = events.iter().rev().collect();
    let page = json!({"TaskLifetimes": fresh_first, "Statuses": [{"Id": 31, "Name": "Открыта"}],
        "Paginator": {"Count": events.len(), "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(n, page.to_string());
}

/// Написали, как на настоящем сервере: переписка и `Changed` — ближайший заход перепишет файл.
pub fn talk(e: &Env, n: i32, events: &[Value]) {
    static MINUTE: AtomicI64 = AtomicI64::new(1);
    whisper(e, n, events);
    let changed = chrono::DateTime::parse_from_rfc3339(world::CHANGED).unwrap() + chrono::Duration::minutes(MINUTE.fetch_add(1, SeqCst));
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == n).for_each(|r| r.changed = changed.to_rfc3339());
}

/// Дата в скобках, как её пишет разбор: «(28.12.2026)», `ago` дней назад.
pub fn dated(ago: u64) -> String {
    format!("({})", (t0() - Days::new(ago)).format("%d.%m.%Y"))
}

/// Разбор заявки в папке базы со строкой «**Ход:** …».
pub fn answer(e: &Env, n: i32, turn: &str) {
    let dir = e.base.join("answers");
    std::fs::create_dir_all(&dir).unwrap();
    crate::common::window::write_that_day(&dir.join(format!("{n}.md")), &format!("# {n}\n\n**Суть.** Выдуманная.\n\n**Ход:** {turn}\n"));
}

/// Заход выгрузки от начала до конца; и панель кнопок уже разместилась по новым числам — щелчок не попадёт в то, что сейчас подвинется.
#[track_caller]
pub fn pass(e: &Env) {
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    e.wait("присланное разобрано", || true);
    update();
}

/// Заявка `n` на доске: колонка, переписка до первого захода, прочие поля карточки.
pub struct Ticket {
    pub n: i32,
    pub status: &'static str,
    pub words: Vec<Value>,
    pub extra: Value,
}

pub fn ticket(n: i32, status: &'static str, words: Vec<Value>) -> Ticket {
    Ticket { n, status, words, extra: json!({}) }
}

/// Последним писал заявитель: ход за мной.
pub fn mine_turn(n: i32) -> Ticket {
    ticket(n, "InProgress", vec![said(REQUESTER, 12, "Не печатает")])
}

/// Последним писал я, `ago` дней назад: молчат.
pub fn silent(n: i32, ago: u64) -> Ticket {
    ticket(n, "InProgress", vec![said(ME, ago, "Проверьте")])
}

/// Последним писал кто-то третий: «пишет: Кузнецова О.», ни «ваш ход», ни «молчат».
pub fn nobodys(n: i32) -> Ticket {
    ticket(n, "InProgress", vec![said(COLLEAGUE, 12, "Посмотрю")])
}

/// Программа с этими заявками, доска на экране 1280×720; заходов ещё не было. Тихое чтение панели выключено.
pub fn board(name: &str, jobs: &Jobs, tickets: Vec<Ticket>, settings: Value) -> Env {
    let cards = tickets
        .iter()
        .map(|t| {
            let mut c = card(t.n, t.status);
            for (k, v) in t.extra.as_object().unwrap() {
                c[k] = v.clone();
            }
            c
        })
        .collect();
    let e = boot(name, jobs, Setup { cards, settings, ..Setup::default() });
    e.app.use_panel_pause(Duration::from_secs(3600));
    for t in &tickets {
        whisper(&e, t.n, &t.words);
    }
    e
}

/// Что сказано о ходе на карточке: полные слова, короткие и вид (0 нет, 1 наш, 2 ждём названного, 3 молчат, 4 пишет третий).
pub fn mark(e: &Env, n: i32) -> (String, String, i32) {
    let number = format!("#{n}");
    let columns = e.app.window.get_columns();
    let cards = columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>());
    let found = cards.into_iter().find(|c| c.number == number.as_str());
    found.map_or(("карточки нет".into(), String::new(), -1), |c| (c.mark.into(), c.mark_short.into(), c.mark_kind))
}

/// Номера карточек на доске по колонкам.
pub fn ids(e: &Env) -> [Vec<i32>; 4] {
    let columns = e.app.window.get_columns();
    std::array::from_fn(|i| columns.row_data(i).unwrap().cards.iter().map(|c| c.number.trim_start_matches('#').parse().unwrap()).collect())
}

pub fn label(n: i32) -> String {
    format!("#{n} Заявка {n}")
}

/// Что на экране: эти номера из `all`, чьи карточки видны.
pub fn on_screen(e: &Env, all: &[i32]) -> Vec<i32> {
    all.iter().copied().filter(|&n| !look::find(&e.app.window, &label(n), Role::ListItem).is_empty()).collect()
}

/// Имена видимых кнопок, начинающиеся с `start` («Мой ход», «Молчат»).
pub fn toggles(e: &Env, start: &str) -> Vec<String> {
    buttons(&e.app.window, start)
}

pub fn update() {
    slint::platform::update_timers_and_animations();
}

// ---------- строка «Ход» в панели (1.17.0) ----------

pub const MINE_SEGMENT: &str = "Ход: Мой ход";
pub const WAIT_SEGMENT: &str = "Ход: Ждём";
pub const BACK: &str = "Вернуться…";
pub const TAKE_OFF: &str = "Снять отметку";
/// Подсказка поля для своего дня.
pub const DAY_FIELD: &str = "дд.мм";

/// Что видно в строке «Ход» открытой панели; строки нет — всё пусто.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// Какой отрезок нажат: «мой» или «ждём».
    pub side: &'static str,
    /// Строка под отрезками: чей ход, словами, и кто это сказал.
    pub line: String,
    /// Что написано на кнопке дня: «Вернуться…» или «до 12.01».
    pub back: String,
    /// Есть ли «×» — снять отметку.
    pub off: bool,
}

/// Ход по словам в заявке или по самой карточке: снимать нечего, день не назван.
pub fn row(side: &'static str, line: impl Into<String>) -> Shown {
    Shown { side, line: line.into(), back: BACK.into(), off: false }
}

/// Ход, названный рукой.
pub fn row_by_hand(side: &'static str, line: impl Into<String>) -> Shown {
    Shown { off: true, ..row(side, line) }
}

pub fn shown(w: &MainWindow) -> Shown {
    let segment = |name| look::find(w, name, Role::RadioButton).pop();
    let on = |name| segment(name).map(|s| s.accessible_checked() == Some(true));
    let side = match (on(MINE_SEGMENT), on(WAIT_SEGMENT)) {
        (None, None) => "",
        (Some(true), Some(false)) => "мой",
        (Some(false), Some(true)) => "ждём",
        _ => "не понять",
    };
    let back = [BACK, "до "].iter().flat_map(|start| buttons(w, start)).collect::<Vec<_>>().join(" и ");
    // выделяемые тексты между отрезками и следующей строкой панели; поле дня — не строка
    let next = look::find(w, "Добавлена", Role::Text).first().map_or(f32::MAX, |label| look::rect(label).y);
    let top = segment(MINE_SEGMENT).map_or(f32::MAX, |s| look::rect(&s).bottom());
    let field = day_field(w);
    let lines: Vec<String> = look::inputs(w)
        .into_iter()
        .filter(|(_, r)| r.y > top - 1.0 && r.bottom() < next + 1.0 && Some(*r) != field)
        .map(|(text, _)| text)
        .collect();
    Shown { side, line: lines.join(" / "), back, off: !look::find(w, TAKE_OFF, Role::Button).is_empty() }
}

/// Имена видимых кнопок окна, начинающиеся с `start`.
fn buttons(w: &MainWindow, start: &str) -> Vec<String> {
    let start = start.to_string();
    let mut out: Vec<String> = ElementQuery::from_root(w)
        .match_predicate(move |el| {
            el.accessible_role() == Some(Role::Button) && el.accessible_label().is_some_and(|l| l.starts_with(start.as_str()))
        })
        .find_all()
        .iter()
        .filter(|el| el.size().width > 0.0 && el.size().height > 0.0)
        .map(|el| el.accessible_label().unwrap().to_string())
        .collect();
    out.dedup();
    out
}

/// Предложенные дни — как написаны на кнопках; линия дней закрыта — ничего.
pub fn days_shown(w: &MainWindow) -> Vec<String> {
    buttons(w, "Вернуться: ").iter().map(|name| name.trim_start_matches("Вернуться: ").to_string()).collect()
}

/// Поле для своего дня; линия дней закрыта — None.
pub fn day_field(w: &MainWindow) -> Option<look::Rect> {
    let field = ElementQuery::from_root(w)
        .match_predicate(|el| el.accessible_placeholder_text().is_some_and(|hint| hint == DAY_FIELD))
        .find_all()
        .into_iter()
        .map(|el| look::rect(&el));
    field.into_iter().find(|r| r.w > 0.0 && r.h > 0.0)
}

/// Где на экране сказаны эти слова, чем бы их ни нарисовали; нет их — None.
pub fn words_at(w: &MainWindow, words: &str) -> Option<look::Rect> {
    let words = words.to_string();
    ElementQuery::from_root(w)
        .match_predicate(move |el| [el.accessible_label(), el.accessible_value()].iter().flatten().any(|t| t.contains(words.as_str())))
        .find_all()
        .iter()
        .map(look::rect)
        .find(|r| r.w > 0.0 && r.h > 0.0)
}
