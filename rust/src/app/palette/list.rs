//! Быстрый поиск: что в списке и что выбрано — по строке, доске, базе и ответу сервера. Потоки и окно — в `palette.rs`.

use super::*;

/// Столько карточек доски показано: под ними — найденное на сервере, оно не должно уехать за край.
pub(super) const BOARD_ROWS: usize = 6;

/// На сколько строк двигают PageUp и PageDown.
pub(super) const PAGE: usize = 8;

/// Виды строк (`PaletteRow.kind`).
pub(super) const HEAD: i32 = 0;

pub(super) const TICKET: i32 = 1;

pub(super) const NOTE: i32 = 2;

pub(super) const ALL: i32 = 3;

/// Что за строкой списка; выбор помнит её саму, а не место: список меняется под ним.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Pick {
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
pub(super) enum Server {
    /// Спрашивать нечего: строка пуста, коротка или её номер уже на доске.
    #[default]
    Idle,
    /// Ждём паузу, справочник или ответ.
    Waiting,
    Done,
    /// Условие не понято, нет API или ответ — ошибка.
    Failed(String),
}

/// Строка списка и что она открывает; None — заголовок или пояснение.
pub(super) type Row = (PaletteRow, Option<Pick>);

pub(super) fn line(kind: i32, title: String) -> Row {
    (PaletteRow { kind, title: title.into(), ..Default::default() }, None)
}

#[derive(Default)]
pub(in crate::app) struct Palette {
    /// Своя пауза у проверок окна (`App::use_palette_pause`).
    pub(in crate::app) pause: Option<Duration>,
    pub(super) line: String,
    /// Номер, если строка — он (или ссылка): нужна эта заявка, а не те, что её упоминают.
    pub(super) number: Option<i32>,
    /// Подошедшие карточки доски — ключами, все; показаны первые `BOARD_ROWS`.
    pub(super) board: Vec<String>,
    pub(super) server: Server,
    /// Строка сменилась — у ответа на прежнюю другой номер.
    pub(super) generation: u64,
    /// Пауза ещё идёт (а не ответ): Enter спросит, не дожидаясь.
    pub(super) paused: bool,
    /// Условие строки ждёт справочник.
    pub(super) wants_lists: bool,
    /// Enter раньше ответа на номер: придёт — открыть.
    pub(super) open_on_arrival: bool,
    pub(super) results: Results,
    pub(super) notes: Vec<String>,
    pub(super) chips: Rc<VecModel<SharedString>>,
    pub(super) bases: HashMap<i32, Place>,
    pub(super) base_generation: u64,
    pub(super) rows: Rc<VecModel<PaletteRow>>,
    /// Что за каждой строкой `rows`; None — заголовок и пояснение.
    pub(super) picks: Vec<Option<Pick>>,
    pub(super) selected: Option<Pick>,
    /// Выбор сдвинул человек: ответ сервера его не трогает.
    pub(super) moved: bool,
    /// Чей просмотр: выбор сменился — он о другой.
    pub(super) shown: Option<Pick>,
    pub(super) page: Option<Result<Page, String>>,
    /// Просмотр заявки базы: прочитан — или почему нет.
    pub(super) file: Option<Result<FilePage, &'static str>>,
    /// Чтения файла, на которые ещё не ответили: ту же заявку перечитывают, не сбивая просмотра.
    pub(super) files: Runs,
    /// Когда она прочитана.
    pub(super) page_at: Option<Instant>,
    pub(super) reading: bool,
    pub(super) page_generation: u64,
    pub(super) said: String,
    /// Идёт «В базу знаний» или «Спросить базу знаний».
    pub(super) working: Runs,
    pub(super) base: Base,
    /// Пауза перед поиском по базе знаний; None — `INDEX_PAUSE`.
    pub(super) index_pause: Option<Duration>,
    /// На что пришлись два последних щелчка: список под мышью мог сдвинуться, и второй — уже о другой строке.
    pub(super) clicked: [Option<Pick>; 2],
}

impl Palette {
    /// Карточки под строку и что с сервером — заново. true — его надо спросить.
    pub(super) fn read_line(&mut self, st: &Around) -> bool {
        self.find_cards(st);
        let id = self.number;
        let on_board = id.is_some_and(|id| st.on_board.contains(&id));
        let words = conditions::words(&self.line).join(" ").encode_utf16().count();
        let conditions = conditions::typed(&self.line, &SearchFilter::default(), &st.lists)
            .map_or(true, |f| SearchFilter { words: String::new(), ..f } != SearchFilter::default());
        !st.alone && !on_board && (id.is_some() || words >= search::MIN_WORDS || conditions)
    }

    pub(super) fn find_cards(&mut self, st: &Around) {
        self.number = conditions::number_of(&self.line, st.parser);
        let words = if st.alone { conditions::plain_words(&self.line) } else { conditions::words(&self.line) };
        self.board = st.board.mentioning(&words, self.number).iter().map(|t| t.id.clone()).collect();
    }

    /// Найденного на сервере больше нет.
    pub(super) fn forget_found(&mut self) {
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

    pub(super) fn fail(&mut self, why: String) {
        self.forget_found();
        self.server = Server::Failed(why);
    }

    /// Что говорит сервер: ход, отказ или найденное (`found` — чего нет выше). `nothing` — и выше ничего нет.
    pub(super) fn server_rows(&self, alone: bool, nothing: bool, in_base: bool, found: Vec<Row>) -> Vec<Row> {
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
    pub(super) fn arrange(&mut self, st: &Around) {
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
    pub(super) fn place_of(&self, id: i32, on_board: &HashSet<i32>) -> (&'static str, i32) {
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
    pub(super) fn choose(&mut self, board: &Board) {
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
    pub(super) fn walk(&mut self, by: isize) {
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
    pub(super) fn look_at(&mut self, pick: Pick) {
        self.selected = Some(pick);
        self.moved = true;
        self.open_on_arrival = false;
    }

    /// Просмотр не прочитался или прочитан давно — при случае прочитать снова.
    pub(super) fn drop_old_page(&mut self, ttl: Duration) {
        if matches!(self.page, Some(Err(_))) || self.page.is_some() && self.page_at.is_none_or(|at| at.elapsed() >= ttl) {
            self.shown = None;
        }
    }

    pub(super) fn found(&self, id: i32) -> Option<&intraservice::Found> {
        self.results.rows.iter().find(|f| f.id == id)
    }
}

/// Что палитре нужно знать о доске и окне поиска — взято рядом с ней, чтобы править её саму.
pub(super) struct Around<'a> {
    pub(super) board: &'a Board,
    pub(super) on_board: &'a HashSet<i32>,
    pub(super) parser: &'a LinkParser,
    pub(super) lists: conditions::Lists<'a>,
    pub(super) columns: &'a Columns,
    /// Интрасервис выключен: ищем только по доске и базе знаний.
    pub(super) alone: bool,
    /// Есть кого спрашивать: клиент настроен.
    pub(super) server: bool,
}

/// Палитру — с тем, что вокруг неё.
pub(super) fn with<T>(st: &mut State, act: impl FnOnce(&mut Palette, &Around) -> T) -> T {
    let (on_board, columns, alone, server) = (st.board.numbers(), st.settings.columns(), st.alone(), st.client.is_ok());
    let State { palette, board, finder, parser, .. } = st;
    act(palette, &Around { board, on_board: &on_board, parser, lists: finder.lists(), columns: &columns, alone, server })
}

/// Спрашивать некого: API не настроен или на эту строку сервер не ответил.
pub(super) fn no_server(st: &State) -> bool {
    st.client.is_err() || matches!(st.palette.server, Server::Failed(_))
}

/// Заявка выбранной строки: номер (нет — у карточки без номера) и ссылка.
pub(super) fn ticket_of(st: &State) -> Option<(Option<i32>, String)> {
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
