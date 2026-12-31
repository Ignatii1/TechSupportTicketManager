//! Окно «Поиск в Интрасервисе» (`SearchWindow.xaml(.cs)` + `SearchViewModel`): условия → запрос (`search::resolve`) →
//! страницы списка → просмотр выбранной → «+ На доску». Правила — в `search.rs`; здесь — окно, потоки и доска. Ответ
//! потока, пришедший после нового поиска или смены клиента, отбрасывается (`generation`, как `_lookup` у C#).

mod base;
mod line;

use super::attachments::RowKey;
use super::*;
use crate::conditions::{self, Kind};
use crate::export::{self, ask::Place};
use crate::intraservice::Ref;
use crate::search::{self, Resolved, Results, SearchFilter, SearchStatus};
use crate::{ChipData, FoundRow, ReadyData, SearchWindow};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// «+ На доску» на доске только для чтения.
pub const ADD_READ_ONLY: &str = "Доска только для чтения (почему — в шапке доски): добавить на неё заявку нельзя";

/// Что выгружать: выбранные строки или всё найденное по условиям последнего поиска (предел; сколько найдено — для итога).
enum Work {
    Rows(Vec<intraservice::Found>),
    Found { query: Box<intraservice::query::TaskQuery>, limit: i32, found: i32 },
}

/// Выгрузка найденного, что ждёт ответа на вопрос: запрос, предел, найдено, папка.
#[derive(Clone)]
struct Pending {
    query: intraservice::query::TaskQuery,
    limit: i32,
    found: i32,
    dir: String,
}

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
    /// Номер поиска: новый поиск, «ещё» и смена клиента его меняют — ответы с прежним номером не нужны.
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

/// Прочитанная заявка: текст, каким его увидит агент, и она же для человека — описание, переписка, вложения.
#[derive(Clone, Default)]
pub(super) struct Page {
    text: String,
    pub(super) description: String,
    pub(super) comments: Vec<crate::conversation::Row>,
    files: Vec<intraservice::TaskFile>,
}

/// Галочки списка: порядок — для «Копировать» и «В базу знаний», множество — чтобы строка отвечала «отмечена ли я» сразу, а не
/// обходом всех отмеченных.
#[derive(Default)]
struct Selection {
    order: Vec<usize>,
    set: HashSet<usize>,
    /// От какой строки Shift отмечает подряд: последняя, по которой щёлкнули без Shift.
    anchor: Option<usize>,
    /// Что добавил последний Shift: следующий от того же якоря это заменяет (диапазон можно и сузить), остальные галочки целы.
    span: Vec<usize>,
}

impl Selection {
    /// Щелчок по строке `index`, в просмотре — `shown`: без клавиш — только показать, галочки целы; Ctrl — добавить или убрать
    /// (первый — вместе с показанной: в Проводнике выбор начинается с неё), Shift — подряд от якоря, Ctrl+Shift — вдобавок к
    /// прежнему диапазону. Ответ — строка для просмотра; галочку сняли — последняя из отмеченных; None — их не осталось.
    fn choose(&mut self, index: usize, ctrl: bool, shift: bool, shown: Option<usize>) -> Option<usize> {
        if shift {
            if !ctrl {
                for i in std::mem::take(&mut self.span) {
                    self.remove(i);
                }
            }
            self.add_range(index);
            return Some(index);
        }
        self.start_at(index);
        if !ctrl {
            return Some(index);
        }
        if self.order.is_empty()
            && let Some(shown) = shown.filter(|&i| i != index)
        {
            self.add(shown);
        }
        if self.remove(index) {
            self.order.last().copied()
        } else {
            self.add(index);
            Some(index)
        }
    }

    /// Галочка строки щелчком по ней (или пробелом): своя, просмотра не касается; с Shift — все от якоря до неё.
    fn tick(&mut self, index: usize, shift: bool) {
        if shift {
            self.add_range(index);
        } else if !self.remove(index) {
            self.add(index);
        }
        self.start_at(index);
    }

    /// Галочка шапки: все из `n` строк, а отмечены все — ни одной.
    fn tick_all(&mut self, n: usize) {
        if self.len() == n {
            *self = Selection::default();
        } else {
            self.add_all(n);
        }
    }

    fn add_all(&mut self, n: usize) {
        (0..n).for_each(|i| {
            self.add(i);
        });
        self.span.clear();
    }

    fn start_at(&mut self, index: usize) {
        self.anchor = Some(index);
        self.span.clear();
    }

    /// Подряд от якоря (нет его — одна строка) до `index`; запоминает, что добавил.
    fn add_range(&mut self, index: usize) {
        let from = self.anchor.unwrap_or(index);
        for i in from.min(index)..=from.max(index) {
            if self.add(i) {
                self.span.push(i);
            }
        }
    }

    fn add(&mut self, i: usize) -> bool {
        let new = self.set.insert(i);
        if new {
            self.order.push(i);
        }
        new
    }

    fn remove(&mut self, i: usize) -> bool {
        let was = self.set.remove(&i);
        if was {
            self.order.retain(|&x| x != i);
        }
        was
    }

    fn contains(&self, i: usize) -> bool {
        self.set.contains(&i)
    }

    fn len(&self) -> usize {
        self.order.len()
    }

    fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Отмеченные в порядке выбора.
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.order.iter().copied()
    }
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

/// Заявка, прочитанная «Копировать»: номер, «изменена» и она сама — в кэш просмотра.
type CachedRead = (i32, intraservice::Date, Page);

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

/// Больше заявок в буфер не кладём (`MaxCopy`): в чат больше не поместится.
const MAX_COPY: usize = 30;

/// Доска только для чтения — программа ничего не пишет, и файлы базы знаний тоже.
pub const EXPORT_READ_ONLY: &str =
    "Доска только для чтения: выгрузка в файлы — только когда доска своя (пока её держит другая копия программы, ничего не пишется).";

/// Итог «Копировать» (`Copy` у C#): сколько заявок легло и сколько знаков (`Length` — в UTF-16), не прочитавшиеся —
/// сколько и первая; не легло ни одной — «Ничего не скопировано»; буфер занят — нажать ещё раз.
fn summary(put: bool, texts: &[String], errors: &[String]) -> String {
    let failed = errors.first().map_or(String::new(), |first| format!("\nНе прочитались: {}. Первая ошибка — {first}", errors.len()));
    if texts.is_empty() {
        return format!("Ничего не скопировано.{failed}");
    }
    if !put {
        return "Буфер обмена занят другой программой — нажмите «Копировать» ещё раз.".into();
    }
    let chars = texts.iter().map(|t| t.encode_utf16().count()).sum::<usize>() + 2 * (texts.len() - 1);
    let (n, chars) = (i32::try_from(texts.len()).unwrap_or(i32::MAX), i32::try_from(chars).unwrap_or(i32::MAX));
    format!("В буфере обмена — заявок: {}, {} символов. Вставьте в чат.{failed}", search::thousands(n), search::thousands(chars))
}

/// Тексты — в буфер обмена одним куском, через пустую строку, и итог — в окно. Запись идёт без занятого состояния:
/// писатель (буфер Windows с повторами или подмена в проверках) не держит окно и может к нему обратиться.
fn put_and_tell(state: &Rc<RefCell<State>>, texts: &[String], errors: &[String]) {
    let clipboard = state.borrow().clipboard.clone();
    let put = !texts.is_empty() && clipboard(&texts.join("\n\n"));
    state.borrow_mut().finder.work_message = summary(put, texts, errors);
}

/// Сколько показанный текст годится для «Копировать» (`TextTtl` у C#): дольше — список мог устареть вместе с «изменена».
const TEXT_TTL: Duration = Duration::from_secs(180);

/// Пауза перед чтением для просмотра (`PreviewDelay` у C#) и сколько текстов держит кэш (`_texts.Count >= 60`).
const PREVIEW_DELAY: Duration = Duration::from_millis(250);
const MAX_TEXTS: usize = 60;

/// Текст заявки для агента — что нужно потоку (`TextOfAsync` и `ContextAsync` у C#): клиент, строка, ссылка, закрытые
/// названия из настроек и «я», если уже знаем.
pub(super) struct TextJob {
    client: Arc<intraservice::Client>,
    row: intraservice::Found,
    /// У строки — только номер (карточка доски): всё остальное — из прочитанной карточки.
    bare: bool,
    url: String,
    closed: crate::rules::ClosedNames,
    me: Option<intraservice::User>,
}

impl TextJob {
    pub(super) fn of(st: &State, client: Arc<intraservice::Client>, row: intraservice::Found) -> TextJob {
        TextJob {
            url: st.settings.ticket_url(row.id),
            closed: st.settings.closed_names(),
            me: st.finder.me.clone(),
            client,
            row,
            bare: false,
        }
    }

    /// Заявка карточки доски: строки списка у неё нет.
    pub(super) fn of_number(st: &State, client: Arc<intraservice::Client>, id: i32) -> TextJob {
        TextJob { bare: true, ..TextJob::of(st, client, intraservice::Found { id, ..Default::default() }) }
    }

    /// В потоке: «я» не знаем — спросить (не вышло — текст без роли, не ошибка), потом текст.
    pub(super) fn run(self) -> (Option<intraservice::User>, Result<Page, String>) {
        let me = self.me.clone().or_else(|| self.client.get_current_user().ok());
        let page = self.page(&me);
        (me, page)
    }

    /// Заявка при уже известном «я» (пачка заявок спрашивает «кто я» один раз): карточка и вся история — одним чтением и для
    /// агента, и для человека.
    fn page(&self, me: &Option<intraservice::User>) -> Result<Page, String> {
        let context = export::Context { me: me.clone(), closed: self.closed.clone(), attachments: export::AttachmentScope::None };
        let task = self.client.get_task(self.row.id)?;
        let (events, truncated) = self.client.read_lifetime(self.row.id, export::MAX_LIFETIME_PAGES)?;
        let full = if self.bare { export::row_of(&task) } else { export::with_details(&self.row, &task) };
        Ok(Page {
            text: export::format(&full, &events, &self.url, &crate::board::now(), truncated, &context),
            description: full.description.unwrap_or_default().trim().to_string(),
            comments: crate::conversation::to_rows(&events),
            files: full.extra.and_then(|x| x.files).unwrap_or_default(),
        })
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

/// Ответ потока окна поиска.
pub(super) enum Found {
    /// Справочники, которых не было (None — не спрашивали): статусы, сервисы, типы, сохранённые фильтры.
    References {
        run: u64,
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        services: Option<intraservice::Services>,
        types: Option<Result<Vec<Ref>, String>>,
        filters: Option<Result<Vec<Ref>, String>>,
    },
    /// Поиск: справочник (если читали), условия → запрос или ошибка, первая страница. «Ещё»: только страница.
    Page {
        generation: u64,
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        resolved: Option<Result<Box<Resolved>, String>>,
        page: Option<Result<intraservice::SearchPage, String>>,
    },
    /// Заявка по номеру из строки: она одна и есть список.
    Number { generation: u64, row: Box<intraservice::Found> },
    /// Что в базе знаний по строкам списка — или почему не узнать.
    Bases { generation: u64, places: Result<HashMap<i32, Place>, String> },
    /// «Спросить базу знаний»: запрос агенту и счётчик буфера в миг нажатия.
    Asked { generation: u64, clipboard: u32, answer: ask::Answer },
    /// Просмотр выбранной: «я» (если спрашивали) и она сама — или почему её нет.
    Preview {
        generation: u64,
        id: i32,
        changed: Option<intraservice::Date>,
        me: Option<intraservice::User>,
        page: Box<Result<Page, String>>,
    },
    /// «Копировать»: «я» и текст выбранной заявки — или почему его нет.
    Copied { generation: u64, me: Option<intraservice::User>, texts: Vec<String>, read: Vec<CachedRead>, errors: Vec<String> },
    /// «Копировать»: готово столько из стольких.
    Copying { generation: u64, done: usize, total: usize },
    /// «Выгрузить выбранные»: строка хода и итог (или почему не начата).
    Exporting { generation: u64, line: String },
    /// `client` — номер клиента (`client_generation`) на старте: «кто я» прежнего сервера новому не нужен.
    Exported { generation: u64, client: u64, me: Option<intraservice::User>, summary: String, failed: bool },
    /// Выгрузка пошла — первая заявка легла в папку (`Options::started`): папку пора запомнить.
    Started { generation: u64 },
}

/// Справочник, если он прочитан; нет — пустой.
fn list(l: &Option<Vec<Ref>>) -> &[Ref] {
    l.as_deref().unwrap_or_default()
}

/// Строка списка (после «любой») с этим номером; нет номера или такого в списке — 0, «любой».
fn place(list: &[Ref], id: i32) -> i32 {
    list.iter().position(|r| r.id == id && id > 0).map_or(0, |i| i as i32 + 1)
}

/// Строка списка статусов окна для этих условий (чего нет в справочнике — «любой»).
fn status_index(f: &Finder, filter: &SearchFilter) -> i32 {
    match filter.status {
        SearchStatus::Any => 0,
        SearchStatus::Closed => 1,
        SearchStatus::Open => 2,
        SearchStatus::One => f.statuses.as_ref().and_then(|l| l.iter().position(|s| s.id == filter.status_id)).map_or(0, |i| i as i32 + 3),
    }
}

/// Условия поиска (`_wanted`) — по ним ищут, их показывают фишки и их запоминают: выбор в списках, который человек не трогал с
/// тех пор, как окно показало запомненное, остаётся запомненным — справочник ещё не загрузился или в нём нет номера, и в списке
/// «любой»; тронул — то, что выбрано. Искать по одному видимому нельзя: свой поиск по сервису, нажатый, пока сервисы читаются,
/// молча искал бы по всем (1.2.0).
fn wanted_of(w: &SearchWindow, f: &Finder) -> SearchFilter {
    let mut now = form_of(w, f);
    let was = &f.wanted;
    if w.get_status_index() == status_index(f, was) {
        (now.status, now.status_id) = (was.status, was.status_id);
    }
    if w.get_service_index() == place(&f.shown_services, was.service_id) {
        now.service_id = was.service_id;
    }
    if w.get_type_index() == place(list(&f.types), was.type_id) {
        now.type_id = was.type_id;
    }
    if w.get_filter_index() == place(list(&f.filters), was.saved_filter_id) {
        now.saved_filter_id = was.saved_filter_id;
    }
    now
}

/// Условия из окна; выбор в списках — номерами справочников (`Finder`).
fn form_of(w: &SearchWindow, f: &Finder) -> SearchFilter {
    let pick = |list: &[Ref], index: i32| -> i32 { usize::try_from(index - 1).ok().and_then(|i| list.get(i)).map_or(0, |r| r.id) };
    let (status, status_id) = match w.get_status_index() {
        1 => (SearchStatus::Closed, 0),
        2 => (SearchStatus::Open, 0),
        i => match usize::try_from(i - 3).ok().and_then(|i| f.statuses.as_ref()?.get(i)) {
            Some(s) => (SearchStatus::One, s.id),
            None => (SearchStatus::Any, 0),
        },
    };
    SearchFilter {
        words: w.get_words().into(),
        mine: w.get_mine(),
        executor: w.get_executor().into(),
        creator: w.get_creator().into(),
        observer_mine: w.get_observer_mine(),
        observer: w.get_observer().into(),
        status,
        status_id,
        service_id: pick(&f.shown_services, w.get_service_index()),
        with_children: w.get_with_children(),
        type_id: pick(list(&f.types), w.get_type_index()),
        created_from: w.get_created_from().into(),
        created_to: w.get_created_to().into(),
        changed_from: w.get_changed_from().into(),
        changed_to: w.get_changed_to().into(),
        closed_from: w.get_closed_from().into(),
        closed_to: w.get_closed_to().into(),
        saved_filter_id: pick(list(&f.filters), w.get_filter_index()),
        include_archived: w.get_archived(),
        limit: search::limit_of(&w.get_limit()),
    }
}

/// Условия — в окно; чего нет в списке (не загрузился, нет такого) — «любой» (`SelectWanted`).
fn set_form(w: &SearchWindow, filter: &SearchFilter, f: &Finder) {
    w.set_words(filter.words.as_str().into());
    w.set_mine(filter.mine);
    w.set_executor(filter.executor.as_str().into());
    w.set_creator(filter.creator.as_str().into());
    w.set_observer_mine(filter.observer_mine);
    w.set_observer(filter.observer.as_str().into());
    w.set_status_index(status_index(f, filter));
    w.set_service_index(place(&f.shown_services, filter.service_id));
    w.set_with_children(filter.with_children);
    w.set_type_index(place(list(&f.types), filter.type_id));
    w.set_filter_index(place(list(&f.filters), filter.saved_filter_id));
    w.set_created_from(filter.created_from.as_str().into());
    w.set_created_to(filter.created_to.as_str().into());
    w.set_changed_from(filter.changed_from.as_str().into());
    w.set_changed_to(filter.changed_to.as_str().into());
    w.set_closed_from(filter.closed_from.as_str().into());
    w.set_closed_to(filter.closed_to.as_str().into());
    w.set_archived(filter.include_archived);
}

/// Условия — в окно вместе со списком сервисов: условие, скрытое набранным текстом, остаётся в списке сразу после
/// «— любой —» (`_wanted` → `FillChoices`), а не сужается молча до «любой».
fn apply_form(w: &SearchWindow, filter: &SearchFilter, f: &mut Finder) {
    f.show_services(&w.get_service_search(), filter.service_id);
    show_choices(w, f);
    set_form(w, filter, f);
    f.wanted = filter.clone();
}

/// Форма целиком, с «Не больше, заявок» (`FillForm`): запомненные условия при запуске и после быстрого поиска, условия быстрого.
fn restore_form(w: &SearchWindow, filter: &SearchFilter, f: &mut Finder) {
    apply_form(w, filter, f);
    w.set_limit(filter.limit.to_string().into());
}

/// Списки выбора из справочников (`FillChoices`): непрочитанные — только «любой» / «нет».
fn show_choices(w: &SearchWindow, f: &Finder) {
    let model = |items: Vec<String>| ModelRc::new(VecModel::from(items.into_iter().map(SharedString::from).collect::<Vec<_>>()));
    let mut statuses: Vec<String> = ["Любой", "Закрытые", "Открытые"].map(String::from).to_vec();
    statuses.extend(f.statuses.iter().flatten().map(|s| s.name.clone()));
    w.set_status_choices(model(statuses));
    let mut services = vec!["— любой —".to_string()];
    // неполный список: родителя в нём может не быть — без отступов, иначе вложенный выглядел бы вложенным в соседа
    services.extend(
        f.shown_services
            .iter()
            .map(|s| if f.services_partial { search::service_label(&Ref { path: None, ..s.clone() }) } else { search::service_label(s) }),
    );
    w.set_service_choices(model(services));
    let mut types = vec!["— любой —".to_string()];
    types.extend(f.types.iter().flatten().map(search::type_label));
    w.set_type_choices(model(types));
    let mut filters = vec!["— нет —".to_string()];
    filters.extend(f.filters.iter().flatten().map(search::filter_label));
    w.set_filter_choices(model(filters));
    w.set_service_note(f.service_note.as_str().into());
    w.set_reference_notes(f.reference_notes().as_str().into());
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
            tell(std::thread::scope(|scope| {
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
            }))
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
            tell(match query.run() {
                Looked::Number(row) => Found::Number { generation, row },
                Looked::Page { statuses, resolved, page } => Found::Page { generation, statuses, resolved: Some(resolved), page },
            })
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
            // номер — следующий за ответом поиска (`taken`): «ещё» обгоняют только новый поиск и смена клиента, и они меняют его сами
            f.busy = true;
            (client, line::sorted(&r.query, f.sort), f.results.pages + 1, f.generation)
        };
        App::show_finder_state(s, &state.borrow());
        let tell = answers(inbox, s);
        let answer = move |page| tell(Found::Page { generation, statuses: None, resolved: None, page: Some(page) });
        work::ask(Job::FindMore, move || client.find_tasks(&query, page), answer);
    }

    /// Выбрали строку: просмотр — её карточка и переписка, в потоке.
    fn preview(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, index: usize) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &mut st.finder;
            let Some(row) = f.results.rows.get(index) else { return };
            let row = row.clone();
            f.selected = Some(index);
            f.clear_preview();
            f.preview_title = format!("#{} {}", row.id, row.name);
            f.preview_meta = search::about(&row);
            match (st.client.clone(), f.cached(&row)) {
                (Err(why), _) => {
                    f.fail_preview(why);
                    None
                }
                (Ok(_), Some(page)) => {
                    f.show_page(row.id, page);
                    None
                }
                (Ok(_), None) => {
                    f.preview_busy = true;
                    Some(f.preview_pause())
                }
            }
        };
        App::show_finder_state(s, &state.borrow());
        let Some(delay) = ready else { return };
        if delay.is_zero() {
            return App::read_preview(s, state, inbox, index);
        }
        // выбор сменят — паузу остановит `clear_preview`, запроса не будет (`Task.Delay` с отменой у C#)
        let (weak, again, inbox) = (s.as_weak(), Rc::downgrade(state), inbox.clone());
        state.borrow().finder.pause.start(TimerMode::SingleShot, delay, move || {
            if let (Some(s), Some(state)) = (weak.upgrade(), again.upgrade()) {
                App::read_preview(&s, &state, &inbox, index);
            }
        });
    }

    /// Пауза прошла, строка всё ещё выбрана — читать её карточку и переписку, в потоке.
    fn read_preview(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, index: usize) {
        let (job, id, changed, generation) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Some(row) = st.finder.results.rows.get(index).cloned() else { return };
            let client = match st.client.clone() {
                Ok(client) => client,
                // пауза прошла, а клиента уже нет (настройки сменили): как в `preview()` — причина, а не вечное «читаю»
                Err(why) => {
                    let f = &mut st.finder;
                    f.preview_busy = false;
                    f.fail_preview(why);
                    drop(guard);
                    return App::show_finder_state(s, &state.borrow());
                }
            };
            let (id, changed, generation) = (row.id, row.changed, st.finder.preview_generation);
            (TextJob::of(st, client, row), id, changed, generation)
        };
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let of = move |(me, page)| Found::Preview { generation, id, changed, me, page: Box::new(page) };
        work(Job::FindPreview, move || tell(of(job.run())), move |why| fell(of((None, Err(why)))));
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

    /// «Копировать» (`Copy`): тексты выбранных заявок — в буфер обмена, одна за другой, не больше 30. Текст в просмотре
    /// (заявка с тех пор не менялась) берётся как есть, остальные читаются в потоке — по 4 разом, «кто я» — один раз.
    fn copy(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        /// Текст строки: уже есть или его читать.
        enum Text {
            Ready(String),
            Read(Box<TextJob>),
        }
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &st.finder;
            // под вопросом ничего не начинается: у C# он — окно поверх (модальное)
            if f.copying || f.exporting || f.asking.is_some() {
                return;
            }
            let rows = f.acting();
            match st.client.clone() {
                Err(why) => {
                    st.finder.work_message = why;
                    None
                }
                Ok(_) if rows.is_empty() => return,
                Ok(_) if rows.len() > MAX_COPY => {
                    st.finder.work_message = format!(
                        "В буфер — не больше {MAX_COPY} заявок за раз: в чат больше не поместится. Для большего — выгрузка файлами."
                    );
                    None
                }
                Ok(client) => {
                    let texts: Vec<Text> = rows
                        .into_iter()
                        .map(|row| match f.cached(&row) {
                            Some(page) => Text::Ready(page.text),
                            None => Text::Read(Box::new(TextJob::of(st, client.clone(), row))),
                        })
                        .collect();
                    if texts.iter().all(|t| matches!(t, Text::Ready(_))) {
                        let texts: Vec<String> =
                            texts.into_iter().filter_map(|t| if let Text::Ready(t) = t { Some(t) } else { None }).collect();
                        drop(guard);
                        put_and_tell(state, &texts, &[]);
                        return App::show_finder_state(s, &state.borrow());
                    }
                    let f = &mut st.finder;
                    f.copying = true;
                    f.copy_stop = Arc::new(AtomicBool::new(false));
                    next(&mut f.copy_generation);
                    f.work_message = format!("Готовлю текст: 0 из {}…", texts.len());
                    Some((texts, f.me.clone(), client, f.copy_generation, f.copy_stop.clone()))
                }
            }
        };
        App::show_finder_state(s, &state.borrow());
        let Some((texts, me, client, generation, stop)) = ready else { return };
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let read = move || {
            let me = me.or_else(|| client.get_current_user().ok());
            let total = texts.len();
            let (queue, done) = (Mutex::new(texts.into_iter().enumerate().collect::<Vec<_>>()), AtomicUsize::new(0));
            // тексты — по порядку строк, ошибки — по порядку прихода (`errors.Add` у C#): первая — кто кончил первым
            let (results, errors, read) = (Mutex::new(vec![None; total]), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
            // по 4 запроса разом, как у C#: сервер общий
            std::thread::scope(|scope| {
                for _ in 0..total.min(4) {
                    work::beside(Job::FindCopy, scope, || {
                        loop {
                            // очередь — только на время «взять следующую»: читаются четыре разом, а не по одной
                            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop();
                            let Some((i, text)) = next else { break };
                            if stop.load(Ordering::SeqCst) {
                                break;
                            }
                            let result = match text {
                                Text::Ready(t) => Ok(t),
                                Text::Read(job) => job.page(&me).map_err(|e| format!("#{}: {e}", job.row.id)).map(|page| {
                                    let text = page.text.clone();
                                    // прочитанное — в кэш просмотра (`TextOfAsync` у C#); без «изменена» не кэшируется
                                    if let Some(changed) = job.row.changed {
                                        read.lock().unwrap_or_else(|e| e.into_inner()).push((job.row.id, changed, page));
                                    }
                                    text
                                }),
                            };
                            match result {
                                Ok(t) => results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(t),
                                Err(e) => errors.lock().unwrap_or_else(|e| e.into_inner()).push(e),
                            }
                            let done = done.fetch_add(1, Ordering::SeqCst) + 1;
                            tell(Found::Copying { generation, done, total });
                        }
                    });
                }
            });
            let texts = results.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().flatten().collect();
            let errors = errors.into_inner().unwrap_or_else(|e| e.into_inner());
            let read = read.into_inner().unwrap_or_else(|e| e.into_inner());
            tell(Found::Copied { generation, me, texts, read, errors });
        };
        let nothing = move |why| Found::Copied { generation, me: None, texts: Vec::new(), read: Vec::new(), errors: vec![why] };
        work(Job::FindCopy, read, move |why| fell(nothing(why)));
    }

    /// «В базу знаний» (`ExportSelected`): файлы отмеченных заявок (или показанной) — в папку базы знаний. Доска только для чтения —
    /// нет: прототип тогда ничего не пишет. «Кто я» не узнан — не начата: файл без роли сочли бы готовым.
    fn export_selected(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &st.finder;
            let rows = f.acting();
            if f.copying || f.exporting || f.asking.is_some() || rows.is_empty() {
                return;
            }
            App::export_target(s, st).map(|dir| (Work::Rows(rows), dir))
        };
        match ready {
            Some((work, dir)) => App::start_export(s, state, inbox, work, dir),
            None => App::show_finder_state(s, &state.borrow()),
        }
    }

    /// «Выгрузить найденные» (`ExportFound`): всё найденное по этим условиям (не больше «Не больше, заявок»; 0 — все) —
    /// файлами в ту же папку. Много заявок (`CONFIRM_FROM` и больше) — сначала вопрос: это часы работы и тысячи запросов.
    fn export_found(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &st.finder;
            let Some(resolved) = f.resolved.as_ref().filter(|_| App::can_export_found(f)) else { return };
            let query = resolved.query.clone();
            let limit = search::limit_of(&s.get_limit());
            let found = f.results.total; // за время выгрузки можно искать снова: к концу это уже другой список
            match export::run::invalid_limit(limit) {
                Some(bad) => {
                    st.finder.work_message = bad.into();
                    None
                }
                None => App::export_target(s, st).map(|dir| Pending { query, limit, found, dir }),
            }
        };
        let Some(pending) = ready else { return App::show_finder_state(s, &state.borrow()) };
        // сколько выгрузится самое большее: неизвестно (найдено «1 000+») — столько, сколько задано, а при 0 — сколько угодно
        let (found, limit) = (pending.found, pending.limit);
        let up_to = search::export_count(found, limit).unwrap_or(if limit == 0 { i32::MAX } else { limit });
        if up_to >= search::CONFIRM_FROM {
            let (title, text) = (search::confirm_title(found, limit), search::confirm_text(found, limit, &pending.dir));
            state.borrow_mut().finder.asking = Some((title, text, pending));
            return App::show_finder_state(s, &state.borrow());
        }
        App::start_found(s, state, inbox, pending);
    }

    /// Ответ на вопрос перед большой выгрузкой: «Выгрузить» — начать, «Отмена» и Esc — ничего не начато (`Confirm`).
    fn answer(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, yes: bool) {
        let pending = state.borrow_mut().finder.asking.take().map(|(_, _, p)| p);
        s.invoke_focus_words(); // фокус был в вопросе — его больше нет
        match (pending, yes) {
            (Some(p), true) => App::start_found(s, state, inbox, p),
            (Some(_), false) => {
                state.borrow_mut().finder.work_message = "Выгрузка отменена.".into();
                App::show_finder_state(s, &state.borrow());
            }
            (None, _) => App::show_finder_state(s, &state.borrow()),
        }
    }

    fn start_found(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, p: Pending) {
        // пока думали, могло стать нельзя (доска, клиент): проверить ещё раз
        if App::export_target(s, &mut state.borrow_mut()).is_none() {
            return App::show_finder_state(s, &state.borrow());
        }
        App::start_export(s, state, inbox, Work::Found { query: Box::new(p.query), limit: p.limit, found: p.found }, p.dir);
    }

    /// «Выгрузить найденные» можно (`CanExportFound`): не занято, поиск был, условия с тех пор не меняли, найдено что-то.
    fn can_export_found(f: &Finder) -> bool {
        !f.copying && !f.exporting && f.asking.is_none() && f.resolved.is_some() && !f.stale && f.results.total > 0
    }

    /// Куда писать: доска своя, клиент есть, папка — полный путь без части с пробелом или точкой в конце; нет — причина
    /// строкой под кнопками и None.
    fn export_target(s: &SearchWindow, st: &mut State) -> Option<String> {
        let dir = s.get_folder().trim().to_string();
        let why = match (&st.store, st.client.clone()) {
            (None, _) => EXPORT_READ_ONLY.to_string(),
            (_, Err(why)) => why,
            (_, Ok(_)) if !Path::new(&dir).is_absolute() => "Папка — полный путь, например D:\\Obsidian\\База\\Заявки".into(),
            (_, Ok(_)) if let Some(part) = export::files::bad_folder_part(Path::new(&dir)) => export::files::bad_folder_message(&part),
            (_, Ok(_)) => return Some(dir),
        };
        st.finder.work_message = why;
        None
    }

    /// Начать выгрузку в потоке: «кто я» (не узнан — не начата), потом движок; итог — строкой под кнопками (`FinishWork`).
    fn start_export(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, work: Work, dir: String) {
        let (client, closed, settings, me, stop, generation, epoch, options) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Ok(client) = st.client.clone() else { return };
            let (closed, settings) = (st.settings.closed_names(), st.settings.clone());
            let f = &mut st.finder;
            f.exporting = true;
            f.export_stop = Arc::new(AtomicBool::new(false));
            next(&mut f.export_generation);
            f.work_message = export::run::STARTING.into();
            f.export_dir = dir.clone();
            f.folder_note.clear();
            (
                client,
                closed,
                settings,
                f.me.clone(),
                f.export_stop.clone(),
                f.export_generation,
                f.client_generation,
                st.export_options.clone(),
            )
        };
        App::show_finder_state(s, &state.borrow());
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let export = move || {
            let me = match me.map_or_else(|| client.get_current_user(), Ok) {
                Ok(me) => me,
                Err(e) => {
                    let summary = format!("Выгрузка не начата: {e}");
                    return tell(Found::Exported { generation, client: epoch, me: None, summary, failed: true });
                }
            };
            // «Вложения в базу знаний» — из settings.json, как у C# `ContextAsync`
            let context = export::Context { me: Some(me.clone()), closed, attachments: settings.knowledge_attachments };
            let progress = |line: String| tell(Found::Exporting { generation, line });
            // папку запоминает окно, когда выгрузка и правда пошла — не раньше (`started` у `InTurnAsync`)
            let started = tell.clone();
            let started = export::run::Started::new(move || started(Found::Started { generation }));
            let options = export::run::Options { started: Some(started), ..options };
            let url = |id: i32| settings.ticket_url(id);
            let dir = Path::new(&dir);
            let (r, what, tail) = match work {
                Work::Rows(rows) => {
                    (export::run::export_rows(&client, &rows, dir, &url, &context, &progress, &stop, &options), "Выбрано", String::new())
                }
                Work::Found { query, limit, found } => (
                    export::run::export_found(&client, &query, limit, dir, &url, &context, &progress, &stop, &options),
                    "По отбору",
                    search::found_tail(found, limit),
                ),
            };
            let (summary, failed) = (export::run::summary(&r, what) + &tail, r.failed > 0 || !r.complete);
            tell(Found::Exported { generation, client: epoch, me: Some(me), summary, failed });
        };
        work::work(Job::FindExport, export, move |why| {
            let summary = format!("Выгрузка прервана: {why}");
            fell(Found::Exported { generation, client: epoch, me: None, summary, failed: true });
        });
    }

    /// «Остановить» (`Stop`): выгрузка дописывает начатое и останавливается; копирование дочитывает начатое, в буфер — ничего.
    fn stop(s: &SearchWindow, state: &Rc<RefCell<State>>) {
        {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            if f.exporting {
                f.export_stop.store(true, Ordering::SeqCst);
                f.work_message = "Останавливаю — дописываю начатое…".into();
            } else if f.copying {
                // начатые чтения не прервать (у ureq нет отмены) — окно занято, пока они не кончатся, новых нет
                f.copy_stop.store(true, Ordering::SeqCst);
                f.work_message = "Останавливаю — дочитываю начатое…".into();
            }
        }
        App::show_finder_state(s, &state.borrow());
    }

    /// «Открыть» (`OpenFolder`): папку — в Проводнике (нет — создать).
    fn open_folder(s: &SearchWindow, state: &Rc<RefCell<State>>) {
        let dir = s.get_folder().trim().to_string();
        if !Path::new(&dir).is_absolute() {
            return;
        }
        let writable = state.borrow().store.is_some();
        if let Err(why) = open_folder_of(Path::new(&dir), writable) {
            state.borrow_mut().finder.work_message = why;
            App::show_finder_state(s, &state.borrow());
        }
    }

    /// Ответ потока — в окно, если он ещё про то, что на экране.
    fn found(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, m: Found) {
        // что в базе знаний — перечитать, когда в окне новые строки
        let mut read_bases = false;
        {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            let mut remember = None;
            match m {
                Found::Number { generation, row } => {
                    if !taken(&mut f.generation, generation) {
                        return;
                    }
                    // список из одной заявки — и сразу в просмотре; в «последний поиск» номер не идёт: это не условия
                    f.busy = false;
                    f.searched = None;
                    f.message = format!("Заявка #{} по номеру", row.id);
                    f.notes = format!("Искать это число в словах — в кавычках: \"{}\"", row.id);
                    f.results.rows.push(*row);
                    f.results.total = 1;
                    drop(st);
                    App::show_finder_in(s, &state.borrow());
                    App::read_bases(s, state, inbox);
                    return App::pick(s, state, inbox, 0, false, false);
                }
                Found::Bases { generation, places } => {
                    if !taken(&mut f.base_generation, generation) {
                        return;
                    }
                    f.bases = places.unwrap_or_else(|why| {
                        let said = format!("{}\nЧто из найденного есть в базе знаний, не прочиталось: {why}", f.work_message);
                        f.work_message = said.trim_start().into();
                        HashMap::new()
                    });
                }
                Found::Asked { generation, clipboard, answer } => {
                    if !taken(&mut f.ask_generation, generation) {
                        return;
                    }
                    f.asking_base = false;
                    drop(st);
                    let said = ask::said(state, clipboard, answer);
                    state.borrow_mut().finder.work_message = said;
                    return App::show_finder_state(s, &state.borrow());
                }
                Found::Page { generation, statuses, resolved, page } => {
                    if !taken(&mut f.generation, generation) {
                        return;
                    }
                    // пустой справочник не запоминаем: «открытые» и «закрытые» без него не определить — спросим снова; прочитанный
                    // поиском — и в список выбора, и долой из строки о несчитанных (у C# такой поиск идёт через
                    // `LoadReferencesAsync` → `FillReferences`)
                    if let Some(Ok(list)) = statuses.filter(|r| r.as_ref().is_ok_and(|l| !l.is_empty())) {
                        let wanted = wanted_of(s, f);
                        f.statuses = Some(list);
                        f.failed("статусы", None);
                        show_choices(s, f);
                        set_form(s, &wanted, f);
                        f.wanted = wanted;
                    }
                    f.busy = false;
                    match resolved {
                        Some(Err(e)) => f.message = e,
                        Some(Ok(r)) => {
                            f.notes = r.notes.join("\n");
                            f.resolved = Some(*r);
                            if let Some((searched, by_user)) = f.searched.take() {
                                // вложенные берутся из списка сервисов: неполный или не загрузился — сказать, что вошли не все
                                if let Some(note) = f.children_note(&searched) {
                                    f.notes = if f.notes.is_empty() { note } else { format!("{}\n{note}", f.notes) };
                                }
                                // пока искали, условия могли поменять — и вернуть как было: «изменены» — по сравнению
                                f.stale = SearchFilter { limit: searched.limit, ..wanted_of(s, f) } != searched;
                                if by_user {
                                    remember = Some(searched);
                                    f.quick = false;
                                }
                            }
                        }
                        None => {}
                    }
                    if let (Some(page), Some(r)) = (page, f.resolved.as_ref()) {
                        match page {
                            Ok(p) => {
                                f.results.add_page(p, &r.query);
                                f.message = f.results.message();
                                read_bases = true;
                            }
                            Err(e) => f.message = e,
                        }
                    }
                }
                Found::References { run, statuses, services, types, filters } => {
                    if !f.references.end(run) {
                        return;
                    }
                    // выбор в списках — номерами: списки сейчас заменятся, выбранное должно остаться выбранным
                    let wanted = wanted_of(s, f);
                    match statuses {
                        // пока справочник читался, его прочитал поиск («Закрытые») — поздний отказ уже ни о чём
                        Some(Err(_)) if f.statuses.is_some() => {}
                        Some(Err(e)) => f.failed("статусы", Some(intraservice::headline(&e))),
                        Some(Ok(list)) => {
                            f.failed("статусы", None);
                            // пустой не запоминаем — как и при поиске: спросим снова
                            if !list.is_empty() {
                                f.statuses = Some(list);
                            }
                        }
                        None => {}
                    }
                    if let Some(sv) = services {
                        // о сервисах — прямо под их списком: пустой список без объяснения выглядит как «выбрать нельзя»
                        if sv.error.is_empty() {
                            f.services_partial = !sv.note.is_empty();
                            f.service_note = sv.note;
                            f.services = Some(sv.items);
                        } else {
                            f.service_note = format!(
                                "Список сервисов не загрузился: {}. Сервис можно задать сохранённым фильтром.",
                                intraservice::headline(&sv.error)
                            );
                        }
                    }
                    match types {
                        Some(Err(e)) => f.failed("типы", Some(intraservice::headline(&e))),
                        Some(Ok(list)) => {
                            f.failed("типы", None);
                            f.types = Some(list);
                        }
                        None => {}
                    }
                    match filters {
                        Some(Err(e)) => f.failed("сохранённые фильтры", Some(intraservice::headline(&e))),
                        Some(Ok(list)) => {
                            f.failed("сохранённые фильтры", None);
                            f.filters = Some(list);
                        }
                        None => {}
                    }
                    // пришедший список применяет текст поля, ничего не выбирая
                    f.show_services(&s.get_service_search(), wanted.service_id);
                    f.wanted = wanted.clone();
                    let f = &*f;
                    show_choices(s, f);
                    set_form(s, &wanted, f);
                    drop(st);
                    App::show_finder_state(s, &state.borrow());
                    App::tell_quick_search(state); // условие в его строке могло ждать справочник
                    return App::resume(s, state, inbox);
                }
                Found::Preview { generation, id, changed, me, page } => {
                    if !taken(&mut f.preview_generation, generation) {
                        return;
                    }
                    f.me = f.me.take().or(me);
                    f.preview_busy = false;
                    match *page {
                        Ok(page) => {
                            // без «изменена» не кэшируем; на 60-й записи кэш стирается целиком (`_texts.Clear()`)
                            if let Some(changed) = changed {
                                f.cache(id, changed, page.clone());
                            }
                            f.show_page(id, page);
                        }
                        Err(e) => f.fail_preview(format!("Не удалось прочитать заявку:\n{e}")),
                    }
                    drop(st);
                    return App::show_finder_state(s, &state.borrow());
                }
                Found::Copying { generation, done, total } => {
                    if generation != f.copy_generation || !f.copying || f.copy_stop.load(Ordering::SeqCst) {
                        return;
                    }
                    f.work_message = format!("Готовлю текст: {done} из {total}…");
                    drop(st);
                    return App::show_finder_state(s, &state.borrow());
                }
                Found::Copied { generation, me, texts, read, errors } => {
                    if !taken(&mut f.copy_generation, generation) {
                        return;
                    }
                    f.me = f.me.take().or(me);
                    f.copying = false;
                    for (id, changed, page) in read {
                        f.cache(id, changed, page);
                    }
                    if f.copy_stop.load(Ordering::SeqCst) {
                        f.work_message = "Остановлено, в буфер ничего не положено.".into();
                        drop(st);
                        return App::show_finder_state(s, &state.borrow());
                    }
                    drop(st);
                    put_and_tell(state, &texts, &errors);
                    return App::show_finder_state(s, &state.borrow());
                }
                Found::Exporting { generation, line } => {
                    // после «Остановить» ход уже не пишем — итог скажет, что успели (`ProgressInto`)
                    if generation != f.export_generation || !f.exporting || f.export_stop.load(Ordering::SeqCst) {
                        return;
                    }
                    f.work_message = line;
                    drop(st);
                    return App::show_finder_state(s, &state.borrow());
                }
                Found::Exported { generation, client, me, summary, failed } => {
                    if !taken(&mut f.export_generation, generation) {
                        return;
                    }
                    // итог остановленной сменой клиента — показать, но «кто я» прежнего сервера не запоминать
                    let same_client = client == f.client_generation;
                    if same_client {
                        f.me = f.me.take().or(me);
                    }
                    f.exporting = false;
                    let told = format!("Из окна поиска: {summary}");
                    f.work_message = summary + &std::mem::take(&mut f.folder_note);
                    // папку за это время сменили — журнал уже о другой: «Сменить…» забывает `export_dir`, настройки — клиента
                    let dir = std::mem::take(&mut f.export_dir);
                    if same_client && !dir.is_empty() {
                        st.centre.tell(failed, &told);
                    }
                    drop(st);
                    App::show_finder_state(s, &state.borrow());
                    App::tell_quick_search(state);
                    App::look_at_base(state);
                    App::similar_again(state);
                    return App::read_bases(s, state, inbox); // выгруженные теперь свежие
                }
                Found::Started { generation } => {
                    // выгрузка пошла — папка в настройки; приписка уйдёт в итог (`noted(RememberFolder(dir))`)
                    if generation != f.export_generation {
                        return;
                    }
                    // пока выгрузка шла, выбрали другую папку — она и есть база, прежнюю не возвращать
                    let dir = f.export_dir.clone();
                    if dir.is_empty() {
                        return;
                    }
                    let note = remember_folder(&mut st, &dir);
                    st.finder.folder_note = note;
                    drop(st);
                    App::similar_again(state);
                    return App::look_at_base(state);
                }
            }
            if let Some(mut filter) = remember {
                // «не больше, заявок» не число — прежнее запомненное, а прежнего нет — 500: поиску поле не мешает (`Remember`)
                if filter.limit < 0 {
                    filter.limit = st.settings.last_search.as_ref().map_or(SearchFilter::default().limit, |l| l.limit);
                }
                st.settings.last_search = Some(filter);
                autosync::save_settings(&mut st);
            }
        }
        App::show_finder_in(s, &state.borrow());
        if read_bases {
            App::read_bases(s, state, inbox);
        }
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

    /// Просмотр: заявка целиком — описание, переписка, вложения и текст для агента.
    fn show_preview(s: &SearchWindow, st: &State) {
        let f = &st.finder;
        s.set_preview_title(f.preview_title.as_str().into());
        s.set_preview_meta(f.preview_meta.as_str().into());
        s.set_preview_busy(f.preview_busy);
        s.set_preview_failed(f.preview_failed);
        // текст тот же — строки переписки не пересоздаются: правка условия или ход выгрузки не сбивают прокрутку и выделение
        if s.get_preview_text() != f.preview.text.as_str() || s.get_preview_comments().row_count() != f.preview.comments.len() {
            s.set_preview_text(f.preview.text.as_str().into());
            s.set_preview_description(f.preview.description.as_str().into());
            // найденная заявка бывает и трёхлетней давности — дата с годом (в панели доски — без него)
            let when = |r: &crate::conversation::Row| r.date.map_or("—".to_string(), |d| d.format("%d.%m.%Y %H:%M").to_string());
            let rows: Vec<CommentData> =
                f.preview.comments.iter().map(|r| CommentData { when: when(r).into(), ..panel::comment_data(r) }).collect();
            s.set_preview_comments(ModelRc::new(VecModel::from(rows)));
        }
        App::show_found_files(st);
        let on_board = f.selected.and_then(|i| f.results.rows.get(i)).is_some_and(|r| st.board.numbers().contains(&r.id));
        s.set_preview_on_board(on_board);
        s.set_can_ask(f.shown && !f.asking_base);
    }

    /// Вкладка «Вложения»: строки показанной заявки с ходом скачивания.
    pub(super) fn show_found_files(st: &State) {
        st.attachments.put(&st.finder.file_keys, &st.finder.files);
    }
}

/// Запомнить папку выгрузки в settings.json (`RememberFolder`): «knowledge» рядом с данными — пустой строкой, как её ни впиши
/// (переедет вместе с exe). Ответ — что дописать к итогу: автовыгрузка теперь пишет и сюда (папка у них общая) — только когда
/// она идёт и её отметка у другой папки; не записались настройки — и об этом.
fn remember_folder(st: &mut State, dir: &str) -> String {
    let setting = if autoexport::same_folder(dir, "", &st.data_dir) { "" } else { dir };
    let s = &st.settings;
    let mut note = String::new();
    if s.auto_export_closed
        && s.auto_sync_minutes > 0
        && !autoexport::same_folder(s.auto_export_dir.as_deref().unwrap_or(&s.knowledge_dir), setting, &st.data_dir)
    {
        note.push_str("\nАвтовыгрузка теперь тоже пишет в эту папку (папка у них общая) и начнёт здесь с недели назад.");
    }
    let old = std::mem::replace(&mut st.settings.knowledge_dir, setting.to_string());
    // автовыгрузка берёт папку из настроек на каждом заходе, а отметку другой папки забывает (`AutoExportAsync`): состояние
    // выгрузки — заново, а заход, что идёт в прежнюю папку, остановлен (его итог всё равно отбросит `ExportStart::still`)
    // ponytail: как при сохранении настроек — отдых зеркала и «не мои» начинаются заново, цена — один лишний круг
    if !autoexport::same_folder(&old, setting, &st.data_dir) {
        st.export_stop.store(true, Ordering::SeqCst);
        st.export_stop = Arc::default();
        st.export = Arc::new(Mutex::new(AutoExport::new(&st.settings, &st.data_dir, st.journal.clone())));
        st.centre.forget();
        App::change_silence(st, silence::Silence::forget); // отметки «молчат» — по файлам прежней папки
    }
    // ponytail: запись — как `autosync::save_settings` (один писатель, это окно), но с текстом ошибки для итога; общий
    // `save_settings` отдаёт только «вышло или нет»
    if st.store.is_some()
        && let Err(e) = st.settings.save(&st.data_dir)
    {
        log(st, &format!("Не удалось сохранить settings.json: {e}"));
        note.push_str(&format!(
            "\nНастройки не сохранились ({e}): новая папка пока только в памяти — после перезапуска она останется, только если настройки до того сохранятся."
        ));
    }
    note
}

/// Папку базы — в Проводнике; нет её — создать. Доска только для чтения ничего не пишет и папку не создаёт: открывает, только
/// если она есть. Не вышло — причина для человека.
pub(super) fn open_folder_of(dir: &Path, writable: bool) -> Result<(), String> {
    if let Some(part) = export::files::bad_folder_part(dir) {
        return Err(export::files::bad_folder_message(&part));
    }
    let made = if writable { std::fs::create_dir_all(dir) } else { Ok(()) };
    let opened = made.and_then(|()| match dir.is_dir() {
        true => open_in_explorer(dir),
        false => Err(std::io::Error::other("папки нет")),
    });
    opened.map_err(|e| format!("Не открыть папку: {e}"))
}

/// Как поток отвечает окну поиска.
fn answers(inbox: &Inbox, s: &SearchWindow) -> impl Fn(Found) + Clone + Send + Sync + use<> {
    work::teller(inbox, s, |s| s.invoke_deliver())
}

impl App {
    /// Окно поиска: его кнопки и поля, кнопка и Enter доски (`App.OnStartup`: `SearchRequested`, `ServerSearchRequested`).
    pub(super) fn wire_finder(&self) {
        // Интрасервис выключен — искать не у кого: ни кнопки, ни пункта трея нет, а Enter в поиске доски окна не открывает
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.window.on_open_search(move || {
            if let Some(s) = sw.upgrade().filter(|_| !state.borrow().alone()) {
                App::show_search_in(&s, &state, &inbox, None);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.window.on_server_search(move |text| {
            if let Some(s) = sw.upgrade().filter(|_| !state.borrow().alone()) {
                App::show_search_in(&s, &state, &inbox, Some(&text));
            }
        });

        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_search(move || {
            if let Some(s) = sw.upgrade() {
                App::find(&s, &state, &inbox, true);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_more(move || {
            if let Some(s) = sw.upgrade() {
                App::more(&s, &state, &inbox);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_select(move |i| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::pick(&s, &state, &inbox, i, false, false);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_pick(move |i, ctrl, shift| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::pick(&s, &state, &inbox, i, ctrl, shift);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_list_key(move |key, shift| {
            if let Some(s) = sw.upgrade() {
                App::list_key(&s, &state, &inbox, &key, shift);
            }
        });
        self.wire_line();
        self.wire_base();
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_toggle(move |i, shift| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::tick_rows(&s, &state, |p, n| {
                    if i < n {
                        p.tick(i, shift);
                    }
                });
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_toggle_all(move || {
            if let Some(s) = sw.upgrade() {
                App::tick_rows(&s, &state, |p, n| p.tick_all(n));
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_untick(move || {
            if let Some(s) = sw.upgrade() {
                App::tick_rows(&s, &state, |p, _| *p = Selection::default());
            }
        });
        // вложения показанной заявки качает и открывает механизм панели: ход и итог приходят окну доски, строки — общие
        let (main, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.finder.on_open_file(move |i| {
            if let Some(w) = main.upgrade() {
                let key = App::file_key(&state.borrow(), i);
                App::open_attachment(&w, &state, &inbox, key);
            }
        });
        let (main, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.finder.on_save_file(move |i| {
            if let Some(w) = main.upgrade() {
                let key = App::file_key(&state.borrow(), i);
                App::save_attachment(&w, &state, &inbox, key);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_dismiss_work(move || {
            if let Some(s) = sw.upgrade() {
                state.borrow_mut().finder.work_message.clear();
                App::show_finder_state(&s, &state.borrow());
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_export_selected(move || {
            if let Some(s) = sw.upgrade() {
                App::export_selected(&s, &state, &inbox);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_export_found(move || {
            if let Some(s) = sw.upgrade() {
                App::export_found(&s, &state, &inbox);
            }
        });
        for yes in [true, false] {
            let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
            let answer = move || {
                if let Some(s) = sw.upgrade() {
                    App::answer(&s, &state, &inbox, yes);
                }
            };
            if yes {
                self.finder.on_ask_yes(answer);
            } else {
                self.finder.on_ask_no(answer);
            }
        }
        // поле «Не больше, заявок» поменялось — подпись кнопки следом (условием поиска оно не считается: список не устарел)
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_limit_edited(move |_| {
            if let Some(s) = sw.upgrade() {
                App::show_finder_state(&s, &state.borrow());
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_stop(move || {
            if let Some(s) = sw.upgrade() {
                App::stop(&s, &state);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_open_folder(move || {
            if let Some(s) = sw.upgrade() {
                App::open_folder(&s, &state);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_copy(move || {
            if let Some(s) = sw.upgrade() {
                App::copy(&s, &state, &inbox);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_clear(move || {
            let Some(s) = sw.upgrade() else { return };
            s.set_service_search("".into());
            s.set_limit(search::DEFAULT_LIMIT.into());
            {
                let mut st = state.borrow_mut();
                st.finder.stop_waiting();
                st.finder.show_services("", 0);
                show_choices(&s, &st.finder);
                set_form(&s, &SearchFilter::default(), &st.finder);
                st.finder.wanted = SearchFilter::default();
                st.finder.stale = true; // условия сброшены, а список на экране — по прежним
                st.finder.message.clear();
            }
            App::show_finder_state(&s, &state.borrow());
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_edited(move || {
            let Some(s) = sw.upgrade() else { return };
            {
                let mut st = state.borrow_mut();
                let f = &mut st.finder;
                f.stop_waiting();
                f.stale = true;
                // выбрали другое — запомненное, чего в списке не было, ушло: возврат на «любой» его не вернёт
                f.wanted = wanted_of(&s, f);
            }
            App::show_finder_state(&s, &state.borrow());
        });
        // ввод в «часть названия»: список перестраивается, выбор остаётся; сам ввод ничего не выбирает — даже единственный
        // найденный (по первой букве он молча подменял бы уже выбранный сервис)
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_service_search_edited(move |text| {
            let Some(s) = sw.upgrade() else { return };
            {
                let mut st = state.borrow_mut();
                let f = &mut st.finder;
                let wanted = wanted_of(&s, f);
                f.show_services(&text, wanted.service_id);
                f.wanted = wanted.clone();
                show_choices(&s, f);
                set_form(&s, &wanted, f);
            }
            App::show_finder_state(&s, &state.borrow());
        });
        let sw = self.finder.as_weak();
        self.finder.on_cancel(move || {
            if let Some(s) = sw.upgrade() {
                let _ = s.hide();
            }
        });
        let state = self.state.clone();
        self.finder.on_open(move |i| {
            // адрес копируем и отпускаем состояние до вызова оболочки
            let (url, opener) = {
                let st = state.borrow();
                let url = usize::try_from(i).ok().and_then(|i| st.finder.results.rows.get(i)).map(|f| st.settings.ticket_url(f.id));
                (url, st.opener.clone())
            };
            if let Some(url) = url {
                opener(&url);
            }
        });
        let (sw, main, state, inbox, timer) =
            (self.finder.as_weak(), self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.finder.on_add(move |i| {
            let (Some(s), Some(w), Ok(i)) = (sw.upgrade(), main.upgrade(), usize::try_from(i)) else { return };
            App::add_found(&s, &w, &state, &inbox, &timer, i);
        });
        let (sw, main, state, inbox, timer) =
            (self.finder.as_weak(), self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.finder.on_add_picked(move || {
            let (Some(s), Some(w)) = (sw.upgrade(), main.upgrade()) else { return };
            App::add_picked(&s, &w, &state, &inbox, &timer);
        });
        let (main, state) = (self.window.as_weak(), self.state.clone());
        self.finder.on_open_on_board(move || {
            if let Some(w) = main.upgrade() {
                App::open_on_board(&w, &state);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_deliver(move || {
            let Some(s) = sw.upgrade() else { return };
            let messages = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
            for m in messages {
                App::found(&s, &state, &inbox, m);
            }
        });
        // окно начинается с запомненных условий, а без них — с «моих закрытых» (`ApplyFilter(LastSearch ?? …)` в конструкторе)
        {
            let mut st = self.state.borrow_mut();
            let filter = st.settings.last_search.clone().unwrap_or_else(SearchFilter::usual);
            restore_form(&self.finder, &filter, &mut st.finder);
            st.finder.had_client = st.client.is_ok();
            st.finder.handle = Some((self.finder.as_weak(), self.finder_inbox.clone()));
            self.finder.set_preview_files(ModelRc::from(st.finder.files.clone()));
            self.finder.set_chips(ModelRc::from(st.finder.chips.clone()));
            self.finder.set_ready(ModelRc::from(st.finder.ready.clone()));
        }
        App::show_finder_in(&self.finder, &self.state.borrow());
    }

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

/// Папка — в Проводнике (Windows): оболочкой, как у C# (`UseShellExecute`), а не программой «explorer» — её Windows искала бы
/// сначала в папке прототипа. На других системах прототип не живёт.
#[cfg(windows)]
fn open_in_explorer(dir: &Path) -> std::io::Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // SAFETY: строки живут до конца вызова
    let code = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL) };
    // больше 32 — открыто; иначе ответ и есть код ошибки (ShellExecute не ставит last error)
    if code.0 as usize > 32 { Ok(()) } else { Err(std::io::Error::other(format!("ShellExecute: код {}", code.0 as usize))) }
}

/// Окно выбора папки Windows (`IFileOpenDialog` с `FOS_PICKFOLDERS`, как `OpenFolderDialog` у C#): с папки `start`, заголовок
/// «Куда выгружать заявки». None — отмена или окно не открылось.
// ponytail: окно без хозяина — оно не привязано к окну поиска (у C# `ShowDialog(this)`); на Windows не проверено
#[cfg(windows)]
pub(super) fn pick_folder(start: &str) -> Option<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, w};
    // SAFETY: COM-вызовы своего потока; строки живут до конца вызова, строка ответа освобождается один раз
    unsafe {
        // уже поднятый COM у потока окна — не ошибка (S_FALSE); разный режим — тоже: работаем в том, что есть
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let path = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
            dialog.SetTitle(w!("Куда выгружать заявки")).ok()?;
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None) {
                let _ = dialog.SetFolder(&item); // не вышло — выбор начнётся с другой папки
            }
            dialog.Show(None).ok()?; // «Отмена» — ошибка
            let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as _));
            path
        })();
        if initialized {
            CoUninitialize();
        }
        path
    }
}

/// Не Windows: прототип там не живёт — выбрать некому.
#[cfg(not(windows))]
pub(super) fn pick_folder(_start: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
fn open_in_explorer(_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Selection;

    fn picked(s: &Selection) -> Vec<usize> {
        s.iter().collect()
    }

    #[test]
    fn a_click_only_shows_and_ctrl_ticks() {
        let mut s = Selection::default();
        assert_eq!((s.choose(2, false, false, None), s.is_empty()), (Some(2), true), "щелчок показывает, галочек не ставит");
        assert_eq!(s.choose(4, true, false, Some(2)), Some(4));
        assert_eq!(picked(&s), [2, 4], "первый Ctrl — вместе с показанной");
        assert_eq!(s.choose(1, false, false, Some(4)), Some(1));
        assert_eq!(picked(&s), [2, 4], "щелчок отмеченных не трогает");
        assert_eq!(s.choose(4, true, false, Some(1)), Some(2), "сняли — в просмотре последняя из оставшихся");
        assert_eq!(s.choose(2, true, false, Some(2)), None, "не осталось ни одной");
        assert!(s.is_empty() && !s.contains(2));
        assert_eq!(s.choose(3, true, false, Some(3)), Some(3));
        assert_eq!((picked(&s), s.len()), (vec![3], 1), "Ctrl по самой показанной — она одна");
    }

    #[test]
    fn shift_ticks_a_range_and_the_next_shift_replaces_it() {
        let mut s = Selection::default();
        assert_eq!(s.choose(5, false, true, None), Some(5), "без якоря — одна строка");
        assert_eq!(picked(&s), [5]);
        s.choose(1, false, false, None);
        assert_eq!(s.choose(3, false, true, Some(1)), Some(3));
        assert_eq!(picked(&s), [5, 1, 2, 3], "отмеченная раньше цела");
        assert_eq!(s.choose(2, false, true, Some(3)), Some(2));
        assert_eq!(picked(&s), [5, 1, 2], "диапазон сузился");
        s.choose(0, false, true, Some(2));
        assert_eq!(picked(&s), [5, 0, 1], "якорь не сдвинулся, диапазон — в обе стороны");
        s.choose(6, false, true, Some(0));
        assert_eq!(picked(&s), [5, 1, 2, 3, 4, 6], "5 была отмечена до диапазона — и не повторена");
        s.choose(1, false, true, Some(6));
        assert_eq!(picked(&s), [5, 1], "и с ним не снята");
    }

    #[test]
    fn ctrl_shift_adds_to_the_former_range() {
        let mut s = Selection::default();
        s.choose(4, false, false, None);
        s.choose(5, false, true, Some(4));
        assert_eq!(s.choose(2, true, true, Some(5)), Some(2));
        assert_eq!(picked(&s), [4, 5, 2, 3], "прежний диапазон цел, новые — по возрастанию, 4 не повторена");
    }

    #[test]
    fn a_tick_is_its_own_row_and_the_header_ticks_all_or_none() {
        let mut s = Selection::default();
        s.tick(3, false);
        s.tick(1, false);
        assert_eq!(picked(&s), [3, 1], "в порядке, в каком отмечали");
        s.tick(3, false);
        assert_eq!(picked(&s), [1], "второй раз — снята");
        s.tick(5, true);
        assert_eq!(picked(&s), [1, 3, 4, 5], "Shift — от последней тронутой (3) до этой");
        s.tick_all(6);
        assert_eq!(picked(&s), [1, 3, 4, 5, 0, 2], "шапка — все, прежний порядок цел");
        s.tick_all(6);
        assert!(s.is_empty(), "отмечены все — ни одной");
    }
}
