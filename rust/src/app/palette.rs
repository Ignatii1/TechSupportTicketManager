//! Быстрый поиск поверх доски (Ctrl+K, 1.4.0; `ui/palette.slint`): строка → карточки доски сразу и заявки Интрасервиса после паузы,
//! просмотр выбранной и действия над ней. Решения — `docs/HISTORY.md` 2026-12-23. Правила строки — `conditions.rs`, запрос и чтение
//! заявки — те же, что у окна поиска (`finder::{Query, TextJob}`), база знаний — что у панели (`ask::Job`).

use super::ask::{Command, Job};
use super::finder::{ADD_READ_ONLY, Found as FinderAnswer, Looked, Page, Query, TextJob};
use super::*;
use crate::conditions;
use crate::diagnostics::{self, Use};
use crate::export::ask::{Place, places_in_base};
use crate::intraservice::query::DEFAULT_SORT;
use crate::search::{self, Results, SearchFilter};
use crate::{PaletteData, PaletteRow, SearchWindow};

mod base;
mod list;
use base::{Base, BaseAnswer, FilePage};
pub(super) use list::Palette;
use list::*;

/// Пауза после последней буквы: сервер спрашивается один раз на слово, а не на каждую букву.
const PAUSE: Duration = Duration::from_millis(400);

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

impl Answer {
    /// Вышла ли работа, что принесла этот ответ.
    fn done(&self) -> work::Done {
        match self {
            Answer::Looked { looked, .. } => looked.done(),
            Answer::Page { page, .. } => work::first([page.as_ref().as_ref().err()]),
            Answer::Base { answer, .. } => ask::went(answer),
            Answer::OfBase(BaseAnswer::Found { found, .. }) => work::first([found.as_ref().err()]),
            // нет файла заявки — ответ о заявке; об указателе его работа говорит сама
            Answer::Bases { .. } | Answer::OfBase(BaseAnswer::Reading { .. } | BaseAnswer::Refreshed { .. } | BaseAnswer::File { .. }) => {
                Ok(())
            }
        }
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
        diagnostics::used(Use::Palette);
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
        let run = move || {
            let answer = read();
            let done = answer.done();
            out.send(answer);
            done
        };
        work(job, run, move |why| told.send(fell(why)));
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
