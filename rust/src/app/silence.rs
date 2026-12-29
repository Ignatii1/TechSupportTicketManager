//! Чей ход на карточках (1.11.0 «молчат», 1.13.0 «ваш ход», «ждём»): что заходы выгрузки прочли в файлах заявок и что окно с тех пор
//! слышало в переписке. Чей ход и сколько дней — `turns::place`; здесь — верить ли этому ещё. Живёт запуск: на диск ничего не пишется.

use super::*;
use crate::export::read::Comment;
use crate::intraservice::{Event, LifetimePage};
use crate::knowledge::{InBase, Mark, newer};
use crate::turns;
use chrono::{NaiveDate, NaiveDateTime};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Silence {
    /// Номер заявки → что о ней сказал её файл, когда заход читал его в последний раз.
    known: HashMap<i32, InBase>,
    /// Номер заявки → самое новое открытое слово человека в переписке, что видело окно: по часам самой записи, как и в файле.
    heard: HashMap<i32, NaiveDateTime>,
    /// Сколько раз забывали: заход, начатый раньше, приносит уже не то, даже если настройки вернули.
    generation: u64,
}

impl Silence {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Заход, начатый при `generation`, прочёл эти файлы; о заявках, до которых он не дошёл, знание прежнее.
    pub fn learn(&mut self, known: HashMap<i32, InBase>, generation: u64) {
        if generation == self.generation {
            self.known.extend(known);
        }
    }

    /// Окно видело переписку заявки.
    pub fn hear(&mut self, id: i32, page: &LifetimePage) {
        let Some(said) = page.events.iter().filter(|e| by_person(e)).filter_map(|e| e.date).max() else { return };
        let said = said.naive_local();
        self.heard.entry(id).and_modify(|heard| *heard = said.max(*heard)).or_insert(said);
    }

    /// База или учётная запись другие, или читать файлы больше некому: прежнее — не о том или уже не обновится.
    pub fn forget(&mut self) {
        *self = Silence { generation: self.generation + 1, ..Silence::default() };
    }

    /// Отметка на карточке; None — сказать нечего. Дни считаются здесь, при рисовании: полночь наступает и без захода.
    pub fn mark(&self, t: &Ticket, today: NaiveDate, settings: &Settings) -> Option<Mark> {
        self.current(t)?;
        turns::place(t, self.in_base(t), &settings.closed_names(), today, settings.silent_days).mark
    }

    /// Ход, названный разбором, — строка «Ход» панели; пусто — не назван, назван рукой позже или уже не о том.
    pub fn turn(&self, t: &Ticket) -> String {
        self.current(t).and_then(|base| Some(base.turned()?.words.clone())).unwrap_or_default()
    }

    fn in_base(&self, t: &Ticket) -> Option<&InBase> {
        self.known.get(&t.intraservice_id?)
    }

    /// Что о карточке сейчас верно, вместе с ходом, названным рукой; None — она в «Готово» или окно слышало слово новее.
    fn current(&self, t: &Ticket) -> Option<InBase> {
        if t.status == Status::Done {
            return None;
        }
        let base = self.in_base(t).cloned().unwrap_or_default().with_hand(t.hand_turn.as_ref());
        // без даты у отметки — уступает любому услышанному
        let heard = t.intraservice_id.and_then(|id| self.heard.get(&id));
        let outrun = heard.is_some_and(|heard| base.marked_since().is_none_or(|since| newer(*heard, since)));
        (!outrun).then_some(base)
    }
}

/// Открытое слово человека — то же, что ищет в файле `knowledge::last_word`.
fn by_person(e: &Event) -> bool {
    let record = Comment { author: e.author.clone(), text: e.comment.clone().unwrap_or_default(), ..Comment::default() };
    e.is_public != Some(false) && !record.text.trim().is_empty() && !record.automatic()
}

impl App {
    /// Узнали или забыли что-то о чьём-то ходе: перерисовать только карточки, на которых отметка стала другой, — под курсором может быть
    /// перенос. Отметка — не правка: доска не пишется.
    pub(super) fn change_silence(st: &mut State, change: impl FnOnce(&mut Silence)) {
        let now = now();
        let marks =
            |st: &State| -> Vec<Option<Mark>> { st.board.all().map(|t| st.silence.mark(t, now.date_naive(), &st.settings)).collect() };
        let before = marks(st);
        change(&mut st.silence);
        for (t, (was, is)) in st.board.all().zip(before.iter().zip(marks(st))) {
            if *was != is {
                App::refresh_card(st, &t.id, now);
            }
        }
        if App::sync_marked(st, now.date_naive()) {
            App::refresh_in(st, now);
        }
        // открытая панель: ход мог стать другим и при той же отметке
        if let Some(w) = st.main.upgrade()
            && let Some(t) = st.board.find(&w.get_selected_key())
        {
            let mut panel = w.get_panel();
            panel.turn = st.silence.turn(t).into();
            w.set_panel(panel);
        }
    }

    /// Числа на переключателях «Мой ход · N» и «Молчат · N» — по всей доске; нажатый отбирает тех, кто помечен сейчас, а без отметок
    /// отпускается. true — набор отобранных стал другим: колонки пора строить заново.
    pub(super) fn sync_marked(st: &mut State, today: NaiveDate) -> bool {
        let marks: Vec<(&str, Mark)> =
            st.board.all().filter_map(|t| Some((t.id.as_str(), st.silence.mark(t, today, &st.settings)?))).collect();
        // (число, нажат, набор стал другим)
        let pick = |filter: &mut Option<HashSet<String>>, wanted: fn(&Mark) -> bool| {
            let cards: HashSet<String> = marks.iter().filter(|(_, mark)| wanted(mark)).map(|(id, _)| id.to_string()).collect();
            let count = cards.len() as i32;
            let picked = (filter.is_some() && count > 0).then_some(cards);
            let changed = *filter != picked;
            *filter = picked;
            (count, filter.is_some(), changed)
        };
        let mine = pick(&mut st.filter.mine, |mark| *mark == Mark::Ours);
        let silent = pick(&mut st.filter.silent, Mark::silent);
        if let Some(w) = st.main.upgrade() {
            w.set_mine_count(mine.0);
            w.set_mine_only(mine.1);
            w.set_silent_count(silent.0);
            w.set_silent_only(silent.1);
        }
        mine.2 || silent.2
    }

    /// Рядом с каждым `conversations.take`: взятая переписка — это и слова, которых в файле заявки ещё может не быть.
    pub(super) fn hear(st: &mut State, key: &str, life: &Result<LifetimePage, String>) {
        let id = st.board.find(key).and_then(|t| t.intraservice_id);
        if let (Some(id), Ok(page)) = (id, life) {
            App::change_silence(st, |silence| silence.hear(id, page));
        }
    }
}
