//! Выгрузка в базу знаний сама: когда идёт заход, чем кончился, кому сказать. Сам заход — `autoexport.rs`, окно о нём — `app/centre.rs`.

use super::*;

/// Автовыгрузка в состоянии приложения.
pub(super) struct Exports {
    /// Автовыгрузка закрытых (`autoexport.rs`): пока идёт заход, состояние держит его поток.
    pub state: Arc<Mutex<AutoExport>>,
    /// Выход: заход бросает работу и итога не пишет.
    pub stop: Arc<AtomicBool>,
    /// Заход автовыгрузки идёт: заходы не накладываются и когда состояние выгрузки пересобрали (`_autoExporting`).
    pub busy: Arc<AtomicBool>,
    /// Заход после правки заметок: каждая правка начинает паузу заново.
    pub after_notes: Timer,
    /// Настройки выгрузки окна и автовыгрузки: по умолчанию — боевые; проверки подменяют (`use_export_options`).
    pub options: crate::export::run::Options,
    /// Итог последнего захода — вторая строка подсказки трея.
    pub line: String,
}

impl Exports {
    pub fn new(state: Arc<Mutex<AutoExport>>) -> Exports {
        Exports {
            state,
            stop: Arc::default(),
            busy: Arc::default(),
            after_notes: Timer::default(),
            options: crate::export::run::Options::default(),
            line: String::new(),
        }
    }
}

/// Итог захода автовыгрузки: строка в подсказку трея и отметка, что заход поставил, — её в `settings.json` пишет окно.
pub(super) struct Passed {
    pub(super) run: u64,
    pub(super) line: Option<String>,
    pub(super) mark: Option<autoexport::SavedMark>,
    /// Флаг остановки захода: подняли (выгрузку выключили) — итог не пишется (`!stop.IsCancellationRequested`).
    pub(super) stop: Arc<AtomicBool>,
    /// Под чем заход начат: итог другой учётной записи или папки уже ни к чему (`StillExporting`).
    pub(super) started: ExportStart,
    /// Состояние, на котором заход шёл: после сохранения настроек оно уже не `st.export` — отметку надо отдать новому.
    pub(super) ran: Arc<Mutex<AutoExport>>,
    /// Что заход сделал — окну «База знаний».
    pub(super) report: Box<autoexport::Report>,
}

/// Под чем начат заход автовыгрузки: учётная запись и папка из настроек (`StillExporting`).
#[derive(Clone)]
pub(super) struct ExportStart {
    pub(super) account: String,
    pub(super) folder: String,
    /// Что о молчащих с тех пор забыли, этот заход уже не вернёт (`Silence::learn`).
    pub(super) silence: u64,
}

impl ExportStart {
    pub(super) fn of(st: &State) -> ExportStart {
        ExportStart {
            account: account_key(&st.settings),
            folder: st.settings.knowledge_dir.trim().to_string(),
            silence: st.silence.generation(),
        }
    }

    /// Учётная запись и папка — те же.
    pub(super) fn still(&self, st: &State) -> bool {
        account_key(&st.settings) == self.account && autoexport::same_folder(st.settings.knowledge_dir.trim(), &self.folder, &st.data_dir)
    }
}

/// Снимает «заход идёт», как бы поток ни кончил, и говорит об этом окну. Держат его и заход, и ответ о его сбое: «занято» стоит, пока не сказано,
/// чем кончилось, — иначе второй заход обогнал бы отметку первого.
pub(super) struct ExportEnd {
    pub(super) busy: Arc<AtomicBool>,
    pub(super) tell: Box<dyn Fn(Message) + Send + Sync>,
}

impl ExportEnd {
    pub(super) fn begin(busy: Arc<AtomicBool>, inbox: &Arc<Mutex<Vec<Message>>>, w: &MainWindow) -> Arc<ExportEnd> {
        busy.store(true, Ordering::SeqCst);
        Arc::new(ExportEnd { busy, tell: Box::new(teller(inbox, w)) })
    }
}

impl Drop for ExportEnd {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::SeqCst);
        (self.tell)(Message::ExportEnded);
    }
}

/// Автовыгрузка может идти (`ExportCanRun`): включена (закрытые, открытые или отправка в GitHub), автообновление не на нуле, клиент есть, доска пишется.
pub(super) fn export_can_run(st: &State) -> bool {
    (st.settings.auto_export_closed || st.settings.knowledge_open_tickets || st.settings.knowledge_git_push)
        && st.settings.auto_sync_minutes > 0
        && st.client.is_ok()
        && st.journal.is_some()
}

/// Заходы читают файлы открытых заявок: только по ним и видно, кто молчит.
pub(super) fn open_can_run(st: &State) -> bool {
    st.settings.knowledge_open_tickets && export_can_run(st)
}

impl App {
    /// Период заходов одной автовыгрузки; None — она не идёт (выключена, нет сервера, доска только для чтения). Боевой таймер
    /// у main.rs — `auto_every`/`auto_tick`; этот шов — для проверок.
    pub fn auto_export_every(&self) -> Option<Duration> {
        let st = self.state.borrow();
        let can = st.exports.state.lock().unwrap_or_else(|e| e.into_inner()).any_can_run(st.client.is_ok());
        can.then(|| autoexport::next_pass_in(st.settings.auto_sync_minutes))
    }

    /// Заход автовыгрузки сейчас — шов проверок (по таймеру main.rs идёт `auto_tick`). Идёт в потоке: окно не ждёт ни сервер, ни диск; тик,
    /// пока заход идёт, ничего не делает (замок занят — `MainViewModel._autoExporting`).
    /// Возвращает, начался ли заход (false — клиента нет, автовыгрузка не идёт или предыдущий заход ещё идёт).
    pub fn auto_export_now(&self) -> bool {
        App::start_auto_export(&self.window, &self.state, &self.inbox)
    }

    /// Начать заход автовыгрузки (`auto_export_now`, `auto_tick` после захода автообновления).
    pub(super) fn start_auto_export(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) -> bool {
        let began = App::begin_export(w, state, inbox);
        App::show_centre_in(&state.borrow());
        began
    }

    pub(super) fn begin_export(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) -> bool {
        let (client, export, stop, options, busy, work) = {
            let st = state.borrow();
            let Ok(client) = st.client.clone() else { return false };
            if st.exports.busy.load(Ordering::SeqCst) {
                return false;
            }
            let cards = crate::knowledge::open_cards(&st.board);
            let rows = cards.iter().filter_map(|c| st.known_rows.get(&c.id).cloned()).collect();
            (
                client,
                st.exports.state.clone(),
                st.exports.stop.clone(),
                st.exports.options.clone(),
                st.exports.busy.clone(),
                OpenWork { cards, rows, notes: crate::export::notes::of_board(&st.board) },
            )
        };
        let began = ExportStart::of(&state.borrow());
        // начало «неделя назад» — в settings.json до захода: пишет окно, заход ничего не пишет. Замок занят — заход идёт, а
        // значит, отметка у него уже есть
        let start = match export.try_lock() {
            Ok(mut guard) => guard.start_mark(now()),
            Err(TryLockError::Poisoned(e)) => e.into_inner().start_mark(now()),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(mark) = start {
            let mut st = state.borrow_mut();
            mark.put_into(&mut st.settings);
            autosync::save_settings(&mut st);
        }
        // замок берёт поток (его хранитель не переходит между потоками), а окну он сообщает, взял ли: ответ — не от времени
        let (started, answer) = std::sync::mpsc::channel();
        let (run, ran) = (state.borrow_mut().centre.runs.start(), export.clone());
        let ended = ExportEnd::begin(busy, inbox, w);
        let (fell, start) = (ended.clone(), began.clone());
        let pass = move || {
            let mut export = match export.try_lock() {
                Ok(guard) => guard,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    let _ = started.send(false); // вызвавший уже не ждёт — и говорить некому
                    return Ok(());
                }
            };
            let _ = started.send(export.any_can_run(true)); // то же
            let closed = export.pass(&client, now(), &stop, &options);
            let open = export.open_pass(&client, &work, now(), &stop, &options);
            let line = autoexport::pass_line(closed, open, now());
            let (mark, report) = (export.take_unsent(), export.take_report());
            drop(export);
            // и когда сказать нечего: что знает автообновление, могло измениться — свежи ли файлы, окно смотрит заново
            (ended.tell)(Message::AutoExport(Passed { run, line, mark, started: began, ran, stop, report: Box::new(report) }));
            Ok(()) // чем кончилась каждая часть захода, она сказала сама (`autoexport::part_done`)
        };
        let job = Job::AutoExport;
        work::work(job, pass, move |why| (fell.tell)(Message::ExportFell(centre::Fell { run, job, why, started: start })));
        answer.recv().unwrap_or(false)
    }

    pub(super) fn export_passed(state: &Rc<RefCell<State>>, passed: Passed) {
        let Passed { run, line, mark, started, ran, stop, mut report } = passed;
        {
            let mut st = state.borrow_mut();
            st.centre.runs.end(run);
            // учётная запись или папка другие — итог захода уже ни к чему (`StillExporting`)
            if !started.still(&st) {
                return;
            }
            // что записано и отправлено — то сделано, даже если заход остановили (переключили галочку посреди него)
            report.cut = stop.load(Ordering::SeqCst);
            let known = std::mem::take(&mut report.known);
            let me = report.me.take();
            App::change_silence(&mut st, |silence| silence.learn(known, me, started.silence));
            st.centre.passed(*report);
            if stop.load(Ordering::SeqCst) || !export_can_run(&st) {
                drop(st);
                return App::base_changed(state);
            }
            // `settings.json` пишет одно окно: заход отдал отметку сюда (`KeepMark`)
            // выгрузку закрытых выключили — отметка прежнего захода в настройки не возвращается
            if let Some(mark) = mark.filter(|_| st.settings.auto_export_closed) {
                mark.put_into(&mut st.settings);
                autosync::save_settings(&mut st);
                // сохранение настроек за время захода пересоздало состояние — читает отметку из настроек уже оно
                if !Arc::ptr_eq(&ran, &st.exports.state) {
                    let journal = if st.header.settings_problem.is_empty() { st.journal.clone() } else { None };
                    st.exports.state = Arc::new(Mutex::new(AutoExport::new(&st.settings, &st.data_dir, journal)));
                }
            }
            if let Some(line) = line {
                st.exports.line = line;
            }
            st.feed_tray();
        }
        App::base_changed(state);
    }

    /// Выход: идущий заход автовыгрузки бросает работу.
    pub fn stop_auto_export(&self) {
        self.state.borrow().exports.stop.store(true, Ordering::SeqCst);
    }

    /// Заход — через `NOTES_PAUSE` после последней правки; не начался, потому что идёт другой, — пробуем снова, пока не начнётся.
    pub(super) fn pass_after_notes(st: &State, state: Weak<RefCell<State>>, inbox: Arc<Mutex<Vec<Message>>>) {
        let weak = st.main.clone();
        st.exports.after_notes.start(TimerMode::Repeated, NOTES_PAUSE, move || {
            let (Some(w), Some(state)) = (weak.upgrade(), state.upgrade()) else { return };
            // за автообновлением идёт свой заход, со свежими строками: этот занял бы его место
            let (can, syncing) = (open_can_run(&state.borrow()), state.borrow().sync.memory.is_none());
            // не может — выключили, пока ждали
            if !can || (!syncing && App::start_auto_export(&w, &state, &inbox)) {
                state.borrow().exports.after_notes.stop();
            }
        });
    }
}
