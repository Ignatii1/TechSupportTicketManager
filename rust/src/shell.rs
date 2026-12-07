//! СТАБ карточки Б1-3 (тестер): шов вызовов Windows для вложений панели. Настоящее — карточки Б1-3 (builder) и Б1-4.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

pub type OpenFn = Rc<dyn Fn(&Path) -> Result<(), String>>;
pub type AskSaveFn = Rc<dyn Fn(&str) -> Option<PathBuf>>;
pub type MarkFn = Rc<dyn Fn(&Path, &str, &str) -> bool>;

pub struct Shell {
    pub open: OpenFn,
    pub show_in_folder: Rc<dyn Fn(&Path)>,
    pub is_dangerous: Rc<dyn Fn(&Path) -> bool>,
    pub ask_save_path: AskSaveFn,
    pub mark: MarkFn,
    pub is_marked: Rc<dyn Fn(&Path) -> bool>,
    pub marks_matter: bool,
    pub cache_root: PathBuf,
    pub retry_delays: Vec<Duration>,
    pub move_file: fn(&Path, &Path) -> io::Result<()>,
}

impl Default for Shell {
    fn default() -> Shell {
        Shell {
            open: Rc::new(|_| Err("только Windows".into())),
            show_in_folder: Rc::new(|_| {}),
            is_dangerous: Rc::new(|_| false),
            ask_save_path: Rc::new(|_| None),
            mark: Rc::new(|_, _, _| false),
            is_marked: Rc::new(|_| false),
            marks_matter: cfg!(windows),
            cache_root: std::env::temp_dir().join("TicketBoard").join("files"),
            retry_delays: vec![Duration::from_secs(2), Duration::from_secs(5), Duration::from_secs(15)],
            move_file: |from, to| std::fs::rename(from, to),
        }
    }
}
