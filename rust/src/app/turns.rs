//! Два вида доски (1.17.0): прежний, по колонкам карточек, и по ходу. Кто где стоит, рисование, стрелки и перенос спрашивают здесь — и о виде
//! не знают. Кому стоять в какой колонке по ходу и что значит туда положить, решает `crate::turns`.

use super::*;
use crate::turns::{self, Act, Side};
use chrono::NaiveDate;

/// Слова пустой колонки «Мой ход».
const NO_TURNS: &str = "Ваших ходов нет — все ждут ответа.";

/// Что рука сделала с карточкой: в какую колонку доски перенесла, чей ход назвала; вернула из «Готово» по ходу — и то и другое.
pub(super) struct Hand {
    pub to: Option<Status>,
    pub ours: Option<bool>,
}

impl From<Act> for Hand {
    fn from(act: Act) -> Hand {
        match act {
            Act::Name { ours } => Hand { to: None, ours: Some(ours) },
            Act::Finish => Hand { to: Some(Status::Done), ours: None },
            Act::Reopen { to, ours } => Hand { to: Some(to), ours: Some(ours) },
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
            Some(Hand { to: Some(Board::shifted(t.status, delta)?), ours: None })
        }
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
            App::show_by_turn(&state, on);
        });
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
            App::changed(w, state, timer, Scope::Board, key);
            // переставили внутри колонки — предлагать нечего
            if from != to {
                App::offer_status(w, state, inbox, key, to);
            }
        }
    }
}
