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
    // на Windows настоящие вызовы подставляет `win::install`; здесь — безопасное «ничего»
    fn default() -> Shell {
        #[allow(unused_mut, reason = "меняется только на Windows")]
        let mut shell = Shell {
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
        };
        #[cfg(windows)]
        win::install(&mut shell);
        shell
    }
}

#[cfg(windows)]
mod win {
    use super::Shell;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use windows::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    use windows::Win32::UI::Shell::{AssocIsDangerous, ShellExecuteW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    pub(super) fn install(s: &mut Shell) {
        s.open = Rc::new(open);
        s.show_in_folder = Rc::new(show_in_folder);
        s.is_dangerous = Rc::new(is_dangerous);
        s.ask_save_path = Rc::new(ask_save_path);
        s.mark = Rc::new(mark);
        s.is_marked = Rc::new(is_marked);
    }

    /// Строка для Win32: с нулём на конце.
    fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
        s.as_ref().encode_wide().chain([0]).collect()
    }

    /// Файл — программой по умолчанию (`UseShellExecute` у C#). Ответ ShellExecute не больше 32 — это код ошибки.
    fn open(path: &Path) -> Result<(), String> {
        // SAFETY: строки живут до конца вызова
        let code = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), None, None, SW_SHOWNORMAL) };
        let code = code.0 as usize;
        // 26–32 — свои коды ShellExecute (SE_ERR_*), не номера ошибок Windows: текст системы для них был бы о другом
        match code {
            33.. => Ok(()),
            // 0 — не хватило памяти или ресурсов; текст системы для 0 — «Операция успешно завершена»
            0 => Err("Windows не хватило памяти или ресурсов".into()),
            27 | 31 => Err("нет программы, которая открывает такие файлы".into()),
            26..=32 => Err(format!("Windows не открыла файл (код ShellExecute {code})")),
            _ => Err(std::io::Error::from_raw_os_error(code as i32).to_string()),
        }
    }

    /// `explorer.exe /select,"путь"`; сбой молча, как у C#. Кавычки — как есть: обычное экранирование аргументов их портит.
    fn show_in_folder(path: &Path) {
        // молча, как у C#: папку видно и без нас
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn();
    }

    /// `AssocIsDangerous` по окончанию имени; без окончания — как у C# (пустая строка спрашивается так же).
    fn is_dangerous(path: &Path) -> bool {
        let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let ext = wide(ext);
        // SAFETY: строка с нулём живёт до конца вызова
        unsafe { AssocIsDangerous(PCWSTR(ext.as_ptr())).as_bool() }
    }

    /// Окно «Сохранить» с подсказанным именем и вопросом о замене; без хозяина (нет описателя окна под рукой). None — закрыли.
    // ponytail: окно без хозяина — не привязано к окну панели (у C# `ShowDialog(this)`); на Windows не проверено
    fn ask_save_path(name: &str) -> Option<PathBuf> {
        let filter = match Path::new(name).extension() {
            Some(e) => {
                let ext = format!(".{}", e.to_string_lossy());
                format!("Файл {ext}\0*{ext}\0Все файлы\0*.*\0")
            }
            None => "Все файлы\0*.*\0".to_string(),
        };
        // список фильтров кончается двойным нулём
        let filter: Vec<u16> = filter.encode_utf16().chain([0]).collect();
        let title = wide("Сохранить вложение");
        // длинные пути: буфер на 32768 знаков; имя в него — с обрезкой, нуль на конце остаётся
        let mut file = vec![0u16; 32768];
        for (slot, c) in file.iter_mut().zip(name.encode_utf16().take(32767)) {
            *slot = c;
        }
        let mut ofn = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            nFilterIndex: 1,
            lpstrFile: windows::core::PWSTR(file.as_mut_ptr()),
            nMaxFile: file.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        // SAFETY: все буферы живут до конца вызова, nMaxFile — их настоящий размер
        if !unsafe { GetSaveFileNameW(&mut ofn) }.as_bool() {
            return None;
        }
        let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        let chosen = String::from_utf16_lossy(&file[..end]);
        (!chosen.is_empty()).then(|| PathBuf::from(chosen))
    }

    fn stream(path: &Path) -> PathBuf {
        let mut s = path.as_os_str().to_os_string();
        s.push(":Zone.Identifier");
        s.into()
    }

    /// Поток `Zone.Identifier` — «из интернета» (ZoneId=3), с адресами заявки и файла, если они есть. Не NTFS, нет прав — false.
    fn mark(path: &Path, ticket_url: &str, file_url: &str) -> bool {
        let mut text = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
        if !ticket_url.is_empty() {
            text.push_str(&format!("ReferrerUrl={ticket_url}\r\n"));
        }
        if !file_url.is_empty() {
            text.push_str(&format!("HostUrl={file_url}\r\n"));
        }
        std::fs::write(stream(path), text).is_ok()
    }

    fn is_marked(path: &Path) -> bool {
        std::fs::read(stream(path)).is_ok_and(|b| String::from_utf8_lossy(&b).contains("ZoneId=3"))
    }
}
