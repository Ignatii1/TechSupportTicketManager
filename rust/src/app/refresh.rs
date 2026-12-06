//! Импорт моих, F5 и «Проверить подключение» в окне (`MainViewModel.Intraservice.cs`): запрос в потоке, ответ — `receive`.

use super::*;

/// Сколько карточек F5 читает разом (`RecheckAsync`).
const REFRESH_PARALLEL: usize = 4;

/// Ответ F5: карточки (ключ, номер, ответ), справочник статусов, переписка открытой карточки — если её показывали.
pub(super) struct Refreshed {
    results: Vec<(String, i32, Result<Box<intraservice::Task>, String>)>,
    statuses: Result<Vec<intraservice::Status>, String>,
    life: Option<(String, Result<intraservice::LifetimePage, String>)>,
}

/// «Проверить подключение» — текстом: есть ли (`CheckAsync`), кто я, что считается закрытым, мои открытые (как их читает
/// импорт) и сколько из них нет на доске. Только чтение.
pub(super) fn connection_text(
    check: &Result<(), String>,
    mine: Option<&intraservice::MyOpen>,
    on_board: &HashSet<i32>,
    took: u128,
) -> String {
    if let Err(e) = check {
        return format!("Подключения нет ({took} мс): {e}");
    }
    let mut lines = vec![format!("Подключение есть, ответ за {took} мс.")];
    let Some(mine) = mine else { return lines.join("\n") };
    let Some(me) = &mine.me else {
        lines.push(format!("Мои открытые заявки не прочитались: {}", mine.error));
        return lines.join("\n");
    };
    lines.push(format!("Вы — {} (№{}).", me.name, me.id));
    lines.push(format!("Закрытыми считаются: {}.", mine.closed.names().join(", ")));
    if !mine.error.is_empty() {
        lines.push(format!("Мои открытые заявки прочитались не все ({}): {}", mine.rows.len(), mine.error));
        return lines.join("\n");
    }
    let missing: Vec<i32> = mine.rows.iter().map(|f| f.id).filter(|id| !on_board.contains(id)).collect();
    let count = if mine.complete {
        mine.rows.len().to_string()
    } else {
        format!("взяты первые {} из {}", mine.rows.len(), mine.total)
    };
    let tail = if missing.is_empty() {
        "все на доске".to_string()
    } else {
        let first: Vec<String> = missing.iter().take(10).map(|id| format!("#{id}")).collect();
        let more = if missing.len() > 10 { format!(" и ещё {}", missing.len() - 10) } else { String::new() };
        format!("на доске {}, нет на доске {}: {}{more}", mine.rows.len() - missing.len(), missing.len(), first.join(", "))
    };
    lines.push(format!("Мои открытые заявки: {count} — {tail}."));
    lines.join("\n")
}

impl App {
    /// Импорт моих (`ImportMine`): только своя доска (чужая — так и сказано: трей и F5 доступны и у неё) и не второй раз;
    /// без API — так и сказано; ответ — `receive`.
    pub(super) fn import_mine(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut st = state.borrow_mut();
        if st.store.is_none() {
            return App::tell(w, &mut st, IMPORT_TITLE, READ_ONLY);
        }
        if st.importing {
            return;
        }
        let client = match st.client.clone() {
            Ok(client) => client,
            Err(why) => return App::tell(w, &mut st, IMPORT_TITLE, &why),
        };
        st.importing = true;
        w.set_importing(true);
        let closed = st.settings.closed_names();
        let (weak, inbox) = (w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let mine = client.my_open(&closed);
            post(&inbox, &weak, Message::Imported(Box::new(mine)));
        });
    }

    /// F5 (`RefreshAll`): карточки с номером, кроме «Готово», — по четыре разом, справочник — параллельно; у открытой, если
    /// в панели её переписка, — и переписка. Ответ — `refreshed`.
    pub(super) fn refresh_all(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut st = state.borrow_mut();
        if st.store.is_none() {
            return App::tell(w, &mut st, REFRESH_TITLE, READ_ONLY);
        }
        if st.refreshing {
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
        st.refreshing = true;
        w.set_refreshing(true);
        let selected = w.get_selected_key().to_string();
        let open = st.conversations.is_shown(&selected).then_some(selected);
        let (weak, inbox) = (w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let statuses = {
                let client = client.clone();
                std::thread::spawn(move || client.get_statuses())
            };
            let queue = Mutex::new(cards.into_iter().enumerate());
            let results = Mutex::new(Vec::new());
            std::thread::scope(|s| {
                for _ in 0..REFRESH_PARALLEL {
                    s.spawn(|| {
                        loop {
                            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                            let Some((i, (key, n))) = next else { break };
                            let card = client.get_task(n).map(Box::new);
                            results.lock().unwrap_or_else(|e| e.into_inner()).push((i, key, n, card));
                        }
                    });
                }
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
            let statuses = statuses.join().unwrap_or_else(|_| Err("справочник статусов не прочитан".into()));
            let answer = Refreshed { results, statuses, life };
            post(&inbox, &weak, Message::Refreshed(Box::new(answer)));
        });
    }

    /// Ответ F5: `Apply` к каждой прочитанной, итог; закрытые — вопрос «Перенести закрытые в «Готово»?».
    pub(super) fn refreshed(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>, r: Refreshed) {
        let r_life_key = r.life.as_ref().map(|(key, _)| key.clone());
        let (fresh, text, to_move) = {
            let mut st = state.borrow_mut();
            st.refreshing = false;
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
                st.card_read.insert(key.clone(), Instant::now());
            }
            st.conversations.clear();
            if let Some((key, life)) = &r.life {
                st.conversations.take(key, life, w.get_selected_key() == key.as_str());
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
            App::ask(w, &mut st, Ask::MoveClosed(to_move), MOVE_TITLE, &text, "Перенести", "Оставить");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intraservice::{MyOpen, User};
    use crate::rules::ClosedNames;

    fn found(ids: &[i32]) -> Vec<crate::intraservice::Found> {
        ids.iter().map(|&id| crate::intraservice::Found { id, ..Default::default() }).collect()
    }

    #[test]
    fn the_connection_report() {
        let me = Some(User { id: 40800, name: "Иванов И. И.".into() });
        let closed = ClosedNames::new(&["Закрыта".to_string(), "Выполнена".to_string()]);
        let board: HashSet<i32> = [1, 2, 99].into();
        let mine =
            MyOpen { rows: found(&[1, 2, 3]), total: 3, complete: true, error: String::new(), closed: closed.clone(), me: me.clone() };
        assert_eq!(
            connection_text(&Ok(()), Some(&mine), &board, 42),
            "Подключение есть, ответ за 42 мс.\nВы — Иванов И. И. (№40800).\nЗакрытыми считаются: Выполнена, Закрыта.\nМои открытые заявки: 3 — на доске 2, нет на доске 1: #3."
        );
        // все на доске; больше десяти не на доске — первые десять и сколько ещё
        let all = MyOpen { rows: found(&[1, 2]), total: 2, ..mine.clone() };
        assert!(connection_text(&Ok(()), Some(&all), &board, 1).ends_with("Мои открытые заявки: 2 — все на доске."));
        let many = MyOpen { rows: found(&(100..112).collect::<Vec<_>>()), total: 12, ..mine.clone() };
        assert!(
            connection_text(&Ok(()), Some(&many), &board, 1)
                .ends_with("нет на доске 12: #100, #101, #102, #103, #104, #105, #106, #107, #108, #109 и ещё 2."),
            "{}",
            connection_text(&Ok(()), Some(&many), &board, 1)
        );
        // ровно десять — все названы, «и ещё» нет
        let ten = MyOpen { rows: found(&(100..110).collect::<Vec<_>>()), total: 10, ..mine.clone() };
        assert!(connection_text(&Ok(()), Some(&ten), &board, 1).ends_with("#108, #109."));
        // список неполный (потолок страниц); не прочитался; кто я — неизвестно
        let partial = MyOpen { rows: found(&[1, 3]), total: 2500, complete: false, ..mine.clone() };
        assert!(
            connection_text(&Ok(()), Some(&partial), &board, 1)
                .ends_with("Мои открытые заявки: взяты первые 2 из 2500 — на доске 1, нет на доске 1: #3.")
        );
        let broken =
            MyOpen { rows: found(&[1]), error: "ошибка сервера (HTTP 500):\n{}".into(), complete: false, ..mine.clone() };
        assert!(
            connection_text(&Ok(()), Some(&broken), &board, 1)
                .ends_with("Мои открытые заявки прочитались не все (1): ошибка сервера (HTTP 500):\n{}"),
            "{}",
            connection_text(&Ok(()), Some(&broken), &board, 1)
        );
        let nobody = MyOpen { error: "неверный логин или пароль (HTTP 401)".into(), ..MyOpen::default() };
        assert_eq!(
            connection_text(&Ok(()), Some(&nobody), &board, 5),
            "Подключение есть, ответ за 5 мс.\nМои открытые заявки не прочитались: неверный логин или пароль (HTTP 401)"
        );
        // подключения нет — только это, целиком
        assert_eq!(
            connection_text(&Err("сервер недоступен:\nNo such host".into()), None, &board, 9),
            "Подключения нет (9 мс): сервер недоступен:\nNo such host"
        );
    }
}
