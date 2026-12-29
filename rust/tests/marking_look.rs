//! Как выглядит раздел «Маркировка» в карточке (1.16.0, карточка М2; docs/HISTORY.md, проверка 9): место в панели, самая узкая панель, длинные
//! номера и длинные ответы, обе темы, клавиатура и чтец экрана, перерисовка на месте. Что программа делает — `marking_app.rs`; доска и имена, по
//! которым ищут, — `common/marking_kit.rs`. Уже 380 точек панель не бывает (`panel-width` в `ui/board.slint`): за вычетом полей и прокрутки это и
//! есть «триста точек» карточки.

#[path = "common/marking_kit.rs"]
mod bench;
mod common;
#[path = "common/paste_kit.rs"]
mod desk;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/marking_server.rs"]
mod marks;
#[path = "common/repaint_kit.rs"]
mod repaint_kit;
#[path = "common/finder_world.rs"]
mod world;

use bench::{ASKING, Bench, FAILED, HEAD, TALL, bench, card};
use common::window::{Jobs, wait_for};
use desk::{A, none_of, pass_time, run, update, windows};
use look::{Rect, Role, place};
use marks::{LOGIN, Marks, NO_SUCH, ORDER, OTHER, PASSWORD, code, data, locked, maker, pack, question};
use slint::language::ColorScheme;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Global, LogicalPosition, Model, PhysicalSize};
use std::cell::RefCell;
use std::time::Duration;
use ticketboard::MainWindow;
use ticketboard::settings::Settings;

/// Самое узкое окно (панель поверх доски), обычное, широкое.
const WIDTHS: [u32; 3] = [960, 1280, 1920];
/// Самый длинный номер заказа, какой бывает.
const LONG: &str = "АБВГ12345678901-ВОЗВРАТЫ-26";

fn panel(b: &Bench) -> Rect {
    place(b.w(), "Заявка", Role::Complementary)
}

/// Заявка, в которой есть всё: два заказа, семь упаковок, двенадцать кодов.
fn full(name: &str, jobs: &Jobs) -> Bench {
    let packs: Vec<String> = (1..=7).map(pack).collect();
    let codes: Vec<String> = (1..=12).map(code).collect();
    let b = bench(name, jobs, vec![card(A, &format!("{ORDER} {LONG} {}\n{}", packs.join(" "), codes.join("\n")))]);
    b.open(A);
    b
}

fn long_words() -> String {
    "Документ не найден, проверьте номер или обратитесь к кладовщику. ".repeat(12)
}

/// Место строки, в которой есть эти слова.
#[track_caller]
fn at(b: &Bench, part: &str) -> Rect {
    let all = b.words();
    let found = all.iter().find(|(text, _)| text.contains(part)).map(|(_, r)| *r);
    found.unwrap_or_else(|| panic!("в разделе нет слов «{part}»:\n{}", b.section()))
}

fn the_section_stands_right_after_the_base_buttons(jobs: &Jobs) {
    let b = full("ml-place", jobs);
    b.lay(&format!("answers/{A}.md"), "# Разбор\n\nСделано так.\n");
    pass_time(1_000);
    b.e.wait("разбор из базы показан", || !look::find(b.w(), "Из базы знаний", Role::Text).is_empty());
    let mut wrong = Vec::new();
    let above = ["В базу знаний", "Спросить базу знаний"].map(|name| place(b.w(), name, Role::Button).bottom());
    let below = || ["Из базы знаний", "Заметки"].map(|name| place(b.w(), name, Role::Text).y);
    let head = place(b.w(), HEAD, Role::Text);
    if above.iter().any(|y| *y > head.y) || below().iter().any(|y| *y < head.bottom()) {
        wrong.push(format!("заголовок {head:?} не между кнопками базы {above:?} и остальными разделами {:?}", below()));
    }
    b.ask(ORDER);
    // сверху вниз: заголовок, заказ и под ним его ответ, остальные строки, «и ещё», коды
    let mut order = vec![head.y, b.button(ORDER).y, at(&b, NO_SUCH).y];
    order.extend(b.rows().iter().skip(1).map(|n| b.button(n).y));
    order.extend(["и ещё 2 упаковки", "Кодов в заявке: 12"].map(|part| at(&b, part).y));
    if order.windows(2).any(|p| p[0] >= p[1]) || order.len() != 1 + 7 + 3 {
        wrong.push(format!("строки не друг под другом: {order:?}"));
    }
    let end = at(&b, "Кодов в заявке: 12").bottom();
    if below().iter().any(|y| *y < end) {
        wrong.push(format!("раздел кончается на {end}, а следующие начались выше: {:?}", below()));
    }
    none_of(wrong);
}

/// Всё в панели, друг на друга не налезает, кнопка у каждого номера — целиком и на его строке.
fn faults(b: &Bench, what: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    let (p, words) = (panel(b), b.words());
    let buttons: Vec<(String, Rect)> = b.rows().into_iter().map(|n| (n.clone(), b.button(&n))).collect();
    if buttons.len() != 7 {
        wrong.push(format!("{what}: кнопок {}", buttons.len()));
    }
    let widest = buttons.iter().map(|(_, r)| r.w).fold(0.0, f32::max);
    for (number, r) in &buttons {
        if r.x < p.x + 8.0 || r.right() > p.right() - 8.0 || r.h < 20.0 || r.w < 50.0 || (r.w - widest).abs() > 1.0 {
            wrong.push(format!("{what}: кнопка у {number} — {r:?} в панели {p:?}"));
        }
        match words.iter().find(|(text, _)| text == number) {
            Some((_, n)) if n.w >= 100.0 && n.right() <= r.x + 0.5 && (n.centre().1 - r.centre().1).abs() < r.h / 2.0 => {}
            Some((_, n)) => wrong.push(format!("{what}: номер {number} — {n:?}, а его кнопка — {r:?}")),
            None => wrong.push(format!("{what}: номера {number} не видно")),
        }
    }
    let all: Vec<(String, Rect)> = words.into_iter().chain(buttons.into_iter().map(|(n, r)| (format!("кнопка {n}"), r))).collect();
    for (i, (text, r)) in all.iter().enumerate() {
        if r.x < p.x || r.right() > p.right() {
            wrong.push(format!("{what}: «{text}» за краем: {r:?} в {p:?}"));
        }
        wrong.extend(
            all[i + 1..].iter().filter(|(_, o)| o.overlaps(r)).map(|(other, o)| format!("{what}: «{text}» {r:?} под «{other}» {o:?}")),
        );
    }
    wrong
}

fn everything_fits_the_narrow_panel(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for width in WIDTHS {
        let b = full("ml-narrow", jobs);
        b.size(width, TALL);
        wrong.extend(faults(&b, &format!("{width}: ещё не спрашивали")));
        // спрашиваем о самом длинном: и ход виден весь
        b.ask_and_hold(LONG);
        let (p, asking) = (panel(&b), at(&b, ASKING));
        if asking.x < p.x || asking.right() > p.right() || asking.h < 10.0 {
            wrong.push(format!("{width}: «{ASKING}» — {asking:?} в {p:?}"));
        }
        let shown = b.words();
        for (text, r) in shown.iter().filter(|(text, r)| !text.contains(ASKING) && r.overlaps(&asking)) {
            wrong.push(format!("{width}: «{ASKING}» {asking:?} поверх «{text}» {r:?}"));
        }
        b.marks.say(200, data(LONG, &(1..=30).map(|n| (pack(n), vec![code(n)])).collect::<Vec<_>>()));
        b.marks.release();
        b.answered();
        wrong.extend(faults(&b, &format!("{width}: ответ в двадцать строк")));
        b.marks.say(500, long_words());
        b.ask(ORDER);
        wrong.extend(faults(&b, &format!("{width}: длинная ошибка")));
        // слова перенесены, а не обрезаны: в узкой панели полтысячи знаков — не меньше шести строк
        let (error, line) = (at(&b, "Документ не найден, проверьте"), at(&b, "Кодов в заявке: 12").h.min(20.0));
        let need = if width == 1920 { 4.0 } else { 6.0 };
        if error.h < need * line {
            wrong.push(format!("{width}: длинная ошибка высотой {}, строка — {line}", error.h));
        }
    }
    none_of(wrong);
}

/// Разброс яркости в прямоугольнике: слова на своём фоне.
fn contrast(b: &Bench, at: Rect) -> i32 {
    let all = b.drawn();
    let rows = all.points.chunks(all.width).skip(at.y as usize).take(at.h as usize);
    let light = rows.flat_map(|row| {
        row[at.x as usize..(at.right() as usize).min(all.width)].iter().map(|p| (i32::from(p.0) + i32::from(p.1) + i32::from(p.2)) / 3)
    });
    let (low, high) = light.fold((255, 0), |(low, high), v| (low.min(v), high.max(v)));
    high - low
}

fn both_themes_are_readable(jobs: &Jobs) {
    let b = full("ml-themes", jobs);
    b.ask(ORDER);
    b.marks.say(500, "склад закрыт");
    b.ask(LONG);
    let mut wrong = Vec::new();
    for (scheme, name) in [(ColorScheme::Light, "светлая"), (ColorScheme::Dark, "тёмная")] {
        ticketboard::Palette::get(b.w()).set_color_scheme(scheme);
        update();
        for part in [HEAD, ORDER, "и ещё 2 упаковки", "Кодов в заявке: 12", NO_SUCH, "спрошено", FAILED] {
            // подпись помельче — третьим цветом темы: у него разброс около ста
            let seen = contrast(&b, at(&b, part));
            if seen < 80 {
                wrong.push(format!("{name}: «{part}» почти не видно — {seen}"));
            }
        }
        let button = contrast(&b, b.button(ORDER));
        if button < 80 {
            wrong.push(format!("{name}: слово на кнопке почти не видно — {button}"));
        }
    }
    none_of(wrong);
}

/// Клавишей Tab — к каждой кнопке, сверху вниз; Enter и пробел спрашивают именно о ней; чтец экрана — своим действием.
fn the_buttons_answer_to_the_keyboard_and_the_reader(jobs: &Jobs) {
    let b = full("ml-keys", jobs);
    let rows = b.rows();
    assert_eq!(rows.len(), 7, "проверка сама: строки есть");
    b.focus_board();
    assert!(b.tab_to(&rows[0]), "до первой кнопки доходит Tab, и видно, что она под курсором");
    b.rest();
    b.key(Key::Return);
    assert!(b.marks.reached(1), "Enter спрашивает");
    b.answered();
    // клавиатура не оглохла: доска или кнопка под курсором её слышат
    b.focus_board();
    assert!(b.tab_to(&rows[1]), "и до второй");
    b.key(Key::Tab);
    b.rest();
    b.key(" ");
    assert!(b.marks.reached(2), "пробел — тоже");
    b.answered();
    b.rest();
    look::one(b.w(), &format!("Спросить: {}", rows[6]), Role::Button).invoke_accessible_default_action();
    assert!(b.marks.reached(3), "и действие чтеца экрана");
    b.answered();
    let want = [question("", &rows[0]), question(&rows[2], ""), question(&rows[6], "")];
    assert_eq!(b.marks.bodies(), want, "каждая — о своём номере");
    // после вопроса с клавиатуры доска клавиши слышит
    b.focus_board();
    b.key("3");
    assert_eq!(b.w().get_panel().priority_level, 2);
}

/// Кнопка под курсором на время вопроса гаснет: Tab, Esc и клавиши доски не должны пропасть вместе с ней.
fn the_keyboard_works_after_a_question_from_it(jobs: &Jobs) {
    let b = full("ml-deaf", jobs);
    b.size(1280, 1500);
    b.focus_board();
    assert!(b.tab_to(ORDER), "до кнопки доходит Tab");
    b.marks.hold();
    b.rest();
    b.key(Key::Return);
    assert!(b.marks.reached(1), "Enter спрашивает");
    let mut wrong = Vec::new();
    b.key("1");
    if b.w().get_panel().priority_level != 0 {
        wrong.push("пока идёт вопрос, доска клавиш не слышит".to_string());
    }
    b.marks.release();
    b.answered();
    b.key("3");
    if b.w().get_panel().priority_level != 2 {
        wrong.push("после ответа доска клавиш не слышит".to_string());
    }
    none_of(wrong);
}

/// На Windows рисуется только изменившееся: раздел появляется, растёт на ответ, меняется и уходит — картинка та же, что с нуля.
fn what_changes_is_repainted_where_it_stands(jobs: &Jobs) {
    let marks = Marks::new();
    let mut runs = repaint_kit::three_boards(&windows());
    for r in &runs {
        r.app.use_marking(maker);
        let settings = Settings {
            marking_url: marks.url.clone(),
            marking_login: LOGIN.into(),
            marking_password_protected: locked(PASSWORD),
            knowledge_open_tickets: false,
            ..Settings::default()
        };
        r.app.apply_settings(settings);
        r.app.window.invoke_select(world::card_key(10).into());
        r.app.window.set_panel_open(true);
    }
    update();
    let wrong = RefCell::new(Vec::new());
    let buttons = |w: &MainWindow, number: &str| look::find(w, &format!("Спросить: {number}"), Role::Button);
    let ask = |w: &MainWindow, number: &str| buttons(w, number).iter().for_each(|e| e.invoke_accessible_default_action());
    let scroll = |w: &MainWindow, dy: f32| {
        let position = LogicalPosition::new(1000.0, 300.0);
        w.window().dispatch_event(WindowEvent::PointerMoved { position });
        w.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy });
    };
    for scale in [1.25f32, 1.75] {
        let size = PhysicalSize::new((1100.0 * scale) as u32, (900.0 * scale) as u32);
        repaint_kit::resize(&mut runs, scale, size);
        type Step<'a> = (&'a str, &'a dyn Fn(&MainWindow));
        let packs: Vec<String> = (1..=7).map(pack).collect();
        let text = format!("{ORDER} {OTHER} {}", packs.join(" "));
        let steps: [Step; 9] = [
            ("раздел появился", &|w| w.invoke_edit_description(text.as_str().into())),
            ("спросили", &|w| ask(w, ORDER)),
            ("прокрутка вниз", &|w| scroll(w, -87.0)),
            ("спросили о другом", &|w| ask(w, OTHER)),
            ("прокрутка дальше: упаковку ответы столкнули вниз", &|w| scroll(w, -431.0)),
            ("спросили об упаковке", &|w| ask(w, &pack(1))),
            ("строк стало меньше", &|w| w.invoke_edit_description(ORDER.into())),
            ("прокрутка до верха", &|w| scroll(w, 500.0)),
            ("описание прежнее", &|w| w.invoke_edit_description("Не печатает с утра. ".repeat(20).into())),
        ];
        for (i, (what, step)) in steps.into_iter().enumerate() {
            marks.say(200, data(ORDER, &(1..=2 + i).map(|n| (pack(n), vec![code(n)])).collect::<Vec<_>>()));
            pass_time(1_000);
            runs.iter().for_each(|r| step(&r.app.window));
            update();
            // по строкам, а не по надписи: спрошенная бывает прокручена за край, и надписи на экране нет
            let busy = |w: &MainWindow| w.get_marking_rows().iter().any(|row| !row.asking.is_empty());
            wait_for(jobs, "ответы пришли", Duration::from_secs(6), || !runs.iter().any(|r| busy(&r.app.window)));
            update();
            let at = format!("масштаб {scale}, {what}");
            let same = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| repaint_kit::same_everywhere(&mut runs, size, &at)));
            if same.is_err() {
                wrong.borrow_mut().push(at);
            }
        }
    }
    let asked = marks.counts();
    if asked != (18, 18) {
        wrong.borrow_mut().push(format!("проверка сама: спрошено {asked:?}, а шагов с вопросом — по три на окно и масштаб"));
    }
    none_of(wrong.into_inner());
}

#[test]
fn marking_look() {
    run(&[
        ("9: место раздела", the_section_stands_right_after_the_base_buttons),
        ("9: узкая панель", everything_fits_the_narrow_panel),
        ("9: обе темы", both_themes_are_readable),
        ("9: клавиши и чтец экрана", the_buttons_answer_to_the_keyboard_and_the_reader),
        ("9: клавиатура после вопроса", the_keyboard_works_after_a_question_from_it),
        ("9: перерисовка на месте", what_changes_is_repainted_where_it_stands),
    ]);
}
