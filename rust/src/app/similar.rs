//! «Похожие решённые» в панели (1.6.0): что в базе знаний похоже на открытую карточку и чем это закрыли. Правила — `similar.rs`, файл заявки —
//! `export/read.rs`; здесь — когда искать (пауза, поток, ответ не о той карточке) и что раскрыто.

use super::pages::{Pages, Stamp};
use super::panel::{is_web, shown_text};
use super::*;
use crate::SimilarData;
use crate::export::{read, table};
use crate::pages::{self, Shelf};
use crate::similar::{self, Question, Similar as Solved};

/// Сколько последних комментариев показать у раскрытой: чем кончилось — в них, а целиком заявка — в окне поиска.
const LAST: usize = 3;
/// Длиннее комментарий обрывается: в панели читают суть, письмо с цитатами — в окне поиска.
const LONG: usize = 600;

/// О чём спрошено: сменилось хоть что-то — искать снова.
#[derive(Clone, PartialEq)]
struct Asked {
    key: String,
    question: Question,
    dir: PathBuf,
    closed: crate::rules::ClosedNames,
    /// Сколько раз база менялась (`similar_again`).
    base: u64,
}

/// Что поток принёс окну.
pub(super) enum Answer {
    /// Похожие; None — базы в папке нет; `unread` — а может, и есть, но не прочиталась (сетевой диск отвалился, таблица переписывается).
    /// `shelf` — разбор и статьи (`app/pages.rs`), `stamp` — отметка файла разбора до того, как его прочли.
    Found { generation: u64, found: Option<Vec<Solved>>, unread: bool, shelf: Shelf, stamp: Stamp },
    /// Сказанное в раскрытой; None — файла в базе уже нет.
    Read { page: u64, said: Option<Said> },
    /// Отметка файла разбора сейчас.
    Stamped { generation: u64, stamp: Stamp },
}

pub(super) struct Said {
    answer: String,
    comments: Vec<read::Comment>,
}

/// Раскрытая строка: номер заявки и что под ней.
#[derive(Default)]
struct Opened {
    id: i32,
    note: String,
    /// Ответ целиком; пусто — показывается тот, что в строке.
    answer: String,
    comments: Vec<CommentData>,
}

#[derive(Default)]
pub(super) struct Similar {
    asked: Option<Asked>,
    base: u64,
    /// Номера последних вопроса и чтения: ответ на прежний не показывается.
    pub(super) generation: u64,
    page: u64,
    found: Option<Vec<Solved>>,
    /// Последнему вопросу ответа нет: базы не нашлось. Повторный выбор карточки спросит снова (`ask_anew`).
    unanswered: bool,
    /// Поток читает базу: второй не начинается, пока диск отвечает первому.
    reading: bool,
    opened: Option<Opened>,
    pause: Timer,
    rows: Rc<VecModel<SimilarData>>,
    comments: Rc<VecModel<CommentData>>,
    pub(super) pages: Pages,
}

impl Similar {
    /// Папка базы и номер открытой карточки.
    pub(super) fn answer_place(&self) -> Option<(PathBuf, Option<i32>)> {
        self.asked.as_ref().map(|a| (a.dir.clone(), a.question.id))
    }

    /// На последний вопрос ответили: ни паузы, ни чтения.
    pub(super) fn settled(&self) -> bool {
        !self.reading && !self.pause.running()
    }

    fn forget(&mut self) {
        self.pause.stop();
        self.asked = None;
        self.found = None;
        self.close();
        self.pages.forget();
    }

    fn close(&mut self) {
        self.opened = None;
    }

    fn solved(&self, id: i32) -> Option<&Solved> {
        self.found.iter().flatten().find(|s| s.id == id)
    }

    /// Последние комментарии раскрытой — из её файла, в потоке.
    fn read_opened(&mut self, w: &MainWindow, inbox: &Arc<Mutex<Vec<Message>>>) {
        self.page += 1;
        let Some(solved) = self.opened.as_ref().and_then(|o| self.solved(o.id)) else { return };
        let Some(dir) = self.asked.as_ref().map(|a| a.dir.clone()) else { return };
        let (file, solution) = (solved.file.clone(), solved.solution.clone());
        let (page, weak, inbox) = (self.page, w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let said = read::text(&dir, &file).map(|text| said_in(&text, &solution));
            post(&inbox, &weak, Message::Similar(Answer::Read { page, said }));
        });
    }
}

fn row_data(s: &Solved) -> SimilarData {
    SimilarData {
        id: s.id,
        number: format!("#{}", s.id).into(),
        title: s.title.as_str().into(),
        closed: s.closed.as_str().into(),
        repeats: if s.repeats == 0 {
            SharedString::default()
        } else {
            format!("ещё {} {}", s.repeats, plural(s.repeats as i64, "такая же", "такие же", "таких же")).into()
        },
        // выгрузка пишет ответ одной строкой, но таблицу правят и руками
        solution: crate::export::one_line(&s.solution).into(),
        web: is_web(&s.url),
    }
}

/// Что прочитано из файла раскрытой: ответ целиком (в таблице он одной строкой, а длинный — обрезан, с «…»; в файле такого нет — пусто) и
/// последние комментарии — без пустых и без него.
fn said_in(text: &str, solution: &str) -> Said {
    let is_answer = |c: &read::Comment| {
        let text = crate::export::one_line(&c.text);
        !c.internal && solution.strip_suffix('…').map_or(text == solution, |start| text.starts_with(start.trim_end()))
    };
    let mut comments: Vec<read::Comment> = read::comments(text).into_iter().filter(|c| !c.text.is_empty()).collect();
    let answer = comments.iter().rposition(is_answer).map_or(String::new(), |i| comments.remove(i).text);
    comments.drain(..comments.len().saturating_sub(LAST));
    Said { answer, comments }
}

fn comment(c: read::Comment) -> CommentData {
    CommentData {
        when: c.when.into(),
        author: c.author.into(),
        text: shown_text(&c.text, LONG).into(),
        internal: c.internal,
        status: c.status.into(),
    }
}

impl App {
    /// Раздел панели по состоянию — вызывается с каждым показом панели (`show_panel_in`). Вопрос сменился — ищется снова, через паузу; сменилась
    /// карточка — прежние строки уходят сразу. Закрытой панели искать незачем.
    pub(super) fn show_similar(w: &MainWindow, st: &State) {
        let key = w.get_selected_key().to_string();
        let similar = &mut *st.similar.borrow_mut();
        let asked = st.board.find(&key).filter(|_| w.get_panel_open()).map(|t| Asked {
            key,
            question: Question {
                id: t.intraservice_id,
                title: t.title.clone(),
                description: t.description.clone(),
                service: t.service.clone().unwrap_or_default(),
                open: st.board.all().filter(|t| t.status != Status::Done).filter_map(|t| t.intraservice_id).collect(),
            },
            dir: st.settings.knowledge_path(&st.data_dir),
            closed: st.settings.closed_names(),
            base: similar.base,
        });
        match asked {
            None => similar.forget(),
            Some(asked) if similar.asked.as_ref() != Some(&asked) => {
                if similar.asked.as_ref().is_none_or(|a| a.key != asked.key || a.dir != asked.dir) {
                    similar.forget();
                }
                similar.generation += 1; // ответ на прежний вопрос уже не нужен
                similar.unanswered = false;
                if asked.question.id.is_some() {
                    App::watch_answer(w, &similar.pages, st.answer_watch);
                }
                similar.asked = Some(asked);
                let weak = w.as_weak();
                similar.pause.start(TimerMode::SingleShot, PANEL_PAUSE, move || {
                    if let Some(w) = weak.upgrade() {
                        w.invoke_similar_due();
                    }
                });
            }
            Some(_) => {}
        }
        put(&similar.rows, similar.found.iter().flatten().map(row_data).collect());
        w.set_similar_message(if similar.found.as_ref().is_some_and(Vec::is_empty) { "в базе знаний похожих нет" } else { "" }.into());
        let opened = similar.opened.as_ref();
        w.set_similar_open(opened.map_or(0, |o| o.id));
        w.set_similar_note(opened.map_or("", |o| o.note.as_str()).into());
        w.set_similar_answer(opened.map_or("", |o| o.answer.as_str()).into());
        put(&similar.comments, opened.map_or(Vec::new(), |o| o.comments.clone()));
        similar.pages.show(w);
    }

    /// Файлы базы сменились (заход, выгрузка, другая папка): открытой карточке ищется снова.
    pub(super) fn similar_again(state: &Rc<RefCell<State>>) {
        let st = state.borrow();
        st.similar.borrow_mut().base += 1;
        if let Some(w) = st.main.upgrade() {
            App::show_similar(&w, &st);
        }
    }

    /// Карточку выбрали или открыли панель: базы в прошлый раз не нашлось (сетевой диск отвалился, таблица переписывалась) — спросить снова.
    pub(super) fn ask_anew(st: &State) {
        let similar = &mut *st.similar.borrow_mut();
        if similar.unanswered {
            similar.asked = None;
        }
    }

    /// Пауза прошла: таблица и файлы базы читаются в потоке (база бывает на сетевом диске). Одно чтение за раз: диск не отвечает, а карточки
    /// листают — потоки копились бы, и нужный ответ ждал бы всех прежних.
    fn look_for_similar(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let st = state.borrow();
        let mut similar = st.similar.borrow_mut();
        if !w.get_panel_open() {
            return similar.forget(); // закрыли, пока шла пауза: откроют — спросим
        }
        let Some(asked) = similar.asked.clone().filter(|_| !similar.reading) else { return };
        similar.reading = true;
        let (generation, weak, inbox) = (similar.generation, w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            // паника потока оставила бы раздел «читающим» навсегда
            let look = || {
                let stamp = pages::stamp(&asked.dir, asked.question.id);
                let rows = table::read(&asked.dir);
                let shelf = pages::look(&asked.dir, &asked.question, rows.as_deref().unwrap_or_default());
                (rows.map(|rows| similar::look(&asked.dir, &rows, &asked.question, &asked.closed)), shelf, stamp)
            };
            let (found, shelf, stamp) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(look)).unwrap_or_default();
            let unread = found.is_none() && (!asked.dir.is_dir() || asked.dir.join(table::TABLE_FILE).exists());
            post(&inbox, &weak, Message::Similar(Answer::Found { generation, found, unread, shelf, stamp }));
        });
    }

    /// Щелчок по строке: раскрыть (прежняя закроется) или закрыть.
    fn toggle_similar(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, id: i32) {
        let st = state.borrow();
        {
            let similar = &mut *st.similar.borrow_mut();
            let again = similar.opened.as_ref().is_some_and(|o| o.id == id);
            similar.close();
            if !again && similar.solved(id).is_some() {
                similar.opened = Some(Opened { id, note: "читаю…".into(), ..Opened::default() });
                similar.read_opened(w, inbox);
            }
        }
        App::show_similar(w, &st);
    }

    /// Ответ потока; о прежнем вопросе — не нужен.
    pub(super) fn similar_answered(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, answer: Answer) {
        if let Answer::Stamped { generation, stamp } = answer {
            return App::answer_stamped(state, generation, stamp);
        }
        let mut late = false;
        {
            let st = state.borrow();
            let similar = &mut *st.similar.borrow_mut();
            match answer {
                Answer::Found { generation, found, unread, shelf, stamp } => {
                    similar.reading = false;
                    late = generation != similar.generation;
                    if !late {
                        similar.unanswered = found.is_none();
                    }
                    // не прочиталась — показанное остаётся: ту же карточку и папку уже спрашивали
                    if !late && !unread {
                        similar.found = found;
                        let mut leaves = similar.pages.take(shelf, stamp);
                        match similar.opened.as_ref().map(|o| similar.solved(o.id).is_some()) {
                            Some(true) => similar.read_opened(w, inbox), // заявку могли выгрузить снова; прочитанное видно, пока читается
                            Some(false) => {
                                similar.close();
                                leaves = true;
                            }
                            None => {}
                        }
                        // поле, где выделяли текст, исчезнет вместе со строкой — клавиши должна слышать доска
                        if leaves && w.get_similar_focused() {
                            w.set_similar_focused(false);
                            w.invoke_focus_board();
                        }
                    }
                }
                Answer::Read { page, said } if page == similar.page => {
                    if let Some(o) = &mut similar.opened {
                        o.note = match &said {
                            None => "файла заявки в базе уже нет",
                            Some(said) if said.comments.is_empty() => "других комментариев нет",
                            Some(_) => "",
                        }
                        .into();
                        let said = said.unwrap_or(Said { answer: String::new(), comments: Vec::new() });
                        o.answer = said.answer;
                        o.comments = said.comments.into_iter().map(comment).collect();
                    }
                }
                Answer::Read { .. } | Answer::Stamped { .. } => {}
            }
            // пока читали, спросили о другом, и пауза могла уже пройти впустую — ждёт своей или читается сейчас
            late = late && !similar.pause.running();
        }
        if late {
            App::look_for_similar(w, state, inbox);
        }
        App::show_similar(w, &state.borrow());
    }

    pub(super) fn wire_similar(&self) {
        let w = &self.window;
        {
            let st = self.state.borrow();
            let similar = st.similar.borrow();
            w.set_similar(ModelRc::from(similar.rows.clone()));
            w.set_similar_comments(ModelRc::from(similar.comments.clone()));
        }
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_similar_due(move || weak.upgrade().into_iter().for_each(|w| App::look_for_similar(&w, &state, &inbox)));
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_similar_toggle(move |id| weak.upgrade().into_iter().for_each(|w| App::toggle_similar(&w, &state, &inbox, id)));
        let weak = w.as_weak();
        w.on_similar_find(move |id| weak.upgrade().into_iter().for_each(|w| w.invoke_server_search(id.to_string().into())));
        let state = self.state.clone();
        w.on_similar_web(move |id| {
            let url = state.borrow().similar.borrow().solved(id).map(|s| s.url.clone());
            App::open_web(&state, &url.unwrap_or_default());
        });
    }
}
