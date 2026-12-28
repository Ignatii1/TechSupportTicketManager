//! «Чей ход» на экране (1.13.0, проверки 19–20): как стоит отметка в нижней строке карточки (полная и короткая формы, длинное имя,
//! цвет и часы) и помещаются ли в панели доски обе кнопки. Отметки приходят, как в программе, заходом выгрузки; смотрим по
//! доступным именам, местам и пикселям. Один `#[test]` — платформа окна одна; сценарии под `catch_unwind`.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/turn_kit.rs"]
mod turn;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::size;
use look::{Rect, Role, rect};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use turn::*;
use world::{Env, board_picture, card_key, run};

// ---------- карточка ----------

#[track_caller]
fn card_at(e: &Env, n: i32) -> Rect {
    look::place(&e.app.window, &label(n), Role::ListItem)
}

/// Элементы с этим именем внутри карточки заявки `n`.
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

/// Точки прямоугольника (масштаб 1).
fn cut(r: Rect) -> Vec<(u8, u8, u8)> {
    let (picture, width) = board_picture();
    let (x0, y0, x1, y1) = (r.x as usize, r.y as usize, r.right() as usize, r.bottom() as usize);
    (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).map(|(x, y)| picture[y * width + x]).map(|p| (p.red, p.green, p.blue)).collect()
}

/// Есть синие точки — цвет акцента (#0067c0 на светлой теме); серый вторичный текст их не даёт.
fn accented(r: Rect) -> bool {
    cut(r).iter().any(|&(red, _, blue)| i32::from(blue) - i32::from(red) > 100)
}

fn open_panel(e: &Env, width: u32, open: bool, other: i32) {
    size(e.app.window.window(), width, 720);
    e.app.window.invoke_select(if open { card_key(other).into() } else { "".into() });
    e.app.window.set_panel_open(open);
    update();
}

fn column_width(e: &Env) -> f32 {
    look::place(&e.app.window, "В работе", Role::List).w
}

/// Подменить на карточке только вид отметки: ширина скажет, рисуются ли часы.
fn set_kind(e: &Env, n: i32, text: &str, kind: i32) {
    for column in e.app.window.get_columns().iter() {
        for i in 0..column.cards.row_count() {
            let mut card = column.cards.row_data(i).unwrap();
            if card.key == card_key(n).as_str() {
                (card.mark, card.mark_short, card.mark_kind) = (text.into(), text.into(), kind);
                column.cards.set_row_data(i, card);
            }
        }
    }
    update();
}

/// 901 — «ваш ход», 902 — «ждём: Петрова», 903 — «ждём 6 д: Петрова», 904 — «молчат 12 д»; 905 — без отметки, для панели.
fn kinds(name: &str, jobs: &Jobs, extra: Value) -> Env {
    let with = |t: Ticket| Ticket { extra: extra.clone(), ..t };
    let e = board(
        name,
        jobs,
        vec![with(mine_turn(901)), with(silent(902, 12)), with(silent(903, 12)), with(silent(904, 12)), nobodys(905)],
        json!({}),
    );
    answer(&e, 902, "Петрова");
    answer(&e, 903, &format!("Петрова {}", dated(6)));
    e
}

fn words() -> [(i32, String); 4] {
    [
        (901, "ваш ход".into()),
        (902, "ждём: Петрова".into()),
        (903, format!("ждём {} д: Петрова", days(6))),
        (904, format!("молчат {} д", days(12))),
    ]
}

fn a_tight_card_shows_the_short_form_and_the_reader_hears_the_full_one(jobs: &Jobs) {
    let e = kinds("tl-tight", jobs, json!({"Url": "https://hd.example/1", "Priority": "High"}));
    pass(&e);
    open_panel(&e, 1920, false, 905);
    assert!(column_width(&e) >= 270.0, "проверка сама: широкая колонка");
    let full: Vec<f32> = words().iter().map(|(n, text)| only(&e, *n, text).w).collect();
    let badge = only(&e, 901, "Высокий").w;
    open_panel(&e, 1100, true, 905);
    assert!(column_width(&e) < 220.0, "проверка сама: тесная колонка");
    // короткие «ход», «ждём», «6 д», «12 д» заметно уже полных
    for ((n, text), (full, less)) in words().iter().zip(full.iter().zip([15.0, 35.0, 60.0, 30.0])) {
        let mark = only(&e, *n, text);
        let (priority, link) = (only(&e, *n, "Высокий"), only(&e, *n, "Открыть в Интрасервисе"));
        assert!(mark.w <= full - less, "#{n} «{text}»: в тесной коротко: {} а целиком {full}", mark.w);
        assert!(mark.x >= priority.right() && mark.right() <= link.x + 0.5, "#{n}: между приоритетом и ↗: {mark:?}");
        assert!((priority.w - badge).abs() <= 0.5 && (link.w - 24.0).abs() <= 0.5, "#{n}: приоритет и ↗ целы");
    }
}

fn a_narrow_card_with_unread_comments_is_short_too(jobs: &Jobs) {
    let e = kinds("tl-brief", jobs, json!({"Url": "https://hd.example/1", "UnreadComments": 2}));
    pass(&e);
    open_panel(&e, 1920, false, 905);
    let full: Vec<f32> = words().iter().map(|(n, text)| only(&e, *n, text).w).collect();
    open_panel(&e, 1100, false, 905);
    let width = column_width(&e);
    assert!((220.0..270.0).contains(&width), "проверка сама: колонка между тесной и широкой: {width}");
    for ((n, text), (full, less)) in words().iter().zip(full.iter().zip([15.0, 35.0, 60.0, 30.0])) {
        let (mark, unread) = (only(&e, *n, text), only(&e, *n, "2"));
        assert!(mark.w <= full - less, "#{n} «{text}»: рядом с непрочитанными — коротко: {} и {full}", mark.w);
        assert!(mark.x >= unread.right(), "#{n}: после непрочитанных: {unread:?} {mark:?}");
    }
}

fn my_turn_is_accented_and_has_no_clock_the_others_are_grey_with_it(jobs: &Jobs) {
    let e = kinds("tl-colour", jobs, json!({}));
    pass(&e);
    open_panel(&e, 1280, false, 905);
    let [ours, waits, long, quiet] = words().map(|(n, text)| only(&e, n, &text));
    assert!(accented(ours), "«ваш ход» — цветом акцента");
    for (what, r) in [("ждём", waits), ("ждём с днями", long), ("молчат", quiet)] {
        assert!(!accented(r), "«{what}» — вторичным цветом");
    }
    let mut widths = Vec::new();
    for kind in [1, 2, 3] {
        set_kind(&e, 901, "ваш ход", kind);
        widths.push(only(&e, 901, "ваш ход").w);
    }
    assert!((widths[1] - widths[0] - 15.0).abs() <= 1.5, "у «ждём» перед словами часы, у «вашего хода» — нет: {widths:?}");
    assert!((widths[2] - widths[1]).abs() <= 0.5, "виды 2 и 3 выглядят одинаково: {widths:?}");
}

/// Длинное имя обрезается с многоточием (около 130 точек), а приоритет, непрочитанные и ↗ остаются целыми.
fn a_long_name_is_cut_and_pushes_nothing_out(jobs: &Jobs) {
    let extra = json!({"Url": "https://hd.example/1", "Priority": "High", "UnreadComments": 99});
    let with = |n| Ticket { extra: extra.clone(), ..silent(n, 12) };
    let e = board("tl-name", jobs, vec![with(901), with(902), with(903), with(904), nobodys(905)], json!({}));
    let names = ["Константинопольский-Задунайский А.Б.", "Преображенский-Благовещенский-Новосельский Владимир", "Ли"];
    answer(&e, 901, names[0]);
    answer(&e, 902, names[1]);
    answer(&e, 903, names[2]);
    answer(&e, 904, &format!("{} {}", names[1], dated(6)));
    let parts = ["Высокий", "99", "Открыть в Интрасервисе"];
    const PLACES: [(u32, bool); 6] = [(1920, false), (1920, true), (1280, false), (1100, false), (1100, true), (960, false)];
    let places: Vec<_> = PLACES
        .into_iter()
        .map(|(width, panel)| {
            open_panel(&e, width, panel, 905);
            [901, 904].map(|n| parts.map(|p| only(&e, n, p)))
        })
        .collect();
    pass(&e);
    let text = |n: i32| mark(&e, n).0;
    assert_eq!(text(901), format!("ждём: {}", names[0]), "в модели и для чтеца — имя целиком");
    assert_eq!(text(904), format!("ждём {} д: {}", days(6), names[1]));
    for ((width, panel), before) in PLACES.into_iter().zip(places) {
        open_panel(&e, width, panel, 905);
        let at = format!("окно {width}, панель {panel}");
        for (n, before) in [901, 904].into_iter().zip(before) {
            let now = parts.map(|p| only(&e, n, p));
            assert_eq!(now, before, "{at}, #{n}: приоритет, непрочитанные и ↗ на своих местах");
            for m in inside(&e, n, &text(n)) {
                assert!(
                    m.x >= now[1].right() && m.right() <= now[2].x + 0.5,
                    "{at}, #{n}: отметка между непрочитанными и ↗: {m:?}, {now:?}, колонка {}",
                    column_width(&e)
                );
            }
        }
    }
    open_panel(&e, 1920, false, 905);
    let [long, longer, short] = [901, 902, 903].map(|n| only(&e, n, &text(n)).w);
    assert!((long - longer).abs() <= 1.0, "два длинных имени обрезаны по одной ширине: {long} и {longer}");
    // часы и «ждём: » — около 60 точек, имя — не больше 130
    assert!((150.0..=215.0).contains(&long), "имя занимает около 130 точек: вся отметка {long}");
    assert!(short <= long - 60.0, "короткое имя — по своей ширине: {short}");
}

// ---------- панель кнопок ----------

const TOOLBAR: [(&str, Role); 8] = [
    ("Новая заявка", Role::Button),
    ("Поиск заявок", Role::Button),
    ("Импорт моих заявок", Role::Button),
    ("Обновить статусы (F5)", Role::Button),
    ("Настройки", Role::Button),
    ("Найти везде (Ctrl+K)", Role::Button),
    ("Поиск по доске", Role::TextInput),
    ("Приоритет на доске", Role::Combobox),
];

const WIDTHS: [u32; 6] = [960, 1100, 1120, 1240, 1366, 1920];

/// Что не так в панели кнопок при этой ширине; `buttons` — имена переключателей, что должны быть.
fn toolbar_wrong(e: &Env, width: u32, panel: bool, buttons: &[&str]) -> (Vec<String>, Vec<f32>) {
    let at = format!("окно {width}, панель {panel}");
    let mut wrong = Vec::new();
    let mut all: Vec<(&str, Rect)> = TOOLBAR.iter().map(|(n, r)| (*n, look::place(&e.app.window, n, *r))).collect();
    let mut widths = Vec::new();
    for name in buttons {
        let r = look::place(&e.app.window, name, Role::Button);
        widths.push(r.w);
        all.push((name, r));
    }
    for (i, (name, r)) in all.iter().enumerate() {
        if r.x < 0.0 || r.right() > width as f32 + 0.5 || r.bottom() > 48.5 {
            wrong.push(format!("{at}: «{name}» вне панели: {r:?}"));
        }
        for (other, o) in &all[i + 1..] {
            if r.overlaps(o) {
                wrong.push(format!("{at}: «{name}» {r:?} налез на «{other}» {o:?}"));
            }
        }
    }
    // мерится место для набора; лупа и клавиша `/` — ещё 64
    let search = all[6].1.w;
    if search + 64.0 < 160.0 {
        wrong.push(format!("{at}: поле поиска уже 160: {search}"));
    }
    (wrong, widths)
}

fn crowd(name: &str, jobs: &Jobs, quiet: bool) -> Env {
    let mut tickets: Vec<Ticket> = (1001..1013).map(mine_turn).collect();
    if quiet {
        tickets.extend((2001..2013).map(|n| silent(n, 12)));
    }
    board(name, jobs, tickets, json!({}))
}

fn both_buttons_fit_the_toolbar_at_every_width(jobs: &Jobs) {
    let e = crowd("tl-width", jobs, true);
    pass(&e);
    let buttons = ["Мой ход · 12", "Молчат · 12"];
    let mut wrong = Vec::new();
    for width in WIDTHS {
        for panel in [false, true] {
            open_panel(&e, width, panel, 1001);
            let (out, w) = toolbar_wrong(&e, width, panel, &buttons);
            wrong.extend(out);
            // сжаты — значок и число, и обе сразу
            if (w[0] < 75.0) != (w[1] < 75.0) || w.iter().any(|w| *w < 32.0) {
                wrong.push(format!("окно {width}, панель {panel}: кнопки в разном виде: {w:?}"));
            }
            if width == 1920 && w.iter().any(|w| *w < 100.0) {
                wrong.push(format!("окно {width}, панель {panel}: в широком окне — со словами: {w:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

fn my_turn_alone_fits_too(jobs: &Jobs) {
    let e = crowd("tl-width-one", jobs, false);
    pass(&e);
    assert_eq!(toggles(&e, "Молчат"), [""; 0], "проверка сама: молчащих нет");
    let mut wrong = Vec::new();
    for width in WIDTHS {
        open_panel(&e, width, false, 1001);
        wrong.extend(toolbar_wrong(&e, width, false, &["Мой ход · 12"]).0);
    }
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

fn my_turn_has_its_own_icon_not_the_clock(jobs: &Jobs) {
    let e = crowd("tl-icon", jobs, true);
    pass(&e);
    open_panel(&e, 1920, false, 1001);
    // значок — 16 точек после поля в 10
    let icon = |name: &str| {
        let r = look::place(&e.app.window, name, Role::Button);
        cut(Rect { x: r.x + 10.0, y: r.y + 8.0, w: 16.0, h: 16.0 })
    };
    let (mine, clock) = (icon("Мой ход · 12"), icon("Молчат · 12"));
    assert!(mine.iter().any(|p| *p != mine[0]), "значок нарисован");
    assert!(mine != clock, "значок не часы");
}

#[test]
fn turn_look() {
    run(&[
        ("19: тесная карточка", a_tight_card_shows_the_short_form_and_the_reader_hears_the_full_one),
        ("19: рядом с непрочитанными", a_narrow_card_with_unread_comments_is_short_too),
        ("19: цвет и часы", my_turn_is_accented_and_has_no_clock_the_others_are_grey_with_it),
        ("19: длинное имя", a_long_name_is_cut_and_pushes_nothing_out),
        ("20: обе кнопки в панели", both_buttons_fit_the_toolbar_at_every_width),
        ("20: одна «Мой ход»", my_turn_alone_fits_too),
        ("20: значок", my_turn_has_its_own_icon_not_the_clock),
    ]);
}
