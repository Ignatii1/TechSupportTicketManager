//! Окно «База знаний» (1.5.0, проверка 19 из docs/HISTORY.md «1.5.0»): на 900×560, 1120×700 и 1900×1000 всё внутри окна, плитки
//! одной ширины, кнопки не налезают; длинные папка и тема ничего не выталкивают; 40 заявок и 200 строк журнала прокручиваются в своих
//! блоках; панель кнопок доски с новой кнопкой помещается на всех ширинах. Размеры шрифта проверки не пинят (у Windows другой).

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use i_slint_backend_testing::ElementQuery;
use kit::*;
use look::{Rect, Role};
use serde_json::json;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, VecModel};
use std::rc::Rc;
use world::{Env, card_key, run};

const SIZES: [(u32, u32); 3] = [(900, 560), (1120, 700), (1900, 1000)];
const BUTTONS: [&str; 5] =
    ["Обновить базу (F5)", "Отправить в GitHub сейчас", "Открыть папку", "Поиск заявок и выгрузка…", "Настройки базы…"];
const SWITCHES: [&str; 3] = ["Открытые с доски", "Мои закрытые", "В GitHub — сами"];

fn inside(inner: &Rect, width: u32, height: u32) -> bool {
    inner.x >= -0.5 && inner.y >= -0.5 && inner.right() <= width as f32 + 0.5 && inner.bottom() <= height as f32 + 0.5
}

/// Самый верхний текст с этой надписью — название плитки (такое же может быть у столбца таблицы и галочки).
#[track_caller]
fn top_text(e: &Env, name: &str) -> Rect {
    let mut found: Vec<Rect> = look::find(&e.app.centre, name, Role::Text).iter().map(look::rect).collect();
    found.sort_by(|a, b| a.y.total_cmp(&b.y));
    *found.first().unwrap_or_else(|| panic!("нет надписи «{name}»"))
}

#[track_caller]
fn everything_fits(e: &Env, width: u32, height: u32) {
    let at = format!("{width}×{height}");
    let mut controls: Vec<(&str, Rect)> = BUTTONS.iter().map(|n| (*n, look::place(&e.app.centre, n, Role::Button))).collect();
    controls.extend(SWITCHES.iter().map(|n| (*n, look::place(&e.app.centre, n, Role::Checkbox))));
    for (i, (name, r)) in controls.iter().enumerate() {
        assert!(inside(r, width, height), "{at}: «{name}» в окне: {r:?}");
        for (other, o) in &controls[i + 1..] {
            assert!(!r.overlaps(o), "{at}: «{name}» {r:?} налез на «{other}» {o:?}");
        }
    }
    let tiles: Vec<Rect> = ["В базе", "Открытые с доски", "GitHub", "Мои закрытые"].iter().map(|n| top_text(e, n)).collect();
    let step = tiles[1].x - tiles[0].x;
    assert!(step > 60.0, "{at}: плитки стоят в ряд: {tiles:?}");
    for pair in tiles.windows(2) {
        assert!((pair[1].y - pair[0].y).abs() <= 1.0, "{at}: плитки на одной высоте: {tiles:?}");
        assert!((pair[1].x - pair[0].x - step).abs() <= 1.5, "{at}: плитки одной ширины: {tiles:?}");
        assert!(!pair[0].overlaps(&pair[1]), "{at}: названия плиток не налезают: {tiles:?}");
    }
    assert!(inside(&tiles[3], width, height), "{at}: четвёртая плитка в окне: {tiles:?}");
    // по ширине не выходит ничего, в том числе длинные тексты (по высоте строки прокрученного могут быть и за окном)
    for t in ElementQuery::from_root(&e.app.centre).match_accessible_role(Role::Text).find_all() {
        let r = look::rect(&t);
        assert!(
            r.w <= 0.0 || (r.x >= -0.5 && r.right() <= width as f32 + 0.5),
            "{at}: текст за краем окна: {:?} {r:?}",
            t.accessible_label()
        );
    }
}

fn it_fits_at_every_size(jobs: &Jobs) {
    let e = boot("cl-sizes", jobs, Setup::default());
    opened(&e);
    for (width, height) in SIZES {
        size(e.app.centre.window(), width, height);
        everything_fits(&e, width, height);
    }
}

fn a_long_folder_and_title_push_nothing_out(jobs: &Jobs) {
    let mut long = card(901, "InProgress");
    long["Title"] = json!("Очень длинная тема заявки про принтер на третьем этаже ".repeat(12));
    let mut e = boot("cl-long", jobs, Setup { cards: vec![long], ..Setup::default() });
    let deep = e.dir.join("papka-s-ochen-dlinnym-nazvaniem-".repeat(4)).join("eshche-odna-dlinnaya-papka-".repeat(5));
    std::fs::create_dir_all(&deep).unwrap();
    let mut s = e.settings();
    s["KnowledgeDir"] = json!(deep.display().to_string());
    std::fs::write(e.dir.join("settings.json"), s.to_string()).unwrap();
    reopen(&mut e, true);
    opened(&e);
    for (width, height) in SIZES {
        size(e.app.centre.window(), width, height);
        everything_fits(&e, width, height);
    }
}

fn wheel(e: &Env, at: Rect) {
    let (x, y) = at.centre();
    look::move_to(e.app.centre.window(), x, y);
    e.app.centre.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(x, y),
        delta_x: 0.0,
        delta_y: -100_000.0,
    });
    // прокрутка колесом у ScrollView — мгновенная или с затуханием: дождаться, где остановится
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
}

fn a_long_table_and_journal_scroll_in_their_boxes(jobs: &Jobs) {
    let cards = (0..40).map(|i| card(800 + i, "Inbox")).collect();
    let e = boot("cl-many", jobs, Setup { cards, ..Setup::default() });
    opened(&e);
    assert_eq!(rows(&e).len(), 40, "в таблице все сорок");
    let lines: Vec<ticketboard::JournalData> =
        (0..200).map(|i| ticketboard::JournalData { time: "12:00".into(), text: format!("Строка журнала {i}").into(), tone: 1 }).collect();
    e.app.centre.set_journal(ModelRc::from(Rc::new(VecModel::from(lines))));
    for (width, height) in SIZES {
        size(e.app.centre.window(), width, height);
        everything_fits(&e, width, height);
    }
    let (width, height) = (900, 560);
    size(e.app.centre.window(), width, height);
    let all = rows(&e);
    let (first, last) = (row_name(&all[0]), row_name(&all[39]));
    let top = look::place(&e.app.centre, &first, Role::ListItem);
    assert!(inside(&top, width, height), "первая строка таблицы на экране: {top:?}");
    let before = look::place(&e.app.centre, BUTTONS[0], Role::Button);
    wheel(&e, top);
    // место таблицы и журнала кончается над галочками: в окне, но под их краем — уже не видно
    let floor = look::place(&e.app.centre, SWITCHES[0], Role::Checkbox).y - 8.0;
    let bottom = look::place(&e.app.centre, &last, Role::ListItem);
    assert!(
        inside(&bottom, width, height) && bottom.bottom() <= floor,
        "таблица прокрутилась до последней строки: {bottom:?}, край {floor}"
    );
    let line = |i: usize| look::rect(&look::named(&e.app.centre, &format!("Строка журнала {i}"))[0]);
    let head = line(0);
    assert!(inside(&head, width, height), "первая строка журнала на экране: {head:?}");
    wheel(&e, head);
    let tail = line(199);
    assert!(inside(&tail, width, height) && tail.bottom() <= floor, "журнал прокрутился до последней строки: {tail:?}, край {floor}");
    assert_eq!(look::place(&e.app.centre, BUTTONS[0], Role::Button), before, "кнопки прокрутка не сдвинула");
    everything_fits(&e, width, height);
}

/// Выбранная стрелками строка — на виду, в месте таблицы: `Enter` не откроет ту, что человек не видит.
fn the_chosen_row_is_always_in_sight(jobs: &Jobs) {
    let cards = (0..40).map(|i| card(800 + i, "Inbox")).collect();
    let e = boot("cl-arrows", jobs, Setup { cards, ..Setup::default() });
    opened(&e);
    size(e.app.centre.window(), 900, 560);
    let ceiling = look::place(&e.app.centre, &row_name(&rows(&e)[0]), Role::ListItem).y - 0.5; // первая строка — у верхнего края
    let floor = look::place(&e.app.centre, SWITCHES[0], Role::Checkbox).y - 8.0;
    let all = rows(&e);
    let seen = |at: usize, how: &str| {
        let r = look::place(&e.app.centre, &row_name(&all[at]), Role::ListItem);
        assert!(r.y >= ceiling && r.bottom() <= floor, "{how}: строка {at} на виду: {r:?}, место таблицы {ceiling}..{floor}");
        let chosen = look::one(&e.app.centre, &row_name(&all[at]), Role::ListItem).accessible_item_selected();
        assert_eq!(chosen, Some(true), "{how}: выбрана строка {at}");
    };
    for i in 0..12 {
        press(&e, Key::DownArrow);
        seen(i, "вниз");
    }
    press(&e, Key::End);
    seen(39, "в конец");
    press(&e, Key::DownArrow);
    seen(39, "ниже конца некуда");
    for i in (30..39).rev() {
        press(&e, Key::UpArrow);
        seen(i, "вверх");
    }
    press(&e, Key::Home);
    seen(0, "в начало");
}

/// Полоса с бедой: длинный отказ git виден целиком и ничего не выталкивает; остальное — на местах.
fn a_long_trouble_wraps_and_pushes_nothing_out(jobs: &Jobs) {
    let e = boot("cl-trouble", jobs, Setup::default());
    opened(&e);
    let why = "База не обновляется: автообновление выключено (период 0 минут в настройках)\nGitHub: папка базы — внутри репозитория \
               C:/Users/ivanov/Documents/Работа/Проекты/Код компании, но не его корень и не хранилище Obsidian: не отправляю. Сделайте \
               папку базы корнем своего репозитория или выключите «Отправлять базу в GitHub»";
    for (width, height) in SIZES {
        size(e.app.centre.window(), width, height);
        e.app.centre.set_trouble("".into());
        slint::platform::update_timers_and_animations();
        let before = top_text(&e, "Мои закрытые").y;
        e.app.centre.set_trouble(why.into());
        slint::platform::update_timers_and_animations();
        everything_fits(&e, width, height);
        let strip = look::rect(&look::one(&e.app.centre, why, Role::Text));
        assert!(strip.h > 0.0 && inside(&strip, width, height), "полоса в окне: {strip:?}");
        let after = top_text(&e, "Мои закрытые").y;
        assert!(after >= strip.bottom() && after > before, "плитки — под полосой: {strip:?}, плитки {before} → {after}");
        let row = look::place(&e.app.centre, &row_name(&rows(&e)[0]), Role::ListItem);
        assert!(inside(&row, width, height), "и таблица видна: {row:?}");
    }
}

fn the_board_toolbar_fits_with_the_new_button(jobs: &Jobs) {
    let e = boot("cl-toolbar", jobs, Setup::default());
    let toolbar = [
        ("База знаний", Role::Button),
        ("Найти везде (Ctrl+K)", Role::Button),
        ("Новая заявка", Role::Button),
        ("Поиск заявок", Role::Button),
        ("Импорт моих заявок", Role::Button),
        ("Обновить статусы (F5)", Role::Button),
        ("Настройки", Role::Button),
        ("Поиск по доске", Role::TextInput),
        ("Приоритет на доске", Role::Combobox),
    ];
    size(e.app.window.window(), 1900, 1000);
    let wide: Vec<f32> = toolbar.iter().map(|(n, r)| look::place(&e.app.window, n, *r).w).collect();
    for width in [960u32, 1100, 1280, 1900] {
        size(e.app.window.window(), width, 720);
        for panel in [false, true] {
            e.app.window.invoke_select(if panel { card_key(901).into() } else { "".into() });
            e.app.window.set_panel_open(panel);
            slint::platform::update_timers_and_animations();
            let at = format!("окно {width}, панель {}", if panel { "открыта" } else { "закрыта" });
            let nav = look::place(&e.app.window, "Панель кнопок", Role::Navigation);
            let all: Vec<(&str, Rect)> = toolbar.iter().map(|(n, r)| (*n, look::place(&e.app.window, n, *r))).collect();
            for (i, (name, r)) in all.iter().enumerate() {
                assert!(r.x >= nav.x - 0.5 && r.right() <= nav.right() + 0.5, "{at}: «{name}» вне панели кнопок: {r:?}");
                assert!(r.y >= nav.y - 0.5 && r.bottom() <= nav.bottom() + 0.5, "{at}: «{name}» вне панели по высоте: {r:?}");
                // в самом узком окне «Найти везде» — без подписи клавиши: рядом встала «По ходу» (1.17.0)
                let gives = *name == "Поиск по доске" || width < 1000 && name.starts_with("Найти везде");
                assert!((r.w - wide[i]).abs() <= 0.5 || gives, "{at}: «{name}» сжата: {} вместо {}", r.w, wide[i]);
                for (other, o) in &all[i + 1..] {
                    assert!(!r.overlaps(o), "{at}: «{name}» {r:?} налез на «{other}» {o:?}");
                }
            }
        }
    }
}

/// Колонка доски уходит из таблицы, когда окно узкое, и возвращается.
fn a_narrow_window_drops_the_board_column(jobs: &Jobs) {
    let e = boot("cl-narrow", jobs, Setup::default());
    opened(&e);
    for (width, shown) in [(1120, true), (999, false), (1000, true), (900, false)] {
        size(e.app.centre.window(), width, 700);
        let head = !look::find(&e.app.centre, "На доске", Role::Text).is_empty();
        let words = look::texts_in(&e.app.centre, look::place(&e.app.centre, &row_name(&rows(&e)[0]), Role::ListItem));
        assert_eq!((head, words.len()), (shown, if shown { 5 } else { 4 }), "ширина {width}: {words:?}");
    }
}

#[test]
fn centre_layout() {
    run(&[
        ("19: три размера", it_fits_at_every_size),
        ("19: длинные папка и тема", a_long_folder_and_title_push_nothing_out),
        ("19: 40 заявок и 200 строк", a_long_table_and_journal_scroll_in_their_boxes),
        ("19: выбранная строка на виду", the_chosen_row_is_always_in_sight),
        ("19: длинная беда", a_long_trouble_wraps_and_pushes_nothing_out),
        ("19: панель кнопок доски", the_board_toolbar_fits_with_the_new_button),
        ("узкое окно — без колонки доски", a_narrow_window_drops_the_board_column),
    ]);
}
