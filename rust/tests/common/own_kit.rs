//! Свой режим и свои названия колонок (1.7.0) для проверок `own_*.rs`: что видно на экране, набор названий, «выключить
//! Интрасервис» как «Сохранить» в настройках, ждать «ни одного запроса». Подключается `#[path = "common/own_kit.rs"] mod own;`
//! рядом с `mod common;`, `mod look;`, `mod world;` и `mod kit;` (centre_kit).

#![allow(dead_code)]

use crate::common::window::Jobs;
use crate::kit::{Setup, apply, boot, settle};
use crate::look::{Rect, rect};
use crate::world::Env;
use i_slint_backend_testing::{ElementQuery, ElementRoot};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// Причина, по которой клиента нет (карточка 1.7.0).
pub const OFF: &str = "Интрасервис выключен в «Настройках»";
pub const OWN: [&str; 4] = ["Стол", "Дела", "Жду", "Сдано"];

/// Всё написанное на экране: подписи и значения видимых элементов (скрытые нулевого размера не в счёт).
pub fn shown(root: &impl ElementRoot) -> Vec<String> {
    let mut out: Vec<(String, Rect)> = Vec::new();
    for e in ElementQuery::from_root(root).match_predicate(|_| true).find_all() {
        let r = rect(&e);
        if r.w <= 0.0 || r.h <= 0.0 {
            continue;
        }
        for t in [e.accessible_label(), e.accessible_value()].into_iter().flatten() {
            out.push((t.to_string(), r));
        }
    }
    out.into_iter().map(|p| p.0).filter(|t| !t.is_empty()).collect()
}

/// Видимые тексты, в которых есть `part`.
pub fn with(root: &impl ElementRoot, part: &str) -> Vec<String> {
    shown(root).into_iter().filter(|t| t.contains(part)).collect()
}

#[track_caller]
pub fn none_of(root: &impl ElementRoot, part: &str, what: &str) {
    let found = with(root, part);
    assert!(found.is_empty(), "{what}: на экране не должно быть «{part}», а есть {found:?}");
}

#[track_caller]
pub fn some_of(root: &impl ElementRoot, part: &str, what: &str) {
    assert!(!with(root, part).is_empty(), "{what}: на экране нет «{part}»; есть {:?}", shown(root));
}

/// Интрасервис выключен или включён — как «Сохранить» в настройках.
pub fn turn(e: &Env, on: bool) {
    apply(e, |s| s.use_intraservice = on);
}

/// Программа в своём режиме с самого начала: `UseIntraservice: false` в settings.json, адрес, логин, пароль заполнены,
/// клиента есть кому сделать.
#[track_caller]
pub fn own(name: &str, jobs: &Jobs, cards: Vec<Value>, extra: Value) -> Env {
    let mut settings = json!({"UseIntraservice": false});
    for (k, v) in extra.as_object().expect("settings — объект") {
        settings[k] = v.clone();
    }
    let e = boot(name, jobs, Setup { cards, settings, ..Setup::default() });
    apply(&e, |_| {});
    e
}

/// Действие не должно стоить ни одного запроса. Ждём `ms`: запрос, отправленный зря, приходит за это время.
#[track_caller]
pub fn asks_nothing(e: &Env, what: &str, ms: u64, act: impl FnOnce()) {
    e.fence();
    let before = e.paths();
    act();
    settle(&e.jobs, Duration::from_millis(ms), || e.paths().len() > before.len());
    e.fence();
    let new: Vec<String> = e.paths().split_off(before.len());
    assert!(new.is_empty(), "{what}: к серверу не должно быть запросов, а ушли {new:?}");
}

/// Набрать в окне быстрого добавления и Enter.
pub fn capture(e: &Env, text: &str) {
    crate::common::window::set_clipboard("");
    e.app.show_capture();
    e.app.capture.window().set_size(slint::PhysicalSize::new(520, 320));
    e.app.capture.set_text(text.into());
    e.app.capture.invoke_edited(text.into());
    e.app.capture.invoke_accepted();
}

/// Первая (верхняя) карточка колонки.
#[track_caller]
pub fn top(e: &Env, column: usize) -> ticketboard::CardData {
    e.app.window.get_columns().row_data(column).unwrap().cards.row_data(0).expect("в колонке есть карточка")
}

/// Номера и названия всех карточек всех колонок.
pub fn board(e: &Env) -> Vec<Vec<String>> {
    (0..4).map(|i| e.column(i)).collect()
}
