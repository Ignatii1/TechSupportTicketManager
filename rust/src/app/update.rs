//! Уведомление о новой версии (1.11.0): спросить `crate::update::check`, показать полосу доски. «Обновить» (1.22.0) — только нажатием: скачать,
//! сверить, поставить на место (`update::install`), а потом, тоже нажатием, — перезапустить. «Что нового» открывает страницу выпуска.

use super::*;
use crate::update::{self, Release, install};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Ответ на вопрос: на который и до какого «выключили».
pub(super) struct Answered {
    run: u64,
    generation: u64,
    answer: Result<Option<Release>, String>,
}

/// Шаг обновления: которого и что.
pub(super) struct Step {
    run: u64,
    what: Moved,
}

enum Moved {
    /// Скачано процентов.
    Loaded(u64),
    Done(Result<(), String>),
}

/// Докуда дошло обновление.
#[derive(Default)]
enum Stage {
    #[default]
    Offered,
    Loading {
        percent: u64,
        stop: Arc<AtomicBool>,
    },
    /// Новый exe на месте, работает ещё прежний — под именем «….old», и Windows его держит: следующую версию ставить некуда, пока не
    /// перезапустились. `warned` — сказано, что пропадёт несохранённый ответ.
    Ready {
        warned: bool,
    },
    Failed(String),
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
    /// Откуда качать.
    site: String,
    /// Работающий exe: имя спрашивается при запуске — после замены Windows назвала бы его прежним.
    exe: Option<PathBuf>,
    stage: Stage,
    installs: Runs,
    /// Выходим, чтобы запустить этот exe.
    restart: Option<PathBuf>,
}

impl Updates {
    /// Полоса больше не нужна: и скачивание тоже.
    fn leave(&mut self) -> Option<Release> {
        if let Stage::Loading { stop, .. } = &self.stage {
            stop.store(true, SeqCst);
        }
        self.installs.forget();
        // поставленная остаётся поставленной, даже когда полосу убрали
        if !matches!(self.stage, Stage::Ready { .. }) {
            self.stage = Stage::Offered;
        }
        self.shown.take()
    }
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
            site: install::SITE.into(),
            exe: std::env::current_exe().ok(),
            stage: Stage::Offered,
            installs: Runs::default(),
            restart: None,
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

    /// Откуда качать новую версию и какой exe она заменит (проверки — свой сервер и свой файл).
    pub fn use_update_site(&self, site: &str, exe: &Path) {
        let updates = &mut self.state.borrow_mut().updates;
        (updates.site, updates.exe) = (site.into(), Some(exe.into()));
    }

    /// После выхода запустить этот exe: нажали «Перезапустить» (main.rs).
    pub fn restart(&self) -> Option<PathBuf> {
        self.state.borrow().updates.restart.clone()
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
            // уже ставится или стоит: разговор о следующей — после перезапуска
            Ok(_) if matches!(st.updates.stage, Stage::Loading { .. } | Stage::Ready { .. }) => {}
            Ok(found) => {
                let skipped = &st.settings.skipped_version;
                let shown = found.filter(|r| r.version != *skipped && r.version != st.updates.hidden);
                st.updates.stage = Stage::Offered;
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
        st.updates.leave();
        show(w, st);
    }

    /// «Обновить» — скачать и поставить; «Перезапустить» — выйти, а `main` запустит новую.
    fn update_go(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut guard = state.borrow_mut();
        // черновики живут до выхода, а кнопка «Перезапустить» о выходе не напоминает
        let unsent = guard.replies.unsent();
        let updates = &mut guard.updates;
        match updates.stage {
            Stage::Loading { .. } => return,
            Stage::Ready { warned: false } if unsent => {
                updates.stage = Stage::Ready { warned: true };
                return show(w, &guard);
            }
            Stage::Ready { .. } => {
                updates.restart = updates.exe.clone();
                // цикл уже кончился — выходим и так
                let _ = slint::quit_event_loop();
                return;
            }
            Stage::Offered | Stage::Failed(_) => {}
        }
        let (Some(exe), Some(running)) = (updates.shown.as_ref().and_then(|r| r.exe.clone()), updates.exe.clone()) else { return };
        let (stop, run, site) = (Arc::new(AtomicBool::new(false)), updates.installs.start(), updates.site.clone());
        updates.stage = Stage::Loading { percent: 0, stop: stop.clone() };
        let (tell, step) = (teller(inbox, w), teller(inbox, w));
        let load = move || {
            let mut said = 0;
            install::install(&site, &exe, &running, &stop, &mut |got| {
                let percent = got * 100 / exe.size;
                if percent > said {
                    said = percent;
                    step(Message::Install(Step { run, what: Moved::Loaded(percent) }));
                }
            })
        };
        work::ask(Job::Install, load, move |done| tell(Message::Install(Step { run, what: Moved::Done(done) })));
        show(w, &guard);
    }

    pub(super) fn install_stepped(w: &MainWindow, state: &Rc<RefCell<State>>, Step { run, what }: Step) {
        let mut st = state.borrow_mut();
        let updates = &mut st.updates;
        let now = match (what, &mut updates.stage) {
            (Moved::Loaded(got), Stage::Loading { percent, .. }) if updates.installs.is(run) => {
                *percent = got;
                None
            }
            (Moved::Loaded(_), _) => return,
            (Moved::Done(done), _) if updates.installs.end(run) => Some(done),
            (Moved::Done(_), _) => return,
        };
        let failed = now.as_ref().and_then(|done| done.as_ref().err().cloned());
        match now {
            None => {}
            Some(Ok(())) => updates.stage = Stage::Ready { warned: false },
            Some(Err(why)) => updates.stage = Stage::Failed(why),
        }
        if let Some(why) = failed {
            log(&st, &format!("Не обновиться: {why}"));
        }
        show(w, &st);
    }

    pub(super) fn wire_updates(&self) {
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_update_go(move || weak.upgrade().into_iter().for_each(|w| App::update_go(&w, &state, &inbox)));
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
            if let Some(release) = st.updates.leave() {
                st.updates.hidden = release.version;
            }
            show(&w, &st);
        });
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_update_skip(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if let Some(release) = st.updates.leave() {
                st.settings.skipped_version = release.version;
                autosync::save_settings(&mut st);
            }
            show(&w, &st);
        });
    }
}

/// Полоса — по тому, что сейчас показывать; пустая версия — полосы нет.
fn show(w: &MainWindow, st: &State) {
    let updates = &st.updates;
    let version = updates.shown.as_ref().map_or("", |r| r.version.as_str());
    let can = updates.exe.is_some() && updates.shown.as_ref().is_some_and(|r| r.exe.is_some());
    let (words, action) = match &updates.stage {
        Stage::Offered => (format!("Вышла версия {version}"), if can { "Обновить".into() } else { String::new() }),
        Stage::Loading { percent, .. } => (format!("Вышла версия {version}"), format!("Скачиваю… {percent} %")),
        Stage::Ready { warned: false } => (format!("Версия {version} на месте — заработает после перезапуска"), "Перезапустить".into()),
        Stage::Ready { warned: true } => {
            ("Есть неотправленный ответ — при перезапуске он пропадёт".into(), "Всё равно перезапустить".into())
        }
        Stage::Failed(why) => (format!("Версия {version} не поставлена: {why}"), "Обновить".into()),
    };
    w.set_update_words(words.into());
    w.set_update_action(action.into());
    w.set_update_loading(matches!(updates.stage, Stage::Loading { .. }));
    w.set_update_ready(matches!(updates.stage, Stage::Ready { .. }));
    w.set_update_version(version.into());
}
