//! «Из базы знаний» в панели (1.9.0): разбор заявки, который написал агент, и статьи по теме — текстом. Что показать, решает `pages.rs`; спрашивает
//! базу тот же поток, что и о похожих (`app/similar.rs`): вопрос и папка одни. Здесь — что раскрыто и не приехал ли разбор, пока карточка открыта.

use super::similar::Answer;
use super::*;
use crate::diagnostics::{self, Use};
use crate::export::table::Row;
use crate::pages::{self, Page};
use crate::queries;
use crate::similar::Question;
use crate::{PageData, SectionData};
use std::time::SystemTime;

/// Как часто смотреть на файл разбора открытой карточки: агент кладёт его в git, а оттуда он приезжает, когда захочет.
const ANSWER_WATCH: Duration = Duration::from_secs(20);

/// Отметка файла разбора (`pages::stamp`; None — его нет) и каковы файлы запросов: и то и другое привозит git.
pub(super) type Stamp = (Option<(SystemTime, u64)>, queries::State);

fn stamp_of(dir: &Path, id: Option<i32>) -> Stamp {
    (pages::stamp(dir, id), queries::state(dir))
}

/// Прочитанное потоком.
pub(super) struct Fresh {
    /// Ошибка — файл есть, а не прочёлся.
    answer: std::io::Result<Option<Page>>,
    /// Отметка разбора до чтения: сменится, пока читают, — прочтётся ещё раз.
    stamp: Stamp,
    articles: Vec<Page>,
}

impl Fresh {
    pub(super) fn read(dir: &Path, question: &Question, table: &[Row]) -> Fresh {
        let stamp = stamp_of(dir, question.id);
        Fresh { answer: pages::answer(dir, question.id), stamp, articles: pages::look(dir, question, table) }
    }
}

#[derive(Default)]
pub(super) struct Pages {
    answer: Option<Page>,
    articles: Vec<Page>,
    /// У показанного разбора: файл с другой отметкой — уже другой.
    stamp: Stamp,
    /// Файл раскрытой страницы; пусто — все закрыты.
    open: String,
    note: String,
    watch: Timer,
    /// Поток смотрит на файл: второй не начинается, пока диск отвечает первому.
    watching: Runs,
    rows: Rc<VecModel<PageData>>,
    sections: Rc<VecModel<SectionData>>,
}

impl Pages {
    /// Другая карточка или панель закрыта: ничего не показано, на файл никто не смотрит.
    pub(super) fn forget(&mut self) {
        self.watch.stop();
        (self.answer, self.stamp) = (None, Stamp::default());
        self.articles.clear();
        self.close();
    }

    fn close(&mut self) {
        self.open.clear();
        self.note.clear();
    }

    fn pages(&self) -> impl Iterator<Item = &Page> {
        self.answer.iter().chain(&self.articles)
    }

    fn page(&self, file: &str) -> Option<&Page> {
        self.pages().find(|p| p.file == file)
    }

    /// Прочитано из базы. `no_table` — таблица есть, а не прочиталась (переписывается, пересохранена не нами): статьи, подобранные без неё, хуже
    /// прежних. true — текст раскрытой страницы нарисуют заново: она стала другой, исчезла или пропустила вперёд ту, что была выше, — и фокус
    /// из него пропадёт.
    pub(super) fn take(&mut self, fresh: Fresh, no_table: bool) -> bool {
        let before: Vec<Page> = self.pages().cloned().collect();
        if let Ok(answer) = fresh.answer {
            (self.answer, self.stamp) = (answer, fresh.stamp);
        }
        if !no_table || self.articles.is_empty() {
            self.articles = fresh.articles;
        }
        let after: Vec<&Page> = self.pages().collect();
        let place = |pages: &[&Page]| pages.iter().position(|p| p.file == self.open);
        let before: Vec<&Page> = before.iter().collect();
        let leaves = match (place(&before), place(&after)) {
            (Some(was), Some(is)) => before[was] != after[is] || before[..was].iter().any(|p| after[is..].iter().any(|a| a.file == p.file)),
            (was, _) => was.is_some(),
        };
        self.note.clear(); // было о прежнем файле; а `open` остаётся: git подменяет файл в два шага — вернётся раскрытым
        leaves
    }

    pub(super) fn show(&self, w: &MainWindow) {
        let name = if w.global::<Mode>().get_alone() { "Разбор задачи" } else { "Разбор заявки" };
        let answer = self.answer.as_ref().map(|p| data(p, name));
        w.set_page_answer(answer.is_some());
        put(&self.rows, answer.into_iter().chain(self.articles.iter().map(|p| data(p, &p.title))).collect());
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
    /// заново, не успев получить ответ. Пока карточку не видно (панель закрыта, окно в трее), смотреть незачем.
    fn look_at_answer(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let st = state.borrow();
        let mut similar = st.similar.borrow_mut();
        let seen = w.window().is_visible() && w.get_panel_open();
        let Some((dir, id)) = similar.answer_place().filter(|_| seen && similar.settled() && !similar.pages.watching.on()) else {
            return;
        };
        let (run, generation, tell) = (similar.pages.watching.start(), similar.generation, teller(inbox, w));
        let answer = move |stamp| tell(Message::Similar(Answer::Stamped { run, generation, stamp }));
        work::ask(Job::AnswerStamp, move || Ok(stamp_of(&dir, id)), answer);
    }

    /// Отметка файла разбора; сменилась — база спрашивается снова (показанное остаётся, пока читают). Взгляд упал — посмотрит следующий.
    pub(super) fn answer_stamped(state: &Rc<RefCell<State>>, run: u64, generation: u64, stamp: Result<Stamp, String>) {
        let changed = {
            let st = state.borrow();
            let similar = &mut *st.similar.borrow_mut();
            let ended = similar.pages.watching.end(run) && generation == similar.generation;
            // базу как раз читают (пауза кончилась следом за взглядом) — отметка придёт с прочитанным, а новый вопрос выбросил бы его
            ended && similar.settled() && stamp.is_ok_and(|stamp| stamp != similar.pages.stamp)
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
            diagnostics::used(Use::Page);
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
