//! Автообновление в окне (`MainViewModel.AutoSync.cs` — таймер, применение, уведомление; `.Comments.cs` — «прочитано»):
//! заход идёт в потоке (`autosync::read::fetch`), применяется в потоке окна (`autosync::apply::apply`), итог — в заголовке
//! окна, в errors.log, в `autosync-rs.json` и одним уведомлением; потом — заход автовыгрузки (один таймер на оба).

use super::*;
use crate::autosync::apply::{self, Context};
use crate::autosync::news::{self, Click, Note};
use crate::autosync::skip::{self, Saved};
use crate::autosync::{Fetched, Memory, Snapshot, read};
use crate::intraservice::LifetimePage;

/// Переписка в памяти живёт столько (`CommentCacheLife`): приложение сутками в трее, а в заявку за это время пишут.
pub const COMMENT_CACHE: Duration = Duration::from_secs(120);

/// Автообновление в состоянии окна.
pub(super) struct AutoSync {
    /// Память заходов; None — заход идёт: память у его потока, второй не начнётся.
    pub memory: Option<Memory>,
    /// Что показывает заголовок: «обновлено», «не удалось», закрытые названия последнего удачного захода.
    pub last: Memory,
    /// Список «не возвращать на доску» (`AutoSyncSkipIds`); None — автообновление ещё не запускалось.
    pub skip: Option<Vec<i32>>,
    /// Что сделать по щелчку на последнем уведомлении (у Windows щелчок не говорит, по какому).
    pub click: Option<Click>,
    /// Показать уведомление: `notify::show` (main.rs), проверки подменяют.
    pub notify: Rc<dyn Fn(&Note) -> bool>,
    /// Уведомление не показалось — в лог один раз.
    pub notify_failed: bool,
    /// После применения захода — заход автовыгрузки (тик таймера).
    pub export_after: bool,
}

impl Default for AutoSync {
    fn default() -> AutoSync {
        AutoSync {
            memory: Some(Memory::default()),
            last: Memory::default(),
            skip: None,
            click: None,
            notify: Rc::new(|_| false),
            notify_failed: false,
            export_after: false,
        }
    }
}

/// Может ли идти автообновление: доска своя, сервер есть, период не 0.
fn can_sync(st: &State) -> bool {
    st.store.is_some() && st.client.is_ok() && st.settings.auto_sync_minutes > 0
}

/// Список пропусков — на диск (`SaveSkip`): в памяти он верный в любом случае.
fn save_skip(st: &State) {
    let Some(skip) = &st.sync.skip else { return };
    let saved = Saved { account: autoexport::account_key(&st.settings), skip: skip.clone() };
    if let Err(e) = skip::write(&st.data_dir, &saved) {
        log(st, &format!("Автообновление: не удалось записать {}: {e}", skip::FILE));
    }
}

impl App {
    /// Период таймера автообновления и автовыгрузки: None — не идёт ни то, ни другое (0 минут, нет сервера, доска только для
    /// чтения, автовыгрузка выключена) — таймер не нужен.
    pub fn auto_every(&self) -> Option<Duration> {
        let st = self.state.borrow();
        let export = st.export.lock().unwrap_or_else(|e| e.into_inner()).can_run(st.client.is_ok());
        (can_sync(&st) || export).then(|| autoexport::next_pass_in(st.settings.auto_sync_minutes))
    }

    /// Тик таймера (`timer.Tick`): заход автообновления, если он может идти и не занят (идут импорт, F5 или прошлый заход —
    /// пропуск), а после его применения — заход автовыгрузки; не может — сразу автовыгрузка.
    pub fn auto_tick(&self) {
        if !App::start_sync(&self.window, &self.state, &self.inbox, true) {
            App::start_auto_export(&self.window, &self.state, &self.inbox);
        }
    }

    /// Заход автообновления сейчас — по таймеру и в проверках; false — не начат (не может идти или занят).
    pub fn auto_sync_now(&self) -> bool {
        App::start_sync(&self.window, &self.state, &self.inbox, false)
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
        self.state.borrow_mut().opener = Rc::new(open);
    }

    /// Начать заход: снимок доски — здесь, запросы — в потоке; ответ — `Message::AutoSynced`.
    pub(super) fn start_sync(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, then_export: bool) -> bool {
        let (client, snap, closed, mut memory) = {
            let mut st = state.borrow_mut();
            if !can_sync(&st) || st.importing || st.refreshing {
                return false;
            }
            let Ok(client) = st.client.clone() else { return false };
            let Some(memory) = st.sync.memory.take() else { return false };
            st.sync.export_after = then_export;
            (client, Snapshot::of(&st.board, &w.get_selected_key()), st.settings.closed_names(), memory)
        };
        let (weak, inbox) = (w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let fetched = read::fetch(&client, &snap, &closed, &mut memory, now());
            inbox.lock().unwrap_or_else(|e| e.into_inner()).push(Message::AutoSynced(Box::new((fetched, memory))));
            let _ = weak.upgrade_in_event_loop(|w| w.invoke_deliver());
        });
        true
    }

    /// Ответ захода — на доску (`AutoSyncAsync` после запросов): применить, записать, перерисовать, сказать.
    pub(super) fn auto_synced(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        (fetched, mut memory): (Fetched, Memory),
    ) {
        let selected = w.get_selected_key().to_string();
        let (applied, note, reread) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let closed = fetched.mine.closed.clone();
            let ctx = Context { settings: &st.settings, saved_skip: st.sync.skip.as_deref(), refreshing: st.refreshing, now: now() };
            let applied = apply::apply(&mut st.board, fetched, &mut memory, &ctx);
            let note = news::note(&applied.news, &st.board, &closed, memory.me.as_ref());
            st.sync.last =
                Memory { synced_at: memory.synced_at, failed: memory.failed, closed: memory.closed.clone(), ..Memory::default() };
            st.sync.memory = Some(memory);
            for line in &applied.log {
                log(st, line);
            }
            if let Some(skip) = &applied.skip {
                st.sync.skip = Some(skip.clone());
                save_skip(st);
            }
            // переписку, прочитанную заходом, панель покажет без запроса; у выбранной — сразу, но не «прочитано»: человек мог
            // и отойти от экрана (погасит значок его действие)
            let mut reread = false;
            for (key, page) in &applied.lifetimes {
                st.lifetimes.insert(key.clone(), (Instant::now(), page.clone()));
                if *key == selected {
                    App::show_conversation(st, key, &Ok(page.clone()));
                    // с комментарием часто приходит снимок: открытую в панели — перечитать; закрытая панель — карточка просто
                    // перестаёт быть свежей
                    if w.get_panel_open() {
                        reread = true;
                    } else {
                        st.card_read.remove(key);
                    }
                }
            }
            (applied, note, reread)
        };
        if applied.moved {
            App::changed(w, state, timer, Scope::Board, "");
        } else {
            for key in &applied.changed {
                App::changed(w, state, timer, Scope::Card, key);
            }
            if applied.changed.is_empty() {
                App::show_sync_state(w, &state.borrow());
            }
        }
        if reread {
            App::quiet_read(w, state, inbox, &selected, true);
        }
        if let Some(note) = note {
            let mut st = state.borrow_mut();
            st.sync.click = note.click.clone();
            let notify = st.sync.notify.clone();
            drop(st);
            if !notify(&note) {
                let mut st = state.borrow_mut();
                if !st.sync.notify_failed {
                    st.sync.notify_failed = true;
                    log(&st, "Автообновление: уведомление не показалось — значок в трее не найден; новости — в заголовке доски");
                }
            }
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
        let click = state.borrow().sync.click.clone();
        match click {
            Some(Click::MoveClosed(keys, closed)) => {
                let mut st = state.borrow_mut();
                if st.refreshing || st.store.is_none() {
                    return;
                }
                let to_move = refresh::closed_to_move(&st.board, &keys, &closed);
                if to_move.is_empty() {
                    return;
                }
                let text = refresh::move_question(&st.board, &to_move, "");
                App::ask(w, &mut st, Ask::MoveClosed(to_move), MOVE_TITLE, &text, "Перенести", "Оставить");
            }
            Some(Click::Reveal(key)) => {
                if state.borrow().board.find(&key).is_none() {
                    return;
                }
                w.set_selected_key(key.as_str().into());
                w.set_panel_open(true);
                // выбрали её — её переписка из памяти (заход её только что прочитал), как при выборе карточки; нет — пусто
                App::cached_conversation(&mut state.borrow_mut(), &key);
                App::show_panel_in(w, &state.borrow(), true);
                App::mark_seen(w, state, timer);
                App::look_up(w, state, inbox, lookup, &key); // как выбор: карточка, если не свежая, и переписка, если её нет
            }
            None => {}
        }
    }

    /// Переписка в панели — чья и что (`ShowComments`): текстом; прочиталась — в память и «чья показана» для «прочитано».
    pub(super) fn show_conversation(st: &mut State, key: &str, life: &Result<LifetimePage, String>) {
        st.conversation = (key.to_string(), conversation_text(life));
        st.shown = match life {
            Ok(page) => Some((key.to_string(), apply::newest_comment(page))),
            Err(_) => None,
        };
    }

    /// «Прочитано» (`MarkCommentsSeen`): панель открыта, в ней — переписка выбранной карточки, и человек что-то сделал —
    /// «прочитано до» самого нового показанного комментария, значок гаснет.
    pub(super) fn mark_seen(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>) {
        let key = w.get_selected_key().to_string();
        let changed = {
            let mut st = state.borrow_mut();
            let st = &mut *st;
            let newest = match &st.shown {
                Some((shown, newest)) if *shown == key && w.get_panel_open() => *newest,
                _ => return,
            };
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
        if let Some(skip) = skip::forget(st.sync.skip.as_deref(), id) {
            st.sync.skip = Some(skip);
            save_skip(st);
        }
    }

    /// Заявки вернули на доску руками (импорт, быстрое добавление, «+ На доску») — автообновление снова их ведёт
    /// (`AllowAutoSync`).
    pub(super) fn allow_on_sync(st: &mut State, ids: &[i32]) {
        if let Some(skip) = skip::allow(st.sync.skip.as_deref(), ids) {
            st.sync.skip = Some(skip);
            save_skip(st);
        }
    }

    /// С чего начинает запуск (`ApplySettings`): список пропусков; учётная запись сменилась — «была моей» забыть.
    pub(super) fn start_skip(st: &mut State) {
        let start = skip::start(&st.data_dir, &st.settings);
        st.sync.skip = start.saved;
        if start.forget_assigned {
            let keys: Vec<String> = st.board.all().filter(|t| t.assigned_to_me.is_some()).map(|t| t.id.clone()).collect();
            for key in &keys {
                if let Some(t) = st.board.find_mut(key) {
                    t.assigned_to_me = None;
                }
            }
            st.dirty |= !keys.is_empty();
            // свой файл — уже этой учётной записи, иначе следующий запуск забудет снова (у C# — `AutoSyncAccount` сразу на
            // диск); списка ещё нет — запишет первый заход
            save_skip(st);
        }
    }
}
