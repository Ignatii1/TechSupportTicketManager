//! База знаний из панели (`MainViewModel.Ask.cs`): «Спросить базу знаний» (запрос агенту — в буфер обмена) и «В базу знаний»
//! (заявка — в базу сейчас, не вставая в очередь). Сеть и диск — в потоке; буфер обмена и сообщение — в потоке окна.

use super::*;
use crate::export::{self, ask::request, run::BUSY};

const NO_API: &str = "API не настроен: трей → Настройки…";
const NO_NUMBER: &str = "у заявки нет номера";
const COPIED_MEANWHILE: &str = "пока готовил запрос, в буфер скопировали другое — нажмите ещё раз";
const CLIPBOARD_BUSY: &str = "буфер обмена занят другой программой — нажмите ещё раз";

/// Какая из двух команд.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Command {
    Ask,
    Export,
}

/// Что принёс поток: готовое сообщение или запрос, который окно ещё положит в буфер.
pub(super) enum Answer {
    Text(String),
    Request(String),
}

/// Команды с карточки: на какие ещё не ответили и кто я на сервере — раз за запуск, пока не применили настройки (`_me`).
#[derive(Default)]
pub(super) struct Asks {
    runs: Runs,
    pub me: Option<intraservice::User>,
}

/// Ответ потока команды (`Message::Base`).
pub(super) struct Done {
    run: u64,
    client: Arc<intraservice::Client>,
    command: Command,
    key: String,
    /// Номер заявки в миг нажатия: карточку могли убрать с доски, а строка в журнал нужна с номером (`#{n}`).
    n: i32,
    /// Счётчик буфера в миг нажатия: сменился — кто-то скопировал своё.
    clipboard: u32,
    /// Сколько раз применяли настройки, когда началось: «кто я» с прежним сервером не запоминается.
    generation: u64,
    /// Которая была база (`Centre::base`): сменили папку — итог в журнал новой не идёт.
    base: u64,
    me: Option<intraservice::User>,
    answer: Answer,
    /// Сбой папки базы (не ответ сервера): поток журнала не имеет — строку в errors.log пишет окно (`Log?.Invoke`).
    failure: Option<String>,
}

/// Всё, что потоку нужно от состояния, снятое в миг нажатия.
pub(super) struct Job {
    client: Arc<intraservice::Client>,
    n: i32,
    url: String,
    dir: PathBuf,
    settings: Settings,
    me: Option<intraservice::User>,
    options: export::run::Options,
}

/// Почему команду не начать: у карточки нет номера, доска только для чтения, нет API. None — можно.
pub(super) fn refusal(st: &State, n: Option<i32>, command: Command) -> Option<String> {
    match (n, &st.client) {
        (None, _) => Some(NO_NUMBER.to_string()),
        // «В базу знаний» пишет файлы, а доска только для чтения ничего не пишет; «Спросить» — только в буфер
        _ if command == Command::Export && st.store.is_none() => Some(finder::EXPORT_READ_ONLY.to_string()),
        (_, Err(_)) => Some(NO_API.to_string()),
        _ => None,
    }
}

/// Что сказано, пока команда идёт.
pub(super) fn started(command: Command) -> &'static str {
    match command {
        Command::Ask => "готовлю запрос агенту…",
        Command::Export => "выгружаю в базу знаний…",
    }
}

/// Что команда узнала, кроме ответа: сбой папки базы — в журнал, «кто я» — в память. `generation` — сколько раз применяли настройки,
/// когда она началась: сохранили их, пока шёл запрос, — «кто я» мог быть с прежнего сервера.
pub(super) fn keep(st: &mut State, n: i32, failure: Option<String>, me: Option<intraservice::User>, generation: u64) {
    if let Some(error) = failure {
        log(st, &format!("«В базу знаний» #{n}: {error}"));
    }
    if st.asks.me.is_none() && st.sync.generation == generation {
        st.asks.me = me;
    }
}

/// Итог «В базу знаний» — в журнал окна «База знаний», если база та же, что в миг нажатия (`Centre::base`).
pub(super) fn tell_centre(st: &mut State, n: i32, said: &str, base: u64) {
    if st.centre.base() == base {
        st.centre.tell(!said.starts_with(IN_BASE), &format!("#{n}: {said}"));
    }
}

/// Так начинается удачный итог «В базу знаний».
const IN_BASE: &str = "в базе знаний";

impl Job {
    /// Папка и настройки — как в миг нажатия.
    pub(super) fn of(st: &State, client: Arc<intraservice::Client>, n: i32, url: String) -> Job {
        Job {
            client,
            n,
            url,
            dir: st.settings.knowledge_path(&st.data_dir),
            settings: st.settings.clone(),
            me: st.asks.me.clone(),
            options: st.exports.options.clone(),
        }
    }

    pub(super) fn client(&self) -> Arc<intraservice::Client> {
        self.client.clone()
    }

    /// В потоке: «кто я» (если узнали), ответ и сбой папки базы — в журнал.
    pub(super) fn run(&self, command: Command) -> (Option<intraservice::User>, Answer, Option<String>) {
        match command {
            Command::Ask => {
                let (me, answer) = self.ask();
                (me, answer, None)
            }
            Command::Export => {
                let (me, text, failure) = self.export();
                (me, Answer::Text(text), failure)
            }
        }
    }

    /// «Кто я»: запомненный или запросом; не узнали — причина.
    fn me(&self) -> Result<intraservice::User, String> {
        self.me.clone().map_or_else(|| self.client.get_current_user(), Ok)
    }

    fn context(&self, me: Option<intraservice::User>, attachments: export::AttachmentScope) -> export::Context {
        export::Context { me, closed: self.settings.closed_names(), attachments }
    }

    /// Запрос агенту (`AskKnowledge`): карточка, «кто я» (нет — запрос без роли), история, где файл в базе.
    fn ask(&self) -> (Option<intraservice::User>, Answer) {
        let task = match self.client.get_task(self.n) {
            Ok(task) => task,
            Err(e) => return (None, Answer::Text(e)),
        };
        let me = self.me();
        let row = export::row_of(&task);
        let context = self.context(me.clone().ok(), export::AttachmentScope::None);
        let text = match export::build_with(&self.client, &row, &task, &self.url, &context, &now()) {
            Ok(text) => text,
            Err(e) => return (me.ok(), Answer::Text(e)),
        };
        let (file, place) = export::ask::file_in_base(&self.dir, &row);
        (me.ok(), Answer::Request(request(self.n, &row.name, &self.url, &file, place, &text)))
    }

    /// Одна заявка — в базу (`ExportOneAsync`): занято — сразу; карточка и «кто я» (не узнали — не выгружаем: файл без роли
    /// считался бы верным); движок без очереди и без хода.
    fn export(&self) -> (Option<intraservice::User>, String, Option<String>) {
        if self.options.turn.busy() {
            return (None, BUSY.to_string(), None);
        }
        let task = match self.client.get_task(self.n) {
            Ok(task) => task,
            Err(e) => return (None, e, None),
        };
        let me = match self.me() {
            Ok(me) => me,
            Err(e) => return (None, e, None),
        };
        let row = export::row_of(&task);
        let context = self.context(Some(me.clone()), self.settings.knowledge_attachments);
        // ponytail: карточку движок читает ещё раз — он берёт строку списка; одна лишняя карточка на нажатие
        let options = export::run::Options { queue: false, listens: false, started: None, ..self.options.clone() };
        let url = |id: i32| self.settings.ticket_url(id);
        let r = export::run::export_rows(
            &self.client,
            std::slice::from_ref(&row),
            &self.dir,
            &url,
            &context,
            &|_| {},
            &AtomicBool::new(false),
            &options,
        );
        let me = Some(me);
        if r.busy {
            return (me, BUSY.to_string(), None);
        }
        // что ещё сказала выгрузка (вложения, .gitignore, правило LFS) — строками ниже, и при неудаче
        let notes = if r.error.is_empty() { String::new() } else { format!("\n{}", r.error) };
        if !r.current.contains(&self.n) {
            let (why, failure) = match r.errors.get(&self.n) {
                Some(error) => (format!("{error}{notes}"), None),
                // до заявки не дошли (папку базы не создать): причина — в итоге выгрузки, и в журнал (`CardCheck`: «подробности — в лог»)
                // ponytail: сюда доходит только сбой папки базы; появится другой путь «не начато» в движке — решать по нему, не по `r.error`
                None if !r.error.is_empty() => (format!("не выгружена: {}", r.error), Some(r.error.clone())),
                None => ("не выгружена".to_string(), None),
            };
            return (me, why, failure);
        }
        let (shard, name) = export::files::place_of(&self.dir.join(export::files::TICKETS_FOLDER), &row);
        let file = format!("{}/{shard}/{name}", export::files::TICKETS_FOLDER);
        let said = if r.unchanged > 0 { format!("{IN_BASE} уже свежая: {file}") } else { format!("{IN_BASE}: {file}") };
        (me, said + &notes, None)
    }
}

/// Вышла ли команда: запрос готов или заявка в базе; иначе ответ — почему нет. Занятая другой выгрузкой — не сбой.
pub(super) fn went(answer: &Answer) -> work::Done {
    match answer {
        Answer::Text(text) if !text.starts_with(IN_BASE) && text != BUSY => Err(text.clone()),
        Answer::Text(_) | Answer::Request(_) => Ok(()),
    }
}

/// Что сказать: готовое — как есть; запрос агенту — в буфер, если там с мига нажатия (`clipboard` — счётчик буфера тогда) не появилось чужое, и
/// сказать, что вышло. Запись идёт без занятого состояния: писатель (буфер Windows с повторами) может к нему обратиться.
pub(super) fn said(state: &Rc<RefCell<State>>, clipboard: u32, answer: Answer) -> String {
    let text = match answer {
        Answer::Text(text) => return text,
        Answer::Request(text) => text,
    };
    let (sequence, write) = (state.borrow().outside.clipboard_sequence.clone(), state.borrow().outside.clipboard.clone());
    if sequence() != clipboard {
        return COPIED_MEANWHILE.to_string();
    }
    if !write(&text) {
        return CLIPBOARD_BUSY.to_string();
    }
    let length = i32::try_from(text.encode_utf16().count()).unwrap_or(i32::MAX);
    format!("запрос агенту в буфере ({} знаков) — вставьте в сессию с базой знаний", crate::search::thousands(length))
}

impl App {
    /// Нажали «Спросить базу знаний» или «В базу знаний» на выбранной карточке: отказ — строкой под ⟳, иначе поток.
    pub(super) fn base_command(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, command: Command) {
        let key = w.get_selected_key().to_string();
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let running = if command == Command::Ask { w.get_asking_base() } else { w.get_exporting_to_base() };
        let Some(t) = st.board.find(&key).filter(|_| !running) else { return };
        let refusal = refusal(st, t.intraservice_id, command);
        let (Some(n), Ok(client), None) = (t.intraservice_id, st.client.clone(), &refusal) else {
            st.reading.said = (key, refusal.unwrap_or_default());
            drop(guard);
            return App::show_panel_in(w, &state.borrow(), false);
        };
        let url = if t.url.trim().is_empty() { st.settings.ticket_url(n) } else { t.url.clone() };
        let job = Job::of(st, client, n, url);
        let (clipboard, generation, base) = ((st.outside.clipboard_sequence)(), st.sync.generation, st.centre.base());
        match command {
            Command::Ask => w.set_asking_base(true),
            Command::Export => w.set_exporting_to_base(true),
        }
        st.reading.said = (key.clone(), started(command).into());
        let run = st.asks.runs.start();
        drop(guard);
        App::show_panel_in(w, &state.borrow(), false);
        let (tell, client) = (teller(inbox, w), job.client());
        let answer = move |(me, answer, failure)| {
            let (key, client) = (key.clone(), client.clone());
            tell(Message::Base(Done { run, client, command, key, n, clipboard, generation, base, me, answer, failure }));
        };
        let fell = answer.clone();
        let which = if command == Command::Ask { work::Job::AskBase } else { work::Job::ExportCard };
        let run = move || {
            let did = job.run(command);
            let done = went(&did.1);
            answer(did);
            done
        };
        work(which, run, move |why| fell((None, Answer::Text(why), None)));
    }

    /// Ответ потока: «кто я» — в память доски; запрос — в буфер, если там не появилось чужое; сообщение — карточке, если она
    /// всё ещё выбрана.
    pub(super) fn base_done(w: &MainWindow, state: &Rc<RefCell<State>>, done: Done) {
        if !state.borrow_mut().asks.runs.end(done.run) {
            return; // на эту команду уже ответили
        }
        if done.client.is_closed() {
            // Интрасервис выключили посреди команды: ни сообщения, ни буфера, ни строки в журнале — только «занято» снимается
            match done.command {
                Command::Ask => w.set_asking_base(false),
                Command::Export => w.set_exporting_to_base(false),
            }
            return App::base_changed(state);
        }
        let message = {
            let mut st = state.borrow_mut();
            keep(&mut st, done.n, done.failure, done.me, done.generation);
            drop(st);
            said(state, done.clipboard, done.answer)
        };
        match done.command {
            Command::Ask => w.set_asking_base(false),
            Command::Export => {
                w.set_exporting_to_base(false);
                tell_centre(&mut state.borrow_mut(), done.n, &message, done.base);
                App::base_changed(state); // колонка окна поиска
            }
        }
        if w.get_selected_key() == done.key.as_str() {
            state.borrow_mut().reading.said = (done.key, message);
            App::show_panel_in(w, &state.borrow(), false);
        }
    }
}
