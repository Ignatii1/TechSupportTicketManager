//! Доска по ходу (1.17.0): в какой колонке карточка — «Мой ход», «Ждём», «Молчат», «Готово», — в каком порядке, и что значит
//! положить её в другую. Заглушки карточки X1: тела — для исполнителя.

use crate::board::{Board, Date, Filter, Rules, Status, Ticket};
use crate::knowledge::{InBase, Mark};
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
        usize::MAX
    }

    pub fn from_index(_i: usize) -> Option<Side> {
        None
    }

    pub fn title(self) -> &'static str {
        ""
    }
}

/// Место карточки: колонка, отметка и порядок в колонке — разряд и с каких пор.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub side: Side,
    pub mark: Option<Mark>,
    pub order: (u8, Option<NaiveDateTime>),
}

/// `base` — что о заявке в базе, без хода, названного рукой: его `place` берёт с карточки.
pub fn place(_t: &Ticket, _base: Option<&InBase>, _closed: &ClosedNames, _today: NaiveDate, _after: i64) -> Place {
    Place { side: Side::Done, mark: None, order: (u8::MAX, None) }
}

pub fn columns<'a>(
    _board: &'a Board,
    _now: Date,
    _rules: Rules,
    _filter: &Filter,
    _place: &dyn Fn(&Ticket) -> Place,
) -> [Vec<&'a Ticket>; 4] {
    Default::default()
}

/// Что значит положить карточку в другую колонку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Name { ours: bool },
    Finish,
    Reopen { to: Status, ours: bool },
}

pub fn act(_from: Side, _to: Side) -> Option<Act> {
    None
}

/// ←/→ по колонкам хода.
pub fn stepped(_from: Side, _delta: i32) -> Option<Side> {
    None
}
