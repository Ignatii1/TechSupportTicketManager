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
mod exports;
mod finder;
mod header;
mod links;
pub mod marking;
mod outside;
mod pages;
mod palette;
mod panel;
mod refresh;
pub mod repaint;
mod reply;
mod rows;
mod settings;
mod silence;
mod similar;
mod turns;
mod update;
mod wire;
pub mod work;
use chrono::Local;
use dialog::Ask;
use exports::*;
use header::*;
use links::Links;
use outside::*;
use panel::open_url;
use refresh::Refreshed;
use repaint::Epoch;
use rows::*;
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

/// Что перерисовать после правки: ничего (ссылка, описание — на карточке их нет), одну карточку, всю доску (перенос,
/// удаление, новая).
#[derive(Clone, Copy)]
enum Scope {
    Nothing,
    Card,
    Board,
}

/// Как поток отвечает доске (`deliver`): общий конец всех потоков, что читают сеть.
fn teller(inbox: &Arc<Mutex<Vec<Message>>>, w: &MainWindow) -> impl Fn(Message) + Clone + Send + Sync + use<> {
    work::teller(inbox, w, |w| w.invoke_deliver())
}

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
    /// Отбор доски: поле поиска, приоритет, старые «Готово».
    filter: Filter,
    /// День, на который посчитан возраст карточек: сменился — пересчитать (`tick_at`).
    refreshed_on: chrono::NaiveDate,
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
    /// Буфер обмена, оболочка Windows, шифрование, трей (`app/outside.rs`).
    outside: Outside,
    /// Выгрузка в базу знаний сама (`app/exports.rs`).
    exports: Exports,
    /// Строки доски и панели на экране (`app/rows.rs`).
    rows: Rows,
    /// Строка о данных и строка цифр (`app/header.rs`).
    header: Header,
    /// Окна поверх доски (`app/dialog.rs`).
    dialogs: dialog::Dialogs,
    /// Проверки в «Настройках» (`app/settings.rs`).
    checks: settings::Checks,
    /// Идущие импорт и F5 (`app/refresh.rs`).
    going: refresh::Going,
    /// Чтение карточек (`app/panel.rs`).
    reading: panel::Reading,
    /// Окно «База знаний»: журнал заходов и прочитанное о папке.
    centre: centre::Centre,
    /// «Спросить базу знаний» и «В базу знаний» (`app/ask.rs`).
    asks: ask::Asks,
    /// Правки ещё не записаны.
    dirty: bool,
    /// Как часто смотреть, не приехал ли разбор открытой карточки; None — `ANSWER_WATCH`.
    answer_watch: Option<Duration>,
    /// Файлы, что кладутся заметкой (`app/attach_note.rs`).
    pastes: attach_note::Pastes,
    /// Что автообновление знает про заявки (список «моих открытых» и перечитанные): по ним открытая часть захода не читает карточки.
    known_rows: HashMap<i32, intraservice::Found>,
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
    /// Окно доски: `refresh_in` говорит ему, пуста ли доска.
    main: slint::Weak<MainWindow>,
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
        crate::tray::tip(self.tray_badge(), &self.exports.line, &self.settings.columns())
    }

    /// Отдать трею значок и подсказку — после каждой смены доски и настроек (трей сам рисует, только если что-то изменилось).
    fn feed_tray(&self) {
        if let Some(show) = &self.outside.badge_sink {
            show(self.tray_badge());
        }
        if let Some(show) = &self.outside.tray_sink {
            show(&self.tray_tip());
        }
    }

    /// Карточку читали меньше `CARD_FRESH` назад (или читают сейчас): тихое чтение её не спросит.
    fn fresh(&self, key: &str) -> bool {
        self.reading.at.get(key).is_some_and(|read| read.elapsed() < CARD_FRESH)
    }

    /// Начали читать карточку — свежая уже сейчас: панель, открывшая её, второй раз не читает (`CardReadAt = now`).
    fn mark_read(&mut self, key: &str) -> Mark {
        let at = crate::clock::instant();
        Mark { at, was: self.reading.at.insert(key.to_string(), at) }
    }

    /// Не прочиталась — свежей не стала: прежняя отметка обратно, если за это время карточку не прочёл кто-то другой.
    fn unmark_read(&mut self, key: &str, mark: Mark) {
        if self.reading.at.get(key) == Some(&mark.at) {
            match mark.was {
                Some(was) => self.reading.at.insert(key.to_string(), was),
                None => self.reading.at.remove(key),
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
        let rows = Rows::default();
        window.set_columns(ModelRc::from(rows.columns.clone()));
        window.set_notes(ModelRc::from(rows.notes.clone()));
        window.set_comments(ModelRc::from(rows.comments.clone()));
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
            going: Default::default(),
            checks: Default::default(),
            dialogs: Default::default(),
            reading: Default::default(),
            header: Header { loaded, notice, settings_problem: problem.clone(), exe_bytes: metrics::exe_size(), ..Header::default() },
            rows,
            exports: Exports::new(export_of(&settings, journal.clone())),
            outside: Outside::default(),
            known_rows: HashMap::new(),
            journal,
            data_dir: dir.to_path_buf(),
            board,
            settings,
            parser,
            store: writable.then_some(store),
            client,
            filter: Filter::default(),
            refreshed_on: now().date_naive(),
            attachments,
            capture: Capture::default(),
            finder: finder::Finder::default(),
            palette: palette::Palette::default(),
            centre: centre::Centre::default(),
            asks: Default::default(),
            dirty: false,
            answer_watch: None,
            pastes: Default::default(),
            similar: Default::default(),
            updates: Default::default(),
            sync: autosync::AutoSync::default(),
            conversations: Default::default(),
            silence: Default::default(),
            reminded: HashMap::new(),
            replies: Default::default(),
            marking: Default::default(),
            main: window.as_weak(),
        };
        // перенос прежних файлов, список «не возвращать на доску», смена учётной записи — только у своей доски с прочитанными
        // настройками: настройки по умолчанию — не «другая учётная запись»; отметку автовыгрузка берёт уже после этого
        if writable && problem.is_empty() {
            App::start_state(&mut st);
            st.exports.state = export_of(&st.settings, st.journal.clone());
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
        Ok(app)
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
        self.state.borrow_mut().outside.badge_sink = Some(Rc::new(show));
    }

    /// Кому отдавать подсказку трея после каждой смены доски и настроек, итога автовыгрузки (трей — у main.rs).
    pub fn on_tray_tip(&self, show: impl Fn(&str) + 'static) {
        self.state.borrow_mut().outside.tray_sink = Some(Rc::new(show));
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

    /// Меню трея по состоянию: клавиша из настроек, идущие импорт и F5; `autostart` — запись в реестре (её читает main.rs).
    pub fn tray_menu(&self, autostart: bool) -> Vec<crate::tray::TrayItem> {
        let st = self.state.borrow();
        crate::tray::menu(&st.settings.hotkey, st.settings.use_intraservice, st.going.import.on(), st.going.refresh.on(), autostart)
    }

    /// Куда «Копировать» кладёт текст (проверки окна — вместо буфера обмена Windows): true — положено, false — буфер занят.
    pub fn use_clipboard(&self, write: impl Fn(&str) -> bool + 'static) {
        self.state.borrow_mut().outside.clipboard = Rc::new(write);
    }

    /// Счётчик буфера обмена (`GetClipboardSequenceNumber`): сменился, пока готовился запрос, — кто-то скопировал своё; проверки
    /// окна подставляют свой счётчик.
    pub fn use_clipboard_sequence(&self, sequence: impl Fn() -> u32 + 'static) {
        self.state.borrow_mut().outside.clipboard_sequence = Rc::new(sequence);
    }

    /// Что лежит в буфере обмена, когда нажали Ctrl+V (`clipboard::pasted`; проверки окна подставляют своё).
    pub fn use_pasted(&self, read: impl Fn() -> clipboard::Pasted + 'static) {
        self.state.borrow_mut().outside.pasted = Rc::new(read);
    }

    /// Вызовы Windows для вложений панели (открыть, показать в папке, окно «Сохранить», пометка): проверки подставляют свои;
    /// боевые — `Shell::default()`.
    pub fn use_shell(&self, shell: crate::shell::Shell) {
        self.state.borrow_mut().attachments.shell = shell;
    }

    /// Пауза перед тихим чтением открытой карточки (`PANEL_PAUSE`; проверки окна — свой срок).
    pub fn use_panel_pause(&self, pause: Duration) {
        self.state.borrow_mut().reading.pause = Some(pause);
    }

    /// Как часто смотреть, не приехал ли разбор открытой карточки (`ANSWER_WATCH`; проверки окна — свой срок).
    pub fn use_answer_watch(&self, every: Duration) {
        self.state.borrow_mut().answer_watch = Some(every);
    }

    /// Окно выбора папки выгрузки («Выбрать…»): проверки окна подставляют своё; боевое — `finder::pick_folder`. Получает папку,
    /// с которой начать; None — отмена.
    pub fn use_folder_picker(&self, pick: impl Fn(&str) -> Option<String> + 'static) {
        self.state.borrow_mut().outside.folder_picker = Rc::new(pick);
    }

    /// Другие настройки выгрузки (проверки окон: без трёх секунд ожидания перед проверкой файлов); боевые — `Options::default()`.
    pub fn use_export_options(&self, options: crate::export::run::Options) {
        self.state.borrow_mut().exports.options = options;
    }

    /// Другой клиент Интрасервиса (проверки — поддельный сервер; None — API нет): как `ApplySettings`.
    pub fn use_client(&self, client: Option<intraservice::Client>) {
        // шов проверок: поиск забывается всегда; настройки применяет `apply_settings` — он забывает только при смене учётной записи
        let mut st = self.state.borrow_mut();
        st.client = client.map(Arc::new).ok_or_else(|| NO_API.to_string());
        st.capture.forget_lookup();
        st.reading.at.clear(); // свежесть — у прежнего сервера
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

    /// Выбрать заявку ("" — никакую) — один путь на все: щелчок по карточке, уведомление, новая из быстрого ввода или
    /// поиска, удаление. Другая заявка стирает сообщение под ⟳ (`MainViewModel.OnSelectedTicketChanged`), иначе щелчок по
    /// уведомлению вернул бы у прежней её старый ответ, и останавливает прежнюю пробу размеров (`LookupPanel` отменяет
    /// прежнее чтение); выбор той же карточки ничего не меняет (`IsSelected = true` на выбранной). true — выбор сменился.
    fn select_key(w: &MainWindow, state: &Rc<RefCell<State>>, key: &str) -> bool {
        let changed = w.get_selected_key() != key;
        if changed {
            let mut st = state.borrow_mut();
            st.reading.said = Default::default();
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
        let Some((column, row)) = st.rows.cards.iter().enumerate().find_map(on_screen) else { return };
        let card = card_data(t, now.date_naive(), &st.settings, &st.silence, st.by_turn());
        let was = st.rows.cards[column].row_data(row).unwrap_or_default();
        if st.by_turn() && (was.mark != card.mark || st.strayed(key, (column, row), now)) {
            return App::refresh_in(st, now);
        }
        if was != card {
            st.rows.cards[column].set_row_data(row, card);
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
        if problem != st.header.save_problem {
            st.header.save_problem = problem;
            App::show_notice(w, st);
        }
    }

    fn refresh(&self) {
        App::refresh_in(&mut self.state.borrow_mut(), now());
    }

    /// Сменился отбор — колонки заново (модели те же: прокрутка не сбрасывается).
    fn filter(state: &Rc<RefCell<State>>, change: impl FnOnce(&mut Filter)) {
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
            put(&st.rows.cards[i], shown.iter().map(|t| card_data(t, today, &st.settings, &st.silence, st.by_turn())).collect());
            ColumnData { cards: ModelRc::from(st.rows.cards[i].clone()), ..st.head(i, &shown, now) }
        });
        put(&st.rows.columns, columns.collect());
        st.feed_tray();
    }
}

const NO_API: &str = "API не настроен: трей → Настройки…";
const OFF: &str = "Интрасервис выключен в «Настройках»";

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
