//! Три одинаковых окна для проверок перерисовки (`repaint.rs`, `repaint_palette.rs`): одно рисует с нуля, другое — на месте в свой буфер,
//! третье — в два по очереди; после каждого шага картинки равны. Подключается `#[path = "common/repaint_kit.rs"] mod kit;`.

#![allow(dead_code)]

use slint::platform::WindowEvent;
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::{ComponentHandle, PhysicalSize};
use std::rc::Rc;
use ticketboard::app::App;

pub type Screen = Vec<PremultipliedRgbaColor>;

/// Одно приложение: окно (поиска или доски) и его буфер(ы) — два, если буферы меняются по очереди. Тип отрисовки — на каждый кадр, как
/// у Slint на Windows (`i-slint-backend-winit` `renderer/sw.rs`: по возрасту буфера): новый буфер — с нуля, прежний — на
/// месте (`mode`).
pub struct Run {
    pub app: App,
    pub search: Rc<MinimalSoftwareWindow>,
    pub mode: RepaintBufferType,
    pub screens: Vec<Screen>,
    pub fresh: Vec<bool>,
    pub frame: usize,
    /// Какой буфер на экране.
    pub shown: usize,
}

impl Run {
    pub fn draw(&mut self, size: PhysicalSize) -> &Screen {
        let (width, n) = (size.width as usize, self.screens.len());
        if self.screens[0].len() != width * size.height as usize {
            // окно стало другого размера — буферы новые (возраст 0)
            self.screens = vec![vec![PremultipliedRgbaColor::default(); width * size.height as usize]; n];
            self.fresh = vec![true; n];
        }
        let i = self.frame % n;
        let (screen, fresh, mode) = (&mut self.screens[i], &mut self.fresh[i], self.mode);
        // рисовать нечего — буферы не меняются местами, на экране прежний
        let drawn = self.search.draw_if_needed(|r| {
            r.set_repaint_buffer_type(if *fresh { RepaintBufferType::NewBuffer } else { mode });
            r.render(screen, width);
            *fresh = false;
        });
        if drawn {
            self.frame += 1;
            self.shown = i;
        }
        &self.screens[self.shown]
    }
}

/// Сколько ступеней цвета (из 255) не считаем разницей: скруглённый угол, который разрезала граница перерисовки, Slint сглаживает
/// чуть иначе — глазом не видно: до 10 ступеней на 4 точках угла (дни «Вернуться…», 1.18.0; место кнопок там зависит от даты — смотрели
/// 45 дат года в трёх масштабах). Забытая линия и старая заливка строки — это от двадцати.
const SAME: u8 = 14;

fn other(x: &PremultipliedRgbaColor, y: &PremultipliedRgbaColor) -> bool {
    [(x.red, y.red), (x.green, y.green), (x.blue, y.blue), (x.alpha, y.alpha)].iter().any(|(a, b)| a.abs_diff(*b) > SAME)
}

fn differ(a: &Screen, b: &Screen) -> usize {
    a.iter().zip(b).filter(|(x, y)| other(x, y)).count()
}

/// Где картинки разошлись: (x0, y0, x1, y1) в пикселях окна — в сообщении проверки (на CI картинок не посмотреть).
fn where_differ(a: &Screen, b: &Screen, width: usize) -> Option<(usize, usize, usize, usize)> {
    let mut boxed: Option<(usize, usize, usize, usize)> = None;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if other(x, y) {
            let (px, py) = (i % width, i / width);
            boxed = Some(boxed.map_or((px, py, px, py), |(x0, y0, x1, y1)| (x0.min(px), y0.min(py), x1.max(px), y1.max(py))));
        }
    }
    boxed
}

/// Нарисованное на месте — то же, что с нуля.
#[track_caller]
pub fn same_everywhere(runs: &mut [Run], size: PhysicalSize, at: &str) {
    let reference = runs[0].draw(size).clone();
    for (i, name) in [(1, "на месте"), (2, "два буфера")] {
        let screen = runs[i].draw(size);
        assert_eq!(
            differ(screen, &reference),
            0,
            "{at}: {name} нарисовано не то, что с нуля, место {:?} из {}×{}",
            where_differ(screen, &reference, size.width as usize),
            size.width,
            size.height
        );
    }
}

/// Доска: двенадцать карточек в двух колонках (во «Входящих» — девять, колонка прокручивается), одна просрочена.
pub fn open_board(windows: &crate::common::window::Windows, n: usize) -> (App, Rc<MinimalSoftwareWindow>) {
    let dir = std::env::temp_dir().join(format!("tb-rs-repaint-board-{n}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cards: Vec<String> = (1..=12)
        .map(|i| {
            let status = if i <= 9 { "Inbox" } else { "InProgress" };
            let old = if i == 2 { r#", "StatusChangedAt": "2025-01-01T09:00:00+03:00""# } else { "" };
            // у десятой — номер, ссылка, длинное описание и двадцать заметок: панель есть куда прокрутить при любом шрифте (у Windows он уже,
            // и одного описания на это не хватало)
            let text = "Не печатает с утра, перезагрузка не помогла. ".repeat(12);
            let notes: Vec<String> =
                (100..120).map(|n| format!(r#"{{"Id": "00000000-0000-4000-8000-{n:012}", "Text": "звонок {n}"}}"#)).collect();
            let full = if i == 10 {
                let notes = notes.join(",");
                format!(r#", "IntraserviceId": 702180, "Url": "https://hd.example/1", "Description": "{text}", "Notes": [{notes}]"#)
            } else {
                String::new()
            };
            format!(r#"{{"Id": "00000000-0000-4000-8000-{i:012}", "Title": "Заявка {i}: принтер не печатает", "Status": "{status}"{old}{full}}}"#)
        })
        .collect();
    std::fs::write(dir.join("tickets.json"), format!("[{}]", cards.join(","))).unwrap();
    let at = windows.borrow().len();
    let app = App::open(&dir, true).unwrap();
    app.window.show().unwrap();
    let window = windows.borrow()[at].clone();
    (app, window)
}

/// Три доски из одной папки образца: эталон, один буфер, два.
pub fn three_boards(windows: &crate::common::window::Windows) -> Vec<Run> {
    use RepaintBufferType::*;
    [NewBuffer, ReusedBuffer, SwappedBuffers]
        .into_iter()
        .enumerate()
        .map(|(n, mode)| {
            let (app, search) = open_board(windows, n);
            let count = if mode == SwappedBuffers { 2 } else { 1 };
            Run { app, search, mode, screens: vec![Vec::new(); count], fresh: vec![true; count], frame: 0, shown: 0 }
        })
        .collect()
}

/// Другой масштаб и размер; первый кадр — всем буферам.
pub fn resize(runs: &mut [Run], scale: f32, size: PhysicalSize) {
    for r in runs.iter_mut() {
        r.search.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        r.search.set_size(size);
    }
    slint::platform::update_timers_and_animations();
    for r in runs {
        for _ in 0..r.screens.len() {
            r.search.request_redraw();
            r.draw(size);
        }
    }
}
