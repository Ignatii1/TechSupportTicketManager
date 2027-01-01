//! Импорт моих и F5 в окне (`MainViewModel.Intraservice.cs`): запрос в потоке, ответ — `receive`.

use super::*;

/// Сколько карточек F5 читает разом (`RecheckAsync`).
const REFRESH_PARALLEL: usize = 4;

/// Импорт и F5.
#[derive(Default)]
pub(super) struct Going {
    /// Идут импорт и F5: второй раз не запускаются.
    pub import: Runs,
    pub refresh: Runs,
}

/// Ответ F5: карточки (ключ, номер, ответ), справочник статусов, переписка открытой карточки — если её показывали.
pub(super) struct Refreshed {
    pub run: u64,
    pub client: Arc<intraservice::Client>,
    /// Чья учётная запись спрашивала (`account_key`).
    account: String,
    results: Vec<(String, i32, Result<Box<intraservice::Task>, String>)>,
    statuses: Result<Vec<intraservice::Status>, String>,
    life: Option<(String, Result<intraservice::LifetimePage, String>)>,
}

impl App {
    /// Импорт моих (`ImportMine`): только своя доска (чужая — так и сказано: трей и F5 доступны и у неё) и не второй раз;
    /// без API — так и сказано; ответ — `receive`.
    pub(super) fn import_mine(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut st = state.borrow_mut();
        if st.alone() {
            return; // Интрасервис выключен: кнопки нет, и говорить не о чем
        }
        if st.store.is_none() {
            return App::tell(w, &mut st, IMPORT_TITLE, READ_ONLY);
        }
        if st.going.import.on() {
            return;
        }
        let client = match st.client.clone() {
            Ok(client) => client,
            Err(why) => return App::tell(w, &mut st, IMPORT_TITLE, &why),
        };
        let run = st.going.import.start();
        w.set_importing(true);
        let closed = st.settings.closed_names();
        let (tell, asked) = (teller(inbox, w), client.clone());
        let answer = move |mine| tell(Message::Imported { run, mine: Box::new(mine), client: asked.clone() });
        let fell = answer.clone();
        let nothing = |error| intraservice::MyOpen { error, ..Default::default() };
        let read = move || {
            let mine = client.my_open(&closed);
            let done = work::first([Some(&mine.error).filter(|e| !e.is_empty())]);
            answer(mine);
            done
        };
        work(Job::Import, read, move |why| fell(nothing(why)));
    }

    /// Ответ импорта: новые — на доску, итог — окном.
    pub(super) fn imported(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>, mine: &intraservice::MyOpen) {
        let report = {
            let st = &mut *state.borrow_mut();
            st.store.is_some().then(|| crate::refresh::import(&mut st.board, mine, &st.settings, now()))
        };
        w.set_importing(false);
        let Some(r) = report else { return };
        if !r.added.is_empty() {
            App::allow_on_sync(&mut state.borrow_mut(), &r.added);
            App::changed(w, state, timer, Scope::Board, "");
        }
        App::tell(w, &mut state.borrow_mut(), IMPORT_TITLE, &r.text);
    }

    /// F5 (`RefreshAll`): карточки с номером, кроме «Готово», — по четыре разом, справочник — параллельно; у открытой, если
    /// в панели её переписка, — и переписка. Ответ — `refreshed`.
    pub(super) fn refresh_all(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut st = state.borrow_mut();
        if st.alone() {
            return; // F5 по привычке — ничего
        }
        if st.store.is_none() {
            return App::tell(w, &mut st, REFRESH_TITLE, READ_ONLY);
        }
        if st.going.refresh.on() {
            return;
        }
        let client = match st.client.clone() {
            Ok(client) => client,
            Err(why) => return App::tell(w, &mut st, REFRESH_TITLE, &why),
        };
        let cards = crate::refresh::to_refresh(&st.board);
        if cards.is_empty() {
            return App::tell(w, &mut st, REFRESH_TITLE, NOTHING_TO_REFRESH);
        }
        let run = st.going.refresh.start();
        w.set_refreshing(true);
        let selected = w.get_selected_key().to_string();
        let open = st.conversations.is_shown(&selected).then_some(selected);
        let account = account_key(&st.settings);
        let (tell, fell) = (teller(inbox, w), teller(inbox, w));
        let (unread, asked) = (cards.clone(), (client.clone(), account.clone()));
        let read = move || {
            let queue = Mutex::new(cards.into_iter().enumerate());
            let results = Mutex::new(Vec::new());
            let statuses = std::thread::scope(|scope| {
                let statuses = work::beside(Job::Refresh, scope, || client.get_statuses());
                for _ in 0..REFRESH_PARALLEL {
                    work::beside(Job::Refresh, scope, || {
                        loop {
                            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                            let Some((i, (key, n))) = next else { break };
                            let card = client.get_task(n).map(Box::new);
                            results.lock().unwrap_or_else(|e| e.into_inner()).push((i, key, n, card));
                        }
                    });
                }
                statuses.join().unwrap_or_else(|_| Err("справочник статусов не прочитан".into()))
            });
            // в порядке доски, а не ответов: «первая ошибка» от раза к разу та же
            let mut results = results.into_inner().unwrap_or_else(|e| e.into_inner());
            results.sort_by_key(|r| r.0);
            let results: Vec<_> = results.into_iter().map(|(_, key, n, card)| (key, n, card)).collect();
            let life = open.and_then(|key| {
                let (_, n, card) = results.iter().find(|(k, ..)| *k == key)?;
                let life = card.is_ok().then(|| client.get_lifetime_page(*n, 1))?;
                Some((key, life))
            });
            let done = work::first(results.iter().map(|(.., card)| card.as_ref().err()).chain([statuses.as_ref().err()]));
            tell(Message::Refreshed(Box::new(Refreshed { run, client, account, results, statuses, life })));
            done
        };
        // не прочитана ни одна — как при отказе сервера; о справочнике говорить уже не о чем
        work(Job::Refresh, read, move |why| {
            let (results, (client, account)) = (unread.into_iter().map(|(key, n)| (key, n, Err(why.clone()))).collect(), asked);
            fell(Message::Refreshed(Box::new(Refreshed { run, client, account, results, statuses: Ok(Vec::new()), life: None })));
        });
    }

    /// Ответ F5: `Apply` к каждой прочитанной, итог; закрытые — вопрос «Перенести закрытые в «Готово»?».
    pub(super) fn refreshed(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>, r: Refreshed) {
        let r_life_key = r.life.as_ref().map(|(key, _)| key.clone());
        let (fresh, text, to_move) = {
            let mut st = state.borrow_mut();
            let (now, writable) = (now(), st.store.is_some());
            let (mut fresh, mut failed) = (Vec::new(), Vec::new());
            for (key, n, card) in &r.results {
                match card {
                    Ok(task) => {
                        if let Some(t) = st.board.find_mut(key).filter(|_| writable) {
                            sync::apply(t, *n, task, now);
                            fresh.push(key.clone());
                        }
                    }
                    Err(e) => failed.push((*n, e.clone())),
                }
            }
            for key in &fresh {
                st.reading.at.insert(key.clone(), crate::clock::instant());
            }
            st.conversations.clear();
            if let Some((key, life)) = &r.life {
                st.conversations.take(key, life, w.get_selected_key() == key.as_str());
                if r.account == account_key(&st.settings) {
                    App::hear(&mut st, key, life);
                }
            }
            let closed = crate::refresh::closed_names(&st.settings, &r.statuses);
            let status_error = r.statuses.as_ref().err().map(String::as_str);
            let to_move = crate::refresh::closed_to_move(&st.board, &fresh, &closed);
            // «Обновлено» — прочитанные, и удалённую за это время тоже (как у C#): иначе «обновлено» и «не удалось» не сходятся
            // с тем, что читали
            let read = r.results.iter().filter(|(.., card)| card.is_ok()).count();
            // в окне без вопроса — ошибки целиком; в вопросе — одной строкой: там главное — список
            let text = if to_move.is_empty() {
                crate::refresh::summary(read, &failed, status_error, |e| e.to_string())
            } else {
                let preface = format!("{}\n\n", crate::refresh::summary(read, &failed, status_error, intraservice::brief));
                crate::refresh::move_question(&st.board, &to_move, &preface)
            };
            (fresh, text, to_move)
        };
        w.set_refreshing(false);
        // F5 карточки не переносит — перерисовать только перечитанные: вся доска пересоздала бы карточки, а под курсором может
        // быть перенос
        App::changed_all(w, state, timer, Scope::Card, &fresh);
        // F5 прочитал и переписку выбранной — показать и, как ⟳, считать прочитанной
        if r_life_key.as_deref() == Some(w.get_selected_key().as_str()) {
            App::show_panel_in(w, &state.borrow(), false);
            App::mark_seen(w, state, timer);
        }
        let mut st = state.borrow_mut();
        if to_move.is_empty() {
            App::tell(w, &mut st, REFRESH_TITLE, &text);
        } else {
            let title = crate::refresh::move_title(&st.settings.columns());
            App::ask(w, &mut st, Ask::MoveClosed(to_move), &title, &text, "Перенести", "Оставить");
        }
    }
}
