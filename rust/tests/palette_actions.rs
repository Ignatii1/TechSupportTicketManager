//! Быстрый поиск поверх доски (1.4.0, Ctrl+K): `Enter` и действия, отказы, просмотр, размеры — пункты 10–12 и 14 списка
//! проверок (docs/HISTORY.md «1.4.0», карта 1.4.0-2). У C# этого нет; тексты отказов и итогов — те же, что у панели и окна поиска.

mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use chrono::TimeZone;
use common::window::{Jobs, set_clipboard};
use i_slint_backend_testing::ElementHandle;
use look::{Rect, Role, click, find, key, one, place, rect};
use serde_json::{Value, json};
use slint::platform::Key;
use slint::{ComponentHandle, Model, PhysicalSize};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::PaletteRow;
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;
use world::{Env, Opts, card_key, row, run};

const BUTTONS: [&str; 5] = [
    "Открыть в окне поиска (Enter)",
    "На доску (Ctrl+B)",
    "В базу знаний (Ctrl+E)",
    "Спросить базу знаний (Ctrl+Enter)",
    "В Интрасервисе (Ctrl+O)",
];
const ADDED: &str = "На доске, во «Входящих»";
const ALREADY: &str = "Уже на доске";
const ADD_READ_ONLY: &str = "Доска только для чтения (почему — в шапке доски): добавить на неё заявку нельзя";
const EXPORT_READ_ONLY: &str =
    "Доска только для чтения: выгрузка в файлы — только когда доска своя (пока её держит другая копия программы, ничего не пишется).";
const NO_NUMBER: &str = "у заявки нет номера";
const NO_API: &str = "API не настроен: трей → Настройки…";

// ---------- помощники ----------

/// Карточка доски: номер (и ключ) `n`, колонка, название и прочие поля `tickets.json`; без номера — `IntraserviceId` убран.
fn card(n: i32, status: &str, title: &str, extra: Value) -> Value {
    let mut c = json!({"Id": card_key(n), "Title": title, "Status": status, "IntraserviceId": n});
    for (k, v) in extra.as_object().expect("поля карточки — объект") {
        c[k] = v.clone();
    }
    c
}

fn numberless(n: i32, title: &str, extra: Value) -> Value {
    let mut c = card(n, "Inbox", title, extra);
    c.as_object_mut().unwrap().remove("IntraserviceId");
    c
}

struct Setup {
    cards: Vec<Value>,
    /// Номера заявок, которые сервер отдаёт списком.
    rows: Vec<i32>,
    owner: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { cards: Vec::new(), rows: vec![900, 901, 902], owner: true }
    }
}

/// Доска со своими карточками (`Env::new` кладёт только «Карточка N», поэтому программа открывается заново), окно показано,
/// паузы — ноль.
#[track_caller]
fn boot(name: &str, jobs: &Jobs, s: Setup) -> Env {
    let mut e = Env::new(name, jobs, Opts { rows: s.rows, owner: s.owner, ..Opts::default() });
    let _ = e.app.finder.hide();
    for c in &s.cards {
        if let Some(n) = c["IntraserviceId"].as_i64() {
            e.world.cards.lock().unwrap().push(row(n as i32));
        }
    }
    std::fs::write(e.dir.join("tickets.json"), Value::from(s.cards).to_string()).unwrap();
    e.app = App::open(&e.dir, s.owner).unwrap();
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

fn ready(e: &Env, width: u32, height: u32) {
    e.app.use_palette_pause(Duration::ZERO);
    e.app.use_preview_delay(Duration::ZERO);
    e.app.window.show().unwrap();
    resize(e, width, height);
}

fn resize(e: &Env, width: u32, height: u32) {
    e.app.window.window().set_size(PhysicalSize::new(width, height));
    slint::platform::update_timers_and_animations();
}

fn press(e: &Env, text: impl Into<slint::SharedString>) {
    key(e.app.window.window(), text, false);
}

fn ctrl(e: &Env, text: impl Into<slint::SharedString>) {
    key(e.app.window.window(), text, true);
}

fn is_open(e: &Env) -> bool {
    e.app.window.get_palette_open()
}

fn line(e: &Env) -> String {
    e.app.window.get_palette_line().to_string()
}

/// `Ctrl+K` с доски.
#[track_caller]
fn open(e: &Env) {
    ctrl(e, "k");
    assert!(is_open(e), "Ctrl+K открывает быстрый поиск поверх доски");
}

/// Заменить всю строку палитры вставкой: одна правка, как Ctrl+A, Ctrl+V у человека.
#[track_caller]
fn paste(e: &Env, text: &str) {
    ctrl(e, "a");
    set_clipboard(text);
    ctrl(e, "v");
    assert_eq!(line(e), text, "вставленное оказалось в строке быстрого поиска (фокус — в ней)");
}

fn rows(e: &Env) -> Vec<PaletteRow> {
    e.app.window.get_palette_rows().iter().collect()
}

fn selected(e: &Env) -> i32 {
    e.app.window.get_palette().selected
}

/// Ответ сервера пришёл и разобран: заголовок «Интрасервис · N», бледных строк нет.
fn is_answered(e: &Env) -> bool {
    let r = rows(e);
    r.iter().any(|r| r.kind == 0 && r.title.starts_with("Интрасервис · ") && !r.title.contains("ищу")) && !r.iter().any(|r| r.stale)
}

#[track_caller]
fn answered(e: &Env) {
    e.wait("ответ Интрасервиса в списке", || is_answered(e));
}

fn layer(e: &Env) -> Vec<ElementHandle> {
    find(&e.app.window, "Быстрый поиск", Role::Search)
}

fn plain(name: &str, jobs: &Jobs) -> Env {
    boot(name, jobs, Setup::default())
}

// ---------- 10. Enter ----------

/// Сервер отдаёт заявки 702185 и 702186; на доске — одна посторонняя карточка во «Входящих».
fn found_env(name: &str, jobs: &Jobs) -> Env {
    let cards = vec![card(905, "Inbox", "Другое дело", json!({}))];
    boot(name, jobs, Setup { cards, rows: vec![702185, 702186], ..Setup::default() })
}

/// Набрана строка «принтер», ответ пришёл, выбрана первая найденная.
#[track_caller]
fn searched(e: &Env) {
    open(e);
    paste(e, "принтер");
    answered(e);
    assert_eq!(selected(e), 1, "проверка сама: выбрана первая строка списка");
}

fn said(e: &Env) -> String {
    e.app.window.get_palette().said.to_string()
}

fn opened_urls(e: &Env) -> Rc<RefCell<Vec<String>>> {
    let urls = Rc::new(RefCell::new(Vec::new()));
    let u = urls.clone();
    e.app.use_opener(move |url| u.borrow_mut().push(url.to_string()));
    urls
}

#[track_caller]
fn card_is_shown(e: &Env, n: i32) {
    assert!(!is_open(e), "палитра закрыта");
    assert_eq!(e.app.window.get_selected_key(), card_key(n).as_str(), "карточка выбрана");
    assert!(e.app.window.get_panel_open(), "панель открыта");
    assert!(!e.app.finder.window().is_visible(), "окно поиска не открывалось");
}

#[track_caller]
fn finder_shows(e: &Env, number: i32) {
    e.wait("окно поиска показало заявку", || {
        !is_open(e) && e.app.finder.window().is_visible() && e.app.finder.get_preview_title().starts_with(&format!("#{number}"))
    });
    assert_eq!(e.app.finder.get_rows().row_count(), 1, "искали номер: в окне поиска одна эта заявка");
}

fn enter_on_a_board_card_shows_it_on_the_board(jobs: &Jobs) {
    for (i, (downs, want)) in [(0, 905), (1, 901)].into_iter().enumerate() {
        let cards = vec![card(901, "InProgress", "Принтер на складе", json!({})), card(905, "Inbox", "Принтер в бухгалтерии", json!({}))];
        let e = boot(&format!("a-enter-card-{i}"), jobs, Setup { cards, ..Setup::default() });
        searched(&e);
        for _ in 0..downs {
            press(&e, Key::DownArrow);
        }
        press(&e, Key::Return);
        card_is_shown(&e, want);
        press(&e, "n");
        assert!(e.app.capture.window().is_visible(), "доска слышит клавиши");
        let _ = e.app.capture.hide();
    }
}

fn enter_on_a_found_ticket_that_is_on_the_board_shows_the_card(jobs: &Jobs) {
    let cards = vec![card(903, "Waiting", "Сканер", json!({}))];
    let e = boot("a-enter-onboard", jobs, Setup { cards, rows: vec![900, 903], ..Setup::default() });
    searched(&e);
    press(&e, Key::DownArrow);
    assert_eq!(rows(&e)[selected(&e) as usize].number, "#903", "проверка сама");
    press(&e, Key::Return);
    card_is_shown(&e, 903);
}

fn enter_on_another_ticket_opens_it_in_the_search_window(jobs: &Jobs) {
    let e = found_env("a-enter-found", jobs);
    searched(&e);
    press(&e, Key::DownArrow);
    press(&e, Key::Return);
    finder_shows(&e, 702186);
    assert_eq!(e.column(0), ["Другое дело"], "на доску ничего не добавлено");
}

fn enter_on_the_last_row_searches_the_same_line_in_the_window(jobs: &Jobs) {
    let e = plain("a-enter-all", jobs);
    open(&e);
    paste(&e, "принтер исп: Петров");
    answered(&e);
    for _ in 0..10 {
        press(&e, Key::DownArrow);
    }
    assert_eq!(rows(&e)[selected(&e) as usize].kind, 3, "проверка сама: выбрана «Все результаты»");
    press(&e, Key::Return);
    let f = &e.app.finder;
    e.wait("окно поиска нашло", || {
        !is_open(&e) && f.window().is_visible() && !f.get_busy() && f.get_rows().row_count() == 3
    });
    assert_eq!(f.get_words(), "принтер", "та же строка: слова");
    assert_eq!(f.get_executor(), "Петров", "та же строка: условие");
}

fn enter_before_the_answer_searches_without_the_pause(jobs: &Jobs) {
    let e = plain("a-early", jobs);
    e.app.use_palette_pause(Duration::from_secs(30));
    open(&e);
    paste(&e, "принтер");
    assert_eq!(selected(&e), -1, "проверка сама: выбирать нечего");
    press(&e, Key::Return);
    answered(&e);
    assert!(is_open(&e), "палитра открыта, список показан");
    assert!(e.last_list().contains("search=принтер&"));
}

fn enter_before_the_answer_opens_a_typed_number_when_it_arrives(jobs: &Jobs) {
    let e = plain("a-early-number", jobs);
    e.world.cards.lock().unwrap().push(row(702185));
    e.app.use_palette_pause(Duration::from_secs(30));
    open(&e);
    paste(&e, "702185");
    e.fence();
    assert_eq!(e.count("/api/task/702185"), 0, "проверка сама: пауза не прошла");
    e.world.holds.lock().unwrap().push("/api/task/702185".into());
    press(&e, Key::Return);
    e.wait("заявка спрошена сразу", || e.count("/api/task/702185") > 0);
    assert!(!e.app.finder.window().is_visible(), "ждём ответа");
    e.world.holds.lock().unwrap().clear();
    finder_shows(&e, 702185);
}

// ---------- 11. действия ----------

#[track_caller]
fn adds_to_inbox(e: &Env, press_add: impl Fn(&Env)) {
    searched(e);
    press_add(e);
    assert_eq!(e.column(0), ["Заявка 702185", "Другое дело"], "новая карточка — верхняя во «Входящих»");
    assert!(is_open(e), "палитра остаётся");
    assert_eq!(said(e), ADDED);
    let place = rows(e).into_iter().find(|r| r.number == "#702185").map(|r| r.place.to_string());
    assert_eq!(place.as_deref(), Some("на доске"), "строка помечена");
    e.app.save_now();
    let saved = std::fs::read_to_string(e.dir.join("tickets.json")).unwrap();
    assert!(saved.contains("702185"), "карточка записана в tickets.json: {saved}");
}

fn ctrl_b_adds_the_ticket_to_inbox(jobs: &Jobs) {
    for (i, k) in ["b", "и"].into_iter().enumerate() {
        let e = found_env(&format!("a-add-{i}"), jobs);
        adds_to_inbox(&e, |e| ctrl(e, k));
        ctrl(&e, k);
        assert_eq!(said(&e), ALREADY, "второй раз");
        assert_eq!(e.column(0).len(), 2, "второй карточки нет");
    }
}

fn the_add_button_does_the_same(jobs: &Jobs) {
    let e = found_env("a-add-button", jobs);
    adds_to_inbox(&e, |e| click(e.app.window.window(), &e.app.window, "На доску (Ctrl+B)", Role::Button));
    assert_eq!(one(&e.app.window, "На доску (Ctrl+B)", Role::Button).accessible_enabled(), Some(false), "второй раз кнопка недоступна");
}

fn ctrl_b_on_a_board_card_says_it_is_there(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress", "Принтер", json!({}))];
    let e = boot("a-add-card", jobs, Setup { cards, ..Setup::default() });
    searched(&e);
    ctrl(&e, "b");
    assert_eq!(said(&e), ALREADY);
    assert_eq!((e.column(0).len(), e.column(1).len()), (0, 1), "доска не изменилась");
}

/// Ход команды, что виден сразу, и один запрос на два нажатия; `started` — текст хода.
#[track_caller]
fn one_run_for_two_presses(e: &Env, press_it: impl Fn(&Env), started: &str) {
    e.app.use_preview_delay(Duration::from_secs(30));
    searched(e);
    e.world.holds.lock().unwrap().push("/api/task/702185".into());
    press_it(e);
    assert_eq!(said(e), started, "ход сказан сразу");
    press_it(e);
    e.wait("команда дошла до сервера", || e.count("/api/task/702185") > 0);
    e.fence();
    assert_eq!(e.count("/api/task/702185"), 1, "второе нажатие, пока идёт, — ничего: {:?}", e.paths());
    e.world.holds.lock().unwrap().clear();
}

#[track_caller]
fn exports(e: &Env, press_it: impl Fn(&Env)) {
    one_run_for_two_presses(e, press_it, "выгружаю в базу знаний…");
    e.wait("выгружено", || said(e).starts_with("в базе знаний: "));
    assert!(said(e).contains("702185"), "сказан файл: {}", said(e));
    assert!(e.base_files().iter().any(|f| f.contains("702185")), "файл в базе: {:?}", e.base_files());
    assert!(is_open(e), "палитра остаётся");
}

fn ctrl_e_exports_to_the_knowledge_base(jobs: &Jobs) {
    for (i, k) in ["e", "у"].into_iter().enumerate() {
        exports(&found_env(&format!("a-export-{i}"), jobs), |e| ctrl(e, k));
    }
}

fn the_export_button_does_the_same(jobs: &Jobs) {
    exports(&found_env("a-export-button", jobs), |e| click(e.app.window.window(), &e.app.window, "В базу знаний (Ctrl+E)", Role::Button));
}

#[track_caller]
fn asks(e: &Env, press_it: impl Fn(&Env)) {
    one_run_for_two_presses(e, press_it, "готовлю запрос агенту…");
    e.wait("запрос готов", || said(e).starts_with("запрос агенту в буфере ("));
    assert!(said(e).ends_with("вставьте в сессию с базой знаний"), "{}", said(e));
    let clip = e.clip.borrow();
    assert_eq!(clip.len(), 1, "в буфере — один запрос");
    assert!(clip[0].contains("702185"), "{}", clip[0]);
    assert!(is_open(e), "палитра остаётся");
}

fn ctrl_enter_asks_the_knowledge_base(jobs: &Jobs) {
    asks(&found_env("a-ask", jobs), |e| ctrl(e, Key::Return));
}

fn the_ask_button_does_the_same(jobs: &Jobs) {
    asks(&found_env("a-ask-button", jobs), |e| {
        click(e.app.window.window(), &e.app.window, "Спросить базу знаний (Ctrl+Enter)", Role::Button)
    });
}

fn ctrl_o_gives_the_link_to_the_browser(jobs: &Jobs) {
    let e = found_env("a-browse", jobs);
    let urls = opened_urls(&e);
    searched(&e);
    let want = format!("{}Task/View/702185", e.url);
    ctrl(&e, "o");
    ctrl(&e, "щ");
    click(e.app.window.window(), &e.app.window, "В Интрасервисе (Ctrl+O)", Role::Button);
    assert_eq!(*urls.borrow(), [want.clone(), want.clone(), want], "клавиша, она же на русской раскладке, и кнопка");
}

fn ctrl_o_on_a_card_gives_the_cards_own_link(jobs: &Jobs) {
    let link = "http://example.test/Task/View/901";
    let cards = vec![card(901, "InProgress", "Принтер", json!({"Url": link}))];
    let e = boot("a-browse-card", jobs, Setup { cards, ..Setup::default() });
    let urls = opened_urls(&e);
    searched(&e);
    ctrl(&e, "o");
    assert_eq!(*urls.borrow(), [link.to_string()]);
}

fn the_buttons_follow_the_selected_row(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress", "Принтер", json!({}))];
    let e = boot("a-buttons", jobs, Setup { cards, rows: vec![702185], ..Setup::default() });
    searched(&e);
    assert_eq!(e.app.window.get_palette().open_label, "Открыть на доске", "карточка доски");
    for name in ["Открыть на доске (Enter)", "В базу знаний (Ctrl+E)", "Спросить базу знаний (Ctrl+Enter)", "В Интрасервисе (Ctrl+O)"]
    {
        assert_eq!(find(&e.app.window, name, Role::Button).len(), 1, "кнопка «{name}» у карточки");
    }
    press(&e, Key::DownArrow);
    assert_eq!(e.app.window.get_palette().open_label, "Открыть в окне поиска", "чужая заявка");
    for name in BUTTONS {
        assert_eq!(find(&e.app.window, name, Role::Button).len(), 1, "кнопка «{name}» у найденной");
    }
    click(e.app.window.window(), &e.app.window, "Открыть в окне поиска (Enter)", Role::Button);
    finder_shows(&e, 702185);
}

fn nothing_selected_has_nothing_to_do(jobs: &Jobs) {
    let e = found_env("a-none", jobs);
    let urls = opened_urls(&e);
    open(&e);
    assert_eq!(selected(&e), -1);
    assert_eq!(e.app.window.get_palette().open_label, "", "открывать нечего");
    for name in BUTTONS {
        assert!(find(&e.app.window, name, Role::Button).is_empty(), "кнопки «{name}» нет");
    }
    for k in ["b", "e", "o"] {
        ctrl(&e, k);
    }
    ctrl(&e, Key::Return);
    assert_eq!(e.column(0), ["Другое дело"]);
    assert!(urls.borrow().is_empty());
    assert!(e.clip.borrow().is_empty());
}

fn a_read_only_board_says_why_and_writes_nothing(jobs: &Jobs) {
    let e = boot("a-readonly", jobs, Setup { rows: vec![702185], owner: false, ..Setup::default() });
    let before = std::fs::read_to_string(e.dir.join("tickets.json")).unwrap();
    searched(&e);
    ctrl(&e, "b");
    assert_eq!(said(&e), ADD_READ_ONLY);
    assert!(e.column(0).is_empty(), "на доску не добавлено");
    ctrl(&e, "e");
    assert_eq!(said(&e), EXPORT_READ_ONLY);
    e.app.save_now();
    assert_eq!(std::fs::read_to_string(e.dir.join("tickets.json")).unwrap(), before, "tickets.json не тронут");
    assert!(e.base_files().is_empty(), "в базу ничего не записано: {:?}", e.base_files());
}

fn a_card_without_a_number_refuses(jobs: &Jobs) {
    let cards = vec![numberless(7, "Позвонить про принтер", json!({}))];
    let e = boot("a-nonumber", jobs, Setup { cards, rows: vec![], ..Setup::default() });
    let urls = opened_urls(&e);
    searched(&e);
    ctrl(&e, "e");
    assert_eq!(said(&e), NO_NUMBER, "в базу");
    ctrl(&e, Key::Return);
    assert_eq!(said(&e), NO_NUMBER, "спросить");
    ctrl(&e, "o");
    assert!(urls.borrow().is_empty(), "ссылки нет — открывать нечего");
    assert!(e.clip.borrow().is_empty());
    assert!(e.base_files().is_empty());
}

fn without_the_api_the_commands_say_so(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress", "Принтер", json!({}))];
    let e = boot("a-noapi", jobs, Setup { cards, ..Setup::default() });
    e.app.use_client(None);
    open(&e);
    paste(&e, "принтер");
    assert_eq!(selected(&e), 1, "проверка сама: карточка выбрана");
    ctrl(&e, "e");
    assert_eq!(said(&e), NO_API);
    ctrl(&e, Key::Return);
    assert_eq!(said(&e), NO_API);
}

// ---------- 12. просмотр ----------

/// История заявки: сверху — смена статуса без текста, под ней — два комментария.
fn two_comments(e: &Env, n: i32) {
    let life = json!({"TaskLifetimes": [
        {"Date": "2026-10-03T09:00:00", "EditorId": 3, "Editor": "Кузнецова Ольга", "StatusId": 38},
        {"Date": "2026-10-02T14:07:07", "EditorId": 2, "Editor": "Сидорова Мария", "Comments": "Свяжусь с поставщиком.", "IsPublic": true},
        {"Date": "2026-10-01T10:00:00", "EditorId": 1, "Editor": "Иванов Иван", "Comments": "Старый комментарий.", "StatusId": 31}],
        "Statuses": [{"Id": 31, "Name": "Открыта"}, {"Id": 38, "Name": "Ожидание"}],
        "Paginator": {"Count": 3, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(n, life.to_string());
}

#[track_caller]
fn newest_comment_is_shown(e: &Env, n: i32) {
    e.wait("просмотр прочитан", || !e.app.window.get_palette().note.is_empty());
    let p = e.app.window.get_palette();
    assert_eq!(p.description, format!("Описание заявки {n}."), "описание с сервера");
    assert_eq!(p.note, "Свяжусь с поставщиком.", "новейший комментарий с текстом");
    assert_eq!(p.note_head, "Последний комментарий · Сидорова Мария · 02.10.2026 14:07");
    assert_eq!(p.failed, "");
}

fn a_board_card_shows_its_own_at_once(jobs: &Jobs) {
    let cards = vec![
        card(
            901,
            "InProgress",
            "Принтер",
            json!({"Service": "Печать", "CreatorCompany": "Склад 2", "ExternalStatus": "Открыта", "Description": "Описание с карточки."}),
        ),
        card(905, "Inbox", "Принтер пустой", json!({})),
    ];
    let e = boot("v-card", jobs, Setup { cards, ..Setup::default() });
    e.app.use_preview_delay(Duration::from_secs(30));
    open(&e);
    paste(&e, "принтер");
    assert_eq!(e.app.window.get_palette().meta, "Входящие", "пустых частей нет");
    press(&e, Key::DownArrow);
    let p = e.app.window.get_palette();
    assert_eq!(p.meta, "В работе · Печать · Склад 2 · Открыта");
    assert_eq!(p.description, "Описание с карточки.", "описание — сразу, до чтения");
}

fn a_board_card_reads_the_description_and_the_newest_comment(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress", "Принтер", json!({"Description": "Описание с карточки."}))];
    let e = boot("v-card-read", jobs, Setup { cards, ..Setup::default() });
    two_comments(&e, 901);
    open(&e);
    paste(&e, "принтер");
    newest_comment_is_shown(&e, 901);
}

fn a_found_ticket_shows_what_the_search_window_shows(jobs: &Jobs) {
    let e = Env::new("v-found", jobs, Opts { rows: vec![702185], ..Opts::default() });
    two_comments(&e, 702185); // до первого чтения: просмотр у окна поиска и быстрого поиска — из одной памяти
    e.listed("принтер", 1);
    e.app.finder.invoke_select(0);
    let meta = e.app.finder.get_preview_meta().to_string();
    assert!(meta.contains("автор: Петрова Анна"), "проверка сама: {meta}");
    let _ = e.app.finder.hide();
    ready(&e, 1280, 720);
    searched(&e);
    e.wait("просмотр прочитан", || !e.app.window.get_palette().note.is_empty());
    assert_eq!(e.app.window.get_palette().meta, meta);
    newest_comment_is_shown(&e, 702185);
}

fn a_ticket_that_cannot_be_read_says_why(jobs: &Jobs) {
    let e = found_env("v-failed", jobs);
    e.world.errors.lock().unwrap().insert(702185, 500);
    searched(&e);
    e.wait("ошибка чтения", || !e.app.window.get_palette().failed.is_empty());
    let failed = e.app.window.get_palette().failed.to_string();
    assert!(failed.starts_with("Не удалось прочитать заявку:\n"), "{failed}");
    assert!(failed.contains("500"), "с причиной: {failed}");
}

fn a_card_without_a_number_shows_its_newest_note_and_asks_nothing(jobs: &Jobs) {
    let at = |d: u32, h: u32, m: u32| chrono::Local.with_ymd_and_hms(2026, 10, d, h, m, 0).unwrap().to_rfc3339();
    let notes = json!([
        {"Id": card_key(71), "CreatedAt": at(1, 10, 30), "Text": "новая заметка"},
        {"Id": card_key(72), "CreatedAt": at(1, 9, 0), "Text": "старая заметка"}
    ]);
    let cards = vec![numberless(7, "Позвонить про принтер", json!({"Description": "Спросить про картридж.", "Notes": notes}))];
    let e = boot("v-numberless", jobs, Setup { cards, rows: vec![], ..Setup::default() });
    searched(&e);
    let p = e.app.window.get_palette();
    assert_eq!(p.description, "Спросить про картридж.");
    assert_eq!(p.note, "новая заметка", "новейшая по дате");
    assert_eq!(p.note_head, "Последняя заметка · 01.10.2026 10:30");
    e.fence();
    assert_eq!((e.count("/api/task/"), e.count("/api/tasklifetime")), (0, 0), "запросов о ней нет: {:?}", e.paths());
}

// ---------- 14. размеры ----------

fn inside(inner: &Rect, outer: &Rect) -> bool {
    inner.x >= outer.x - 0.5 && inner.y >= outer.y - 0.5 && inner.right() <= outer.right() + 0.5 && inner.bottom() <= outer.bottom() + 0.5
}

#[track_caller]
fn fits(e: &Env, width: u32, height: u32, buttons: &[&str], at: &str) {
    let window = Rect { x: 0.0, y: 0.0, w: width as f32, h: height as f32 };
    let l = layer(e);
    assert_eq!(l.len(), 1, "{at}: слой на экране");
    let l = rect(&l[0]);
    assert!(inside(&l, &window), "{at}: слой в окне: {l:?}");
    let field = place(&e.app.window, "Слова, номер или условия", Role::TextInput);
    assert!(inside(&field, &l), "{at}: строка в слое: {field:?}");
    let all: Vec<(&str, Rect)> = buttons.iter().map(|n| (*n, place(&e.app.window, n, Role::Button))).collect();
    for (i, (name, r)) in all.iter().enumerate() {
        assert!(inside(r, &l) && inside(r, &window), "{at}: «{name}» внутри слоя: {r:?} в {l:?}");
        for (other, o) in &all[i + 1..] {
            assert!(!r.overlaps(o), "{at}: «{name}» {r:?} налез на «{other}» {o:?}");
        }
    }
}

fn the_palette_fits_every_window_size(jobs: &Jobs) {
    let cards = (1..=8).map(|i| card(800 + i, "Inbox", &format!("Принтер {i}"), json!({"Description": "длинно ".repeat(300)}))).collect();
    let e = boot("s-palette", jobs, Setup { cards, rows: (900..912).collect(), ..Setup::default() });
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    for (width, height) in [(960, 480), (1280, 720), (1900, 1000)] {
        resize(&e, width, height);
        let card_buttons =
            ["Открыть на доске (Enter)", "В базу знаний (Ctrl+E)", "Спросить базу знаний (Ctrl+Enter)", "В Интрасервисе (Ctrl+O)"];
        for _ in 0..20 {
            press(&e, Key::PageUp);
        }
        fits(&e, width, height, &card_buttons, &format!("{width}×{height}, карточка"));
        for _ in 0..6 {
            press(&e, Key::DownArrow);
        }
        assert_eq!(rows(&e)[selected(&e) as usize].number, "#900", "проверка сама: выбрана найденная");
        fits(&e, width, height, &BUTTONS, &format!("{width}×{height}, найденная"));
    }
}

fn the_toolbar_fits_with_the_new_button(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress", "Принтер", json!({}))];
    let e = boot("s-toolbar", jobs, Setup { cards, ..Setup::default() });
    let toolbar = [
        ("Найти везде (Ctrl+K)", Role::Button),
        ("Новая заявка", Role::Button),
        ("Поиск заявок", Role::Button),
        ("Импорт моих заявок", Role::Button),
        ("Обновить статусы (F5)", Role::Button),
        ("Настройки", Role::Button),
        ("Поиск по доске", Role::TextInput),
        ("Приоритет на доске", Role::Combobox),
    ];
    resize(&e, 1900, 1000);
    let wide: Vec<f32> = toolbar.iter().map(|(n, r)| place(&e.app.window, n, *r).w).collect();
    for width in [960u32, 1100, 1280, 1900] {
        resize(&e, width, 720);
        for panel in [false, true] {
            e.app.window.invoke_select(if panel { card_key(901).as_str().into() } else { "".into() });
            e.app.window.set_panel_open(panel);
            slint::platform::update_timers_and_animations();
            let at = format!("окно {width}, панель {}", if panel { "открыта" } else { "закрыта" });
            let nav = place(&e.app.window, "Панель кнопок", Role::Navigation);
            let all: Vec<(&str, Rect)> = toolbar.iter().map(|(n, r)| (*n, place(&e.app.window, n, *r))).collect();
            for (i, (name, r)) in all.iter().enumerate() {
                assert!(inside(r, &nav), "{at}: «{name}» вне панели кнопок: {r:?}");
                assert!((r.w - wide[i]).abs() <= 0.5 || *name == "Поиск по доске", "{at}: «{name}» сжата: {} вместо {}", r.w, wide[i]);
                for (other, o) in &all[i + 1..] {
                    assert!(!r.overlaps(o), "{at}: «{name}» {r:?} налез на «{other}» {o:?}");
                }
            }
        }
    }
}

#[test]
fn palette_actions() {
    run(&[
        ("10: Enter на карточке доски", enter_on_a_board_card_shows_it_on_the_board),
        ("10: Enter на найденной, что на доске", enter_on_a_found_ticket_that_is_on_the_board_shows_the_card),
        ("10: Enter на чужой — окно поиска", enter_on_another_ticket_opens_it_in_the_search_window),
        ("10: Enter на «Все результаты»", enter_on_the_last_row_searches_the_same_line_in_the_window),
        ("10: Enter раньше ответа — поиск сразу", enter_before_the_answer_searches_without_the_pause),
        ("10: Enter раньше ответа — номер откроется", enter_before_the_answer_opens_a_typed_number_when_it_arrives),
        ("11: Ctrl+B и Ctrl+И", ctrl_b_adds_the_ticket_to_inbox),
        ("11: кнопка «На доску»", the_add_button_does_the_same),
        ("11: Ctrl+B на карточке доски", ctrl_b_on_a_board_card_says_it_is_there),
        ("11: Ctrl+E и Ctrl+У", ctrl_e_exports_to_the_knowledge_base),
        ("11: кнопка «В базу знаний»", the_export_button_does_the_same),
        ("11: Ctrl+Enter", ctrl_enter_asks_the_knowledge_base),
        ("11: кнопка «Спросить»", the_ask_button_does_the_same),
        ("11: Ctrl+O и Ctrl+Щ", ctrl_o_gives_the_link_to_the_browser),
        ("11: ссылка карточки", ctrl_o_on_a_card_gives_the_cards_own_link),
        ("11: кнопки по выбранной", the_buttons_follow_the_selected_row),
        ("11: ничего не выбрано", nothing_selected_has_nothing_to_do),
        ("11: доска только для чтения", a_read_only_board_says_why_and_writes_nothing),
        ("11: без номера", a_card_without_a_number_refuses),
        ("11: без API", without_the_api_the_commands_say_so),
        ("12: карточка — своё сразу", a_board_card_shows_its_own_at_once),
        ("12: карточка — прочитанное", a_board_card_reads_the_description_and_the_newest_comment),
        ("12: найденная — как в окне поиска", a_found_ticket_shows_what_the_search_window_shows),
        ("12: не прочиталась", a_ticket_that_cannot_be_read_says_why),
        ("12: без номера — своя заметка", a_card_without_a_number_shows_its_newest_note_and_asks_nothing),
        ("14: палитра в окне", the_palette_fits_every_window_size),
        ("14: панель кнопок", the_toolbar_fits_with_the_new_button),
    ]);
}
