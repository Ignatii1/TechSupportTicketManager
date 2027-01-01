//! Что программа говорит о себе: строка о данных внизу доски и строка цифр в «Настройках» (запуск, память, размер exe).

use super::*;

#[derive(Default)]
pub(super) struct Header {
    /// «42 карточки за 3 мс» или почему доски нет.
    pub loaded: String,
    /// Окно на экране через столько после создания процесса (ставит `mark_shown`).
    pub shown_after: Option<Duration>,
    /// Этапы запуска — отметки от создания процесса (main.rs): где ушло время до окна.
    pub stages: Vec<(&'static str, Duration)>,
    /// Размер exe — один раз: пока процесс жив, он не меняется.
    pub exe_bytes: Option<u64>,
    /// Шапка: откуда доска и что с ней; не записалось — почему, впереди.
    pub notice: String,
    pub save_problem: String,
    /// Что сказала загрузка настроек (пусто — всё прочитано): main.rs показывает это уведомлением у значка.
    pub settings_problem: String,
}

/// Доска своя, всё прочиталось: сказать, кроме этого, нечего — и строки внизу нет.
pub(super) fn usual_notice(dir: &Path) -> String {
    format!("Доска — {}", dir.display())
}

/// Что с данными: чья доска и где она; не прочитались настройки — сначала это.
pub fn notice(dir: &Path, problem: &str, writable: bool, unread: Option<&str>) -> String {
    let base = match (writable, unread) {
        (_, Some(e)) => format!("{e} — доска только для чтения, файл не тронут."),
        (true, None) => usual_notice(dir),
        (false, None) => {
            "Доску держит другая копия программы — доска только для чтения. Закройте её и запустите программу снова.".to_string()
        }
    };
    if problem.is_empty() { base } else { format!("{problem}. {base}") }
}

impl App {
    /// Проблема загрузки настроек (`load_settings`); пусто — настройки прочитаны.
    pub fn settings_problem(&self) -> String {
        self.state.borrow().header.settings_problem.clone()
    }

    /// Ещё строка в шапку (например, что глобальная клавиша не заработала).
    pub fn add_notice(&self, text: &str) {
        let mut st = self.state.borrow_mut();
        st.header.notice = format!("{text}. {}", st.header.notice);
        App::show_notice(&self.window, &st);
    }

    /// Окно показано — запомнить, сколько прошло с запуска процесса.
    pub fn mark_shown(&self) {
        let after = metrics::since_start();
        self.state.borrow_mut().header.shown_after = after;
        after.into_iter().for_each(crate::diagnostics::shown);
        self.update_metrics();
        self.note_facts();
    }

    /// Внизу «Настроек»: версия и цифры — размер exe, память, запуск, чтение доски.
    pub fn update_metrics(&self) {
        let figures = App::figures(&self.state.borrow());
        self.settings.set_about(figures.into());
    }

    pub(super) fn figures(st: &State) -> String {
        let mut parts = vec![concat!("TicketBoard ", env!("CARGO_PKG_VERSION")).to_string()];
        if let Some(size) = st.header.exe_bytes {
            parts.push(format!("exe {}", metrics::megabytes(size)));
        }
        if let Some(m) = metrics::memory() {
            parts.push(format!("память {} (частная {})", metrics::megabytes(m.working), metrics::megabytes(m.private)));
        }
        if let Some(d) = st.header.shown_after {
            parts.push(metrics::startup_text(d, &st.header.stages));
        }
        parts.push(st.header.loaded.clone());
        parts.join(" · ")
    }

    /// Отметка этапа запуска (main.rs): сколько прошло от создания процесса к его концу. Нет данных — нет отметки.
    pub fn startup_stage(&self, name: &'static str, at: Option<Duration>) {
        if let Some(at) = at {
            self.state.borrow_mut().header.stages.push((name, at));
        }
    }

    pub(super) fn show_notice(w: &MainWindow, st: &State) {
        let text = if st.header.save_problem.is_empty() {
            st.header.notice.clone()
        } else {
            format!("{}. {}", st.header.save_problem, st.header.notice)
        };
        w.set_notice(text.into());
        w.set_notice_problem(!st.header.save_problem.is_empty());
        // всё как всегда — строки внизу нет: место доске
        w.set_notice_shown(!st.header.save_problem.is_empty() || st.header.notice != usual_notice(&st.data_dir));
    }
}
