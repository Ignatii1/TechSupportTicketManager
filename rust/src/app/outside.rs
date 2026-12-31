//! Всё, что программа зовёт снаружи себя: буфер обмена, оболочка Windows, шифрование, трей. Проверки ставят на их место своё (`App::use_…`).

use super::*;

/// Как зашифровать пароль для `settings.json`.
pub type Protector = Rc<dyn Fn(&str) -> Result<String, String>>;

/// Как собрать клиента из настроек.
pub type ClientMaker = Rc<dyn Fn(&Settings) -> Option<intraservice::Client>>;

/// Кому сказать, что настройки применены.
pub type AppliedSink = Rc<dyn Fn(&Settings)>;

/// Показать подсказку трея.
pub type TraySink = Rc<dyn Fn(&str)>;

/// Нарисовать значок трея.
pub type BadgeSink = Rc<dyn Fn(crate::tray::Badge)>;

/// Выбор папки: с какой начать → выбранная; None — отмена.
pub type FolderPicker = Rc<dyn Fn(&str) -> Option<String>>;

pub(super) struct Outside {
    /// Запись в буфер обмена («Копировать»): `clipboard::set_text`; проверки окна подменяют её (`use_clipboard`).
    pub clipboard: Rc<dyn Fn(&str) -> bool>,
    /// Счётчик буфера обмена: `clipboard::sequence`; проверки окна подменяют (`use_clipboard_sequence`).
    pub clipboard_sequence: Rc<dyn Fn() -> u32>,
    /// Что в буфере, когда нажали Ctrl+V: `clipboard::pasted`; проверки окна подменяют (`use_pasted`).
    pub pasted: Rc<dyn Fn() -> clipboard::Pasted>,
    /// Чем открывать ссылку: оболочка Windows (`open_url`); проверки подменяют.
    pub opener: Rc<dyn Fn(&str)>,
    /// Выбор папки выгрузки («Выбрать…»): начало — папка из поля; `finder::pick_folder`, проверки окна подменяют (`use_folder_picker`).
    pub folder_picker: FolderPicker,
    /// Как собрать клиента из настроек: по умолчанию — `client_for`; проверки подменяют (пароль DPAPI на Linux не расшифровать).
    pub client_maker: Option<ClientMaker>,
    /// Чем шифровать набранный в «Настройках» пароль: DPAPI; проверки подменяют (`use_protector`).
    pub protector: Protector,
    /// Кому сказать, что настройки применены (main.rs: таймер, клавиша, предупреждение об http).
    pub applied: Option<AppliedSink>,
    /// Куда отдать новую подсказку трея: трей создаёт main.rs.
    pub tray_sink: Option<TraySink>,
    /// Куда отдать новый значок трея (число во «Входящих», перегруз).
    pub badge_sink: Option<BadgeSink>,
}

impl Default for Outside {
    fn default() -> Outside {
        Outside {
            clipboard: Rc::new(clipboard::set_text),
            clipboard_sequence: Rc::new(clipboard::sequence),
            pasted: Rc::new(clipboard::pasted),
            opener: Rc::new(open_url),
            folder_picker: Rc::new(finder::pick_folder),
            client_maker: None,
            protector: settings::default_protector(),
            applied: None,
            tray_sink: None,
            badge_sink: None,
        }
    }
}
