//! Окно и данные: доска (`board::Board`) → модели Slint; выбор, перенос, правки, панель, быстрое добавление, ⟳ из
//! Интрасервиса, «Проверить подключение», цифры. `tickets.json` пишется, только когда доска своя (`single`): правки
//! собираются 600 мс и пишутся разом, как `_saveTimer`. Сеть — в потоках; их ответы идут в очередь (`Message`), окно
//! забирает их в своём потоке (`deliver`) — состояние доски живёт только там.

use crate::autoexport::{self, AutoExport, OpenWork};
use crate::board::{
    AgeState, Board, Columns, Date, Filter, Priority, Status, Step, Ticket, age_label, delete_question, neighbour_in, now, one_line, plural,
};
use crate::capture::{self, Capture};
use crate::keys;
use crate::knowledge::Mark as Turn;
use crate::link::LinkParser;
use crate::refresh::{IMPORT_TITLE, NOTHING_TO_REFRESH, READ_ONLY, REFRESH_TITLE};
use crate::settings::{Settings, account_key, load_settings, read_settings};
use crate::store::Store;
use crate::{
    AttachmentData, CaptureWindow, CardData, CardTurn, CentreWindow, ColumnData, CommentData, MainWindow, Mode, NoteData, PanelData,
    SearchWindow, SettingsWindow, clipboard, dpapi, intraservice, journal, metrics, sync,
};

mod apply;
mod ask;
pub mod attach_note;
mod attachments;
mod autosync;
mod centre;
mod conversations;
mod dialog;
mod finder;
pub mod marking;
mod pages;
mod palette;
mod panel;
mod refresh;
pub mod repaint;
mod reply;
mod settings;
mod silence;
mod similar;
mod turns;
mod update;
pub mod work;
use chrono::Local;
use dialog::{Ask, Dialog};
use panel::open_url;
use refresh::Refreshed;
use repaint::Epoch;
use slint::{
    ComponentHandle, DataTransfer, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};
use turns::{Hand, Naming};
use work::{Job, Runs, next, taken, work};

/// Сколько ждать ответа Интрасервиса — как обычный запрос C#-клиента.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Правки собираются столько и пишутся разом (`_saveTimer`).
pub const SAVE_DELAY: Duration = Duration::from_millis(600);
/// Пауза после выбора карточки перед тихим чтением: стрелками пролистывают — читать каждую незачем (`LookupPanel`).
pub const PANEL_PAUSE: Duration = Duration::from_millis(400);
/// Через столько после последней правки, что меняет базу (заметка, названный ход), начинается её заход; занят — ещё через столько же.
const NOTES_PAUSE: Duration = Duration::from_secs(5);
/// Сколько карточка считается свежей после чтения (⟳, F5, тихое чтение) — `CardFresh`.
pub const CARD_FRESH: Duration = Duration::from_secs(120);

/// Ответы потоков окну.
enum Message {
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
    /// Итог захода автовыгрузки: строка в подсказку трея и отметка, что заход поставил, — её в `settings.json` пишет окно.
    AutoExport {
        run: u64,
        line: Option<String>,
        mark: Option<autoexport::SavedMark>,
        /// Флаг остановки захода: подняли (выгрузку выключили) — итог не пишется (`!stop.IsCancellationRequested`).
        stop: Arc<AtomicBool>,
        /// Под чем заход начат: итог другой учётной записи или папки уже ни к чему (`StillExporting`).
        started: ExportStart,
        /// Состояние, на котором заход шёл: после сохранения настроек оно уже не `st.export` — отметку надо отдать новому.
        ran: Arc<Mutex<AutoExport>>,
        /// Что заход сделал — окну «База знаний».
        report: Box<autoexport::Report>,
    },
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

/// Под чем начат заход автовыгрузки: учётная запись и папка из настроек (`StillExporting`).
#[derive(Clone)]
struct ExportStart {
    account: String,
    folder: String,
    /// Что о молчащих с тех пор забыли, этот заход уже не вернёт (`Silence::learn`).
    silence: u64,
}

impl ExportStart {
    fn of(st: &State) -> ExportStart {
        ExportStart {
            account: account_key(&st.settings),
            folder: st.settings.knowledge_dir.trim().to_string(),
            silence: st.silence.generation(),
        }
    }

    /// Учётная запись и папка — те же.
    fn still(&self, st: &State) -> bool {
        account_key(&st.settings) == self.account && autoexport::same_folder(st.settings.knowledge_dir.trim(), &self.folder, &st.data_dir)
    }
}

/// Снимает «заход идёт», как бы поток ни кончил, и говорит об этом окну. Держат его и заход, и ответ о его сбое: «занято» стоит, пока не сказано,
/// чем кончилось, — иначе второй заход обогнал бы отметку первого.
struct ExportEnd {
    busy: Arc<AtomicBool>,
    tell: Box<dyn Fn(Message) + Send + Sync>,
}

impl ExportEnd {
    fn begin(busy: Arc<AtomicBool>, inbox: &Arc<Mutex<Vec<Message>>>, w: &MainWindow) -> Arc<ExportEnd> {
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

/// Что перерисовать после правки: ничего (ссылка, описание — на карточке их нет), одну карточку, всю доску (перенос,
/// удаление, новая).
#[derive(Clone, Copy)]
enum Scope {
    Nothing,
    Card,
    Board,
}

/// Модель — по новым строкам, на месте: неизменившаяся строка остаётся своим элементом, даже когда над ней появились или ушли другие.
/// Заменить все разом (`set_vec`) — создать заново и то, что не менялось: на каждом обновлении терялись бы кнопка под мышью, выделенный
/// текст и фокус (а без него окно не слышит клавиш). Заменять по порядку — выделение перешло бы на слова соседней строки.
fn put<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    for (i, row) in new.iter().enumerate() {
        let Some(old) = model.row_data(i) else {
            model.push(row.clone());
            continue;
        };
        if old == *row {
            continue;
        }
        if new[i..].contains(&old) {
            model.insert(i, row.clone());
        } else if let Some(n) = (i..model.row_count()).find(|&n| model.row_data(n).as_ref() == Some(row)) {
            (i..n).for_each(|_| drop(model.remove(i)));
        } else {
            model.set_row_data(i, row.clone());
        }
    }
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
}

/// Как поток отвечает доске (`deliver`): общий конец всех потоков, что читают сеть.
fn teller(inbox: &Arc<Mutex<Vec<Message>>>, w: &MainWindow) -> impl Fn(Message) + Clone + Send + Sync + use<> {
    work::teller(inbox, w, |w| w.invoke_deliver())
}

/// Как зашифровать пароль для `settings.json`.
type Protector = Rc<dyn Fn(&str) -> Result<String, String>>;

/// Как собрать клиента из настроек.
type ClientMaker = Rc<dyn Fn(&Settings) -> Option<intraservice::Client>>;

/// Кому сказать, что настройки применены.
type AppliedSink = Rc<dyn Fn(&Settings)>;

/// Показать подсказку трея.
type TraySink = Rc<dyn Fn(&str)>;

/// Нарисовать значок трея.
type BadgeSink = Rc<dyn Fn(crate::tray::Badge)>;

/// Выбор папки: с какой начать → выбранная; None — отмена.
type FolderPicker = Rc<dyn Fn(&str) -> Option<String>>;

struct State {
    /// Папка `errors.log` — только когда доска своя: в режиме чтения программа ничего не пишет.
    journal: Option<PathBuf>,
    /// Папка данных (рядом с exe): от неё — «knowledge» по умолчанию (`KnowledgePath`).
    data_dir: PathBuf,
    board: Board,
    settings: Settings,
    parser: LinkParser,
    /// None — доска только для чтения: её держит TicketBoard.exe или файл не прочитался.
    store: Option<Store>,
    /// Клиент Интрасервиса или почему его нет.
    client: Result<Arc<intraservice::Client>, String>,
    /// «42 карточки за 3 мс» или почему доски нет.
    loaded: String,
    /// Окно на экране через столько после создания процесса (ставит `mark_shown`).
    shown_after: Option<Duration>,
    /// Этапы запуска — отметки от создания процесса (main.rs): где ушло время до окна.
    stages: Vec<(&'static str, Duration)>,
    /// Отбор доски: поле поиска, приоритет, старые «Готово».
    filter: Filter,
    /// Размер exe — один раз: пока процесс жив, он не меняется.
    exe_bytes: Option<u64>,
    /// День, на который посчитан возраст карточек: сменился — пересчитать (`tick_at`).
    refreshed_on: chrono::NaiveDate,
    cards: [Rc<VecModel<CardData>>; 4],
    columns: Rc<VecModel<ColumnData>>,
    notes: Rc<VecModel<NoteData>>,
    /// Строки переписки панели и глаз: записи без комментария видны, пока он открыт; живёт запуск (`ShowAllEvents`).
    comments: Rc<VecModel<CommentData>>,
    show_all_events: bool,
    /// «Похожие решённые» в панели; панель рисуется по неизменяемому состоянию, а вопрос к базе ставится там же.
    similar: RefCell<similar::Similar>,
    /// Уведомление о новой версии (`app/update.rs`).
    updates: update::Updates,
    /// Вложения панели: строки за запуск, пробы размеров, оболочка Windows (`app/attachments.rs`).
    attachments: attachments::Attachments,
    capture: Capture,
    /// Окно поиска: условия до быстрого поиска, найденное, просмотр.
    finder: finder::Finder,
    /// Быстрый поиск поверх доски (Ctrl+K).
    palette: palette::Palette,
    /// Окно «База знаний»: журнал заходов и прочитанное о папке.
    centre: centre::Centre,
    /// Запись в буфер обмена («Копировать»): `clipboard::set_text`; проверки окна подменяют её (`use_clipboard`).
    clipboard: Rc<dyn Fn(&str) -> bool>,
    /// Счётчик буфера обмена: `clipboard::sequence`; проверки окна подменяют (`use_clipboard_sequence`).
    clipboard_sequence: Rc<dyn Fn() -> u32>,
    /// Что в буфере, когда нажали Ctrl+V: `clipboard::pasted`; проверки окна подменяют (`use_pasted`).
    pasted: Rc<dyn Fn() -> clipboard::Pasted>,
    /// «Спросить базу знаний» и «В базу знаний» (`app/ask.rs`).
    asks: ask::Asks,
    /// Выбор папки выгрузки («Выбрать…»): начало — папка из поля; `finder::pick_folder`, проверки окна подменяют (`use_folder_picker`).
    folder_picker: FolderPicker,
    /// Правки ещё не записаны.
    dirty: bool,
    /// Карточки, которые сейчас читаются из Интрасервиса, и когда начато (`start_reading`).
    syncing: HashMap<String, Instant>,
    /// Сообщение ⟳ у карточки (`SyncMessage`): видно, пока она выбрана.
    sync_message: (String, String),
    /// Пауза перед тихим чтением открытой карточки; None — `PANEL_PAUSE`.
    panel_pause: Option<Duration>,
    /// Как часто смотреть, не приехал ли разбор открытой карточки; None — `ANSWER_WATCH`.
    answer_watch: Option<Duration>,
    /// Файлы, что кладутся заметкой (`app/attach_note.rs`).
    pastes: attach_note::Pastes,
    /// Чьи заметки и переписка сейчас в панели: у другой карточки строки — новые элементы, без чужого выделения.
    panel_of: RefCell<String>,
    /// Что спрошено в окне поверх доски.
    asking: Ask,
    /// Окна, пришедшие, пока открыто другое (итог импорта при вопросе об удалении): по одному, по порядку — ни вопрос, ни
    /// итог не теряются.
    waiting: VecDeque<Dialog>,
    /// Идут импорт и F5: второй раз не запускаются.
    importing: Runs,
    refreshing: Runs,
    /// Когда карточку читали (⟳, F5, тихое чтение): свежая — тихое чтение её не спрашивает (`CardReadAt`).
    card_read: HashMap<String, Instant>,
    /// Шапка: откуда доска и что с ней; не записалось — почему, впереди.
    notice: String,
    save_problem: String,
    /// Что сказала загрузка настроек (пусто — всё прочитано): main.rs показывает это уведомлением у значка.
    settings_problem: String,
    /// Автовыгрузка закрытых (`autoexport.rs`): пока идёт заход, состояние держит его поток.
    export: Arc<Mutex<AutoExport>>,
    /// Выход: заход бросает работу и итога не пишет.
    export_stop: Arc<AtomicBool>,
    /// Заход автовыгрузки идёт: заходы не накладываются и когда состояние выгрузки пересобрали (`_autoExporting`).
    export_busy: Arc<AtomicBool>,
    /// Заход после правки заметок: каждая правка начинает паузу заново.
    notes_timer: Timer,
    /// Настройки выгрузки окна и автовыгрузки: по умолчанию — боевые; проверки подменяют (`use_export_options`).
    export_options: crate::export::run::Options,
    /// Итог последнего захода — вторая строка подсказки трея.
    export_line: String,
    /// Что автообновление знает про заявки (список «моих открытых» и перечитанные): по ним открытая часть захода не читает карточки.
    known_rows: HashMap<i32, intraservice::Found>,
    /// Куда отдать новую подсказку трея: трей создаёт main.rs.
    tray_sink: Option<TraySink>,
    /// Куда отдать новый значок трея (число во «Входящих», перегруз).
    badge_sink: Option<BadgeSink>,
    /// Автообновление (`app/autosync.rs`).
    sync: autosync::AutoSync,
    /// Переписка: в памяти (`_commentCache`) и в панели (`_commentsShownFor`).
    conversations: conversations::Conversations,
    /// Чей ход: отметки карточек (`app/silence.rs`).
    silence: silence::Silence,
    /// О каком дне возврата карточки уже сказали уведомлением (`App::remind`): живёт запуск.
    reminded: HashMap<String, chrono::NaiveDate>,
    /// Ответы в заявки: форма на экране, те, что ещё в пути, и черновики (`app/reply.rs`).
    replies: reply::Replies,
    /// «Маркировка»: вопрос в пути и ответы (`app/marking.rs`).
    marking: marking::Marking,
    /// Чем открывать ссылку: оболочка Windows (`open_url`); проверки подменяют.
    opener: Rc<dyn Fn(&str)>,
    /// Окно доски: `refresh_in` говорит ему, пуста ли доска.
    main: slint::Weak<MainWindow>,
    /// Как собрать клиента из настроек: по умолчанию — `client_for`; проверки подменяют (пароль DPAPI на Linux не расшифровать).
    client_maker: Option<ClientMaker>,
    /// Кому сказать, что настройки применены (main.rs: таймер, клавиша, предупреждение об http).
    applied: Option<AppliedSink>,
    /// Чем шифровать набранный в «Настройках» пароль: DPAPI; проверки подменяют (`use_protector`).
    protector: Protector,
    /// Какое «открытие» окна «Настройки» и какая проверка в нём идёт: ответ потока чужого поколения не показывается.
    settings_gen: u64,
    /// Какое «открытие» окна «Настройки» — для «Проверить» раздела «Маркировка».
    marking_gen: u64,
}

/// Карточку начали читать (⟳, тихое чтение): когда и какая отметка была до того — не прочиталась, вернётся прежняя.
#[derive(Clone, Copy)]
struct Mark {
    at: Instant,
    was: Option<Instant>,
}

impl State {
    /// Свой режим: Интрасервис выключен в «Настройках».
    fn alone(&self) -> bool {
        !self.settings.use_intraservice
    }

    /// Значок трея по всем карточкам: поиск и отборы его не трогают (`ColumnViewModel.IsOverloadedTotal`).
    fn tray_badge(&self) -> crate::tray::Badge {
        let count = |status: Status| self.board.all().filter(|t| t.status == status).count();
        crate::tray::Badge { inbox: count(Status::Inbox), overloaded: count(Status::InProgress) as i64 > self.settings.rules().wip_limit }
    }

    /// Подсказка трея: значок и итог автовыгрузки.
    fn tray_tip(&self) -> String {
        crate::tray::tip(self.tray_badge(), &self.export_line, &self.settings.columns())
    }

    /// Отдать трею значок и подсказку — после каждой смены доски и настроек (трей сам рисует, только если что-то изменилось).
    fn feed_tray(&self) {
        if let Some(show) = &self.badge_sink {
            show(self.tray_badge());
        }
        if let Some(show) = &self.tray_sink {
            show(&self.tray_tip());
        }
    }

    /// Карточку читали меньше `CARD_FRESH` назад (или читают сейчас): тихое чтение её не спросит.
    fn fresh(&self, key: &str) -> bool {
        self.card_read.get(key).is_some_and(|read| read.elapsed() < CARD_FRESH)
    }

    /// Начали читать карточку — свежая уже сейчас: панель, открывшая её, второй раз не читает (`CardReadAt = now`).
    fn mark_read(&mut self, key: &str) -> Mark {
        let at = crate::clock::instant();
        Mark { at, was: self.card_read.insert(key.to_string(), at) }
    }

    /// Не прочиталась — свежей не стала: прежняя отметка обратно, если за это время карточку не прочёл кто-то другой.
    fn unmark_read(&mut self, key: &str, mark: Mark) {
        if self.card_read.get(key) == Some(&mark.at) {
            match mark.was {
                Some(was) => self.card_read.insert(key.to_string(), was),
                None => self.card_read.remove(key),
            };
        }
    }
}

/// Показать окно доски (трей, щелчок по уведомлению) или переключить: видно — спрятать, нет — показать (глобальная
/// клавиша).
pub fn show_board(w: &MainWindow, show_only: bool) {
    let window = w.window();
    if !show_only && window.is_visible() && !window.is_minimized() {
        let _ = window.hide();
    } else {
        repaint::come_forward(w);
    }
}

/// Хоткей над окнами: добавление видно — спрятать, нет — показать, как «N» (поле пустое). Отдельно от `App` — обработчик
/// хоткея держит только слабые ссылки на окна.
pub fn toggle_capture_of(main: &MainWindow, capture: &CaptureWindow) {
    if capture.window().is_visible() {
        let _ = capture.hide();
    } else {
        main.invoke_new_ticket();
    }
}

pub struct App {
    pub window: MainWindow,
    pub capture: CaptureWindow,
    /// Окно «Поиск в Интрасервисе» (`app/finder.rs`).
    pub finder: SearchWindow,
    /// Окно «Настройки» (`app/settings.rs`): одно на программу, создано сразу, как поиск.
    pub settings: SettingsWindow,
    /// Окно «База знаний» (`app/centre.rs`).
    pub centre: CentreWindow,
    /// Ответы потоков окна поиска — забирает его `deliver`.
    finder_inbox: Arc<Mutex<Vec<finder::Found>>>,
    state: Rc<RefCell<State>>,
    inbox: Arc<Mutex<Vec<Message>>>,
    save_timer: Rc<Timer>,
    /// Пауза тихого чтения: один таймер — каждый выбор начинает её заново.
    lookup_timer: Rc<Timer>,
    /// Быстрый поиск: ответы его потоков и его паузы.
    palette_tools: Rc<palette::Tools>,
}

/// Номер на виду: у карточки без номера — «без номера», а Интрасервис выключен — ничего: своей задаче номер ни к чему.
fn number_shown(t: &Ticket, settings: &Settings) -> SharedString {
    if t.intraservice_id.is_none() && !settings.use_intraservice { SharedString::new() } else { t.number().into() }
}

/// `by_turn` — доска стоит по ходу: дни в углу тогда о ходе, а не о колонке, где карточка могла простоять и месяц.
fn card_data(t: &Ticket, today: chrono::NaiveDate, settings: &Settings, silence: &silence::Silence, by_turn: bool) -> CardData {
    let place = silence.place(t, today, settings);
    let (age, age_state) = match place.age(today, settings.rules()) {
        Some((days, state)) if by_turn => (age_label(days), state),
        None if by_turn && t.status != Status::Done => (String::new(), AgeState::Neutral),
        _ => (t.age_label(today), t.age_state(today, settings.rules())),
    };
    let mark = place.mark;
    // имя — отдельно от слов перед ним: на карточке обрезается только оно
    let (head, who) = match &mark {
        Some(Turn::Waits { who, .. } | Turn::Wrote { who }) => {
            let text = mark.as_ref().map_or_else(String::new, Turn::text);
            (text.strip_suffix(who.as_str()).unwrap_or_default().trim_end().to_string(), who.clone())
        }
        _ => Default::default(),
    };
    CardData {
        key: t.id.as_str().into(),
        number: number_shown(t, settings),
        has_number: t.intraservice_id.is_some(),
        title: (if t.title.trim().is_empty() { "без названия" } else { t.title.as_str() }).into(),
        context: t.context().into(),
        priority: t.priority.title().into(),
        priority_level: t.priority as i32,
        age: age.into(),
        age_state: match age_state {
            AgeState::Neutral => 0,
            AgeState::Warn => 1,
            AgeState::Overdue => 2,
        },
        // переписки без Интрасервиса не видно — и звать к ней незачем; включат — число на месте
        unread: if settings.use_intraservice { t.unread_comments } else { 0 },
        files: t.files.as_ref().map_or(0, Vec::len) as i32,
        notes: t.notes.len() as i32,
        has_link: !t.url.trim().is_empty(),
        mark: mark.as_ref().map_or_else(String::new, Turn::text).into(),
        mark_short: mark.as_ref().map_or_else(String::new, Turn::short).into(),
        mark_kind: match &mark {
            None => 0,
            Some(Turn::Ours | Turn::Due) => 1,
            Some(Turn::Wrote { .. }) => 4,
            Some(m) if m.silent() => 3,
            Some(_) => 2,
        },
        mark_head: head.into(),
        mark_who: who.into(),
    }
}

/// Доска своя, всё прочиталось: сказать, кроме этого, нечего — и строки внизу нет.
fn usual_notice(dir: &Path) -> String {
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

/// Полупрозрачная «карточка» под курсором, пока карточку тащат, — цветом акцента темы.
fn drag_image((cr, cg, cb): (u8, u8, u8)) -> Image {
    let (w, h, r) = (200u32, 56u32, 8i64);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as i64, (i as u32 / w) as i64);
        // скруглённые углы: точка вне круга угла — прозрачная
        let cx = if x < r {
            r
        } else if x >= w as i64 - r {
            w as i64 - r - 1
        } else {
            x
        };
        let cy = if y < r {
            r
        } else if y >= h as i64 - r {
            h as i64 - r - 1
        } else {
            y
        };
        let inside = (x - cx).pow(2) + (y - cy).pow(2) <= r * r;
        let border =
            inside && (x < 2 || y < 2 || x >= w as i64 - 2 || y >= h as i64 - 2 || (x - cx).pow(2) + (y - cy).pow(2) > (r - 2).pow(2));
        *px = match (inside, border) {
            (false, _) => Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 },
            (true, true) => Rgba8Pixel { r: cr, g: cg, b: cb, a: 0xff },
            (true, false) => Rgba8Pixel { r: cr, g: cg, b: cb, a: 0x40 },
        };
    }
    Image::from_rgba8(buf)
}

impl App {
    /// Доска из `tickets.json` и `settings.json` этой папки (TicketBoard.exe держит их рядом с собой). `owner` — доска
    /// своя (`single::take`): правки пишутся; иначе только чтение. С 0.9.1 `main.rs` при занятой доске не запускается и
    /// всегда передаёт true — false дают только проверки режима «только чтение» (тот же, что при непрочитанном файле).
    pub fn open(dir: &Path, owner: bool) -> Result<App, slint::PlatformError> {
        let store = Store::new(dir);
        // доска «только чтение» битый файл не откладывает: переносит его хозяин с мьютексом
        App::open_loaded(dir, owner, if owner { store.load() } else { store.load_readonly() })
    }

    /// `open` с карточками, что уже прочитал `startup::prepare`: `tickets.json` при запуске читается один раз.
    pub fn open_with(dir: &Path, owner: bool, tickets: Vec<Ticket>) -> Result<App, slint::PlatformError> {
        App::open_loaded(dir, owner, Ok(tickets))
    }

    fn open_loaded(dir: &Path, owner: bool, loaded: Result<Vec<Ticket>, String>) -> Result<App, slint::PlatformError> {
        let window = MainWindow::new()?;
        let capture = CaptureWindow::new()?;
        let finder = SearchWindow::new()?;
        let settings_window = SettingsWindow::new()?;
        let centre = CentreWindow::new()?;
        repaint::redraw_after_restore(&window);
        repaint::redraw_after_restore(&capture);
        repaint::redraw_after_restore(&finder);
        repaint::redraw_after_restore(&settings_window);
        repaint::redraw_after_restore(&centre);
        let started = crate::clock::instant();
        let store = Store::new(dir);
        let (board, loaded, unread) = match loaded {
            Ok(tickets) => {
                let n = tickets.len();
                let took = started.elapsed().as_millis();
                (
                    Board::new(tickets),
                    format!("tickets.json: {n} {} за {took} мс", plural(n as i64, "карточка", "карточки", "карточек")),
                    None,
                )
            }
            Err(e) => (Board::default(), e.clone(), Some(e)),
        };
        let writable = owner && unread.is_none();
        // доска только для чтения ничего не пишет и не откладывает, в том числе settings.json
        let (settings, problem) = if writable { load_settings(dir) } else { read_settings(dir) };
        let journal = writable.then(|| dir.to_path_buf());
        let client = client_for(journal.as_deref(), &settings, None);
        let cards: [Rc<VecModel<CardData>>; 4] = Default::default();
        let columns = Rc::new(VecModel::<ColumnData>::default());
        let notes = Rc::new(VecModel::<NoteData>::default());
        let comments = Rc::new(VecModel::<CommentData>::default());
        window.set_columns(ModelRc::from(columns.clone()));
        window.set_notes(ModelRc::from(notes.clone()));
        window.set_comments(ModelRc::from(comments.clone()));
        let attachments = attachments::Attachments::default();
        window.set_attachments(ModelRc::from(attachments.model.clone()));
        // акцент — как Accent в Tokens.Light/Dark.xaml
        window.set_drag_image(drag_image((0x00, 0x67, 0xc0)));
        window.set_drag_image_dark(drag_image((0x4c, 0xc2, 0xff)));
        let notice = notice(dir, &problem, writable, unread.as_deref());
        window.set_notice(notice.as_str().into());
        window.set_notice_shown(notice != usual_notice(dir));
        window.set_writable(writable);
        window.set_hotkey_text(settings.hotkey.as_str().into());
        let parser = LinkParser::new(&settings.id_pattern);
        // settings.json не прочитан — настройки по умолчанию, но это не «выключили»: автовыгрузка ничего не трогает (у C# отметка
        // остаётся в том же settings.json); отметку в настройки пишет окно, не поток захода
        let export_of = |settings: &Settings, journal: Option<PathBuf>| {
            Arc::new(Mutex::new(AutoExport::new(settings, dir, if problem.is_empty() { journal } else { None })))
        };
        let mut st = State {
            export: export_of(&settings, journal.clone()),
            export_stop: Arc::default(),
            export_busy: Arc::default(),
            notes_timer: Timer::default(),
            export_options: crate::export::run::Options::default(),
            export_line: String::new(),
            known_rows: HashMap::new(),
            tray_sink: None,
            badge_sink: None,
            journal,
            data_dir: dir.to_path_buf(),
            board,
            settings,
            parser,
            store: writable.then_some(store),
            client,
            loaded,
            shown_after: None,
            stages: Vec::new(),
            filter: Filter::default(),
            exe_bytes: metrics::exe_size(),
            refreshed_on: now().date_naive(),
            cards,
            columns,
            notes,
            comments,
            show_all_events: false,
            attachments,
            capture: Capture::default(),
            finder: finder::Finder::default(),
            palette: palette::Palette::default(),
            centre: centre::Centre::default(),
            clipboard: Rc::new(clipboard::set_text),
            clipboard_sequence: Rc::new(clipboard::sequence),
            pasted: Rc::new(clipboard::pasted),
            asks: Default::default(),
            folder_picker: Rc::new(finder::pick_folder),
            dirty: false,
            syncing: HashMap::new(),
            sync_message: Default::default(),
            panel_pause: None,
            answer_watch: None,
            pastes: Default::default(),
            panel_of: Default::default(),
            similar: Default::default(),
            updates: Default::default(),
            asking: Ask::Nothing,
            waiting: VecDeque::new(),
            importing: Default::default(),
            refreshing: Default::default(),
            card_read: HashMap::new(),
            notice,
            save_problem: String::new(),
            settings_problem: problem.clone(),
            sync: autosync::AutoSync::default(),
            conversations: Default::default(),
            silence: Default::default(),
            reminded: HashMap::new(),
            replies: Default::default(),
            marking: Default::default(),
            opener: Rc::new(open_url),
            main: window.as_weak(),
            client_maker: None,
            applied: None,
            protector: settings::default_protector(),
            settings_gen: 0,
            marking_gen: 0,
        };
        // перенос прежних файлов, список «не возвращать на доску», смена учётной записи — только у своей доски с прочитанными
        // настройками: настройки по умолчанию — не «другая учётная запись»; отметку автовыгрузка берёт уже после этого
        if writable && problem.is_empty() {
            App::start_state(&mut st);
            st.export = export_of(&st.settings, st.journal.clone());
        }
        if !problem.is_empty() {
            log(&st, &problem);
        }
        let parser = st.parser.clone();
        st.capture.set_alone(st.alone(), &parser);
        let app = App {
            window,
            capture,
            finder,
            settings: settings_window,
            centre,
            finder_inbox: Arc::default(),
            state: Rc::new(RefCell::new(st)),
            inbox: Arc::default(),
            save_timer: Rc::default(),
            lookup_timer: Rc::default(),
            palette_tools: Rc::default(),
        };
        app.show_mode();
        app.refresh();
        app.show_panel(true);
        app.show_capture_state();
        app.update_metrics();
        app.wire();
        app.wire_finder();
        app.wire_palette();
        app.wire_settings();
        app.wire_centre();
        app.wire_similar();
        app.wire_pages();
        app.wire_reply();
        app.wire_attach_note();
        app.wire_marking();
        app.wire_turns();
        Ok(app)
    }

    /// Период заходов одной автовыгрузки; None — она не идёт (выключена, нет сервера, доска только для чтения). Боевой таймер
    /// у main.rs — `auto_every`/`auto_tick`; этот шов — для проверок.
    pub fn auto_export_every(&self) -> Option<Duration> {
        let st = self.state.borrow();
        let can = st.export.lock().unwrap_or_else(|e| e.into_inner()).any_can_run(st.client.is_ok());
        can.then(|| autoexport::next_pass_in(st.settings.auto_sync_minutes))
    }

    /// Заход автовыгрузки сейчас — шов проверок (по таймеру main.rs идёт `auto_tick`). Идёт в потоке: окно не ждёт ни сервер, ни диск; тик,
    /// пока заход идёт, ничего не делает (замок занят — `MainViewModel._autoExporting`).
    /// Возвращает, начался ли заход (false — клиента нет, автовыгрузка не идёт или предыдущий заход ещё идёт).
    pub fn auto_export_now(&self) -> bool {
        App::start_auto_export(&self.window, &self.state, &self.inbox)
    }

    /// Начать заход автовыгрузки (`auto_export_now`, `auto_tick` после захода автообновления).
    fn start_auto_export(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) -> bool {
        let began = App::begin_export(w, state, inbox);
        App::show_centre_in(&state.borrow());
        began
    }

    fn begin_export(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) -> bool {
        let (client, export, stop, options, busy, work) = {
            let st = state.borrow();
            let Ok(client) = st.client.clone() else { return false };
            if st.export_busy.load(Ordering::SeqCst) {
                return false;
            }
            let cards = crate::knowledge::open_cards(&st.board);
            let rows = cards.iter().filter_map(|c| st.known_rows.get(&c.id).cloned()).collect();
            (
                client,
                st.export.clone(),
                st.export_stop.clone(),
                st.export_options.clone(),
                st.export_busy.clone(),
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
                    return;
                }
            };
            let _ = started.send(export.any_can_run(true)); // то же
            let closed = export.pass(&client, now(), &stop, &options);
            let open = export.open_pass(&client, &work, now(), &stop, &options);
            let line = autoexport::pass_line(closed, open, now());
            let (mark, report) = (export.take_unsent(), export.take_report());
            drop(export);
            // и когда сказать нечего: что знает автообновление, могло измениться — свежи ли файлы, окно смотрит заново
            (ended.tell)(Message::AutoExport { run, line, mark, started: began, ran, stop, report: Box::new(report) });
        };
        let job = Job::AutoExport;
        work::work(job, pass, move |why| (fell.tell)(Message::ExportFell(centre::Fell { run, job, why, started: start })));
        answer.recv().unwrap_or(false)
    }

    /// Выход: идущий заход автовыгрузки бросает работу.
    pub fn stop_auto_export(&self) {
        self.state.borrow().export_stop.store(true, Ordering::SeqCst);
    }

    /// Выход (после цикла событий): заход бросает работу; что потоки уже прислали окну, разобрано — в том числе отметка
    /// кончившегося захода автовыгрузки (`settings.json` пишет только окно, а цикла событий, что разобрал бы её, уже нет);
    /// ответ в заявку, что ещё в пути, и файлы, что ещё кладутся, дождались; правки последних 600 мс записаны.
    pub fn finish(&self) {
        self.state.borrow_mut().replies.leaving = true;
        // сначала разбор пришедшего: остановленный заход итог бросает (`stop`), а выходу отметка кончившегося нужна
        self.window.invoke_deliver();
        self.stop_auto_export();
        self.finish_replies();
        self.finish_storing();
        self.save_now();
    }

    /// Подсказка трея сейчас: число во «Входящих», перегруз и итог автовыгрузки.
    pub fn tray_tip(&self) -> String {
        self.state.borrow().tray_tip()
    }

    /// Что нарисовать на значке: все карточки «Входящих» и перегруз «В работе».
    pub fn tray_badge(&self) -> crate::tray::Badge {
        self.state.borrow().tray_badge()
    }

    /// Кому отдавать значок после каждой смены доски и настроек (трей — у main.rs).
    pub fn on_tray_badge(&self, show: impl Fn(crate::tray::Badge) + 'static) {
        self.state.borrow_mut().badge_sink = Some(Rc::new(show));
    }

    /// Кому отдавать подсказку трея после каждой смены доски и настроек, итога автовыгрузки (трей — у main.rs).
    pub fn on_tray_tip(&self, show: impl Fn(&str) + 'static) {
        self.state.borrow_mut().tray_sink = Some(Rc::new(show));
    }

    /// Доска своя: правки пишутся.
    pub fn writable(&self) -> bool {
        self.state.borrow().store.is_some()
    }

    /// Глобальная клавиша быстрого добавления из настроек.
    pub fn hotkey(&self) -> String {
        self.state.borrow().settings.hotkey.clone()
    }

    /// Адрес Интрасервиса из настроек (предупреждение об http при запуске).
    pub fn base_url(&self) -> String {
        self.state.borrow().settings.base_url.clone()
    }

    /// Проблема загрузки настроек (`load_settings`); пусто — настройки прочитаны.
    pub fn settings_problem(&self) -> String {
        self.state.borrow().settings_problem.clone()
    }

    /// Меню трея по состоянию: клавиша из настроек, идущие импорт и F5; `autostart` — запись в реестре (её читает main.rs).
    pub fn tray_menu(&self, autostart: bool) -> Vec<crate::tray::TrayItem> {
        let st = self.state.borrow();
        crate::tray::menu(&st.settings.hotkey, st.settings.use_intraservice, st.importing.on(), st.refreshing.on(), autostart)
    }

    /// Куда «Копировать» кладёт текст (проверки окна — вместо буфера обмена Windows): true — положено, false — буфер занят.
    pub fn use_clipboard(&self, write: impl Fn(&str) -> bool + 'static) {
        self.state.borrow_mut().clipboard = Rc::new(write);
    }

    /// Счётчик буфера обмена (`GetClipboardSequenceNumber`): сменился, пока готовился запрос, — кто-то скопировал своё; проверки
    /// окна подставляют свой счётчик.
    pub fn use_clipboard_sequence(&self, sequence: impl Fn() -> u32 + 'static) {
        self.state.borrow_mut().clipboard_sequence = Rc::new(sequence);
    }

    /// Что лежит в буфере обмена, когда нажали Ctrl+V (`clipboard::pasted`; проверки окна подставляют своё).
    pub fn use_pasted(&self, read: impl Fn() -> clipboard::Pasted + 'static) {
        self.state.borrow_mut().pasted = Rc::new(read);
    }

    /// Вызовы Windows для вложений панели (открыть, показать в папке, окно «Сохранить», пометка): проверки подставляют свои;
    /// боевые — `Shell::default()`.
    pub fn use_shell(&self, shell: crate::shell::Shell) {
        self.state.borrow_mut().attachments.shell = shell;
    }

    /// Пауза перед тихим чтением открытой карточки (`PANEL_PAUSE`; проверки окна — свой срок).
    pub fn use_panel_pause(&self, pause: Duration) {
        self.state.borrow_mut().panel_pause = Some(pause);
    }

    /// Как часто смотреть, не приехал ли разбор открытой карточки (`ANSWER_WATCH`; проверки окна — свой срок).
    pub fn use_answer_watch(&self, every: Duration) {
        self.state.borrow_mut().answer_watch = Some(every);
    }

    /// Окно выбора папки выгрузки («Выбрать…»): проверки окна подставляют своё; боевое — `finder::pick_folder`. Получает папку,
    /// с которой начать; None — отмена.
    pub fn use_folder_picker(&self, pick: impl Fn(&str) -> Option<String> + 'static) {
        self.state.borrow_mut().folder_picker = Rc::new(pick);
    }

    /// Другие настройки выгрузки (проверки окон: без трёх секунд ожидания перед проверкой файлов); боевые — `Options::default()`.
    pub fn use_export_options(&self, options: crate::export::run::Options) {
        self.state.borrow_mut().export_options = options;
    }

    /// Другой клиент Интрасервиса (проверки — поддельный сервер; None — API нет): как `ApplySettings`.
    pub fn use_client(&self, client: Option<intraservice::Client>) {
        // шов проверок: поиск забывается всегда; настройки применяет `apply_settings` — он забывает только при смене учётной записи
        let mut st = self.state.borrow_mut();
        st.client = client.map(Arc::new).ok_or_else(|| NO_API.to_string());
        st.capture.forget_lookup();
        st.card_read.clear(); // свежесть — у прежнего сервера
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

    /// Раз в минуту (main.rs): сменился день — возраст карточек и скрытые «Готово» пересчитать. Чаще не трогаем: пересчёт
    /// пересоздаёт карточки, а под курсором может быть перенос. И сказать о карточках, к которым пора вернуться.
    pub fn tick(&self) {
        self.tick_at(now());
    }

    pub fn tick_at(&self, now: Date) {
        if self.state.borrow().refreshed_on != now.date_naive() {
            App::refresh_in(&mut self.state.borrow_mut(), now);
            App::show_panel_in(&self.window, &self.state.borrow(), false);
        }
        App::remind(&self.state, now.date_naive());
    }

    /// Ещё строка в шапку (например, что глобальная клавиша не заработала).
    pub fn add_notice(&self, text: &str) {
        let mut st = self.state.borrow_mut();
        st.notice = format!("{text}. {}", st.notice);
        App::show_notice(&self.window, &st);
    }

    /// Окно показано — запомнить, сколько прошло с запуска процесса.
    pub fn mark_shown(&self) {
        self.state.borrow_mut().shown_after = metrics::since_start();
        self.update_metrics();
    }

    /// Внизу «Настроек»: версия и цифры — размер exe, память, запуск, чтение доски.
    pub fn update_metrics(&self) {
        let st = self.state.borrow();
        let mut parts = vec![concat!("TicketBoard ", env!("CARGO_PKG_VERSION")).to_string()];
        if let Some(size) = st.exe_bytes {
            parts.push(format!("exe {}", metrics::megabytes(size)));
        }
        if let Some(m) = metrics::memory() {
            parts.push(format!("память {} (частная {})", metrics::megabytes(m.working), metrics::megabytes(m.private)));
        }
        if let Some(d) = st.shown_after {
            parts.push(metrics::startup_text(d, &st.stages));
        }
        parts.push(st.loaded.clone());
        self.settings.set_about(parts.join(" · ").into());
    }

    /// Отметка этапа запуска (main.rs): сколько прошло от создания процесса к его концу. Нет данных — нет отметки.
    pub fn startup_stage(&self, name: &'static str, at: Option<Duration>) {
        if let Some(at) = at {
            self.state.borrow_mut().stages.push((name, at));
        }
    }

    /// Записать правки сейчас (выход; проверки), не дожидаясь паузы.
    pub fn save_now(&self) {
        self.save_timer.stop();
        App::save_in(&self.window, &mut self.state.borrow_mut());
    }

    /// Есть незаписанные правки.
    pub fn dirty(&self) -> bool {
        self.state.borrow().dirty
    }

    /// Карточку читали меньше двух минут назад или читают сейчас (⟳, F5, тихое чтение): открытие её не перечитывает.
    pub fn fresh(&self, key: &str) -> bool {
        self.state.borrow().fresh(key)
    }

    /// Быстрое добавление (клавиша из настроек, N, «+»): поле пустое, в нём ссылка из буфера, если она там.
    pub fn show_capture(&self) {
        App::show_capture_in(&self.capture, &self.state, &self.inbox, &self.window.as_weak());
    }

    /// Хоткей: окно добавления видно — спрятать, нет — показать (`ToggleCapture`).
    pub fn toggle_capture(&self) {
        toggle_capture_of(&self.window, &self.capture);
    }

    fn show_capture_in(
        capture: &CaptureWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        main: &slint::Weak<MainWindow>,
    ) {
        if state.borrow().store.is_none() {
            return;
        }
        {
            let mut st = state.borrow_mut();
            let parser = st.parser.clone();
            st.capture.reset(&parser);
        }
        // скопировал ссылку в браузере → клавиша → Enter: самый частый случай
        if let Some(text) = clipboard::text() {
            let link = state.borrow().parser.parse(&text);
            if link.has_url() {
                App::capture_edited(state, inbox, main, &link.url);
            }
        }
        App::show_capture_in_window(capture, &state.borrow());
        let _ = capture.show(); // не показалось — нажмут ещё раз, говорить пока негде
        capture.bump(); // целиком (`repaint.rs`)
        capture.invoke_focus_input();
    }

    fn show_capture_in_window(w: &CaptureWindow, st: &State) {
        let c = &st.capture;
        w.set_text(c.text.as_str().into());
        w.set_number_text(c.number_text().into());
        w.set_preview(c.preview.as_str().into());
        w.set_hint(c.hint.as_str().into());
        w.set_priority_level(c.priority as i32);
        w.set_digits_set_priority(c.digits_set_priority());
        w.set_hotkey_text(st.settings.hotkey.as_str().into());
    }

    fn show_capture_state(&self) {
        App::show_capture_in_window(&self.capture, &self.state.borrow());
    }

    /// Текст в окне добавления сменился: номер другой — после паузы спросить название (если ввод тот же).
    fn capture_edited(state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, main: &slint::Weak<MainWindow>, text: &str) {
        let lookup = {
            let mut st = state.borrow_mut();
            let api = st.client.is_ok();
            let parser = st.parser.clone();
            st.capture.set_text(text, &parser, api)
        };
        let Some(lookup) = lookup else { return };
        let (state, inbox, main) = (state.clone(), inbox.clone(), main.clone());
        Timer::single_shot(capture::PAUSE, move || {
            let st = state.borrow();
            let (Ok(client), Some(w)) = (st.client.clone(), main.upgrade()) else { return };
            if !st.capture.current(lookup.generation) {
                return;
            }
            let tell = teller(&inbox, &w);
            let answer = move |result| tell(Message::Title { generation: lookup.generation, result });
            work::ask(Job::Title, move || client.get_task(lookup.id).map(|t| t.name), answer);
        });
    }

    fn wire(&self) {
        self.wire_updates();
        // Ctrl+V, C, X, A, Z, Y на русской раскладке — в каждом окне (keys.rs)
        let weak = self.window.as_weak();
        self.window.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));
        let weak = self.capture.as_weak();
        self.capture.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));
        let weak = self.finder.as_weak();
        self.finder.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));

        self.window.on_payload(|key| {
            let mut data = DataTransfer::default();
            data.set_user_data(Rc::new(key.to_string()));
            data
        });

        let (weak, state, inbox, lookup) = (self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.lookup_timer.clone());
        let timer = self.save_timer.clone();
        self.window.on_select(move |key| {
            let Some(w) = weak.upgrade() else { return };
            App::reply_gives_way(&w, &state, &key);
            let changed = App::select_key(&w, &state, &key);
            // выбор «никакой» (Esc при закрытой панели) панель не открывает
            w.set_panel_open(!key.is_empty());
            // щелчок по выбранной карточке ничего не меняет: показанная переписка остаётся (`IsSelected = true` у выбранной)
            if changed {
                state.borrow_mut().conversations.select(&key);
            }
            App::ask_anew(&state.borrow());
            App::show_panel_in(&w, &state.borrow(), true);
            App::mark_seen(&w, &state, &timer); // выбрали — значит, смотрят: переписка, если уже на экране, прочитана
            if changed && !key.is_empty() {
                App::look_up(&w, &state, &inbox, &lookup, &key);
            }
        });

        // любая клавиша на доске — «прочитано» открытой переписки; щелчок по уведомлению; двойной щелчок по карточке
        let (weak, state, timer) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone());
        self.window.on_acted(move || {
            if let Some(w) = weak.upgrade() {
                App::mark_seen(&w, &state, &timer);
            }
        });
        let (weak, state, timer) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone());
        let (inbox, lookup) = (self.inbox.clone(), self.lookup_timer.clone());
        self.window.on_notification_clicked(move || {
            if let Some(w) = weak.upgrade() {
                App::clicked(&w, &state, &inbox, &timer, &lookup);
            }
        });
        // панель открыли (`OnIsPanelOpenChanged`): «прочитано» и тихое чтение выбранной
        let (weak, state, timer) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone());
        let (inbox, lookup) = (self.inbox.clone(), self.lookup_timer.clone());
        self.window.on_panel_opened(move || {
            let Some(w) = weak.upgrade() else { return };
            // доску показало окно итога (`show_dialog`), пока состояние занято, — дочитать, как только оно освободится
            if state.try_borrow_mut().is_err() {
                let (state, timer, inbox, lookup) = (state.clone(), timer.clone(), inbox.clone(), lookup.clone());
                slint::Timer::single_shot(Duration::ZERO, move || {
                    App::mark_seen(&w, &state, &timer);
                    let key = w.get_selected_key();
                    App::look_up(&w, &state, &inbox, &lookup, &key);
                    App::ask_anew(&state.borrow());
                    App::show_similar(&w, &state.borrow());
                });
                return;
            }
            App::mark_seen(&w, &state, &timer);
            let key = w.get_selected_key();
            App::look_up(&w, &state, &inbox, &lookup, &key);
            App::ask_anew(&state.borrow());
            App::show_similar(&w, &state.borrow());
        });
        let state = self.state.clone();
        self.window.on_open_card(move |key| App::open_card_url(&state, &key));

        // название — одной строкой, как у C#: перевод строки (вставка) — пробел, и в поле тоже
        let set_title = App::edit(self, Scope::Card, |st, key, text: String| st.board.find_mut(key).map(|t| t.title = text).is_some());
        let weak = self.window.as_weak();
        self.window.on_edit_title(move |text| {
            let line = one_line(&text);
            if line != text.as_str()
                && let Some(w) = weak.upgrade()
            {
                w.set_title_text(line.as_str().into());
            }
            set_title(line);
        });

        // поиск по доске (`Matches`): не правка — файл не пишется, выбор остаётся
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_filter_text(move |text| App::filter(&weak, &state, |f| f.text = text.into()));
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_filter_priority(move |i| {
            let priority = match i {
                1 => Some(Priority::High),
                2 => Some(Priority::Mid),
                3 => Some(Priority::Low),
                _ => None,
            };
            App::filter(&weak, &state, |f| f.priority = priority);
        });
        // пустой набор — «нажат»: номера подставит `sync_marked`. Нажата одна из двух
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_filter_silent(move |on| {
            App::filter(&weak, &state, |f| (f.silent, f.mine) = (on.then(Default::default), f.mine.take().filter(|_| !on)));
        });
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_filter_mine(move |on| {
            App::filter(&weak, &state, |f| (f.mine, f.silent) = (on.then(Default::default), f.silent.take().filter(|_| !on)));
        });
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_toggle_old_done(move || App::filter(&weak, &state, |f| f.hide_old_done = !f.hide_old_done));
        self.window.on_edit_url(App::edit(self, Scope::Nothing, |st, key, text: SharedString| {
            st.board.find_mut(key).map(|t| t.url = text.into()).is_some()
        }));
        self.window.on_edit_description(App::edit(self, Scope::Nothing, |st, key, text: SharedString| {
            st.board.find_mut(key).map(|t| t.description = text.into()).is_some()
        }));
        let (weak, state, timer, inbox) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone(), self.inbox.clone());
        self.window.on_move_to(move |index| {
            let Some(w) = weak.upgrade() else { return };
            let key = w.get_selected_key().to_string();
            if let Some(to) = Status::from_index(index as usize) {
                App::move_by_hand(&w, &state, &inbox, &timer, &key, Hand { to: Some(to), turn: None });
            }
        });
        let (weak, state, timer, inbox) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone(), self.inbox.clone());
        self.window.on_shift(move |delta| {
            let Some(w) = weak.upgrade() else { return };
            let key = w.get_selected_key().to_string();
            let hand = state.borrow().shifted(&key, delta);
            if let Some(hand) = hand {
                App::move_by_hand(&w, &state, &inbox, &timer, &key, hand);
                w.set_reveal(true);
            }
        });

        // ↑/↓, Home/End — к соседней карточке: тем же путём, что щелчок по ней
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_walk(move |step| {
            let Some(w) = weak.upgrade() else { return };
            let step = [Step::Up, Step::Down, Step::First, Step::Last][step.clamp(0, 3) as usize];
            let to = neighbour_in(&state.borrow().shown(now()), &w.get_selected_key(), step);
            if let Some(key) = to {
                w.invoke_select(key.as_str().into());
                w.set_reveal(true);
            }
        });
        // приоритет — доска целиком: при отборе по приоритету карточка может уйти с неё (`RefreshFilters` у C#)
        self.window.on_set_priority(App::edit(self, Scope::Board, |st, key, level: i32| {
            let p = Priority::ALL.get(level as usize).copied();
            st.board.find_mut(key).filter(|t| p.is_some_and(|p| t.priority != p)).zip(p).map(|(t, p)| t.priority = p).is_some()
        }));

        let (weak, state, timer, inbox) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone(), self.inbox.clone());
        self.window.on_drop_card(move |data, column, place| {
            let Some(w) = weak.upgrade() else { return };
            let Some(key) = data.user_data().and_then(|d| d.downcast::<String>().ok()) else { return };
            App::dropped(&w, &state, &inbox, &timer, &key, column as usize, place.max(0) as usize);
        });

        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_delete_card(move || {
            let Some(w) = weak.upgrade() else { return };
            let key = w.get_selected_key().to_string();
            let mut st = state.borrow_mut();
            let Some(t) = st.board.find(&key).filter(|_| st.store.is_some()) else { return };
            let text = delete_question(t);
            let title =
                if st.alone() { "Удалить задачу с доски?" } else { "Удалить заявку с доски?" };
            App::ask(&w, &mut st, Ask::Delete(key), title, &text, "Удалить", "Отмена");
        });

        // «Удалить» / «Перенести»
        let (weak, state, inbox, timer) = (self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.window.on_dialog_accept(move || {
            if let Some(w) = weak.upgrade() {
                App::accept(&w, &state, &inbox, &timer);
            }
        });

        // «Оставить» (у удаления — «Отмена»: ничего)
        let (weak, state, timer) = (self.window.as_weak(), self.state.clone(), self.save_timer.clone());
        self.window.on_dialog_decline(move || {
            if let Some(w) = weak.upgrade() {
                App::decline(&w, &state, &timer);
            }
        });

        // Esc и «Закрыть»: ничего не решено
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_dialog_close(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.asking = Ask::Nothing;
            w.set_dialog_open(false);
            App::next_dialog(&w, &mut st);
        });

        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_import_mine(move || {
            if let Some(w) = weak.upgrade() {
                App::import_mine(&w, &state, &inbox);
            }
        });

        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_refresh_all(move || {
            if let Some(w) = weak.upgrade() {
                App::refresh_all(&w, &state, &inbox);
            }
        });

        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_sync(move || {
            let Some(w) = weak.upgrade() else { return };
            let key = w.get_selected_key().to_string();
            App::sync_card(&w, &state, &inbox, &key, false);
        });

        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_refresh_comments(move || {
            if let Some(w) = weak.upgrade() {
                App::refresh_comments(&w, &state, &inbox);
            }
        });
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_export_to_base(move || {
            if let Some(w) = weak.upgrade() {
                App::base_command(&w, &state, &inbox, ask::Command::Export);
            }
        });
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_ask_base(move || {
            if let Some(w) = weak.upgrade() {
                App::base_command(&w, &state, &inbox, ask::Command::Ask);
            }
        });
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_toggle_all_events(move || {
            if let Some(w) = weak.upgrade() {
                App::toggle_all_events(&w, &state);
            }
        });

        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_open_link(move || {
            let Some(w) = weak.upgrade() else { return };
            App::open_card_url(&state, &w.get_selected_key());
        });

        // «Копировать ссылку» (`CopyLink`): поле ссылки как есть — без обрезки и без адреса из настроек; пустое — ничего, и без слов
        let (weak, state) = (self.window.as_weak(), self.state.clone());
        self.window.on_copy_link(move || {
            let Some(w) = weak.upgrade() else { return };
            let st = state.borrow();
            let Some(t) = st.board.find(&w.get_selected_key()) else { return };
            if !t.url.trim().is_empty() {
                let _ = (st.clipboard)(&t.url); // буфер занят другой программой — как в C#, без слов
            }
        });

        let (capture, state, inbox, main) = (self.capture.as_weak(), self.state.clone(), self.inbox.clone(), self.window.as_weak());
        self.window.on_new_ticket(move || {
            if let Some(c) = capture.upgrade() {
                App::show_capture_in(&c, &state, &inbox, &main);
            }
        });

        let (weak, cw, state, inbox, timer) =
            (self.window.as_weak(), self.capture.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.window.on_deliver(move || {
            let (Some(w), Some(c)) = (weak.upgrade(), cw.upgrade()) else { return };
            let messages = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
            for m in messages {
                App::receive(&w, &c, &state, &inbox, &timer, m);
            }
        });

        // «Открыть» и «Сохранить…» у вложения
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_open_attachment(move |i| {
            if let Some(w) = weak.upgrade() {
                let key = state.borrow().attachments.key_at(i);
                App::open_attachment(&w, &state, &inbox, key);
            }
        });
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.window.on_save_attachment(move |i| {
            if let Some(w) = weak.upgrade() {
                let key = state.borrow().attachments.key_at(i);
                App::save_attachment(&w, &state, &inbox, key);
            }
        });

        // окно быстрого добавления
        let (state, inbox, main, cw) = (self.state.clone(), self.inbox.clone(), self.window.as_weak(), self.capture.as_weak());
        self.capture.on_edited(move |text| {
            App::capture_edited(&state, &inbox, &main, &text);
            if let Some(c) = cw.upgrade() {
                App::show_capture_in_window(&c, &state.borrow());
            }
        });

        let (state, cw) = (self.state.clone(), self.capture.as_weak());
        self.capture.on_set_priority(move |level| {
            let Some(&p) = Priority::ALL.get(level as usize) else { return };
            state.borrow_mut().capture.priority = p;
            if let Some(c) = cw.upgrade() {
                c.set_priority_level(level);
            }
        });

        let cw = self.capture.as_weak();
        let hide = move || {
            if let Some(c) = cw.upgrade() {
                let _ = c.hide();
            }
        };
        self.capture.on_cancel(hide.clone());
        self.capture.on_deactivated(hide.clone());

        let (weak, state, inbox, timer) = (self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.capture.on_accepted(move || {
            hide();
            let Some(w) = weak.upgrade() else { return };
            let key = {
                let mut st = state.borrow_mut();
                let text = st.capture.text.trim().to_string();
                if text.is_empty() || st.store.is_none() {
                    return;
                }
                let t = capture::add_from_capture(&text, st.capture.priority, &st.parser, &st.settings, now());
                let key = t.id.clone();
                let id = t.intraservice_id;
                st.board.insert(t);
                App::allow_on_sync(&mut st, &id.into_iter().collect::<Vec<_>>()); // вернули руками удалённую — снова ведём
                key
            };
            App::show_added(&w, &state, &inbox, &timer, &key);
        });
    }

    /// Новая карточка (быстрое добавление, «+ На доску»): выбрана, панель открыта, читается из Интрасервиса. Поверх доски пишут ответ — только
    /// встаёт на доску: выбор и панель остаются у заявки, в которую отвечают.
    fn show_added(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>, key: &str) {
        let readable = {
            let st = state.borrow();
            st.client.is_ok() && st.board.find(key).is_some_and(|t| t.intraservice_id.is_some())
        };
        if App::replying(&state.borrow()) {
            App::changed(w, state, timer, Scope::Board, key);
            if readable {
                App::sync_new(w, state, inbox, &[key.to_string()]);
            }
            return;
        }
        App::select_key(w, state, key);
        w.set_panel_open(true);
        App::changed(w, state, timer, Scope::Board, key);
        App::show_panel_in(w, &state.borrow(), true);
        if readable {
            App::sync_card(w, state, inbox, key, true);
        }
    }

    /// Ответ потока — в доску и в окно.
    fn receive(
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
            Message::Imported { run, .. } if !state.borrow_mut().importing.end(run) => {}
            Message::Refreshed(r) if !state.borrow_mut().refreshing.end(r.run) => {}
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
            Message::AutoExport { run, line, mark, started, ran, stop, mut report } => {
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
                        if !Arc::ptr_eq(&ran, &st.export) {
                            let journal = if st.settings_problem.is_empty() { st.journal.clone() } else { None };
                            st.export = Arc::new(Mutex::new(AutoExport::new(&st.settings, &st.data_dir, journal)));
                        }
                    }
                    if let Some(line) = line {
                        st.export_line = line;
                    }
                    st.feed_tray();
                }
                App::base_changed(state);
            }
            Message::Pushed { run, outcome, started } => App::push_done(state, run, &outcome, &started),
            Message::ExportFell(fell) => App::export_fell(state, &fell),
            Message::Reply(answer) => App::reply_answered(w, state, inbox, timer, *answer),
            Message::Similar(answer) => App::similar_answered(w, state, inbox, answer),
            Message::Update(answered) => App::update_answered(w, state, answered),
            Message::ExportEnded => App::show_centre_in(&state.borrow()),
            Message::Imported { mine, .. } => {
                let report = {
                    let st = &mut *state.borrow_mut();
                    st.store.is_some().then(|| crate::refresh::import(&mut st.board, &mine, &st.settings, now()))
                };
                w.set_importing(false);
                let Some(r) = report else { return };
                if !r.added.is_empty() {
                    App::allow_on_sync(&mut state.borrow_mut(), &r.added);
                    App::changed(w, state, timer, Scope::Board, "");
                }
                App::tell(w, &mut state.borrow_mut(), IMPORT_TITLE, &r.text);
            }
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

    /// Перенос рукой («Статус» и «Ход» в панели, меню карточки, ←/→ и мышью — `App::dropped`): только своя доска; изменилось — доска заново, запись
    /// через паузу, и на новую колонку форма предлагает тот же шаг в Интрасервисе (`MoveByHand`/`OnDropped` у C#), а ход, названный или снятый,
    /// уходит в базу, как заметка. F5, автообновление и перенос после ответа сюда не ходят — они двигают `Board::move_card` сами.
    fn move_by_hand(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        key: &str,
        Hand { to, turn }: Hand,
    ) {
        let (moved, named) = {
            let mut st = state.borrow_mut();
            if st.store.is_none() {
                return;
            }
            let moved = to.filter(|to| st.board.move_card(key, *to, now()).is_some());
            let named = match turn {
                Some(Naming::Mine) => st.board.name_turn(key, true, None, now()),
                Some(Naming::Wait(until)) => st.board.name_turn(key, false, until, now()),
                Some(Naming::Forget) => st.board.forget_turn(key),
                None => false,
            };
            if named && open_can_run(&st) && st.board.find(key).is_some_and(|t| t.intraservice_id.is_some()) {
                App::pass_after_notes(&st, Rc::downgrade(state), inbox.clone());
            }
            (moved, named)
        };
        if moved.is_some() || named {
            App::changed(w, state, timer, Scope::Board, key);
        }
        if let Some(to) = moved {
            App::offer_status(w, state, inbox, key, to);
        }
    }

    /// Правка выбранной карточки из окна: только своя доска; изменилось — перерисовать `scope` и записать через паузу.
    fn edit<A: 'static>(app: &App, scope: Scope, f: impl Fn(&mut State, &str, A) -> bool + 'static) -> impl Fn(A) + 'static {
        let (weak, state, timer) = (app.window.as_weak(), app.state.clone(), app.save_timer.clone());
        move |arg: A| {
            let Some(w) = weak.upgrade() else { return };
            let key = w.get_selected_key().to_string();
            let changed = {
                let mut st = state.borrow_mut();
                st.store.is_some() && f(&mut st, &key, arg)
            };
            if changed {
                App::changed(&w, &state, &timer, scope, &key);
            }
        }
    }

    /// Правка заметок выбранной карточки. Заметка заявки — часть её файла в базе: если открытые туда идут, заход начнётся сам.
    fn edit_notes(&self, f: impl Fn(&mut Ticket, &str) -> bool + 'static) -> impl Fn(SharedString) + 'static {
        let (state, inbox) = (Rc::downgrade(&self.state), self.inbox.clone());
        App::edit(self, Scope::Card, move |st, key, arg: SharedString| {
            let Some(t) = st.board.find_mut(key) else { return false };
            let changed = f(t, &arg);
            if changed && t.intraservice_id.is_some() && open_can_run(st) {
                App::pass_after_notes(st, state.clone(), inbox.clone());
            }
            changed
        })
    }

    /// Заход — через `NOTES_PAUSE` после последней правки; не начался, потому что идёт другой, — пробуем снова, пока не начнётся.
    fn pass_after_notes(st: &State, state: Weak<RefCell<State>>, inbox: Arc<Mutex<Vec<Message>>>) {
        let weak = st.main.clone();
        st.notes_timer.start(TimerMode::Repeated, NOTES_PAUSE, move || {
            let (Some(w), Some(state)) = (weak.upgrade(), state.upgrade()) else { return };
            // за автообновлением идёт свой заход, со свежими строками: этот занял бы его место
            let (can, syncing) = (open_can_run(&state.borrow()), state.borrow().sync.memory.is_none());
            // не может — выключили, пока ждали
            if !can || (!syncing && App::start_auto_export(&w, &state, &inbox)) {
                state.borrow().notes_timer.stop();
            }
        });
    }

    /// Выбрать заявку ("" — никакую) — один путь на все: щелчок по карточке, уведомление, новая из быстрого ввода или
    /// поиска, удаление. Другая заявка стирает сообщение под ⟳ (`MainViewModel.OnSelectedTicketChanged`), иначе щелчок по
    /// уведомлению вернул бы у прежней её старый ответ, и останавливает прежнюю пробу размеров (`LookupPanel` отменяет
    /// прежнее чтение); выбор той же карточки ничего не меняет (`IsSelected = true` на выбранной). true — выбор сменился.
    fn select_key(w: &MainWindow, state: &Rc<RefCell<State>>, key: &str) -> bool {
        let changed = w.get_selected_key() != key;
        if changed {
            let mut st = state.borrow_mut();
            st.sync_message = Default::default();
            st.pastes.hush();
            st.attachments.restart();
        }
        w.set_selected_key(key.into());
        w.set_palette_open(false); // выбрали карточку — её и показать, а не слой поверх неё
        // тексты прежней уйдут из панели вместе с фокусом, если он в них, и клавиш не услышал бы никто; поле, где пишут, остаётся
        if changed && w.get_reading_text() {
            w.invoke_focus_board();
        }
        changed
    }

    /// Доска изменилась: перерисовать, что задело (`scope`; панель — если задета карточка или доска), записать — через
    /// паузу, одной записью на серию правок.
    fn changed(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>, scope: Scope, key: &str) {
        App::changed_all(w, state, timer, scope, &[key]);
    }

    /// То же для пачки карточек (F5, автообновление): каждая перерисована, а панель, строка автообновления и таймер записи —
    /// один раз на всех. `keys` важны только у `Scope::Card`; пустая пачка — ничего не изменилось.
    fn changed_all<K: AsRef<str>>(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>, scope: Scope, keys: &[K]) {
        if keys.is_empty() {
            return;
        }
        {
            let mut st = state.borrow_mut();
            st.dirty = true;
            match scope {
                Scope::Nothing => {}
                Scope::Card => keys.iter().for_each(|key| App::refresh_card(&mut st, key.as_ref(), now())),
                Scope::Board => App::refresh_in(&mut st, now()),
            }
        }
        App::show_panel_in(w, &state.borrow(), false); // и после правки описания: похожие решённые могут быть другие
        w.invoke_palette_refresh(); // карточки быстрого поиска и пометки «на доске»
        App::show_centre_in(&state.borrow()); // и таблица открытых окна «База знаний»
        // перенесли, оставили, F5 — счётчик закрытых в заголовке заново (`ShowAutoSyncState`)
        App::show_sync_state(w, &state.borrow());
        let (weak, state) = (w.as_weak(), state.clone());
        timer.start(TimerMode::SingleShot, SAVE_DELAY, move || {
            if let Some(w) = weak.upgrade() {
                App::save_in(&w, &mut state.borrow_mut());
            }
        });
    }

    /// Одна карточка на доске заново (название, приоритет, заметки, поля с сервера): остальные модели не трогаются — под
    /// курсором может быть перенос. По ходу правка могла её и переставить, а отметка — это и числа в шапке: тогда заново колонки.
    fn refresh_card(st: &mut State, key: &str, now: Date) {
        let Some(t) = st.board.find(key) else { return };
        let on_screen = |(i, cards): (usize, &Rc<VecModel<CardData>>)| Some((i, cards.iter().position(|c| c.key == key)?));
        let Some((column, row)) = st.cards.iter().enumerate().find_map(on_screen) else { return };
        let card = card_data(t, now.date_naive(), &st.settings, &st.silence, st.by_turn());
        let was = st.cards[column].row_data(row).unwrap_or_default();
        if st.by_turn() && (was.mark != card.mark || st.strayed(key, (column, row), now)) {
            return App::refresh_in(st, now);
        }
        if was != card {
            st.cards[column].set_row_data(row, card);
        }
    }

    /// Записать доску, если есть что: копия за день, потом файл. Не вышло — в шапке и в журнале; правки остаются и
    /// запишутся со следующей.
    fn save_in(w: &MainWindow, st: &mut State) {
        let Some(store) = &st.store else { return };
        if !st.dirty {
            return;
        }
        if let Err(e) = store.backup(now().date_naive()) {
            log(st, &e);
        }
        let problem = match store.write(&st.board) {
            Ok(()) => {
                st.dirty = false;
                String::new()
            }
            Err(e) => {
                log(st, &e);
                e
            }
        };
        if problem != st.save_problem {
            st.save_problem = problem;
            App::show_notice(w, st);
        }
    }

    fn show_notice(w: &MainWindow, st: &State) {
        let text = if st.save_problem.is_empty() { st.notice.clone() } else { format!("{}. {}", st.save_problem, st.notice) };
        w.set_notice(text.into());
        w.set_notice_problem(!st.save_problem.is_empty());
        // всё как всегда — строки внизу нет: место доске
        w.set_notice_shown(!st.save_problem.is_empty() || st.notice != usual_notice(&st.data_dir));
    }

    fn refresh(&self) {
        App::refresh_in(&mut self.state.borrow_mut(), now());
    }

    /// Сменился отбор — колонки заново (модели те же: прокрутка не сбрасывается).
    fn filter(weak: &slint::Weak<MainWindow>, state: &Rc<RefCell<State>>, change: impl FnOnce(&mut Filter)) {
        if weak.upgrade().is_none() {
            return;
        }
        let mut st = state.borrow_mut();
        change(&mut st.filter);
        App::refresh_in(&mut st, now());
    }

    /// Колонки и карточки — заново из доски на момент `now`. Модели те же: прокрутка колонок не сбрасывается.
    fn refresh_in(st: &mut State, now: Date) {
        let today = now.date_naive();
        st.refreshed_on = today;
        st.filter.alone = st.alone();
        App::sync_marked(st, today);
        if let Some(w) = st.main.upgrade() {
            w.set_board_empty(st.board.is_empty());
            w.set_can_by_turn(!st.alone());
            w.set_by_turn(st.by_turn());
        }
        let columns = st.shown(now).into_iter().enumerate().map(|(i, shown)| {
            put(&st.cards[i], shown.iter().map(|t| card_data(t, today, &st.settings, &st.silence, st.by_turn())).collect());
            ColumnData { cards: ModelRc::from(st.cards[i].clone()), ..st.head(i, &shown, now) }
        });
        put(&st.columns, columns.collect());
        st.feed_tray();
    }
}

const NO_API: &str = "API не настроен: трей → Настройки…";
const OFF: &str = "Интрасервис выключен в «Настройках»";

/// Автовыгрузка может идти (`ExportCanRun`): включена (закрытые, открытые или отправка в GitHub), автообновление не на нуле, клиент есть, доска пишется.
fn export_can_run(st: &State) -> bool {
    (st.settings.auto_export_closed || st.settings.knowledge_open_tickets || st.settings.knowledge_git_push)
        && st.settings.auto_sync_minutes > 0
        && st.client.is_ok()
        && st.journal.is_some()
}

/// Заходы читают файлы открытых заявок: только по ним и видно, кто молчит.
fn open_can_run(st: &State) -> bool {
    st.settings.knowledge_open_tickets && export_can_run(st)
}

/// Клиент Интрасервиса из настроек: пароль расшифровывается DPAPI; не настроен или не расшифровался — почему. Ответы,
/// которые не разобрались, — в `errors.log`, когда доска своя.
/// Интрасервис выключен — нет и клиента: ни одного запроса. `maker` — свой клиент проверок вместо боевого.
fn client_for(journal: Option<&Path>, settings: &Settings, maker: Option<&ClientMaker>) -> Result<Arc<intraservice::Client>, String> {
    if !settings.use_intraservice {
        return Err(OFF.into());
    }
    if let Some(make) = maker {
        return make(settings).map(Arc::new).ok_or_else(|| NO_API.to_string());
    }
    if !settings.has_api() {
        return Err(NO_API.into());
    }
    let password = dpapi::unprotect(&settings.password_protected)?;
    let client = intraservice::Client::new(&settings.base_url, &settings.login, &password, READ_TIMEOUT);
    Ok(Arc::new(match journal {
        Some(dir) => {
            let dir = dir.to_path_buf();
            client.with_log(intraservice::Log::new(move |text: &str| journal::append(&dir, text)))
        }
        None => client,
    }))
}

/// В `errors.log`, если доска своя.
fn log(st: &State, text: &str) {
    if let Some(dir) = &st.journal {
        journal::append(dir, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Что бы ни менялось, в модели — новые строки (какие элементы при этом живут — `tests/panel_conversation.rs`).
    #[test]
    fn a_model_ends_up_with_the_new_rows() {
        for (old, new) in [
            ("abc", "abc"),
            ("abc", "nabc"),
            ("abc", "nab"),
            ("ace", "abcde"),
            ("abcde", "ace"),
            ("abc", "bc"),
            ("abc", "bca"),
            ("abc", "axc"),
            ("abc", ""),
            ("", "ab"),
            ("aab", "aba"),
            ("abcd", "xd"),
        ] {
            let model = VecModel::from(old.chars().collect::<Vec<_>>());
            put(&model, new.chars().collect());
            assert_eq!(model.iter().collect::<String>(), new, "{old} → {new}");
        }
    }

    #[test]
    fn the_notice_names_the_owner_and_a_settings_problem_first() {
        let dir = Path::new("/data/tb");
        assert_eq!(notice(dir, "", true, None), "Доска — /data/tb");
        assert_eq!(
            notice(dir, "", false, None),
            "Доску держит другая копия программы — доска только для чтения. Закройте её и запустите программу снова."
        );
        assert_eq!(
            notice(dir, "", true, Some("tickets.json не прочитан: x")),
            "tickets.json не прочитан: x — доска только для чтения, файл не тронут."
        );
        assert!(notice(dir, "settings.json не прочитан: x", true, None).starts_with("settings.json не прочитан: x. Доска —"));
    }
}
