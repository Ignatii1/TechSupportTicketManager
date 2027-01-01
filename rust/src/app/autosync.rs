//! Автообновление в окне (`MainViewModel.AutoSync.cs` — таймер, применение, уведомление; `.Comments.cs` — «прочитано»):
//! заход идёт в потоке (`autosync::read::fetch`), применяется в потоке окна (`autosync::apply::apply`), итог — в заголовке
//! окна, в errors.log, в `settings.json` (`AutoSyncSkipIds`) и одним уведомлением; потом — заход автовыгрузки (один таймер на оба).

use super::*;
use crate::autosync::apply::{self, Context};
use crate::autosync::news::{self, Click, Note};
use crate::autosync::skip;
use crate::autosync::{Fetched, Memory, Snapshot, read};
use crate::diagnostics::{self, Use};

/// Переписка в памяти живёт столько (`CommentCacheLife`): приложение сутками в трее, а в заявку за это время пишут.
pub const COMMENT_CACHE: Duration = Duration::from_secs(120);

/// Автообновление в состоянии окна.
pub(super) struct AutoSync {
    /// Память заходов; None — заход идёт: память у его потока, второй не начнётся.
    pub memory: Option<Memory>,
    pub runs: Runs,
    /// Что показывает заголовок: «обновлено», «не удалось», закрытые названия последнего удачного захода.
    pub last: Memory,
    /// Что сделать по щелчку на последнем уведомлении (у Windows щелчок не говорит, по какому).
    pub click: Option<Click>,
    /// Показать уведомление: `notify::show` (main.rs), проверки подменяют.
    pub notify: Rc<dyn Fn(&Note) -> bool>,
    /// Уведомление не показалось — в лог один раз.
    pub notify_failed: bool,
    /// После применения захода — заход автовыгрузки (тик таймера).
    pub export_after: bool,
    /// Сколько раз применяли настройки: заход, начатый раньше, «кто я» берёт заново (`_me = null`).
    pub generation: u64,
}

/// Под чем начат заход автообновления (`StillCurrent`).
#[derive(Clone)]
pub(super) struct Started {
    pub run: u64,
    pub account: String,
    pub generation: u64,
    pub client: Arc<intraservice::Client>,
}

impl Default for AutoSync {
    fn default() -> AutoSync {
        AutoSync {
            memory: Some(Memory::default()),
            runs: Runs::default(),
            last: Memory::default(),
            click: None,
            notify: Rc::new(|_| false),
            notify_failed: false,
            export_after: false,
            generation: 0,
        }
    }
}

/// Может ли идти автообновление: доска своя, сервер есть, период не 0.
fn can_sync(st: &State) -> bool {
    st.store.is_some() && st.client.is_ok() && st.settings.auto_sync_minutes > 0
}

/// `settings.json` — на диск (`TrySave` + `LogSaveError`): пишет только окно, один писатель; доска только для чтения не пишет
/// ничего. Не вышло — в лог текстом C#, в памяти верно — до следующей записи.
pub(super) fn save_settings(st: &mut State) -> bool {
    if st.store.is_none() {
        return false;
    }
    let saved = st.settings.save(&st.data_dir);
    if let Err(e) = &saved {
        log(st, &format!("Не удалось сохранить settings.json: {e}"));
    }
    saved.is_ok()
}

/// Новый список пропусков (`SaveSkip`): в память и на диск.
fn save_skip(st: &mut State, skip: Vec<i32>) {
    st.settings.auto_sync_skip_ids = Some(skip);
    save_settings(st);
}

impl State {
    /// Строки для открытой части захода автовыгрузки: по ним она не читает карточки.
    fn keep_rows(&mut self, fetched: &Fetched) {
        for row in &fetched.mine.rows {
            self.known_rows.insert(row.id, row.clone());
        }
        for (_, task) in &fetched.rechecked {
            if let Ok(task) = task {
                self.known_rows.insert(task.id, crate::export::row_of(task));
            }
        }
    }
}

impl App {
    /// Период таймера автообновления и автовыгрузки: None — не идёт ни то, ни другое (0 минут, нет сервера, доска только для
    /// чтения, автовыгрузка выключена) — таймер не нужен.
    pub fn auto_every(&self) -> Option<Duration> {
        let st = self.state.borrow();
        let export = st.exports.state.lock().unwrap_or_else(|e| e.into_inner()).any_can_run(st.client.is_ok());
        (can_sync(&st) || export).then(|| autoexport::next_pass_in(st.settings.auto_sync_minutes))
    }

    /// Тик таймера (`timer.Tick`): заход автообновления, если он может идти и не занят (идут импорт, F5 или прошлый заход —
    /// пропуск), а после его применения — заход автовыгрузки; не может — сразу автовыгрузка.
    pub fn auto_tick(&self) {
        App::tick_in(&self.window, &self.state, &self.inbox);
    }

    /// То же для кнопки «Обновить базу» окна «База знаний».
    pub(super) fn tick_in(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        if App::start_sync(w, state, inbox, true) {
            App::show_centre_in(&state.borrow()); // «Обновляю…» — уже с автообновления
        } else {
            App::start_auto_export(w, state, inbox);
        }
    }

    /// Заход автообновления сейчас — по таймеру и в проверках; false — не начат (не может идти или занят).
    pub fn auto_sync_now(&self) -> bool {
        App::start_sync(&self.window, &self.state, &self.inbox, false)
    }

    /// Заход автообновления идёт: его память у потока и вернётся, когда окно разберёт ответ (применит или отбросит).
    pub fn auto_sync_running(&self) -> bool {
        self.state.borrow().sync.memory.is_none()
    }

    /// Заход автовыгрузки (или отправка по кнопке) идёт: поток снимает «занято», уже отдав итог окну (`ExportEnd`), — после этого итог, если
    /// он был, в очереди окна; за ним — `ExportEnded`.
    pub fn auto_export_running(&self) -> bool {
        self.state.borrow().exports.busy.load(Ordering::SeqCst)
    }

    /// Куда показывать уведомление (проверки — вместо `notify::show`): true — показано.
    pub fn use_notify(&self, show: impl Fn(&Note) -> bool + 'static) {
        self.state.borrow_mut().sync.notify = Rc::new(show);
    }

    /// Щелчок по уведомлению: действие последнего (вопрос о закрытых, как F5, или выбранная карточка с открытой панелью).
    pub fn notification_clicked(&self) {
        App::clicked(&self.window, &self.state, &self.inbox, &self.save_timer, &self.lookup_timer);
    }

    /// Чем открывать ссылку (проверки — вместо оболочки Windows); открывается только http(s).
    pub fn use_opener(&self, open: impl Fn(&str) + 'static) {
        self.state.borrow_mut().outside.opener = Rc::new(open);
    }

    /// Начать заход: снимок доски — здесь, запросы — в потоке; ответ — `Message::AutoSynced`.
    pub(super) fn start_sync(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, then_export: bool) -> bool {
        let (client, snap, closed, mut memory, started) = {
            let mut st = state.borrow_mut();
            if !can_sync(&st) || st.going.import.on() || st.going.refresh.on() {
                return false;
            }
            let Ok(client) = st.client.clone() else { return false };
            let Some(memory) = st.sync.memory.take() else { return false };
            st.sync.export_after = then_export;
            let started = Started {
                run: st.sync.runs.start(),
                account: crate::settings::account_key(&st.settings),
                generation: st.sync.generation,
                client: client.clone(),
            };
            (client, Snapshot::of(&st.board, &w.get_selected_key()), st.settings.closed_names(), memory, started)
        };
        let (tell, fell, start) = (teller(inbox, w), teller(inbox, w), started.clone());
        let fetch = move || {
            let fetched = read::fetch(&client, &snap, &closed, &mut memory, now());
            if !fetched.mine.error.is_empty() {
                work::failed(&fetched.mine.error);
            }
            tell(Message::AutoSynced(Box::new((fetched, memory, started))));
        };
        // память захода пропала вместе с потоком: новая, как после запуска, а сам заход — неудачный, как без сервера
        work(Job::AutoSync, fetch, move |why| {
            let mine = intraservice::MyOpen { error: why, ..Default::default() };
            fell(Message::AutoSynced(Box::new((Fetched { mine, ..Default::default() }, Memory::default(), start))));
        });
        true
    }

    /// Переписку, прочитанную заходом, панель покажет без запроса; у выбранной — сразу. true — открытую карточку пора перечитать.
    fn hear_all(w: &MainWindow, st: &mut State, lifetimes: &[(String, intraservice::LifetimePage)], selected: &str) -> bool {
        let mut reread = false;
        for (key, page) in lifetimes {
            let life = Ok(page.clone());
            st.conversations.take(key, &life, key == selected);
            App::hear(st, key, &life);
            if key == selected {
                // с комментарием часто приходит снимок: открытую в панели — перечитать; закрытая панель — карточка просто
                // перестаёт быть свежей
                if w.get_panel_open() {
                    reread = true;
                } else {
                    st.reading.at.remove(key);
                }
            }
        }
        reread
    }

    /// Уведомление о новостях захода.
    fn tell_news(state: &Rc<RefCell<State>>, note: &news::Note) {
        let mut st = state.borrow_mut();
        st.sync.click = note.click.clone();
        let notify = st.sync.notify.clone();
        drop(st);
        if !notify(note) {
            let mut st = state.borrow_mut();
            if !st.sync.notify_failed {
                st.sync.notify_failed = true;
                log(&st, "Автообновление: уведомление не показалось — значок в трее не найден; новости — в заголовке доски");
            }
        }
    }

    /// Ответ захода — на доску (`AutoSyncAsync` после запросов): применить, записать, перерисовать, сказать.
    pub(super) fn auto_synced(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        (fetched, mut memory, started): (Fetched, Memory, Started),
    ) {
        // настройки применили, пока шёл заход: «кто я» — заново; учётная запись другая или автообновление выключили — итог не
        // про эту доску, память возвращается, больше ничего (`StillCurrent`)
        {
            let mut st = state.borrow_mut();
            if started.generation != st.sync.generation {
                memory.me = None;
            }
            if !can_sync(&st) || crate::settings::account_key(&st.settings) != started.account || started.client.is_closed() {
                st.sync.memory = Some(memory);
                let export = std::mem::take(&mut st.sync.export_after);
                drop(st);
                if export {
                    App::start_auto_export(w, state, inbox);
                }
                return;
            }
        }
        let selected = w.get_selected_key().to_string();
        let (applied, note, reread) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            // строки для открытой части захода автовыгрузки: apply отдаст `fetched` целиком, а они ещё нужны
            st.keep_rows(&fetched);
            let closed = fetched.mine.closed.clone();
            let me = fetched.mine.me.clone(); // «кто я» самого захода: сохранение настроек посреди него память сбросило (`mine.Me`)
            let ctx = Context {
                settings: &st.settings,
                saved_skip: st.settings.auto_sync_skip_ids.as_deref(),
                refreshing: st.going.refresh.on(),
                now: now(),
            };
            let applied = apply::apply(&mut st.board, fetched, &mut memory, &ctx);
            let note = news::note(&applied.news, &st.board, &closed, me.as_ref(), &st.settings.columns());
            st.sync.last =
                Memory { synced_at: memory.synced_at, failed: memory.failed, closed: memory.closed.clone(), ..Memory::default() };
            st.sync.memory = Some(memory);
            for line in &applied.log {
                log(st, line);
            }
            if let Some(skip) = &applied.skip {
                save_skip(st, skip.clone());
            }
            // переписку, прочитанную заходом, панель покажет без запроса; у выбранной — сразу, но не «прочитано»: человек мог
            // и отойти от экрана (погасит значок его действие)
            let reread = App::hear_all(w, st, &applied.lifetimes, &selected);
            (applied, note, reread)
        };
        if applied.moved {
            App::changed(w, state, timer, Scope::Board, "");
        } else {
            App::changed_all(w, state, timer, Scope::Card, &applied.changed);
            if applied.changed.is_empty() {
                App::show_sync_state(w, &state.borrow());
            }
        }
        if reread {
            App::quiet_read(w, state, inbox, &selected, true);
        }
        if let Some(note) = note {
            App::tell_news(state, &note);
        }
        let export = std::mem::take(&mut state.borrow_mut().sync.export_after);
        if export {
            App::start_auto_export(w, state, inbox);
        }
    }

    /// Строка автообновления в заголовке окна (`ShowAutoSyncState`).
    pub(super) fn show_sync_state(w: &MainWindow, st: &State) {
        w.set_sync_state(news::state_line(&st.sync.last, &st.board).into());
    }

    /// Щелчок по уведомлению: о закрытых — тот же вопрос, что у F5 (к щелчку что-то могли перенести руками; идёт F5 — у него
    /// свой такой же вопрос); иначе — показать карточку (`Reveal`): выбрать, открыть панель, «прочитано».
    pub(super) fn clicked(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>, lookup: &Timer) {
        diagnostics::used(Use::News);
        let click = state.borrow().sync.click.clone();
        match click {
            Some(Click::MoveClosed(keys, closed)) => {
                let mut st = state.borrow_mut();
                if st.going.refresh.on() || st.store.is_none() {
                    return;
                }
                let to_move = crate::refresh::closed_to_move(&st.board, &keys, &closed);
                if to_move.is_empty() {
                    return;
                }
                let text = crate::refresh::move_question(&st.board, &to_move, "");
                let title = crate::refresh::move_title(&st.settings.columns());
                App::ask(w, &mut st, Ask::MoveClosed(to_move), &title, &text, "Перенести", "Оставить");
            }
            Some(Click::Reveal(key)) => {
                App::reveal(w, state, inbox, timer, lookup, &key);
            }
            None => {}
        }
    }

    /// Показать карточку (`Reveal`): выбрать, открыть панель, «прочитано»; её уже нет — ничего.
    pub(super) fn reveal(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        lookup: &Timer,
        key: &str,
    ) {
        if state.borrow().board.find(key).is_none() {
            return;
        }
        App::reply_gives_way(w, state, key);
        App::select_key(w, state, key);
        w.set_panel_open(true);
        w.set_reveal(true); // она может быть за краем колонки
        // выбрали её — её переписка из памяти (заход её только что прочитал), как при выборе карточки; нет — пусто
        state.borrow_mut().conversations.select(key);
        App::show_panel_in(w, &state.borrow(), true);
        App::mark_seen(w, state, timer);
        App::look_up(w, state, inbox, lookup, key); // как выбор: карточка, если не свежая, и переписка, если её нет
    }

    /// «Прочитано» (`MarkCommentsSeen`): панель открыта, в ней — переписка выбранной карточки, и человек что-то сделал —
    /// «прочитано до» самого нового показанного комментария, значок гаснет.
    pub(super) fn mark_seen(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>) {
        let key = w.get_selected_key().to_string();
        let changed = {
            let mut st = state.borrow_mut();
            let st = &mut *st;
            let Some(newest) = st.conversations.newest_shown(&key).filter(|_| w.get_panel_open()) else { return };
            st.board.find_mut(&key).is_some_and(|t| {
                let before = (t.comments_seen_at, t.unread_comments);
                apply::mark_seen(t, newest);
                (t.comments_seen_at, t.unread_comments) != before
            })
        };
        if changed {
            App::changed(w, state, timer, Scope::Card, &key);
        }
    }

    /// Карточку удалили с доски — автообновление её не вернёт, пока заявка открыта (`SkipOnAutoSync`).
    pub(super) fn skip_on_sync(st: &mut State, id: Option<i32>) {
        let Some(id) = id else { return };
        if let Some(skip) = skip::forget(st.settings.auto_sync_skip_ids.as_deref(), id) {
            save_skip(st, skip);
        }
    }

    /// Заявки вернули на доску руками (импорт, быстрое добавление, «+ На доску») — автообновление снова их ведёт
    /// (`AllowAutoSync`).
    pub(super) fn allow_on_sync(st: &mut State, ids: &[i32]) {
        if let Some(skip) = skip::allow(st.settings.auto_sync_skip_ids.as_deref(), ids) {
            save_skip(st, skip);
        }
    }

    /// Состояние автообновления и автовыгрузки при запуске: перенос прежних файлов `autosync-rs.json` и `autoexport-rs.json` в
    /// настройки (один раз), потом `ApplySettings` — учётная запись и выключенная выгрузка; записывается, только если что-то
    /// поменялось. Адреса нет — чьи это списки, неизвестно: ничего не переносим, не забываем и не удаляем.
    pub(super) fn start_state(st: &mut State) {
        let before = st.settings.clone();
        let has_url = !st.settings.base_url.trim().is_empty();
        let mut forget_assigned = false;
        if has_url {
            // отметка выгрузки в settings.json — учётной записи его `AutoSyncAccount` (как у C#): записана другая — отметка чужая
            // при любом порядке прежних запусков; забыть до переноса, иначе своя отметка списка пропусков уже не даст
            // правилу ниже её увидеть
            let me = crate::settings::account_key(&st.settings);
            if st.settings.auto_sync_account.as_ref().is_some_and(|a| *a != me) {
                autoexport::forget_mark(&mut st.settings);
            }
            forget_assigned = skip::move_over(&mut st.settings, skip::read(&st.data_dir).as_ref());
            forget_assigned |= skip::apply_account(&mut st.settings);
            // прежний файл отметки помечен своей учётной записью — переносится после правила: он не чужой
            autoexport::move_mark(&mut st.settings, autoexport::read_mark(&st.data_dir).as_ref(), &st.data_dir);
        }
        // выключили выгрузку — отметка забыта: включат — неделя назад, а не с отметки, до которой выгрузка давно отстала
        if !st.settings.auto_export_closed && st.settings.auto_export_since.is_some() {
            autoexport::forget_mark(&mut st.settings);
        }
        if forget_assigned {
            let keys: Vec<String> = st.board.all().filter(|t| t.assigned_to_me.is_some()).map(|t| t.id.clone()).collect();
            for key in &keys {
                if let Some(t) = st.board.find_mut(key) {
                    t.assigned_to_me = None;
                }
            }
            st.dirty |= !keys.is_empty();
        }
        // прежние файлы удаляются, когда их перенесли и записали (не записалось — следующий запуск перенесёт снова) или
        // когда они устарели и писать нечего
        let saved = st.settings == before || save_settings(st);
        if has_url && saved {
            for file in [skip::FILE, autoexport::MARK_FILE] {
                let _ = std::fs::remove_file(st.data_dir.join(file)); // остался — следующий запуск уберёт
            }
        }
    }
}
