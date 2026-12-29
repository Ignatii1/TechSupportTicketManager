//! Доска по ходу на экране (1.17.0, проверки 10–12 и 17): кнопка вида в панели, шапки колонок, отметки «пора вернуться» и «пишет», слова
//! пустой колонки, подсветка под несомой карточкой — в окнах от 960 до 1920 точек, в светлой и тёмной теме, с панелью и без неё.
//! Смотрим по доступным именам, местам и пикселям; что где стоит — `turn_view.rs`. Один `#[test]` — платформа окна одна; сценарии под
//! `catch_unwind`. Имена и заявки придуманы.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/repaint_kit.rs"]
mod repaint;
#[path = "common/turn_kit.rs"]
mod turn;
#[path = "common/finder_world.rs"]
mod world;

use chrono::{Days, Local};
use common::window::Jobs;
use kit::size;
use look::{Rect, Role, rect};
use serde_json::json;
use slint::language::ColorScheme;
use slint::platform::PointerEventButton;
use slint::{ComponentHandle, Global, Model, PhysicalSize};
use std::time::Duration;
use turn::*;
use world::{Env, board_picture, card_key, run};

const TITLES: [&str; 4] = ["Мой ход", "Ждём", "Молчат", "Готово"];
const SWITCH: &str = "Доска по ходу (V)";
const NO_TURNS: &str = "Ваших ходов нет — все ждут ответа.";
const WIDTHS: [u32; 7] = [960, 1100, 1120, 1240, 1280, 1366, 1920];
const THEMES: [(ColorScheme, &str); 2] = [(ColorScheme::Light, "светлая"), (ColorScheme::Dark, "тёмная")];

type Rgb = (u8, u8, u8);

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

#[track_caller]
fn view(e: &Env, on: bool) {
    e.app.set_by_turn(on);
    update();
    assert_eq!(e.app.window.get_by_turn(), on, "проверка сама: доска по ходу");
}

fn theme(e: &Env, scheme: ColorScheme) {
    ticketboard::Palette::get(&e.app.window).set_color_scheme(scheme);
    update();
}

/// Окно такой ширины; панель открыта у карточки `n` или закрыта.
fn window(e: &Env, width: u32, panel: Option<i32>) -> String {
    size(e.app.window.window(), width, 720);
    e.app.window.invoke_select(panel.map_or_else(String::new, card_key).into());
    e.app.window.set_panel_open(panel.is_some());
    update();
    format!("окно {width}, панель {}", if panel.is_some() { "открыта" } else { "закрыта" })
}

// ---------- картинка ----------

struct Shot {
    points: Vec<Rgb>,
    width: usize,
}

fn shot() -> Shot {
    let (picture, width) = board_picture();
    Shot { points: picture.iter().map(|p| (p.red, p.green, p.blue)).collect(), width }
}

impl Shot {
    fn at(&self, x: f32, y: f32) -> Rgb {
        self.points[y as usize * self.width + x as usize]
    }

    fn cut(&self, r: Rect) -> Vec<Rgb> {
        let (x0, x1) = (r.x as usize, r.right() as usize);
        (r.y as usize..r.bottom() as usize)
            .flat_map(|y| (x0..x1).map(move |x| (x, y)))
            .map(|(x, y)| self.points[y * self.width + x])
            .collect()
    }
}

/// Цвет акцента темы: #0067c0 на светлой, #4cc2ff на тёмной.
fn accent(p: Rgb) -> bool {
    [(0x00, 0x67, 0xc0), (0x4c, 0xc2, 0xff)]
        .iter()
        .any(|a: &Rgb| a.0.abs_diff(p.0) <= 6 && a.1.abs_diff(p.1) <= 6 && a.2.abs_diff(p.2) <= 6)
}

/// Самое большое отличие синего от красного: у серого текста его нет, у акцента — больше ста.
fn blue(points: &[Rgb]) -> i32 {
    points.iter().map(|p| i32::from(p.2) - i32::from(p.0)).max().unwrap_or(0)
}

/// Разброс яркости: слова на своём фоне.
fn contrast(points: &[Rgb]) -> i32 {
    let light = points.iter().map(|p| (i32::from(p.0) + i32::from(p.1) + i32::from(p.2)) / 3);
    let (low, high) = light.fold((255, 0), |(low, high), v| (low.min(v), high.max(v)));
    high - low
}

// ---------- доска ----------

fn by_hand(n: i32, status: &'static str, ours: bool, ago: u64, until: Option<i64>) -> Ticket {
    let at = (t0() - Days::new(ago)).and_hms_opt(10, 5, 33).unwrap().and_local_timezone(Local).unwrap();
    let mut hand = json!({"Ours": ours, "At": at.to_rfc3339()});
    if let Some(days) = until {
        hand["Until"] = (t0() + chrono::Duration::days(days)).to_string().into();
    }
    Ticket { extra: json!({"HandTurn": hand}), ..ticket(n, status, Vec::new()) }
}

/// 901 — «ваш ход», 902 — «пишет: …», 903 — «пора вернуться», 904 — «ждём до …», 905 — «молчат 12 д», 906 — «ждём 6 д: …», 907 — «Готово».
fn kinds(name: &str, jobs: &Jobs) -> Env {
    let e = board(
        name,
        jobs,
        vec![
            mine_turn(901),
            nobodys(902),
            by_hand(903, "Inbox", false, 9, Some(-1)),
            by_hand(904, "Inbox", false, 9, Some(5)),
            silent(905, 12),
            silent(906, 12),
            ticket(907, "Done", Vec::new()),
        ],
        json!({}),
    );
    answer(&e, 906, &format!("Петрова {}", dated(6)));
    pass(&e);
    e
}

#[track_caller]
fn card_at(e: &Env, n: i32) -> Rect {
    look::place(&e.app.window, &label(n), Role::ListItem)
}

#[track_caller]
fn column_at(e: &Env, i: usize) -> Rect {
    look::place(&e.app.window, TITLES[i], Role::List)
}

/// Отметка на карточке заявки `n`: чтец слышит её полные слова в любой ширине.
#[track_caller]
fn mark_at(e: &Env, n: i32) -> Rect {
    let (card, text) = (card_at(e, n), mark(e, n).0);
    let found: Vec<Rect> = look::named(&e.app.window, &text).iter().map(rect).filter(|r| card.holds(r.centre().0, r.centre().1)).collect();
    assert_eq!(found.len(), 1, "на карточке #{n} ровно одна отметка «{text}»: {found:?}");
    found[0]
}

// ---------- панель кнопок ----------

const TOOLBAR: [(&str, Role); 10] = [
    ("Поиск по доске", Role::TextInput),
    ("Приоритет на доске", Role::Combobox),
    (SWITCH, Role::Button),
    ("Найти везде (Ctrl+K)", Role::Button),
    ("Новая заявка", Role::Button),
    ("Поиск заявок", Role::Button),
    ("Импорт моих заявок", Role::Button),
    ("Обновить статусы (F5)", Role::Button),
    ("База знаний", Role::Button),
    ("Настройки", Role::Button),
];

/// Кнопка вида помещается в панель в обоих видах; в прежнем рядом с ней — обе кнопки отбора, и они после неё.
fn the_button_fits_the_toolbar_at_every_width(jobs: &Jobs) {
    let mut tickets: Vec<Ticket> = (1001..1013).map(mine_turn).collect();
    tickets.extend((2001..2013).map(|n| silent(n, 12)));
    let e = board("vl-toolbar", jobs, tickets, json!({}));
    pass(&e);
    let mut wrong = Vec::new();
    for on in [false, true] {
        view(&e, on);
        let filters: &[&str] = if on { &[] } else { &["Мой ход · 12", "Молчат · 12"] };
        for width in WIDTHS {
            for panel in [None, Some(1001)] {
                let at = format!("{}, по ходу {on}", window(&e, width, panel));
                let mut names = TOOLBAR.to_vec();
                names.splice(3..3, filters.iter().map(|name| (*name, Role::Button)));
                let all: Vec<(&str, Rect)> = names.iter().map(|(n, r)| (*n, look::place(&e.app.window, n, *r))).collect();
                for (i, (name, r)) in all.iter().enumerate() {
                    if r.x < 0.0 || r.right() > width as f32 + 0.5 || r.y < 0.0 || r.bottom() > 48.5 {
                        wrong.push(format!("{at}: «{name}» вне панели: {r:?}"));
                    }
                    // и порядок слева направо — этот же
                    if all.get(i + 1).is_some_and(|(_, next)| next.x < r.right() - 0.5) {
                        wrong.push(format!("{at}: «{name}» {r:?} налез на «{}» {:?}", all[i + 1].0, all[i + 1].1));
                    }
                }
                // мерится место для набора; лупа и клавиша `/` — ещё 64
                if all[0].1.w + 64.0 < 160.0 {
                    wrong.push(format!("{at}: поле поиска уже 160: {}", all[0].1.w));
                }
                let button = all[2].1;
                // слова «По ходу» — где есть место: рядом с обеими кнопками отбора его меньше
                if button.w < 32.0 || (width >= if on { 1280 } else { 1920 } && button.w < 85.0) {
                    wrong.push(format!("{at}: на кнопке нет слов «По ходу»: {}", button.w));
                }
            }
        }
    }
    none_of(wrong);
}

fn the_button_has_its_own_icon_and_looks_pressed(jobs: &Jobs) {
    let e = kinds("vl-button", jobs);
    window(&e, 1920, None);
    let mut wrong = Vec::new();
    for (scheme, name) in THEMES {
        theme(&e, scheme);
        view(&e, false);
        // значок — 16 точек после поля в 10
        let icon = |label: &str| {
            let r = look::place(&e.app.window, label, Role::Button);
            Rect { x: r.x + 10.0, y: r.y + 8.0, w: 16.0, h: 16.0 }
        };
        let picture = shot();
        let own = picture.cut(icon(SWITCH));
        if contrast(&own) < 80 {
            wrong.push(format!("{name}: значка почти не видно — {}", contrast(&own)));
        }
        for other in ["Мой ход · 2", "Молчат · 2", "Найти везде (Ctrl+K)"] {
            if picture.cut(icon(other)) == own {
                wrong.push(format!("{name}: значок тот же, что у «{other}»"));
            }
        }
        // фон кнопки — у её левого края
        let button = look::place(&e.app.window, SWITCH, Role::Button);
        let ground = |s: &Shot| s.at(button.x + 5.0, button.centre().1);
        let released = ground(&picture);
        view(&e, true);
        let picture = shot();
        if ground(&picture) == released {
            wrong.push(format!("{name}: нажатая кнопка выглядит, как отпущенная: {released:?}"));
        }
        if blue(&picture.cut(icon(SWITCH))) < 100 {
            wrong.push(format!("{name}: значок нажатой — не цветом акцента"));
        }
    }
    none_of(wrong);
}

// ---------- отметки ----------

/// «Пора вернуться» — как «ваш ход»: акцентом и без часов. «Пишет» — серым, и перед словами не часы, а значок переписки.
fn the_new_marks_have_their_own_look(jobs: &Jobs) {
    let e = kinds("vl-marks", jobs);
    window(&e, 1920, None);
    let mut wrong = Vec::new();
    for on in [false, true] {
        view(&e, on);
        for (scheme, name) in THEMES {
            theme(&e, scheme);
            let picture = shot();
            let at = format!("{name}, по ходу {on}");
            for (n, bright) in [(901, true), (903, true), (902, false), (904, false), (905, false)] {
                let points = picture.cut(mark_at(&e, n));
                if (blue(&points) > 100) != bright {
                    wrong.push(format!("{at}: «{}» — {}", mark(&e, n).0, if bright { "не акцентом" } else { "акцентом" }));
                }
                if contrast(&points) < 80 {
                    wrong.push(format!("{at}: «{}» почти не видно — {}", mark(&e, n).0, contrast(&points)));
                }
            }
            // значок — первые 12 точек отметки, с четвёртой по высоте
            let icon = |n: i32| {
                let r = mark_at(&e, n);
                picture.cut(Rect { x: r.x, y: r.y + 4.0, w: 12.0, h: 12.0 })
            };
            let [wrote, clock, quiet] = [902, 904, 905].map(icon);
            if clock != quiet {
                wrong.push(format!("{at}: проверка сама: у «ждём до» и «молчат» — одни часы"));
            }
            if wrote == clock {
                wrong.push(format!("{at}: у «пишет» часы, а не переписка"));
            }
        }
    }
    theme(&e, ColorScheme::Light);
    // место под значок: у «пишет» — как у «молчат», у «пора вернуться» его нет
    let set = |kind: i32| {
        let cards = e.app.window.get_columns().row_data(0).unwrap().cards;
        let i = (0..cards.row_count()).find(|&i| cards.row_data(i).unwrap().key == card_key(901).as_str()).unwrap();
        let mut card = cards.row_data(i).unwrap();
        card.mark_kind = kind;
        cards.set_row_data(i, card);
        update();
        mark_at(&e, 901).w
    };
    let [ours, waits, wrote] = [1, 2, 4].map(set);
    if (wrote - waits).abs() > 0.5 || (wrote - ours - 15.0).abs() > 1.5 {
        wrong.push(format!("место под значок: наш {ours}, ждём {waits}, пишет {wrote}"));
    }
    none_of(wrong);
}

/// В тесной карточке — короткие слова, и они целиком между приоритетом и ↗. Дню («до 12.01») в самой тесной места может и не быть: тогда
/// отметки нет вовсе — обрезок «до 12.0» соврал бы (как «1» от «12 д»).
fn the_new_marks_are_short_on_a_tight_card(jobs: &Jobs) {
    let extra = json!({"Url": "https://hd.example/1", "Priority": "High"});
    let with = |t: Ticket| {
        let mut all = t.extra.clone();
        extra.as_object().unwrap().iter().for_each(|(k, v)| all[k] = v.clone());
        Ticket { extra: all, ..t }
    };
    let tickets = vec![
        with(nobodys(901)),
        with(by_hand(902, "Inbox", false, 9, Some(-1))),
        with(by_hand(903, "Inbox", false, 9, Some(5))),
        ticket(904, "InProgress", Vec::new()),
    ];
    let e = board("vl-tight", jobs, tickets, json!({}));
    pass(&e);
    view(&e, true);
    let mut wrong = Vec::new();
    let all = [901, 902, 903];
    window(&e, 1920, None);
    let full = all.map(|n| mark_at(&e, n).w);
    let at = window(&e, 1100, Some(904));
    assert!(column_at(&e, 0).w < 220.0, "проверка сама: тесная колонка");
    // «пишет», «ход» и «до 12.01» — заметно уже «пишет: Кузнецова О.», «пора вернуться» и «ждём до 12.01»
    for ((n, full), less) in all.into_iter().zip(full).zip([50.0, 40.0, 20.0]) {
        let inside = |name: &str| {
            let card = card_at(&e, n);
            look::named(&e.app.window, name).iter().map(rect).find(|r| card.holds(r.centre().0, r.centre().1))
        };
        let (badge, link) = (inside("Высокий").expect("приоритет"), inside("Открыть в Интрасервисе").expect("↗"));
        let Some(mark) = inside(&mark(&e, n).0) else {
            if n != 903 {
                wrong.push(format!("{at}, #{n}: отметки нет"));
            }
            continue;
        };
        if mark.w > full - less {
            wrong.push(format!("{at}, #{n}: коротко — {}, а целиком {full}", mark.w));
        }
        if mark.x < badge.right() || mark.right() > link.x + 0.5 {
            wrong.push(format!("{at}, #{n}: отметка не между приоритетом и ↗: {badge:?} {mark:?} {link:?}"));
        }
    }
    none_of(wrong);
}

// ---------- шапки и пустая колонка ----------

/// Название, число и подпись — внутри своей колонки и друг на друга не налезают; название целиком. В тесной колонке подпись «Готово» — глаз.
fn the_headers_fit_their_columns(jobs: &Jobs) {
    let e = kinds("vl-headers", jobs);
    view(&e, true);
    let mut wrong = Vec::new();
    window(&e, 1920, None);
    let whole = |i: usize| {
        let col = column_at(&e, i);
        look::named(&e.app.window, TITLES[i]).iter().map(rect).find(|r| col.holds(r.centre().0, r.centre().1) && r.h < 40.0).map(|r| r.w)
    };
    let titles: Vec<Option<f32>> = (0..4).map(whole).collect();
    let words = look::texts_starting(&e.app.window, "");
    for hint in ["посмотреть: 1", "с датой: 1", "от 5 д"] {
        if !words.iter().any(|w| w == hint) {
            wrong.push(format!("в широком окне нет подписи «{hint}»"));
        }
    }
    for width in WIDTHS {
        for panel in [None, Some(901)] {
            let at = window(&e, width, panel);
            for i in 0..4 {
                let col = column_at(&e, i);
                let head = Rect { h: 32.0, ..col };
                let parts = look::placed_in(&e.app.window, head);
                for (j, (text, r)) in parts.iter().enumerate() {
                    if r.x < col.x - 0.5 || r.right() > col.right() + 4.5 {
                        wrong.push(format!("{at}, «{}»: «{text}» вне колонки: {r:?} {col:?}", TITLES[i]));
                    }
                    if let Some((next, o)) = parts.get(j + 1)
                        && r.right() > o.x + 0.5
                    {
                        wrong.push(format!("{at}, «{}»: «{text}» налез на «{next}»: {r:?} {o:?}", TITLES[i]));
                    }
                }
                if whole(i) != titles[i] {
                    wrong.push(format!("{at}: название «{}» обрезано: {:?} вместо {:?}", TITLES[i], whole(i), titles[i]));
                }
            }
            let hint = e.app.window.get_columns().row_data(3).unwrap().hint.to_string();
            if look::find(&e.app.window, &hint, Role::Button).len() != 1 {
                wrong.push(format!("{at}: подпись «Готово» — одна кнопка «{hint}»"));
            }
        }
    }
    none_of(wrong);
}

/// «Ваших ходов нет…» — там же, где «Входящих нет», и целиком в колонке, сколько бы строк ни вышло.
fn the_words_of_an_empty_column_fit_it(jobs: &Jobs) {
    let e = board("vl-empty", jobs, vec![by_hand(901, "InProgress", false, 2, None)], json!({}));
    let box_of = |text: &str| look::named(&e.app.window, text).first().map(rect);
    window(&e, 1280, None);
    let former = box_of("Входящих нет — всё в работе.").expect("проверка сама: прежние слова");
    view(&e, true);
    let mut wrong = Vec::new();
    let now = box_of(NO_TURNS).expect("слова на экране");
    if (now.y - former.y).abs() > 0.5 || (now.x - former.x).abs() > 0.5 {
        wrong.push(format!("место не то же: {now:?} вместо {former:?}"));
    }
    for (scheme, name) in THEMES {
        theme(&e, scheme);
        for width in WIDTHS {
            for panel in [None, Some(901)] {
                let at = format!("{}, {name}", window(&e, width, panel));
                let (col, words) = (column_at(&e, 0), box_of(NO_TURNS));
                match words {
                    Some(r) if r.x >= col.x && r.right() <= col.right() + 0.5 && r.y > col.y + 32.0 && r.bottom() < col.bottom() => {
                        let seen = contrast(&shot().cut(r));
                        if seen < 80 {
                            wrong.push(format!("{at}: слов почти не видно — {seen}"));
                        }
                    }
                    words => wrong.push(format!("{at}: слова вне колонки: {words:?} {col:?}")),
                }
            }
        }
    }
    none_of(wrong);
}

// ---------- перенос ----------

fn carry(e: &Env, n: i32, to: (f32, f32)) {
    let w = e.app.window.window();
    let from = card_at(e, n).centre();
    look::move_to(w, from.0, from.1);
    look::button(w, from.0, from.1, PointerEventButton::Left, true);
    for (x, y) in [(from.0 + 10.0, from.1 + 5.0), ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), to, to] {
        look::move_to(w, x, y);
    }
}

/// Унести и вернуть на место: в свою колонку — ничего не сказать.
fn put_back(e: &Env, n: i32) {
    let (x, y) = card_at(e, n).centre();
    look::move_to(e.app.window.window(), x, y);
    look::button(e.app.window.window(), x, y, PointerEventButton::Left, false);
    update();
}

/// Колонка, что возьмёт карточку, подсвечена вся, и линии места в ней нет: порядок — программы. «Молчат» не подсвечена ни над пустым
/// местом, ни над карточкой.
fn the_whole_column_is_lit_and_no_line_is_drawn(jobs: &Jobs) {
    let tickets = vec![
        by_hand(901, "Inbox", true, 3, None),
        by_hand(902, "Inbox", true, 2, None),
        by_hand(911, "Inbox", false, 3, None),
        by_hand(912, "Inbox", false, 2, None),
        by_hand(921, "Inbox", false, 30, None),
        by_hand(922, "Inbox", false, 29, None),
        ticket(931, "Done", Vec::new()),
        ticket(932, "Done", Vec::new()),
    ];
    let e = board("vl-drag", jobs, tickets, json!({}));
    view(&e, true);
    let mut wrong = Vec::new();
    for (scheme, name) in THEMES {
        theme(&e, scheme);
        let quiet = shot();
        // над чем несут: колонка, её первая карточка (над серединой нижней половины) или пустое место; берёт ли
        for (column, card, takes) in [(1, 911, true), (3, 931, true), (2, 921, false)] {
            let c = card_at(&e, card);
            for (place, to) in
                [("над карточкой", (c.right() - 20.0, c.y + c.h * 0.8)), ("над пустым местом", (c.right() - 20.0, c.bottom() + 220.0))]
            {
                carry(&e, 901, to);
                let picture = shot();
                let col = column_at(&e, column);
                // мимо карточек и картинки под мышью: у левого края внизу и над названием
                let lit = |x: f32, y: f32| picture.at(x, y) != quiet.at(x, y);
                let got =
                    [lit(col.x + 20.0, col.bottom() - 12.0), lit(col.x + 20.0, col.y - 2.0), lit(col.right() - 20.0, col.bottom() - 60.0)];
                if got != [takes; 3] {
                    wrong.push(format!("{name}, «{}», {place}: подсвечена {got:?}, а должна — {takes}", TITLES[column]));
                }
                // просветы над карточкой и под ней: там была бы линия
                for y in [c.y - 5.0, c.y - 4.0, c.bottom() + 3.0, c.bottom() + 4.0] {
                    if accent(picture.at(c.x + 12.0, y)) {
                        wrong.push(format!("{name}, «{}», {place}: у карточки нарисована линия места", TITLES[column]));
                    }
                }
                // соседняя не подсвечена
                let other = column_at(&e, if column == 1 { 3 } else { 1 });
                if lit(other.x + 20.0, other.bottom() - 12.0) {
                    wrong.push(format!("{name}, «{}», {place}: подсвечена и соседняя", TITLES[column]));
                }
                put_back(&e, 901);
            }
        }
    }
    // а в прежнем виде линия — как была
    theme(&e, ColorScheme::Light);
    view(&e, false);
    let c = card_at(&e, 931);
    carry(&e, 901, (c.right() - 20.0, c.y + c.h * 0.2));
    if !accent(shot().at(c.x + 12.0, c.y - 4.0)) {
        wrong.push("прежний вид: линии места нет".into());
    }
    none_of(wrong);
}

// ---------- перерисовка на месте ----------

/// На Windows рисуется только изменившееся: вид включают и выключают, карточка переезжает — картинка та же, что с нуля.
fn the_view_is_repainted_where_it_stands(_: &Jobs) {
    let mut runs = repaint::three_boards(&world::windows());
    for scale in [1.0f32, 1.25, 1.5] {
        let size = PhysicalSize::new((1100.0 * scale) as u32, (720.0 * scale) as u32);
        repaint::resize(&mut runs, scale, size);
        let mut last: Vec<Rgb> = Vec::new();
        for (step, act) in [
            ("вид включён", (|r| r.app.set_by_turn(true)) as fn(&repaint::Run)),
            ("карточка в «Ждём»", |r| {
                r.app.window.invoke_select(card_key(10).into());
                r.app.window.set_panel_open(false);
                r.app.window.invoke_shift(1);
            }),
            ("и обратно", |r| r.app.window.invoke_shift(-1)),
            ("вид выключен", |r| r.app.set_by_turn(false)),
        ] {
            runs.iter().for_each(act);
            // карточка на новом месте создаётся, когда окно рисуют, и под глаза её подводит таймер в миллисекунду: у всех трёх окон он сработал
            for _ in 0..3 {
                std::thread::sleep(Duration::from_millis(5));
                update();
                for r in &mut runs {
                    r.draw(size);
                }
            }
            assert!(runs[0].app.window.get_by_turn() != (step == "вид выключен"), "проверка сама: {step}");
            repaint::same_everywhere(&mut runs, size, &format!("масштаб {scale}: {step}"));
            let points: Vec<Rgb> = runs[0].draw(size).iter().map(|p| (p.red, p.green, p.blue)).collect();
            assert!(points != last, "проверка сама: масштаб {scale}, «{step}» — на экране другое");
            last = points;
        }
    }
}

#[test]
fn turn_view_look() {
    run(&[
        ("17: кнопка в панели", the_button_fits_the_toolbar_at_every_width),
        ("10: значок и нажатая", the_button_has_its_own_icon_and_looks_pressed),
        ("11: новые отметки", the_new_marks_have_their_own_look),
        ("17: тесная карточка", the_new_marks_are_short_on_a_tight_card),
        ("17: шапки колонок", the_headers_fit_their_columns),
        ("17: пустая колонка", the_words_of_an_empty_column_fit_it),
        ("12: подсветка", the_whole_column_is_lit_and_no_line_is_drawn),
        ("17: перерисовка", the_view_is_repainted_where_it_stands),
    ]);
}
