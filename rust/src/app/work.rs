//! Все фоновые работы окна идут через одну обёртку (1.19.0): упала — это ответ, как любой другой. Заглушка: тела напишет строитель.
// ponytail: `allow` — пока работы не переведены на обёртку, она никем не зовётся; строитель его снимет
#![allow(dead_code)]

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
    ];

    /// Коротко по-русски: имя потока в журнале.
    pub fn name(self) -> &'static str {
        ""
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

/// Только для проверок: следующий заход этой работы паникует.
pub fn crash_next(job: Job, at: At) {
    let _ = (job, at);
}

/// Запустить тело в именованном потоке; паника — `fell(CRASHED)`.
pub(super) fn work(job: Job, body: impl FnOnce() + Send + 'static, fell: impl FnOnce(String) + Send + 'static) {
    let _ = (job.name(), fell);
    std::thread::spawn(body);
}
