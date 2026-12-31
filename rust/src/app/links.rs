//! Что нужно обработчику вызова окна: окна — слабыми ссылками (сильная держала бы их вечно), состояние, очереди ответов, таймеры.

use super::*;

#[derive(Clone)]
pub(super) struct Links {
    pub main: slint::Weak<MainWindow>,
    pub state: Rc<RefCell<State>>,
    pub inbox: Arc<Mutex<Vec<Message>>>,
    pub finder_inbox: Arc<Mutex<Vec<finder::Found>>>,
    /// Запись доски через паузу после правки.
    pub save: Rc<Timer>,
    /// Пауза тихого чтения выбранной карточки.
    pub lookup: Rc<Timer>,
}

impl App {
    pub(super) fn links(&self) -> Links {
        Links {
            main: self.window.as_weak(),
            state: self.state.clone(),
            inbox: self.inbox.clone(),
            finder_inbox: self.finder_inbox.clone(),
            save: self.save_timer.clone(),
            lookup: self.lookup_timer.clone(),
        }
    }
}

impl Links {
    /// Обработчик вызова без доводов: окна уже нет — ничего.
    pub fn on<W: ComponentHandle + 'static>(&self, w: &W, act: impl Fn(&W, &Links) + 'static) -> impl Fn() + 'static {
        let (weak, links) = (w.as_weak(), self.clone());
        move || {
            if let Some(w) = weak.upgrade() {
                act(&w, &links);
            }
        }
    }

    /// То же с одним доводом.
    pub fn with<W: ComponentHandle + 'static, A>(&self, w: &W, act: impl Fn(&W, &Links, A) + 'static) -> impl Fn(A) + 'static {
        let (weak, links) = (w.as_weak(), self.clone());
        move |given| {
            if let Some(w) = weak.upgrade() {
                act(&w, &links, given);
            }
        }
    }
}
