//! Окно поверх доски (`AskWindow`): итог и вопрос, очередь окон, «Удалить» / «Перенести» / «Оставить».

use super::*;

/// Что спрошено в окне поверх доски.
#[derive(Default)]
pub(super) enum Ask {
    #[default]
    Nothing,
    Delete(String),
    /// Заметку с файлами: чья она и её номер.
    DeleteNote {
        key: String,
        id: String,
    },
    MoveClosed(Vec<String>),
}

/// Окно поверх доски: что спрошено, заголовок, текст, действие («Удалить», «Перенести»; пусто — итог) и отказ.
pub(super) struct Dialog {
    asked: Ask,
    heading: String,
    text: String,
    action: String,
    decline: String,
}

/// Окна поверх доски: открытое и те, что ждут.
#[derive(Default)]
pub(super) struct Dialogs {
    /// Что спрошено в окне поверх доски.
    pub asking: Ask,
    /// Окна, пришедшие, пока открыто другое (итог импорта при вопросе об удалении): по одному, по порядку — ни вопрос, ни
    /// итог не теряются.
    pub waiting: VecDeque<Dialog>,
}

impl App {
    /// Итог поверх доски (`AskWindow.Tell`): заголовок, текст, «Закрыть».
    pub(super) fn tell(w: &MainWindow, st: &mut State, heading: &str, text: &str) {
        App::ask(w, st, Ask::Nothing, heading, text, "", "");
    }

    /// Вопрос поверх доски (`AskWindow.Ask`): действие и отказ; Esc — ничего не решено. Открыто другое окно — этот ждёт
    /// своей очереди (`next_dialog`).
    pub(super) fn ask(w: &MainWindow, st: &mut State, asked: Ask, heading: &str, text: &str, action: &str, decline: &str) {
        let d = Dialog { asked, heading: heading.into(), text: text.into(), action: action.into(), decline: decline.into() };
        if w.get_dialog_open() {
            st.dialogs.waiting.push_back(d);
        } else {
            App::show_dialog(w, st, d);
        }
    }

    pub(super) fn show_dialog(w: &MainWindow, st: &mut State, d: Dialog) {
        // доска спрятана (трей, `--minimized`) — окно поверх неё иначе не увидеть, а очередь встала бы за ним (у C# своё окно)
        let window = w.window();
        if !window.is_visible() || window.is_minimized() {
            repaint::on_screen(w); // вопрос пришёл сам (итог F5, импорта) — фокуса у чужой программы не отнимаем
        }
        st.dialogs.asking = d.asked;
        w.set_dialog_heading(d.heading.into());
        w.set_dialog_text(d.text.into());
        w.set_dialog_action(d.action.into());
        w.set_dialog_decline_text(d.decline.into());
        w.set_dialog_open(true);
    }

    /// Окно закрыли — следующее, если ждёт.
    pub(super) fn next_dialog(w: &MainWindow, st: &mut State) {
        if let Some(d) = st.dialogs.waiting.pop_front() {
            App::show_dialog(w, st, d);
        }
    }

    /// «Удалить» / «Перенести»: что спрошено, то и делается; потом — следующее окно из очереди.
    pub(super) fn accept(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>) {
        w.set_dialog_open(false);
        let asked = std::mem::replace(&mut state.borrow_mut().dialogs.asking, Ask::Nothing);
        match asked {
            Ask::Delete(key) => {
                let removed = {
                    let mut st = state.borrow_mut();
                    let removed = st.board.remove(&key);
                    if let Some(t) = &removed {
                        App::skip_on_sync(&mut st, t.intraservice_id);
                    }
                    removed.is_some()
                };
                if removed {
                    App::select_key(w, state, "");
                    w.set_panel_open(false);
                    App::changed(w, state, timer, Scope::Board, "");
                }
            }
            Ask::DeleteNote { key, id } => App::delete_note_with_files(w, state, inbox, timer, &key, &id),
            Ask::MoveClosed(keys) => {
                let writable = state.borrow().store.is_some();
                if writable {
                    crate::refresh::move_closed(&mut state.borrow_mut().board, &keys, now());
                    App::changed(w, state, timer, Scope::Board, "");
                }
            }
            Ask::Nothing => {}
        }
        App::next_dialog(w, &mut state.borrow_mut());
    }

    /// «Оставить» (у удаления — «Отмена»: ничего).
    pub(super) fn decline(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>) {
        w.set_dialog_open(false);
        let asked = std::mem::replace(&mut state.borrow_mut().dialogs.asking, Ask::Nothing);
        if let Ask::MoveClosed(keys) = asked {
            let kept = {
                let mut st = state.borrow_mut();
                st.store.is_some() && crate::refresh::keep_open(&mut st.board, &keys)
            };
            if kept {
                App::changed(w, state, timer, Scope::Nothing, "");
            }
        }
        App::next_dialog(w, &mut state.borrow_mut());
    }
}
