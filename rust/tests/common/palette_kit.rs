//! Быстрый поиск поверх доски (Ctrl+K) для проверок `palette*.rs`: доска со своими карточками над поддельным сервером `finder_world.rs`, окно
//! показано, паузы — ноль; набор, клавиши и строки списка. Подключается `#[path = "common/palette_kit.rs"] mod kit;` рядом с `mod common;`,
//! `mod look;` и `mod world;`.

#![allow(dead_code)]

use crate::common::window::{Jobs, set_clipboard};
use crate::look::{Role, find, key};
use crate::world::{Env, Opts, card_key, row};
use i_slint_backend_testing::ElementHandle;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, PhysicalSize};
use std::time::Duration;
use ticketboard::PaletteRow;
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;

/// Карточка доски: номер (и ключ) `n`, колонка, название и прочие поля `tickets.json`; без номера — `IntraserviceId` убран.
pub fn card(n: i32, status: &str, title: &str, extra: Value) -> Value {
    let mut c = json!({"Id": card_key(n), "Title": title, "Status": status, "IntraserviceId": n});
    for (k, v) in extra.as_object().expect("поля карточки — объект") {
        c[k] = v.clone();
    }
    c
}

pub fn numberless(n: i32, title: &str, extra: Value) -> Value {
    let mut c = card(n, "Inbox", title, extra);
    c.as_object_mut().unwrap().remove("IntraserviceId");
    c
}

pub struct Setup {
    pub cards: Vec<Value>,
    /// Номера заявок, которые сервер отдаёт списком.
    pub rows: Vec<i32>,
    pub owner: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { cards: Vec::new(), rows: vec![900, 901, 902], owner: true }
    }
}

/// Доска со своими карточками (`Env::new` кладёт только «Карточка N», поэтому программа открывается заново), окно показано,
/// паузы — ноль.
#[track_caller]
pub fn boot(name: &str, jobs: &Jobs, s: Setup) -> Env {
    let mut e = Env::new(name, jobs, Opts { rows: s.rows, owner: s.owner, ..Opts::default() });
    let _ = e.app.finder.hide();
    for c in &s.cards {
        if let Some(n) = c["IntraserviceId"].as_i64() {
            e.world.cards.lock().unwrap().push(row(n as i32));
        }
    }
    std::fs::write(e.dir.join("tickets.json"), Value::from(s.cards).to_string()).unwrap();
    e.app = App::open(&e.dir, s.owner).unwrap();
    // не настоящий буфер: на Windows в нём бывает картинка соседней проверки или человека
    e.app.use_pasted(|| ticketboard::clipboard::Pasted::Text);
    e.app.use_client(Some(Client::new(&e.url, "me", "p", Duration::from_secs(20))));
    e.app.use_export_options(Options { vanish_wait: Duration::ZERO, turn: Turn::private(), ..Options::default() });
    let clip = e.clip.clone();
    e.app.use_clipboard(move |text| {
        clip.borrow_mut().push(text.to_string());
        true
    });
    let seq = e.seq.clone();
    e.app.use_clipboard_sequence(move || seq.get());
    ready(&e, 1280, 720);
    e
}

pub fn ready(e: &Env, width: u32, height: u32) {
    e.app.use_palette_pause(Duration::ZERO);
    e.app.use_preview_delay(Duration::ZERO);
    e.app.window.show().unwrap();
    resize(e, width, height);
}

pub fn resize(e: &Env, width: u32, height: u32) {
    e.app.window.window().set_size(PhysicalSize::new(width, height));
    slint::platform::update_timers_and_animations();
}

pub fn press(e: &Env, text: impl Into<slint::SharedString>) {
    key(e.app.window.window(), text, false);
}

pub fn ctrl(e: &Env, text: impl Into<slint::SharedString>) {
    key(e.app.window.window(), text, true);
}

pub fn is_open(e: &Env) -> bool {
    e.app.window.get_palette_open()
}

pub fn line(e: &Env) -> String {
    e.app.window.get_palette_line().to_string()
}

/// `Ctrl+K` с доски.
#[track_caller]
pub fn open(e: &Env) {
    ctrl(e, "k");
    assert!(is_open(e), "Ctrl+K открывает быстрый поиск поверх доски");
}

/// Набрать по букве в то, что сейчас в фокусе.
pub fn type_in(e: &Env, text: &str) {
    for c in text.chars() {
        press(e, c.to_string());
    }
}

/// Заменить всю строку палитры вставкой: одна правка, как Ctrl+A, Ctrl+V у человека.
#[track_caller]
pub fn paste(e: &Env, text: &str) {
    ctrl(e, "a");
    set_clipboard(text);
    ctrl(e, "v");
    assert_eq!(line(e), text, "вставленное оказалось в строке быстрого поиска (фокус — в ней)");
}

pub fn rows(e: &Env) -> Vec<PaletteRow> {
    e.app.window.get_palette_rows().iter().collect()
}

/// Строки списка: «вид текст» (у заявки — «номер название»).
pub fn shape(e: &Env) -> Vec<String> {
    rows(e)
        .iter()
        .map(|r| {
            let text = if r.number.is_empty() { r.title.to_string() } else { format!("{} {}", r.number, r.title) };
            format!("{} {text}", r.kind)
        })
        .collect()
}

pub fn selected(e: &Env) -> i32 {
    e.app.window.get_palette().selected
}

/// Ответ сервера пришёл и разобран: заголовок «Интрасервис · N», бледных строк нет.
pub fn is_answered(e: &Env) -> bool {
    let r = rows(e);
    r.iter().any(|r| r.kind == 0 && r.title.starts_with("Интрасервис · ") && !r.title.contains("ищу")) && !r.iter().any(|r| r.stale)
}

#[track_caller]
pub fn answered(e: &Env) {
    e.wait("ответ Интрасервиса в списке", || is_answered(e));
}

pub fn layer(e: &Env) -> Vec<ElementHandle> {
    find(&e.app.window, "Быстрый поиск", Role::Search)
}
