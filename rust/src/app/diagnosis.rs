//! Диагностика в окне (1.23.0): что программа знает о себе и компьютере сейчас, строка и кнопка в «Настройках». Считают — `crate::diagnostics`.

use super::{App, State, now};
use crate::board::Status;
use crate::diagnostics::{self, report};
use crate::export::{AttachmentScope, closed::ExportReach};
use crate::{SettingsWindow, metrics};
use slint::ComponentHandle;
use std::time::Duration;

/// Раз в столько таймер смотрит, отвечает ли окно.
pub const LOOKS_EVERY: Duration = Duration::from_secs(2);

fn yes(on: bool) -> &'static str {
    if on { "да" } else { "нет" }
}

/// Сколько карточек в каждой колонке.
fn board_line(st: &State) -> String {
    let columns = st.settings.columns();
    let count = |status| st.board.all().filter(|t| t.status == status).count();
    Status::ALL.map(|status| format!("{} {}", columns.title(status), count(status))).join(", ")
}

/// Что включено; адресов, имён входа и паролей здесь нет.
fn settings_line(st: &State) -> String {
    let s = &st.settings;
    let closed = match (s.auto_export_closed, s.auto_export_reach) {
        (false, _) => "нет",
        (true, ExportReach::Mine) => "мои",
        (true, ExportReach::Closed) => "все закрытые",
        (true, ExportReach::All) => "все заявки",
        (true, ExportReach::Other(_)) => "иначе",
    };
    let files = match s.knowledge_attachments {
        AttachmentScope::Mine => "моих заявок",
        AttachmentScope::All => "всех заявок",
        AttachmentScope::None => "нет",
        AttachmentScope::Other(_) => "иначе",
    };
    [
        format!("Интрасервис {}", yes(s.use_intraservice)),
        format!("автообновление каждые {} мин", s.auto_sync_minutes),
        format!("закрытые в базу: {closed}"),
        format!("открытые в базу: {}", yes(s.knowledge_open_tickets)),
        format!("вложения: {files}"),
        format!("текст снимков: {}", yes(s.knowledge_image_text)),
        format!("GitHub: {}", yes(s.knowledge_git_push)),
        format!("отвечать в заявку: {}", yes(s.allow_reply())),
        format!("статус при переносе: {}", yes(s.stored_status_offer())),
        format!("вид «По ходу»: {}", yes(s.board_by_turn)),
        format!("молчит после {} дн.", s.silent_days),
        format!("маркировка: {}", yes(!s.marking_url.is_empty())),
        format!("новые версии: {}", yes(s.check_updates)),
        format!("клавиша {}", s.hotkey),
    ]
    .join("; ")
}

impl App {
    /// Строки отчёта о том, что есть сейчас.
    fn facts(&self) -> Vec<(String, String)> {
        let st = self.state.borrow();
        let window = self.window.window();
        let size = window.size().to_logical(window.scale_factor());
        let screen = format!("масштаб {} %, окно {}×{}", (window.scale_factor() * 100.0).round(), size.width.round(), size.height.round());
        let started = metrics::since_start().map_or(String::new(), report::running);
        let facts = [
            ("Система", metrics::system()),
            ("Экран", screen),
            ("Работает", started),
            ("Цифры", App::figures(&st)),
            ("Доска", board_line(&st)),
            ("Настройки", settings_line(&st)),
            ("Последний заход базы", st.exports.line.clone()),
        ];
        facts.into_iter().filter(|(_, value)| !value.is_empty()).map(|(name, value)| (name.to_string(), value)).collect()
    }

    /// Каждые две секунды: отвечало ли окно, сколько занято памяти — и цифры внизу «Настроек».
    pub fn look(&self) {
        diagnostics::look(LOOKS_EVERY);
        if let Some(memory) = metrics::memory() {
            diagnostics::memory(memory.private);
        }
        self.update_metrics();
    }

    /// Раз в минуту и когда окно показано: что сейчас — для отчёта, что посчитано — на диск.
    pub fn note_facts(&self) {
        diagnostics::know(self.facts());
        diagnostics::save();
    }

    /// Строка «что не так» в «Настройках» — на миг их открытия.
    pub(super) fn show_diagnosis(w: &SettingsWindow) {
        w.set_diagnosis(report::line(&diagnostics::tally(), now().naive_local()).into());
        w.set_diagnosis_copied(Default::default());
    }

    pub(super) fn wire_diagnostics(&self) {
        let app = self.downgrade();
        self.settings.on_copy_report(move || {
            let Some(app) = app.upgrade() else { return };
            diagnostics::know(app.facts());
            let copied = (app.state.borrow().outside.clipboard)(&diagnostics::report());
            let said = if copied {
                "Скопирован — можно вставить в чат или письмо"
            } else {
                "Буфер обмена занят — нажмите ещё раз"
            };
            app.settings.set_diagnosis_copied(said.into());
        });
    }
}
