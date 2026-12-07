//! Шов вызовов Windows для вложений панели (`FileShell`, `Attachments.MarkFromInternet` у C#): открыть, показать в папке,
//! «опасный ли файл», окно «Сохранить», пометка «из интернета». Правила панели (`app/attachments.rs`) ходят только сюда, поэтому
//! на Linux они идут целиком, а проверки подставляют свою оболочку (`App::use_shell`).

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

pub type OpenFn = Rc<dyn Fn(&Path) -> Result<(), String>>;
pub type AskSaveFn = Rc<dyn Fn(&str) -> Option<PathBuf>>;
pub type MarkFn = Rc<dyn Fn(&Path, &str, &str) -> bool>;

pub struct Shell {
    /// ShellExecute; `Err(текст)` — «не открылся: {текст}».
    pub open: OpenFn,
    /// Проводник с выбранным файлом.
    pub show_in_folder: Rc<dyn Fn(&Path)>,
    /// `AssocIsDangerous` по окончанию имени.
    pub is_dangerous: Rc<dyn Fn(&Path) -> bool>,
    /// Окно «Сохранить»: подсказанное имя — на входе; None — закрыли.
    pub ask_save_path: AskSaveFn,
    /// Пометка «из интернета» (Zone.Identifier): путь, адрес заявки, адрес файла → записана ли.
    pub mark: MarkFn,
    pub is_marked: Rc<dyn Fn(&Path) -> bool>,
    /// «Без пометки» говорится только там, где пометки бывают (Windows).
    pub marks_matter: bool,
    /// Корень папок временных вложений: `%TEMP%\TicketBoard\files`.
    pub cache_root: PathBuf,
    /// Паузы перед повторами скачивания (2, 5, 15 с — как у выгрузки).
    pub retry_delays: Vec<Duration>,
    /// Подмена временного на место (проверки — занятый файл, его на Linux не устроить).
    pub move_file: fn(&Path, &Path) -> io::Result<()>,
}

impl Default for Shell {
    // Б1-4: настоящие вызовы Windows — карточка Б1-4; пока везде одно и то же безопасное «ничего»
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
