//! Два вида доски (1.17.0): прежний, по колонкам карточек, и по ходу. Кто где стоит, рисование, стрелки и перенос спрашивают здесь — и о виде
//! не знают. Здесь же строка «Ход» панели, пункты хода в меню карточки и уведомление «Вернуться к заявке». Кому стоять в какой колонке по ходу
//! и что значит туда положить, решает `crate::turns`.

use super::*;
use crate::autosync::news::{Click, Note, one_line};
use crate::diagnostics::{self, Use};
use crate::turns::{self, Act, Side};
use crate::{DayData, TurnData};
use chrono::NaiveDate;

/// Слова пустой колонки «Мой ход».
const NO_TURNS: &str = "Ваших ходов нет — все ждут ответа.";

/// Что рука сделала с карточкой: в какую колонку доски перенесла, что с её ходом; вернула из «Готово» по ходу — и то и другое.
pub(super) struct Hand {
    pub to: Option<Status>,
    pub turn: Option<Naming>,
}

/// Ход рукой: мой, ждём (до дня — отложили), названное снято.
pub(super) enum Naming {
    Mine,
    Wait(Option<NaiveDate>),
    Forget,
}

impl From<Act> for Hand {
    fn from(act: Act) -> Hand {
        let named = |ours: bool| Some(if ours { Naming::Mine } else { Naming::Wait(None) });
        match act {
            Act::Name { ours } => Hand { to: None, turn: named(ours) },
            Act::Finish => Hand { to: Some(Status::Done), turn: None },
            Act::Reopen { to, ours } => Hand { to: Some(to), turn: named(ours) },
        }
    }
}

impl State {
    /// Доска стоит по ходу. В своём режиме — нет, ждать в нём некого; выбор остаётся в настройках.
    pub(super) fn by_turn(&self) -> bool {
        self.settings.board_by_turn && !self.alone()
    }

    fn side(&self, t: &Ticket, today: NaiveDate) -> Side {
        self.silence.place(t, today, &self.settings).side
    }

    /// Карточки каждой колонки, видимые сейчас, сверху вниз.
    pub(super) fn shown(&self, now: Date) -> [Vec<&Ticket>; 4] {
        let rules = self.settings.rules();
        if self.by_turn() {
            let place = |t: &Ticket| self.silence.place(t, now.date_naive(), &self.settings);
            turns::columns(&self.board, now, rules, &self.filter, &place)
        } else {
            Status::ALL.map(|status| self.board.visible(status, now, rules, &self.filter))
        }
    }

    /// Карточка на экране в (колонка, строка) `at`, а место ей по ходу уже другое. Отбор её спрятал бы — пусть стоит, пока он не сменится:
    /// из найденных карточка не уходит, пока правят её название.
    pub(super) fn strayed(&self, key: &str, at: (usize, usize), now: Date) -> bool {
        let place = |(i, cards): (usize, &Vec<&Ticket>)| Some((i, cards.iter().position(|t| t.id == key)?));
        self.shown(now).iter().enumerate().find_map(place).is_some_and(|place| place != at)
    }

    /// Колонка `i` без самих карточек; `shown` — видимые в ней.
    pub(super) fn head(&self, i: usize, shown: &[&Ticket], now: Date) -> ColumnData {
        let head =
            if self.by_turn() { self.side_head(Side::ALL[i], shown, now.date_naive()) } else { self.status_head(Status::ALL[i], now) };
        ColumnData { count: shown.len() as i32, ..head }
    }

    fn status_head(&self, status: Status, now: Date) -> ColumnData {
        let rules = self.settings.rules();
        ColumnData {
            title: self.settings.columns().title(status).into(),
            hint: Board::hint(status, rules, &self.filter).into(),
            overloaded: self.board.overloaded(status, now, rules, &self.filter),
            // во «Входящих» карточек нет совсем (отбор их не прячет), а на доске они есть
            empty_hint: status == Status::Inbox && !self.board.is_empty() && self.board.all().all(|t| t.status != Status::Inbox),
            accepts: true,
            ..ColumnData::default()
        }
    }

    fn side_head(&self, side: Side, shown: &[&Ticket], today: NaiveDate) -> ColumnData {
        let marked = |words: &str, wanted: fn(&Turn) -> bool| {
            let mark = |t: &&&Ticket| self.silence.place(t, today, &self.settings).mark.as_ref().is_some_and(wanted);
            let n = shown.iter().filter(mark).count();
            if n == 0 { String::new() } else { format!("{words}: {n}") }
        };
        let hint = match side {
            Side::Mine => marked("посмотреть", |mark| matches!(mark, Turn::Wrote { .. })),
            Side::Waiting => marked("с датой", |mark| matches!(mark, Turn::Waits { until: Some(_), .. })),
            Side::Silent => format!("от {} д", self.settings.silent_days),
            Side::Done => Board::hint(Status::Done, self.settings.rules(), &self.filter),
        };
        // моих нет на всей доске, а не только при отборе, и открытые есть: без них и ждать некого
        let any = |wanted: fn(Side) -> bool| self.board.all().any(|t| wanted(self.side(t, today)));
        let no_turns = side == Side::Mine && !any(|side| side == Side::Mine) && any(|side| side != Side::Done);
        ColumnData {
            title: side.title().into(),
            hint: hint.into(),
            empty_hint: no_turns,
            empty_text: NO_TURNS.into(),
            accepts: side != Side::Silent,
            ordered: true,
            ..ColumnData::default()
        }
    }

    /// ←/→: карточка — в соседнюю колонку; None — дальше некуда.
    pub(super) fn shifted(&self, key: &str, delta: i32) -> Option<Hand> {
        let t = self.board.find(key)?;
        if self.by_turn() {
            let from = self.side(t, now().date_naive());
            Some(turns::act(from, turns::stepped(from, delta)?)?.into())
        } else {
            Some(Hand { to: Some(Board::shifted(t.status, delta)?), turn: None })
        }
    }

    /// «Мой ход» и «Ждём» в панели и в меню карточки: то же, что положить её в эту колонку хода; None — она там и стоит.
    fn named(&self, key: &str, ours: bool) -> Option<Hand> {
        let from = self.side(self.board.find(key)?, now().date_naive());
        Some(turns::act(from, if ours { Side::Mine } else { Side::Waiting })?.into())
    }

    /// Строка «Ход» панели: чей ход, что о нём сказано и что рукой уже названо; у «Готово» её нет.
    pub(super) fn turn_row(&self, t: &Ticket, today: NaiveDate) -> TurnData {
        let hand = self.silence.named(t).filter(|named| named.hand);
        let until = hand.as_ref().and_then(|named| named.until);
        TurnData {
            there: t.status != Status::Done,
            waits: self.side(t, today) != Side::Mine,
            line: self.silence.said(t, today, &self.settings).into(),
            by_hand: hand.is_some(),
            until: until.map_or_else(String::new, |day| format!("до {}", day.format("%d.%m"))).into(),
        }
    }
}

/// Пора вернуться: к одной — её номер и название, к нескольким — номера; у карточки без номера вместо него название.
fn comeback(due: &[&Ticket], alone: bool) -> Note {
    let title = |t: &Ticket| one_line(if t.title.trim().is_empty() { "без названия" } else { &t.title }, 60);
    let number = |t: &Ticket| t.intraservice_id.map(|_| t.number());
    match due {
        [t] => Note {
            title: number(t).map_or("Вернуться к задаче".into(), |number| format!("Вернуться к заявке {number}")),
            text: title(t),
            click: Some(Click::Reveal(t.id.clone())),
        },
        // щелчок по нескольким — доска: она и так выходит на экран
        _ => Note {
            title: format!("Вернуться к {}: {}", if alone { "задачам" } else { "заявкам" }, due.len()),
            text: due.iter().map(|t| number(t).unwrap_or_else(|| title(t))).collect::<Vec<_>>().join(", "),
            click: None,
        },
    }
}

impl App {
    /// Кнопка «По ходу» и клавиша V: другой вид — сразу и в настройки; карточки и сервер ни при чём.
    pub fn set_by_turn(&self, on: bool) {
        App::show_by_turn(&self.state, on);
    }

    fn show_by_turn(state: &Rc<RefCell<State>>, on: bool) {
        let mut st = state.borrow_mut();
        st.settings.board_by_turn = on;
        autosync::save_settings(&mut st);
        App::refresh_in(&mut st, now());
    }

    pub(super) fn wire_turns(&self) {
        let state = self.state.clone();
        self.window.on_toggle_by_turn(move || {
            let on = !state.borrow().settings.board_by_turn;
            if on {
                diagnostics::used(Use::ByTurn);
            }
            App::show_by_turn(&state, on);
        });

        // строка «Ход» и меню карточки: оба — о выбранной (правая кнопка её сначала выбирает)
        let (weak, state, inbox, timer) = (self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        let by_hand = Rc::new(move |hand: Hand| {
            let Some(w) = weak.upgrade() else { return };
            App::move_by_hand(&w, &state, &inbox, &timer, &w.get_selected_key(), hand);
            // по ходу карточка переехала — глаза за ней
            if state.borrow().by_turn() {
                w.set_reveal(true);
            }
        });
        let turn = self.window.global::<CardTurn>();
        let (weak, state, name) = (self.window.as_weak(), self.state.clone(), by_hand.clone());
        turn.on_name(move |ours| {
            let Some(w) = weak.upgrade() else { return };
            let hand = state.borrow().named(&w.get_selected_key(), ours);
            if let Some(hand) = hand {
                name(hand);
            }
        });
        let (weak, put_off) = (self.window.as_weak(), by_hand.clone());
        turn.on_put_off(move |day| match turns::typed_day(&day, now().date_naive()) {
            Ok(day) => {
                put_off(Hand { to: None, turn: Some(Naming::Wait(Some(day))) });
                if let Some(w) = weak.upgrade() {
                    w.invoke_close_days();
                }
                SharedString::new()
            }
            Err(why) => why.into(),
        });
        turn.on_forget(move || by_hand(Hand { to: None, turn: Some(Naming::Forget) }));
        let weak = self.window.as_weak();
        // программа живёт днями: «завтра» — от сегодня, а не от запуска
        turn.on_offer_days(move || {
            let Some(w) = weak.upgrade() else { return };
            let days = turns::days_ahead(now().date_naive()).into_iter();
            let days = days.map(|d| DayData { label: d.label.into(), day: d.day.format("%d.%m.%Y").to_string().into() });
            w.global::<CardTurn>().set_days(ModelRc::new(days.collect::<VecModel<_>>()));
        });
    }

    /// Настал день, до которого откладывали: о каждой карточке — раз за запуск, сколько бы их ни было — одним уведомлением. Не показалось —
    /// скажем через минуту.
    pub(super) fn remind(state: &Rc<RefCell<State>>, today: NaiveDate) {
        let (due, note, notify) = {
            let st = state.borrow();
            if st.store.is_none() {
                return;
            }
            let day = |t: &Ticket| st.silence.named(t)?.until.filter(|day| *day <= today && st.reminded.get(&t.id) != Some(day));
            let due: Vec<(&Ticket, NaiveDate)> = st.board.all().filter_map(|t| Some((t, day(t)?))).collect();
            if due.is_empty() {
                return;
            }
            let cards: Vec<&Ticket> = due.iter().map(|(t, _)| *t).collect();
            let said: Vec<(String, NaiveDate)> = due.iter().map(|(t, day)| (t.id.clone(), *day)).collect();
            (said, comeback(&cards, st.alone()), st.sync.notify.clone())
        };
        if notify(&note) {
            let mut st = state.borrow_mut();
            st.sync.click = note.click;
            st.reminded.extend(due);
        }
    }

    /// Карточку отпустили над колонкой `column`: в прежнем виде — на место `at` среди видимых, по ходу место в колонке выбирает программа —
    /// туда и подвести глаза.
    pub(super) fn dropped(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        key: &str,
        column: usize,
        at: usize,
    ) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Some(t) = st.board.find(key).filter(|_| st.store.is_some()) else { return };
        if st.by_turn() {
            let act = Side::from_index(column).and_then(|to| turns::act(st.side(t, now().date_naive()), to));
            drop(guard);
            if let Some(act) = act {
                App::move_by_hand(w, state, inbox, timer, key, act.into());
                w.set_dropped_key(key.into());
            }
            return;
        }
        let (from, Some(to)) = (t.status, Status::from_index(column)) else { return };
        let moved = st.board.place(key, to, at, now(), st.settings.rules(), &st.filter);
        drop(guard);
        if moved {
            diagnostics::used(Use::Moved);
            App::changed(w, state, timer, Scope::Board, key);
            // переставили внутри колонки — предлагать нечего
            if from != to {
                App::offer_status(w, state, inbox, key, to);
            }
        }
    }
}
