//! Доска в окне без экрана для проверок по именам элементов (`look.rs`): папка с `tickets.json`, окно нужной ширины, щелчки и
//! клавиши. Подключается `#[path = "common/board_kit.rs"] mod kit;` рядом с `mod common;` и `mod look;`.

#![allow(dead_code)]

use crate::common::window::{Jobs, install};
use crate::look::{Rect, Role, click_at, key, place};
use slint::platform::software_renderer::PremultipliedRgbaColor;
use slint::{ComponentHandle, Model, PhysicalSize};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use ticketboard::app::App;
use ticketboard::board::{Status, parse_tickets};

pub type Section = (&'static str, fn(&Jobs));

/// Разделы одной проверки окна: платформа Slint одна на процесс; упавший раздел не прячет остальные.
pub fn run_sections(sections: &[Section]) {
    let (windows, jobs) = install();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows.clone()));
    let mut failed = Vec::new();
    for (name, run) in sections {
        eprintln!("=== {name}");
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "упали разделы ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}

pub type Windows = Rc<RefCell<Vec<Rc<slint::platform::software_renderer::MinimalSoftwareWindow>>>>;

thread_local! {
    static WINDOWS: RefCell<Option<Windows>> = const { RefCell::new(None) };
}

pub struct Kit {
    pub app: App,
    pub dir: PathBuf,
    /// Номер окна доски среди окон процесса.
    pub at: usize,
}

impl Kit {
    pub fn w(&self) -> &slint::Window {
        self.app.window.window()
    }

    pub fn size(&self, width: u32, height: u32) {
        WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow()[self.at].clone()).set_size(PhysicalSize::new(width, height));
        slint::platform::update_timers_and_animations();
    }

    pub fn select(&self, key: &str) {
        self.app.window.invoke_select(key.into());
        slint::platform::update_timers_and_animations();
    }

    pub fn selected(&self) -> String {
        self.app.window.get_selected_key().to_string()
    }

    pub fn column(&self, i: usize) -> Vec<String> {
        self.app.window.get_columns().row_data(i).unwrap().cards.iter().map(|c| c.key.to_string()).collect()
    }

    /// Порядок карточек колонки в `tickets.json` после записи.
    pub fn saved(&self, status: Status) -> Vec<String> {
        self.app.save_now();
        let all = parse_tickets(&std::fs::read_to_string(self.dir.join("tickets.json")).unwrap()).unwrap();
        all.into_iter().filter(|t| t.status == status).map(|t| t.id).collect()
    }

    pub fn col(&self, title: &str) -> Rect {
        place(&self.app.window, title, Role::List)
    }

    pub fn card(&self, label: &str) -> Rect {
        place(&self.app.window, label, Role::ListItem)
    }

    pub fn panel(&self) -> Rect {
        place(&self.app.window, "Заявка", Role::Complementary)
    }

    /// Фокус — доске: щелчок в пустой низ колонки «Готово».
    pub fn focus_board(&self) {
        let r = self.col("Готово");
        click_at(self.w(), r.x + r.w / 2.0, r.bottom() - 6.0);
    }

    /// Окно, нарисованное сейчас: цвет точки.
    pub fn screen(&self) -> Screen {
        let window = WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow()[self.at].clone());
        let size = self.w().size();
        let mut px = vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut px, size.width as usize);
        });
        Screen { px, width: size.width as usize }
    }

    pub fn key(&self, text: impl Into<slint::SharedString>) {
        key(self.w(), text, false);
    }
}

pub fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tb-rs-look-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Доска из этой папки, окно показано.
pub fn launch(dir: &Path, owner: bool, width: u32, height: u32) -> Kit {
    let at = WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow().len());
    let app = App::open(dir, owner).unwrap();
    let k = Kit { app, dir: dir.to_path_buf(), at };
    k.size(width, height);
    k.app.window.show().unwrap();
    k
}

pub fn open(name: &str, tickets: &str, settings: Option<&str>) -> Kit {
    let dir = folder(name);
    std::fs::write(dir.join("tickets.json"), tickets).unwrap();
    if let Some(s) = settings {
        std::fs::write(dir.join("settings.json"), s).unwrap();
    }
    launch(&dir, true, 1100, 720)
}

pub fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// Карточка: номер в списке, название, колонка и прочие поля JSON (`, "X": …`).
pub fn card(n: u32, title: &str, status: &str, extra: &str) -> String {
    format!(r#"{{"Id": "{}", "Title": "{title}", "Status": "{status}"{extra}}}"#, id(n))
}

pub fn json(cards: &[String]) -> String {
    format!("[{}]", cards.join(","))
}

pub fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() <= 0.5, "{what}: {a} вместо {b}");
}

/// Нарисованное окно (масштаб 1: точка — пиксель).
pub struct Screen {
    px: Vec<PremultipliedRgbaColor>,
    width: usize,
}

impl Screen {
    pub fn at(&self, x: f32, y: f32) -> (u8, u8, u8) {
        let p = self.px[y as usize * self.width + x as usize];
        (p.red, p.green, p.blue)
    }
}
