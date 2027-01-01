//! Панель выбранной карточки (`TicketPanel`): рисование, тихое чтение, ⟳, переписка строками, ссылка в браузер.

use super::*;
use crate::conversation;

/// Дата для человека, по часам этого компьютера: «12.10.2026 09:42».
pub(super) fn shown(d: &Date) -> String {
    d.with_timezone(&Local).format("%d.%m.%Y %H:%M").to_string()
}

pub(super) fn panel_data(t: &Ticket, today: chrono::NaiveDate, settings: &Settings) -> PanelData {
    let or_empty = |v: &Option<String>| v.clone().unwrap_or_default();
    PanelData {
        number: number_shown(t, settings),
        has_number: t.intraservice_id.is_some(),
        priority_level: t.priority as i32,
        created: t.created_at.with_timezone(&Local).format("%d.%m.%Y").to_string().into(),
        age: t.age_text(today, settings.rules()).into(),
        external_status: or_empty(&t.external_status).into(),
        synced: t.last_sync_at.as_ref().map_or("ещё не обновлялась".to_string(), |d| format!("обновлено {}", shown(d))).into(),
        creator: or_empty(&t.creator).into(),
        creator_role: t.creator_role().into(),
        creator_contacts: t.creator_contacts().into(),
        executors: or_empty(&t.executors).into(),
        executor_group: or_empty(&t.executor_group).into(),
        service: t.service_text().into(),
        categories: or_empty(&t.categories).into(),
        assets: or_empty(&t.assets).into(),
    }
}

/// Строка переписки для окна (`CommentItem`): время «дд.мм чч:мм» в поясе самой даты или «—», автор, текст, «внутр.», статус.
pub(super) fn comment_data(r: &conversation::Row) -> CommentData {
    CommentData {
        when: r.date.map_or("—".to_string(), |d| d.format("%d.%m %H:%M").to_string()).into(),
        author: r.author.as_str().into(),
        text: r.text.clone().unwrap_or_default().into(),
        internal: r.internal,
        status: r.status.clone().unwrap_or_default().into(),
    }
}

/// Ссылку — в браузер; только http(s): ссылку правят руками, а оболочка открыла бы и файл, и программу.
#[cfg(windows)]
pub(super) fn open_url(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    if is_web(url) {
        // SAFETY: строки живут до конца вызова
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url.trim()), None, None, SW_SHOWNORMAL) };
    }
}

#[cfg(not(windows))]
pub(super) fn open_url(_url: &str) {}

pub(super) fn is_web(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    (u.starts_with("https://") || u.starts_with("http://")) && !u.contains(['"', '\n', '\r'])
}

/// Чтение карточек из Интрасервиса: какие читаются сейчас, что сказано, когда прочитаны.
#[derive(Default)]
pub(super) struct Reading {
    /// Карточки, которые сейчас читаются из Интрасервиса, и когда начато (`start_reading`).
    pub now: HashMap<String, Instant>,
    /// Сообщение ⟳ у карточки (`SyncMessage`): видно, пока она выбрана.
    pub said: (String, String),
    /// Когда карточку читали (⟳, F5, тихое чтение): свежая — тихое чтение её не спрашивает (`CardReadAt`).
    pub at: HashMap<String, Instant>,
    /// Пауза перед тихим чтением открытой карточки; None — `PANEL_PAUSE`.
    pub pause: Option<Duration>,
}

/// Прочитанные карточка и переписка — или почему нет.
type Card = Result<Box<intraservice::Task>, String>;
type Life = Result<intraservice::LifetimePage, String>;

impl State {
    /// Начать ⟳ карточки; None — уже идёт (AsyncRelayCommand не запускается второй раз).
    fn start_reading(&mut self, key: &str) -> Option<Mark> {
        if self.reading.now.contains_key(key) {
            return None;
        }
        let mark = self.mark_read(key);
        self.reading.now.insert(key.to_string(), mark.at);
        Some(mark)
    }

    /// ⟳ с этой отметкой ответил; false — уже отвечал.
    pub(super) fn end_reading(&mut self, key: &str, mark: Mark) -> bool {
        self.reading.now.get(key) == Some(&mark.at) && self.reading.now.remove(key).is_some()
    }
}

/// Чем кончилось чтение карточки и переписки.
fn unread(card: Option<&Card>, life: Option<&Life>) -> work::Done {
    work::first([card.and_then(|card| card.as_ref().err()), life.and_then(|life| life.as_ref().err())])
}

impl App {
    pub(super) fn show_panel(&self, fields: bool) {
        App::show_panel_in(&self.window, &self.state.borrow(), fields);
    }

    /// Панель выбранной карточки. `fields` — и поля ввода (название, ссылка, описание): не на каждой правке, иначе курсор
    /// прыгал бы в начало, пока печатают.
    pub(super) fn show_panel_in(w: &MainWindow, st: &State, fields: bool) {
        let key = w.get_selected_key().to_string();
        // заметки уходят в базу тем же заходом, что читает открытые заявки
        w.set_notes_in_base(open_can_run(st));
        App::show_reply_button(w, st);
        App::show_note_message(w, st);
        App::show_marking(w, st);
        let Some(t) = st.board.find(&key) else {
            st.rows.notes.set_vec(Vec::new());
            st.rows.comments.set_vec(Vec::new());
            App::show_attachments(st, None);
            App::show_similar(w, st);
            return;
        };
        let other = st.rows.panel_of.replace(key.clone()) != key;
        if other {
            st.rows.notes.set_vec(Vec::new());
            st.rows.comments.set_vec(Vec::new());
        }
        // открытые дни — о прежней карточке, а у «Готово» ждать нечего
        if other || t.status == Status::Done {
            w.invoke_close_days();
        }
        // день — тот, на который посчитана доска: строка «Ход» говорит то же, что отметка на карточке
        w.set_panel(panel_data(t, st.refreshed_on, &st.settings));
        w.global::<CardTurn>().set_now(st.turn_row(t, st.refreshed_on));
        w.set_panel_status(t.status.index() as i32);
        if fields {
            w.set_title_text(t.title.as_str().into());
            w.set_url_text(t.url.as_str().into());
            w.set_description_text(t.description.as_str().into());
        }
        let notes = t.notes.iter().map(|n| NoteData {
            id: n.id.as_str().into(),
            when: n.created_at.with_timezone(&Local).format("%d.%m %H:%M").to_string().into(),
            text: n.text.as_str().into(),
            files: attach_note::note_files(st, n),
        });
        put(&st.rows.notes, notes.collect());
        let syncing = st.reading.now.contains_key(&key);
        w.set_syncing(syncing);
        w.set_can_sync(t.intraservice_id.is_some() && st.client.is_ok());
        let message = if st.reading.said.0 == key { st.reading.said.1.as_str() } else { "" };
        w.set_sync_message(message.into());
        App::show_conversation(w, st, t);
        App::show_attachments(st, Some(t));
        App::show_similar(w, st);
    }

    /// Переписка карточки в окне (`ShowComments`): строки по глазу, сколько записей без комментария скрыто, строка под
    /// заголовком — что с перепиской, «показаны последние 50 записей».
    fn show_conversation(w: &MainWindow, st: &State, t: &Ticket) {
        let (mut rows, mut hidden, mut truncated) = (Vec::new(), 0, false);
        let message = if t.intraservice_id.is_none() {
            "у заявки нет номера".to_string()
        } else if st.client.is_err() {
            "API не настроен".to_string()
        } else {
            match st.conversations.life_of(&t.id) {
                None => "загружаю…".to_string(),
                Some(Err(e)) => e.clone(),
                Some(Ok(page)) => {
                    let all = conversation::to_rows(&page.events);
                    hidden = all.iter().filter(|r| r.text.is_none()).count();
                    truncated = page.has_more;
                    rows = all.iter().filter(|r| st.rows.show_all_events || r.text.is_some()).map(comment_data).collect();
                    match (all.len(), hidden) {
                        (0, _) => "переписки нет",
                        (n, h) if n == h => "только смены статуса",
                        _ => "",
                    }
                    .to_string()
                }
            }
        };
        put(&st.rows.comments, rows);
        w.set_hidden_events(hidden as i32);
        w.set_show_all_events(st.rows.show_all_events);
        w.set_comments_message(message.into());
        w.set_comments_truncated(truncated);
    }

    /// ⟳ «Обновить переписку» (`RefreshComments`): строки уходят, «загружаю…»; читается только история, сразу, мимо памяти.
    pub(super) fn refresh_comments(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let key = w.get_selected_key().to_string();
        {
            let mut st = state.borrow_mut();
            let Some(n) = st.board.find(&key).and_then(|t| t.intraservice_id) else { return };
            let Ok(client) = st.client.clone() else { return };
            st.conversations.forget_shown();
            let (run, asked, generation) = (st.conversations.reads.start(), crate::clock::instant(), st.attachments.generation());
            let (tell, of) = (teller(inbox, w), (key.clone(), client.clone()));
            let answer = move |life| {
                let ((key, client), life) = (of.clone(), Some(life));
                tell(Message::QuietRead { run, key, card: None, mark: None, life, client, by_person: true, asked, generation });
            };
            work::ask(Job::Conversation, move || client.get_lifetime_page(n, 1), answer);
        }
        App::show_panel_in(w, &state.borrow(), false);
    }

    /// Глаз: записи без комментария показать или скрыть; состояние живёт, пока идёт запуск (`ShowAllEvents`).
    pub(super) fn toggle_all_events(w: &MainWindow, state: &Rc<RefCell<State>>) {
        {
            let mut st = state.borrow_mut();
            st.rows.show_all_events = !st.rows.show_all_events;
        }
        App::show_panel_in(w, &state.borrow(), false);
    }

    /// Тихое чтение открытой карточки (`LookupPanel`): через паузу — каждый выбор начинает её заново (таймер один, как
    /// `_panelLookup?.Cancel()`), — если карточка всё ещё выбрана (выбор мог смениться и без этого: добавили новую), доска
    /// своя, номер и API есть и карточка не свежая. Берутся люди, поля и вложения (`ApplyCard`), статус — нет; в панель —
    /// ни слова.
    pub(super) fn look_up(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Timer, key: &str) {
        let pause = state.borrow().reading.pause.unwrap_or(PANEL_PAUSE);
        let (weak, state, inbox, key) = (w.as_weak(), state.clone(), inbox.clone(), key.to_string());
        timer.start(TimerMode::SingleShot, pause, move || {
            if let Some(w) = weak.upgrade()
                && w.get_selected_key() == key.as_str()
            {
                // читать нечего (карточка и переписка свежие) — размеры вложений спросим сразу; иначе — после ответа
                if !App::quiet_read(&w, &state, &inbox, &key, false) {
                    App::probe_next(&w, &state, &inbox);
                }
            }
        });
    }

    /// Тихое чтение карточки в панели: карточка — если не свежая (или `force_card`: автообновление видело новый комментарий,
    /// а с ним часто приходит снимок), переписка — если её нет в памяти; ответ — `Message::QuietRead`. true — чтение начато.
    pub(super) fn quiet_read(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        key: &str,
        force_card: bool,
    ) -> bool {
        let mut st = state.borrow_mut();
        let Some(n) = st.board.find(key).and_then(|t| t.intraservice_id) else { return false };
        let Ok(client) = st.client.clone() else { return false };
        // доска только для чтения карточку не применяет — читается одна переписка, на показ
        let read_card = st.store.is_some() && (force_card || !st.fresh(key));
        let read_life = st.conversations.fresh(key).is_none();
        if !read_card && !read_life {
            return false;
        }
        let mark = read_card.then(|| st.mark_read(key));
        let by_person = !force_card;
        let (run, asked, generation) = (st.conversations.reads.start(), crate::clock::instant(), st.attachments.generation());
        let (tell, of) = (teller(inbox, w), (key.to_string(), client.clone()));
        let answer = move |card, life| {
            let (key, client) = of.clone();
            tell(Message::QuietRead { run, key, card, mark, life, client, by_person, asked, generation });
        };
        let fell = answer.clone();
        let read = move || {
            let card = read_card.then(|| client.get_task(n).map(Box::new));
            let life = read_life.then(|| client.get_lifetime_page(n, 1));
            let done = unread(card.as_ref(), life.as_ref());
            answer(card, life);
            done
        };
        work(Job::QuietRead, read, move |why| fell(read_card.then(|| Err(why.clone())), read_life.then_some(Err(why))));
        true
    }

    /// ⟳ карточки (`SyncAsync`): номер и API есть — прочитать в потоке, «обновляю…» пока; ответ — `receive`. `new_card` —
    /// карточка только что добавлена (выбор сам грузит переписку, `LoadComments`): история читается, что бы ни сказала карточка;
    /// у обычного ⟳ — только после удачного чтения карточки.
    pub(super) fn sync_card(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, key: &str, new_card: bool) {
        let mut st = state.borrow_mut();
        let Some(t) = st.board.find(key) else { return };
        let message = match (t.intraservice_id, st.client.clone()) {
            (None, _) => "у заявки нет номера".to_string(),
            (_, Err(why)) => why,
            (Some(n), Ok(client)) => {
                let Some(mark) = st.start_reading(key) else { return };
                let answer = App::card_answer(w, &st, inbox, &client);
                let (fell, card, asked) = (answer.clone(), (key.to_string(), n, mark), crate::clock::instant());
                let card_unread = card.clone();
                let read = move || {
                    let read = client.get_task(n).map(Box::new);
                    let life = (new_card || read.is_ok()).then(|| client.get_lifetime_page(n, 1));
                    let done = unread(Some(&read), life.as_ref());
                    answer(card, asked, read, life);
                    done
                };
                work(Job::SyncCard, read, move |why| fell(card_unread, asked, Err(why.clone()), new_card.then_some(Err(why))));
                "обновляю…".to_string()
            }
        };
        st.reading.said = (key.to_string(), message);
        drop(st);
        if w.get_selected_key() == key {
            App::show_panel_in(w, &state.borrow(), false);
        }
    }

    /// Несколько новых карточек («На доску» у отмеченных в поиске): читаются одним потоком, одна за другой, — не полсотни запросов
    /// разом; ответ каждой — как у ⟳. API нет — остаются с названием из списка, прочтёт следующий ⟳.
    pub(super) fn sync_new(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, keys: &[String]) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Ok(client) = st.client.clone() else { return };
        let mut cards = Vec::new();
        for key in keys {
            if let Some(n) = st.board.find(key).and_then(|t| t.intraservice_id)
                && let Some(mark) = st.start_reading(key)
            {
                cards.push((key.clone(), n, mark));
            }
        }
        let answer = App::card_answer(w, st, inbox, &client);
        let (fell, all) = (answer.clone(), cards.clone());
        let read = move || {
            let mut done = Ok(());
            for card in cards {
                let (n, asked) = (card.1, crate::clock::instant());
                let read = client.get_task(n).map(Box::new);
                let life = Some(client.get_lifetime_page(n, 1));
                done = done.and(unread(Some(&read), life.as_ref()));
                answer(card, asked, read, life);
            }
            done
        };
        // о прочитанных до сбоя уже отвечено (`end_reading`): он — об остальных
        work(Job::SyncNew, read, move |why| {
            all.into_iter().for_each(|card| fell(card.clone(), card.2.at, Err(why.clone()), Some(Err(why.clone()))));
        });
    }

    /// Ответ ⟳ о карточке — ключ, номер, отметка: когда спросили, карточка, переписка.
    fn card_answer(
        w: &MainWindow,
        st: &State,
        inbox: &Arc<Mutex<Vec<Message>>>,
        client: &Arc<intraservice::Client>,
    ) -> impl Fn((String, i32, Mark), Instant, Card, Option<Life>) + Clone + Send + use<> {
        let (tell, client) = (teller(inbox, w), client.clone());
        let (generation, account) = (st.attachments.generation(), account_key(&st.settings));
        move |(key, n, mark), asked, card, life| {
            let (client, account) = (client.clone(), account.clone());
            tell(Message::Synced { key, n, card, life, mark, asked, generation, client, account });
        }
    }

    /// Открыть ссылку карточки, если она веб-адрес. Состояние отпущено до вызова оболочки.
    pub(super) fn open_card_url(state: &Rc<RefCell<State>>, key: &str) {
        let url = state.borrow().board.find(key).map(|t| t.url.clone());
        App::open_web(state, &url.unwrap_or_default());
    }

    /// Открыть ссылку, если она веб-адрес.
    pub(super) fn open_web(state: &Rc<RefCell<State>>, url: &str) {
        let opener = state.borrow().outside.opener.clone();
        if is_web(url) {
            opener(url.trim());
        }
    }

    /// Ответ тихого чтения (`Message::QuietRead`): карточка и переписка — в доску и в память, панель — если карточка выбрана.
    #[allow(clippy::too_many_arguments, reason = "поля ответа `Message` по одному")]
    pub(super) fn quiet_read_answered(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        timer: &Rc<Timer>,
        key: String,
        card: Option<Result<Box<intraservice::Task>, String>>,
        mark: Option<Mark>,
        life: Option<Result<intraservice::LifetimePage, String>>,
        client: Arc<intraservice::Client>,
        by_person: bool,
        asked: Instant,
    ) {
        // пока шёл запрос, переписку принёс кто-то другой — она новее: эта не нужна, и «прочитано» не ставим (человек
        // выбирал карточку до неё)
        let stale = state.borrow().conversations.newer_than(&key, asked);
        let changed = {
            let mut st = state.borrow_mut();
            let current = st.client.as_ref().is_ok_and(|c| Arc::ptr_eq(c, &client));
            let writable = st.store.is_some() && current;
            let changed = match (&card, mark) {
                // сервер или режим сменили, пока шёл запрос: ответ не взят — значит, и не прочитана
                (Some(Ok(_)), Some(mark)) if !current => {
                    st.unmark_read(&key, mark);
                    false
                }
                (Some(Ok(task)), _) => st.board.find_mut(&key).filter(|_| writable).is_some_and(|t| {
                    let before = t.clone();
                    sync::apply_card(t, task);
                    *t != before
                }),
                (Some(Err(_)), Some(mark)) => {
                    st.unmark_read(&key, mark); // откроют снова — спросим снова
                    false
                }
                _ => false,
            };
            // переписка — в память и, если карточка всё ещё выбрана, в панель (`LoadComments`)
            if let Some(life) = life.filter(|_| current && !stale) {
                st.conversations.take(&key, &life, w.get_selected_key() == key.as_str());
                App::hear(&mut st, &key, &life);
            }
            changed
        };
        if changed {
            App::changed(w, state, timer, Scope::Card, &key);
        }
        if w.get_selected_key() == key.as_str() {
            App::show_panel_in(w, &state.borrow(), false);
            if by_person && !stale {
                App::mark_seen(w, state, timer); // выбрали её — значит, смотрят
            }
        }
    }

    /// Ответ ⟳ (`Message::Synced`): сообщение под ⟳, переписка, карточка; потом — панель и «прочитано».
    #[allow(clippy::too_many_arguments, reason = "поля ответа `Message` по одному")]
    pub(super) fn synced(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        timer: &Rc<Timer>,
        key: String,
        n: i32,
        card: Result<Box<intraservice::Task>, String>,
        life: Option<Result<intraservice::LifetimePage, String>>,
        mark: Mark,
        asked: Instant,
        account: &str,
    ) {
        let applied = {
            let mut st = state.borrow_mut();
            let message = match &card {
                Ok(_) => String::new(),
                Err(e) if e == work::CRASHED => e.clone(), // сеть тут ни при чём
                Err(e) => format!("{e}\n\nСеть: напрямую, без прокси; {}", intraservice::system_proxy()),
            };
            // ответ пишется, только пока заявка выбрана: у другой — своё сообщение
            if w.get_selected_key() == key.as_str() {
                st.reading.said = (key.clone(), message);
            }
            // страница новее («Обновить переписку» ответила, пока шёл ⟳) — эту не берём
            if let Some(life) = life.as_ref().filter(|_| !st.conversations.newer_than(&key, asked)) {
                st.conversations.take(&key, life, w.get_selected_key() == key.as_str());
                // сервер или логин сменили, пока шёл ⟳: слова не о той заявке, что теперь под этим номером
                if account == account_key(&st.settings) {
                    App::hear(&mut st, &key, life);
                }
            }
            let writable = st.store.is_some();
            let applied = match (&card, st.board.find_mut(&key)) {
                (Ok(task), Some(t)) if writable => {
                    sync::apply(t, n, task, now());
                    true
                }
                _ => false,
            };
            if applied {
                st.reading.at.insert(key.clone(), crate::clock::instant());
            } else if card.is_err() {
                st.unmark_read(&key, mark);
            }
            applied
        };
        if applied {
            App::changed(w, state, timer, Scope::Card, &key);
        }
        if w.get_selected_key() == key.as_str() {
            App::show_panel_in(w, &state.borrow(), applied);
            App::mark_seen(w, state, timer); // ⟳ нажали — переписку смотрят
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_open_only_on_the_web() {
        assert!(is_web("https://hd/Task/View/1") && is_web(" HTTP://hd/x "));
        assert!(!is_web("file:///C:/Windows/notepad.exe") && !is_web("C:\\Windows\\notepad.exe") && !is_web(""));
        assert!(!is_web("https://hd/\"&calc"), "кавычки и переводы строк — нет");
    }
}
