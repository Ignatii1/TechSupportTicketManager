//! База знаний в окне поиска: что из найденного в ней лежит, её папка, строка о последнем заходе автообновления и «Спросить
//! базу знаний» о показанной заявке.

use super::*;
use crate::export::ask::{file_in_base, places_in_base, request};

impl App {
    /// Колонка «База знаний»: файлы найденных заявок ищутся в папке базы в потоке (она может быть и на сетевом диске).
    pub(super) fn read_bases(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let (rows, generation) = {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            if f.results.rows.is_empty() {
                return;
            }
            next(&mut f.base_generation);
            (f.results.rows.clone(), f.base_generation)
        };
        let dir = PathBuf::from(s.get_folder().trim());
        let tell = answers(inbox, s);
        let look = move || Ok(rows.iter().map(|r| r.id).zip(places_in_base(&dir, &rows)).collect());
        work::ask(Job::FindPlaces, look, move |places| tell(Found::Bases { generation, places }));
    }

    /// В базе новое (кончился заход автовыгрузки или «В базу знаний» из панели) — строка о базе и колонка окна поиска, если оно показано.
    pub(in crate::app) fn base_changed(state: &Rc<RefCell<State>>) {
        let handle = state.borrow().finder.handle.clone();
        App::tell_quick_search(state);
        App::look_at_base(state);
        App::similar_again(state);
        let Some((s, inbox)) = handle.and_then(|(weak, inbox)| Some((weak.upgrade()?, inbox))) else { return };
        if s.window().is_visible() {
            App::show_base_line(&s, &state.borrow());
            App::read_bases(&s, state, &inbox);
        }
    }

    /// Шапка окна: чем кончился последний заход, а не было его — будет ли.
    pub(super) fn show_base_line(s: &SearchWindow, st: &State) {
        let (line, state) = if !st.exports.line.is_empty() {
            let mut line = st.exports.line.chars();
            let first = line.next().into_iter().flat_map(char::to_uppercase);
            (first.chain(line).collect(), if autoexport::in_trouble(&st.exports.line) { 2 } else { 1 })
        } else if export_can_run(st) {
            ("База знаний обновляется сама".to_string(), 1)
        } else {
            ("База знаний сама не обновляется — включается в настройках".to_string(), 0)
        };
        s.set_base_line(line.into());
        s.set_base_state(state);
    }

    /// «Сменить…»: окно выбора папки начинает с нынешней, если она есть, иначе с папки данных. Выбранная — и есть база: сразу в
    /// настройки, туда же пишет автообновление. Доска только для чтения — только на экране: настройки ей не писать.
    fn choose_folder(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let field = s.get_folder().trim().to_string();
        let (pick, start) = {
            let st = state.borrow();
            (st.outside.folder_picker.clone(), if Path::new(&field).is_dir() { field } else { st.data_dir.display().to_string() })
        };
        // окно выбора идёт своим циклом сообщений: состояние за это время свободно
        let Some(dir) = pick(&start) else { return };
        // негодная — не база: на экране остаётся прежняя, та же, что в настройках
        if let Some(part) = export::files::bad_folder_part(Path::new(&dir)) {
            state.borrow_mut().finder.work_message = export::files::bad_folder_message(&part);
            return App::show_finder_state(s, &state.borrow());
        }
        s.set_folder(dir.as_str().into());
        {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let mut note = String::new();
            if st.store.is_some() {
                st.finder.export_dir.clear(); // идущая выгрузка прежнюю папку назад не вернёт
                note = remember_folder(st, &dir);
            }
            st.finder.work_message = note.trim().to_string(); // и сказанное о прежней папке больше не к месту
        }
        App::show_finder_state(s, &state.borrow());
        App::read_bases(s, state, inbox);
        App::look_at_base(state);
        App::similar_again(state);
        App::tell_quick_search(state);
    }

    /// «Спросить базу знаний» о показанной заявке: её текст уже прочитан, потоку остаётся найти её файл в базе; запрос — в буфер.
    fn ask_base(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let (row, url, text, clipboard, generation) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let clipboard = (st.outside.clipboard_sequence)();
            let f = &mut st.finder;
            let Some(row) = f.selected.and_then(|i| f.results.rows.get(i)).filter(|_| f.shown && !f.asking_base).cloned() else { return };
            f.asking_base = true;
            next(&mut f.ask_generation);
            (row.clone(), st.settings.ticket_url(row.id), st.finder.preview.text.clone(), clipboard, st.finder.ask_generation)
        };
        App::show_finder_state(s, &state.borrow());
        let dir = PathBuf::from(s.get_folder().trim());
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let of = move |answer| Found::Asked { generation, clipboard, answer };
        let look = move || {
            let (file, place) = file_in_base(&dir, &row);
            tell(of(ask::Answer::Request(request(row.id, &row.name, &url, &file, place, &text))));
            Ok(())
        };
        work(Job::FindAsk, look, move |why| fell(of(ask::Answer::Text(why))));
    }

    pub(super) fn wire_base(&self) {
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_choose_folder(move || {
            if let Some(s) = sw.upgrade() {
                App::choose_folder(&s, &state, &inbox);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_ask_base(move || {
            if let Some(s) = sw.upgrade() {
                App::ask_base(&s, &state, &inbox);
            }
        });
    }
}
