//! «Молчат 12 д» на карточках (1.11.0): что заходы выгрузки прочли в файлах заявок и что окно с тех пор слышало в переписке. Чьё слово
//! последнее и сколько дней — `knowledge::InBase`; здесь — верить ли этому ещё. Живёт запуск: на диск ничего не пишется.

use super::*;
use crate::export::read::Comment;
use crate::intraservice::{Event, LifetimePage};
use crate::knowledge::InBase;
use chrono::{NaiveDate, NaiveDateTime};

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

    /// Отметка на карточке; пусто — молчат меньше `after` дней, не после нас или не сказать. Дни считаются здесь, при рисовании:
    /// полночь наступает и без захода.
    pub fn text(&self, t: &Ticket, today: NaiveDate, after: i64) -> String {
        self.days_marked(t, today, after).map_or_else(String::new, |days| format!("молчат {days} д"))
    }

    /// Сколько дней молчат, если карточка помечена.
    pub fn days_marked(&self, t: &Ticket, today: NaiveDate, after: i64) -> Option<i64> {
        let id = t.intraservice_id.filter(|_| t.status != Status::Done);
        id.and_then(|id| self.days(id, today)).filter(|days| *days >= after)
    }

    fn days(&self, id: i32, today: NaiveDate) -> Option<i64> {
        let base = self.known.get(&id)?;
        let said = base.unanswered()?;
        // после этих слов окно слышало и другие — файл отстал. Он хранит минуты: слово той же минуты — то же самое
        let news = self.heard.get(&id).is_some_and(|heard| *heard - said >= chrono::Duration::minutes(1));
        if news { None } else { base.silent_days(today) }
    }
}

/// Открытое слово человека — то же, что ищет в файле `knowledge::last_word`.
fn by_person(e: &Event) -> bool {
    let record = Comment { author: e.author.clone(), text: e.comment.clone().unwrap_or_default(), ..Comment::default() };
    e.is_public != Some(false) && !record.text.trim().is_empty() && !record.automatic()
}

impl App {
    /// Узнали или забыли что-то о молчащих: перерисовать только карточки, на которых слова стали другими, — под курсором может быть
    /// перенос. Отметка — не правка: доска не пишется.
    pub(super) fn change_silence(st: &mut State, change: impl FnOnce(&mut Silence)) {
        let now = now();
        let texts =
            |st: &State| -> Vec<String> { st.board.all().map(|t| st.silence.text(t, now.date_naive(), st.settings.silent_days)).collect() };
        let before = texts(st);
        change(&mut st.silence);
        for (t, (was, is)) in st.board.all().zip(before.iter().zip(texts(st))) {
            if *was != is {
                App::refresh_card(st, &t.id, now);
            }
        }
        if App::sync_silent(st, now.date_naive()) {
            App::refresh_in(st, now);
        }
    }

    /// Число на переключателе «Молчат · N» — по всей доске; нажатый отбирает тех, кто помечен сейчас, а без отметок отпускается.
    /// true — набор отобранных стал другим: колонки пора строить заново.
    pub(super) fn sync_silent(st: &mut State, today: NaiveDate) -> bool {
        let after = st.settings.silent_days;
        let marked: Vec<&Ticket> = st.board.all().filter(|t| st.silence.days_marked(t, today, after).is_some()).collect();
        let count = marked.len() as i32;
        let pressed = st.filter.silent.is_some() && count > 0;
        let numbers = pressed.then(|| marked.iter().filter_map(|t| t.intraservice_id).collect());
        let changed = st.filter.silent != numbers;
        st.filter.silent = numbers;
        if let Some(w) = st.main.upgrade() {
            w.set_silent_count(count);
            w.set_silent_only(pressed);
        }
        changed
    }

    /// Рядом с каждым `conversations.take`: взятая переписка — это и слова, которых в файле заявки ещё может не быть.
    pub(super) fn hear(st: &mut State, key: &str, life: &Result<LifetimePage, String>) {
        let id = st.board.find(key).and_then(|t| t.intraservice_id);
        if let (Some(id), Ok(page)) = (id, life) {
            App::change_silence(st, |silence| silence.hear(id, page));
        }
    }
}
