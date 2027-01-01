//! Чей ход на карточках (1.11.0 «молчат», 1.13.0 «ваш ход», «ждём»): что заходы выгрузки прочли в файлах заявок и что окно с тех пор
//! слышало в переписке. Место, отметку и дни решает `turns::place`; здесь — по чему ей судить. Живёт запуск: на диск ничего не пишется.

use super::*;
use crate::diagnostics::{self, Use};
use crate::export::read::Comment;
use crate::intraservice::{Event, LifetimePage};
use crate::knowledge::{Heard, InBase, Mark, Named, newer};
use crate::turns::{self, Next, Place};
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
    /// Кого из молчащих сегодня уже посмотрели.
    walk: turns::Walk,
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
        let walk = std::mem::take(&mut self.walk);
        *self = Silence { generation: self.generation + 1, walk, ..Silence::default() };
    }

    /// Место карточки по ходу и её отметка — отметки одни и в прежнем виде доски. Дни считаются здесь, при рисовании: полночь наступает и без
    /// захода.
    pub fn place(&self, t: &Ticket, today: NaiveDate, settings: &Settings) -> Place {
        self.judged(t, |t, base| turns::place(t, base, &settings.closed_names(), today, settings.silent_days))
    }

    /// Та же отметка словами — строка «Ход» панели.
    pub fn said(&self, t: &Ticket, today: NaiveDate, settings: &Settings) -> String {
        self.judged(t, |t, base| turns::said(t, base, &settings.closed_names(), today, settings.silent_days))
    }

    /// Ход, названный рукой или разбором, пока он в счёт.
    pub fn named(&self, t: &Ticket) -> Option<Named> {
        self.judged(t, turns::named)
    }

    /// Спросить о карточке по тому, что известно сейчас; чей ход, не сказать — остаётся она сама, без хода рукой.
    fn judged<T>(&self, t: &Ticket, ask: impl Fn(&Ticket, Option<&InBase>) -> T) -> T {
        match self.current(t) {
            Some(base) => ask(t, Some(&base)),
            None => ask(&Ticket { hand_turn: None, ..t.clone() }, None),
        }
    }

    /// Моё имя на сервере; до первого захода — None.
    pub fn me(&self) -> Option<&str> {
        self.me.as_deref()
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
pub(super) fn by_person(e: &Event) -> bool {
    e.is_public != Some(false) && has_words(e)
}

/// В записи слова человека — не пусто и не автоматическое; открытые они или внутренние.
pub(super) fn has_words(e: &Event) -> bool {
    let record = Comment { author: e.author.clone(), text: e.comment.clone().unwrap_or_default(), ..Comment::default() };
    !record.text.trim().is_empty() && !record.automatic()
}

impl State {
    /// Следующая молчащая после этой карточки: из тех, что видны при нынешнем отборе.
    fn next_silent(&self, key: &str, now: Date) -> Option<Next> {
        let (today, rules) = (now.date_naive(), self.settings.rules());
        let silent = |t: &Ticket| {
            let place = self.silence.place(t, today, &self.settings);
            place.mark.as_ref().is_some_and(Mark::silent).then_some(place.order.1)
        };
        // выбранная из отбора могла и уйти: от неё обход идёт всё равно
        let shown = |t: &&Ticket| t.id == key || t.matches(&self.filter, now, rules);
        let silent: Vec<_> = self.board.all().filter(shown).filter_map(|t| Some((t.id.as_str(), silent(t)?))).collect();
        self.silence.walk.next(key, &silent, today)
    }
}

impl App {
    /// Кнопка «Следующая · 11» у выбранной карточки: сколько молчащих ещё не смотрели; ноль — кнопки нет.
    pub(super) fn show_next_silent(w: &MainWindow, st: &State) {
        let next = st.next_silent(&w.get_selected_key(), now());
        w.set_next_silent(next.map_or(0, |next| next.left as i32));
    }

    /// В молчащую карточку ответили или сами сказали, чей ход: обход её прошёл, хотя молчать она вот-вот перестанет. Зовётся до перемены.
    pub(super) fn pass_silent(st: &mut State, key: &str) {
        let today = now().date_naive();
        let silent = |t: &Ticket| st.silence.place(t, today, &st.settings).mark.as_ref().is_some_and(Mark::silent);
        if st.board.find(key).is_some_and(silent) {
            st.silence.walk.pass(key, today);
        }
    }

    pub(super) fn wire_silence(&self) {
        let (weak, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        let (timer, lookup) = (self.save_timer.clone(), self.lookup_timer.clone());
        self.window.on_go_next_silent(move || {
            let Some(w) = weak.upgrade() else { return };
            let next = {
                let mut st = state.borrow_mut();
                let (key, now) = (w.get_selected_key(), now());
                let next = st.next_silent(&key, now);
                if next.is_some() {
                    st.silence.walk.pass(&key, now.date_naive());
                }
                next
            };
            if let Some(next) = next {
                diagnostics::used(Use::NextSilent);
                App::reveal(&w, &state, &inbox, &timer, &lookup, &next.key);
            }
        });
    }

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
            w.global::<CardTurn>().set_now(st.turn_row(t, now.date_naive()));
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
