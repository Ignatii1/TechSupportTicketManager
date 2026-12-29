//! Строка «Ход» панели на экране (1.17.0, проверки 18–19 и 22): отрезки, кнопка дня, слова с «×» и линия дней — внутри панели и друг на друга
//! не налезают в окнах от 960 до 1920 точек, видны в светлой и тёмной теме, рисуются на месте так же, как с нуля. Что строка говорит и что
//! делает — `turn_card.rs`. Один `#[test]` — платформа окна одна; сценарии под `catch_unwind`. Имена и заявки придуманы.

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
use serde_json::{Value, json};
use slint::language::ColorScheme;
use slint::platform::Key;
use slint::{ComponentHandle, Global, PhysicalSize};
use ticketboard::MainWindow;
use turn::*;
use world::{Env, board_picture, card_key, run};

const WIDTHS: [u32; 7] = [960, 1090, 1100, 1240, 1280, 1366, 1920];
const THEMES: [(ColorScheme, &str); 2] = [(ColorScheme::Light, "светлая"), (ColorScheme::Dark, "тёмная")];
/// Дата, до которой ждут: на кнопке — «до 12.01», в строке — месяц словом.
const NO_SUCH_DAY: &str = "Дата: 12.01";

type Rgb = (u8, u8, u8);

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

fn hand(ours: bool, ago: u64, until: Option<u64>) -> Value {
    let at = (t0() - Days::new(ago)).and_hms_opt(10, 5, 33).unwrap().and_local_timezone(Local).unwrap();
    let mut hand = json!({"Ours": ours, "At": at.to_rfc3339()});
    if let Some(days) = until {
        hand["Until"] = (t0() + Days::new(days)).to_string().into();
    }
    json!({"HandTurn": hand})
}

/// 901 — отложена до дня, 902 — рукой, и ждут человека с длинным именем, 903 — ход назван разбором длинными словами, 904 — по последнему слову,
/// 905 — о ходе ничего не известно, 906 — «Готово».
fn cards(name: &str, jobs: &Jobs) -> Env {
    let with = |n: i32, extra: Value| Ticket { extra, ..silent(n, 12) };
    let tickets = vec![
        with(901, hand(false, 2, Some(9))),
        with(902, hand(false, 1, None)),
        silent(903, 12),
        silent(904, 12),
        Ticket { extra: json!({"IntraserviceId": null}), ..ticket(905, "InProgress", Vec::new()) },
        ticket(906, "Done", Vec::new()),
    ];
    let e = board(name, jobs, tickets, json!({}));
    answer(&e, 902, &format!("Заведующая складом Петрова-Лебединская, акт {}", dated(8)));
    answer(&e, 903, &format!("Петрова: акт сверки за декабрь, договор поставки и подписанный счёт от поставщика картриджей {}", dated(8)));
    pass(&e);
    e
}

fn window(e: &Env, width: u32, n: i32) -> String {
    size(e.app.window.window(), width, 900);
    e.app.window.invoke_select(card_key(n).into());
    update();
    format!("окно {width}, #{n}")
}

/// Части строки, что есть на экране: имя и место.
fn parts(w: &MainWindow) -> Vec<(String, Rect)> {
    let mut out = Vec::new();
    let mut add = |name: &str, role: Role| out.extend(look::find(w, name, role).iter().map(|el| (name.to_string(), rect(el))));
    let now = shown(w);
    add("Ход", Role::Text);
    add(MINE_SEGMENT, Role::RadioButton);
    add(WAIT_SEGMENT, Role::RadioButton);
    add(&now.back, Role::Button);
    add(TAKE_OFF, Role::Button);
    for day in days_shown(w) {
        add(&format!("Вернуться: {day}"), Role::Button);
    }
    out.extend(day_field(w).map(|r| (DAY_FIELD.to_string(), r)));
    out.extend(words_at(w, NO_SUCH_DAY).map(|r| (NO_SUCH_DAY.to_string(), r)));
    if !now.line.is_empty() {
        out.extend(look::inputs(w).into_iter().filter(|(text, _)| *text == now.line));
    }
    out
}

/// Всё внутри полей панели (16 точек), ничто ни на что не налезло, соседние строки — тоже.
fn fits(wrong: &mut Vec<String>, w: &MainWindow, at: &str) {
    let panel = look::place(w, "Заявка", Role::Complementary);
    let mut all = parts(w);
    for name in ["Приоритет", "Добавлена"] {
        all.extend(look::find(w, name, Role::Text).iter().map(|el| (name.to_string(), rect(el))));
    }
    for (i, (name, r)) in all.iter().enumerate() {
        if r.x < panel.x + 15.5 || r.right() > panel.right() - 15.5 {
            wrong.push(format!("{at}: «{name}» вне полей панели: {r:?}, панель {panel:?}"));
        }
        for (other, o) in &all[i + 1..] {
            if r.overlaps(o) {
                wrong.push(format!("{at}: «{name}» {r:?} налезла на «{other}» {o:?}"));
            }
        }
    }
}

fn open_days(w: &MainWindow) {
    if days_shown(w).is_empty() {
        look::click(w.window(), w, &shown(w).back, Role::Button);
        update();
    }
}

fn type_wrong_day(w: &MainWindow) {
    let (x, y) = day_field(w).expect("поле дня на экране").centre();
    look::click_at(w.window(), x, y);
    "31.02".chars().for_each(|c| look::key(w.window(), c.to_string(), false));
    look::key(w.window(), Key::Return, false);
    update();
}

// ---------- место ----------

fn the_row_and_its_line_fit_the_panel(jobs: &Jobs) {
    let e = cards("tl-row", jobs);
    let w = &e.app.window;
    let mut wrong = Vec::new();
    for width in WIDTHS {
        for (n, off) in [(901, true), (902, true), (903, false), (904, false), (905, false)] {
            let at = window(&e, width, n);
            fits(&mut wrong, w, &at);
            let all = parts(w);
            let find = |name: &str| all.iter().find(|(own, _)| own == name).map(|(_, r)| *r);
            let line = shown(w).line;
            let (words, cross, segment) = (find(&line).filter(|_| !line.is_empty()), find(TAKE_OFF), find(MINE_SEGMENT));
            if words.is_some() == (n == 905) || cross.is_some() != off {
                wrong.push(format!("{at}: слова {words:?}, «×» {cross:?}"));
            }
            // слова — под отрезками, с того же края; «×» — в конце слов, и нажать его можно
            if let (Some(words), Some(segment)) = (words, segment)
                && (words.y < segment.bottom() || (words.x - segment.x).abs() > 1.0)
            {
                wrong.push(format!("{at}: слова не под отрезками: {words:?} {segment:?}"));
            }
            if let (Some(words), Some(cross)) = (words, cross) {
                if cross.x < words.right() - 0.5 || cross.y > words.bottom() || cross.bottom() < words.y {
                    wrong.push(format!("{at}: «×» не в конце слов: {words:?} {cross:?}"));
                }
                if cross.w < 16.0 || cross.h < 16.0 {
                    wrong.push(format!("{at}: в «×» не попасть: {cross:?}"));
                }
            }
            // длинные слова — строками, а не за край
            if n == 903 && words.is_some_and(|r| r.h < 30.0) {
                wrong.push(format!("{at}: длинные слова разбора в одну строку: {words:?}"));
            }
        }
    }
    none_of(wrong);
}

fn the_days_fit_the_panel(jobs: &Jobs) {
    let e = cards("tl-days", jobs);
    let w = &e.app.window;
    let mut wrong = Vec::new();
    for width in WIDTHS {
        for n in [901, 904, 905] {
            let at = window(&e, width, n);
            open_days(w);
            let days = days_shown(w).len();
            if days < 3 || day_field(w).is_none() {
                wrong.push(format!("{at}: дней {days}, поле {:?}", day_field(w)));
                continue;
            }
            fits(&mut wrong, w, &at);
            let segments = look::place(w, MINE_SEGMENT, Role::RadioButton);
            let field = day_field(w).unwrap();
            // линия дней — под отрезками; в поле видно всю дату
            if parts(w).iter().any(|(name, r)| name.starts_with("Вернуться: ") && r.y < segments.bottom()) || field.y < segments.bottom()
            {
                wrong.push(format!("{at}: дни не под отрезками"));
            }
            if field.w < 40.0 {
                wrong.push(format!("{at}: поле для «12.01.2027» — {}", field.w));
            }
            type_wrong_day(w);
            let at = format!("{at}, не дата");
            match words_at(w, NO_SUCH_DAY) {
                Some(r) if r.y >= day_field(w).map_or(0.0, |f| f.bottom() - 1.0) => fits(&mut wrong, w, &at),
                said => wrong.push(format!("{at}: слова не под полем: {said:?}")),
            }
        }
    }
    none_of(wrong);
}

// ---------- цвет ----------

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

    /// Разброс яркости внутри: слова и значки на своём фоне.
    fn contrast(&self, r: Rect) -> i32 {
        let inside = (r.y as usize..r.bottom() as usize).flat_map(|y| (r.x as usize..r.right() as usize).map(move |x| (x, y)));
        let light = inside.map(|(x, y)| self.points[y * self.width + x]).map(|p| (i32::from(p.0) + i32::from(p.1) + i32::from(p.2)) / 3);
        let (low, high) = light.fold((255, 0), |(low, high), v| (low.min(v), high.max(v)));
        high - low
    }
}

/// Нажатый отрезок отличается от отпущенного, слова, «×», дни и ошибка читаются — в обеих темах.
fn everything_is_seen_in_both_themes(jobs: &Jobs) {
    let e = cards("tl-themes", jobs);
    let w = &e.app.window;
    let mut wrong = Vec::new();
    for (scheme, name) in THEMES {
        ticketboard::Palette::get(w).set_color_scheme(scheme);
        update();
        for (n, checked, released) in [(901, WAIT_SEGMENT, MINE_SEGMENT), (905, MINE_SEGMENT, WAIT_SEGMENT)] {
            let at = format!("{name}, {}", window(&e, 1280, n));
            let (on, off) = (look::place(w, checked, Role::RadioButton), look::place(w, released, Role::RadioButton));
            let picture = shot();
            // заливка — у левого края, мимо слов
            let ground = |r: Rect| picture.at(r.x + 4.0, r.centre().1);
            if ground(on) == ground(off) {
                wrong.push(format!("{at}: нажатый «{checked}» выглядит, как отпущенный: {:?}", ground(on)));
            }
            open_days(w);
            type_wrong_day(w);
            let picture = shot();
            for (part, r) in parts(w) {
                let least = if part == DAY_FIELD || part == TAKE_OFF { 50 } else { 80 };
                if picture.contrast(r) < least {
                    wrong.push(format!("{at}: «{part}» почти не видно — {}", picture.contrast(r)));
                }
            }
        }
    }
    none_of(wrong);
}

// ---------- перерисовка на месте ----------

/// На Windows рисуется только изменившееся: дни открыли, ошиблись, назвали день, сняли — картинка та же, что с нуля.
fn the_row_is_repainted_where_it_stands(_: &Jobs) {
    let mut runs = repaint::three_boards(&world::windows());
    let click = |r: &repaint::Run, name: &str, role: Role| look::click(r.app.window.window(), &r.app.window, name, role);
    type Step<'a> = (&'a str, &'a dyn Fn(&repaint::Run));
    for scale in [1.0f32, 1.25, 1.5] {
        let size = PhysicalSize::new((1280.0 * scale) as u32, (720.0 * scale) as u32);
        repaint::resize(&mut runs, scale, size);
        for r in &runs {
            // описание у неё длинное: до строки «Ход» — короткое
            r.app.window.invoke_select(card_key(10).into());
            r.app.window.invoke_edit_description("Не печатает".into());
            r.app.window.set_description_text("Не печатает".into());
        }
        let steps: [Step; 8] = [
            ("«Ждём»", &|r| click(r, WAIT_SEGMENT, Role::RadioButton)),
            ("дни открыты", &|r| click(r, BACK, Role::Button)),
            ("не дата", &|r| type_wrong_day(&r.app.window)),
            ("дни закрыты", &|r| look::key(r.app.window.window(), Key::Escape, false)),
            ("дни снова", &|r| click(r, BACK, Role::Button)),
            ("завтра", &|r| click(r, &format!("Вернуться: {}", days_shown(&r.app.window)[0]), Role::Button)),
            ("«Мой ход»", &|r| click(r, MINE_SEGMENT, Role::RadioButton)),
            ("снято", &|r| click(r, TAKE_OFF, Role::Button)),
        ];
        let mut last: Vec<Rgb> = Vec::new();
        for (step, act) in steps {
            runs.iter().for_each(act);
            // под мышью кнопка светится, а у трёх окон она одна и та же
            runs.iter().for_each(|r| look::move_to(r.app.window.window(), 5.0, 700.0));
            for _ in 0..3 {
                update();
                for r in &mut runs {
                    r.draw(size);
                }
            }
            repaint::same_everywhere(&mut runs, size, &format!("масштаб {scale}: {step}"));
            let points: Vec<Rgb> = runs[0].draw(size).iter().map(|p| (p.red, p.green, p.blue)).collect();
            assert!(points != last, "проверка сама: масштаб {scale}, «{step}» — на экране другое");
            last = points;
        }
    }
}

#[test]
fn turn_card_look() {
    run(&[
        ("18: строка в панели", the_row_and_its_line_fit_the_panel),
        ("19: дни в панели", the_days_fit_the_panel),
        ("18: обе темы", everything_is_seen_in_both_themes),
        ("22: перерисовка", the_row_is_repainted_where_it_stands),
    ]);
}
