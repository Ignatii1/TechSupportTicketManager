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
    /// Слова из буфера обмена: `clipboard::text`; проверки окна подменяют (`use_clipboard_text`).
    pub clipboard_text: Rc<dyn Fn() -> Option<String>>,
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
            clipboard_text: Rc::new(clipboard::text),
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

/// Швы проверок.
impl App {
    /// Куда «Копировать» кладёт текст (проверки окна — вместо буфера обмена Windows): true — положено, false — буфер занят.
    pub fn use_clipboard(&self, write: impl Fn(&str) -> bool + 'static) {
        self.state.borrow_mut().outside.clipboard = Rc::new(write);
    }

    /// Счётчик буфера обмена (`GetClipboardSequenceNumber`): сменился, пока готовился запрос, — кто-то скопировал своё; проверки
    /// окна подставляют свой счётчик.
    pub fn use_clipboard_sequence(&self, sequence: impl Fn() -> u32 + 'static) {
        self.state.borrow_mut().outside.clipboard_sequence = Rc::new(sequence);
    }

    /// Что лежит в буфере обмена, когда нажали Ctrl+V (`clipboard::pasted`; проверки окна подставляют своё).
    pub fn use_pasted(&self, read: impl Fn() -> clipboard::Pasted + 'static) {
        self.state.borrow_mut().outside.pasted = Rc::new(read);
    }

    /// Слова в буфере обмена для «Вставить ответ» (`clipboard::text`; проверки окна подставляют своё); None — не прочесть.
    pub fn use_clipboard_text(&self, read: impl Fn() -> Option<String> + 'static) {
        self.state.borrow_mut().outside.clipboard_text = Rc::new(read);
    }

    /// Вызовы Windows для вложений панели (открыть, показать в папке, окно «Сохранить», пометка): проверки подставляют свои;
    /// боевые — `Shell::default()`.
    pub fn use_shell(&self, shell: crate::shell::Shell) {
        self.state.borrow_mut().attachments.shell = shell;
    }

    /// Пауза перед тихим чтением открытой карточки (`PANEL_PAUSE`; проверки окна — свой срок).
    pub fn use_panel_pause(&self, pause: Duration) {
        self.state.borrow_mut().reading.pause = Some(pause);
    }

    /// Как часто смотреть, не приехал ли разбор открытой карточки (`ANSWER_WATCH`; проверки окна — свой срок).
    pub fn use_answer_watch(&self, every: Duration) {
        self.state.borrow_mut().answer_watch = Some(every);
    }

    /// Окно выбора папки выгрузки («Выбрать…»): проверки окна подставляют своё; боевое — `finder::pick_folder`. Получает папку,
    /// с которой начать; None — отмена.
    pub fn use_folder_picker(&self, pick: impl Fn(&str) -> Option<String> + 'static) {
        self.state.borrow_mut().outside.folder_picker = Rc::new(pick);
    }

    /// Другие настройки выгрузки (проверки окон: без трёх секунд ожидания перед проверкой файлов); боевые — `Options::default()`.
    pub fn use_export_options(&self, options: crate::export::run::Options) {
        self.state.borrow_mut().exports.options = options;
    }

    /// Другой клиент Интрасервиса (проверки — поддельный сервер; None — API нет): как `ApplySettings`.
    pub fn use_client(&self, client: Option<intraservice::Client>) {
        // шов проверок: поиск забывается всегда; настройки применяет `apply_settings` — он забывает только при смене учётной записи
        let mut st = self.state.borrow_mut();
        st.client = client.map(Arc::new).ok_or_else(|| NO_API.to_string());
        st.capture.forget_lookup();
        st.reading.at.clear(); // свежесть — у прежнего сервера
        // клиента не было (запуск без пароля) — запомненные номера целы
        let has_client = st.client.is_ok();
        let replaced = std::mem::replace(&mut st.finder.had_client, has_client);
        drop(st);
        self.forget_found(replaced);
        self.show_panel(false);
        // открытая карточка — с нового сервера, тихо (`ForgetPanelLookups`)
        let selected = self.window.get_selected_key().to_string();
        if !selected.is_empty() {
            App::look_up(&self.window, &self.state, &self.inbox, &self.lookup_timer, &selected);
        }
    }
}
