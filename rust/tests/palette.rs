//! Быстрый поиск поверх доски (1.4.0, Ctrl+K): открыть и закрыть, список, выбор, `Tab`, смена учётной записи — пункты 4–9,
//! 13 и 15 списка проверок (docs/HISTORY.md «1.4.0», карта 1.4.0-2). У C# этого нет.

mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, posted, set_clipboard, wait_posted};
use common::{Reply, serve_paths};
use i_slint_backend_testing::ElementHandle;
use look::{Role, click, click_at, find, input_asking, key};
use serde_json::{Value, json};
use slint::platform::Key;
use slint::{ComponentHandle, Model, PhysicalSize};
use std::time::{Duration, Instant};
use ticketboard::PaletteRow;
use ticketboard::app::App;
use ticketboard::export::run::{Options, Turn};
use ticketboard::intraservice::Client;
use world::{Env, Opts, card_key, row, run};

const SHORT: &str = "2 На доске нет; в Интрасервисе ищу от трёх букв";
const ALL_RESULTS: &str = "3 Все результаты — в окне поиска";

/// Две карточки со словом «принтер» (905 — во «Входящих», 901 — «В работе») и одна без него; сервер отдаёт 900, 901, 902.
fn printers(name: &str, jobs: &Jobs) -> Env {
    let cards = vec![
        card(901, "InProgress", "Принтер на складе", json!({})),
        card(905, "Inbox", "Принтер в бухгалтерии", json!({})),
        card(906, "Waiting", "Сканер не сканирует", json!({})),
    ];
    boot(name, jobs, Setup { cards, ..Setup::default() })
}

fn plain(name: &str, jobs: &Jobs) -> Env {
    boot(name, jobs, Setup::default())
}

fn closed_board_hears_keys(e: &Env, how: &str) {
    assert!(!is_open(e), "{how}: палитра закрыта");
    assert!(layer(e).is_empty(), "{how}: слоя «Быстрый поиск» нет");
    press(e, "n");
    assert!(e.app.capture.window().is_visible(), "{how}: доска снова слышит клавиши — «n» открывает быстрое добавление");
    let _ = e.app.capture.hide();
}

/// Щелчок в пустое место окна, мимо палитры.
fn click_aside(e: &Env) {
    click_at(e.app.window.window(), 4.0, 716.0);
}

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

/// Набрать по букве в то, что сейчас в фокусе.
fn type_in(e: &Env, text: &str) {
    for c in text.chars() {
        press(e, c.to_string());
    }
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

/// Строки списка: «вид текст» (у заявки — «номер название»).
fn shape(e: &Env) -> Vec<String> {
    rows(e)
        .iter()
        .map(|r| {
            let text = if r.number.is_empty() { r.title.to_string() } else { format!("{} {}", r.number, r.title) };
            format!("{} {text}", r.kind)
        })
        .collect()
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

// ---------- 4. открыть и закрыть ----------

fn ctrl_k_and_ctrl_el_open_with_the_line_focused(jobs: &Jobs) {
    for (i, k) in ["k", "л", "K", "Л"].into_iter().enumerate() {
        let e = plain(&format!("p-open-{i}"), jobs);
        assert!(!is_open(&e), "сначала закрыта");
        ctrl(&e, k);
        assert!(is_open(&e), "Ctrl+{k} открывает быстрый поиск");
        assert_eq!(layer(&e).len(), 1, "слой «Быстрый поиск» на экране");
        type_in(&e, "ы");
        assert_eq!(line(&e), "ы", "строка в фокусе сразу: буква — в ней");
        let field = find(&e.app.window, "Слова, номер или условия", Role::TextInput);
        assert_eq!(field.len(), 1, "поле «Слова, номер или условия»");
        assert_eq!(field[0].accessible_value().unwrap_or_default(), "ы", "и видна в поле");
    }
}

fn ctrl_k_works_from_a_field_of_the_board(jobs: &Jobs) {
    let e = plain("p-field", jobs);
    let (x, y) = input_asking(&e.app.window, "Номер или название").centre();
    click_at(e.app.window.window(), x, y);
    type_in(&e, "аб");
    assert_eq!(e.app.window.get_search_text(), "аб", "проверка сама: курсор в поиске по доске");
    open(&e);
    type_in(&e, "где");
    assert_eq!(line(&e), "где", "набранное — в палитру");
    assert_eq!(e.app.window.get_search_text(), "аб", "а не в поле доски");
}

fn the_toolbar_button_opens_it(jobs: &Jobs) {
    let e = plain("p-button", jobs);
    click(e.app.window.window(), &e.app.window, "Найти везде (Ctrl+K)", Role::Button);
    assert!(is_open(&e), "кнопка «Найти везде» открывает палитру");
    type_in(&e, "ф");
    assert_eq!(line(&e), "ф", "и фокус в строке");
}

fn under_a_question_ctrl_k_does_nothing(jobs: &Jobs) {
    let e = printers("p-dialog", jobs);
    e.app.window.invoke_select(card_key(901).as_str().into());
    e.app.window.invoke_delete_card();
    assert!(e.app.window.get_dialog_open(), "проверка сама: вопрос задан");
    ctrl(&e, "k");
    ctrl(&e, "л");
    assert!(!is_open(&e), "под вопросом Ctrl+K не открывает");
    // проверка сама: без вопроса открывает
    press(&e, Key::Escape);
    open(&e);
}

fn esc_closes_and_the_board_hears_keys(jobs: &Jobs) {
    let e = plain("p-esc", jobs);
    open(&e);
    press(&e, Key::Escape);
    closed_board_hears_keys(&e, "Esc");
}

fn ctrl_k_closes_and_the_board_hears_keys(jobs: &Jobs) {
    for (i, k) in ["k", "л"].into_iter().enumerate() {
        let e = plain(&format!("p-again-{i}"), jobs);
        open(&e);
        ctrl(&e, k);
        closed_board_hears_keys(&e, &format!("Ctrl+{k} второй раз"));
    }
}

fn a_click_aside_closes_and_a_click_inside_does_not(jobs: &Jobs) {
    let e = plain("p-aside", jobs);
    open(&e);
    click(e.app.window.window(), &e.app.window, "Слова, номер или условия", Role::TextInput);
    assert!(is_open(&e), "щелчок по строке палитру не закрывает");
    click_aside(&e);
    closed_board_hears_keys(&e, "щелчок мимо");
}

fn board_keys_and_ctrl_f_do_nothing_while_open(jobs: &Jobs) {
    let e = printers("p-keys", jobs);
    e.app.window.invoke_select(card_key(901).as_str().into());
    open(&e);
    ctrl(&e, "f");
    ctrl(&e, "n");
    ctrl(&e, Key::Delete);
    type_in(&e, "n/");
    assert!(!e.app.capture.window().is_visible(), "«n» и Ctrl+N не открывают быстрое добавление");
    assert_eq!(e.app.window.get_search_text(), "", "Ctrl+F и «/» не уводят в поиск по доске");
    assert!(!e.app.window.get_dialog_open(), "Ctrl+Delete не спрашивает об удалении карточки");
    assert_eq!(line(&e), "n/", "буквы — в строке палитры");
    assert!(is_open(&e));
}

fn a_question_over_the_palette_takes_the_keys_and_gives_them_back(jobs: &Jobs) {
    let e = printers("p-over", jobs);
    e.app.window.invoke_select(card_key(901).as_str().into());
    open(&e);
    type_in(&e, "аб");
    e.app.window.invoke_delete_card();
    slint::platform::update_timers_and_animations();
    assert!(e.app.window.get_dialog_open(), "проверка сама: вопрос задан");
    type_in(&e, "щ");
    ctrl(&e, "k");
    assert_eq!(line(&e), "аб", "под вопросом в строку не печатается");
    assert!(is_open(&e), "и Ctrl+K не закрывает палитру");
    press(&e, Key::Escape);
    assert!(!e.app.window.get_dialog_open(), "Esc отвечает на вопрос");
    assert!(is_open(&e), "а палитра остаётся");
    type_in(&e, "в");
    assert_eq!(line(&e), "абв", "клавиши вернулись в строку");
}

fn closing_keeps_the_line_and_rows_and_reopening_selects_it_without_asking(jobs: &Jobs) {
    for (i, how) in ["esc", "ctrl-k", "click"].into_iter().enumerate() {
        let e = printers(&format!("p-keep-{i}"), jobs);
        open(&e);
        paste(&e, "принтер");
        answered(&e);
        let (kept, title) = (shape(&e), e.app.window.get_palette().title);
        let asked = e.lists().len();
        match how {
            "esc" => press(&e, Key::Escape),
            "ctrl-k" => ctrl(&e, "k"),
            _ => click_aside(&e),
        }
        assert!(!is_open(&e), "{how}: закрыта");
        assert_eq!(line(&e), "принтер", "{how}: строка осталась");
        assert_eq!(shape(&e), kept, "{how}: список остался");
        assert_eq!(e.app.window.get_palette().title, title, "{how}: и просмотр");
        open(&e);
        assert_eq!(shape(&e), kept, "{how}: тот же список снова");
        type_in(&e, "с");
        assert_eq!(line(&e), "с", "{how}: вся строка была выделена — буква её заменила");
        // снова открыли и ничего не спросили: следующий запрос — только про новую строку
        paste(&e, "сканер");
        e.wait("запрос по новой строке", || e.lists().iter().any(|p| p.contains("search=сканер&")));
        e.fence();
        assert_eq!(e.lists().len(), asked + 1, "{how}: повторного запроса при открытии не было: {:?}", e.lists());
    }
}

// ---------- 5. доска — сразу, без запроса ----------

fn board_cards_come_at_once_before_the_server(jobs: &Jobs) {
    let e = printers("p-board", jobs);
    e.app.use_palette_pause(Duration::from_secs(30));
    open(&e);
    type_in(&e, "принтер");
    let r = rows(&e);
    assert_eq!(
        shape(&e)[..3],
        ["0 На доске · 2", "1 #905 Принтер в бухгалтерии", "1 #901 Принтер на складе"],
        "карточки — сразу, по колонкам"
    );
    assert_eq!((r[1].place.as_str(), r[2].place.as_str()), ("Входящие", "В работе"), "справа — колонка карточки");
    assert_eq!(selected(&e), 1, "выбрана первая");
    e.fence();
    assert!(e.lists().is_empty(), "сервер ещё не спрошен: {:?}", e.lists());
}

fn every_word_must_be_in_the_card_and_conditions_do_not_apply_to_cards(jobs: &Jobs) {
    let e = printers("p-words", jobs);
    e.app.use_palette_pause(Duration::from_secs(30));
    open(&e);
    paste(&e, "принтер складе");
    assert_eq!(shape(&e)[..2], ["0 На доске · 1", "1 #901 Принтер на складе"], "все слова строки");
    paste(&e, "принтер исп: Петров");
    assert_eq!(shape(&e)[0], "0 На доске · 2", "условия карточек не касаются");
}

fn six_board_rows_and_a_note_about_the_rest(jobs: &Jobs) {
    let cards = |n: i32| (1..=n).map(|i| card(800 + i, "Inbox", &format!("Пресс {i}"), json!({}))).collect::<Vec<_>>();
    let six: Vec<String> = (1..=6).map(|i| format!("1 #{} Пресс {i}", 800 + i)).collect();

    let e = boot("p-six", jobs, Setup { cards: cards(6), ..Setup::default() });
    open(&e);
    paste(&e, "пр");
    let mut want = vec!["0 На доске · 6".to_string()];
    want.extend(six.clone());
    assert_eq!(shape(&e), want, "шесть карточек — без приписки, и заголовка Интрасервиса нет: букв меньше трёх");

    let mut many = cards(7);
    // и давно выполненная, спрятанная с доски, — тоже в счёте
    many.push(card(899, "Done", "Пресс старый", json!({"CompletedAt": "2020-01-01T10:00:00+03:00"})));
    let e = boot("p-eight", jobs, Setup { cards: many, ..Setup::default() });
    open(&e);
    paste(&e, "пр");
    let mut want = vec!["0 На доске · 8".to_string()];
    want.extend(six);
    want.push("2 ещё 2 — уточните слова".into());
    assert_eq!(shape(&e), want, "показаны первые шесть, сколько всего — в заголовке");
}

fn one_or_two_letters_do_not_ask_the_server(jobs: &Jobs) {
    let e = printers("p-short", jobs);
    open(&e);
    paste(&e, "ка");
    assert_eq!(shape(&e), ["0 На доске · 1", "1 #906 Сканер не сканирует"], "есть карточка — только доска");
    paste(&e, "ъ");
    assert_eq!(shape(&e), [SHORT], "одна буква и ни одной карточки");
    assert_eq!(selected(&e), -1, "выбирать нечего");
    paste(&e, "ъъ");
    assert_eq!(shape(&e), [SHORT], "две буквы — то же");
    paste(&e, "ъъъ");
    e.wait("с третьей буквы — запрос", || !e.lists().is_empty());
    answered(&e);
    e.fence();
    assert_eq!(e.lists().len(), 1, "за одну и две буквы запросов не было: {:?}", e.lists());
}

fn an_empty_line_has_no_rows(jobs: &Jobs) {
    let e = printers("p-empty", jobs);
    open(&e);
    assert_eq!(shape(&e), Vec::<String>::new(), "пустая строка — пустой список");
    paste(&e, "принтер");
    answered(&e);
    assert!(!rows(&e).is_empty());
    ctrl(&e, "a");
    press(&e, Key::Backspace);
    assert_eq!(line(&e), "");
    assert_eq!(shape(&e), Vec::<String>::new(), "стёрли строку — строк нет");
    assert_eq!(selected(&e), -1);
    assert_eq!(e.app.window.get_palette_chips().row_count(), 0, "и фишек нет");
}

// ---------- 6. один запрос на серию букв; фишки; непонятое ----------

fn one_request_for_a_burst_of_letters(jobs: &Jobs) {
    let e = plain("p-burst", jobs);
    e.app.use_palette_pause(Duration::from_secs(1));
    open(&e);
    type_in(&e, "принтер");
    answered(&e);
    e.fence();
    assert_eq!(e.lists().len(), 1, "семь букв — один запрос: {:?}", e.lists());
    assert!(e.last_list().contains("search=принтер&"), "со всей строкой: {}", e.last_list());
}

fn the_default_pause_is_about_400_ms(jobs: &Jobs) {
    let mut e = plain("p-pause", jobs);
    // паузу по умолчанию видно только у программы, которой свой срок не задавали
    e.app = App::open(&e.dir, true).unwrap();
    e.app.use_client(Some(Client::new(&e.url, "me", "p", Duration::from_secs(20))));
    e.app.window.show().unwrap();
    resize(&e, 1280, 720);
    open(&e);
    let from = Instant::now();
    paste(&e, "принтер");
    e.wait("запрос дошёл", || !e.lists().is_empty());
    assert!(from.elapsed() >= Duration::from_millis(380), "сервер спрошен после паузы, а не сразу: {:?}", from.elapsed());
}

fn the_header_says_searching_and_old_rows_stay_pale(jobs: &Jobs) {
    let e = plain("p-searching", jobs);
    open(&e);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    paste(&e, "принтер");
    e.wait("запрос дошёл", || e.lists().len() == 1);
    e.wait("«ищу…»", || shape(&e).first().is_some_and(|h| h == "0 Интрасервис · ищу…"));
    assert!(rows(&e).iter().all(|r| r.kind != 1), "найденных ещё нет: {:?}", shape(&e));
    e.world.holds.lock().unwrap().clear();
    answered(&e);
    assert_eq!(shape(&e), ["0 Интрасервис · 3", "1 #900 Заявка 900", "1 #901 Заявка 901", "1 #902 Заявка 902", ALL_RESULTS]);
    assert_eq!(selected(&e), 1);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    type_in(&e, "ы");
    e.wait("запрос дошёл", || e.lists().len() == 2);
    e.wait("прежние строки бледны под «ищу…»", || {
        let r = rows(&e);
        r.first().is_some_and(|h| h.title == "Интрасервис · ищу…")
            && r.iter().filter(|r| r.kind == 1).count() == 3
            && r.iter().filter(|r| r.kind == 1).all(|r| r.stale)
    });
    assert_eq!(selected(&e), -1, "бледные сами не выбираются: Enter не откроет чужую");
    e.world.holds.lock().unwrap().clear();
    answered(&e);
    assert_eq!(selected(&e), 1, "ответ пришёл — выбрана первая");
}

fn board_rows_stay_selected_while_found_are_stale(jobs: &Jobs) {
    let e = printers("p-stale-board", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    paste(&e, "принтер складе");
    e.wait("запрос дошёл", || e.lists().len() == 2);
    assert_eq!(selected(&e), 1, "карточка доски выбрана сразу, пока найденные бледны");
    assert_eq!(rows(&e)[1].title, "Принтер на складе");
}

fn words_and_conditions_go_to_the_server_and_show_as_chips(jobs: &Jobs) {
    let e = plain("p-chips", jobs);
    open(&e);
    paste(&e, "принтер статус: открытые исп: Петров");
    answered(&e);
    let q = e.last_list();
    assert!(q.contains("search=принтер&"), "слова — в поиск: {q}");
    assert!(q.contains("ExecutorIds=55&"), "исполнитель — из справочника людей: {q}");
    assert!(q.contains("StatusIds="), "статус — в запросе: {q}");
    let chips: Vec<String> = e.app.window.get_palette_chips().iter().map(|c| c.to_string()).collect();
    assert_eq!(chips, ["Исполнитель: Петров", "Статус: открытые"], "условия — фишками");
}

fn conditions_alone_are_searched(jobs: &Jobs) {
    let e = plain("p-only-cond", jobs);
    open(&e);
    paste(&e, "исп: Петров");
    answered(&e);
    assert!(e.last_list().contains("ExecutorIds=55&"), "{}", e.last_list());
    assert!(!e.last_list().contains("search="), "слов нет: {}", e.last_list());
}

fn a_condition_waits_for_its_list(jobs: &Jobs) {
    let e = plain("p-waits", jobs);
    e.world.holds.lock().unwrap().push("/api/service?".into());
    let before = e.count("/api/service?");
    open(&e);
    paste(&e, "сервис: Печать");
    e.wait("справочник сервисов спрошен", || e.count("/api/service?") > before);
    e.fence();
    assert!(e.lists().is_empty(), "без справочника не ищет: {:?}", e.lists());
    e.world.holds.lock().unwrap().clear();
    e.wait("пришёл справочник — запрос ушёл", || !e.lists().is_empty());
    assert!(e.last_list().contains("ServiceIds=900&"), "{}", e.last_list());
}

fn an_unclear_condition_says_so_and_asks_nothing(jobs: &Jobs) {
    let e = printers("p-unclear", jobs);
    open(&e);
    paste(&e, "сканер статус: такогонет");
    e.wait("объяснение", || shape(&e).iter().any(|r| r.starts_with("2 ") && r.contains("такогонет")));
    let s = shape(&e);
    assert_eq!(s[..3], ["0 На доске · 1", "1 #906 Сканер не сканирует", "0 Интрасервис"], "доска остаётся: {s:?}");
    assert_eq!(s.len(), 4, "под «Интрасервис» — только объяснение: {s:?}");
    e.fence();
    assert!(e.lists().is_empty(), "запроса нет: {:?}", e.lists());
}

fn a_server_error_is_shown_in_the_group(jobs: &Jobs) {
    let e = plain("p-error", jobs);
    let (url, _) = serve_paths(|_| Reply::new(500, "text/plain", ""));
    e.app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(20))));
    open(&e);
    paste(&e, "принтер");
    e.wait("ошибка в списке", || shape(&e).iter().any(|r| r.starts_with("2 ") && r.contains("500")));
    assert_eq!(shape(&e)[0], "0 Интрасервис", "заголовок без числа: {:?}", shape(&e));
    assert!(rows(&e).iter().all(|r| r.kind != 1));
}

fn nothing_found_says_so_without_the_last_row(jobs: &Jobs) {
    let e = boot("p-nothing", jobs, Setup { rows: vec![], ..Setup::default() });
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    assert_eq!(shape(&e), ["0 Интрасервис · 0", "2 Ничего не найдено"]);
    assert_eq!(selected(&e), -1);
}

fn the_count_at_the_server_ceiling_has_a_plus(jobs: &Jobs) {
    let e = plain("p-ceiling", jobs);
    *e.world.total.lock().unwrap() = Some(1000);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    let thousand = format!("0 Интрасервис · 1{}000+", char::from_u32(0xA0).unwrap());
    assert_eq!(shape(&e)[0], thousand);
}

// ---------- 7. номер ----------

fn a_number_or_a_link_is_the_ticket_itself(jobs: &Jobs) {
    let e = plain("p-number", jobs);
    e.world.cards.lock().unwrap().push(row(702185));
    open(&e);
    for line in ["702185".to_string(), "#702185".to_string(), format!("{}Task/View/702185", e.url)] {
        paste(&e, "ъ");
        paste(&e, &line);
        answered(&e);
        assert_eq!(shape(&e), ["0 Интрасервис · 1", "1 #702185 Заявка 702185", ALL_RESULTS], "строка «{line}»");
        assert_eq!(selected(&e), 1);
    }
    assert!(e.count("/api/task/702185") > 0, "заявка прочитана по номеру");
    assert!(e.lists().is_empty(), "поиска по словам нет: {:?}", e.lists());
}

fn a_number_that_is_no_ticket_is_searched_as_words(jobs: &Jobs) {
    let e = plain("p-nonumber", jobs);
    open(&e);
    paste(&e, "999999");
    answered(&e);
    assert!(e.count("/api/task/999999") > 0, "сначала — заявка с этим номером");
    assert!(e.last_list().contains("search=999999&"), "нет такой — число в словах: {:?}", e.lists());
    assert!(shape(&e).iter().any(|r| r.starts_with("2 ") && r.contains("999999")), "и это сказано: {:?}", shape(&e));
}

fn a_number_of_a_card_on_the_board_does_not_ask_the_server(jobs: &Jobs) {
    let cards = vec![card(702185, "Waiting", "Замок на складе", json!({}))];
    let e = boot("p-onboard", jobs, Setup { cards, ..Setup::default() });
    open(&e);
    for line in ["702185".to_string(), "#702185".to_string(), format!("{}Task/View/702185", e.url)] {
        paste(&e, "ъ");
        paste(&e, &line);
        assert_eq!(shape(&e), ["0 На доске · 1", "1 #702185 Замок на складе"], "строка «{line}»: только доска");
    }
    // граница: после них обычная строка — единственный запрос списка
    paste(&e, "принтер");
    answered(&e);
    e.fence();
    assert_eq!(e.lists().len(), 1, "за номер карточки сервер не спрашивали: {:?}", e.lists());
}

// ---------- 8. повторы и пометки ----------

fn a_found_ticket_already_above_is_not_repeated(jobs: &Jobs) {
    let e = printers("p-dup", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    assert_eq!(
        shape(&e),
        [
            "0 На доске · 2",
            "1 #905 Принтер в бухгалтерии",
            "1 #901 Принтер на складе",
            "0 Интрасервис · 3",
            "1 #900 Заявка 900",
            "1 #902 Заявка 902",
            ALL_RESULTS
        ]
    );
}

fn when_all_found_are_above_it_says_so(jobs: &Jobs) {
    let cards = vec![card(901, "Inbox", "Принтер раз", json!({})), card(902, "Inbox", "Принтер два", json!({}))];
    let e = boot("p-all-above", jobs, Setup { cards, rows: vec![901, 902], ..Setup::default() });
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    assert_eq!(
        shape(&e),
        [
            "0 На доске · 2",
            "1 #901 Принтер раз",
            "1 #902 Принтер два",
            "0 Интрасервис · 2",
            "2 Все найденные — выше, на доске",
            ALL_RESULTS
        ]
    );
}

fn a_found_ticket_on_the_board_is_marked(jobs: &Jobs) {
    let cards = vec![card(903, "InProgress", "Сканер", json!({}))];
    let e = boot("p-marked", jobs, Setup { cards, rows: vec![900, 903], ..Setup::default() });
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    e.wait("пометки", || rows(&e).iter().filter(|r| r.kind == 1).all(|r| !r.place.is_empty()));
    let found: Vec<(String, String, i32)> =
        rows(&e).iter().filter(|r| r.kind == 1).map(|r| (r.number.to_string(), r.place.to_string(), r.tone)).collect();
    assert_eq!(found[1].0, "#903");
    assert_eq!(found[1].1, "на доске", "найденная, но без этих слов в карточке — помечена");
    assert_eq!(found[0], ("#900".into(), "нет в базе".into(), 0));
}

fn found_rows_say_what_is_in_the_knowledge_base(jobs: &Jobs) {
    let e = Env::new("p-base", jobs, Opts { rows: vec![900, 901, 902], ..Opts::default() });
    e.listed("принтер", 3);
    let f = &e.app.finder;
    f.invoke_toggle(0, false);
    f.invoke_toggle(1, false);
    f.invoke_export_selected();
    let said = e.worked();
    assert!(said.starts_with("Готово"), "проверка сама: выгрузка: {said}");
    e.world.rows.lock().unwrap()[1].changed = "2026-10-15T09:00:00+03:00".into();
    let _ = e.app.finder.hide();
    ready(&e, 1280, 720);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    e.wait("пометки базы", || rows(&e).iter().filter(|r| r.kind == 1).all(|r| !r.place.is_empty()));
    let found: Vec<(String, i32)> = rows(&e).iter().filter(|r| r.kind == 1).map(|r| (r.place.to_string(), r.tone)).collect();
    assert_eq!(found, [("в базе".into(), 1), ("в базе устарела".into(), 2), ("нет в базе".into(), 0)]);
}

// ---------- 9. выбор ----------

fn arrows_skip_headers_and_notes_and_stop_at_the_ends(jobs: &Jobs) {
    let e = printers("p-arrows", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    // 0 заголовок, 1 и 2 — карточки, 3 заголовок, 4 и 5 — найденные, 6 — все результаты
    assert_eq!(selected(&e), 1, "первая выбираемая");
    press(&e, Key::UpArrow);
    assert_eq!(selected(&e), 1, "вверх с первой — стоит");
    for want in [2, 4, 5, 6, 6] {
        press(&e, Key::DownArrow);
        assert_eq!(selected(&e), want, "вниз: заголовок пропущен, на краю стоит");
    }
    for want in [5, 4, 2, 1] {
        press(&e, Key::UpArrow);
        assert_eq!(selected(&e), want, "вверх");
    }
    assert_eq!(line(&e), "принтер", "стрелки строку не трогают");
}

fn a_note_row_is_skipped(jobs: &Jobs) {
    let cards = (1..=7).map(|i| card(800 + i, "Inbox", &format!("Пресс {i}"), json!({}))).collect();
    let e = boot("p-skip-note", jobs, Setup { cards, rows: vec![900], ..Setup::default() });
    open(&e);
    paste(&e, "пресс");
    answered(&e);
    // 0 заголовок, 1..6 карточки, 7 «ещё 1», 8 заголовок, 9 найденная, 10 все результаты
    for _ in 0..6 {
        press(&e, Key::DownArrow);
    }
    assert_eq!(selected(&e), 9, "приписка и заголовок пропущены: {:?}", shape(&e));
}

fn page_keys_go_by_eight_rows(jobs: &Jobs) {
    let e = boot("p-page", jobs, Setup { rows: (900..920).collect(), ..Setup::default() });
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    assert_eq!(rows(&e).len(), 22, "проверка сама: заголовок, 20 найденных, последняя строка");
    for want in [9, 17, 21] {
        press(&e, Key::PageDown);
        assert_eq!(selected(&e), want, "PageDown — на восемь строк, до конца");
    }
    for want in [13, 5, 1] {
        press(&e, Key::PageUp);
        assert_eq!(selected(&e), want, "PageUp — на восемь строк, до первой выбираемой");
    }
}

fn a_row_is_marked_selected_by_name(jobs: &Jobs) {
    let e = printers("p-names", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    press(&e, Key::DownArrow);
    let l = layer(&e);
    let items: Vec<(String, bool)> = l[0]
        .query_descendants()
        .match_accessible_role(Role::ListItem)
        .find_all()
        .iter()
        .map(|i| (i.accessible_label().unwrap_or_default().to_string(), i.accessible_item_selected() == Some(true)))
        .collect();
    let names: Vec<&str> = items.iter().map(|i| i.0.as_str()).collect();
    for want in ["#905 Принтер в бухгалтерии", "#901 Принтер на складе", "#900 Заявка 900", "Все результаты — в окне поиска"]
    {
        assert!(names.contains(&want), "строка списка «{want}»: {names:?}");
    }
    let marked: Vec<&str> = items.iter().filter(|i| i.1).map(|i| i.0.as_str()).collect();
    assert_eq!(marked, ["#901 Принтер на складе"], "отмечена выбранная");
    assert!(e.app.window.get_palette().title.contains("Принтер на складе"), "просмотр — выбранной");
}

fn a_numberless_card_is_named_by_its_title(jobs: &Jobs) {
    let cards = vec![numberless(7, "Позвонить про принтер", json!({}))];
    let e = boot("p-nameless", jobs, Setup { cards, ..Setup::default() });
    open(&e);
    paste(&e, "про");
    let l = layer(&e);
    let names: Vec<String> = l[0]
        .query_descendants()
        .match_accessible_role(Role::ListItem)
        .find_all()
        .iter()
        .map(|i| i.accessible_label().unwrap_or_default().to_string())
        .collect();
    assert!(names.contains(&"Позвонить про принтер".to_string()), "{names:?}");
}

fn a_click_on_a_row_selects_it(jobs: &Jobs) {
    let e = printers("p-click", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    let l = layer(&e);
    let items = l[0].query_descendants().match_accessible_role(Role::ListItem).find_all();
    let item = items.iter().find(|i| i.accessible_label().is_some_and(|n| n == "#902 Заявка 902")).expect("строка #902 в списке");
    let (x, y) = look::rect(item).centre();
    click_at(e.app.window.window(), x, y);
    assert_eq!(selected(&e), 5, "щелчок выбирает строку");
    assert!(is_open(&e), "палитра остаётся");
}

fn a_moved_selection_stays_on_its_ticket_when_the_answer_arrives(jobs: &Jobs) {
    let e = printers("p-moved", jobs);
    open(&e);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    paste(&e, "принтер");
    e.wait("запрос дошёл", || e.lists().len() == 1);
    assert_eq!(selected(&e), 1);
    press(&e, Key::DownArrow);
    assert_eq!(selected(&e), 2);
    e.world.holds.lock().unwrap().clear();
    answered(&e);
    let r = rows(&e);
    assert_eq!(r[selected(&e) as usize].number, "#901", "сдвинутый человеком выбор остался на своей заявке");
    assert!(e.app.window.get_palette().title.contains("Принтер на складе"));
}

fn after_an_edit_the_first_row_is_selected_again(jobs: &Jobs) {
    let e = plain("p-reset", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    press(&e, Key::DownArrow);
    assert_eq!(selected(&e), 2);
    e.world.rows.lock().unwrap().reverse();
    type_in(&e, "ы");
    e.wait("новый ответ", || e.lists().len() == 2 && is_answered(&e) && rows(&e)[1].number == "#902");
    assert_eq!(selected(&e), 1, "после правки строки — первая, а не прежняя заявка");
}

fn a_late_answer_to_an_earlier_line_changes_nothing(jobs: &Jobs) {
    let e = plain("p-late", jobs);
    open(&e);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    paste(&e, "принтер");
    e.wait("запрос дошёл", || e.lists().len() == 1);
    paste(&e, "ъъ");
    assert_eq!(shape(&e), [SHORT]);
    let since = posted();
    e.world.holds.lock().unwrap().clear();
    wait_posted("ответ прежней строки", since, 1, Duration::from_secs(6));
    e.wait("ответ разобран окном", || e.jobs.lock().unwrap().is_empty());
    assert_eq!(shape(&e), [SHORT], "поздний ответ ничего не меняет");
    assert_eq!(selected(&e), -1);
}

// ---------- 13. Tab ----------

fn tab_completes_and_keeps_the_focus(jobs: &Jobs) {
    let e = plain("p-tab", jobs);
    e.app.use_palette_pause(Duration::from_secs(30));
    open(&e);
    type_in(&e, "ис");
    press(&e, Key::Tab);
    assert_eq!(line(&e), "исп: ", "начало имени дописано");
    press(&e, Key::Tab);
    assert_eq!(line(&e), "заяв: ", "пустое условие — следующее по кругу");
    type_in(&e, "Петров");
    assert_eq!(line(&e), "заяв: Петров", "фокус остался в строке, курсор — в конце");
    press(&e, Key::Tab);
    assert_eq!(line(&e), "заяв: Петров исп: ", "добавлено условие, которого ещё нет");
    type_in(&e, "я");
    assert_eq!(line(&e), "заяв: Петров исп: я");
}

// ---------- 15. смена учётной записи ----------

fn another_account_forgets_the_found_rows_and_asks_the_new_server(jobs: &Jobs) {
    let e = plain("p-account", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    *e.world.rows.lock().unwrap() = vec![row(950)];
    e.world.holds.lock().unwrap().push("/api/task?".into());
    e.app.use_client(Some(Client::new(&e.url, "other", "p", Duration::from_secs(20))));
    slint::platform::update_timers_and_animations();
    assert!(!shape(&e).iter().any(|r| r.contains("#900")), "найденное прежней учётной записи забыто: {:?}", shape(&e));
    e.wait("открытая палитра спрашивает новый сервер", || e.lists().len() == 2);
    e.world.holds.lock().unwrap().clear();
    answered(&e);
    assert_eq!(shape(&e), ["0 Интрасервис · 1", "1 #950 Заявка 950", ALL_RESULTS]);
}

fn another_account_forgets_the_rows_of_a_closed_palette(jobs: &Jobs) {
    let e = plain("p-account-closed", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    press(&e, Key::Escape);
    *e.world.rows.lock().unwrap() = vec![row(950)];
    e.app.use_client(Some(Client::new(&e.url, "other", "p", Duration::from_secs(20))));
    open(&e);
    assert!(!shape(&e).iter().any(|r| r.contains("#900")), "прежнее не показано: {:?}", shape(&e));
}

/// Сервера не было (или ответил ошибкой), слой закрыли, сервер появился — открыли снова: строка на месте, и он спрошен.
fn reopening_asks_again_when_there_was_no_answer(jobs: &Jobs) {
    // сменили учётную запись, пока слой закрыт
    let e = printers("p-reopen-account", jobs);
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    press(&e, Key::Escape);
    e.app.use_client(Some(Client::new(&e.url, "other", "p", Duration::from_secs(20))));
    let before = e.lists().len();
    open(&e);
    e.wait("новый сервер спрошен", || e.lists().len() == before + 1);
    answered(&e);
    assert!(rows(&e).iter().any(|r| r.title == "Заявка 900"), "найденное снова в списке: {:?}", shape(&e));
    // не было API
    e.app.use_client(None);
    e.wait("причина в списке", || shape(&e).iter().any(|r| r.contains("API не настроен")));
    press(&e, Key::Escape);
    e.app.use_client(Some(Client::new(&e.url, "me", "p", Duration::from_secs(20))));
    let before = e.lists().len();
    open(&e);
    e.wait("API появился — спрошен", || e.lists().len() == before + 1);
}

#[test]
fn palette() {
    run(&[
        ("4: Ctrl+K и Ctrl+Л открывают, строка в фокусе", ctrl_k_and_ctrl_el_open_with_the_line_focused),
        ("4: из поля доски", ctrl_k_works_from_a_field_of_the_board),
        ("4: кнопка «Найти везде»", the_toolbar_button_opens_it),
        ("4: под вопросом не открывает", under_a_question_ctrl_k_does_nothing),
        ("4: Esc закрывает", esc_closes_and_the_board_hears_keys),
        ("4: Ctrl+K закрывает", ctrl_k_closes_and_the_board_hears_keys),
        ("4: щелчок мимо закрывает", a_click_aside_closes_and_a_click_inside_does_not),
        ("4: клавиши доски и Ctrl+F молчат", board_keys_and_ctrl_f_do_nothing_while_open),
        ("4: вопрос поверх открытой", a_question_over_the_palette_takes_the_keys_and_gives_them_back),
        ("4: после закрытия всё на месте, без запроса", closing_keeps_the_line_and_rows_and_reopening_selects_it_without_asking),
        ("5: карточки сразу", board_cards_come_at_once_before_the_server),
        ("5: все слова, условия не касаются", every_word_must_be_in_the_card_and_conditions_do_not_apply_to_cards),
        ("5: шесть и «ещё K»", six_board_rows_and_a_note_about_the_rest),
        ("5: одна-две буквы без запроса", one_or_two_letters_do_not_ask_the_server),
        ("5: пустая строка", an_empty_line_has_no_rows),
        ("6: один запрос на серию букв", one_request_for_a_burst_of_letters),
        ("6: пауза по умолчанию", the_default_pause_is_about_400_ms),
        ("6: «ищу…» и бледные строки", the_header_says_searching_and_old_rows_stay_pale),
        ("6: карточка выбрана, пока найденные бледны", board_rows_stay_selected_while_found_are_stale),
        ("6: слова, условия и фишки", words_and_conditions_go_to_the_server_and_show_as_chips),
        ("6: одни условия", conditions_alone_are_searched),
        ("6: условие ждёт справочник", a_condition_waits_for_its_list),
        ("6: непонятое", an_unclear_condition_says_so_and_asks_nothing),
        ("6: ошибка сервера", a_server_error_is_shown_in_the_group),
        ("6: ничего не найдено", nothing_found_says_so_without_the_last_row),
        ("6: потолок счёта", the_count_at_the_server_ceiling_has_a_plus),
        ("7: номер и ссылка", a_number_or_a_link_is_the_ticket_itself),
        ("7: нет такой заявки", a_number_that_is_no_ticket_is_searched_as_words),
        ("7: номер карточки доски", a_number_of_a_card_on_the_board_does_not_ask_the_server),
        ("8: без повторов", a_found_ticket_already_above_is_not_repeated),
        ("8: все найденные выше", when_all_found_are_above_it_says_so),
        ("8: пометка «на доске»", a_found_ticket_on_the_board_is_marked),
        ("8: пометки базы знаний", found_rows_say_what_is_in_the_knowledge_base),
        ("9: стрелки", arrows_skip_headers_and_notes_and_stop_at_the_ends),
        ("9: пояснение пропущено", a_note_row_is_skipped),
        ("9: страницы", page_keys_go_by_eight_rows),
        ("9: имена строк и отметка выбранной", a_row_is_marked_selected_by_name),
        ("9: имя карточки без номера", a_numberless_card_is_named_by_its_title),
        ("9: щелчок по строке", a_click_on_a_row_selects_it),
        ("9: сдвинутый выбор остаётся", a_moved_selection_stays_on_its_ticket_when_the_answer_arrives),
        ("9: после правки — первая", after_an_edit_the_first_row_is_selected_again),
        ("9: поздний ответ", a_late_answer_to_an_earlier_line_changes_nothing),
        ("13: Tab", tab_completes_and_keeps_the_focus),
        ("15: другая учётная запись, открыта", another_account_forgets_the_found_rows_and_asks_the_new_server),
        ("15: другая учётная запись, закрыта", another_account_forgets_the_rows_of_a_closed_palette),
        ("4: снова открыли, а ответа не было, — спросить", reopening_asks_again_when_there_was_no_answer),
    ]);
}
