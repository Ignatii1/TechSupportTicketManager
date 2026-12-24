//! «Из базы знаний» в панели (1.9.0): разбор заявки, который написал агент, и статьи по теме — текстом. Что показать, решает `pages.rs`; спрашивает
//! базу тот же поток, что и о похожих (`app/similar.rs`): вопрос и папка одни. Здесь — что раскрыто и не приехал ли разбор, пока карточка открыта.

use super::similar::Answer;
use super::*;
use crate::pages::{self, Page, Shelf};
use crate::{PageData, SectionData};
use std::time::SystemTime;

/// Как часто смотреть на файл разбора открытой карточки: агент кладёт его в git, а оттуда он приезжает, когда захочет.
const ANSWER_WATCH: Duration = Duration::from_secs(20);

/// Отметка файла разбора (`pages::stamp`); None — разбора нет.
pub(super) type Stamp = Option<(SystemTime, u64)>;

#[derive(Default)]
pub(super) struct Pages {
    shelf: Shelf,
    /// У того разбора, что в `shelf`: файл с другой отметкой — уже другой.
    stamp: Stamp,
    /// Файл раскрытой страницы; пусто — все закрыты.
    open: String,
    note: String,
    watch: Timer,
    /// Поток смотрит на файл: второй не начинается, пока диск отвечает первому.
    watching: bool,
    rows: Rc<VecModel<PageData>>,
    sections: Rc<VecModel<SectionData>>,
}

impl Pages {
    /// Другая карточка или панель закрыта: ничего не показано, на файл никто не смотрит.
    pub(super) fn forget(&mut self) {
        self.watch.stop();
        self.shelf = Shelf::default();
        self.stamp = None;
        self.close();
    }

    fn close(&mut self) {
        self.open.clear();
        self.note.clear();
    }

    fn pages(&self) -> impl Iterator<Item = &Page> {
        self.shelf.answer.iter().chain(&self.shelf.articles)
    }

    fn page(&self, file: &str) -> Option<&Page> {
        self.pages().find(|p| p.file == file)
    }

    /// Прочитано из базы. true — раскрытая страница стала другой или её больше нет: её текст, а с ним и фокус, уйдут.
    pub(super) fn take(&mut self, shelf: Shelf, stamp: Stamp) -> bool {
        let before = self.page(&self.open).cloned();
        (self.shelf, self.stamp) = (shelf, stamp);
        let after = self.page(&self.open);
        let changed = before.as_ref() != after;
        if after.is_none() {
            self.close();
        }
        changed
    }

    pub(super) fn show(&self, w: &MainWindow) {
        let answer = self.shelf.answer.as_ref().map(|p| data(p, "Разбор заявки"));
        w.set_page_answer(answer.is_some());
        put(&self.rows, answer.into_iter().chain(self.shelf.articles.iter().map(|p| data(p, &p.title))).collect());
        w.set_page_open(self.open.as_str().into());
        w.set_page_note(self.note.as_str().into());
        let sections = self.page(&self.open).map_or(Vec::new(), |p| p.sections.clone());
        put(&self.sections, sections.into_iter().map(|s| SectionData { head: s.head.into(), text: s.text.into() }).collect());
    }
}

fn data(page: &Page, title: &str) -> PageData {
    PageData { file: page.file.as_str().into(), title: title.into(), beginning: page.beginning().into() }
}

impl App {
    /// Карточка с номером открыта: время от времени смотреть, не приехал ли разбор.
    pub(super) fn watch_answer(w: &MainWindow, pages: &Pages, every: Option<Duration>) {
        let weak = w.as_weak();
        pages.watch.start(TimerMode::Repeated, every.unwrap_or(ANSWER_WATCH), move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_page_watch();
            }
        });
    }

    /// Пора посмотреть: в потоке — база бывает на сетевом диске. Пока базу читают, сравнивать не с чем: медленному диску вопросы начинались бы
    /// заново, не успев получить ответ. Закрытой панели смотреть незачем.
    fn look_at_answer(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let st = state.borrow();
        let mut similar = st.similar.borrow_mut();
        let Some((dir, id)) = similar.answer_place().filter(|_| w.get_panel_open() && similar.settled() && !similar.pages.watching) else {
            return;
        };
        similar.pages.watching = true;
        let (generation, weak, inbox) = (similar.generation, w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let stamp = pages::stamp(&dir, id);
            post(&inbox, &weak, Message::Similar(Answer::Stamped { generation, stamp }));
        });
    }

    /// Отметка файла разбора; сменилась — база спрашивается снова (показанное остаётся, пока читают).
    pub(super) fn answer_stamped(state: &Rc<RefCell<State>>, generation: u64, stamp: Stamp) {
        let changed = {
            let st = state.borrow();
            let similar = &mut *st.similar.borrow_mut();
            similar.pages.watching = false;
            generation == similar.generation && stamp != similar.pages.stamp
        };
        if changed {
            App::similar_again(state);
        }
    }

    /// Щелчок по строке: раскрыть (прежняя закроется) или закрыть.
    fn toggle_page(w: &MainWindow, state: &Rc<RefCell<State>>, file: &str) {
        let st = state.borrow();
        let pages = &mut st.similar.borrow_mut().pages;
        let open = pages.open != file && pages.page(file).is_some();
        pages.close();
        if open {
            pages.open = file.to_string();
        }
        pages.show(w);
    }

    /// Файл страницы — в программе, что открывает .md; не вышло — сказать под текстом.
    fn open_page(w: &MainWindow, state: &Rc<RefCell<State>>, file: &str) {
        let (path, open) = {
            let st = state.borrow();
            let similar = st.similar.borrow();
            let Some(path) = similar.pages.page(file).and(similar.answer_place()).map(|(dir, _)| dir.join(file)) else { return };
            (path, st.attachments.shell.open.clone())
        };
        let note = match path.is_file() {
            true => open(&path).err().map(|e| format!("не открылся: {e}")).unwrap_or_default(),
            false => "файла в базе уже нет".to_string(),
        };
        let st = state.borrow();
        let pages = &mut st.similar.borrow_mut().pages;
        pages.note = note;
        pages.show(w);
    }

    pub(super) fn wire_pages(&self) {
        let w = &self.window;
        {
            let st = self.state.borrow();
            let pages = &st.similar.borrow().pages;
            w.set_pages(ModelRc::from(pages.rows.clone()));
            w.set_page_sections(ModelRc::from(pages.sections.clone()));
        }
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_page_watch(move || weak.upgrade().into_iter().for_each(|w| App::look_at_answer(&w, &state, &inbox)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_page_toggle(move |file| weak.upgrade().into_iter().for_each(|w| App::toggle_page(&w, &state, &file)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_page_file(move |file| weak.upgrade().into_iter().for_each(|w| App::open_page(&w, &state, &file)));
    }
}
