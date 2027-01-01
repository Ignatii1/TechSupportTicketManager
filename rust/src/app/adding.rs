//! Быстрое добавление: окно, название по номеру, новая карточка на доске.

use super::*;
use crate::diagnostics::{self, Use};

/// Хоткей над окнами: добавление видно — спрятать, нет — показать, как «N» (поле пустое). Отдельно от `App` — обработчик
/// хоткея держит только слабые ссылки на окна.
pub fn toggle_capture_of(main: &MainWindow, capture: &CaptureWindow) {
    if capture.window().is_visible() {
        let _ = capture.hide();
    } else {
        main.invoke_new_ticket();
    }
}

impl App {
    /// Быстрое добавление (клавиша из настроек, N, «+»): поле пустое, в нём ссылка из буфера, если она там.
    pub fn show_capture(&self) {
        App::show_capture_in(&self.capture, &self.state, &self.inbox, &self.window.as_weak());
    }

    /// Хоткей: окно добавления видно — спрятать, нет — показать (`ToggleCapture`).
    pub fn toggle_capture(&self) {
        toggle_capture_of(&self.window, &self.capture);
    }

    pub(super) fn show_capture_in(
        capture: &CaptureWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        main: &slint::Weak<MainWindow>,
    ) {
        if state.borrow().store.is_none() {
            return;
        }
        diagnostics::used(Use::Capture);
        {
            let mut st = state.borrow_mut();
            let parser = st.parser.clone();
            st.capture.reset(&parser);
        }
        // скопировал ссылку в браузере → клавиша → Enter: самый частый случай
        if let Some(text) = clipboard::text() {
            let link = state.borrow().parser.parse(&text);
            if link.has_url() {
                App::capture_edited(state, inbox, main, &link.url);
            }
        }
        App::show_capture_in_window(capture, &state.borrow());
        let _ = capture.show(); // не показалось — нажмут ещё раз, говорить пока негде
        capture.bump(); // целиком (`repaint.rs`)
        capture.invoke_focus_input();
    }

    pub(super) fn show_capture_in_window(w: &CaptureWindow, st: &State) {
        let c = &st.capture;
        w.set_text(c.text.as_str().into());
        w.set_number_text(c.number_text().into());
        w.set_preview(c.preview.as_str().into());
        w.set_hint(c.hint.as_str().into());
        w.set_priority_level(c.priority as i32);
        w.set_digits_set_priority(c.digits_set_priority());
        w.set_hotkey_text(st.settings.hotkey.as_str().into());
    }

    pub(super) fn show_capture_state(&self) {
        App::show_capture_in_window(&self.capture, &self.state.borrow());
    }

    /// Текст в окне добавления сменился: номер другой — после паузы спросить название (если ввод тот же).
    pub(super) fn capture_edited(state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, main: &slint::Weak<MainWindow>, text: &str) {
        let lookup = {
            let mut st = state.borrow_mut();
            let api = st.client.is_ok();
            let parser = st.parser.clone();
            st.capture.set_text(text, &parser, api)
        };
        let Some(lookup) = lookup else { return };
        let (state, inbox, main) = (state.clone(), inbox.clone(), main.clone());
        Timer::single_shot(capture::PAUSE, move || {
            let st = state.borrow();
            let (Ok(client), Some(w)) = (st.client.clone(), main.upgrade()) else { return };
            if !st.capture.current(lookup.generation) {
                return;
            }
            let tell = teller(&inbox, &w);
            let answer = move |result| tell(Message::Title { generation: lookup.generation, result });
            work::ask(Job::Title, move || client.get_task(lookup.id).map(|t| t.name), answer);
        });
    }

    /// Новая карточка (быстрое добавление, «+ На доску»): выбрана, панель открыта, читается из Интрасервиса. Поверх доски пишут ответ — только
    /// встаёт на доску: выбор и панель остаются у заявки, в которую отвечают.
    pub(super) fn show_added(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, timer: &Rc<Timer>, key: &str) {
        let readable = {
            let st = state.borrow();
            st.client.is_ok() && st.board.find(key).is_some_and(|t| t.intraservice_id.is_some())
        };
        if App::replying(&state.borrow()) {
            App::changed(w, state, timer, Scope::Board, key);
            if readable {
                App::sync_new(w, state, inbox, &[key.to_string()]);
            }
            return;
        }
        App::select_key(w, state, key);
        w.set_panel_open(true);
        App::changed(w, state, timer, Scope::Board, key);
        App::show_panel_in(w, &state.borrow(), true);
        if readable {
            App::sync_card(w, state, inbox, key, true);
        }
    }
}
