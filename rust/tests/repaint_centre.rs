//! Окно «База знаний» (1.5.0) рисуется на месте так же, как целым кадром, и на дробных масштабах: новые числа и строки журнала, стрелки, мышь,
//! прокрутка таблицы и журнала, полоса с бедой. Как в `repaint_palette.rs`, своим процессом: платформа Slint ставится раз.

mod common;
#[path = "common/repaint_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::install;
use kit::{Run, open_board, resize, same_everywhere};
use slint::platform::software_renderer::RepaintBufferType;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, PhysicalSize, VecModel};
use std::rc::Rc;
use std::time::Duration;
use ticketboard::{JournalData, OpenRowData, TileData};

struct Data {
    tiles: Rc<VecModel<TileData>>,
    rows: Rc<VecModel<OpenRowData>>,
    journal: Rc<VecModel<JournalData>>,
}

fn tile(title: &str, value: &str, note: &str, note_tone: i32, detail: &str) -> TileData {
    TileData { title: title.into(), value: value.into(), note: note.into(), note_tone, detail: detail.into(), detail_tone: 0 }
}

fn row(i: i32) -> OpenRowData {
    let title = format!("Заявка {i}: сканер в приёмной не сохраняет в общую папку отдела");
    OpenRowData {
        id: i, number: format!("#7020{i:02}").into(), title: title.into(), column: "В работе".into(), base: i % 5, sent: i % 3
    }
}

fn told(time: &str, text: &str, tone: i32) -> JournalData {
    JournalData { time: time.into(), text: text.into(), tone }
}

fn fill(r: &Run) -> Data {
    let data = Data {
        tiles: Rc::new(VecModel::from(vec![
            tile("В базе", "4 312", "заявок · 1,8 ГБ с вложениями", 1, ""),
            tile("Открытые с доски", "20", "все свежие", 2, "проверены: 12:04"),
            tile("GitHub", "12:05", "всё отправлено", 2, "проверено: 12:05"),
            tile("Мои закрытые", "0", "с запуска", 1, "заход: 11:59"),
        ])),
        rows: Rc::new(VecModel::from((0..20).map(row).collect::<Vec<_>>())),
        journal: Rc::new(VecModel::from(
            (0..30).map(|i| told(&format!("11:{i:02}"), "#702180 Не печатает принтер в бухгалтерии — обновлена", 1)).collect::<Vec<_>>(),
        )),
    };
    let w = &r.app.centre;
    w.set_tiles(ModelRc::from(data.tiles.clone()));
    w.set_rows(ModelRc::from(data.rows.clone()));
    w.set_journal(ModelRc::from(data.journal.clone()));
    w.set_folder("D:\\База знаний".into()); // у каждого приложения папка своя — картинки разнились бы
    w.set_trouble("".into());
    w.set_can_refresh(true);
    w.set_can_push(true);
    w.set_can_switch(true);
    w.set_busy(false);
    data
}

fn all(runs: &[Run], act: impl Fn(&Run)) {
    runs.iter().for_each(act);
    slint::platform::update_timers_and_animations();
}

/// Полоса прокрутки и цвет кнопок меняются 150 мс — у каждого окна в свой миг: сравнивается то, что стало.
fn still() {
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
    }
}

#[derive(Debug, PartialEq)]
enum Tint {
    Grey,
    Green,
    Amber,
}

/// Каким цветом написан текст (тёмная тема или светлая — всё равно): самая цветная точка внутри его места.
fn tint(screen: &kit::Screen, width: usize, scale: f32, r: look::Rect) -> Tint {
    let px = |v: f32| (v * scale) as usize;
    let dots = (px(r.y)..px(r.bottom())).flat_map(|y| (px(r.x)..px(r.right())).map(move |x| y * width + x));
    let (mut green, mut amber) = (0, 0);
    for dot in dots.map(|i| screen[i]) {
        let (r, g, b) = (dot.red as i32, dot.green as i32, dot.blue as i32);
        green = green.max(g - r.max(b));
        amber = amber.max(r - b);
    }
    if amber > 60 {
        Tint::Amber
    } else if green > 30 {
        Tint::Green
    } else {
        Tint::Grey
    }
}

#[test]
fn the_knowledge_base_window_is_repainted_where_it_stands() {
    use RepaintBufferType::*;
    let (windows, _jobs) = install();
    let mut runs: Vec<Run> = [NewBuffer, ReusedBuffer, SwappedBuffers]
        .into_iter()
        .enumerate()
        .map(|(n, mode)| {
            let (app, _board) = open_board(&windows, n);
            let window = windows.borrow().last().unwrap().clone(); // пятое окно приложения — последнее
            app.show_centre();
            let count = if mode == SwappedBuffers { 2 } else { 1 };
            Run { app, search: window, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0, shown: 0 }
        })
        .collect();
    for scale in [1.1f32, 1.25, 1.5, 1.75] {
        let data: Vec<Data> = runs.iter().map(fill).collect();
        let size = PhysicalSize::new((900.0 * scale) as u32, (560.0 * scale) as u32);
        resize(&mut runs, scale, size);
        still();
        let at = |step: &str| format!("масштаб {scale}: {step}");
        same_everywhere(&mut runs, size, &at("открыто"));
        let first =
            look::place(&runs[0].app.centre, "#702000 Заявка 0: сканер в приёмной не сохраняет в общую папку отдела", look::Role::ListItem);
        for i in 0..6 {
            all(&runs, |r| look::key(r.app.centre.window(), Key::DownArrow, false));
            still();
            same_everywhere(&mut runs, size, &at(&format!("стрелка {i}")));
        }
        all(&runs, |r| look::key(r.app.centre.window(), Key::Home, false));
        still();
        same_everywhere(&mut runs, size, &at("в начало"));
        let (x, y) = first.centre();
        for (x, y) in [(x, y), (x, y + 36.0), (40.0, 80.0), (900.0 - 60.0, 30.0)] {
            all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) }));
            still();
            same_everywhere(&mut runs, size, &at(&format!("мышь в {x}, {y}")));
        }
        for (what, x) in [("таблица", x), ("журнал", 900.0 - 120.0)] {
            for dy in [-13.0f32, -37.0, 29.0] {
                let position = LogicalPosition::new(x, y + 20.0);
                all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: dy }));
                still();
                same_everywhere(&mut runs, size, &at(&format!("прокрутка: {what}, {dy}")));
                // и сама строка — с целого пикселя, куда бы ни прокрутили
                let top = look::place(
                    &runs[0].app.centre,
                    "#702005 Заявка 5: сканер в приёмной не сохраняет в общую папку отдела",
                    look::Role::ListItem,
                )
                .y * scale;
                assert!((top - top.round()).abs() < 0.02, "{}", at(&format!("прокрутка: {what}, {dy}: строка в {top} px")));
            }
        }
        // заход: пошёл, кончился — новые строки сверху, числа, строка таблицы
        all(&runs, |r| (r.app.centre.set_busy(true), r.app.centre.set_can_refresh(false), r.app.centre.set_can_push(false)).0);
        still();
        same_everywhere(&mut runs, size, &at("обновляю"));
        for d in &data {
            d.journal.insert(0, told("12:20", "Отправлено в GitHub", 2));
            d.journal.insert(0, told("12:19", "Закрытые: не удалось — сервер не ответил за 10 с", 3));
            d.tiles.set_row_data(3, tile("Мои закрытые", "+2", "с запуска", 1, "не удалось: 12:19"));
            d.rows.set_row_data(1, OpenRowData { base: 1, sent: 2, ..d.rows.row_data(1).unwrap() });
            d.rows.remove(0);
        }
        still();
        same_everywhere(&mut runs, size, &at("заход кончился"));
        let screen = runs[0].draw(size).clone();
        let tints = |text: &str| tint(&screen, size.width as usize, scale, look::place(&runs[0].app.centre, text, look::Role::Text));
        assert_eq!(tints("Закрытые: не удалось — сервер не ответил за 10 с"), Tint::Amber, "{}", at("беда в журнале"));
        assert_eq!(tints("Отправлено в GitHub"), Tint::Green, "{}", at("удача в журнале"));
        assert_eq!(tints("с запуска"), Tint::Grey, "{}", at("обычная строка плитки"));
        assert_eq!(tints("все свежие"), Tint::Green, "{}", at("удача на плитке"));
        all(&runs, |r| r.app.centre.set_trouble("База не обновляется: API не настроен\nGitHub: у ветки нет ветки на сервере".into()));
        still();
        same_everywhere(&mut runs, size, &at("полоса с бедой"));
        all(&runs, |r| (r.app.centre.set_trouble("".into()), r.app.centre.set_busy(false)).0);
        still();
        same_everywhere(&mut runs, size, &at("беда прошла"));
        for d in &data {
            d.rows.clear();
            d.journal.clear();
        }
        still();
        same_everywhere(&mut runs, size, &at("пусто"));
    }
}
