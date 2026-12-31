//! Доска по ходу (1.17.0): в какой колонке карточка — «Мой ход», «Ждём», «Молчат», «Готово», — в каком порядке, что говорит её отметка и что
//! значит положить её в другую колонку. Чей ход — `knowledge::InBase`; колонку, отметку и порядок решает одна `place`, строка «Ход» карточки
//! (`said`) говорит её отметку словами. И дни, до которых откладывают.

use crate::board::{AgeState, Board, Date, Filter, Rules, Status, Ticket, plural};
use crate::knowledge::{InBase, Last, Mark, Named, Role, Whose, Word, short_name};
use crate::reply::column_after;
use crate::rules::ClosedNames;
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime};
use std::collections::HashSet;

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

/// По чему судят и `place`, и `said`: что о заявке в базе и ход, названный рукой на карточке; у «Готово» хода нет.
fn known(t: &Ticket, base: Option<&InBase>) -> InBase {
    if t.status == Status::Done { InBase::default() } else { base.cloned().unwrap_or_default().with_hand(t.hand_turn.as_ref()) }
}

/// `base` — что о заявке в базе, без хода, названного рукой: его `place` берёт с карточки. Кто ждёт дольше, тот выше, но сперва — те, кому
/// обещан день, а в «Ждём» они последние: до него о них можно не думать.
pub fn place(t: &Ticket, base: Option<&InBase>, closed: &ClosedNames, today: NaiveDate, after: i64) -> Place {
    if t.status == Status::Done {
        return Place { side: Side::Done, mark: None, order: (0, None) };
    }
    let base = known(t, base);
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

/// Обход молчащих (1.22.0): за кого взяться следующим и сколько ещё, с ним вместе.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Next {
    pub key: String,
    pub left: usize,
}

/// Кого в этом обходе уже смотрели. Обход — на день: назавтра молчат уже другие, а кто и те же — о тех пора спросить снова.
#[derive(Clone, Debug, Default)]
pub struct Walk {
    seen: HashSet<String>,
    day: Option<NaiveDate>,
}

impl Walk {
    /// Карточку посмотрели: ушли с неё дальше или ответили в неё.
    pub fn pass(&mut self, key: &str, today: NaiveDate) {
        if self.day != Some(today) {
            *self = Walk { seen: HashSet::new(), day: Some(today) };
        }
        self.seen.insert(key.to_string());
    }

    /// Следующая после `current`: `silent` — молчащие и с какого времени. Предлагается с молчащей и с той, которую только что прошли; кто молчит
    /// дольше, тот раньше. None — отсюда обход не идёт или остальных уже посмотрели.
    pub fn next(&self, current: &str, silent: &[(&str, Option<NaiveDateTime>)], today: NaiveDate) -> Option<Next> {
        let seen = |key: &str| self.day == Some(today) && self.seen.contains(key);
        if !seen(current) && !silent.iter().any(|(key, _)| *key == current) {
            return None;
        }
        let mut left: Vec<_> = silent.iter().filter(|(key, _)| *key != current && !seen(key)).collect();
        left.sort_by_key(|(_, since)| (since.is_none(), *since));
        left.first().map(|(key, _)| Next { key: key.to_string(), left: left.len() })
    }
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

/// Названный ход, пока он в счёт: рукой — его можно снять, а день в нём — тот, до которого ждут или ждали.
pub(crate) fn named(t: &Ticket, base: Option<&InBase>) -> Option<Named> {
    known(t, base).turned().cloned()
}

/// Строка «Ход» карточки — та же отметка полными словами: чей ход, с каких пор и кто это сказал. Пусто — сказать нечего.
pub fn said(t: &Ticket, base: Option<&InBase>, closed: &ClosedNames, today: NaiveDate, after: i64) -> String {
    let mark = place(t, base, closed, today, after).mark;
    let base = known(t, base);
    let Some(named) = base.turned() else { return by_last_word(&base, mark, today) };
    // кого ждём; у хода из разбора это — в его словах
    let who = Some(named.who.as_str()).filter(|who| named.hand && !who.is_empty());
    let (colon, aside) = who.map_or_else(Default::default, |who| (format!(": {who}"), format!(" (ждём: {who})")));
    let turn = match (mark, named.until) {
        (Some(Mark::Due), Some(day)) => format!("пора вернуться: {}{aside}", spoken(day)),
        (Some(Mark::Waits { until: Some(day), .. }), _) => format!("вернуться {}{aside}", spoken(day)),
        (Some(Mark::Waits { days: Some(days), .. }), _) => format!("ждём {}{colon}", in_days(days)),
        (Some(Mark::Waits { .. }), _) => format!("ждём{colon}"),
        _ => "мой ход".into(),
    };
    if named.hand {
        format!("{turn} — отмечено вами {}", named.said.format("%d.%m"))
    } else {
        format!("{turn} — из разбора: {}", named.words)
    }
}

/// То же, когда хода никто не назвал: чьё слово последнее.
fn by_last_word(base: &InBase, mark: Option<Mark>, today: NaiveDate) -> String {
    let dated = |last: &Last, before: &str| last.since.map_or_else(String::new, |at| format!("{before}{}", at.format("%d.%m")));
    match (mark, &base.word) {
        (Some(Mark::Silent { days }), _) => format!("молчат {}", in_days(days)),
        (Some(Mark::Ours), Word::Said(last)) => format!("заявитель ждёт ответа{}", dated(last, " с ")),
        (Some(Mark::Ours), _) => "заявителю ещё никто не ответил".into(),
        (Some(mark), Word::Said(last)) => mark.text() + &dated(last, ", "),
        // ждём, но пока недолго: отметки ещё нет
        (None, Word::Said(last)) if base.whose(today).is_some() => {
            let who =
                if last.role == Role::Me { "ваше".into() } else { format!("исполнитель {}", short_name(&last.author)) };
            format!("последнее слово — {who}{}", dated(last, ", "))
        }
        _ => String::new(),
    }
}

fn in_days(days: i64) -> String {
    format!("{days} {}", plural(days, "день", "дня", "дней"))
}

/// «12 января».
pub fn spoken(day: NaiveDate) -> String {
    let months = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
    format!("{} {}", day.day(), months[day.month0() as usize])
}

/// День, до которого можно отложить: как он назван на кнопке.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub label: String,
    pub day: NaiveDate,
}

/// Завтра, понедельник, через неделю и через две; один и тот же день — один раз, под первым из имён.
pub fn days_ahead(today: NaiveDate) -> Vec<Day> {
    let after = |days: u32| today + Days::new(days.into());
    let weekday = |day: NaiveDate| day.weekday().num_days_from_monday();
    let week = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
    let mut days = vec![
        (after(1), format!("завтра, {}", week[weekday(after(1)) as usize])),
        (after(7 - weekday(today)), "пн".to_string()),
        (after(7), "через неделю,".to_string()),
        (after(14), "через две,".to_string()),
    ];
    days.dedup_by_key(|(day, _)| *day);
    days.into_iter().map(|(day, name)| Day { label: format!("{name} {}", day.format("%d.%m")), day }).collect()
}

/// Набранный день: «12.01», «12.1», «12.01.27», «12.01.2027»; год не назван — ближайший такой впереди. Не позже, чем через год.
pub fn typed_day(text: &str, today: NaiveDate) -> Result<NaiveDate, String> {
    let days = days_meant(text, today.year()).unwrap_or_default();
    match days.iter().find(|day| **day > today) {
        Some(day) if Some(*day) <= today.checked_add_months(Months::new(12)) => Ok(*day),
        Some(_) => Err("Не дальше года".into()),
        None if days.is_empty() => Err("Такого дня нет. Например: 12.01".into()),
        None => Err("Нужен день позже сегодняшнего".into()),
    }
}

/// Дни, что могли набрать: названный год — один, не назван — этот и следующие (от одного 29 февраля до другого бывает и восемь лет).
fn days_meant(text: &str, this_year: i32) -> Option<Vec<NaiveDate>> {
    let number = |part: &str, lengths: [usize; 2]| {
        let fits = lengths.contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
        fits.then(|| part.parse::<u32>().ok()).flatten()
    };
    let parts: Vec<&str> = text.trim().split('.').collect();
    let (day, month, years) = match parts[..] {
        [day, month] => (day, month, this_year..=this_year + 8),
        [day, month, year] => {
            let named = number(year, [2, 4])? as i32 + if year.len() == 2 { 2000 } else { 0 };
            (day, month, named..=named)
        }
        _ => return None,
    };
    let (day, month) = (number(day, [1, 2])?, number(month, [1, 2])?);
    Some(years.filter_map(|year| NaiveDate::from_ymd_opt(year, month, day)).collect())
}
