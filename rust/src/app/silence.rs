//! Чей ход на карточках (1.11.0 «молчат», 1.13.0 «ваш ход», «ждём»): что заходы выгрузки прочли в файлах заявок и что окно с тех пор
//! слышало в переписке. Место, отметку и дни решает `turns::place`; здесь — по чему ей судить. Живёт запуск: на диск ничего не пишется.

use super::*;
use crate::export::read::Comment;
use crate::intraservice::{Event, LifetimePage};
use crate::knowledge::{Heard, InBase, Mark, newer};
use crate::turns::{self, Place};
use chrono::NaiveDate;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Silence {
    /// Номер заявки → что о ней сказал её файл, когда заход читал его в последний раз.
    known: HashMap<i32, InBase>,
    /// Номер заявки → самое новое открытое слово каждого, кто писал в переписке, что видело окно: по часам самой записи, как и в файле.
    heard: HashMap<i32, Vec<Heard>>,
    /// Как меня зовут на сервере: по имени видно, чьё слово. Его приносит заход, до первого — None.
    me: Option<String>,
    /// Сколько раз забывали: заход, начатый раньше, приносит уже не то, даже если настройки вернули.
    generation: u64,
}

impl Silence {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Заход, начатый при `generation`, узнал имя и прочёл эти файлы; о заявках, до которых он не дошёл, знание прежнее.
    pub fn learn(&mut self, known: HashMap<i32, InBase>, me: Option<String>, generation: u64) {
        if generation == self.generation {
            self.known.extend(known);
            self.me = me.or(self.me.take());
        }
    }

    /// Окно видело переписку заявки.
    pub fn hear(&mut self, id: i32, page: &LifetimePage) {
        let heard = self.heard.entry(id).or_default();
        for (e, date) in page.events.iter().filter(|e| by_person(e)).filter_map(|e| Some((e, e.date?))) {
            let at = date.naive_local();
            match heard.iter_mut().find(|h| h.author == e.author) {
                Some(h) => h.at = h.at.max(at), // страница могла прийти и старше прежней
                None => heard.push(Heard { at, author: e.author.clone() }),
            }
        }
    }

    /// База или учётная запись другие, или читать файлы больше некому: прежнее — не о том или уже не обновится.
    pub fn forget(&mut self) {
        *self = Silence { generation: self.generation + 1, ..Silence::default() };
    }

    /// Место карточки по ходу и её отметка — отметки одни и в прежнем виде доски. Дни считаются здесь, при рисовании: полночь наступает и без
    /// захода.
    pub fn place(&self, t: &Ticket, today: NaiveDate, settings: &Settings) -> Place {
        let judge = |t: &Ticket, base: Option<&InBase>| turns::place(t, base, &settings.closed_names(), today, settings.silent_days);
        match self.current(t) {
            Some(base) => judge(t, Some(&base)),
            None => judge(&Ticket { hand_turn: None, ..t.clone() }, None),
        }
    }

    /// Ход, названный разбором, — строка «Ход» панели; пусто — не назван, назван рукой позже или уже не о том.
    pub fn turn(&self, t: &Ticket) -> String {
        let base = self.current(t).filter(|_| t.status != Status::Done).map(|base| base.with_hand(t.hand_turn.as_ref()));
        base.and_then(|base| Some(base.turned()?.words.clone())).unwrap_or_default()
    }

    /// Моё имя на сервере; до первого захода — None.
    pub fn me(&self) -> Option<&str> {
        self.me.as_deref()
    }

    /// Кого ждём по названному ходу; не назван — пусто. И когда день настал: отметка «пора вернуться» имени уже не говорит.
    pub fn awaited(&self, t: &Ticket) -> String {
        let base = self.current(t).map(|base| base.with_hand(t.hand_turn.as_ref()));
        base.and_then(|base| Some(base.turned()?.who.clone())).unwrap_or_default()
    }

    /// Что о заявке известно сейчас, со словами, что слышало окно, но без хода рукой: он — на самой карточке. None — кто я, ещё не известно, а
    /// слышали слово новее всего названного: чей теперь ход, не сказать.
    fn current(&self, t: &Ticket) -> Option<InBase> {
        let base = t.intraservice_id.and_then(|id| self.known.get(&id)).cloned().unwrap_or_default();
        let heard = t.intraservice_id.and_then(|id| self.heard.get(&id)).map_or(&[][..], Vec::as_slice);
        if let Some(me) = &self.me {
            return Some(base.with_heard(heard, me, t.creator.as_deref().unwrap_or(""), t.executors.as_deref().unwrap_or("")));
        }
        // без даты у отметки — уступает любому услышанному
        let since = base.clone().with_hand(t.hand_turn.as_ref()).marked_since();
        (!heard.iter().any(|h| since.is_none_or(|since| newer(h.at, since)))).then_some(base)
    }
}

/// Открытое слово человека — то же, что ищет в файле `knowledge::last_word`.
fn by_person(e: &Event) -> bool {
    e.is_public != Some(false) && has_words(e)
}

/// В записи слова человека — не пусто и не автоматическое; открытые они или внутренние.
pub(super) fn has_words(e: &Event) -> bool {
    let record = Comment { author: e.author.clone(), text: e.comment.clone().unwrap_or_default(), ..Comment::default() };
    !record.text.trim().is_empty() && !record.automatic()
}

impl App {
    /// Узнали или забыли что-то о чьём-то ходе: перерисовать только карточки, у которых отметка или место стали другими, — под курсором
    /// может быть перенос. Отметка — не правка: доска не пишется.
    pub(super) fn change_silence(st: &mut State, change: impl FnOnce(&mut Silence)) {
        let now = now();
        let places = |st: &State| -> Vec<(String, Place)> {
            st.board.all().map(|t| (t.id.clone(), st.silence.place(t, now.date_naive(), &st.settings))).collect()
        };
        let before = places(st);
        change(&mut st.silence);
        for (was, is) in before.iter().zip(places(st)) {
            if *was != is {
                App::refresh_card(st, &is.0, now);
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
            // «Напомнить» — вслед за отметкой
            App::show_reply_button(&w, st);
        }
    }

    /// Числа на переключателях «Мой ход · N» и «Молчат · N» — по всей доске; нажатый отбирает тех, кто помечен сейчас, а без отметок
    /// отпускается. Ноль — переключателя нет: в своём режиме ждать некого, а по ходу то же говорят колонки. true — набор отобранных стал
    /// другим: колонки пора строить заново.
    pub(super) fn sync_marked(st: &mut State, today: NaiveDate) -> bool {
        let there = !st.alone() && !st.by_turn();
        let mark = |t: &Ticket| st.silence.place(t, today, &st.settings).mark;
        let marks: Vec<(&str, Mark)> = st.board.all().filter(|_| there).filter_map(|t| Some((t.id.as_str(), mark(t)?))).collect();
        // (число, нажат, набор стал другим)
        let pick = |filter: &mut Option<HashSet<String>>, wanted: fn(&Mark) -> bool| {
            let cards: HashSet<String> = marks.iter().filter(|(_, mark)| wanted(mark)).map(|(id, _)| id.to_string()).collect();
            let count = cards.len() as i32;
            let picked = (filter.is_some() && count > 0).then_some(cards);
            let changed = *filter != picked;
            *filter = picked;
            (count, filter.is_some(), changed)
        };
        let mine = pick(&mut st.filter.mine, |mark| matches!(mark, Mark::Ours | Mark::Due));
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
