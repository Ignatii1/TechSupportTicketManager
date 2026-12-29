//! Элементы окна по доступным именам (`i-slint-backend-testing`): места, размеры и щелчки без поиска по пикселям.
//! Подключается `#[path = "common/look.rs"] mod look;` — только там, где нужен.

#![allow(dead_code)]

use i_slint_backend_testing::{ElementHandle, ElementQuery, ElementRoot};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{LogicalPosition, SharedString};

pub use i_slint_backend_testing::AccessibleRole as Role;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    /// Пересекаются площадью (касание краями — нет).
    pub fn overlaps(&self, o: &Rect) -> bool {
        self.x + 0.5 < o.right() && o.x + 0.5 < self.right() && self.y + 0.5 < o.bottom() && o.y + 0.5 < self.bottom()
    }
}

pub fn rect(e: &ElementHandle) -> Rect {
    let (p, s) = (e.absolute_position(), e.size());
    Rect { x: p.x, y: p.y, w: s.width, h: s.height }
}

/// Поиск повторяет один элемент и отдаёт скрытые нулевого размера — без повторов и без пустых.
fn distinct(found: impl IntoIterator<Item = ElementHandle>) -> Vec<ElementHandle> {
    let mut out: Vec<ElementHandle> = Vec::new();
    for e in found {
        let r = rect(&e);
        if r.w > 0.0 && r.h > 0.0 && !out.iter().any(|o| rect(o) == r && o.accessible_role() == e.accessible_role()) {
            out.push(e);
        }
    }
    out
}

/// Все элементы с этим именем и ролью.
pub fn find(root: &impl ElementRoot, name: &str, role: Role) -> Vec<ElementHandle> {
    distinct(ElementHandle::find_by_accessible_label(root, name).filter(|e| e.accessible_role() == Some(role)))
}

/// Все элементы с этим именем, любой роли.
pub fn named(root: &impl ElementRoot, name: &str) -> Vec<ElementHandle> {
    distinct(ElementHandle::find_by_accessible_label(root, name))
}

/// Ровно один элемент с этим именем и ролью.
#[track_caller]
pub fn one(root: &impl ElementRoot, name: &str, role: Role) -> ElementHandle {
    let mut found = find(root, name, role);
    assert!(!found.is_empty(), "не найден элемент «{name}» ({role:?})");
    assert!(found.len() == 1, "элементов «{name}» ({role:?}) несколько: {:?}", found.iter().map(rect).collect::<Vec<_>>());
    found.remove(0)
}

#[track_caller]
pub fn place(root: &impl ElementRoot, name: &str, role: Role) -> Rect {
    rect(&one(root, name, role))
}

/// Поле ввода с этим значением (у полей названия и заметки имени нет — их отличает текст).
#[track_caller]
pub fn input_with(root: &impl ElementRoot, value: &str) -> Rect {
    let value = value.to_string();
    let wanted = value.clone();
    let found = distinct(
        ElementQuery::from_root(root)
            .match_predicate(move |e| {
                e.accessible_role() == Some(Role::TextInput) && e.accessible_value().is_some_and(|v| v == wanted.as_str())
            })
            .find_all(),
    );
    assert!(!found.is_empty(), "не найдено поле ввода с текстом «{value}»");
    rect(&found[0])
}

/// Поля ввода и выделяемые тексты: значение и место.
pub fn inputs(root: &impl ElementRoot) -> Vec<(String, Rect)> {
    distinct(ElementQuery::from_root(root).match_accessible_role(Role::TextInput).find_all())
        .iter()
        .map(|e| (e.accessible_value().unwrap_or_default().to_string(), rect(e)))
        .collect()
}

/// Поле с этой подсказкой (пока пустое, другого имени у него нет).
#[track_caller]
pub fn input_asking(root: &impl ElementRoot, hint: &str) -> Rect {
    let wanted = hint.to_string();
    let found = distinct(
        ElementQuery::from_root(root)
            .match_predicate(move |e| e.accessible_placeholder_text().is_some_and(|t| t == wanted.as_str()))
            .find_all(),
    );
    assert!(!found.is_empty(), "не найдено поле с подсказкой «{hint}»");
    rect(&found[0])
}

/// Подписи и значения элементов, начинающиеся с `start`.
pub fn texts_starting(root: &impl ElementRoot, start: &str) -> Vec<String> {
    texts_with(root, start).into_iter().filter(|t| t.starts_with(start)).collect()
}

/// Тексты с центром внутри прямоугольника, слева направо.
pub fn texts_in(root: &impl ElementRoot, place: Rect) -> Vec<String> {
    placed_in(root, place).into_iter().map(|(text, _)| text).collect()
}

/// Те же тексты и где они стоят.
pub fn placed_in(root: &impl ElementRoot, place: Rect) -> Vec<(String, Rect)> {
    let mut found: Vec<(String, Rect)> = distinct(ElementQuery::from_root(root).match_accessible_role(Role::Text).find_all())
        .iter()
        .map(|e| (e.accessible_label().unwrap_or_default().to_string(), rect(e)))
        .filter(|(_, r)| place.holds(r.centre().0, r.centre().1))
        .collect();
    found.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    found
}

/// Подписи и значения элементов, в которых есть `part`.
pub fn texts_with(root: &impl ElementRoot, part: &str) -> Vec<String> {
    ElementQuery::from_root(root)
        .match_predicate(|_| true)
        .find_all()
        .iter()
        .flat_map(|e| [e.accessible_label(), e.accessible_value()])
        .flatten()
        .map(|t| t.to_string())
        .filter(|t| t.contains(part))
        .collect()
}

pub fn move_to(window: &slint::Window, x: f32, y: f32) {
    window.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
    slint::platform::update_timers_and_animations();
}

pub fn button(window: &slint::Window, x: f32, y: f32, button: PointerEventButton, down: bool) {
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(if down {
        WindowEvent::PointerPressed { position, button }
    } else {
        WindowEvent::PointerReleased { position, button }
    });
    slint::platform::update_timers_and_animations();
}

/// Щелчок левой кнопкой в точке.
pub fn click_at(window: &slint::Window, x: f32, y: f32) {
    move_to(window, x, y);
    button(window, x, y, PointerEventButton::Left, true);
    button(window, x, y, PointerEventButton::Left, false);
}

/// Двойной щелчок: в тексте выделяет слово.
pub fn double_click(window: &slint::Window, x: f32, y: f32) {
    click_at(window, x, y);
    button(window, x, y, PointerEventButton::Left, true);
    button(window, x, y, PointerEventButton::Left, false);
}

/// Щелчок в середину элемента с этим именем.
#[track_caller]
pub fn click(window: &slint::Window, root: &impl ElementRoot, name: &str, role: Role) {
    let (x, y) = place(root, name, role).centre();
    click_at(window, x, y);
}

/// Перетаскивание мышью: нажать, повести (несколькими шагами — порог переноса) и отпустить.
pub fn drag(window: &slint::Window, from: (f32, f32), to: (f32, f32)) {
    move_to(window, from.0, from.1);
    button(window, from.0, from.1, PointerEventButton::Left, true);
    for step in [(from.0 + 10.0, from.1 + 5.0), ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0), to, to] {
        move_to(window, step.0, step.1);
    }
    button(window, to.0, to.1, PointerEventButton::Left, false);
}

/// Клавиша: нажать и отпустить; `ctrl` — с зажатым Ctrl.
pub fn key(window: &slint::Window, text: impl Into<SharedString>, ctrl: bool) {
    let text = text.into();
    if ctrl {
        window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    if ctrl {
        window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    }
    slint::platform::update_timers_and_animations();
}
