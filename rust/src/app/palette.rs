//! Быстрый поиск поверх доски (Ctrl+K, 1.4.0; `ui/palette.slint`): строка → карточки доски сразу и заявки Интрасервиса после паузы,
//! просмотр выбранной и действия над ней. Решения — `docs/HISTORY.md` 2026-12-23. Правила строки — `conditions.rs`, запрос и чтение
//! заявки — те же, что у окна поиска (`finder::{Query, TextJob}`), база знаний — что у панели (`ask::Job`).

use super::ask::{Command, Job};
use super::finder::{ADD_READ_ONLY, Found as FinderAnswer, Looked, Page, Query, TextJob};
use super::*;
use crate::conditions;
use crate::export::ask::{Place, places_in_base};
use crate::intraservice::query::DEFAULT_SORT;
use crate::search::{self, Results, SearchFilter};
use crate::{PaletteData, PaletteRow, SearchWindow};

mod base;
use base::{Base, BaseAnswer, FilePage};

/// Пауза после последней буквы: сервер спрашивается один раз на слово, а не на каждую букву.
const PAUSE: Duration = Duration::from_millis(400);
/// Столько карточек доски показано: под ними — найденное на сервере, оно не должно уехать за край.
const BOARD_ROWS: usize = 6;
/// На сколько строк двигают PageUp и PageDown.
const PAGE: usize = 8;

/// Виды строк (`PaletteRow.kind`).
const HEAD: i32 = 0;
const TICKET: i32 = 1;
const NOTE: i32 = 2;
const ALL: i32 = 3;

/// Что за строкой списка; выбор помнит её саму, а не место: список меняется под ним.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    /// Карточка доски — ключом.
    Card(String),
    /// Найденная на сервере — номером.
    Ticket(i32),
    /// Найденная в базе знаний — номером: просмотр — из её файла.
    Base(i32),
    /// «ещё N в базе».
    More,
    /// «Все результаты — в окне поиска».
    All,
}

/// Что с сервером.
#[derive(Default)]
enum Server {
    /// Спрашивать нечего: строка пуста, коротка или её номер уже на доске.
    #[default]
    Idle,
    /// Ждём паузу, справочник или ответ.
    Waiting,
    Done,
    /// Условие не понято, нет API или ответ — ошибка.
    Failed(String),
}

#[derive(Default)]
pub(super) struct Palette {
    /// Своя пауза у проверок окна (`App::use_palette_pause`).
    pub(super) pause: Option<Duration>,
    line: String,
    /// Номер, если строка — он (или ссылка): нужна эта заявка, а не те, что её упоминают.
    number: Option<i32>,
    /// Подошедшие карточки доски — ключами, все; показаны первые `BOARD_ROWS`.
    board: Vec<String>,
    server: Server,
    /// Строка сменилась — у ответа на прежнюю другой номер.
    generation: u64,
    /// Пауза ещё идёт (а не ответ): Enter спросит, не дожидаясь.
    paused: bool,
    /// Условие строки ждёт справочник.
    wants_lists: bool,
    /// Enter раньше ответа на номер: придёт — открыть.
    open_on_arrival: bool,
    results: Results,
    notes: Vec<String>,
    chips: Rc<VecModel<SharedString>>,
    bases: HashMap<i32, Place>,
    base_generation: u64,
    rows: Rc<VecModel<PaletteRow>>,
    /// Что за каждой строкой `rows`; None — заголовок и пояснение.
    picks: Vec<Option<Pick>>,
    selected: Option<Pick>,
    /// Выбор сдвинул человек: ответ сервера его не трогает.
    moved: bool,
    /// Чей просмотр: выбор сменился — он о другой.
    shown: Option<Pick>,
    page: Option<Result<Page, String>>,
    /// Просмотр заявки базы: прочитан — или почему нет.
    file: Option<Result<FilePage, &'static str>>,
    /// Чтения файла, на которые ещё не ответили: ту же заявку перечитывают, не сбивая просмотра.
    files: Runs,
    /// Когда она прочитана.
    page_at: Option<Instant>,
    reading: bool,
    page_generation: u64,
    said: String,
    /// Идёт «В базу знаний» или «Спросить базу знаний».
    working: Runs,
    base: Base,
    /// Пауза перед поиском по базе знаний; None — `INDEX_PAUSE`.
    index_pause: Option<Duration>,
    /// На что пришлись два последних щелчка: список под мышью мог сдвинуться, и второй — уже о другой строке.
    clicked: [Option<Pick>; 2],
}

/// Ответ потока.
pub(super) enum Answer {
    Looked {
        generation: u64,
        filter: Box<SearchFilter>,
        looked: Looked,
    },
    Bases {
        generation: u64,
        places: HashMap<i32, Place>,
    },
    OfBase(BaseAnswer),
    Page {
        generation: u64,
        id: i32,
        changed: Option<intraservice::Date>,
        me: Option<intraservice::User>,
        page: Box<Result<Page, String>>,
    },
    Base {
        run: u64,
        client: Arc<intraservice::Client>,
        command: Command,
        n: i32,
        clipboard: u32,
        account: u64,
        /// Которая была база (`Centre::base`).
        base: u64,
        me: Option<intraservice::User>,
        answer: ask::Answer,
        failure: Option<String>,
    },
}

/// Ответы потоков и паузы — живут с приложением.
#[derive(Default)]
pub(super) struct Tools {
    answers: Arc<Mutex<Vec<Answer>>>,
    search: Timer,
    read: Timer,
    base: Timer,
}

/// Куда поток кладёт ответы: в очередь — и разбудить окно.
#[derive(Clone)]
struct Outbox {
    window: slint::Weak<MainWindow>,
    answers: Arc<Mutex<Vec<Answer>>>,
}

impl Outbox {
    fn send(&self, answer: Answer) {
        self.answers.lock().unwrap_or_else(|e| e.into_inner()).push(answer);
        let _ = self.window.upgrade_in_event_loop(|w| w.invoke_palette_deliver());
    }
}

/// Строка списка и что она открывает; None — заголовок или пояснение.
type Row = (PaletteRow, Option<Pick>);

fn line(kind: i32, title: String) -> Row {
    (PaletteRow { kind, title: title.into(), ..Default::default() }, None)
}

/// Всё, что нужно быстрому поиску вокруг: окна, состояние, очереди. Обработчики окна держат свою копию; таймеры — только слабую ссылку
/// на окно и зовут его обработчик.
#[derive(Clone)]
pub(super) struct Desk {
    window: slint::Weak<MainWindow>,
    finder: slint::Weak<SearchWindow>,
    state: Rc<RefCell<State>>,
    inbox: Arc<Mutex<Vec<Message>>>,
    finder_inbox: Arc<Mutex<Vec<FinderAnswer>>>,
    save_timer: Rc<Timer>,
    tools: Rc<Tools>,
}

impl Palette {
    /// Карточки под строку и что с сервером — заново. true — его надо спросить.
    fn read_line(&mut self, st: &Around) -> bool {
        self.find_cards(st);
        let id = self.number;
        let on_board = id.is_some_and(|id| st.on_board.contains(&id));
        let words = conditions::words(&self.line).join(" ").encode_utf16().count();
        let conditions = conditions::typed(&self.line, &SearchFilter::default(), &st.lists)
            .map_or(true, |f| SearchFilter { words: String::new(), ..f } != SearchFilter::default());
        !st.alone && !on_board && (id.is_some() || words >= search::MIN_WORDS || conditions)
    }

    fn find_cards(&mut self, st: &Around) {
        self.number = conditions::number_of(&self.line, st.parser);
        let words = if st.alone { conditions::plain_words(&self.line) } else { conditions::words(&self.line) };
        self.board = st.board.mentioning(&words, self.number).iter().map(|t| t.id.clone()).collect();
    }

    /// Найденного на сервере больше нет.
    fn forget_found(&mut self) {
        next(&mut self.generation);
        next(&mut self.base_generation);
        self.server = Server::Idle;
        self.paused = false;
        self.wants_lists = false;
        self.open_on_arrival = false;
        self.results = Results::default();
        self.notes.clear();
        self.bases.clear();
        put(&self.chips, Vec::new());
    }

    fn fail(&mut self, why: String) {
        self.forget_found();
        self.server = Server::Failed(why);
    }

    /// Что говорит сервер: ход, отказ или найденное (`found` — чего нет выше). `nothing` — и выше ничего нет.
    fn server_rows(&self, alone: bool, nothing: bool, in_base: bool, found: Vec<Row>) -> Vec<Row> {
        let mut rows = Vec::new();
        match &self.server {
            Server::Idle if alone && nothing && !self.line.trim().is_empty() => {
                rows.push(line(
                    NOTE,
                    if self.base.is_empty() {
                        "Ни на доске, ни в базе знаний нет"
                    } else {
                        "На доске нет"
                    }
                    .into(),
                ));
            }
            Server::Idle if nothing && !self.line.trim().is_empty() => {
                rows.push(line(
                    NOTE,
                    format!("На доске нет; в Интрасервисе ищу от {} букв", ["", "одной", "двух", "трёх"][search::MIN_WORDS]),
                ));
            }
            Server::Idle => {}
            Server::Waiting => {
                rows.push(line(HEAD, "Интрасервис · ищу…".into()));
                rows.extend(found);
            }
            Server::Failed(why) => {
                rows.push(line(HEAD, "Интрасервис".into()));
                rows.push(line(NOTE, why.clone()));
            }
            Server::Done => {
                rows.push(line(HEAD, format!("Интрасервис · {}", search::found_num(self.results.total))));
                rows.extend(self.notes.iter().map(|n| line(NOTE, n.clone())));
                if self.results.rows.is_empty() {
                    rows.push(line(NOTE, "Ничего не найдено".into()));
                } else {
                    if found.is_empty() {
                        rows.push(line(
                            NOTE,
                            if in_base {
                                "Все найденные — выше"
                            } else {
                                "Все найденные — выше, на доске"
                            }
                            .into(),
                        ));
                    }
                    rows.extend(found);
                    rows.push((
                        PaletteRow {
                            kind: ALL, title: "Все результаты — в окне поиска".into(), ..Default::default()
                        },
                        Some(Pick::All),
                    ));
                }
            }
        }
        rows
    }

    /// Список: группа «На доске», за ней «Интрасервис»; выбор — по нему.
    fn arrange(&mut self, st: &Around) {
        let mut rows: Vec<Row> = Vec::new();
        let cards: Vec<&Ticket> = self.board.iter().filter_map(|key| st.board.find(key)).collect();
        if !cards.is_empty() {
            rows.push(line(HEAD, format!("На доске · {}", search::thousands(cards.len() as i32))));
        }
        let shown = &cards[..cards.len().min(BOARD_ROWS)];
        rows.extend(shown.iter().map(|t| {
            let row = PaletteRow {
                kind: TICKET,
                number: if t.intraservice_id.is_some() { t.number().into() } else { SharedString::new() },
                title: if t.title.trim().is_empty() { "без названия".into() } else { t.title.as_str().into() },
                place: st.columns.title(t.status).into(),
                ..Default::default()
            };
            (row, Some(Pick::Card(t.id.clone())))
        }));
        if cards.len() > shown.len() {
            rows.push(line(NOTE, format!("ещё {} — уточните слова", cards.len() - shown.len())));
        }
        let mut above: HashSet<i32> = shown.iter().filter_map(|t| t.intraservice_id).collect();
        let server = st.server && !matches!(self.server, Server::Failed(_));
        let (base, in_base) = self.base.rows(&above, server);
        let nothing = cards.is_empty() && base.is_empty();
        rows.extend(base);
        above.extend(&in_base);
        let stale = matches!(self.server, Server::Waiting);
        let found: Vec<_> = self
            .results
            .rows
            .iter()
            .filter(|f| !above.contains(&f.id))
            .map(|f| {
                let (place, tone) = self.place_of(f.id, st.on_board);
                let row = PaletteRow {
                    kind: TICKET,
                    number: format!("#{}", f.id).into(),
                    title: f.name.as_str().into(),
                    place: place.into(),
                    tone,
                    stale,
                };
                (row, Some(Pick::Ticket(f.id)))
            })
            .collect();
        rows.extend(self.server_rows(st.alone, nothing, !in_base.is_empty(), found));
        let (rows, picks) = rows.into_iter().unzip();
        put(&self.rows, rows);
        self.picks = picks;
        self.choose(st.board);
    }

    /// Где найденная заявка: на доске или что с ней в базе знаний (ещё не известно — пусто).
    fn place_of(&self, id: i32, on_board: &HashSet<i32>) -> (&'static str, i32) {
        if on_board.contains(&id) {
            return ("на доске", 0);
        }
        match self.bases.get(&id) {
            Some(Place::Present) => ("в базе", 1),
            Some(Place::Stale) => ("в базе устарела", 2),
            Some(Place::Missing) => ("нет в базе", 0),
            Some(Place::Unknown) | None => ("", 0),
        }
    }

    /// Выбор: сдвинутый человеком остаётся на своей заявке — и когда та перешла из найденных в карточки доски (Ctrl+B), просмотр тогда
    /// тот же; иначе — первая строка. Найденное по прежней строке само не выбирается: Enter открыл бы не то, что набрано.
    fn choose(&mut self, board: &Board) {
        let number = |p: &Pick| match p {
            Pick::Card(key) => board.find(key).and_then(|t| t.intraservice_id),
            Pick::Ticket(id) | Pick::Base(id) => Some(*id),
            Pick::All | Pick::More => None,
        };
        if let Some(old) = self.selected.as_ref().filter(|_| self.moved) {
            let same = |p: &&Pick| *p == old || number(p).is_some() && number(p) == number(old);
            if let Some(now) = self.picks.iter().flatten().find(same).cloned() {
                if self.shown.as_ref() == Some(old) {
                    // просмотр заявки базы — из её файла, остальных — от сервера: один вместо другого не годится
                    let from_file = |p: &Pick| matches!(p, Pick::Base(_));
                    self.shown = (from_file(old) == from_file(&now)).then(|| now.clone());
                }
                self.selected = Some(now);
                return;
            }
        }
        self.moved = false;
        let waiting = matches!(self.server, Server::Waiting);
        // набран номер — его заявка, как придёт; карточка, что лишь упоминает его, сама не выбирается
        let asked = self.picks.iter().flatten().find(|p| self.number.is_some() && number(p) == self.number);
        let unanswered = waiting || matches!(self.server, Server::Failed(_));
        let first = || {
            let of_base = |p: &Pick| matches!(p, Pick::Base(_) | Pick::More);
            // ответ сервера ещё в пути, а карточки и база — уже по этой строке
            let ready = |p: &Pick| matches!(p, Pick::Card(_)) || of_base(p);
            let answered = |p: &Pick| if self.number.is_some() { !unanswered } else { !waiting || ready(p) };
            let fits = |p: &&Pick| answered(p) && !(of_base(p) && self.base.is_stale());
            self.picks.iter().flatten().find(fits)
        };
        self.selected = asked.or_else(first).cloned();
    }

    /// Стрелки: на `by` строк, через заголовки и пояснения; у края — остаться. Ничего не выбрано — первая.
    fn walk(&mut self, by: isize) {
        let picks: Vec<&Pick> = self.picks.iter().flatten().collect();
        let Some(last) = picks.len().checked_sub(1) else { return };
        let to = match picks.iter().position(|p| Some(*p) == self.selected.as_ref()) {
            Some(i) => i.saturating_add_signed(by).min(last),
            None => 0,
        };
        let to = picks[to].clone();
        self.look_at(to);
    }

    /// Человек сам показал на строку: ответ сервера её не сменит, а обещанное «открыть, как придёт» — о прежнем.
    fn look_at(&mut self, pick: Pick) {
        self.selected = Some(pick);
        self.moved = true;
        self.open_on_arrival = false;
    }

    /// Просмотр не прочитался или прочитан давно — при случае прочитать снова.
    fn drop_old_page(&mut self, ttl: Duration) {
        if matches!(self.page, Some(Err(_))) || self.page.is_some() && self.page_at.is_none_or(|at| at.elapsed() >= ttl) {
            self.shown = None;
        }
    }

    fn found(&self, id: i32) -> Option<&intraservice::Found> {
        self.results.rows.iter().find(|f| f.id == id)
    }
}

/// Что палитре нужно знать о доске и окне поиска — взято рядом с ней, чтобы править её саму.
struct Around<'a> {
    board: &'a Board,
    on_board: &'a HashSet<i32>,
    parser: &'a LinkParser,
    lists: conditions::Lists<'a>,
    columns: &'a Columns,
    /// Интрасервис выключен: ищем только по доске и базе знаний.
    alone: bool,
    /// Есть кого спрашивать: клиент настроен.
    server: bool,
}

/// Палитру — с тем, что вокруг неё.
fn with<T>(st: &mut State, act: impl FnOnce(&mut Palette, &Around) -> T) -> T {
    let (on_board, columns, alone, server) = (st.board.numbers(), st.settings.columns(), st.alone(), st.client.is_ok());
    let State { palette, board, finder, parser, .. } = st;
    act(palette, &Around { board, on_board: &on_board, parser, lists: finder.lists(), columns: &columns, alone, server })
}

/// Спрашивать некого: API не настроен или на эту строку сервер не ответил.
fn no_server(st: &State) -> bool {
    st.client.is_err() || matches!(st.palette.server, Server::Failed(_))
}

/// Заявка выбранной строки: номер (нет — у карточки без номера) и ссылка.
fn ticket_of(st: &State) -> Option<(Option<i32>, String)> {
    match st.palette.selected.as_ref()? {
        Pick::All | Pick::More => None,
        Pick::Ticket(id) => Some((Some(*id), st.settings.ticket_url(*id))),
        Pick::Base(id) => {
            let url = st.palette.base.hit(*id).map(|h| h.url.clone()).filter(|url| !url.is_empty());
            Some((Some(*id), url.unwrap_or_else(|| st.settings.ticket_url(*id))))
        }
        Pick::Card(key) => st.board.find(key).map(|t| {
            let own = !t.url.trim().is_empty();
            (t.intraservice_id, if own { t.url.clone() } else { t.intraservice_id.map_or(String::new(), |n| st.settings.ticket_url(n)) })
        }),
    }
}

impl Desk {
    /// Ctrl+K: открыть (под вопросом — нет) или закрыть. Строка и найденное — с прошлого раза; доска за это время могла измениться.
    fn toggle(&self) {
        let Some(w) = self.window.upgrade() else { return };
        if w.get_palette_open() {
            return w.set_palette_open(false);
        }
        if w.get_dialog_open() {
            return;
        }
        w.set_palette_open(true);
        {
            let mut st = self.state.borrow_mut();
            let ttl = st.finder.text_ttl();
            st.palette.open_on_arrival = false; // Enter прошлого раза
            st.palette.drop_old_page(ttl);
        }
        if let Some(s) = self.finder.upgrade() {
            App::read_references(&s, &self.state, &self.finder_inbox);
        }
        self.refresh_index();
        // ответа в прошлый раз не было (ошибка, нет API) или он забыт (сменили сервер) — спросить; был — список с прошлого раза и есть
        let line = {
            let p = &self.state.borrow().palette;
            matches!(p.server, Server::Idle | Server::Failed(_)).then(|| p.line.clone())
        };
        match line {
            Some(line) => self.edited(&line),
            None => self.refresh(),
        }
    }

    /// Доска, база знаний или справочники сменились (или слой только что открыт): карточки и пометки — заново. Закрытому — не нужно.
    fn refresh(&self) {
        let Some(w) = self.window.upgrade().filter(|w| w.get_palette_open()) else { return };
        let again = {
            let mut st = self.state.borrow_mut();
            with(&mut st, |p, around| {
                p.find_cards(around);
                p.arrange(around);
            });
            // условие ждало справочник, и тот пришёл (или не загрузился — поиск об этом и скажет)
            st.palette.wants_lists && !st.finder.waits_for(&st.palette.line)
        };
        if again {
            return self.search();
        }
        self.read_bases();
        self.preview();
        self.show(&w);
    }

    /// Набрали: карточки — сразу, сервер — через паузу.
    fn edited(&self, text: &str) {
        let Some(w) = self.window.upgrade() else { return };
        let (ask, look) = {
            let mut st = self.state.borrow_mut();
            let ttl = st.finder.text_ttl();
            // та же строка — слой открыли снова: чем кончилось начатое в прошлый раз, ещё не видели
            if st.palette.line != text {
                st.palette.said.clear();
                st.palette.line = text.to_string();
            }
            st.palette.drop_old_page(ttl);
            st.palette.moved = false;
            let ask = with(&mut st, |p, around| {
                let ask = p.read_line(around);
                if ask {
                    // найденное по прежней строке пока видно, но бледно; ответ на неё уже не нужен
                    next(&mut p.generation);
                    p.server = Server::Waiting;
                    p.paused = true;
                    p.wants_lists = false;
                    p.open_on_arrival = false;
                } else {
                    p.forget_found();
                }
                ask
            });
            // база — до списка: по короткой строке её группы уже нет, а прежнее в ней бледно
            let look = base::line_changed(&mut st);
            with(&mut st, |p, around| p.arrange(around));
            (ask.then(|| st.palette.pause.unwrap_or(PAUSE)), look)
        };
        self.look_after(look);
        self.tools.search.stop();
        if let Some(pause) = ask {
            let weak = self.window.clone();
            self.tools.search.start(TimerMode::SingleShot, pause, move || {
                if let Some(w) = weak.upgrade() {
                    w.invoke_palette_search();
                }
            });
        }
        self.preview();
        self.show(&w);
    }

    /// Пауза прошла (или Enter её не ждёт): условия строки — запросом, в потоке.
    fn search(&self) {
        let Some(w) = self.window.upgrade() else { return };
        self.tools.search.stop();
        let ready = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            st.palette.paused = false;
            let line = st.palette.line.clone();
            let number = st.palette.number;
            st.palette.wants_lists = number.is_none() && st.finder.waits_for(&line);
            let typed = match number {
                Some(_) => Ok(SearchFilter::default()),
                None => conditions::typed(&line, &SearchFilter::default(), &st.finder.lists()),
            };
            match (st.palette.wants_lists, typed, st.client.clone()) {
                (true, ..) => None,
                (_, Err(why), _) | (_, _, Err(why)) => {
                    st.palette.fail(why);
                    None
                }
                (_, Ok(filter), Ok(client)) => {
                    let chips = conditions::chips(&filter, &st.finder.lists()).into_iter().map(|c| c.text.into()).collect();
                    put(&st.palette.chips, chips);
                    next(&mut st.palette.generation);
                    st.palette.server = Server::Waiting;
                    Some((Query::of(st, client, filter.clone(), number, DEFAULT_SORT), filter, st.palette.generation))
                }
            }
        };
        with(&mut self.state.borrow_mut(), |p, around| p.arrange(around));
        self.preview();
        self.show(&w);
        let Some((query, filter, generation)) = ready else { return };
        let of = move |looked| Answer::Looked { generation, filter: Box::new(filter.clone()), looked };
        let failed = of.clone();
        let fell = move |why| failed(Looked::Page { statuses: None, resolved: Err(why), page: None });
        self.spawn(work::Job::PaletteSearch, move || of(query.run()), fell);
    }

    /// В поток; ответ — в очередь и разбудить окно; упал — ответит `fell`.
    fn spawn(&self, job: work::Job, read: impl FnOnce() -> Answer + Send + 'static, fell: impl FnOnce(String) -> Answer + Send + 'static) {
        let (out, told) = (self.outbox(), self.outbox());
        work(job, move || out.send(read()), move |why| told.send(fell(why)));
    }

    fn outbox(&self) -> Outbox {
        Outbox { window: self.window.clone(), answers: self.tools.answers.clone() }
    }

    fn deliver(&self) {
        let answers = std::mem::take(&mut *self.tools.answers.lock().unwrap_or_else(|e| e.into_inner()));
        for answer in answers {
            self.receive(answer);
        }
    }

    fn receive(&self, answer: Answer) {
        let Some(w) = self.window.upgrade() else { return };
        match answer {
            Answer::Looked { generation, filter, looked } => {
                if !taken(&mut self.state.borrow_mut().palette.generation, generation) {
                    return;
                }
                let arrived = self.take_found(&filter, looked);
                self.read_bases();
                // слой закрыли или спросили о другом — уже не до неё: в списке она будет
                if arrived && w.get_palette_open() && !w.get_dialog_open() {
                    self.show(&w);
                    return self.open();
                }
            }
            Answer::OfBase(answer) => self.base_answered(answer),
            Answer::Bases { generation, places } => {
                let mut st = self.state.borrow_mut();
                if !taken(&mut st.palette.base_generation, generation) {
                    return;
                }
                st.palette.bases = places;
                with(&mut st, |p, around| p.arrange(around));
            }
            Answer::Page { generation, id, changed, me, page } => {
                let mut st = self.state.borrow_mut();
                if st.palette.page_generation != generation || !st.palette.reading {
                    return;
                }
                st.finder.me = st.finder.me.take().or(me);
                if let (Ok(page), Some(changed)) = (&*page, changed) {
                    st.finder.cache(id, changed, page.clone());
                }
                st.palette.reading = false;
                st.palette.page = Some(*page);
                st.palette.page_at = Some(crate::clock::instant());
            }
            // на эту команду уже ответили
            Answer::Base { run, .. } if !self.state.borrow_mut().palette.working.end(run) => return,
            Answer::Base { client, .. } if client.is_closed() => {
                self.state.borrow_mut().palette.said.clear(); // выключили посреди команды: сказать нечего
                App::base_changed(&self.state);
            }
            Answer::Base { command, n, clipboard, account, base, me, answer, failure, .. } => {
                ask::keep(&mut self.state.borrow_mut(), n, failure, me, account);
                let said = ask::said(&self.state, clipboard, answer);
                if command == Command::Export {
                    ask::tell_centre(&mut self.state.borrow_mut(), n, &said, base);
                }
                {
                    let mut st = self.state.borrow_mut();
                    // выбрали уже другую — сказать, о какой это
                    let same = ticket_of(&st).is_some_and(|(id, _)| id == Some(n));
                    st.palette.said = if same { said } else { format!("#{n}: {said}") };
                }
                if command == Command::Export {
                    App::base_changed(&self.state); // пометки здесь и колонка окна поиска
                }
            }
        }
        self.preview();
        self.show(&w);
    }

    /// Ответ на строку — в список. true — это номер, который просили открыть, не дожидаясь.
    fn take_found(&self, filter: &SearchFilter, looked: Looked) -> bool {
        let mut st = self.state.borrow_mut();
        let nested = st.finder.children_note(filter);
        with(&mut st, |p, around| {
            let open = std::mem::take(&mut p.open_on_arrival) && matches!(looked, Looked::Number(_));
            p.results = Results::default();
            p.bases.clear();
            p.notes.clear();
            match looked {
                Looked::Number(row) => {
                    p.results.rows.push(*row);
                    p.results.total = 1;
                    p.server = Server::Done;
                }
                Looked::Page { resolved: Err(why), .. } | Looked::Page { page: Some(Err(why)), .. } => p.fail(why),
                Looked::Page { resolved: Ok(r), page: Some(Ok(page)), .. } => {
                    p.results.add_page(page, &r.query);
                    p.notes = r.notes;
                    p.notes.extend(nested);
                    p.notes.extend(Some(p.results.warning.clone()).filter(|w| !w.is_empty()));
                    p.server = Server::Done;
                }
                // условия поняты — страницу спрашивали всегда
                Looked::Page { resolved: Ok(_), page: None, .. } => p.fail(String::new()),
            }
            p.arrange(around);
            open
        })
    }

    /// Что из найденного в базе знаний: файлы ищутся в её папке, в потоке (она может быть и на сетевом диске).
    fn read_bases(&self) {
        let (generation, rows, dir) = {
            let mut st = self.state.borrow_mut();
            if st.palette.results.rows.is_empty() {
                return;
            }
            next(&mut st.palette.base_generation);
            (st.palette.base_generation, st.palette.results.rows.clone(), st.settings.knowledge_path(&st.data_dir))
        };
        let of = move |places| Answer::Bases { generation, places };
        let look = move || of(rows.iter().map(|r| r.id).zip(places_in_base(&dir, &rows)).collect());
        self.spawn(work::Job::PalettePlaces, look, move |_| of(HashMap::new())); // не узнали — пометок нет
    }

    /// Просмотр — о выбранной: та же — ничего; из памяти — сразу; иначе — читать после паузы, пока стрелки идут мимо.
    fn preview(&self) {
        let pause = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            if st.palette.selected == st.palette.shown {
                return;
            }
            let p = &mut st.palette;
            // сказанное — о прежней строке; просмотр начат заново (`shown` нет) — строка та же
            if !p.working.on() && p.shown.is_some() {
                p.said.clear();
            }
            p.shown = p.selected.clone();
            next(&mut p.page_generation);
            (p.page, p.file, p.reading) = (None, None, false);
            if let Some(Pick::Base(id)) = p.shown {
                p.reading = true;
                let generation = p.page_generation;
                drop(guard);
                self.tools.read.stop();
                return self.read_file(id, generation);
            }
            let cached = match &st.palette.shown {
                Some(Pick::Ticket(id)) => st.palette.found(*id).and_then(|row| st.finder.cached(row)),
                _ => None,
            };
            let has_number = ticket_of(st).is_some_and(|(id, _)| id.is_some());
            st.palette.reading = cached.is_none() && has_number && st.client.is_ok();
            st.palette.page_at = cached.is_some().then(crate::clock::instant);
            st.palette.page = cached.map(Ok);
            st.palette.reading.then(|| st.finder.preview_pause())
        };
        self.tools.read.stop();
        if let Some(pause) = pause {
            let weak = self.window.clone();
            self.tools.read.start(TimerMode::SingleShot, pause, move || {
                if let Some(w) = weak.upgrade() {
                    w.invoke_palette_read();
                }
            });
        }
    }

    /// Пауза просмотра прошла: карточка и переписка — в потоке.
    fn read(&self) {
        let (job, id, changed, generation) = {
            let st = self.state.borrow();
            let Ok(client) = st.client.clone() else { return };
            let row = match &st.palette.shown {
                Some(Pick::Ticket(id)) => st.palette.found(*id).cloned(),
                _ => None,
            };
            let (id, changed) = match (&row, ticket_of(&st)) {
                (Some(row), _) => (row.id, row.changed),
                (None, Some((Some(id), _))) => (id, None),
                _ => return,
            };
            let job = row.map_or_else(|| TextJob::of_number(&st, client.clone(), id), |row| TextJob::of(&st, client.clone(), row));
            (job, id, changed, st.palette.page_generation)
        };
        let of = move |(me, page)| Answer::Page { generation, id, changed, me, page: Box::new(page) };
        self.spawn(work::Job::PalettePreview, move || of(job.run()), move |why| of((None, Err(why))));
    }

    fn key(&self, key: &str) {
        let Some(w) = self.window.upgrade() else { return };
        let alone = self.state.borrow().alone();
        match key {
            // этих действий без Интрасервиса нет — и клавиш у них тоже
            "add" | "export" | "ask" | "tab" if alone => return,
            "open" => return self.open(),
            // двойной щелчок: оба — по одной строке
            "twice" => {
                let same = {
                    let [first, second] = &self.state.borrow().palette.clicked;
                    first == second
                };
                if same {
                    self.open();
                }
                return;
            }
            "add" => self.add(&w),
            "export" => self.base(Command::Export),
            "ask" => self.base(Command::Ask),
            "browse" => self.browse(),
            "tab" => {
                let line = {
                    let st = self.state.borrow();
                    conditions::complete(&st.palette.line, &st.finder.lists())
                };
                if let Some(line) = line {
                    w.set_palette_line(line.as_str().into());
                    return self.edited(&line);
                }
            }
            _ => {
                let by = match key {
                    "up" => -1,
                    "down" => 1,
                    "page-up" => -(PAGE as isize),
                    "page-down" => PAGE as isize,
                    _ => return,
                };
                self.state.borrow_mut().palette.walk(by);
            }
        }
        self.preview();
        self.show(&w);
    }

    /// Щелчок по строке: показать её.
    fn pick(&self, index: i32) {
        let Some(w) = self.window.upgrade() else { return };
        {
            let mut st = self.state.borrow_mut();
            let Some(pick) = usize::try_from(index).ok().and_then(|i| st.palette.picks.get(i).cloned().flatten()) else { return };
            let last = st.palette.clicked[1].take();
            st.palette.clicked = [last, Some(pick.clone())];
            if pick == Pick::More {
                drop(st);
                return self.expand(false);
            }
            st.palette.look_at(pick);
        }
        self.preview();
        self.show(&w);
    }

    /// Enter: карточка — на доске, чужая — в окне поиска; выбирать нечего — спросить сервер сразу, а номер и открыть, как придёт.
    fn open(&self) {
        let Some(w) = self.window.upgrade() else { return };
        let (selected, key, line) = {
            let st = self.state.borrow();
            let selected = st.palette.selected.clone();
            let key = match &selected {
                Some(Pick::Card(key)) => Some(key.clone()),
                Some(Pick::Ticket(id) | Pick::Base(id)) => st.board.all().find(|t| t.intraservice_id == Some(*id)).map(|t| t.id.clone()),
                _ => None,
            };
            (selected, key, st.palette.line.clone())
        };
        let words = match (selected, key) {
            (_, Some(key)) => {
                w.set_palette_open(false);
                w.invoke_select(key.as_str().into());
                return w.set_reveal(true);
            }
            (Some(Pick::More), _) => return self.expand(true),
            // без сервера окно поиска ничего не покажет — сам файл
            (Some(Pick::Base(id)), _) if no_server(&self.state.borrow()) => {
                self.open_file(id);
                return self.show(&w);
            }
            (Some(Pick::Ticket(id) | Pick::Base(id)), _) => id.to_string(),
            (Some(Pick::All), _) => line,
            _ => return self.hurry(),
        };
        w.set_palette_open(false);
        if let Some(s) = self.finder.upgrade() {
            App::show_search_in(&s, &self.state, &self.finder_inbox, Some(&words));
        }
    }

    /// «ещё N в базе»: все. Щелчок выбора не меняет, `Enter` — по самой строке: выбор — на первой из открывшихся.
    fn expand(&self, by_key: bool) {
        let Some(w) = self.window.upgrade() else { return };
        with(&mut self.state.borrow_mut(), |p, around| {
            let at = p.picks.iter().position(|x| *x == Some(Pick::More));
            p.base.expand();
            p.arrange(around);
            if let Some(Some(pick)) = at.filter(|_| by_key).and_then(|i| p.picks.get(i).cloned()) {
                p.look_at(pick);
            }
        });
        self.preview();
        self.show(&w);
    }

    /// Enter раньше ответа.
    fn hurry(&self) {
        let ask = {
            let mut st = self.state.borrow_mut();
            st.palette.open_on_arrival = true; // сработает, только если придёт заявка по номеру (`take_found`)
            // не вышло в прошлый раз — ещё раз; ответ уже в пути — второй раз не спрашивать
            st.palette.paused || matches!(st.palette.server, Server::Failed(_))
        };
        if ask {
            self.search();
        }
    }

    /// Ctrl+B: наверх «Входящих»; слой остаётся — рядом могут быть ещё.
    fn add(&self, w: &MainWindow) {
        let key = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let row = match &st.palette.selected {
                Some(Pick::Ticket(id)) if !st.board.numbers().contains(id) => st.palette.found(*id).cloned(),
                Some(Pick::Base(id)) if !st.board.numbers().contains(id) => {
                    if st.client.is_err() {
                        return; // без API у карточки не будет ни ссылки, ни статуса
                    }
                    st.palette.base.hit(*id).map(|h| intraservice::Found { id: h.id, name: h.title.clone(), ..Default::default() })
                }
                Some(Pick::Ticket(_) | Pick::Base(_) | Pick::Card(_)) => {
                    st.palette.said = "Уже на доске".into();
                    return;
                }
                _ => return,
            };
            if st.store.is_none() {
                st.palette.said = ADD_READ_ONLY.into();
                return;
            }
            let Some(row) = row else { return };
            st.palette.said = format!("На доске, {}", st.settings.columns().within(Status::Inbox, "во «Входящих»"));
            st.palette.moved = true; // карточка может встать в группу «На доске» — выбор остаётся на этой заявке
            App::put_on_board(st, &row)
        };
        App::changed_all(w, &self.state, &self.save_timer, Scope::Board, std::slice::from_ref(&key));
        App::sync_new(w, &self.state, &self.inbox, &[key]);
    }

    /// Ctrl+E и Ctrl+Enter — то же, что кнопки панели; вторая, пока идёт первая, не начинается.
    fn base(&self, command: Command) {
        let (run, job, n, clipboard, account, base) = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let Some((id, url)) = ticket_of(st).filter(|_| !st.palette.working.on()) else { return };
            if let Some(why) = ask::refusal(st, id, command) {
                st.palette.said = why;
                return;
            }
            let (Some(n), Ok(client)) = (id, st.client.clone()) else { return };
            st.palette.said = ask::started(command).into();
            let run = st.palette.working.start();
            (run, Job::of(st, client, n, url), n, (st.outside.clipboard_sequence)(), st.sync.generation, st.centre.base())
        };
        let client = job.client();
        let of = move |(me, answer, failure)| {
            let client = client.clone();
            Answer::Base { run, client, command, n, clipboard, account, base, me, answer, failure }
        };
        let failed = of.clone();
        self.spawn(work::Job::PaletteCommand, move || of(job.run(command)), move |why| failed((None, ask::Answer::Text(why), None)));
    }

    fn browse(&self) {
        let ticket = ticket_of(&self.state.borrow());
        match ticket {
            Some((_, url)) if panel::is_web(&url) => App::open_web(&self.state, &url),
            Some(_) => {
                let mut st = self.state.borrow_mut();
                st.palette.said = if st.alone() { "у задачи нет ссылки" } else { "у заявки нет ссылки" }.into();
            }
            None => {}
        }
    }

    /// Другой сервер или учётная запись: найденное и прочитанное — о прежних; открытый слой спрашивает новый.
    pub(super) fn forget(&self) {
        {
            let mut st = self.state.borrow_mut();
            let p = &mut st.palette;
            next(&mut p.page_generation);
            (p.selected, p.shown, p.page, p.reading) = (None, None, None, false);
            if !p.working.on() {
                p.said.clear();
            }
            p.forget_found();
        }
        let Some(w) = self.window.upgrade() else { return };
        let line = self.state.borrow().palette.line.clone();
        if w.get_palette_open() {
            if let Some(s) = self.finder.upgrade() {
                App::read_references(&s, &self.state, &self.finder_inbox);
            }
            self.edited(&line);
        }
    }

    /// Выбранная строка и просмотр — в окно.
    fn show(&self, w: &MainWindow) {
        let st = self.state.borrow();
        let p = &st.palette;
        let index = p.picks.iter().position(|x| x.is_some() && *x == p.selected);
        let about = p.page_generation as i32; // лишь бы другое число у другого просмотра
        let mut data = PaletteData { selected: index.map_or(-1, |i| i as i32), about, said: p.said.as_str().into(), ..Default::default() };
        let on_board = match &p.selected {
            Some(Pick::Card(_)) => true,
            Some(Pick::Ticket(id) | Pick::Base(id)) => st.board.numbers().contains(id),
            _ => false,
        };
        match &p.selected {
            Some(Pick::Card(key)) => {
                if let Some(t) = st.board.find(key) {
                    let title = if t.title.trim().is_empty() { "без названия" } else { t.title.as_str() };
                    data.title = if t.intraservice_id.is_some() { format!("{} {title}", t.number()) } else { title.to_string() }.into();
                    let status = t.external_status.clone().unwrap_or_default();
                    let meta = [st.settings.columns().title(t.status).to_string(), t.context(), status.trim().to_string()];
                    data.meta = meta.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ").into();
                    data.description = t.description.trim().into();
                    if let Some(n) = t.notes.first().filter(|_| t.intraservice_id.is_none() || st.alone()) {
                        data.note_head = format!("Последняя заметка · {}", panel::shown(&n.created_at)).into();
                        data.note = n.text.as_str().into();
                    }
                }
            }
            Some(Pick::Ticket(id)) => {
                if let Some(f) = p.found(*id) {
                    data.title = format!("#{} {}", f.id, f.name).into();
                    data.meta = search::about(f).into();
                    data.description = f.description.as_deref().or(f.cut_description.as_deref()).unwrap_or_default().trim().into();
                }
            }
            Some(Pick::Base(id)) => {
                if let Some(hit) = p.base.hit(*id) {
                    data.title = format!("#{} {}", hit.id, hit.title).into();
                    let service = p.file.as_ref().and_then(|f| f.as_ref().ok()).map_or("", |f| f.service.as_str());
                    data.meta = base::meta(hit, service).into();
                }
                match &p.file {
                    Some(Ok(file)) => {
                        data.description = file.description.trim().into();
                        data.talk = ModelRc::new(VecModel::from(file.talk.iter().map(base::talk).collect::<Vec<_>>()));
                        data.pictures = file.pictures.as_str().into();
                    }
                    Some(Err(why)) => data.failed = (*why).into(),
                    None => {}
                }
            }
            Some(Pick::More) => data.title = "База знаний".into(),
            Some(Pick::All) => {
                data.title = "Все результаты".into();
                data.description = "Откроется окно «Поиск заявок» с этой же строкой: весь список, галочки и выгрузка в базу знаний.".into();
            }
            None => {}
        }
        match &p.page {
            Some(Ok(page)) => {
                data.description = page.description.as_str().into();
                if let Some((c, text)) = page.comments.iter().find_map(|c| Some((c, c.text.as_ref()?))) {
                    let when = c.date.map_or("—".to_string(), |d| d.format("%d.%m.%Y %H:%M").to_string());
                    data.note_head = format!("Последний комментарий · {} · {when}", c.author).into();
                    data.note = text.trim().into();
                }
            }
            Some(Err(e)) => data.failed = format!("Не удалось прочитать заявку:\n{e}").into(),
            None => data.busy = p.reading,
        }
        let ticket = ticket_of(&st);
        let numbered = ticket.as_ref().is_some_and(|(id, _)| id.is_some());
        data.open_label = match &p.selected {
            Some(_) if on_board => "Открыть на доске",
            Some(Pick::More) => "Показать все",
            Some(Pick::Base(_)) if no_server(&st) => "Открыть файл заявки",
            Some(_) => "Открыть в окне поиска",
            None => "",
        }
        .into();
        let writable = st.store.is_some();
        data.can_add = matches!(p.selected, Some(Pick::Ticket(_) | Pick::Base(_))) && !on_board && writable && st.client.is_ok();
        data.can_export = numbered && writable && !p.working.on();
        data.can_ask = numbered && !p.working.on();
        data.can_browse = ticket.is_some_and(|(_, url)| panel::is_web(&url));
        w.set_palette(data);
    }
}

impl App {
    /// Пауза после буквы перед поиском по базе знаний (проверки ставят ноль); боевая — `INDEX_PAUSE`.
    pub fn use_index_pause(&self, pause: Duration) {
        self.state.borrow_mut().palette.index_pause = Some(pause);
    }

    /// Справочники или база знаний сменились: открытый быстрый поиск — заново (`Desk::refresh`).
    pub(super) fn tell_quick_search(state: &Rc<RefCell<State>>) {
        let board = state.borrow().main.upgrade();
        if let Some(w) = board {
            w.invoke_palette_refresh();
        }
    }

    pub(super) fn desk(&self) -> Desk {
        Desk {
            window: self.window.as_weak(),
            finder: self.finder.as_weak(),
            state: self.state.clone(),
            inbox: self.inbox.clone(),
            finder_inbox: self.finder_inbox.clone(),
            save_timer: self.save_timer.clone(),
            tools: self.palette_tools.clone(),
        }
    }

    pub(super) fn wire_palette(&self) {
        let w = &self.window;
        {
            let st = self.state.borrow();
            w.set_palette_rows(ModelRc::from(st.palette.rows.clone()));
            w.set_palette_chips(ModelRc::from(st.palette.chips.clone()));
        }
        let desk = self.desk();
        w.on_open_palette(move || desk.toggle());
        let desk = self.desk();
        w.on_palette_edited(move |text| desk.edited(&text));
        let desk = self.desk();
        w.on_palette_key(move |key| desk.key(&key));
        let desk = self.desk();
        w.on_palette_pick(move |i| desk.pick(i));
        let desk = self.desk();
        w.on_palette_search(move || desk.search());
        let desk = self.desk();
        w.on_palette_read(move || desk.read());
        let desk = self.desk();
        w.on_palette_base(move || desk.look_in_base());
        let desk = self.desk();
        w.on_palette_refresh(move || {
            // сменилась база или её папка: указатель — к ней; закрытый слой сделает это, когда откроют
            if desk.window.upgrade().is_some_and(|w| w.get_palette_open()) {
                desk.refresh_index();
            }
            desk.refresh();
        });
        let desk = self.desk();
        w.on_palette_deliver(move || desk.deliver());
    }
}
