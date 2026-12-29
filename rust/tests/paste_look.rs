//! Как выглядят заметки с файлами (1.15.0, карточка С2): строка заметки со словами и файлами, строка у поля заметки, подсказка поверх
//! окна, пока файлы тащат, и поле заметки, которое растёт до шести строк, — в самом узком окне, в обычном и в широком. Что программа делает —
//! `paste_app.rs`; доска, клавиши и имена, по которым ищут, — `common/paste_kit.rs`. Имя «Новая заметка» — у самого поля, каким оно видно, а не у
//! текста внутри него: по его месту и мерится рост.

mod common;
#[path = "common/paste_kit.rs"]
mod desk;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/repaint_kit.rs"]
mod repaint_kit;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, clipboard, set_clipboard};
use desk::*;
use look::{Rect, Role, input_asking, input_with, inputs, named, place, rect};
use serde_json::json;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use ticketboard::MainWindow;
use ticketboard::clipboard::Pasted;

/// Самое узкое окно (панель поверх доски), обычное, широкое.
const WIDTHS: [u32; 3] = [960, 1280, 1920];
const TALL: u32 = 1500;
const LONG: &str = "Длинное название письма о том, как принтер на складе перестал печатать накладные после обновления.msg";
const LINES: &str = "раз\nдва\nтри";
const NOT_THERE: &str =
    "Файлы заметок лежат в базе знаний, а открытые заявки туда не идут — включите «Открытые заявки с доски — в базу знаний сами»";
const NEW_HINT: &str = "Заметка себе и агенту: слова, Ctrl+V — скриншот или файл";
const OLD_HINT: &str = "Что сделано — Enter добавит запись";

fn panel(d: &Desk) -> Rect {
    place(d.w(), "Заявка", Role::Complementary)
}

/// Где на экране эти слова: надпись или выделяемый текст.
fn words_at(d: &Desk, text: &str) -> Option<Rect> {
    let label = named(d.w(), text).iter().map(rect).next();
    label.or_else(|| inputs(d.w()).into_iter().find(|(value, _)| value == text).map(|(_, at)| at))
}

fn field_rect(d: &Desk) -> Rect {
    rect(&d.field_at().expect("поле заметки есть"))
}

/// Карточка с четырьмя заметками: со словами и тремя файлами, из одного файла, в три строки, из одних слов.
fn noted(name: &str, jobs: &Jobs) -> Desk {
    let files = ["", "a.xlsx", LONG, "письмо.msg"].map(stored);
    let notes = vec![
        note(1, "слова первой", &[&files[0], &files[1], &files[2]]),
        note(2, "", &[&files[3]]),
        note(3, LINES, &[]),
        note(4, "одна строка", &[]),
    ];
    let d = desk_with(name, jobs, json!({}), &[(A, notes)], true);
    files.iter().for_each(|f| drop(d.lay(&format!("files/2026-08/901/{f}"), "x")));
    d.open(A);
    d
}

/// Время в строке заметки `note(n, …)`.
fn time_of(d: &Desk, n: i32) -> Rect {
    let shown = d.w().get_notes().row_data(n as usize - 1).expect("заметка в панели").when;
    place(d.w(), &shown, Role::Text)
}

// ---------- строка заметки ----------

fn the_files_of_a_note_stand_under_its_words(jobs: &Jobs) {
    let d = noted("pl-rows", jobs);
    let mut wrong = Vec::new();
    for width in WIDTHS {
        d.size(width, TALL);
        let p = panel(&d);
        let names = ["скриншот 14:05", "a.xlsx", LONG, "письмо.msg"];
        let files: Vec<Vec<Rect>> = names.iter().map(|name| d.buttons(name)).collect();
        if files.iter().any(|f| f.len() != 1) {
            wrong.push(format!("{width}: кнопок с именами файлов — {:?}, а надо по одной", files.iter().map(Vec::len).collect::<Vec<_>>()));
            continue;
        }
        let files: Vec<Rect> = files.concat();
        let crosses = d.buttons(DELETE);
        if crosses.len() != 4 {
            wrong.push(format!("{width}: ✕ — {} на четыре заметки", crosses.len()));
            continue;
        }
        let words = words_at(&d, "слова первой").expect("слова первой заметки");
        // сверху вниз: слова, её файлы, вторая заметка
        let order = [words.bottom(), files[0].bottom(), files[1].bottom(), files[2].bottom()];
        let next = [files[0].y, files[1].y, files[2].y, time_of(&d, 2).y];
        if order.iter().zip(next).any(|(above, below)| *above > below + 1.0) {
            wrong.push(format!("{width}: слова {words:?} и файлы {files:?} не друг под другом"));
        }
        // вторая — без слов: файл в строке со временем, а не под пустой строкой
        let (time, only) = (time_of(&d, 2), files[3]);
        if (only.centre().1 - time.centre().1).abs() > 8.0 {
            wrong.push(format!("{width}: у заметки без слов файл {only:?}, а время {time:?}"));
        }
        for (name, at) in names.iter().zip(&files) {
            if at.x < p.x || at.right() > p.right() || at.h < 16.0 {
                wrong.push(format!("{width}: «{name}» — {at:?} в панели {p:?}"));
            }
            if let Some(over) = crosses.iter().chain(&files).find(|o| *o != at && o.overlaps(at)) {
                wrong.push(format!("{width}: «{name}» {at:?} под {over:?}"));
            }
        }
        if let Some(out) = crosses.iter().find(|c| c.right() > p.right()) {
            wrong.push(format!("{width}: ✕ за краем панели: {out:?}"));
        }
        // щелчок по имени открывает его, а не соседа
        for (name, file) in names.iter().zip(["", "a.xlsx", LONG, "письмо.msg"]) {
            d.shell.opened.borrow_mut().clear();
            d.click(name, 0);
            let opened = d.shell.opened.borrow().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
            if opened != [stored(file)] {
                wrong.push(format!("{width}: щёлкнули «{name}», открыто {opened:?}"));
            }
        }
    }
    none_of(wrong);
}

fn a_note_shows_all_its_lines(jobs: &Jobs) {
    let d = noted("pl-lines", jobs);
    let (one, three) = (words_at(&d, "одна строка").unwrap(), words_at(&d, LINES).unwrap());
    assert!(three.h > one.h * 2.5, "три строки — {three:?}, одна — {one:?}");
    // и те, что набраны в поле
    d.click_field();
    for line in ["первая", "вторая"] {
        d.type_text(line);
        d.shift_enter();
    }
    d.type_text("третья");
    assert_eq!(d.field(), "первая\nвторая\nтретья", "Shift+Enter — новая строка, а не заметка");
    assert_eq!(d.notes(A).len(), 4);
    d.key(Key::Return);
    assert_eq!(texts(&d.notes(A))[0], "первая\nвторая\nтретья", "Enter — заметка");
    let new = words_at(&d, "первая\nвторая\nтретья").expect("новая заметка в панели");
    assert!((new.h - three.h).abs() < 1.0, "и в ней те же три строки: {new:?}");
    assert_eq!(d.field(), "");
}

/// Файл открывается и без мыши: чтецом экрана — тем же действием, что у остальных кнопок.
fn a_file_opens_by_its_accessible_action(jobs: &Jobs) {
    let d = noted("pl-action", jobs);
    let found = look::find(d.w(), "письмо.msg", Role::Button);
    assert_eq!(found.len(), 1, "у файла есть имя и роль кнопки");
    found[0].invoke_accessible_default_action();
    update();
    assert_eq!(d.shell.opened.borrow().len(), 1);
}

/// Слово выделено, а панель нарисована заново и сверху встала новая заметка: выделение — у своих слов, как и у заметок без файлов.
fn a_new_note_above_does_not_move_the_selection(jobs: &Jobs) {
    let d = noted("pl-select", jobs);
    assert_eq!(d.buttons("a.xlsx").len(), 1, "проверка сама: у заметки есть файлы");
    let copied = || {
        set_clipboard("");
        look::key(d.window(), "c", true);
        clipboard().unwrap_or_default()
    };
    let words = words_at(&d, "слова первой").unwrap();
    look::double_click(d.window(), words.x + 8.0, words.centre().1);
    assert_eq!(copied(), "слова", "проверка сама: слово выделено");
    d.w().invoke_set_priority(2);
    update();
    assert_eq!(copied(), "слова", "карточку перерисовали");
    d.w().invoke_add_note("новая сверху".into());
    update();
    assert_eq!(d.w().get_notes().row_count(), 5, "проверка сама: заметка добавлена");
    assert_eq!(copied(), "слова", "и выделение не перешло на соседнюю заметку");
}

/// Доска только для чтения: файлы видны, удалять нечем.
fn a_read_only_board_shows_the_files(jobs: &Jobs) {
    let file = stored("a.xlsx");
    let d = desk_with("pl-readonly", jobs, json!({}), &[(A, vec![note(1, "слова", &[&file])])], false);
    d.open(A);
    assert_eq!((d.buttons("a.xlsx").len(), d.buttons(DELETE).len(), d.field_at().is_none()), (1, 0, true), "(файл, ✕, поля нет)");
}

// ---------- строка у поля ----------

/// Раздел заметок — под базой знаний и похожими заявками, часто за краем: сказанное там человек не увидел бы. Строка — между прокруткой и
/// полем, на виду при любой прокрутке и в низком окне.
fn the_line_at_the_field_is_always_seen(jobs: &Jobs) {
    let d = noted("pl-line", jobs);
    let mut wrong = Vec::new();
    for (width, height) in WIDTHS.map(|w| (w, TALL)).into_iter().chain([(1100, 560)]) {
        d.size(width, height);
        d.w().set_note_message("".into());
        d.w().set_note_done("".into());
        update();
        let p = panel(&d);
        let mut heights = Vec::new();
        for (text, done) in [(STORING, false), (NOT_THERE, false), ("скриншот 14:05 — в заметках", true)] {
            d.w().set_note_message(if done { "" } else { text }.into());
            d.w().set_note_done(if done { text } else { "" }.into());
            update();
            let (Some(at), field) = (words_at(&d, text), field_rect(&d)) else {
                wrong.push(format!("{width}×{height}: на экране нет слов «{text}»"));
                continue;
            };
            if at.bottom() > field.y || field.y - at.bottom() > 24.0 {
                wrong.push(format!("{width}×{height}: строка {at:?} не над самым полем {field:?}"));
            }
            if at.x < p.x || at.right() > p.right() || at.y < p.y || field.bottom() > p.bottom() {
                wrong.push(format!("{width}×{height}: строка {at:?} или поле {field:?} не в панели {p:?}"));
            }
            if words_at(&d, "Удалить с доски").is_some_and(|below| below.bottom() > at.y && below.y < at.bottom()) {
                wrong.push(format!("{width}×{height}: строка лежит поверх прокрутки"));
            }
            heights.push(at.h);
        }
        // 118 знаков в панель не влезают: перенос, а не обрезка
        if let [short, long, _] = heights[..]
            && long < short * 1.8
        {
            wrong.push(format!("{width}×{height}: длинные слова высотой {long}, короткие — {short}: не перенесены"));
        }
        // беда важнее: рядом с «в заметках» её не заметили бы
        d.w().set_note_message("a.zip: больше 50 МБ — в базу не кладу".into());
        d.w().set_note_done("скриншот 14:05 — в заметках".into());
        update();
        if words_at(&d, "скриншот 14:05 — в заметках").is_some() {
            wrong.push(format!("{width}×{height}: видны и беда, и «в заметках»"));
        }
    }
    none_of(wrong);
}

// ---------- подсказка ----------

/// Точки сетки, что не изменились: подсказка поверх всего окна меняет каждую.
fn same_points(before: &Picture, after: &Picture) -> Vec<(usize, usize)> {
    let (width, height) = (before.width, before.points.len() / before.width);
    let grid = (0..12).flat_map(|x| (0..12).map(move |y| (x, y)));
    let points = grid.map(|(x, y)| (3 + x * (width - 7) / 11, 3 + y * (height - 7) / 11));
    points.filter(|(x, y)| before.points[y * width + x] == after.points[y * width + x]).collect()
}

fn the_hint_covers_the_whole_window(jobs: &Jobs) {
    let d = noted("pl-hint", jobs);
    let mut wrong = Vec::new();
    type Under = fn(&Desk);
    let under: [(&str, Under); 3] = [
        ("доска и панель", |_| {}),
        ("вопрос", |d| d.w().invoke_delete_card()),
        ("форма ответа", |d| {
            d.w().invoke_dialog_close();
            d.w().set_reply_open(true);
        }),
    ];
    for (what, go) in under {
        go(&d);
        update();
        for (width, height) in [(960, 480), (1280, 720), (1920, 1080)] {
            d.size(width, height);
            let _ = inputs(d.w());
            update();
            let before = d.drawn();
            for text in ["Отпустите — файлы (3) лягут к заявке #901", NOT_THERE] {
                d.w().set_drop_hint(text.into());
                update();
                match words_at(&d, text) {
                    Some(at) if at.x >= 0.0 && at.y >= 0.0 && at.right() <= width as f32 && at.bottom() <= height as f32 => {}
                    at => wrong.push(format!("{what}, {width}×{height}: слова «{text}» — {at:?}")),
                }
                let same = same_points(&before, &d.drawn());
                if !same.is_empty() {
                    wrong.push(format!("{what}, {width}×{height}: не накрыто {} точек из 144, например {:?}", same.len(), same[0]));
                }
            }
            d.w().set_drop_hint("".into());
            update();
            if d.drawn() != before {
                wrong.push(format!("{what}, {width}×{height}: подсказка ушла, а окно не прежнее"));
            }
        }
    }
    none_of(wrong);
}

// ---------- поле ----------

/// Поле с таким текстом, вставленным разом; его высота.
fn height_with(d: &Desk, text: &str) -> f32 {
    d.click_field();
    look::key(d.window(), "a", true);
    d.copy_text(text);
    d.press(Press::CtrlV);
    let _ = inputs(d.w());
    update();
    field_rect(d).h
}

fn lines(n: usize) -> String {
    (1..=n).map(|i| format!("строка {i}")).collect::<Vec<_>>().join("\n")
}

fn the_field_grows_to_six_lines_and_then_scrolls(jobs: &Jobs) {
    let d = desk("pl-grow", jobs);
    d.open(A);
    let mut wrong = Vec::new();
    for (width, height) in [(960, 480), (1280, 720), (1920, 1080)] {
        d.size(width, height);
        let at = format!("{width}×{height}");
        let heights: Vec<f32> = (1..=9).map(|n| height_with(&d, &lines(n))).collect();
        let step = heights[1] - heights[0];
        if step < 12.0 || (1..6).any(|n| (heights[n] - heights[n - 1] - step).abs() > 2.0) {
            wrong.push(format!("{at}: до шести строк растёт на строку: {heights:?}"));
        }
        if heights[6..].iter().any(|h| (h - heights[5]).abs() > 1.0) {
            wrong.push(format!("{at}: дальше шести не растёт: {heights:?}"));
        }
        // девять строк: поле целиком на экране, под шапкой панели и её прокруткой
        let (field, p, title) = (field_rect(&d), panel(&d), input_with(d.w(), "Заявка 901"));
        if field.bottom() > height as f32 || field.x < p.x || field.right() > p.right() || title.bottom() + 100.0 > field.y {
            wrong.push(format!("{at}: поле {field:?}, название {title:?}, панель {p:?}"));
        }
        // курсор в последней строке: она на виду — набранная буква меняет картинку в поле
        let before = d.drawn();
        d.type_text("Щ");
        let after = d.drawn();
        let inside = |i: usize| field.holds((i % before.width) as f32, (i / before.width) as f32);
        if !(0..before.points.len()).any(|i| before.points[i] != after.points[i] && inside(i)) {
            wrong.push(format!("{at}: последняя строка не видна: набрали букву, а в поле всё то же"));
        }
        // одна длинная строка переносится, а не уезжает за край
        let long = height_with(&d, &"длинные слова письма ".repeat(12));
        if long < heights[1] - 1.0 || long > heights[5] + 1.0 {
            wrong.push(format!("{at}: длинная строка — {long}, а две — {}, шесть — {}", heights[1], heights[5]));
        }
        d.key(Key::Return);
        let _ = inputs(d.w());
        update();
        let empty = field_rect(&d).h;
        if (empty - heights[0]).abs() > 1.0 {
            wrong.push(format!("{at}: записали — поле снова в одну строку: {empty} вместо {}", heights[0]));
        }
    }
    none_of(wrong);
}

/// Клавиши — как у прежнего поля в одну строку; проходит и до переделки: сторож того, что новое поле их не растеряло.
fn the_keys_of_the_field(jobs: &Jobs) {
    let d = desk("pl-keys", jobs);
    d.open(A);
    d.click_field();
    d.key(Key::Return);
    d.shift_enter();
    d.key(Key::Return);
    assert!(d.notes(A).is_empty(), "пустое — не заметка: {:?}", d.notes(A));
    look::key(d.window(), "a", true);
    d.key(Key::Delete);
    d.type_text("слова");
    d.key(Key::Escape);
    assert_eq!((d.field().as_str(), d.w().get_panel_open()), ("слова", true), "Esc — из поля на доску: набранное и панель на месте");
    d.key("3");
    assert_eq!((d.w().get_panel().priority_level, d.field().as_str()), (2, "слова"), "клавиши снова слышит доска");
    d.click_field();
    d.key(Key::Return);
    assert_eq!((texts(&d.notes(A)), d.field()), (vec!["слова".to_string()], String::new()));
    d.type_text("ещё");
    assert_eq!(d.field(), "ещё", "Enter курсора из поля не уводит");
}

/// На Windows рисуется только изменившееся, в прежний буфер: растёт поле, встаёт и уходит строка, накрывает и открывает окно подсказка — картинка
/// та же, что с нуля (docs/map/rust.md → «Repaint in place»). На заготовке проходит: там нечему меняться; ловит, например, линию над полем,
/// прижатую к прокрутке вплотную (175%).
fn what_changes_is_repainted_where_it_stands(_: &Jobs) {
    let mut runs = repaint_kit::three_boards(&windows());
    let mut wrong = Vec::new();
    for scale in [1.25f32, 1.75] {
        let size = PhysicalSize::new((1100.0 * scale) as u32, (720.0 * scale) as u32);
        for r in &runs {
            r.app.use_pasted(|| Pasted::Text);
            r.app.window.invoke_select(world::card_key(10).into());
            r.app.window.set_panel_open(true);
        }
        repaint_kit::resize(&mut runs, scale, size);
        type Step<'a> = (&'a str, &'a dyn Fn(&MainWindow));
        let paste = |w: &MainWindow, text: &str| {
            let field = look::find(w, FIELD, Role::TextInput).first().map(rect).expect("поле заметки есть");
            look::click_at(w.window(), field.centre().0, field.centre().1);
            look::key(w.window(), "a", true);
            set_clipboard(text);
            look::key(w.window(), "v", true);
            let _ = inputs(w);
        };
        // край прокрутки встаёт на новое место с каждой строкой поля, а под ним — линия: её и стирает перерисовка прокрученного
        let scroll = |w: &MainWindow, dy: f32| {
            let position = LogicalPosition::new(1000.0, 300.0);
            w.window().dispatch_event(WindowEvent::PointerMoved { position });
            w.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy });
        };
        let steps: [Step; 16] = [
            ("поле в три строки", &|w| paste(w, &lines(3))),
            ("прокрутка вниз", &|w| scroll(w, -37.0)),
            ("прокрутка ещё", &|w| scroll(w, -41.0)),
            ("поле в восемь строк", &|w| paste(w, &lines(8))),
            ("прокрутка вверх", &|w| scroll(w, 13.0)),
            ("прокрутка вверх ещё", &|w| scroll(w, 29.0)),
            ("поле в две строки", &|w| paste(w, &lines(2))),
            ("прокрутка до верха", &|w| scroll(w, 36.0)),
            ("поле в четыре строки", &|w| paste(w, &lines(4))),
            ("строка у поля", &|w| w.set_note_message(STORING.into())),
            ("длинная строка", &|w| w.set_note_message(NOT_THERE.into())),
            ("подсказка поверх окна", &|w| w.set_drop_hint("Отпустите — файл ляжет к заявке #702180".into())),
            ("подсказка ушла", &|w| w.set_drop_hint("".into())),
            ("файл лёг", &|w| {
                w.set_note_message("".into());
                w.set_note_done("скриншот 14:05 — в заметках".into());
            }),
            ("строка ушла", &|w| w.set_note_done("".into())),
            ("поле в одну строку", &|w| paste(w, "слово")),
        ];
        for (what, step) in steps {
            runs.iter().for_each(|r| step(&r.app.window));
            update();
            let at = format!("масштаб {scale}, {what}");
            let same = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| repaint_kit::same_everywhere(&mut runs, size, &at)));
            if same.is_err() {
                wrong.push(at);
            }
        }
        // шаги что-то делали: в поле — последнее вставленное
        let left = look::find(&runs[0].app.window, FIELD, Role::TextInput).first().and_then(|e| e.accessible_value());
        if left.as_deref() != Some("слово") {
            wrong.push(format!("проверка сама: масштаб {scale}, в поле {left:?}"));
        }
    }
    none_of(wrong);
}

/// Подсказка поля говорит о файлах только там, где файл ляжет.
fn the_placeholder_speaks_of_files_where_they_can_go(jobs: &Jobs) {
    let d = desk("pl-hints", jobs);
    d.open(A);
    input_asking(d.w(), NEW_HINT);
    d.open(OWN);
    input_asking(d.w(), OLD_HINT);
    kit::apply(&d.e, |s| (s.knowledge_open_tickets, s.auto_export_closed) = (false, true));
    d.open(A);
    input_asking(d.w(), OLD_HINT);
}

/// Вставили в самом низком окне: и строка «кладу…», и новая заметка — от настоящей вставки, а не от свойства окна.
fn a_pasted_picture_is_seen_in_the_narrow_window(jobs: &Jobs) {
    let d = desk("pl-narrow", jobs);
    d.size(960, TALL);
    d.hold(B);
    d.open(B);
    d.paste(Pasted::Picture(picture(1)));
    assert!(words_at(&d, STORING).is_some(), "пока кладётся — сказано на экране");
    d.release();
    d.settled();
    assert!(words_at(&d, STORING).is_none(), "положено — строки нет");
    let shown = d.notes(B).first().map(|n| n.created_at.format("скриншот %H:%M").to_string()).expect("заметка есть");
    let at = d.buttons(&shown);
    assert_eq!(at.len(), 1, "«{shown}» — в строке заметки");
    assert!(words_at(&d, &format!("{shown} — в заметках")).is_some(), "и у поля — что лёг");
    assert!(at[0].x >= panel(&d).x && at[0].right() <= panel(&d).right());
}

#[test]
fn paste_look() {
    run(&[
        ("10: файлы под словами", the_files_of_a_note_stand_under_its_words),
        ("10: строки заметки", a_note_shows_all_its_lines),
        ("10: файл для чтеца", a_file_opens_by_its_accessible_action),
        ("10: выделенное слово", a_new_note_above_does_not_move_the_selection),
        ("10: только чтение", a_read_only_board_shows_the_files),
        ("строка у поля", the_line_at_the_field_is_always_seen),
        ("9: подсказка поверх всего", the_hint_covers_the_whole_window),
        ("поле растёт", the_field_grows_to_six_lines_and_then_scrolls),
        ("клавиши поля", the_keys_of_the_field),
        ("перерисовка на месте", what_changes_is_repainted_where_it_stands),
        ("подсказка поля", the_placeholder_speaks_of_files_where_they_can_go),
        ("узкое окно: настоящая вставка", a_pasted_picture_is_seen_in_the_narrow_window),
    ]);
}
