//! «Запросы 1С» в панели (1.21.0): шаблоны базы, которым хватает номеров карточки, «Скопировать» и «Вставить ответ». Шаблоны и ответ — `queries.rs`;
//! читает их тот же поток, что ищет похожих (`app/similar.rs`). Ответ — обычная заметка: в файл заявки её кладёт заход в базу.

use super::*;
use crate::QueryRow;
use crate::clipboard::Pasted;
use crate::diagnostics::{self, Use};
use crate::queries::{Kind, Numbers, Query, answer, fitting, is_query};

/// Больше запросов сразу не показываем, пока не попросят.
const FEW: usize = 5;

const COPY_BUSY: &str = "Буфер обмена занят другой программой — нажмите ещё раз";
const EMPTY: &str = "В буфере обмена пусто — скопируйте ответ в консоли";
const STILL_QUERY: &str = "В буфере ещё сам запрос — выполните его в консоли 1С и скопируйте ответ";
const NOT_TEXT: &str = "В буфере не слова — скриншот ответа вставьте в карточку Ctrl+V";
const ALREADY: &str = "Такой ответ уже есть в заметках";

#[derive(Default)]
pub(super) struct Queries {
    /// Все шаблоны базы, прочитанные к открытой карточке.
    found: Vec<Query>,
    /// Показаны все подходящие.
    whole: bool,
    /// Файл скопированного запроса и что в него подставлено.
    copied: (String, String),
    /// Чем кончилась вставка ответа.
    note: String,
    /// Что последним скопировали из карточки: ответ вернётся позже, а между делом откроют и другие.
    asked: HashMap<String, String>,
    rows: Rc<VecModel<QueryRow>>,
}

impl Queries {
    /// Другая карточка или панель закрыта.
    pub(super) fn forget(&mut self) {
        self.found.clear();
        self.whole = false;
        self.copied = Default::default();
        self.note.clear();
    }

    pub(super) fn take(&mut self, found: Vec<Query>) {
        self.found = found;
    }

    /// Раздел карточки; её нет — пусто.
    pub(super) fn show(&self, w: &MainWindow, st: &State) {
        let t = st.board.find(&w.get_selected_key()).filter(|_| !self.found.is_empty());
        let numbers = t.map_or(Numbers::default(), |t| Numbers::of(&marking::texts_of(st, t)));
        let fit = t.map_or(Vec::new(), |t| fitting(&self.found, t.intraservice_id, &numbers));
        let seen = if self.whole { fit.len() } else { FEW };
        put(&self.rows, fit.iter().take(seen).map(|q| self.row(q, &numbers)).collect());
        w.set_query_more(if fit.len() > seen { format!("Показать все · {}", fit.len()).into() } else { "".into() });
        w.set_query_note(self.note.as_str().into());
    }

    fn row(&self, q: &Query, numbers: &Numbers) -> QueryRow {
        let lacks = q.filled(numbers).err().unwrap_or_default();
        let lacks: Vec<&str> = lacks.into_iter().map(Kind::missing).collect();
        QueryRow {
            file: q.file.as_str().into(),
            title: q.title.as_str().into(),
            about: q.about.as_str().into(),
            lacks: if lacks.is_empty() {
                "".into()
            } else {
                format!("В карточке нет {} — впишите в заметку", lacks.join(" и ")).into()
            },
            copied: if self.copied.0 == q.file { self.copied.1.as_str().into() } else { "".into() },
        }
    }
}

/// Что подставлено: «скопирован: 3 кода, 1 заказ»; запросу номера не нужны — просто «скопирован».
fn copied(q: &Query, numbers: &Numbers) -> String {
    let counts: Vec<String> = q.kinds().into_iter().map(|kind| kind.counted(numbers.of_kind(kind).len())).collect();
    let with = if counts.is_empty() { String::new() } else { format!(" ({})", counts.join(", ")) };
    format!("Скопирован{with}. Выполните его в консоли 1С, скопируйте ответ и вернитесь сюда")
}

impl App {
    /// «Скопировать»: запрос с номерами открытой карточки — в буфер обмена.
    fn copy_query(w: &MainWindow, state: &Rc<RefCell<State>>, file: &str) {
        let st = state.borrow();
        let queries = &mut st.similar.borrow_mut().queries;
        let key = w.get_selected_key().to_string();
        let Some(numbers) = st.board.find(&key).map(|t| Numbers::of(&marking::texts_of(&st, t))) else { return };
        let Some(q) = queries.found.iter().find(|q| q.file == file) else { return };
        let Ok(text) = q.filled(&numbers) else { return }; // кнопка погашена, но нажатие могло опередить перерисовку
        let done = if (st.outside.clipboard)(&text) {
            diagnostics::used(Use::QueryCopied);
            queries.asked.insert(key, q.title.clone());
            copied(q, &numbers)
        } else {
            COPY_BUSY.to_string()
        };
        queries.copied = (file.to_string(), done);
        queries.note.clear();
        queries.show(w, &st);
    }

    /// «Вставить ответ»: слова из буфера обмена — заметкой открытой карточки.
    fn paste_query_answer(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>) {
        let key = w.get_selected_key().to_string();
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        if st.store.is_none() {
            return;
        }
        let asked = st.similar.borrow().queries.asked.get(&key).cloned().unwrap_or_default();
        let read = match (st.outside.pasted)() {
            Pasted::Text => (st.outside.clipboard_text)().ok_or(COPY_BUSY),
            Pasted::Busy => Err(COPY_BUSY),
            Pasted::Nothing => Err(EMPTY),
            Pasted::Files(_) | Pasted::Picture(_) | Pasted::Unread => Err(NOT_TEXT),
        };
        let text = read.and_then(|text| if is_query(&text) { Err(STILL_QUERY) } else { answer(&asked, &text).ok_or(EMPTY) });
        let Some(t) = st.board.find_mut(&key) else { return };
        let text = text.and_then(|text| if t.notes.iter().any(|n| n.text == text) { Err(ALREADY) } else { Ok(text) });
        let in_base = t.intraservice_id.is_some();
        let note = match &text {
            Ok(text) => {
                diagnostics::used(Use::QueryAnswer);
                t.add_note(text, now());
                let rows = text.lines().count() - 1;
                format!("Ответ записан заметкой: {rows} {}", crate::board::plural(rows as i64, "строка", "строки", "строк"))
            }
            Err(why) => why.to_string(),
        };
        st.similar.borrow_mut().queries.note = note;
        if text.is_err() {
            return st.similar.borrow().queries.show(w, st);
        }
        // своему делу без номера заявки класть заметку некуда
        if in_base && open_can_run(st) {
            App::pass_after_notes(st, Rc::downgrade(state), inbox.clone());
        }
        drop(guard);
        App::changed(w, state, timer, Scope::Card, &key);
    }

    pub(super) fn wire_queries(&self) {
        let w = &self.window;
        w.set_query_rows(ModelRc::from(self.state.borrow().similar.borrow().queries.rows.clone()));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_query_copy(move |file| weak.upgrade().into_iter().for_each(|w| App::copy_query(&w, &state, &file)));
        let (weak, state, inbox, timer) = (w.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        w.on_query_paste(move || weak.upgrade().into_iter().for_each(|w| App::paste_query_answer(&w, &state, &inbox, &timer)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_query_all(move || {
            if let Some(w) = weak.upgrade() {
                let st = state.borrow();
                let queries = &mut st.similar.borrow_mut().queries;
                queries.whole = true;
                queries.show(&w, &st);
            }
        });
    }
}
