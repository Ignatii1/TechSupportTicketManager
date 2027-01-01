//! Окно «Поиск в Интрасервисе» (`SearchWindow.xaml(.cs)` + `SearchViewModel`): условия → запрос (`search::resolve`) →
//! страницы списка → просмотр выбранной → «+ На доску». Правила — в `search.rs`; здесь — окно, потоки и доска. Ответ
//! потока, пришедший после нового поиска или смены клиента, отбрасывается (`generation`, как `_lookup` у C#).

mod answered;
mod base;
mod exports;
mod form;
mod line;
mod preview;
mod selection;
mod texts;
mod wire;

use super::attachments::RowKey;
use super::*;
use crate::conditions::{self, Kind};
use crate::diagnostics::{self, Use};
use crate::export::{self, ask::Place};
use crate::intraservice::Ref;
use crate::search::{self, Resolved, Results, SearchFilter, SearchStatus};
use crate::{ChipData, FoundRow, ReadyData, SearchWindow};
use exports::{Pending, remember_folder};
use form::*;
use preview::PREVIEW_DELAY;
use selection::Selection;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use texts::*;

pub(super) use answered::Found;
pub use exports::EXPORT_READ_ONLY;
pub(super) use exports::{open_folder_of, pick_folder};
pub(super) use texts::{Page, TextJob};

/// «+ На доску» на доске только для чтения.
pub const ADD_READ_ONLY: &str = "Доска только для чтения (почему — в шапке доски): добавить на неё заявку нельзя";

/// Очередь ответов потоков этого окна.
type Inbox = Arc<Mutex<Vec<Found>>>;

/// Состояние окна поиска: живёт, пока жива программа (окно только прячется).
#[derive(Default)]
pub(super) struct Finder {
    /// Что выбрано в выпадающих списках по запомненному (`_wanted`): справочник мог не загрузиться или потерять номер, а в окне
    /// тогда «любой» — запомнить такой выбор значило бы стереть номер (`wanted_of`). Остальные члены здесь не читаются.
    wanted: SearchFilter,
    /// На экране быстрый поиск с доски (`_quickMode`): спрятанное окно откроется с `LastSearch` из настроек.
    quick: bool,
    /// Условия идущего поиска (с «не больше» при нём) и начат ли он человеком: удастся — «условия изменены» сверяется с ними
    /// (`IsStale`), а поиск человека уйдёт в `LastSearch` и закончит быстрый (`Remember`).
    searched: Option<(SearchFilter, bool)>,
    /// Папка идущей выгрузки (поле окна к её началу) и что дописать к итогу, когда её запомнили (`RememberFolder`).
    pub(super) export_dir: String,
    folder_note: String,
    /// Был ли клиент Интрасервиса при прошлой смене (`forget_found`): запомненные номера забываются, только если сменили его.
    pub(super) had_client: bool,
    /// Номер поиска: новый поиск, ответ на него и смена клиента его меняют — ответы с прежним номером не нужны.
    generation: u64,
    resolved: Option<Resolved>,
    results: Results,
    busy: bool,
    message: String,
    notes: String,
    /// Условия поменяли после поиска — список ещё по прежним.
    stale: bool,
    /// Поиск ждёт справочник, по которому набрано условие (`by_user`): придёт — начнётся сам. Новый поиск и смена клиента отменяют.
    waiting: Option<bool>,
    /// Порядок списка (`line::SORTS`) — у запроса страниц; выгрузка найденного берёт свой.
    sort: &'static str,
    /// Строка в просмотре. Галочек она не касается: посмотреть заявку — не значит выбрать её (и не значит сбросить выбранные).
    selected: Option<usize>,
    /// Строки с галочками. Действия внизу — над ними, а без галочек — над показанной (`acting`).
    picked: Selection,
    /// Модель строк окна: одна на список — выбор и «+ На доску» правят в ней только изменившиеся строки, «Показать ещё»
    /// дописывает; новый список (`start_over`) — новая модель.
    rows: Rc<VecModel<FoundRow>>,
    /// «Выгрузить выбранные» или «найденные» идёт: её «Остановить» и номер (ответ принимает только своя).
    exporting: bool,
    /// Вопрос перед большой выгрузкой найденного (`Confirm`): заголовок, текст и что начнётся по «Выгрузить».
    asking: Option<(String, String, Pending)>,
    export_stop: Arc<AtomicBool>,
    /// «Остановить» и смена клиента обрывают и копирование: оставшиеся заявки уже не читаются (`_work?.Cancel()`).
    copy_stop: Arc<AtomicBool>,
    export_generation: u64,
    preview_title: String,
    preview_meta: String,
    /// Прочитанная заявка просмотра; не прочиталась — в `text` причина (`preview_failed`).
    preview: Page,
    preview_failed: bool,
    preview_busy: bool,
    preview_generation: u64,
    /// Пауза перед чтением просмотра (`preview_pause`).
    pause: Timer,
    /// Прочитанные заявки по номеру: её «изменена» по строке списка, что прочитано и когда. Просмотр и «Копировать» не читают её
    /// снова, пока она не менялась и текст не старше срока (`_texts`, `CachedText` у C#); новый поиск кэш не трогает, смена
    /// клиента стирает.
    texts: HashMap<i32, (intraservice::Date, Page, Instant)>,
    /// Вложения показанной заявки: строки окна и чьи они (качает их механизм панели — `attachments.rs`).
    files: Rc<VecModel<AttachmentData>>,
    file_keys: Vec<RowKey>,
    /// Фишки условий и готовые поиски: модели правятся, только когда изменились, — иначе кнопки пересоздавались бы под мышью.
    chips: Rc<VecModel<ChipData>>,
    ready: Rc<VecModel<ReadyData>>,
    /// Что в базе знаний по строкам списка (номер заявки → файл) и номер чтения папки: поздний ответ о другом списке не нужен.
    bases: HashMap<i32, Place>,
    base_generation: u64,
    /// «Спросить базу знаний»: идёт и её номер.
    asking_base: bool,
    ask_generation: u64,
    /// Окно и его очередь — чтобы доска (заход автовыгрузки) могла обновить колонку базы и строку о ней.
    handle: Option<(slint::Weak<SearchWindow>, Inbox)>,
    /// В просмотре — удачно прочитанный текст (а не пауза, чтение или ошибка).
    shown: bool,
    /// Сколько ждать перед чтением для просмотра (`PreviewDelay`, 250 мс); None — по умолчанию (`App::use_preview_delay`).
    preview_delay: Option<Duration>,
    /// Сколько показанный текст годится для «Копировать» (`TextTtl` у C#, 3 мин): список мог устареть, а с ним и «изменена»
    /// строки. None — по умолчанию; проверки окна ставят свой (`App::use_text_ttl`).
    text_ttl: Option<Duration>,
    /// Кто я — для роли в тексте (`MeAsync` у C#): прочитан раз для клиента; не прочитался — спросим при следующем тексте.
    pub(super) me: Option<intraservice::User>,
    /// «Копировать»: идёт, номер (смена клиента его меняет — ответ прежнего сервера в буфер не кладём), ход и итог.
    copying: bool,
    copy_generation: u64,
    work_message: String,
    /// Справочник статусов — для «открытых», «закрытых» и выбора одного; читается при первом показе окна (или первым
    /// таким поиском).
    statuses: Option<Vec<intraservice::Status>>,
    /// Справочники окна (`ReadReferencesAsync`): None — ещё не прочитан или не прочитался (следующий показ спросит снова).
    services: Option<Vec<Ref>>,
    /// Сервисы — не весь справочник (назначенные, из заявок): подписи без отступов, вложенные могут не все войти.
    services_partial: bool,
    /// Строки списка сервисов после «— любой —»: `services`, отфильтрованные «частью названия» (плюс выбранный, если скрыт).
    /// Номер строки в окне — номер здесь, а не в `services` (`ServiceChoices` у C#).
    shown_services: Vec<Ref>,
    /// Под полем сервиса: какой это список или почему он пуст.
    service_note: String,
    types: Option<Vec<Ref>>,
    filters: Option<Vec<Ref>>,
    /// Какие справочники не загрузились и почему («статусы», «типы», «сохранённые фильтры») — строка над условиями.
    failures: Vec<(&'static str, String)>,
    /// Справочники читаются — второй раз не спрашивать.
    references: Runs,
    /// Который это клиент: сменили — «кто я» прежнего не нужен.
    client_generation: u64,
}

impl Finder {
    /// Сколько ждать перед чтением для просмотра.
    pub(super) fn preview_pause(&self) -> Duration {
        self.preview_delay.unwrap_or(PREVIEW_DELAY)
    }

    /// Сколько прочитанная заявка годится без нового чтения.
    pub(super) fn text_ttl(&self) -> Duration {
        self.text_ttl.unwrap_or(TEXT_TTL)
    }

    /// Справочники ещё читаются: условие по ним подождёт их (и у быстрого поиска тоже).
    pub(super) fn waits_for(&self, line: &str) -> bool {
        self.references.on() && conditions::waits_for_lists(line, &self.lists())
    }

    /// Пояснение про вложенные сервисы: список сервисов неполный — вошли не все (`children_note`).
    pub(super) fn children_note(&self, f: &SearchFilter) -> Option<String> {
        search::children_note(f, self.services.is_some(), self.services_partial)
    }

    /// Модель строк — по списку: изменившиеся (отмечена / на доске / вид статуса / в базе) правятся на месте, новые дописываются.
    /// Строки списка не убывают: короче он становится только с новой моделью.
    fn sync_rows(&self, on_board: &HashSet<i32>, closed: &crate::rules::ClosedNames) {
        let closed = closed.with_flagged(self.statuses.as_deref().unwrap_or_default());
        let shown = self.rows.row_count();
        for (i, f) in self.results.rows.iter().enumerate() {
            let now = Marks {
                picked: self.picked.contains(i),
                on_board: on_board.contains(&f.id),
                kind: match conditions::kind_of(&f.status, &closed) {
                    Kind::Open => 0,
                    Kind::Waiting => 1,
                    Kind::Closed => 2,
                },
                base: match self.bases.get(&f.id) {
                    None => 0,
                    Some(Place::Present) => 1,
                    Some(Place::Stale) => 2,
                    Some(Place::Missing) => 3,
                    Some(Place::Unknown) => 4,
                },
            };
            if i >= shown {
                self.rows.push(now.on(row_of(f)));
            } else if let Some(row) = self.rows.row_data(i).filter(|r| Marks::of(r) != now) {
                self.rows.set_row_data(i, now.on(row));
            }
        }
    }

    /// Над чем действуют кнопки внизу: отмеченные, а без галочек — показанная.
    fn acting(&self) -> Vec<intraservice::Found> {
        let rows: Vec<usize> = if self.picked.is_empty() { self.selected.into_iter().collect() } else { self.picked.iter().collect() };
        rows.into_iter().filter_map(|i| self.results.rows.get(i).cloned()).collect()
    }

    /// Просмотр пуст: ни заявки, ни ошибки.
    fn clear_preview(&mut self) {
        next(&mut self.preview_generation);
        self.pause.stop();
        self.preview_title.clear();
        self.preview_meta.clear();
        self.preview = Page::default();
        self.preview_failed = false;
        self.preview_busy = false;
        self.shown = false;
        self.file_keys.clear();
    }

    /// Прочитанная заявка — в просмотр.
    fn show_page(&mut self, id: i32, page: Page) {
        self.file_keys = page.files.iter().map(|f| (id, f.id, f.name.clone().unwrap_or_default())).collect();
        self.preview = page;
        self.preview_failed = false;
        self.shown = true;
    }

    /// Не прочиталась: причина вместо заявки.
    fn fail_preview(&mut self, why: String) {
        self.preview = Page { text: why, ..Page::default() };
        self.preview_failed = true;
        self.shown = false;
        self.file_keys.clear();
    }

    /// Список сервисов под текст «части названия»: выбранный сервис остаётся в списке, даже когда под текст не подошёл, —
    /// сразу после «— любой —» (`FillChoices`).
    fn show_services(&mut self, text: &str, chosen: i32) {
        let all = self.services.as_deref().unwrap_or_default();
        let (mut shown, _) = search::filter_services(all, text, self.services_partial);
        if chosen > 0
            && shown.iter().all(|s| s.id != chosen)
            && let Some(kept) = all.iter().find(|s| s.id == chosen)
        {
            shown.insert(0, Ref { path: None, ..kept.clone() }); // без родителей — и без отступа: не «вложен в соседа»
        }
        self.shown_services = shown;
    }

    /// Справочник `name` прочитан (None) или нет (почему) — строка над условиями (`Notes` у C#) следует за этим.
    fn failed(&mut self, name: &'static str, why: Option<String>) {
        self.failures.retain(|(n, _)| *n != name);
        // порядок C# (статусы, типы, сохранённые фильтры) — порядок разбора ответа: каждый не прочитанный спрашивается
        // снова и разбирается заново, так что строка всегда собирается в этом порядке
        if let Some(why) = why {
            self.failures.push((name, why));
        }
    }

    fn reference_notes(&self) -> String {
        if self.failures.is_empty() {
            return String::new();
        }
        let list: Vec<String> = self.failures.iter().map(|(n, why)| format!("{n} ({why})")).collect();
        format!("Не загрузились: {}. Поиск работает и без них.", list.join(", "))
    }

    /// Начать заново: найденное и просмотр забыты, ответы идущих поиска, «ещё» и просмотра — уже не нужны.
    fn start_over(&mut self) {
        next(&mut self.generation);
        self.waiting = None;
        self.clear_preview();
        next(&mut self.base_generation);
        self.bases.clear();
        self.results = Results::default();
        self.resolved = None;
        self.busy = false;
        self.message.clear();
        self.notes.clear();
        self.stale = false;
        self.selected = None;
        self.picked = Selection::default();
        self.rows = Rc::default();
        self.asking = None; // вопрос был о прежнем списке
    }

    /// Условия правят, пока поиск ждёт справочник: он был о прежних — отменён, искать снова — «Найти».
    fn stop_waiting(&mut self) {
        if self.waiting.take().is_some() {
            self.busy = false;
        }
    }

    /// Текст строки из кэша: заявка не менялась (без «изменена» в строке — не доказать) и текст не старше срока.
    pub(super) fn cached(&self, row: &intraservice::Found) -> Option<Page> {
        let ttl = self.text_ttl();
        let (changed, page, at) = self.texts.get(&row.id)?;
        (row.changed.as_ref() == Some(changed) && at.elapsed() < ttl).then(|| page.clone())
    }

    /// Положить заявку в кэш; на 60-й записи кэш стирается целиком (`_texts.Clear()`).
    pub(super) fn cache(&mut self, id: i32, changed: intraservice::Date, page: Page) {
        if self.texts.len() >= MAX_TEXTS {
            self.texts.clear();
        }
        self.texts.insert(id, (changed, page, crate::clock::instant()));
    }
}

/// Что в строке списка меняется, пока список на экране.
#[derive(PartialEq)]
struct Marks {
    picked: bool,
    on_board: bool,
    kind: i32,
    base: i32,
}

impl Marks {
    fn of(r: &FoundRow) -> Marks {
        Marks { picked: r.picked, on_board: r.on_board, kind: r.kind, base: r.base }
    }

    fn on(&self, row: FoundRow) -> FoundRow {
        FoundRow { picked: self.picked, on_board: self.on_board, kind: self.kind, base: self.base, ..row }
    }
}

/// Что спросить у сервера по строке: заявку с этим номером или первую страницу по условиям — всё, что нужно потоку. Одно на окно
/// поиска и быстрый поиск поверх доски (`palette.rs`).
pub(super) struct Query {
    client: Arc<intraservice::Client>,
    filter: SearchFilter,
    number: Option<i32>,
    sort: &'static str,
    statuses: Option<Vec<intraservice::Status>>,
    services: Vec<Ref>,
    closed: crate::rules::ClosedNames,
}

/// Что сервер ответил: заявка по номеру — или прочитанные заодно статусы, условия запросом (или ошибка в них) и первая страница.
pub(super) enum Looked {
    Number(Box<intraservice::Found>),
    Page {
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        resolved: Result<Box<Resolved>, String>,
        page: Option<Result<intraservice::SearchPage, String>>,
    },
}

/// Не загрузился хоть один из спрошенных справочников.
fn references_done(read: &Found) -> work::Done {
    let Found::References { statuses, services, types, filters, .. } = read else { return Ok(()) };
    work::first([
        statuses.as_ref().and_then(|got| got.as_ref().err()),
        services.as_ref().map(|got| &got.error).filter(|e| !e.is_empty()),
        types.as_ref().and_then(|got| got.as_ref().err()),
        filters.as_ref().and_then(|got| got.as_ref().err()),
    ])
}

impl Looked {
    /// Условие, которого сервер не понял, — дело человека, а не сбой: в счёт идёт только страница.
    pub(super) fn done(&self) -> work::Done {
        match self {
            Looked::Number(_) => Ok(()),
            Looked::Page { page, .. } => work::first([page.as_ref().and_then(|page| page.as_ref().err())]),
        }
    }
}

impl Query {
    pub(super) fn of(
        st: &State,
        client: Arc<intraservice::Client>,
        filter: SearchFilter,
        number: Option<i32>,
        sort: &'static str,
    ) -> Query {
        let f = &st.finder;
        let (statuses, services) = (f.statuses.clone(), f.services.clone().unwrap_or_default());
        Query { client, filter, number, sort, statuses, services, closed: st.settings.closed_names() }
    }

    /// В потоке.
    pub(super) fn run(mut self) -> Looked {
        let mut note = None;
        if let Some(n) = self.number {
            match self.client.get_task(n) {
                Ok(task) => return Looked::Number(Box::new(export::row_of(&task))),
                // нет такой заявки или не видна мне — может, это не номер, а число из текста
                Err(e) if matches!(intraservice::errors::http_code(&e), Some(404 | 403)) => {
                    self.filter.words = n.to_string();
                    note = Some(format!("Заявки #{n} нет — ищу это число в словах"));
                }
                Err(e) => return Looked::Page { statuses: None, resolved: Err(e), page: None },
            }
        }
        // «открытые» и «закрытые» без справочника не определить: не читали — читаем (не вышло — пробуем при следующем)
        let read = (self.filter.status != SearchStatus::Any && self.statuses.is_none()).then(|| self.client.get_statuses());
        let statuses = self.statuses.or_else(|| read.as_ref().and_then(|r| r.as_ref().ok().cloned())).unwrap_or_default();
        let resolved = search::resolve(&self.client, &self.filter, &statuses, &self.services, &self.closed).map(|mut r| {
            r.notes.splice(0..0, note);
            Box::new(r)
        });
        let page = resolved.as_ref().ok().map(|r| self.client.find_tasks(&line::sorted(&r.query, self.sort), 1));
        Looked::Page { statuses: read, resolved, page }
    }
}

/// Строка найденного для окна; отметки (`Marks`) ставит `sync_rows`.
fn row_of(f: &intraservice::Found) -> FoundRow {
    FoundRow {
        id: f.id,
        number: format!("#{}", f.id).into(),
        title: f.name.as_str().into(),
        meta: search::meta_of(f).into(),
        status: f.status.as_str().into(),
        changed: f.changed.map_or_else(String::new, |d| d.format("%d.%m.%Y").to_string()).into(),
        ..FoundRow::default()
    }
}

impl App {
    /// Показать окно поиска. С доски (`words`) — слова из поля, остальное по умолчанию, поиск сразу; кнопкой и из трея —
    /// окно как было, а спрятанное после быстрого поиска — с прежними условиями (`ShowSearch`/`OpenAsync(restoreQuick)`).
    pub(super) fn show_search_in(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, words: Option<&str>) {
        diagnostics::used(Use::Finder);
        {
            let mut st = state.borrow_mut();
            // папка выгрузки — из настроек (`KnowledgePath`); правка в окне живёт до выхода, в настройки её кладёт выгрузка
            if s.get_folder().trim().is_empty() {
                s.set_folder(st.settings.knowledge_path(&st.data_dir).to_string_lossy().as_ref().into());
            }
            match words {
                Some(words) => {
                    st.finder.quick = true;
                    restore_form(s, &SearchFilter::quick(words), &mut st.finder); // «не больше» — тоже по умолчанию
                }
                // показанное окно только выходит вперёд; спрятанное человеком после быстрого поиска — с условиями последнего
                // поиска человека (`OpenAsync(restoreQuick: reopened)`)
                None if st.finder.quick && !s.window().is_visible() => {
                    st.finder.quick = false;
                    let last = st.settings.last_search.clone().unwrap_or_else(SearchFilter::usual);
                    restore_form(s, &last, &mut st.finder);
                    st.finder.start_over();
                }
                None => {}
            }
        }
        repaint::come_forward(s);
        s.invoke_focus_words();
        // справочники — в фоне: быстрый поиск их не ждёт (`StartWithAsync`), а окно спросит только недостающие
        App::read_references(s, state, inbox);
        if words.is_some() {
            App::find(s, state, inbox, false);
        } else {
            App::show_finder_in(s, &state.borrow());
            // пока окно было спрятано, автообновление могло выгрузить найденное
            App::read_bases(s, state, inbox);
        }
    }

    /// Справочники окна, которых нет (`EnsureReferencesAsync`): все сразу, каждый своим потоком; ответ — `References`.
    pub(super) fn read_references(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let ready = {
            let mut st = state.borrow_mut();
            let st = &mut *st;
            let f = &mut st.finder;
            let missing = f.statuses.is_none() || f.services.is_none() || f.types.is_none() || f.filters.is_none();
            match (&st.client, missing && !f.references.on()) {
                (Ok(client), true) => {
                    let ask = (f.statuses.is_none(), f.services.is_none(), f.types.is_none(), f.filters.is_none());
                    Some((client.clone(), f.references.start(), ask))
                }
                _ => None,
            }
        };
        let Some((client, run, (statuses, services, types, filters))) = ready else { return };
        const JOB: Job = Job::FindReferences;
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let read = move || {
            let c = &client;
            let read = std::thread::scope(|scope| {
                let statuses = statuses.then(|| work::beside(JOB, scope, || c.get_statuses()));
                let services = services.then(|| work::beside(JOB, scope, || c.get_services()));
                let types = types.then(|| work::beside(JOB, scope, || c.get_task_types()));
                let filters = filters.then(|| work::beside(JOB, scope, || c.get_saved_filters()));
                // поток упал — как отказ сервера: этот справочник не загрузился, окно спросит его снова
                let fell = || "поток чтения упал".to_string();
                Found::References {
                    run,
                    statuses: statuses.map(|h| h.join().unwrap_or_else(|_| Err(fell()))),
                    services: services.map(|h| h.join().unwrap_or_else(|_| intraservice::Services { error: fell(), ..Default::default() })),
                    types: types.map(|h| h.join().unwrap_or_else(|_| Err(fell()))),
                    filters: filters.map(|h| h.join().unwrap_or_else(|_| Err(fell()))),
                }
            });
            let done = references_done(&read);
            tell(read);
            done
        };
        work(JOB, read, move |why| {
            fell(Found::References {
                run,
                statuses: statuses.then(|| Err(why.clone())),
                services: services.then(|| intraservice::Services { error: why.clone(), ..Default::default() }),
                types: types.then(|| Err(why.clone())),
                filters: filters.then(|| Err(why.clone())),
            })
        });
    }

    /// «Найти» (`Search`): условия из строки — в фишки, условия → запрос → первая страница, в потоке; в строке один номер — сразу
    /// заявка. `by_user` — поиск человека: удастся — его условия станут последними (`last`), быстрый поиск кончится.
    fn find(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, by_user: bool) {
        let number = conditions::number_of(&s.get_words(), &state.borrow().parser);
        // первый Enter с доски приходит раньше справочников: «сервис: печать» без них не понять — подождать, а не отказать
        if number.is_none() && App::waits(s, &state.borrow().finder) {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            f.start_over();
            f.waiting = Some(by_user);
            f.busy = true;
            drop(st);
            return App::show_finder_in(s, &state.borrow());
        }
        // отдельной строкой: в `match` состояние осталось бы занятым на всю ветку ошибки
        let typed = App::take_typed(s, &mut state.borrow_mut().finder, number.is_some());
        let filter = match typed {
            Ok(filter) => filter,
            Err(why) => {
                // условия строки не понятны: не ищем «примерно», прежний список остаётся — он всё ещё верен своим условиям
                let mut st = state.borrow_mut();
                let f = &mut st.finder;
                next(&mut f.generation);
                f.waiting = None;
                f.busy = false;
                f.message = why;
                f.stale = true;
                drop(st);
                return App::show_finder_state(s, &state.borrow());
            }
        };
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            st.finder.start_over();
            st.finder.sort = line::sort_of(s.get_sort_index());
            st.finder.searched = Some((filter.clone(), by_user));
            match st.client.clone() {
                Ok(client) => {
                    st.finder.busy = true;
                    st.finder.message.clear();
                    Some((Query::of(st, client, filter, number, st.finder.sort), st.finder.generation))
                }
                Err(why) => {
                    st.finder.busy = false;
                    st.finder.message = why;
                    None
                }
            }
        };
        App::show_finder_in(s, &state.borrow());
        let Some((query, generation)) = ready else { return };
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let look = move || {
            let looked = query.run();
            let done = looked.done();
            tell(match looked {
                Looked::Number(row) => Found::Number { generation, row },
                Looked::Page { statuses, resolved, page } => Found::Page { generation, statuses, resolved: Some(resolved), page },
            });
            done
        };
        work(Job::Find, look, move |why| fell(Found::Page { generation, statuses: None, resolved: Some(Err(why)), page: None }));
    }

    /// «Показать ещё» (`ShowMore`): следующая страница того же запроса.
    fn more(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let (client, query, page, generation) = {
            let mut st = state.borrow_mut();
            let st = &mut *st;
            let f = &mut st.finder;
            let (Ok(client), Some(r)) = (st.client.clone(), f.resolved.as_ref()) else { return };
            if f.busy || !f.results.has_more {
                return;
            }
            // номер свой: прежний израсходовал ответ (`taken`)
            f.busy = true;
            (client, line::sorted(&r.query, f.sort), f.results.pages + 1, f.generation)
        };
        App::show_finder_state(s, &state.borrow());
        let tell = answers(inbox, s);
        let answer = move |page| tell(Found::Page { generation, statuses: None, resolved: None, page: Some(page) });
        work::ask(Job::FindMore, move || client.find_tasks(&query, page), answer);
    }

    /// Щелчок по строке: показать её; Ctrl и Shift — ещё и галочки (`Selection::choose`). Галочку сняли Ctrl — в просмотре
    /// последняя из отмеченных; не осталось ни одной — просмотр пуст.
    fn pick(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, index: usize, ctrl: bool, shift: bool) {
        let shown = {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            if index >= f.results.rows.len() {
                return;
            }
            f.picked.choose(index, ctrl, shift, f.selected)
        };
        App::show_finder_in(s, &state.borrow());
        match shown {
            // та же строка уже в просмотре (текст есть или читается) — не перечитывать; не прочиталась — читать снова
            Some(i) if App::shows(&state.borrow().finder, i) => {}
            Some(i) => App::preview(s, state, inbox, i),
            None => {
                {
                    let mut st = state.borrow_mut();
                    st.finder.selected = None;
                    st.finder.clear_preview();
                }
                App::show_finder_state(s, &state.borrow());
            }
        }
    }

    /// Галочка строки, всех строк (шапка таблицы) или ни одной («Снять выбор»): просмотр не меняется.
    fn tick_rows(s: &SearchWindow, state: &Rc<RefCell<State>>, rule: impl FnOnce(&mut Selection, usize)) {
        {
            let mut st = state.borrow_mut();
            let n = st.finder.results.rows.len();
            rule(&mut st.finder.picked, n);
        }
        App::show_finder_in(s, &state.borrow());
    }

    /// Клавиша списка: стрелки, Home/End — показать строку, с Shift — ещё и отметить подряд от якоря; без показанной ↓ и ↑ идут на
    /// первую; на краю ↓ и ↑ ничего не меняют. Пробел — галочка показанной, Ctrl+A — все галочки. Сдвиг с Shift без якоря ставит
    /// его сам: показанная строка, а её нет — цель. Список подводится к показанной строке (`ScrollIntoView` у C#).
    fn list_key(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, key: &str, shift: bool) {
        let (n, selected) = (state.borrow().finder.results.rows.len(), state.borrow().finder.selected);
        if n == 0 {
            return;
        }
        match (key, selected) {
            ("all", _) => return App::tick_rows(s, state, |p, n| p.add_all(n)),
            ("space", Some(i)) => return App::tick_rows(s, state, |p, _| p.tick(i, false)),
            _ => {}
        }
        let target = {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            let target = match (key, selected) {
                ("home", _) => 0,
                ("end", _) => n - 1,
                ("down" | "up", None) => 0,
                ("down", Some(i)) if i + 1 >= n => return,
                ("up", Some(0)) => return,
                ("down", Some(i)) => i + 1,
                ("up", Some(i)) => i - 1,
                _ => return,
            };
            if shift {
                f.picked.anchor.get_or_insert(selected.unwrap_or(target));
            }
            target
        };
        App::pick(s, state, inbox, target, false, shift);
        // строки одной высоты: нужная — на `target` строк ниже верха; уже на виду — список не двигается, иначе ближайший край
        let (all, visible) = (s.get_list_viewport_height(), s.get_list_visible_height());
        let rows = state.borrow().finder.results.rows.len();
        if rows == 0 {
            return;
        }
        let row = all / rows as f32;
        let (top, offset) = (target as f32 * row, -s.get_list_viewport_y());
        let offset = if top < offset { top } else { offset.max(top + row - visible) };
        s.set_list_viewport_y(-offset.clamp(0.0, (all - visible).max(0.0)));
    }

    /// Строка `i` в просмотре и её текст показан или читается.
    fn shows(f: &Finder, i: usize) -> bool {
        f.selected == Some(i) && (f.shown || f.preview_busy)
    }

    /// Состояние — в окно. Модель строк окну отдаётся один раз на список, дальше её правят на месте.
    fn show_finder_in(s: &SearchWindow, st: &State) {
        let model = ModelRc::from(st.finder.rows.clone());
        if s.get_rows() != model {
            s.set_rows(model);
        }
        st.finder.sync_rows(&st.board.numbers(), &st.settings.closed_names());
        App::show_finder_state(s, st);
    }

    /// Всё, кроме строк: правка условия, выбор строки, просмотр не пересоздают до тысячи строк списка.
    fn show_finder_state(s: &SearchWindow, st: &State) {
        let f = &st.finder;
        s.set_selected(f.selected.map_or(-1, |i| i as i32));
        s.set_busy(f.busy);
        s.set_message(f.message.as_str().into());
        s.set_notes(f.notes.as_str().into());
        s.set_warning(f.results.warning.as_str().into());
        s.set_stale(f.stale && !f.results.rows.is_empty());
        s.set_has_more(f.results.has_more);
        s.set_writable(st.store.is_some());
        App::show_line(s, st);
        App::show_preview(s, st);
        App::show_base_line(s, st);
        let acting = f.acting();
        let free = !f.copying && !f.exporting;
        s.set_ticked(f.picked.len() as i32);
        let label = match (f.picked.len(), acting.first()) {
            (0, Some(row)) => format!("#{}", row.id),
            (0, None) => String::new(),
            (n, _) => format!("Выбрано: {}", search::thousands(n as i32)),
        };
        s.set_picked_label(label.into());
        s.set_can_copy(!acting.is_empty() && free);
        s.set_can_export(!acting.is_empty() && free);
        let on_board = st.board.numbers();
        s.set_can_add(st.store.is_some() && acting.iter().any(|r| !on_board.contains(&r.id)));
        s.set_working(!free);
        s.set_found_label(search::found_label(f.results.total, &s.get_limit()).into());
        s.set_can_export_found(App::can_export_found(f));
        let (title, text) = f.asking.as_ref().map_or((String::new(), String::new()), |(t, x, _)| (t.clone(), x.clone()));
        s.set_asking(f.asking.is_some());
        s.set_ask_title(title.into());
        s.set_ask_text(text.into());
        s.set_work_message(f.work_message.as_str().into());
    }
}

/// Как поток отвечает окну поиска.
fn answers(inbox: &Inbox, s: &SearchWindow) -> impl Fn(Found) + Clone + Send + Sync + use<> {
    work::teller(inbox, s, |s| s.invoke_deliver())
}

impl App {
    /// «+ На доску» (`MainViewModel.AddKnown`): номер, ссылка и название известны — без разбора текста; карточка наверху
    /// «Входящих», выбрана, читается из Интрасервиса (⟳). Уже на доске — ничего; доска только для чтения — сказано.
    fn add_found(
        s: &SearchWindow,
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        i: usize,
    ) {
        let key = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Some(f) = st.finder.results.rows.get(i) else { return };
            if st.store.is_none() {
                st.finder.message = ADD_READ_ONLY.into();
                drop(guard);
                return App::show_finder_in(s, &state.borrow());
            }
            if st.board.numbers().contains(&f.id) {
                // попала на доску другим путём — строка просто покажет «на доске»
                drop(guard);
                return App::show_finder_in(s, &state.borrow());
            }
            let f = f.clone();
            App::put_on_board(st, &f)
        };
        App::show_added(w, state, inbox, timer, &key);
        App::show_finder_in(s, &state.borrow());
    }

    /// Найденная заявка — карточкой наверху «Входящих»; ответ — её ключ.
    pub(super) fn put_on_board(st: &mut State, f: &intraservice::Found) -> String {
        let mut t = Ticket::new(now());
        t.priority = Priority::Mid;
        t.intraservice_id = Some(f.id);
        t.url = st.settings.ticket_url(f.id);
        // пустое название разбор списка уже заменил на «Заявка #N»
        t.title = f.name.clone();
        let key = t.id.clone();
        st.board.insert(t);
        App::allow_on_sync(st, &[f.id]); // вернули руками удалённую — автообновление снова её ведёт
        key
    }

    /// «На доску» у отмеченных (или показанной): одна — как «+ На доску» (выбрана и открыта), несколько — карточками в порядке
    /// выбора, доска стоит, как стояла; уже бывшие не повторяются. Читаются из Интрасервиса одна за другой.
    fn add_picked(s: &SearchWindow, w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>) {
        let keys = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let rows = st.finder.acting();
            if st.store.is_none() {
                st.finder.work_message = ADD_READ_ONLY.into();
                drop(guard);
                return App::show_finder_state(s, &state.borrow());
            }
            let on_board = st.board.numbers();
            let new: Vec<_> = rows.iter().filter(|f| !on_board.contains(&f.id)).cloned().collect();
            if let ([one], 1) = (&new[..], rows.len()) {
                let index = st.finder.results.rows.iter().position(|f| f.id == one.id);
                drop(guard);
                return index.map_or((), |i| App::add_found(s, w, state, inbox, timer, i));
            }
            let already = rows.len() - new.len();
            let inbox = st.settings.columns().within(Status::Inbox, "во «Входящие»");
            st.finder.work_message = match (new.len(), already) {
                (0, _) => "Все отмеченные уже на доске".to_string(),
                (n, 0) => format!("На доску, {inbox}: {n}"),
                (n, was) => format!("На доску, {inbox}: {n}; уже были там: {was}"),
            };
            // новая карточка встаёт наверх — с последней, чтобы первая отмеченная и оказалась первой
            let mut keys: Vec<String> = new.iter().rev().map(|f| App::put_on_board(st, f)).collect();
            keys.reverse();
            keys
        };
        App::changed_all(w, state, timer, Scope::Board, &keys);
        App::sync_new(w, state, inbox, &keys);
        App::show_finder_in(s, &state.borrow());
    }

    /// «Открыть на доске»: карточка показанной заявки — выбрана, панель открыта, окно доски впереди.
    fn open_on_board(w: &MainWindow, state: &Rc<RefCell<State>>) {
        let key = {
            let st = state.borrow();
            let f = &st.finder;
            let id = f.selected.and_then(|i| f.results.rows.get(i)).map(|r| r.id);
            st.board.all().find(|t| id.is_some() && t.intraservice_id == id).map(|t| t.id.clone())
        };
        let Some(key) = key else { return };
        w.invoke_select(key.as_str().into());
        w.set_reveal(true); // она может быть за краем колонки
        show_board(w, true);
    }

    /// Вложение показанной заявки по номеру строки.
    fn file_key(st: &State, i: i32) -> Option<RowKey> {
        st.finder.file_keys.get(usize::try_from(i).ok()?).cloned()
    }

    /// Сколько текст из просмотра годится для «Копировать» без нового чтения (`TextTtl` у C#; проверки окна — свой срок).
    pub fn use_text_ttl(&self, ttl: Duration) {
        self.state.borrow_mut().finder.text_ttl = Some(ttl);
    }

    /// Сколько быстрый поиск ждёт после последней буквы, прежде чем спросить сервер (400 мс; проверки окна — свой срок).
    pub fn use_palette_pause(&self, pause: Duration) {
        self.state.borrow_mut().palette.pause = Some(pause);
    }

    /// Сколько ждать перед чтением заявки для просмотра, пока выбор не сменили (`PreviewDelay` у C#, 250 мс; проверки окна — свой срок).
    pub fn use_preview_delay(&self, delay: Duration) {
        self.state.borrow_mut().finder.preview_delay = Some(delay);
    }

    /// Другой клиент Интрасервиса: идущие поиск и просмотр — уже не про этот сервер, найденное и справочник забываются.
    pub(super) fn forget_found(&self, ids_too: bool) {
        {
            let mut st = self.state.borrow_mut();
            let has_client = st.client.is_ok();
            let f = &mut st.finder;
            f.start_over();
            f.texts.clear(); // тексты прежнего сервера (`_texts.Clear()` у C#)
            next(&mut f.ask_generation); // и запрос агенту — о прежней заявке
            f.asking_base = false;
            // выгрузка шла со старого сервера — останавливается, итог скажет, что успели (`_work?.Cancel()` у C#)
            if f.exporting {
                f.export_stop.store(true, Ordering::SeqCst);
            }
            // копирование шло со старого сервера — его текст в буфер не кладём и дальше не читаем (`_work?.Cancel()` у C#)
            f.copy_stop.store(true, Ordering::SeqCst);
            if f.copying {
                f.work_message = "Остановлено, в буфер ничего не положено.".into();
            }
            f.copying = false;
            next(&mut f.copy_generation);
            f.me = None;
            next(&mut f.client_generation);
            f.references.forget();
            f.statuses = None;
            f.services = None;
            f.services_partial = false;
            f.shown_services.clear();
            f.service_note.clear();
            f.types = None;
            f.filters = None;
            f.failures.clear();
            // номера прежнего сервера в запомненных условиях — у другого сервера под ними другое (`ApplySettings` у C#)
            // `ids_too`: настройки применены и учётная запись сменилась (`apply_settings`) или шов проверок заменил работающего клиента
            f.had_client = has_client;
            if ids_too {
                search::forget_account_ids(&mut f.wanted);
                if let Some(last) = &mut st.settings.last_search {
                    search::forget_account_ids(last);
                }
                // свои поиски — тоже: без номеров они шире, но фишки это показывают
                for own in &mut st.settings.search_presets {
                    search::forget_account_ids(&mut own.filter);
                }
            }
        }
        let st = self.state.borrow();
        let wanted = form_of(&self.finder, &st.finder);
        show_choices(&self.finder, &st.finder);
        set_form(&self.finder, &wanted, &st.finder);
        drop(st);
        self.desk().forget();
        let st = self.state.borrow();
        // просмотр и вопрос сейчас уйдут, фокус мог стоять в них — окно перестало бы слышать клавиши
        if self.finder.window().is_visible() {
            self.finder.invoke_focus_words();
        }
        App::show_finder_in(&self.finder, &st);
    }
}
