//! «Вложения» панели (`MainViewModel.Attachments.cs`): строки из карточки без запроса, размеры (запрос на файл, по одному),
//! «Открыть» (скачать в папку временных и открыть — или только показать в папке, если Windows такое запускает) и «Сохранить…»
//! (копия или скачивание туда, куда сказал человек). Сеть и диск — в потоках, вызовы Windows — через `Shell`, на потоке окна.

use super::*;
use crate::attachments::{cache_path, files_folder, runs, save_name};
use crate::disk;
use crate::export::files::size as human;
use crate::export::{is_html, visible};
use crate::shell::Shell;
use std::fs;

const NO_API_HERE: &str = "API не настроен: трей → Настройки…";
const READ_ONLY_HERE: &str =
    "Доска только для чтения: вложения не скачиваются (программа ничего не пишет, пока доску держит TicketBoard.exe).";
pub(super) const NOT_RUN: &str = "такие файлы Windows запускает — TicketBoard их не открывает: файл показан в папке";
const UNMARKED: &str = "без пометки «из интернета»: этот диск её не хранит";

/// Строка вложения: заявка, файл и его имя на сервере — переименованное вложение другая строка.
pub(super) type RowKey = (i32, i32, String);

/// Что известно о строке; живёт за запуск (вернулись к карточке — размер, ход и ошибка те же).
#[derive(Clone, Default)]
struct Row {
    size: String,
    status: String,
    busy: Runs,
    /// Длина в байтах — для хода в процентах.
    length: Option<u64>,
    /// Размер уже спрашивали и получили ответ (любой): раз за запуск.
    asked: bool,
}

/// Чем кончилось не так: ответ сервера (текст как есть) или диск.
pub(super) enum Failure {
    Server(String),
    Disk(String),
    /// Скачано (столько байтов), но на место не встало — размер уже известен (`(Length, Size)` до `MoveWhenFreeAsync`).
    Placing(u64, String),
    /// Поток упал.
    Crashed(String),
    /// Интрасервис выключили посреди скачивания: не сбой, сказать нечего.
    Cut,
}

/// Что делает скачивание, когда кончится.
#[derive(Clone)]
pub(super) enum Kind {
    /// В папку временных и открыть.
    Open(PathBuf),
    /// Туда, куда сказал человек; `from` — файл уже в папке временных: копия вместо скачивания.
    Save { target: PathBuf, from: Option<PathBuf> },
}

#[derive(Clone)]
pub(super) struct Job {
    run: u64,
    row: RowKey,
    /// Адрес заявки как в её поле — в пометку «из интернета».
    ticket_url: String,
    file_url: String,
    kind: Kind,
}

#[derive(Default)]
pub(super) struct Attachments {
    pub(super) model: Rc<VecModel<AttachmentData>>,
    rows: HashMap<RowKey, Row>,
    /// Строки модели по порядку: по номеру строки из окна находится вложение.
    shown: RefCell<Vec<RowKey>>,
    /// Чей выбор спрашивает размеры и о какой строке запрос сейчас.
    generation: u64,
    probing: Option<RowKey>,
    pub(super) shell: Shell,
}

impl Attachments {
    /// Выбрали карточку: идущая проба размера не нужна — её ответ, что ещё придёт, отбросится (клиент не умеет оборвать запрос).
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn restart(&mut self) {
        self.generation += 1;
        self.probing = None;
    }

    /// Сменилась учётная запись: размеры прежней забыты, строки, что качаются, остаются (иначе второй щелчок по новой качал бы
    /// тот же файл второй раз).
    pub(super) fn forget_idle(&mut self) {
        self.rows.retain(|_, r| r.busy.on());
        self.restart();
    }

    fn row(&mut self, key: &RowKey) -> &mut Row {
        self.rows.entry(key.clone()).or_default()
    }

    /// Строки `keys` — в модель окна: имя, размер, ход.
    pub(super) fn put(&self, keys: &[RowKey], model: &VecModel<AttachmentData>) {
        let data: Vec<AttachmentData> = keys
            .iter()
            .map(|k| {
                let r = self.rows.get(k).cloned().unwrap_or_default();
                AttachmentData { name: shown_name(k).into(), size: r.size.into(), status: r.status.into(), busy: r.busy.on() }
            })
            .collect();
        super::put(model, data);
    }

    pub(super) fn key_at(&self, index: i32) -> Option<RowKey> {
        self.shown.borrow().get(usize::try_from(index).ok()?).cloned()
    }
}

fn shown_name(key: &RowKey) -> String {
    match visible(&key.2) {
        name if name.is_empty() => format!("файл №{}", key.1),
        name => name,
    }
}

/// Папка временных одной заявки на этом сервере и путь вложения в ней.
fn cached_path(st: &State, key: &RowKey) -> PathBuf {
    cache_path(&files_folder(&st.attachments.shell.cache_root, &st.settings.base_url, key.0), key.1, &key.2)
}

/// Ссылка заявки, к которой относится строка (`TicketUrl` строки у C#), — не выбранной сейчас: за окном «Сохранить» выбор
/// мог смениться. Не на доске (вложение из окна поиска) — ссылка по адресу из настроек.
fn ticket_url_of(st: &State, ticket: i32) -> String {
    st.board.all().find(|t| t.intraservice_id == Some(ticket)).map_or_else(|| st.settings.ticket_url(ticket), |t| t.url.clone())
}

fn file_url(st: &State, id: i32) -> String {
    format!("{}/api/taskfile/{id}", st.settings.base_url.trim().trim_end_matches('/'))
}

impl App {
    /// Строки вложений карточки — в окно, из карточки доски, без запроса: только у карточки с номером.
    pub(super) fn show_attachments(st: &State, t: Option<&Ticket>) {
        let keys: Vec<RowKey> = match t {
            Some(Ticket { intraservice_id: Some(n), files: Some(files), .. }) => {
                files.iter().map(|f| (*n, f.id, f.name.clone().unwrap_or_default())).collect()
            }
            _ => Vec::new(),
        };
        st.attachments.put(&keys, &st.attachments.model);
        *st.attachments.shown.borrow_mut() = keys;
    }

    /// Ход и итог вложения — и в панели доски, и во вкладке «Вложения» окна поиска: строка могла быть нажата в любой из них.
    fn redraw_attachments(w: &MainWindow, st: &State) {
        App::show_attachments(st, st.board.find(&w.get_selected_key()));
        App::show_found_files(st);
    }

    /// Следующая строка выбранной карточки без размера: спросить (`ProbeSizesAsync`) — по одной, пока проба идёт, другая не
    /// начинается. Доска не своя или API нет — не спрашиваем (панель ничего не пишет и не ходит в сеть без причины).
    pub(super) fn probe_next(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut st = state.borrow_mut();
        if st.attachments.probing.is_some() || st.store.is_none() {
            return;
        }
        let Ok(client) = st.client.clone() else { return };
        let next = st
            .attachments
            .shown
            .borrow()
            .iter()
            .find(|k| st.attachments.rows.get(*k).is_none_or(|r| !r.asked && r.size.is_empty()))
            .cloned();
        let Some(row) = next else { return };
        st.attachments.probing = Some(row.clone());
        let (generation, tell, of) = (st.attachments.generation, teller(inbox, w), row.clone());
        let answer = move |size| tell(Message::Probed { row: of.clone(), generation, size });
        let fell = answer.clone();
        let ask = move || {
            let size = client.file_size(row.1, is_html(&visible(&row.2)));
            let done = work::first([size.as_ref().err()]);
            answer(size.map_err(Failure::Server));
            done
        };
        work(work::Job::Probe, ask, move |why| fell(Err(Failure::Crashed(why))));
    }

    pub(super) fn probed(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        key: RowKey,
        generation: u64,
        size: Result<Option<u64>, Failure>,
    ) {
        {
            let mut st = state.borrow_mut();
            // выбрали другую карточку, пока шёл запрос: ответ отбрасывается, строка не «спрошена» — спросим, когда откроют снова
            // — или о ней уже ответили
            if generation != st.attachments.generation || st.attachments.probing.take_if(|row| *row == key).is_none() {
                return;
            }
            let row = st.attachments.row(&key);
            row.asked = true; // любой ответ, и ошибка: не пришёл размер — скажет «Открыть»
            match size {
                Ok(Some(length)) if row.size.is_empty() => (row.length, row.size) = (Some(length), human(length)),
                Err(Failure::Crashed(why)) if !row.busy.on() => row.status = format!("не удалось: {why}"),
                _ => {}
            }
            App::redraw_attachments(w, &st);
        }
        App::probe_next(w, state, inbox);
    }

    pub(super) fn attachment_status(w: &MainWindow, state: &Rc<RefCell<State>>, key: RowKey, text: String) {
        let mut st = state.borrow_mut();
        let row = st.attachments.row(&key);
        // поздний ход не затирает итог
        if row.busy.on() {
            row.status = text;
            App::redraw_attachments(w, &st);
        }
    }

    /// Занята ли строка, отказ доски и API — до всего остального (`IsBusy`, `_intraservice is null`); отказ — в строку.
    fn begin(w: &MainWindow, state: &Rc<RefCell<State>>, key: Option<RowKey>) -> Option<RowKey> {
        let mut st = state.borrow_mut();
        let key = key?;
        if st.attachments.row(&key).busy.on() {
            return None;
        }
        let refusal = match (st.store.is_some(), &st.client) {
            (false, _) => Some(READ_ONLY_HERE),
            (_, Err(_)) => Some(NO_API_HERE),
            (true, Ok(_)) => None,
        };
        match refusal {
            None => Some(key),
            Some(text) => {
                st.attachments.row(&key).status = text.to_string();
                App::redraw_attachments(w, &st);
                None
            }
        }
    }

    /// «Открыть»: лежит в папке временных — сразу, нет — скачивается и становится только для чтения.
    pub(super) fn open_attachment(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, key: Option<RowKey>) {
        let Some(key) = App::begin(w, state, key) else { return };
        let path = cached_path(&state.borrow(), &key);
        if path.exists() {
            App::mark_cached(state, &key, &path);
            state.borrow_mut().attachments.row(&key).status.clear();
            App::redraw_attachments(w, &state.borrow());
            App::open_file(w, state, &key, &path);
            return;
        }
        App::start(w, state, inbox, key, Kind::Open(path));
    }

    /// «Сохранить…»: путь спрашивает окно Windows (имя — исходное); скачанный — копией, нет — скачивается прямо туда.
    pub(super) fn save_attachment(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, key: Option<RowKey>) {
        let Some(key) = App::begin(w, state, key) else { return };
        // состояние отпущено: окно выбора крутит своё событийное колесо
        let ask = state.borrow().attachments.shell.ask_save_path.clone();
        let target = ask(&save_name(key.1, &key.2));
        let Some(target) = target else { return };
        let (cached, busy) = {
            let mut st = state.borrow_mut();
            (Some(cached_path(&st, &key)).filter(|p| p.exists()), st.attachments.row(&key).busy.on())
        };
        if !busy {
            App::start(w, state, inbox, key, Kind::Save { target, from: cached });
        }
    }

    /// Строка занята, поток качает или копирует; итог — `Message::Fetched`.
    fn start(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, key: RowKey, kind: Kind) {
        let mut st = state.borrow_mut();
        // сервер убрали, пока было открыто окно «Сохранить», — сказать, а не молчать
        let Ok(client) = st.client.clone() else {
            st.attachments.row(&key).status = NO_API_HERE.into();
            App::redraw_attachments(w, &st);
            return;
        };
        let ticket_url = ticket_url_of(&st, key.0);
        let (length, shell_delays, move_file) =
            (st.attachments.row(&key).length, st.attachments.shell.retry_delays.clone(), st.attachments.shell.move_file);
        let row = st.attachments.row(&key);
        let run = row.busy.start(); // прежний итог остаётся до первого хода или результата (C# ставит только IsBusy)
        let job = Job { run, file_url: file_url(&st, key.1), row: key, ticket_url, kind };
        App::redraw_attachments(w, &st);
        drop(st);
        let (tell, fell, failed) = (teller(inbox, w), teller(inbox, w), job.clone());
        let fetch = move || {
            let said = |text: String| tell(Message::AttachmentStatus { row: job.row.clone(), text });
            let result = match &job.kind {
                Kind::Save { target, from: Some(from) } => fs::copy(from, target).map(|_| None).map_err(|e| Failure::Disk(e.to_string())),
                Kind::Save { target, from: None } => {
                    download(&client, &job.row, target, false, length, &shell_delays, move_file, &said).map(Some)
                }
                Kind::Open(path) => download(&client, &job.row, path, true, length, &shell_delays, move_file, &said).map(Some),
            };
            let result = result.map_err(|failure| if client.is_closed() { Failure::Cut } else { failure });
            let done = match &result {
                Ok(_) | Err(Failure::Cut) => Ok(()),
                Err(Failure::Server(why) | Failure::Disk(why) | Failure::Placing(_, why) | Failure::Crashed(why)) => Err(why.clone()),
            };
            tell(Message::Fetched { job, result });
            done
        };
        work(work::Job::Attachment, fetch, move |why| fell(Message::Fetched { job: failed, result: Err(Failure::Crashed(why)) }));
    }

    /// Скачивание кончилось: итог — в строку; открытое — открыть, сохранённое — пометить.
    pub(super) fn fetched(w: &MainWindow, state: &Rc<RefCell<State>>, job: Job, result: Result<Option<u64>, Failure>) {
        let mut st = state.borrow_mut();
        let (mark, marks_matter) = (st.attachments.shell.mark.clone(), st.attachments.shell.marks_matter);
        let row = st.attachments.row(&job.row);
        if !row.busy.end(job.run) {
            return; // уже ответили
        }
        let (path, saving) = match &job.kind {
            Kind::Open(path) => (path.clone(), false),
            Kind::Save { target, .. } => (target.clone(), true),
        };
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(failure) => {
                if let Failure::Placing(n, _) = &failure {
                    (row.length, row.size) = (Some(*n), human(*n));
                }
                row.status = match failure {
                    Failure::Placing(_, e) if saving => format!("не сохранилось: {e}"),
                    Failure::Placing(_, e) => format!("не записалось: {e}"),
                    Failure::Server(e) => format!("не скачалось: {}", intraservice::brief(&e)),
                    Failure::Disk(e) if saving => format!("не сохранилось: {e}"),
                    Failure::Disk(e) => format!("не записалось: {e}"),
                    Failure::Crashed(why) => format!("не удалось: {why}"),
                    Failure::Cut => String::new(),
                };
                App::redraw_attachments(w, &st);
                return;
            }
        };
        if let Some(n) = bytes {
            // сервер без Content-Length — размер узнан только теперь
            (row.length, row.size) = (Some(n), human(n));
        }
        row.status.clear();
        // копия унесла «только для чтения» папки временных, а сохранённый — уже файл пользователя; присланное — наоборот: после
        // пометки (на таком файле поток не запишется)
        // ponytail: пометка — на готовом файле, а не на временном до подмены (C#): пока она не легла, файл на месте без неё
        let writable = set_readonly(&path, false);
        let marked = mark(&path, &job.ticket_url, &job.file_url);
        let attributes = if saving { writable } else { set_readonly(&path, true) };
        let row = st.attachments.row(&job.row);
        if let Err(e) = &attributes {
            row.status = if saving { format!("не сохранилось: {e}") } else { format!("не записалось: {e}") };
        } else if saving {
            row.status =
                format!("сохранено: {}", path.display()) + &if marks_matter && !marked { format!(" ({UNMARKED})") } else { String::new() };
        }
        App::redraw_attachments(w, &st);
        drop(st);
        if !saving && attributes.is_ok() {
            App::open_file(w, state, &job.row, &path);
        }
    }

    /// Лежащий в папке файл без пометки «из интернета» (прежний запуск кончился между подменой и пометкой): пометить до
    /// открытия. ponytail: пометка — на потоке окна и на готовом файле (C# — на временном до подмены): между подменой и
    /// пометкой файл стоит под настоящим именем без неё; следующее «Открыть» это чинит.
    fn mark_cached(state: &Rc<RefCell<State>>, key: &RowKey, path: &Path) {
        let st = state.borrow();
        let sh = &st.attachments.shell;
        if !sh.marks_matter || (sh.is_marked)(path) {
            return;
        }
        let ticket_url = ticket_url_of(&st, key.0);
        // не сменилось — пометка просто не встанет, и следующее «Открыть» поставит её снова
        let _ = set_readonly(path, false);
        (sh.mark)(path, &ticket_url, &file_url(&st, key.1));
        // не сменилось — файл открывается и так, только на запись
        let _ = set_readonly(path, true);
    }

    /// Открыть вложение из папки временных или, если Windows его запустит, только показать в папке (`OpenAttachment`).
    fn open_file(w: &MainWindow, state: &Rc<RefCell<State>>, key: &RowKey, path: &Path) {
        let (open, show, dangerous, is_marked, marks_matter) = {
            let sh = &state.borrow().attachments.shell;
            (sh.open.clone(), sh.show_in_folder.clone(), sh.is_dangerous.clone(), sh.is_marked.clone(), sh.marks_matter)
        };
        // и по имени в папке: укороченное по длине пути может кончиться иначе, чем исходное
        let in_folder = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let status = if runs(&key.2) || runs(&in_folder) || dangerous(path) {
            show(path);
            NOT_RUN.to_string()
        } else if let Err(e) = open(path) {
            format!("не открылся: {e}")
        } else if marks_matter && !is_marked(path) {
            format!("открыт {UNMARKED}")
        } else {
            String::new()
        };
        let mut st = state.borrow_mut();
        st.attachments.row(key).status = status;
        App::redraw_attachments(w, &st);
    }
}

#[allow(clippy::permissions_set_readonly_false, reason = "файл свой, на Windows: снимается только пометка «чтение»")]
fn set_readonly(path: &Path, readonly: bool) -> std::io::Result<()> {
    let mut perms = fs::metadata(path)?.permissions();
    perms.set_readonly(readonly);
    fs::set_permissions(path, perms)
}

/// Скачать вложение в `target`: во временный рядом (обрыв не оставит половины файла под настоящим именем), потом подмена
/// (миг, пока файл держит антивирус, — повторяется). Сбой сети и 5xx — повтор с начала, как у выгрузки: 500 — один раз, остальное
/// — по всем паузам. Ход — через `said`. Ошибка сервера — текстом, диска — отдельно.
#[allow(clippy::too_many_arguments, reason = "что, куда, откуда и чем сказать — всё разное")]
fn download(
    client: &intraservice::Client,
    row: &RowKey,
    target: &Path,
    make_dir: bool,
    length: Option<u64>,
    delays: &[Duration],
    move_file: fn(&Path, &Path) -> std::io::Result<()>,
    said: &dyn Fn(String),
) -> Result<u64, Failure> {
    let disk_error = |e: std::io::Error| Failure::Disk(e.to_string());
    if make_dir && let Some(folder) = target.parent() {
        fs::create_dir_all(folder).map_err(disk_error)?;
    }
    for attempt in 0.. {
        let tmp = disk::file_temp(target);
        let result = download_once(client, row, &tmp, length, said).and_then(|bytes| {
            disk::move_into_place(&tmp, target, move_file, &|| false).map(|()| bytes).map_err(|e| Failure::Placing(bytes, e.to_string()))
        });
        let Err(Failure::Server(error)) = &result else {
            if result.is_err() {
                let _ = fs::remove_file(&tmp); // остаток недокачанного: сказать надо о самой ошибке
            }
            return result;
        };
        let _ = fs::remove_file(&tmp); // то же: следующая попытка пишет его заново
        let limit = if intraservice::http_code(error) == Some(500) { delays.len().min(1) } else { delays.len() };
        if !intraservice::is_transient(error) || attempt >= limit {
            return result;
        }
        said(format!("повторяю: {}", intraservice::brief(error)));
        std::thread::sleep(delays[attempt]);
    }
    unreachable!("повторы кончаются возвратом")
}

/// Одна попытка: тело файла — во временный `tmp`; байтов скачано.
fn download_once(
    client: &intraservice::Client,
    row: &RowKey,
    tmp: &Path,
    length: Option<u64>,
    said: &dyn Fn(String),
) -> Result<u64, Failure> {
    let mut out = fs::File::create(tmp).map_err(|e| Failure::Disk(e.to_string()))?;
    let mut shown = String::new();
    let mut progress = |n: u64| {
        let text = match length {
            Some(l) if l > 0 => format!("скачиваю {}%", n * 100 / l),
            _ => format!("скачиваю {}", human(n)),
        };
        // окну — только когда надпись сменилась: сотни тысяч кусков по сети окно не засыпают
        if text != shown {
            said(text.clone());
            shown = text;
        }
    };
    let done = client
        .download_file(row.1, &mut out, &mut progress, &|| false, u64::MAX, is_html(&visible(&row.2)))
        .map_err(|e| Failure::Disk(e.to_string()))?;
    if done.error.is_empty() { Ok(done.bytes) } else { Err(Failure::Server(done.error)) }
}
