//! Доска по ходу (1.17.0): в какой колонке карточка — «Мой ход», «Ждём», «Молчат», «Готово», — в каком порядке, что говорит её отметка и что
//! значит положить её в другую колонку. Чей ход — `knowledge::InBase`; колонку, отметку и порядок решает одна `place`.

use crate::board::{AgeState, Board, Date, Filter, Rules, Status, Ticket};
use crate::knowledge::{InBase, Mark, Whose};
use crate::reply::column_after;
use crate::rules::ClosedNames;
use chrono::{NaiveDate, NaiveDateTime};

/// Колонка доски по ходу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Mine,
    Waiting,
    Silent,
    Done,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Mine, Side::Waiting, Side::Silent, Side::Done];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(i: usize) -> Option<Side> {
        Side::ALL.get(i).copied()
    }

    pub fn title(self) -> &'static str {
        match self {
            Side::Mine => "Мой ход",
            Side::Waiting => "Ждём",
            Side::Silent => "Молчат",
            Side::Done => "Готово",
        }
    }
}

/// Место карточки: колонка, отметка и порядок в колонке — разряд и с каких пор.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub side: Side,
    pub mark: Option<Mark>,
    pub order: (u8, Option<NaiveDateTime>),
}

impl Place {
    /// Сколько дней длится ход — для угла карточки; None — неизвестно или уже сказала отметка («молчат 12 д», «ждём до 12.01»). Просрочить можем
    /// только мы: где ждём, дни не краснеют.
    pub fn age(&self, today: NaiveDate, rules: Rules) -> Option<(i64, AgeState)> {
        let days = (today - self.order.1?.date()).num_days().max(0);
        match (self.side, &self.mark) {
            (Side::Mine, _) => Some((days, AgeState::of(days, rules))),
            (Side::Waiting, Some(Mark::Waits { until: Some(_), .. })) => None,
            (Side::Waiting, _) => Some((days, AgeState::Neutral)),
            _ => None,
        }
    }
}

/// `base` — что о заявке в базе, без хода, названного рукой: его `place` берёт с карточки. Кто ждёт дольше, тот выше, но сперва — те, кому
/// обещан день, а в «Ждём» они последние: до него о них можно не думать.
pub fn place(t: &Ticket, base: Option<&InBase>, closed: &ClosedNames, today: NaiveDate, after: i64) -> Place {
    if t.status == Status::Done {
        return Place { side: Side::Done, mark: None, order: (0, None) };
    }
    let base = base.cloned().unwrap_or_default().with_hand(t.hand_turn.as_ref());
    let mark = base.mark(today, after);
    let since = base.marked_since();
    let (side, order) = match (base.whose(today), mark.as_ref()) {
        (Some(Whose::Due(day)), _) => (Side::Mine, (0, Some(day.into()))),
        (Some(Whose::Ours), _) => (Side::Mine, (1, since)),
        (Some(Whose::Unclear(_)), _) => (Side::Mine, (2, since)),
        (Some(Whose::Theirs), Some(&Mark::Waits { until: Some(day), .. })) => (Side::Waiting, (2, Some(day.into()))),
        (Some(Whose::Theirs), Some(mark)) if mark.silent() => (Side::Silent, (0, since)),
        (Some(Whose::Theirs), _) => (Side::Waiting, (0, since)),
        (None, _) if waits(t, closed) => (Side::Waiting, (1, None)),
        (None, _) => (Side::Mine, (3, None)),
    };
    Place { side, mark, order }
}

/// Ждём ли ответа — по самой карточке, когда о ходе ничего не известно: по её колонке или статусу в Интрасервисе.
fn waits(t: &Ticket, closed: &ClosedNames) -> bool {
    let column = t.external_status.as_deref().and_then(|status| column_after(status, closed));
    t.status == Status::Waiting || column == Some(Status::Waiting)
}

/// Видимые при отборе карточки по колонкам хода; при равенстве — как на доске, без даты — в конце своего разряда.
pub fn columns<'a>(board: &'a Board, now: Date, rules: Rules, filter: &Filter, place: &dyn Fn(&Ticket) -> Place) -> [Vec<&'a Ticket>; 4] {
    let mut sides: [Vec<_>; 4] = Default::default();
    for t in board.all().filter(|t| t.matches(filter, now, rules)) {
        let Place { side, order: (rank, since), .. } = place(t);
        sides[side.index()].push(((rank, since.is_none(), since), t));
    }
    sides.map(|mut side| {
        side.sort_by_key(|(order, _)| *order);
        side.into_iter().map(|(_, t)| t).collect()
    })
}

/// Что значит положить карточку в другую колонку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Name { ours: bool },
    Finish,
    Reopen { to: Status, ours: bool },
}

/// None — ничего: колонка та же или «Молчат» — туда рукой не кладут, это дни.
pub fn act(from: Side, to: Side) -> Option<Act> {
    match (from, to) {
        _ if from == to => None,
        (_, Side::Silent) => None,
        (_, Side::Done) => Some(Act::Finish),
        (Side::Done, Side::Mine) => Some(Act::Reopen { to: Status::InProgress, ours: true }),
        (Side::Done, Side::Waiting) => Some(Act::Reopen { to: Status::Waiting, ours: false }),
        (_, Side::Mine) => Some(Act::Name { ours: true }),
        (_, Side::Waiting) => Some(Act::Name { ours: false }),
    }
}

/// ←/→ по колонкам хода: «Молчат» — мимо, из неё — как из «Ждём»; у края — None.
pub fn stepped(from: Side, delta: i32) -> Option<Side> {
    match (from, delta.signum()) {
        (Side::Mine, 1) | (Side::Done, -1) => Some(Side::Waiting),
        (Side::Waiting | Side::Silent, 1) => Some(Side::Done),
        (Side::Waiting | Side::Silent, -1) => Some(Side::Mine),
        _ => None,
    }
}

// ---------- ход в карточке (1.17-X3): заглушки ----------

/// День, до которого можно отложить: как он назван на кнопке.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub label: String,
    pub day: NaiveDate,
}

// заглушка 1.17-X3
pub fn days_ahead(_today: NaiveDate) -> Vec<Day> {
    Vec::new()
}

// заглушка 1.17-X3
pub fn typed_day(_text: &str, _today: NaiveDate) -> Result<NaiveDate, String> {
    Err("заглушка".into())
}

// заглушка 1.17-X3
pub fn said(_t: &Ticket, _base: Option<&InBase>, _closed: &ClosedNames, _today: NaiveDate, _after: i64) -> String {
    "заглушка".into()
}

// заглушка 1.17-X3
pub fn spoken(_day: NaiveDate) -> String {
    "заглушка".into()
}
