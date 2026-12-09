//! Меню трея и тексты уведомлений у значка — как `SetupTray` и `ShowTrayNotification` у C# (`App.xaml.cs`). Чистые части:
//! какие пункты, в каком порядке, какие серые; само меню рисует `Tray` из `ui/board.slint`, `main.rs` его наполняет.

/// Что делает пункт меню.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Capture,
    Import,
    Refresh,
    Search,
    DataFolder,
    Autostart,
    Settings,
    Quit,
}

/// Строка меню: `action: None` — разделитель; `checked` — только у «Запускать вместе с Windows».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayItem {
    pub action: Option<TrayAction>,
    pub text: String,
    pub enabled: bool,
    pub checked: Option<bool>,
}

fn item(action: TrayAction, text: &str, enabled: bool) -> TrayItem {
    TrayItem { action: Some(action), text: text.to_string(), enabled, checked: None }
}

fn separator() -> TrayItem {
    TrayItem { action: None, text: String::new(), enabled: true, checked: None }
}

/// Меню как у C#: импорт и «Обновить статусы» серые, пока идёт своё; `autostart` — запись в реестре есть.
pub fn menu(hotkey: &str, importing: bool, refreshing: bool, autostart: bool) -> Vec<TrayItem> {
    vec![
        item(TrayAction::Open, "Открыть", true),
        item(TrayAction::Capture, &format!("Быстрое добавление\t{hotkey}"), true),
        item(TrayAction::Import, "Импорт моих заявок", !importing),
        item(TrayAction::Refresh, "Обновить статусы\tF5", !refreshing),
        item(TrayAction::Search, "Поиск заявок и выгрузка…", true),
        separator(),
        TrayItem { checked: Some(autostart), ..item(TrayAction::Autostart, "Запускать вместе с Windows", true) },
        item(TrayAction::DataFolder, "Открыть папку с данными", true),
        item(TrayAction::Settings, "Настройки…", true),
        separator(),
        item(TrayAction::Quit, "Выход", true),
    ]
}

/// Настройки не прочитались — уведомление с текстом проблемы; всё хорошо — его нет.
pub fn settings_problem_note(problem: &str) -> Option<(String, String)> {
    (!problem.is_empty()).then(|| ("Настройки не прочитаны".to_string(), problem.to_string()))
}

/// Глобальная клавиша не встала: ошибка и совет второй строкой.
pub fn hotkey_failure_note(error: &str) -> (String, String) {
    ("Хоткей не работает".to_string(), format!("{error}\nПоменяй хоткей в настройках"))
}

/// По http пароль уходит открытым текстом: предупреждение, только когда клиент есть (`IsHttp` у C#: пробелы и регистр не важны).
pub fn http_note(has_client: bool, base_url: &str) -> Option<(String, String)> {
    (has_client && base_url.trim().to_lowercase().starts_with("http://"))
        .then(|| ("Интрасервис по http".to_string(), "Пароль передаётся открытым текстом. Лучше адрес https://".to_string()))
}

/// Что нарисовано на значке: число во «Входящих» (всех карточек) и перегружена ли «В работе» (всех карточек).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Badge {
    pub inbox: usize,
    pub overloaded: bool,
}

/// Подсказка значка (заглушка карточки В1-1: пустая строка).
pub fn tip(_badge: Badge, _export: &str) -> String {
    String::new()
}

/// Значок `px`×`px`, RGBA8 с прямой альфой (заглушка карточки В1-1: прозрачный квадрат).
pub fn icon(px: u32, _taskbar_dark: bool, _window_dark: bool, _badge: Badge) -> Vec<u8> {
    vec![0; (px * px * 4) as usize]
}
