//! Скриншот, файл, письмо — заметкой на открытую карточку (1.15.0): вставка и перетаскивание. Сами файлы кладёт в базу `export/notes.rs`.
//!
//! Порядок один: файл — в потоке, и только потом заметка. Прервалось посередине — в базе лишний файл, а не заметка о том, чего нет. Слова из поля
//! уходят в заметку вместе с файлом, а из поля — когда она уже есть.

use super::attachments::NOT_RUN;
use super::*;
use crate::attachments::runs;
use crate::board::Note;
use crate::clipboard::Pasted;
use crate::diagnostics::{self, Use};
use crate::export::files::{FILES_FOLDER, shard_of};
use crate::export::notes::{self, NoteFile};
use crate::export::visible;
use crate::{NoteFileData, centre};
use slint::platform::{Key, WindowEvent};
use slint::winit_030::winit::event::WindowEvent as WinitEvent;
use std::fs;

/// Файлы одного броска winit отдаёт по одному: столько после последнего — и бросок окончен.
const GATHER: Duration = Duration::from_millis(60);

const STORING: &str = "кладу в базу…";
const BUSY: &str = "Буфер обмена занят другой программой — нажмите ещё раз";
const UNREAD: &str = "Картинку из буфера обмена не прочитать — сохраните её файлом и перетащите на окно";
const NO_FOLDERS: &str = "папку не положить — только файлы";
const MOVED: &str = "Папку базы знаний сменили, пока файл клался, — он не лёг: приложите его ещё раз";
const NOT_WITH_REPLY: &str = "Файлы и скриншоты с ответом не уходят — положите их заметкой";
const NO_CARD: &str = "Откройте карточку — файл ляжет к ней";
const COVERED: &str = "Сначала закройте окно поверх доски";
const READ_ONLY_HERE: &str = "Доска только для чтения — файл положить некуда";
const ALONE: &str = "В своём режиме базы знаний нет — файл положить некуда";
const NO_NUMBER: &str = "У карточки нет номера заявки — файл положить некуда";
const NOT_IN_BASE: &str =
    "Файлы заметок лежат в базе знаний, а открытые заявки туда не идут — включите «Открытые заявки с доски — в базу знаний сами»";

/// Как файл заметки назван человеку: «скриншот 14:05» или своё имя, без «заметка … — ».
pub fn shown_name(name: &str) -> String {
    let name = visible(name);
    // второй в ту же секунду — « (2)»
    let picture = |rest: &str| rest.strip_suffix(".png").is_some_and(|rest| rest.is_empty() || rest.starts_with(" ("));
    match notes::stamped(&name) {
        Some((at, rest)) if picture(rest) => at.format("скриншот %H:%M").to_string(),
        Some((_, rest)) => rest.strip_prefix(" — ").unwrap_or(&name).to_string(),
        None => name,
    }
}

/// Файлы, что тащат из Проводника: winit говорит о каждом отдельно, а бросок — один.
#[derive(Debug, Default)]
pub struct Drag {
    over: HashSet<PathBuf>,
    dropped: Vec<PathBuf>,
}

impl Drag {
    /// Файл над окном (`HoveredFile`).
    pub fn hover(&mut self, file: &Path) {
        self.over.insert(file.to_path_buf());
    }

    /// Унесли (`HoveredFileCancelled`) — или мышь ходит уже без файлов.
    pub fn leave(&mut self) {
        self.over.clear();
    }

    /// Файл отпустили над окном (`DroppedFile`).
    pub fn drop(&mut self, file: PathBuf) {
        self.over.clear();
        self.dropped.push(file);
    }

    /// Сколько файлов сейчас над окном; 0 — подсказки нет.
    pub fn over(&self) -> usize {
        self.over.len()
    }

    /// Всё, что отпустили, — один раз.
    pub fn take(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.dropped)
    }
}

/// Событие перетаскивания — от фильтра окна (`heard`) доске.
enum Dragged {
    Over(PathBuf),
    Left,
    Dropped(PathBuf),
}

/// Куда попадёт файл, если дать его сейчас.
enum Place {
    Card {
        key: String,
        ticket: i32,
    },
    /// Карточка открыта, а класть некуда: почему.
    Nowhere {
        key: String,
        why: String,
    },
    /// Поверх доски пишут ответ.
    Reply,
    /// Карточки на экране нет: что сделать.
    Hidden(&'static str),
}

impl Place {
    /// Подсказка, пока над окном столько файлов.
    fn hint(&self, files: usize) -> String {
        match self {
            Place::Card { ticket, .. } if files == 1 => format!("Отпустите — файл ляжет к заявке #{ticket}"),
            Place::Card { ticket, .. } => format!("Отпустите — файлы ({files}) лягут к заявке #{ticket}"),
            Place::Nowhere { why, .. } => why.clone(),
            Place::Reply => NOT_WITH_REPLY.into(),
            Place::Hidden(what) => (*what).into(),
        }
    }
}

/// Одна укладка: чья, куда и с какими словами.
struct Job {
    id: u64,
    key: String,
    ticket: i32,
    at: Date,
    /// Папка базы, как она названа в настройках, и она же путём.
    folder: String,
    dir: PathBuf,
    words: String,
}

/// Чем укладка кончилась.
pub(super) struct Stored {
    id: u64,
    /// Имена в базе и откуда файл взят (картинка из буфера — ниоткуда).
    names: Vec<(String, Option<PathBuf>)>,
    failed: Vec<String>,
}

/// Чьи слова в поле, когда их заметка не вышла (номера укладок — с единицы).
const FREE: u64 = 0;

/// Вставленное и брошенное: что кладётся, что сказано.
#[derive(Default)]
pub(super) struct Pastes {
    jobs: Vec<Job>,
    last_id: u64,
    /// Начало поля, по порядку вставок: какие слова, буква в букву, ушли с какой укладкой. `FREE` остаются, пока за ними стоят чужие.
    held: Vec<(u64, String)>,
    /// Строка над полем заметки — у этой карточки.
    said: (String, String),
    /// Что легло последним — у этой карточки: раздел заметок часто за краем панели, и нового в нём не увидели бы.
    done: (String, String),
    /// Что сказано под файлом заметки, который открывали последним: имя и слова.
    file_said: (String, String),
    drag: Drag,
    /// Куда отпустили то, что ещё собирается.
    dropped_on: Option<Place>,
    gather: Timer,
}

impl Pastes {
    /// Открыли другую карточку: сказанное было о прежней.
    pub(super) fn hush(&mut self) {
        self.said = Default::default();
        self.done = Default::default();
        self.file_said = Default::default();
    }

    /// Сколько байт в начале поля занято. Где человек слова переписал, они снова его: заметка их не уберёт.
    fn held(&mut self, field: &str) -> usize {
        let mut end = 0;
        let same = |(_, words): &&(u64, String)| {
            let same = field[end..].starts_with(words.as_str());
            end += if same { words.len() } else { 0 };
            same
        };
        let whole = self.held.iter().take_while(same).count();
        self.held.truncate(whole);
        end
    }

    /// Укладка кончилась: поле без её слов, если они уже в заметке (`laid`); нет — слова снова человека.
    fn give_back(&mut self, id: u64, field: &str, laid: bool) -> String {
        self.held(field);
        let Some(at) = self.held.iter().position(|(of, _)| *of == id) else { return field.to_string() };
        let start: usize = self.held[..at].iter().map(|(_, words)| words.len()).sum();
        let end = start + self.held[at].1.len();
        if laid {
            self.held.remove(at);
        } else {
            self.held[at].0 = FREE;
        }
        while self.held.last().is_some_and(|(of, _)| *of == FREE) {
            self.held.pop();
        }
        if laid { [&field[..start], &field[end..]].concat() } else { field.to_string() }
    }
}

/// Слова заметки из поля: буфер Windows кончает строки на «\r\n».
fn words_of(field: &str) -> String {
    field.replace("\r\n", "\n").trim().to_string()
}

/// Положить всё, что дали. Зовётся в потоке: база и файл бывают на сетевом диске.
fn lay(id: u64, client: &intraservice::Client, dir: &Path, ticket: i32, at: Date, given: Vec<NoteFile>) -> Stored {
    let mut done = Stored { id, names: Vec::new(), failed: Vec::new() };
    let month = match notes::month_of(dir, ticket) {
        Some(month) => month,
        // файла заявки в базе ещё нет
        None => match client.get_task(ticket) {
            Ok(task) => shard_of(task.created.as_ref()),
            Err(e) => {
                done.failed.push(format!("Заявку #{ticket} не прочитать — файл положить некуда: {}", intraservice::brief(&e)));
                return done;
            }
        },
    };
    for file in given {
        let from = match &file {
            NoteFile::File(path) => Some(path.clone()),
            NoteFile::Picture(_) => None,
        };
        let stored = match &from {
            Some(path) if path.is_dir() => Err(NO_FOLDERS.to_string()),
            _ => notes::store(dir, ticket, &month, at.with_timezone(&Local).naive_local(), &file),
        };
        match stored {
            Ok(name) => done.names.push((name, from)),
            Err(why) if done.failed.contains(&why) => {}
            Err(why) => done.failed.push(why),
        }
    }
    done
}

/// Месяцы, где у заявки есть папка файлов: спрашивается сама папка — до первого захода файла заявки в базе нет.
fn months(dir: &Path, ticket: i32) -> impl Iterator<Item = String> {
    let months = fs::read_dir(dir.join(FILES_FOLDER)).into_iter().flatten().flatten();
    months.filter(move |month| month.path().join(ticket.to_string()).is_dir()).map(|month| month.file_name().to_string_lossy().into_owned())
}

fn find(dir: &Path, ticket: i32, name: &str) -> Option<PathBuf> {
    let place = |month: String| dir.join(FILES_FOLDER).join(month).join(ticket.to_string()).join(name);
    months(dir, ticket).map(place).find(|path| path.is_file())
}

/// Файлы заметки — строками; у заметки, что уже в панели, модель прежняя: с новой `put` заменил бы всю строку, а с ней ушло бы выделение.
pub(super) fn note_files(st: &State, note: &Note) -> ModelRc<NoteFileData> {
    let old = st.rows.notes.iter().find(|row| row.id == note.id.as_str()).map(|row| row.files);
    let model = old.unwrap_or_else(|| ModelRc::new(VecModel::default()));
    let (said_of, said) = &st.pastes.file_said;
    let row = |name: &String| NoteFileData {
        name: name.as_str().into(),
        shown: shown_name(name).into(),
        message: if said_of == name { said.as_str() } else { "" }.into(),
    };
    if let Some(rows) = model.as_any().downcast_ref::<VecModel<NoteFileData>>() {
        put(rows, note.files.iter().map(row).collect());
    }
    model
}

/// События winit о файлах из Проводника — доске (`repaint::on_event`).
pub(super) fn heard(w: &MainWindow, event: &WinitEvent) {
    let dragged = match event {
        WinitEvent::HoveredFile(file) => Dragged::Over(file.clone()),
        WinitEvent::DroppedFile(file) => Dragged::Dropped(file.clone()),
        WinitEvent::HoveredFileCancelled => Dragged::Left,
        // «унесли» могло потеряться, а мышь ходит по окну уже без файлов
        WinitEvent::CursorMoved { .. } if !w.get_drop_hint().is_empty() => Dragged::Left,
        _ => return,
    };
    let mut data = DataTransfer::default();
    data.set_user_data(Rc::new(dragged));
    w.invoke_dragged(data);
}

/// Вставка — полю с курсором: Slint узнаёт её только как Ctrl+«v», а не на русской раскладке, не при Caps Lock и не как Shift+Insert.
/// `shift` — какой Shift нажат; пусто — нажат Ctrl.
fn press_v(window: &slint::Window, shift: SharedString) {
    let (down, up) = (|text| WindowEvent::KeyPressed { text }, |text| WindowEvent::KeyReleased { text });
    let v = [down("v".into()), up("v".into())];
    if shift.is_empty() {
        v.into_iter().for_each(|event| window.dispatch_event(event));
        return;
    }
    let before = [up(shift.clone()), down(Key::Control.into())];
    let after = [up(Key::Control.into()), down(shift)];
    before.into_iter().chain(v).chain(after).for_each(|event| window.dispatch_event(event));
}

impl App {
    /// Почему к этой карточке файл не положить.
    fn no_place(st: &State, t: &Ticket) -> Option<String> {
        if st.store.is_none() {
            Some(READ_ONLY_HERE.into())
        } else if st.alone() {
            Some(ALONE.into())
        } else if t.intraservice_id.is_none() {
            Some(NO_NUMBER.into())
        } else if !st.settings.knowledge_open_tickets {
            Some(NOT_IN_BASE.into())
        } else if !open_can_run(st) {
            let client = st.client.as_ref().map(|_| ()).map_err(String::as_str);
            Some(format!("{} — файл положить некуда", centre::why_not(true, client, &st.settings)))
        } else {
            None
        }
    }

    fn place(w: &MainWindow, st: &State) -> Place {
        if w.get_dialog_open() || w.get_palette_open() {
            return Place::Hidden(COVERED);
        }
        if w.get_reply_open() {
            return Place::Reply;
        }
        let Some(t) = st.board.find(&w.get_selected_key()).filter(|_| w.get_panel_open()) else { return Place::Hidden(NO_CARD) };
        match (App::no_place(st, t), t.intraservice_id) {
            (None, Some(ticket)) => Place::Card { key: t.id.clone(), ticket },
            (why, _) => Place::Nowhere { key: t.id.clone(), why: why.unwrap_or_default() },
        }
    }

    /// Ctrl+V: true — взято; false — слова или ничего: клавиша остаётся полю с курсором.
    fn paste(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) -> bool {
        let (place, read) = {
            let st = state.borrow();
            (App::place(w, &st), st.outside.pasted.clone())
        };
        if matches!(place, Place::Hidden(_)) {
            return false;
        }
        let pasted = read(); // состояние отпущено: занятый буфер ждут
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        if [BUSY, UNREAD].contains(&st.pastes.said.1.as_str()) {
            st.pastes.said = Default::default();
            App::show_note_message(w, st);
        }
        let given = match pasted {
            Pasted::Files(files) => files.into_iter().map(NoteFile::File).collect(),
            Pasted::Picture(png) => vec![NoteFile::Picture(png)],
            // у формы ответа строка своя, и поле попробует само
            Pasted::Busy if matches!(place, Place::Reply) => return false,
            Pasted::Unread if matches!(place, Place::Reply) => Vec::new(),
            Pasted::Busy | Pasted::Unread => {
                let why = if pasted == Pasted::Busy { BUSY } else { UNREAD };
                st.pastes.said = (w.get_selected_key().into(), why.into());
                App::show_note_message(w, st);
                return true;
            }
            Pasted::Text | Pasted::Nothing => return false,
        };
        App::give(w, st, inbox, place, given);
        true
    }

    /// Файлы дали — вставкой или броском.
    fn give(w: &MainWindow, st: &mut State, inbox: &Arc<Mutex<Vec<Message>>>, place: Place, given: Vec<NoteFile>) {
        match place {
            Place::Card { key, ticket } => App::store_files(w, st, inbox, key, ticket, given),
            Place::Nowhere { key, why } => {
                st.pastes.said = (key, why);
                App::show_note_message(w, st);
            }
            // строка — только на экране: что форма говорила о самом ответе, вернётся с первой правкой
            Place::Reply => {
                let mut reply = w.get_reply();
                (reply.note, reply.note_problem) = (NOT_WITH_REPLY.into(), false);
                w.set_reply(reply);
            }
            Place::Hidden(_) => {}
        }
    }

    /// Положить файлы в базу в потоке; заметка — когда они лягут (`stored`).
    fn store_files(w: &MainWindow, st: &mut State, inbox: &Arc<Mutex<Vec<Message>>>, key: String, ticket: i32, given: Vec<NoteFile>) {
        let Ok(client) = st.client.clone() else { return }; // `no_place` её уже спросил
        let field = w.get_note_text();
        let held = field[st.pastes.held(&field)..].to_string();
        st.pastes.last_id += 1;
        let (id, at, dir) = (st.pastes.last_id, now(), st.settings.knowledge_path(&st.data_dir));
        let folder = st.settings.knowledge_dir.clone();
        st.pastes.jobs.push(Job { id, key, ticket, at, folder, dir: dir.clone(), words: words_of(&held) });
        st.pastes.held.push((id, held));
        st.pastes.said = Default::default();
        st.pastes.done = Default::default();
        App::show_note_message(w, st);
        let (tell, fell) = (teller(inbox, w), teller(inbox, w));
        let store = move || {
            let stored = lay(id, &client, &dir, ticket, at, given);
            // в словах отказа — имя файла: в отчёт оно не пройдёт, а коды пройдут
            let done = stored.failed.first().map_or(Ok(()), |why| Err(format!("файл в базу не лёг: {why}")));
            tell(Message::Stored(stored));
            done
        };
        let nothing = move |why| Stored { id, names: Vec::new(), failed: vec![why] };
        work(work::Job::NoteFiles, store, move |why| fell(Message::Stored(nothing(why))));
    }

    /// Файлы легли — теперь заметка: своей карточке, какая бы ни была открыта. Карточки уже нет или базу сменили — файлы убираются обратно.
    pub(super) fn stored(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>, done: Stored) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Some(at) = st.pastes.jobs.iter().position(|job| job.id == done.id) else { return };
        let job = st.pastes.jobs.remove(at);
        let files: Vec<String> = done.names.iter().map(|(name, _)| name.clone()).collect();
        let moved = !autoexport::same_folder(&job.folder, &st.settings.knowledge_dir, &st.data_dir);
        let here = st.board.find(&job.key).is_some_and(|t| t.intraservice_id == Some(job.ticket));
        let laid = here && !moved && !files.is_empty();
        w.set_note_text(st.pastes.give_back(job.id, &w.get_note_text(), laid).into());
        App::show_note_message(w, st);
        let Some(t) = st.board.find_mut(&job.key).filter(|_| laid) else {
            let why = if moved { MOVED.to_string() } else { done.failed.join("\n") };
            App::drop_note_files(st, job.dir.clone(), job.ticket, files);
            // карточку удалили — о её файле говорить нечего
            if here {
                App::say_stored(w, st, &job, &why);
            }
            return;
        };
        let url = t.url.clone();
        let names: Vec<String> = files.iter().map(|name| shown_name(name)).collect();
        t.notes.insert(
            0,
            Note { id: crate::board::new_guid(), created_at: job.at, text: job.words.clone(), files, other: Default::default() },
        );
        if w.get_selected_key() == job.key.as_str() {
            st.pastes.done = (job.key.clone(), format!("{} — в заметках", names.join(", ")));
        }
        // ponytail: пометка «из интернета» — на потоке окна, как у вложений (`Shell` живёт только в нём): файл рядом и только что прочитан
        let shell = &st.attachments.shell;
        for (name, from) in &done.names {
            if shell.marks_matter
                && from.as_ref().is_some_and(|from| (shell.is_marked)(from))
                && let Some(copy) = find(&job.dir, job.ticket, name)
            {
                (shell.mark)(&copy, &url, "");
            }
        }
        if !done.failed.is_empty() {
            App::say_stored(w, st, &job, &done.failed.join("\n"));
        }
        if open_can_run(st) {
            App::pass_after_notes(st, Rc::downgrade(state), inbox.clone());
        }
        drop(guard);
        App::changed(w, state, timer, Scope::Card, &job.key);
    }

    /// Что не легло и почему — строкой в панели; карточка уже не на экране — окном поверх доски: файл пропал бы молча.
    fn say_stored(w: &MainWindow, st: &mut State, job: &Job, text: &str) {
        let heading = format!("Файл к заявке #{}", job.ticket);
        if st.replies.leaving {
            log(st, &format!("{heading}: {text}"));
        } else if w.get_panel_open() && w.get_selected_key() == job.key.as_str() {
            // рядом могла кончиться другая укладка: её слова — тоже
            let line = match std::mem::take(&mut st.pastes.said).1 {
                before if before.is_empty() || before == text => text.to_string(),
                before => format!("{before}\n{text}"),
            };
            st.pastes.said = (job.key.clone(), line);
            App::show_note_message(w, st);
        } else {
            App::tell(w, st, &heading, text);
        }
    }

    /// Строка над полем заметки у выбранной карточки.
    pub(super) fn show_note_message(w: &MainWindow, st: &State) {
        let key = w.get_selected_key();
        let storing = st.pastes.jobs.iter().any(|job| key == job.key.as_str());
        let of = |(card, words): &(String, String)| SharedString::from(if key == card.as_str() { words } else { "" });
        w.set_note_message(if storing { STORING.into() } else { of(&st.pastes.said) });
        w.set_note_done(of(&st.pastes.done));
    }

    /// Enter в поле заметки. Слова, что уже ушли с файлом, второй заметкой не станут: они ждут его в поле.
    fn enter_note(w: &MainWindow, state: &Rc<RefCell<State>>, text: &str, add: &impl Fn(SharedString)) {
        let field = w.get_note_text();
        let (held, typed) = {
            let mut st = state.borrow_mut();
            let held = &field[..st.pastes.held(&field)];
            let typed = words_of(text.strip_prefix(held).unwrap_or(text));
            if !typed.is_empty() {
                st.pastes.said = Default::default();
                diagnostics::used(Use::Note);
            }
            (held, typed)
        };
        add(typed.into());
        w.set_note_text(held.into());
    }

    /// Щелчок по файлу заметки — по правилам вложений (`open_file`): что Windows запустит, то только показано в папке.
    fn open_note_file(w: &MainWindow, state: &Rc<RefCell<State>>, name: &str) {
        let (path, open, show, dangerous) = {
            let st = state.borrow();
            let ticket = st.board.find(&w.get_selected_key()).and_then(|t| t.intraservice_id);
            let sh = &st.attachments.shell;
            let path = ticket.and_then(|ticket| find(&st.settings.knowledge_path(&st.data_dir), ticket, name));
            (path, sh.open.clone(), sh.show_in_folder.clone(), sh.is_dangerous.clone())
        };
        let said = match path {
            None => "файла нет".to_string(),
            Some(path) if runs(name) || dangerous(&path) => {
                show(&path);
                NOT_RUN.to_string()
            }
            Some(path) => open(&path).err().map_or(String::new(), |e| format!("не открылся: {e}")),
        };
        state.borrow_mut().pastes.file_said = (name.to_string(), said);
        App::show_panel_in(w, &state.borrow(), false);
    }

    /// Убрать из базы файлы, которых больше не называет ни одна заметка этой заявки; не вышло — строка в журнале.
    fn drop_note_files(st: &State, dir: PathBuf, ticket: i32, names: Vec<String>) {
        if names.is_empty() {
            return;
        }
        let cards = st.board.all().filter(|t| t.intraservice_id == Some(ticket));
        let still: Vec<String> = cards.flat_map(|t| &t.notes).flat_map(|n| &n.files).cloned().collect();
        let journal = st.journal.clone();
        let drop_files = move || {
            let dropped = months(&dir, ticket).map(|month| notes::drop_files(&dir, ticket, &month, &names, &still));
            let failed = dropped.fold(Ok(()), Result::and);
            if let (Err(e), Some(journal)) = (&failed, journal) {
                journal::append(&journal, &format!("Файл остался в базе знаний, хотя заметки с ним уже нет: {e}"));
            }
            failed.map_err(|e| e.to_string())
        };
        work(work::Job::NoteDrop, drop_files, |_| {}); // строка о сбое в журнале уже есть, а человеку тут сказать нечего
    }

    /// ✕ у заметки с файлами — сначала вопрос; false — файлов у неё нет, спрашивать не о чем.
    fn ask_about_note(w: &MainWindow, st: &mut State, id: &str) -> bool {
        let Some(t) = st.board.find(&w.get_selected_key()).filter(|_| st.store.is_some()) else { return false };
        let Some(note) = t.notes.iter().find(|n| n.id == id && !n.files.is_empty()) else { return false };
        let names: Vec<String> = note.files.iter().map(|name| shown_name(name)).collect();
        let text = format!("Вместе с ней из базы знаний уйдут файлы: {}.", names.join(", "));
        let asked = Ask::DeleteNote { key: t.id.clone(), id: id.to_string() };
        App::ask(w, st, asked, "Удалить заметку?", &text, "Удалить", "Отмена");
        true
    }

    /// «Удалить» — на вопрос о заметке: она уходит сразу, её файлы — следом.
    pub(super) fn delete_note_with_files(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        key: &str,
        id: &str,
    ) {
        {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Some(t) = st.board.find_mut(key).filter(|_| st.store.is_some()) else { return };
            let Some(files) = t.notes.iter().find(|n| n.id == id).map(|n| n.files.clone()) else { return };
            t.delete_note(id);
            if let Some(ticket) = t.intraservice_id {
                App::drop_note_files(st, st.settings.knowledge_path(&st.data_dir), ticket, files);
                if open_can_run(st) {
                    App::pass_after_notes(st, Rc::downgrade(state), inbox.clone());
                }
            }
        }
        App::changed(w, state, timer, Scope::Card, key);
    }

    fn dragged(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, dragged: &Dragged) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        match dragged {
            Dragged::Over(file) => st.pastes.drag.hover(file),
            Dragged::Left => st.pastes.drag.leave(),
            Dragged::Dropped(file) => {
                // куда — решает миг броска: пока файлы собираются, могут открыть другую карточку
                if st.pastes.dropped_on.is_none() {
                    st.pastes.dropped_on = Some(App::place(w, st));
                }
                st.pastes.drag.drop(file.clone());
                let (weak, state, inbox) = (w.as_weak(), Rc::downgrade(state), inbox.clone());
                st.pastes.gather.start(TimerMode::SingleShot, GATHER, move || {
                    let (Some(w), Some(state)) = (weak.upgrade(), state.upgrade()) else { return };
                    let mut st = state.borrow_mut();
                    let given = st.pastes.drag.take().into_iter().map(NoteFile::File).collect();
                    if let Some(place) = st.pastes.dropped_on.take() {
                        App::give(&w, &mut st, &inbox, place, given);
                    }
                });
            }
        }
        let hint = match st.pastes.drag.over() {
            0 => String::new(),
            files => App::place(w, st).hint(files),
        };
        w.set_drop_hint(hint.into());
    }

    /// Выход: что уже кладётся — дождаться, не дольше `leave_wait`; не дождались — в журнал.
    pub(super) fn finish_storing(&self) {
        let until = crate::clock::instant() + self.leave_wait();
        while !self.state.borrow().pastes.jobs.is_empty() && crate::clock::instant() < until {
            std::thread::sleep(Duration::from_millis(20));
            self.window.invoke_deliver();
        }
        let st = self.state.borrow();
        for job in &st.pastes.jobs {
            log(&st, &format!("Файл к заявке #{}: программу закрыли раньше, чем он лёг в базу знаний", job.ticket));
        }
    }

    pub(super) fn wire_attach_note(&self) {
        let w = &self.window;
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_paste(move || weak.upgrade().is_some_and(|w| App::paste(&w, &state, &inbox)));
        let weak = w.as_weak();
        w.on_press_v(move |shift| weak.upgrade().into_iter().for_each(|w| press_v(w.window(), shift.clone())));
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_dragged(move |data| {
            let Some(event) = data.user_data().and_then(|d| d.downcast::<Dragged>().ok()) else { return };
            weak.upgrade().into_iter().for_each(|w| App::dragged(&w, &state, &inbox, &event));
        });
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_note_edited(move |field| {
            let mut st = state.borrow_mut();
            st.pastes.held(&field);
            // пишут дальше — то, что легло, уже увидели
            if !std::mem::take(&mut st.pastes.done).1.is_empty() {
                weak.upgrade().into_iter().for_each(|w| App::show_note_message(&w, &st));
            }
        });
        let add = self.edit_notes(|t, text| t.add_note(text, now()));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_add_note(move |text| weak.upgrade().into_iter().for_each(|w| App::enter_note(&w, &state, &text, &add)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_open_note_file(move |name| weak.upgrade().into_iter().for_each(|w| App::open_note_file(&w, &state, &name)));
        let delete = self.edit_notes(|t, id| t.delete_note(id));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_delete_note(move |id| {
            let asked = weak.upgrade().is_some_and(|w| App::ask_about_note(&w, &mut state.borrow_mut(), &id));
            if !asked {
                delete(id);
            }
        });
    }
}
