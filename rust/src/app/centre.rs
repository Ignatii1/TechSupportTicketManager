//! Окно «База знаний» (`ui/centre.slint`): показать, что говорят правила (`centre.rs`), прочитать папку и git в потоке, передать нажатия.
//! Что сделал заход, приходит от него самого (`Message::AutoExport`); заход и отправка идут и без окна — журнал ведётся всегда.

use super::*;
use crate::centre::{self, Journal, Look, OpenRow, Sent, Tone};
use crate::diagnostics::{self, Use};
use crate::export::ask::{Place, files_in_base};
use crate::export::files::volume;
use crate::git::{GitOutcome, GitState};
use crate::knowledge::open_cards;
use crate::{JournalData, OpenRowData, TileData};

/// Прочитанное потоком: чужое поколение (папка с тех пор другая, спросили снова) отбрасывается.
pub(super) struct Looked {
    generation: u64,
    look: Look,
}

type Inbox = Arc<Mutex<Vec<Looked>>>;

/// Заход автовыгрузки или отправка упали: какая работа и почему.
pub(super) struct Fell {
    pub run: u64,
    pub job: Job,
    pub why: String,
    pub started: ExportStart,
}

/// Окно «База знаний» в состоянии приложения.
#[derive(Default)]
pub(super) struct Centre {
    handle: Option<(slint::Weak<CentreWindow>, Inbox)>,
    journal: Journal,
    look: Option<Look>,
    generation: u64,
    /// Заходы и отправки: на какие ещё не ответили.
    pub runs: Runs,
    /// Которая это база: растёт, когда сменилась папка или учётная запись.
    base: u64,
    /// Строки сервера, по которым заходы проверяли открытые заявки: про чужую карточку автообновление может ещё не знать.
    rows: HashMap<i32, intraservice::Found>,
    /// Галочка не записалась — почему.
    refused: String,
    /// Отметка выгрузки закрытых, забытая этой галочкой: вернут — продолжить с того же места, а не с недели назад.
    mark: Option<autoexport::SavedMark>,
    tiles: Rc<VecModel<TileData>>,
    open: Rc<VecModel<OpenRowData>>,
    lines: Rc<VecModel<JournalData>>,
}

impl Centre {
    /// Учётная запись или папка другие: прежние журнал, числа и ответы ни к чему.
    pub fn forget(&mut self) {
        (self.journal, self.look) = Default::default();
        self.rows.clear();
        self.generation += 1;
        self.base += 1;
    }

    /// Которая это база: команда, начатая при другой, в журнал этой не пишет.
    pub fn base(&self) -> u64 {
        self.base
    }

    /// Заход кончился.
    pub fn passed(&mut self, report: autoexport::Report) {
        self.journal.pass(&report, now());
        self.rows.extend(report.rows.into_iter().map(|row| (row.id, row)));
    }

    /// Отправка по кнопке кончилась.
    pub fn pushed(&mut self, outcome: &GitOutcome) {
        self.journal.pushed(outcome, now());
    }

    /// В базу записали не заходом: «В базу знаний», выгрузка из окна поиска.
    pub fn tell(&mut self, failed: bool, text: &str) {
        self.journal.tell(if failed { Tone::Trouble } else { Tone::Plain }, text, now());
    }

    fn window(&self) -> Option<CentreWindow> {
        self.handle.as_ref()?.0.upgrade().filter(|w| w.window().is_visible())
    }
}

/// Заход идёт — вместе с автообновлением, после которого он начнётся, — или идёт отправка.
fn busy(st: &State) -> bool {
    st.exports.busy.load(Ordering::SeqCst) || st.sync.export_after
}

/// Настройки базы можно менять, а базу — писать: доска своя и `settings.json` прочитан.
fn writable(st: &State) -> bool {
    st.store.is_some() && st.header.settings_problem.is_empty()
}

/// Почему база не обновляется; пусто — обновляется.
fn why_not(st: &State) -> String {
    let client = match &st.client {
        _ if !st.header.settings_problem.is_empty() => Err(st.header.settings_problem.as_str()),
        Err(why) => Err(why.as_str()),
        Ok(_) => Ok(()),
    };
    centre::why_not(st.store.is_some(), client, &st.settings)
}

fn can_push(st: &State) -> bool {
    let git = st.centre.look.as_ref().map(|look| &look.git);
    writable(st) && !busy(st) && git.is_some_and(|git| *git != GitState::NotRepo)
}

fn tone(tone: Tone) -> i32 {
    match tone {
        Tone::Quiet => 0,
        Tone::Plain => 1,
        Tone::Good => 2,
        Tone::Trouble => 3,
    }
}

fn row_data(row: OpenRow, columns: &Columns) -> OpenRowData {
    OpenRowData {
        id: row.id,
        number: format!("#{}", row.id).into(),
        title: row.title.into(),
        column: columns.title(row.status).into(),
        base: match row.place {
            None => 0,
            Some(Place::Present) => 1,
            Some(Place::Stale) => 2,
            Some(Place::Missing) => 3,
            Some(Place::Unknown) => 4,
        },
        sent: match row.sent {
            Sent::Unknown => 0,
            Sent::Yes => 1,
            Sent::Waits => 2,
        },
    }
}

impl App {
    /// Окно «База знаний» (кнопка доски, трей, строка о базе в окне поиска): одно; открытое — вперёд. Прежние числа видны, пока
    /// папка читается заново.
    pub fn show_centre(&self) {
        App::open_centre(&self.centre, &self.state);
    }

    fn open_centre(w: &CentreWindow, state: &Rc<RefCell<State>>) {
        diagnostics::used(Use::Centre);
        state.borrow_mut().centre.refused.clear();
        repaint::come_forward(w);
        App::look_at_base(state);
    }

    /// Папка базы, git и файлы открытых заявок — заново, в потоке: базе бывает на сетевом диске. Закрытому окну не нужно.
    pub(super) fn look_at_base(state: &Rc<RefCell<State>>) {
        {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let (Some(w), Some((_, inbox))) = (st.centre.window(), &st.centre.handle) else { return };
            let tell = work::teller(inbox, &w, |w| w.invoke_deliver());
            st.centre.generation += 1;
            let generation = st.centre.generation;
            let known = |id: &i32| st.known_rows.get(id).or_else(|| st.centre.rows.get(id)).cloned();
            let rows: Vec<intraservice::Found> = open_cards(&st.board).iter().filter_map(|c| known(&c.id)).collect();
            let (settings, data_dir) = (st.settings.clone(), st.data_dir.clone());
            let look = move || {
                let dir = settings.knowledge_path(&data_dir);
                let files = files_in_base(&dir, &rows).into_iter().map(|(path, place)| (place, path));
                let look = Look {
                    places: rows.iter().map(|r| r.id).zip(files).collect(),
                    volume: volume(&dir),
                    git: autoexport::git_state(&settings, &data_dir),
                };
                tell(Looked { generation, look });
                Ok(())
            };
            work(Job::CentreLook, look, |_| {}); // числа — какими были: откроют окно снова — прочтутся
        }
        App::show_centre_in(&state.borrow());
    }

    /// Всё, что показывает окно, — из состояния; закрытое окно не трогаем.
    pub(super) fn show_centre_in(st: &State) {
        let Some(w) = st.centre.window() else { return };
        let (c, now) = (&st.centre, now());
        let (open, look) = (open_cards(&st.board), c.look.as_ref());
        let tiles = centre::tiles(&c.journal, look, &open, &st.settings, now);
        w.set_closed_label(tiles.last().map_or("", |t| t.title.as_str()).into());
        let tile = |t: centre::Tile| TileData {
            title: t.title.into(),
            value: t.value.into(),
            note: t.note.text.into(),
            note_tone: tone(t.note.tone),
            detail: t.detail.text.into(),
            detail_tone: tone(t.detail.tone),
        };
        put(&c.tiles, tiles.into_iter().map(tile).collect());
        let columns = st.settings.columns();
        // выбранная строка — заявка, а не место: строки сдвинулись — выбор за ней, её нет — не выбрано ничего
        let chosen = open.iter().position(|card| card.id == w.get_current_id());
        put(&c.open, centre::rows(&open, look).into_iter().map(|row| row_data(row, &columns)).collect());
        w.set_current(chosen.map_or(-1, |i| i as i32));
        let line = |e: &centre::Entry| JournalData {
            time: centre::moment(e.at, now).into(),
            text: e.line.text.as_str().into(),
            tone: tone(e.line.tone),
        };
        put(&c.lines, c.journal.entries().map(line).collect());
        w.set_folder(st.settings.knowledge_path(&st.data_dir).to_string_lossy().as_ref().into());
        let (server, address) = match look.map(|l| &l.git) {
            Some(GitState::Repo { server, address, .. }) => (server.as_str(), address.as_str()),
            _ => ("", ""),
        };
        w.set_server(server.into());
        w.set_address(address.into());
        let why = why_not(st);
        w.set_busy(busy(st));
        w.set_can_refresh(why.is_empty() && !busy(st));
        w.set_can_push(can_push(st));
        // Интрасервис выключен по воле — это не беда: обычной строкой
        let (idle, why) = if st.alone() && writable(st) { (why.as_str(), "") } else { ("", why.as_str()) };
        w.set_idle(idle.into());
        w.set_trouble(centre::troubles(&c.refused, why, look.map(|l| &l.git), &st.settings, &c.journal).into());
        w.set_can_switch(writable(st));
        w.set_keep_open(st.settings.knowledge_open_tickets);
        w.set_keep_closed(st.settings.auto_export_closed);
        w.set_push_itself(st.settings.knowledge_git_push);
        w.set_read_images(st.settings.knowledge_image_text);
    }

    /// «Отправить в GitHub сейчас»: только git, в потоке; занято — как у захода, чтобы они не встретились в одной папке.
    fn start_push(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        {
            let mut st = state.borrow_mut();
            if !can_push(&st) {
                return;
            }
            let run = st.centre.runs.start();
            let ended = ExportEnd::begin(st.exports.busy.clone(), inbox, w);
            let (export, began) = (st.exports.state.clone(), ExportStart::of(&st));
            let (fell, start) = (ended.clone(), began.clone());
            let push = move || {
                let outcome = export.lock().unwrap_or_else(|e| e.into_inner()).push(now());
                let done = if let Some(GitOutcome::Failed(why)) = &outcome { Err(why.clone()) } else { Ok(()) };
                if let Some(outcome) = outcome {
                    (ended.tell)(Message::Pushed { run, outcome, started: began });
                }
                done
            };
            let job = Job::Push;
            work(job, push, move |why| (fell.tell)(Message::ExportFell(Fell { run, job, why, started: start })));
        }
        App::show_centre_in(&state.borrow());
    }

    /// Отправка кончилась: журнал, строка трея, числа; папка или учётная запись за это время другие — итог не о них.
    pub(super) fn push_done(state: &Rc<RefCell<State>>, run: u64, outcome: &GitOutcome, started: &ExportStart) {
        {
            let mut st = state.borrow_mut();
            st.centre.runs.end(run);
            if !started.still(&st) {
                return;
            }
            st.centre.pushed(outcome);
            st.exports.line = autoexport::with_git(&st.exports.line, outcome);
            st.feed_tray();
        }
        App::base_changed(state);
    }

    /// Заход или отправка упали: строка журнала, а о заходе — и в подсказке трея. Что успели записать, окно посмотрит заново.
    pub(super) fn export_fell(state: &Rc<RefCell<State>>, Fell { run, job, why, started }: &Fell) {
        {
            let mut st = state.borrow_mut();
            if !st.centre.runs.end(*run) || !started.still(&st) {
                return;
            }
            let pass = *job == Job::AutoExport;
            let said = format!("{}: {why}", if pass { "выгрузка" } else { "отправка" });
            st.centre.tell(true, &said);
            if pass && export_can_run(&st) {
                st.exports.line = said;
                st.feed_tray();
            }
        }
        App::base_changed(state);
    }

    /// Галочка: в `settings.json` и в работу, как «Сохранить» окна «Настройки»; не записалась — назад, с причиной.
    fn switched(&self) {
        let w = &self.centre;
        let saved = {
            let mut st = self.state.borrow_mut();
            if !writable(&st) {
                return App::show_centre_in(&st);
            }
            let mut new = st.settings.clone();
            new.knowledge_open_tickets = w.get_keep_open();
            new.auto_export_closed = w.get_keep_closed();
            new.knowledge_git_push = w.get_push_itself();
            new.knowledge_image_text = w.get_read_images();
            match (st.settings.auto_export_closed, new.auto_export_closed) {
                (true, false) => st.centre.mark = autoexport::SavedMark::of(&st.settings),
                (false, true) => {
                    if let Some(mark) = st.centre.mark.clone().filter(|mark| mark.serves(&new, &st.data_dir)) {
                        mark.put_into(&mut new);
                    }
                }
                _ => {}
            }
            new.save(&st.data_dir).map(|()| new)
        };
        match saved {
            Err(why) => {
                self.state.borrow_mut().centre.refused = format!("Не удалось сохранить: {why}");
                App::show_centre_in(&self.state.borrow());
            }
            Ok(new) => {
                self.state.borrow_mut().centre.refused.clear();
                self.show_knowledge_switches(&new); // открытая форма «Настроек» не вернёт прежнего своим «Сохранить»
                self.apply_settings(new);
            }
        }
    }

    pub(super) fn wire_centre(&self) {
        let w = &self.centre;
        let inbox: Inbox = Arc::default();
        {
            let c = &mut self.state.borrow_mut().centre;
            c.handle = Some((w.as_weak(), inbox.clone()));
            w.set_tiles(ModelRc::from(c.tiles.clone()));
            w.set_rows(ModelRc::from(c.open.clone()));
            w.set_journal(ModelRc::from(c.lines.clone()));
        }
        let state = self.state.clone();
        w.on_deliver(move || {
            for Looked { generation, look } in std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner())) {
                let c = &mut state.borrow_mut().centre;
                if generation == c.generation {
                    c.look = Some(look);
                }
            }
            App::show_centre_in(&state.borrow());
        });
        let open = || {
            let (weak, state) = (w.as_weak(), self.state.clone());
            move || {
                if let Some(w) = weak.upgrade() {
                    App::open_centre(&w, &state);
                }
            }
        };
        self.window.on_open_centre(open());
        self.finder.on_open_centre(open());
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_refresh(move || {
            // можно ли — решило окно (`can-refresh`): серой кнопке и F5 сюда не попасть
            if let Some(w) = weak.upgrade() {
                App::tick_in(&w, &state, &inbox);
            }
        });
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_push(move || {
            if let Some(w) = weak.upgrade() {
                App::start_push(&w, &state, &inbox);
            }
        });
        let app = self.downgrade();
        w.on_switched(move || {
            if let Some(app) = app.upgrade() {
                app.switched();
            }
        });
        let state = self.state.clone();
        w.on_open_folder(move || {
            // Проводник открывает Windows, и у неё может пойти свой цикл сообщений: состояние за это время свободно
            let (dir, writable) = {
                let st = state.borrow();
                (st.settings.knowledge_path(&st.data_dir), st.store.is_some())
            };
            let opened = finder::open_folder_of(&dir, writable);
            state.borrow_mut().centre.refused = opened.err().unwrap_or_default();
            App::show_centre_in(&state.borrow());
        });
        let weak = self.window.as_weak();
        w.on_open_search(move || weak.upgrade().into_iter().for_each(|w| w.invoke_open_search()));
        let weak = self.window.as_weak();
        w.on_open_settings(move || weak.upgrade().into_iter().for_each(|w| w.invoke_open_settings()));
        let app = self.downgrade();
        w.on_open_ticket(move |id| {
            let Some(app) = app.upgrade() else { return };
            let key = app.state.borrow().board.all().find(|t| t.intraservice_id == Some(id)).map(|t| t.id.to_string());
            if let Some(key) = key {
                show_board(&app.window, true);
                App::reveal(&app.window, &app.state, &app.inbox, &app.save_timer, &app.lookup_timer, &key);
            }
        });
        let weak = w.as_weak();
        w.on_cancel(move || weak.upgrade().into_iter().for_each(|w| drop(w.hide())));
    }
}
