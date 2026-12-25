//! Уведомление о новой версии (1.11.0): спросить `crate::update::check`, показать полосу доски. Сама программа ничего не
//! скачивает: «Что нового» открывает страницу выпуска.

use super::*;
use crate::update::{self, Release};

/// Что знаем о новой версии за этот запуск.
pub(super) struct Updates {
    api: String,
    /// Когда спрашивали; неудачный вопрос — тоже спрашивали.
    asked: Option<Date>,
    busy: bool,
    shown: Option<Release>,
    /// Убранная ×: до следующего запуска.
    hidden: String,
    /// Сбой уже записан: в errors.log — один за запуск.
    failed: bool,
    /// Выключили — ответ, что ещё в пути, не нужен.
    generation: u64,
}

impl Default for Updates {
    fn default() -> Updates {
        Updates {
            api: "https://api.github.com".into(),
            asked: None,
            busy: false,
            shown: None,
            hidden: String::new(),
            failed: false,
            generation: 0,
        }
    }
}

/// Можно ли спрашивать: включено, не личный режим и доска своя.
fn allowed(st: &State) -> bool {
    st.settings.check_updates && st.settings.use_intraservice && st.store.is_some()
}

impl App {
    /// Чем спрашивать о новой версии (проверки — поддельный сервер); боевой адрес — GitHub.
    pub fn use_update_api(&self, url: &str) {
        self.state.borrow_mut().updates.api = url.into();
    }

    /// Раз в минуту (main.rs): спросить, если пора.
    pub fn ask_updates(&self) {
        self.ask_updates_at(now());
    }

    /// То же с данным моментом.
    pub fn ask_updates_at(&self, now: Date) {
        let (api, generation) = {
            let mut st = self.state.borrow_mut();
            if !allowed(&st) || st.updates.busy || !update::due(st.updates.asked, now) {
                return;
            }
            st.updates.asked = Some(now);
            st.updates.busy = true;
            (st.updates.api.clone(), st.updates.generation)
        };
        let (inbox, weak) = (self.inbox.clone(), self.window.as_weak());
        std::thread::spawn(move || {
            let answer = update::check(&api, env!("CARGO_PKG_VERSION"));
            post(&inbox, &weak, Message::Update { answer, generation });
        });
    }

    pub(super) fn update_answered(w: &MainWindow, state: &Rc<RefCell<State>>, answer: Result<Option<Release>, String>, generation: u64) {
        let mut st = state.borrow_mut();
        st.updates.busy = false;
        if generation != st.updates.generation {
            return;
        }
        match answer {
            Ok(found) => {
                let skipped = &st.settings.skipped_version;
                let shown = found.filter(|r| r.version != *skipped && r.version != st.updates.hidden);
                st.updates.shown = shown;
                show(w, &st);
            }
            Err(why) if !st.updates.failed => {
                st.updates.failed = true;
                log(&st, &format!("Не спросить о новой версии: {why}"));
            }
            Err(_) => {}
        }
    }

    /// Настройки применены: спрашивать больше нельзя — полосы нет, а включат — спросим в ближайшую минуту.
    pub(super) fn updates_applied(w: &MainWindow, st: &mut State) {
        if allowed(st) {
            return;
        }
        st.updates.generation += 1;
        st.updates.asked = None;
        st.updates.shown = None;
        show(w, st);
    }

    pub(super) fn wire_updates(&self) {
        let state = self.state.clone();
        self.window.on_update_open(move || {
            let url = state.borrow().updates.shown.as_ref().map(|r| r.url.clone());
            if let Some(url) = url {
                App::open_web(&state, &url);
            }
        });
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_update_hide(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if let Some(release) = st.updates.shown.take() {
                st.updates.hidden = release.version;
            }
            show(&w, &st);
        });
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_update_skip(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if let Some(release) = st.updates.shown.take() {
                st.settings.skipped_version = release.version;
                autosync::save_settings(&mut st);
            }
            show(&w, &st);
        });
    }
}

/// Полоса — по тому, что сейчас показывать; пустая версия — полосы нет.
fn show(w: &MainWindow, st: &State) {
    w.set_update_version(st.updates.shown.as_ref().map_or("", |r| r.version.as_str()).into());
}
