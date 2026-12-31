//! Уведомление о новой версии (1.11.0): спросить `crate::update::check`, показать полосу доски. Сама программа ничего не
//! скачивает: «Что нового» открывает страницу выпуска.

use super::*;
use crate::update::{self, Release};

/// Ответ на вопрос: на который и до какого «выключили».
pub(super) struct Answered {
    run: u64,
    generation: u64,
    answer: Result<Option<Release>, String>,
}

/// Что знаем о новой версии за этот запуск.
pub(super) struct Updates {
    api: String,
    /// Когда спрашивали; неудачный вопрос — тоже спрашивали.
    asked: Option<Date>,
    busy: Runs,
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
            busy: Runs::default(),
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
        let (api, run, generation) = {
            let mut st = self.state.borrow_mut();
            if !allowed(&st) || st.updates.busy.on() || !update::due(st.updates.asked, now) {
                return;
            }
            st.updates.asked = Some(now);
            (st.updates.api.clone(), st.updates.busy.start(), st.updates.generation)
        };
        let tell = teller(&self.inbox, &self.window);
        let answered = move |answer| tell(Message::Update(Answered { run, generation, answer }));
        work::ask(Job::Update, move || update::check(&api, env!("CARGO_PKG_VERSION")), answered);
    }

    pub(super) fn update_answered(w: &MainWindow, state: &Rc<RefCell<State>>, Answered { run, generation, answer }: Answered) {
        let mut st = state.borrow_mut();
        if !st.updates.busy.end(run) || generation != st.updates.generation {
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
