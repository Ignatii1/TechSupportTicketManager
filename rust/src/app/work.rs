//! Все фоновые работы окна идут через одну обёртку (1.19.0): упала — это ответ, как любой другой: раздел говорит о сбое, «занято» снято, то же
//! действие ещё раз работает. Потоки окна запускаются только здесь (`tests/architecture.rs`).

use crate::diagnostics;
use slint::ComponentHandle;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::thread::{self, Scope, ScopedJoinHandle};

/// Фоновая работа окна: по одной на каждый поток, который пользователь отличит.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Job {
    /// Заход автовыгрузки.
    AutoExport,
    /// Название для карточки из быстрого добавления.
    Title,
    /// «Импорт моих».
    Import,
    /// F5.
    Refresh,
    /// Заход автообновления.
    AutoSync,
    /// ⟳ карточки.
    SyncCard,
    /// Чтение карточек, только что поставленных на доску.
    SyncNew,
    /// Тихое чтение открытой карточки.
    QuietRead,
    /// ⟳ «Обновить переписку».
    Conversation,
    /// Размер вложения.
    Probe,
    /// «Открыть» и «Сохранить…» у вложения.
    Attachment,
    /// Файлы и картинки заметкой.
    NoteFiles,
    /// Убрать из базы файлы удалённой заметки.
    NoteDrop,
    /// Форма ответа: чтение заявки.
    ReplyRead,
    /// Форма ответа: сверка перед отправкой.
    ReplyCheck,
    /// Форма ответа: отправка.
    ReplySend,
    /// «Спросить базу знаний» на карточке.
    AskBase,
    /// «В базу знаний» на карточке.
    ExportCard,
    /// Окно «База знаний»: взгляд на папку.
    CentreLook,
    /// «Отправить в GitHub сейчас».
    Push,
    /// «Спросить» у номера маркировки.
    Marking,
    /// Похожие решённые.
    Similar,
    /// Текст раскрытой похожей.
    SimilarText,
    /// Не приехал ли разбор открытой карточки.
    AnswerStamp,
    /// «Проверить подключение» в настройках.
    CheckConnection,
    /// «Проверить» маркировку в настройках.
    CheckMarking,
    /// Окно поиска: справочники.
    FindReferences,
    /// Окно поиска: первая страница.
    Find,
    /// Окно поиска: «Показать ещё».
    FindMore,
    /// Окно поиска: просмотр.
    FindPreview,
    /// Окно поиска: колонка «в базе».
    FindPlaces,
    /// Окно поиска: копирование.
    FindCopy,
    /// Окно поиска: выгрузка.
    FindExport,
    /// Окно поиска: «Спросить базу знаний».
    FindAsk,
    /// Ctrl+K: указатель базы.
    PaletteIndex,
    /// Ctrl+K: поиск по базе.
    PaletteBase,
    /// Ctrl+K: файл заявки из базы.
    PaletteFile,
    /// Ctrl+K: поиск на сервере.
    PaletteSearch,
    /// Ctrl+K: что из найденного есть в базе.
    PalettePlaces,
    /// Ctrl+K: просмотр заявки с сервера.
    PalettePreview,
    /// Ctrl+K: «в базу знаний» и «спросить базу».
    PaletteCommand,
    /// Вышла ли новая версия.
    Update,
    /// «Обновить»: скачать и поставить новую версию.
    Install,
}

impl Job {
    pub const ALL: &[Job] = &[
        Job::AutoExport,
        Job::Title,
        Job::Import,
        Job::Refresh,
        Job::AutoSync,
        Job::SyncCard,
        Job::SyncNew,
        Job::QuietRead,
        Job::Conversation,
        Job::Probe,
        Job::Attachment,
        Job::NoteFiles,
        Job::NoteDrop,
        Job::ReplyRead,
        Job::ReplyCheck,
        Job::ReplySend,
        Job::AskBase,
        Job::ExportCard,
        Job::CentreLook,
        Job::Push,
        Job::Marking,
        Job::Similar,
        Job::SimilarText,
        Job::AnswerStamp,
        Job::CheckConnection,
        Job::CheckMarking,
        Job::FindReferences,
        Job::Find,
        Job::FindMore,
        Job::FindPreview,
        Job::FindPlaces,
        Job::FindCopy,
        Job::FindExport,
        Job::FindAsk,
        Job::PaletteIndex,
        Job::PaletteBase,
        Job::PaletteFile,
        Job::PaletteSearch,
        Job::PalettePlaces,
        Job::PalettePreview,
        Job::PaletteCommand,
        Job::Update,
        Job::Install,
    ];

    /// Коротко по-русски: имя потока в журнале.
    pub fn name(self) -> &'static str {
        match self {
            Job::AutoExport => "автовыгрузка",
            Job::Title => "название заявки",
            Job::Import => "импорт моих заявок",
            Job::Refresh => "обновление по F5",
            Job::AutoSync => "автообновление",
            Job::SyncCard => "обновление карточки",
            Job::SyncNew => "чтение новых карточек",
            Job::QuietRead => "тихое чтение карточки",
            Job::Conversation => "переписка",
            Job::Probe => "размер вложения",
            Job::Attachment => "вложение",
            Job::NoteFiles => "файлы заметки",
            Job::NoteDrop => "уборка файлов заметки",
            Job::ReplyRead => "заявка для ответа",
            Job::ReplyCheck => "сверка перед ответом",
            Job::ReplySend => "ответ в заявку",
            Job::AskBase => "запрос к базе знаний",
            Job::ExportCard => "заявка в базу знаний",
            Job::CentreLook => "взгляд на папку базы",
            Job::Push => "отправка в GitHub",
            Job::Marking => "вопрос о маркировке",
            Job::Similar => "похожие заявки",
            Job::SimilarText => "текст похожей заявки",
            Job::AnswerStamp => "отметка разбора",
            Job::CheckConnection => "проверка подключения",
            Job::CheckMarking => "проверка маркировки",
            Job::FindReferences => "справочники поиска",
            Job::Find => "поиск заявок",
            Job::FindMore => "поиск заявок: ещё",
            Job::FindPreview => "просмотр в поиске",
            Job::FindPlaces => "поиск: что есть в базе",
            Job::FindCopy => "копирование заявок",
            Job::FindExport => "выгрузка из поиска",
            Job::FindAsk => "запрос к базе из поиска",
            Job::PaletteIndex => "указатель базы",
            Job::PaletteBase => "быстрый поиск по базе",
            Job::PaletteFile => "быстрый поиск: файл из базы",
            Job::PaletteSearch => "быстрый поиск на сервере",
            Job::PalettePlaces => "быстрый поиск: что есть в базе",
            Job::PalettePreview => "просмотр в быстром поиске",
            Job::PaletteCommand => "команда быстрого поиска",
            Job::Update => "новая версия",
            Job::Install => "обновление",
        }
    }
}

/// Где падать (для проверок): до тела или после того, как оно всё отправило.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Start,
    End,
}

/// Что сказано вместо причины, когда работа упала.
pub const CRASHED: &str = "сбой программы — подробности в errors.log";

/// Что устроено проверкой: какой работе и где упасть.
static PLANTED: Mutex<Option<(Job, At)>> = Mutex::new(None);

/// Только для проверок: следующий заход этой работы паникует.
pub fn crash_next(job: Job, at: At) {
    *PLANTED.lock().unwrap_or_else(|e| e.into_inner()) = Some((job, at));
}

/// Система не дала потока: как у `thread::spawn`, это паника того, кто просил, — программе без потоков жить нечем.
const NO_THREAD: &str = "поток не запустился";

/// Чем работа кончилась — для диагностики: её ответ окну бывает любым, а вышла ли она, каждая обязана сказать.
pub(super) type Done = Result<(), String>;

/// Вышла ли работа, когда отказов могло быть несколько: первый из них.
pub(super) fn first<'e>(errors: impl IntoIterator<Item = Option<&'e String>>) -> Done {
    errors.into_iter().flatten().next().map_or(Ok(()), |why| Err(why.clone()))
}

/// Отказ, который не сбой. Такой заявки нет или её нельзя читать — ответ о заявке: работа сделана; ответ в заявку и проверки в настройках —
/// наоборот, не вышли. Обновление остановил человек.
fn harmless(job: Job, why: &str) -> bool {
    if job == Job::Install {
        return why == crate::update::install::STOPPED;
    }
    let asked_to = matches!(job, Job::ReplySend | Job::CheckConnection | Job::CheckMarking | Job::Marking);
    !asked_to && matches!(crate::intraservice::http_code(why), Some(403 | 404))
}

/// Запустить тело в именованном потоке; паника — `fell(CRASHED)`. Упасть тело может и после своего ответа, так что ответ `fell` должен быть
/// безвреден, когда работа уже кончена: окно сверяет его с тем, что идёт сейчас (`Runs`, поколение, ступень). Сбой в самом `fell` — только
/// строка в журнале.
pub(super) fn work(job: Job, body: impl FnOnce() -> Done + Send + 'static, fell: impl FnOnce(String) + Send + 'static) {
    let planted = PLANTED.lock().unwrap_or_else(|e| e.into_inner()).take_if(|(planted, _)| *planted == job).map(|(_, at)| at);
    let crash = move |at| assert!(planted != Some(at), "сбой устроен проверкой");
    let run = move || {
        crash(At::Start);
        let done = body();
        crash(At::End);
        done
    };
    let guarded = move || {
        let began = crate::clock::instant();
        let Ok(done) = catch_unwind(AssertUnwindSafe(run)) else {
            diagnostics::crashed(job.name(), began.elapsed(), CRASHED);
            return fell(CRASHED.to_string());
        };
        let why = done.as_ref().err().filter(|why| !harmless(job, why));
        diagnostics::done(job.name(), began.elapsed(), why.map_or(Ok(()), |why| Err(why)));
    };
    thread::Builder::new().name(job.name().into()).spawn(guarded).expect(NO_THREAD);
}

/// Работа, у которой один ответ — `Result`: о сбое окно узнаёт тем же ответом, что и об отказе.
pub(super) fn ask<T>(
    job: Job,
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
    tell: impl Fn(Result<T, String>) + Clone + Send + 'static,
) {
    let told = tell.clone();
    let body = move || {
        let got = read();
        let done = first([got.as_ref().err()]);
        tell(got);
        done
    };
    work(job, body, move |why| told(Err(why)));
}

/// Поток внутри работы: зовётся так же, а его сбой — дело того, кто его ждёт.
pub(super) fn beside<'scope, T: Send + 'scope>(
    job: Job,
    scope: &'scope Scope<'scope, '_>,
    body: impl FnOnce() -> T + Send + 'scope,
) -> ScopedJoinHandle<'scope, T> {
    thread::Builder::new().name(job.name().into()).spawn_scoped(scope, body).expect(NO_THREAD)
}

/// Как поток отвечает окну: ответ — в его очередь, окно — разбудить. Копия — ответу о сбое.
pub(super) fn teller<M: Send + 'static, W: ComponentHandle + 'static>(
    inbox: &Arc<Mutex<Vec<M>>>,
    w: &W,
    wake: fn(&W),
) -> impl Fn(M) + Clone + Send + Sync + use<M, W> {
    let (inbox, weak) = (inbox.clone(), w.as_weak());
    move |answer| {
        inbox.lock().unwrap_or_else(|e| e.into_inner()).push(answer);
        // окна или цикла событий уже нет — говорить некому
        let _ = weak.upgrade_in_event_loop(move |w| wake(&w));
    }
}

/// Следующий номер: всегда новый (только растёт) — ответ на любой прежний запрос с ним не совпадёт. Одно место, где
/// номера меняются, — его и ловят проверки устаревших ответов.
pub(super) fn next(n: &mut u64) {
    *n += 1;
}

/// Ответ на последний запрос — и единственный: номер израсходован, и сбой, что пришёл после ответа, — уже ни о чём. false — ответ не нужен.
pub(super) fn taken(n: &mut u64, generation: u64) -> bool {
    let last = *n == generation;
    if last {
        next(n);
    }
    last
}

/// Заходы одной работы, на которые ещё не ответили. Ответ на заход — один: второй (сбой после ответа) — ни о чём, и заход, что начат позже, он не
/// кончит.
#[derive(Clone, Default)]
pub(super) struct Runs {
    last: u64,
    going: HashSet<u64>,
}

impl Runs {
    pub fn start(&mut self) -> u64 {
        self.last += 1;
        self.going.insert(self.last);
        self.last
    }

    /// Ответ захода `run`; false — на него уже ответили или его забыли.
    pub fn end(&mut self, run: u64) -> bool {
        self.going.remove(&run)
    }

    /// Ждут ли ещё заход `run`.
    pub fn is(&self, run: u64) -> bool {
        self.going.contains(&run)
    }

    pub fn on(&self) -> bool {
        !self.going.is_empty()
    }

    /// Что ещё в пути, уже не нужно.
    pub fn forget(&mut self) {
        self.going.clear();
    }
}
