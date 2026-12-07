//! Панель выбранной карточки (`TicketPanel`): рисование, тихое чтение, ⟳, переписка текстом, ссылка в браузер.

use super::*;

/// Дата для человека, по часам этого компьютера: «12.10.2026 09:42».
pub(super) fn shown(d: &Date) -> String {
    d.with_timezone(&Local).format("%d.%m.%Y %H:%M").to_string()
}

pub(super) fn panel_data(t: &Ticket, today: chrono::NaiveDate, settings: &Settings) -> PanelData {
    let or_empty = |v: &Option<String>| v.clone().unwrap_or_default();
    PanelData {
        number: t.number().into(),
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

/// Переписка из Интрасервиса текстом (страница истории, свежие сверху): комментарии, внутренние — помечены, смены статуса —
/// числом.
pub(super) fn conversation_text(life: &Result<intraservice::LifetimePage, String>) -> String {
    let page = match life {
        Ok(page) => page,
        Err(e) => return format!("Переписка не прочиталась: {}", intraservice::brief(e)),
    };
    let comments: Vec<&intraservice::Event> = page.events.iter().filter(|e| e.comment.is_some()).collect();
    let (n, changes) = (comments.len() as i64, (page.events.len() - comments.len()) as i64);
    let mut lines = vec![format!(
        "Свежие сверху: {n} {}, {changes} {}{}",
        plural(n, "комментарий", "комментария", "комментариев"),
        plural(changes, "смена статуса", "смены статуса", "смен статуса"),
        if page.has_more { " (есть ещё страницы)" } else { "" }
    )];
    for e in comments {
        lines.push(String::new());
        let mut head: Vec<String> = e.date.as_ref().map(shown).into_iter().collect();
        head.push(if e.author.is_empty() { "—".into() } else { e.author.clone() });
        if e.is_public == Some(false) {
            head.push("внутренний".into());
        }
        lines.push(head.join(" · "));
        lines.push(e.comment.clone().unwrap_or_default());
    }
    lines.join("\n")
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

impl App {
    pub(super) fn show_panel(&self, fields: bool) {
        App::show_panel_in(&self.window, &self.state.borrow(), fields);
    }

    /// Панель выбранной карточки. `fields` — и поля ввода (название, ссылка, описание): не на каждой правке, иначе курсор
    /// прыгал бы в начало, пока печатают.
    pub(super) fn show_panel_in(w: &MainWindow, st: &State, fields: bool) {
        let key = w.get_selected_key().to_string();
        let Some(t) = st.board.find(&key) else {
            st.notes.set_vec(Vec::new());
            App::show_attachments(st, None);
            return;
        };
        let today = now().date_naive();
        w.set_panel(panel_data(t, today, &st.settings));
        w.set_panel_status(t.status.index() as i32);
        if fields {
            w.set_title_text(t.title.as_str().into());
            w.set_url_text(t.url.as_str().into());
            w.set_description_text(t.description.as_str().into());
        }
        st.notes.set_vec(
            t.notes
                .iter()
                .map(|n| NoteData {
                    id: n.id.as_str().into(),
                    when: n.created_at.with_timezone(&Local).format("%d.%m %H:%M").to_string().into(),
                    text: n.text.as_str().into(),
                })
                .collect::<Vec<_>>(),
        );
        let syncing = st.syncing.contains(&key);
        w.set_syncing(syncing);
        w.set_can_sync(t.intraservice_id.is_some() && st.client.is_ok());
        let message = if st.sync_message.0 == key { st.sync_message.1.as_str() } else { "" };
        w.set_sync_message(message.into());
        w.set_conversation(st.conversations.text_of(&key).into());
        App::show_attachments(st, Some(t));
    }

    /// Тихое чтение открытой карточки (`LookupPanel`): через паузу — каждый выбор начинает её заново (таймер один, как
    /// `_panelLookup?.Cancel()`), — если карточка всё ещё выбрана (выбор мог смениться и без этого: добавили новую), доска
    /// своя, номер и API есть и карточка не свежая. Берутся люди, поля и вложения (`ApplyCard`), статус — нет; в панель —
    /// ни слова.
    pub(super) fn look_up(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Timer, key: &str) {
        let (weak, state, inbox, key) = (w.as_weak(), state.clone(), inbox.clone(), key.to_string());
        timer.start(TimerMode::SingleShot, PANEL_PAUSE, move || {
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
        if st.store.is_none() {
            return false;
        }
        let Some(n) = st.board.find(key).and_then(|t| t.intraservice_id) else { return false };
        let Ok(client) = st.client.clone() else { return false };
        let read_card = force_card || !st.fresh(key);
        let read_life = st.conversations.fresh(key).is_none();
        if !read_card && !read_life {
            return false;
        }
        let mark = read_card.then(|| st.mark_read(key));
        let by_person = !force_card;
        let (weak, inbox, key, asked) = (w.as_weak(), inbox.clone(), key.to_string(), Instant::now());
        let generation = st.attachments.generation();
        std::thread::spawn(move || {
            let card = read_card.then(|| client.get_task(n).map(Box::new));
            let life = read_life.then(|| client.get_lifetime_page(n, 1));
            post(&inbox, &weak, Message::QuietRead { key, card, mark, life, client, by_person, asked, generation });
        });
        true
    }

    /// ⟳ карточки (`SyncAsync`): номер и API есть — прочитать в потоке, «обновляю…» пока; ответ — `receive`.
    pub(super) fn sync_card(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, key: &str) {
        let mut st = state.borrow_mut();
        let Some(t) = st.board.find(key) else { return };
        let message = match (t.intraservice_id, st.client.clone()) {
            (None, _) => "у заявки нет номера".to_string(),
            (_, Err(why)) => why,
            (Some(n), Ok(client)) => {
                if !st.syncing.insert(key.to_string()) {
                    return; // ⟳ уже идёт (AsyncRelayCommand не запускается второй раз)
                }
                let generation = st.attachments.generation();
                let mark = st.mark_read(key);
                let (weak, inbox, key) = (w.as_weak(), inbox.clone(), key.to_string());
                std::thread::spawn(move || {
                    let card = client.get_task(n).map(Box::new);
                    let life = card.is_ok().then(|| client.get_lifetime_page(n, 1));
                    post(&inbox, &weak, Message::Synced { key, n, card, life, mark, generation });
                });
                "обновляю…".to_string()
            }
        };
        st.sync_message = (key.to_string(), message);
        drop(st);
        if w.get_selected_key() == key {
            App::show_panel_in(w, &state.borrow(), false);
        }
    }

    /// Открыть ссылку карточки, если она веб-адрес. Состояние отпущено до вызова оболочки.
    pub(super) fn open_card_url(state: &Rc<RefCell<State>>, key: &str) {
        let (url, opener) = {
            let st = state.borrow();
            (st.board.find(key).filter(|t| is_web(&t.url)).map(|t| t.url.trim().to_string()), st.opener.clone())
        };
        if let Some(url) = url {
            opener(&url);
        }
    }

    /// Ответ тихого чтения (`Message::QuietRead`): карточка и переписка — в доску и в память, панель — если карточка выбрана.
    #[allow(clippy::too_many_arguments)]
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
    #[allow(clippy::too_many_arguments)]
    pub(super) fn synced(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        timer: &Rc<Timer>,
        key: String,
        n: i32,
        card: Result<Box<intraservice::Task>, String>,
        life: Option<Result<intraservice::LifetimePage, String>>,
        mark: Mark,
    ) {
        let applied = {
            let mut st = state.borrow_mut();
            st.syncing.remove(&key);
            let message = match &card {
                Ok(_) => String::new(),
                Err(e) => format!("{e}\n\nСеть: напрямую, без прокси; {}", intraservice::system_proxy()),
            };
            // ответ пишется, только пока заявка выбрана: у другой — своё сообщение
            if w.get_selected_key() == key.as_str() {
                st.sync_message = (key.clone(), message);
            }
            if let Some(life) = &life {
                st.conversations.take(&key, life, w.get_selected_key() == key.as_str());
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
                st.card_read.insert(key.clone(), Instant::now());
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
    use crate::intraservice::parse;

    const LIFE: &str = r#"[{"Comments":"Добрый день!\r\nда, свяжусь.","IsPublic":true,"Date":"2026-10-02T14:07:07","Editor":"Сидорова М. И."},{"Comments":"Свяжитесь с поставщиком","IsPublic":false,"Date":"2026-10-02T14:02:22","Editor":"Иванов И. И.","StatusId":46},{"Date":"2026-10-02T14:00:48","Editor":"Иванов И. И.","StatusId":31}]"#;

    #[test]
    fn the_conversation_as_read() {
        let life = parse::lifetime(LIFE).unwrap();
        assert_eq!(
            conversation_text(&Ok(life)),
            "Свежие сверху: 2 комментария, 1 смена статуса

02.10.2026 14:07 · Сидорова М. И.
Добрый день!
да, свяжусь.

02.10.2026 14:02 · Иванов И. И. · внутренний
Свяжитесь с поставщиком"
        );
        // не прочиталась — одной строкой; есть ещё страницы — сказано
        assert_eq!(conversation_text(&Err("сервер не ответил за 10 с".into())), "Переписка не прочиталась: сервер не ответил за 10 с");
        let more = parse::lifetime(
            r#"{"TaskLifetimes":[{"Date":"2026-10-02T14:00:48","Editor":"И","StatusId":31}],"Paginator":{"Page":1,"PageCount":2}}"#,
        )
        .unwrap();
        assert_eq!(conversation_text(&Ok(more)), "Свежие сверху: 0 комментариев, 1 смена статуса (есть ещё страницы)");
        let anonymous = parse::lifetime(r#"[{"Comments":"без автора и даты","IsPublic":true}]"#).unwrap();
        assert_eq!(conversation_text(&Ok(anonymous)), "Свежие сверху: 1 комментарий, 0 смен статуса\n\n—\nбез автора и даты");
    }

    #[test]
    fn links_open_only_on_the_web() {
        assert!(is_web("https://hd/Task/View/1") && is_web(" HTTP://hd/x "));
        assert!(!is_web("file:///C:/Windows/notepad.exe") && !is_web("C:\\Windows\\notepad.exe") && !is_web(""));
        assert!(!is_web("https://hd/\"&calc"), "кавычки и переводы строк — нет");
    }
}
