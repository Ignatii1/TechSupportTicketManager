//! Что присылают доске потоки и кто это разбирает.

use super::*;

/// Ответы потоков окну.
pub(super) enum Message {
    Synced {
        key: String,
        n: i32,
        card: Result<Box<intraservice::Task>, String>,
        life: Option<Result<intraservice::LifetimePage, String>>,
        mark: Mark,
        /// Когда спросили: новее страница от «Обновить переписку» — эта её не затирает.
        asked: Instant,
        /// Выбор, когда чтение началось: сменился — ответ пробу размеров не начинает.
        generation: u64,
        client: Arc<intraservice::Client>,
        /// Чья учётная запись спрашивала (`account_key`): у другой под этим номером — другая заявка.
        account: String,
    },
    Title {
        generation: u64,
        result: Result<String, String>,
    },
    /// Заход автовыгрузки кончился.
    AutoExport(exports::Passed),
    /// Отправка по кнопке окна «База знаний» кончилась (`app/centre.rs`).
    Pushed {
        run: u64,
        outcome: crate::git::GitOutcome,
        started: ExportStart,
    },
    /// Заход или отправка упали.
    ExportFell(centre::Fell),
    /// Поток захода или отправки кончил (итог он уже прислал), и «занято» снято.
    ExportEnded,
    /// Итог «Спросить базу знаний» или «В базу знаний» (`app/ask.rs`).
    Base(ask::Done),
    /// Похожие решённые или комментарии раскрытой (`app/similar.rs`).
    Similar(similar::Answer),
    /// Форма «Ответить…»: прочитанное, сверка, исход (`app/reply.rs`).
    Reply(Box<reply::Answer>),
    /// Вышла ли новая версия (`app/update.rs`).
    Update(update::Answered),
    /// Ход обновления: скачано столько-то или кончилось.
    Install(update::Step),
    Imported {
        run: u64,
        mine: Box<intraservice::MyOpen>,
        client: Arc<intraservice::Client>,
    },
    Refreshed(Box<Refreshed>),
    /// Тихое чтение открытой карточки; `mark` — её отметка свежести (не прочиталась — прежняя обратно); `client` — кто
    /// читал: сменили сервер, пока шёл запрос, — ответ не про эту доску.
    QuietRead {
        run: u64,
        key: String,
        card: Option<Result<Box<intraservice::Task>, String>>,
        mark: Option<Mark>,
        /// Переписка — когда её не было в памяти (`LoadComments` после паузы).
        life: Option<Result<intraservice::LifetimePage, String>>,
        client: Arc<intraservice::Client>,
        /// Чтение начал человек (выбор, панель, щелчок по уведомлению) — тогда переписка «прочитана»; заход автообновления,
        /// перечитавший открытую карточку сам, — нет.
        by_person: bool,
        /// Когда спросили: переписка, что пришла в память позже (заход, ⟳, F5), новее этой.
        asked: Instant,
        /// Выбор, когда чтение началось: сменился — ответ пробу размеров не начинает.
        generation: u64,
    },
    /// Заход автообновления прочитан (`app/autosync.rs`): что прочитал и его память.
    AutoSynced(Box<(crate::autosync::Fetched, crate::autosync::Memory, autosync::Started)>),
    /// Размер вложения спрошен (`app/attachments.rs`); `generation` — чей выбор спрашивал: другой выбор ответ отбрасывает.
    Probed {
        row: attachments::RowKey,
        generation: u64,
        size: Result<Option<u64>, attachments::Failure>,
    },
    /// Ход скачивания вложения («скачиваю 40%», «повторяю: …»): пишется, только пока строка занята.
    AttachmentStatus {
        row: attachments::RowKey,
        text: String,
    },
    /// Скачивание или копия вложения кончились: байты скачанного (None — копия) или чем не вышло.
    Fetched {
        job: attachments::Job,
        result: Result<Option<u64>, attachments::Failure>,
    },
    /// Файлы заметки легли в базу или не легли (`app/attach_note.rs`).
    Stored(attach_note::Stored),
    /// Система маркировки ответила или нет (`app/marking.rs`).
    Marking(marking::Answered),
}

/// Как поток отвечает доске (`deliver`): общий конец всех потоков, что читают сеть.
pub(super) fn teller(inbox: &Arc<Mutex<Vec<Message>>>, w: &MainWindow) -> impl Fn(Message) + Clone + Send + Sync + use<> {
    work::teller(inbox, w, |w| w.invoke_deliver())
}

impl App {
    /// Ответ потока — в доску и в окно.
    pub(super) fn receive(
        w: &MainWindow,
        c: &CaptureWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        m: Message,
    ) {
        // ответ, что мог принести новые вложения открытой карточки: размеры — сразу, без паузы панели (карточку уже открыли);
        // только на ответ про выбранную карточку и только если выбор с начала чтения не менялся (`cts.IsCancellationRequested`)
        let probe = match &m {
            Message::Synced { key, generation, .. } | Message::QuietRead { key, generation, .. } => {
                w.get_selected_key() == key.as_str() && state.borrow().attachments.generation() == *generation
            }
            _ => false,
        };
        // любой ответ (F5, заход автообновления…), поменявший вложения открытой карточки, — размеры сразу (`OnTicketChanged`:
        // `Files` изменились → `LookupPanel` без паузы); иначе их спросит обычный путь выбора — после паузы панели
        let files_of = |st: &State| st.board.find(&w.get_selected_key()).and_then(|t| t.files.clone());
        let files_before = files_of(&state.borrow());
        match m {
            // на этот заход уже ответили: сбой после ответа ничего не меняет
            Message::Imported { run, .. } if !state.borrow_mut().going.import.end(run) => {}
            Message::Refreshed(r) if !state.borrow_mut().going.refresh.end(r.run) => {}
            Message::AutoSynced(r) if !state.borrow_mut().sync.runs.end(r.2.run) => {}
            Message::Synced { key, mark, .. } if !state.borrow_mut().end_reading(&key, mark) => {}
            Message::QuietRead { run, .. } if !state.borrow_mut().conversations.reads.end(run) => {}
            Message::Title { .. } if state.borrow().capture.preview != capture::LOOKING => {}
            // Интрасервис выключили, пока ответ был в пути (даже если уже включили снова): доску он не меняет и окон не открывает —
            // только «занято» снимается
            Message::Imported { client, .. } if client.is_closed() => w.set_importing(false),
            Message::Refreshed(r) if r.client.is_closed() => w.set_refreshing(false),
            Message::Synced { key, mark, client, .. } if client.is_closed() => {
                state.borrow_mut().unmark_read(&key, mark); // не прочлась: включат — прочтётся
                App::show_panel_in(w, &state.borrow(), false);
            }
            Message::Title { generation, result } => {
                state.borrow_mut().capture.answer(generation, result);
                App::show_capture_in_window(c, &state.borrow());
            }
            Message::AutoExport(passed) => App::export_passed(state, passed),
            Message::Pushed { run, outcome, started } => App::push_done(state, run, &outcome, &started),
            Message::ExportFell(fell) => App::export_fell(state, &fell),
            Message::Reply(answer) => App::reply_answered(w, state, inbox, timer, *answer),
            Message::Similar(answer) => App::similar_answered(w, state, inbox, answer),
            Message::Update(answered) => App::update_answered(w, state, answered),
            Message::Install(step) => App::install_stepped(w, state, step),
            Message::ExportEnded => App::show_centre_in(&state.borrow()),
            Message::Imported { mine, .. } => App::imported(w, state, timer, &mine),
            Message::Base(done) => App::base_done(w, state, done),
            Message::Refreshed(r) => App::refreshed(w, state, timer, *r),
            Message::QuietRead { key, card, mark, life, client, by_person, asked, .. } => {
                App::quiet_read_answered(w, state, timer, key, card, mark, life, client, by_person, asked)
            }
            Message::AutoSynced(r) => App::auto_synced(w, state, inbox, timer, *r),
            Message::Synced { key, n, card, life, mark, asked, account, .. } => {
                App::synced(w, state, timer, key, n, card, life, mark, asked, &account)
            }
            Message::Probed { row, generation, size } => App::probed(w, state, inbox, row, generation, size),
            Message::AttachmentStatus { row, text } => App::attachment_status(w, state, row, text),
            Message::Fetched { job, result } => App::fetched(w, state, job, result),
            Message::Stored(done) => App::stored(w, state, inbox, timer, done),
            Message::Marking(done) => App::marking_answered(w, state, inbox, timer, done),
        }
        if probe || files_before != files_of(&state.borrow()) {
            App::probe_next(w, state, inbox);
        }
    }
}
