//! «Чей ход» на доске (1.13.0, docs/HISTORY.md «1.13.0», решения 1–2; проверки 19–24): отметка трёх видов на карточке, кнопка
//! «Мой ход · N» рядом с «Молчат · N», строка «Ход» в панели, услышанное окном и подпись у заметок. Сервер поддельный
//! (`finder_world.rs`), окно без экрана; один `#[test]`, сценарии под `catch_unwind`, у каждого своя программа и папка.
//! Само правило (чей ход и с какого дня) проверяет `tests/turn.rs`.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/turn_kit.rs"]
mod turn;
#[path = "common/finder_world.rs"]
mod world;

use chrono::Days;
use common::window::{Jobs, conversation_text};
use i_slint_backend_testing::ElementQuery;
use kit::{apply, reopen};
use look::{Role, rect};
use serde_json::{Value, json};
use slint::Model;
use slint::platform::Key;
// ponytail: слушатель модели — скрытый `private_unstable_api` Slint, как в `silent_board.rs`
use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerContainer};
use slint::{ComponentHandle, ModelRc};
use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::time::Duration;
use turn::*;
use world::{Env, card_key, run};

// ---------- сверка ----------

/// Что должно быть на карточке: заявка, полные слова, короткие, вид.
type Want = (i32, String, String, i32);

fn ours(n: i32) -> Want {
    (n, "ваш ход".into(), "ход".into(), 1)
}

fn waits(n: i32, who: &str) -> Want {
    (n, format!("ждём: {who}"), "ждём".into(), 2)
}

fn waits_long(n: i32, who: &str, ago: i64) -> Want {
    let d = days(ago);
    (n, format!("ждём {d} д: {who}"), format!("{d} д"), 3)
}

fn quiet(n: i32, ago: i64) -> Want {
    let d = days(ago);
    (n, format!("молчат {d} д"), format!("{d} д"), 3)
}

/// Последним писал коллега (`nobodys`): прочесть его больше некому.
fn wrote(n: i32) -> Want {
    (n, "пишет: Кузнецова О.".into(), "пишет".into(), 4)
}

fn none(n: i32) -> Want {
    (n, String::new(), String::new(), 0)
}

fn wrong(e: &Env, want: &[Want]) -> Vec<String> {
    want.iter()
        .filter_map(|(n, text, short, kind)| {
            let got = mark(e, *n);
            let want = (text.clone(), short.clone(), *kind);
            (got != want).then(|| format!("#{n}: {got:?} вместо {want:?}"))
        })
        .collect()
}

#[track_caller]
fn check(e: &Env, what: &str, want: &[Want]) {
    let wrong = wrong(e, want);
    assert!(wrong.is_empty(), "{what} — {}", wrong.join("; "));
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

// ---------- руки ----------

fn button(e: &Env, start: &str, n: usize) -> i_slint_backend_testing::ElementHandle {
    look::one(&e.app.window, &format!("{start} · {n}"), Role::Button)
}

#[track_caller]
fn click_toggle(e: &Env, start: &str, n: usize) {
    let (x, y) = rect(&button(e, start, n)).centre();
    look::click_at(e.app.window.window(), x, y);
    update();
}

#[track_caller]
fn pressed(e: &Env, start: &str, n: usize) -> bool {
    button(e, start, n).accessible_checked().expect("переключатель отмечаемый: сказано, нажат ли")
}

fn board_key(e: &Env, key: Key) {
    look::key(e.app.window.window(), key, false);
    update();
}

const READING: Duration = Duration::from_millis(20);

/// Открыть заявку: панель читает переписку сразу.
#[track_caller]
fn read(e: &Env, n: i32, words: &str) {
    e.app.use_panel_pause(READING);
    e.app.window.invoke_select(card_key(n).into());
    e.wait(&format!("в панели переписка заявки {n}: «{words}»"), || {
        conversation_text(&e.app.window).contains(words)
    });
}

fn select(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
    update();
}

/// Строка под отрезками «Ход» — что на экране.
fn turn_line(e: &Env) -> String {
    shown(&e.app.window).line
}

/// «последнее слово — ваше, 26.12», `ago` дней назад.
fn my_word(ago: u64) -> String {
    format!("последнее слово — ваше, {}", (t0() - Days::new(ago)).format("%d.%m"))
}

// ---------- 1. три отметки ----------

const IVANOV: &str = "Иванов И.И.";
const PETROV: &str = "Петрова";

/// Доска со всеми видами разом. Ход по разбору: 902 — «ждём» (сегодня), 903 — 6 дней назад, 905 — «мы».
fn kinds(name: &str, jobs: &Jobs) -> Env {
    let e = board(
        name,
        jobs,
        vec![mine_turn(901), silent(902, 12), silent(903, 12), silent(904, 12), silent(905, 12), nobodys(906)],
        json!({}),
    );
    answer(&e, 902, &format!("Иванов И.И., звонок {}", dated(0)));
    answer(&e, 903, &format!("Петрова: ответ поставщика {}", dated(6)));
    answer(&e, 905, &format!("мы, проверить журнал {}", dated(0)));
    e
}

fn the_card_says_whose_turn_it_is(jobs: &Jobs) {
    let e = kinds("tb-kinds", jobs);
    check(&e, "до первого захода отметок нет", &[none(901), none(902), none(903), none(904), none(905), none(906)]);
    pass(&e);
    check(&e, "после захода", &[ours(901), waits(902, IVANOV), waits_long(903, PETROV, 6), quiet(904, 12), ours(905), wrote(906)]);
}

fn the_threshold_splits_waiting_with_and_without_days(jobs: &Jobs) {
    let e = board("tb-threshold", jobs, vec![silent(901, 12), silent(902, 12), silent(903, 12)], json!({}));
    answer(&e, 901, &format!("Петрова {}", dated(5)));
    answer(&e, 902, &format!("Петрова {}", dated(4)));
    answer(&e, 903, "Петрова");
    pass(&e);
    check(&e, "порог 5", &[waits_long(901, PETROV, 5), waits(903, PETROV)]);
    if days(4) == 4 {
        check(&e, "день до порога", &[waits(902, PETROV)]);
    }
    apply(&e, |s| s.silent_days = 6);
    update();
    check(&e, "порог 6 — сразу, без захода", &[waits(901, PETROV), waits(903, PETROV)]);
    assert_eq!(toggles(&e, "Молчат"), [""; 0], "и «Молчат» считать некого");
    assert_eq!(toggles(&e, "Мой ход"), [""; 0]);
}

fn the_mark_needs_a_number_an_open_column_and_an_open_ticket(jobs: &Jobs) {
    let own = json!({"Id": "00000000-0000-4000-8000-000000000001", "Title": "Своя", "Status": "InProgress"});
    let done = Ticket { status: "Done", ..mine_turn(902) };
    let e = board("tb-none", jobs, vec![mine_turn(901), done, silent(903, 12), silent(904, 12), mine_turn(905)], json!({}));
    let mut cards: Value = serde_json::from_str(&std::fs::read_to_string(e.dir.join("tickets.json")).unwrap()).unwrap();
    cards.as_array_mut().unwrap().push(own);
    std::fs::write(e.dir.join("tickets.json"), cards.to_string()).unwrap();
    let mut e = e;
    reopen(&mut e, true);
    e.app.use_panel_pause(Duration::from_secs(3600));
    // 903 передана другому: разбор сказал прямо — отметка есть; 904 закрыта в Интрасервисе — хода нет
    e.world.fields.lock().unwrap().insert(903, json!({"Executors": EXECUTOR, "ExecutorIds": "9"}));
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 904).for_each(|r| r.status = 28);
    answer(&e, 903, "Петрова");
    answer(&e, 904, "мы");
    pass(&e);
    check(&e, "после захода", &[ours(901), none(902), waits(903, PETROV), none(904), ours(905)]);
    let columns = e.app.window.get_columns();
    let own = columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>()).find(|c| c.title == "Своя").expect("своя карточка");
    assert_eq!((own.mark.as_str(), own.mark_kind), ("", 0), "без номера");
    select(&e, 905);
    e.app.window.invoke_move_to(3);
    update();
    check(&e, "перенесли в «Готово» — сразу", &[none(905)]);
    e.app.window.invoke_move_to(1);
    update();
    check(&e, "вернули", &[ours(905)]);
}

// ---------- 2. кнопки: числа, отбор, одна из двух ----------

const ALL: [i32; 7] = [901, 902, 903, 904, 905, 906, 907];

/// «Мой ход»: 901, 905, 906; «Молчат»: 903 (ждём с днями), 904; ни там, ни там: 902, 907.
fn seven(name: &str, jobs: &Jobs) -> Env {
    let high = json!({"Priority": "High"});
    let e = board(
        name,
        jobs,
        vec![
            Ticket { extra: high.clone(), ..mine_turn(901) },
            silent(902, 12),
            silent(903, 12),
            Ticket { status: "Waiting", extra: high.clone(), ..silent(904, 12) },
            silent(905, 12),
            Ticket { status: "Inbox", ..mine_turn(906) },
            Ticket { extra: high, ..nobodys(907) },
        ],
        json!({}),
    );
    answer(&e, 902, "Иванов И.И.");
    answer(&e, 903, &format!("Петрова {}", dated(6)));
    answer(&e, 905, "мы");
    e
}

fn each_button_counts_its_own_cards_over_the_whole_board(jobs: &Jobs) {
    let e = seven("tb-count", jobs);
    assert_eq!((toggles(&e, "Мой ход"), toggles(&e, "Молчат")), (vec![], vec![]), "до захода кнопок нет");
    pass(&e);
    assert_eq!(toggles(&e, "Мой ход"), ["Мой ход · 3"], "только «ваш ход»");
    assert_eq!(toggles(&e, "Молчат"), ["Молчат · 2"], "молчат — и с именем («ждём 6 д»), без дней — нет");
    assert_eq!((e.app.window.get_mine_count(), e.app.window.get_silent_count()), (3, 2));
    assert!(!e.app.window.get_mine_only() && !pressed(&e, "Мой ход", 3), "не нажата");
    assert_eq!(button(&e, "Мой ход", 3).accessible_checkable(), Some(true), "переключатель");
    let (mine, silent) = (rect(&button(&e, "Мой ход", 3)), rect(&button(&e, "Молчат", 2)));
    assert!(mine.right() <= silent.x && silent.x - mine.right() <= 9.0, "стоит перед «Молчат»: {mine:?}, {silent:?}");
    e.app.window.invoke_filter_text("907".into());
    e.app.window.invoke_filter_priority(3);
    update();
    assert_eq!(on_screen(&e, &ALL), [0i32; 0], "проверка сама: отбор прячет всё");
    assert_eq!(toggles(&e, "Мой ход"), ["Мой ход · 3"], "число — по всей доске");
}

fn pressed_my_turn_leaves_only_my_cards_together_with_search_and_priority(jobs: &Jobs) {
    let e = seven("tb-press", jobs);
    pass(&e);
    let all = ids(&e);
    click_toggle(&e, "Мой ход", 3);
    assert!(pressed(&e, "Мой ход", 3) && e.app.window.get_mine_only(), "нажата");
    assert_eq!(ids(&e), [vec![906], vec![901, 905], vec![], vec![]], "только «ваш ход»");
    assert_eq!(e.app.window.get_columns().row_data(1).unwrap().count, 2, "счётчик колонки — по видимым");
    e.app.window.invoke_filter_text("905".into());
    update();
    assert_eq!(on_screen(&e, &ALL), [905], "вместе с поиском");
    e.app.window.invoke_filter_text("903".into());
    update();
    assert_eq!(on_screen(&e, &ALL), [0i32; 0], "найдена, но ход не мой");
    assert_eq!(toggles(&e, "Мой ход"), ["Мой ход · 3"], "кнопка на месте и при пустой доске");
    e.app.window.invoke_filter_text("".into());
    e.app.window.invoke_filter_priority(1);
    update();
    assert_eq!(on_screen(&e, &ALL), [901], "вместе с приоритетом");
    e.app.window.invoke_filter_priority(0);
    update();
    click_toggle(&e, "Мой ход", 3);
    assert!(!pressed(&e, "Мой ход", 3) && !e.app.window.get_mine_only(), "отпущена");
    assert_eq!(ids(&e), all, "всё на месте");
}

fn only_one_of_the_two_buttons_is_pressed(jobs: &Jobs) {
    let e = seven("tb-one", jobs);
    pass(&e);
    let all = ids(&e);
    click_toggle(&e, "Мой ход", 3);
    click_toggle(&e, "Молчат", 2);
    assert!(pressed(&e, "Молчат", 2) && !pressed(&e, "Мой ход", 3), "нажали «Молчат» — «Мой ход» отпущена");
    assert_eq!((e.app.window.get_silent_only(), e.app.window.get_mine_only()), (true, false));
    assert_eq!(ids(&e), [vec![], vec![903], vec![904], vec![]], "отбор — только «молчат»");
    click_toggle(&e, "Мой ход", 3);
    assert!(pressed(&e, "Мой ход", 3) && !pressed(&e, "Молчат", 2), "и наоборот");
    assert_eq!((e.app.window.get_silent_only(), e.app.window.get_mine_only()), (false, true));
    assert_eq!(ids(&e), [vec![906], vec![901, 905], vec![], vec![]]);
    click_toggle(&e, "Мой ход", 3);
    assert_eq!(ids(&e), all, "отпустили — вся доска, прежняя кнопка не ожила");
    assert!(!pressed(&e, "Молчат", 2));
}

fn esc_releases_my_turn_after_the_panel_and_before_the_selection(jobs: &Jobs) {
    let e = seven("tb-esc", jobs);
    pass(&e);
    click_toggle(&e, "Мой ход", 3);
    select(&e, 901);
    e.app.window.set_panel_open(true);
    e.app.window.invoke_focus_board();
    update();
    board_key(&e, Key::Escape);
    assert!(!e.app.window.get_panel_open(), "сначала панель");
    assert!(pressed(&e, "Мой ход", 3));
    board_key(&e, Key::Escape);
    assert!(!pressed(&e, "Мой ход", 3), "потом кнопка");
    assert_eq!(on_screen(&e, &ALL), ALL);
    assert_eq!(e.app.window.get_selected_key(), card_key(901).as_str(), "выбор пока на месте");
    board_key(&e, Key::Escape);
    assert_eq!(e.app.window.get_selected_key(), "");
}

/// Кнопка нажата и в фокусе, последний «ваш ход» пропал: кнопки нет, отбора нет, клавиши слышит доска.
fn the_button_leaves_with_its_last_card_and_gives_the_keyboard_back(jobs: &Jobs) {
    let e = board("tb-zero", jobs, vec![mine_turn(901), silent(902, 12)], json!({}));
    pass(&e);
    look::click(e.app.window.window(), &e.app.window, "Поиск по доске", Role::TextInput);
    // поиск → приоритет → «По ходу» → «Мой ход»
    (0..3).for_each(|_| board_key(&e, Key::Tab));
    look::key(e.app.window.window(), " ", false);
    update();
    assert!(pressed(&e, "Мой ход", 1), "пробел нажимает; в порядке Tab она за приоритетом и видом доски");
    assert_eq!(on_screen(&e, &ALL), [901]);
    talk(&e, 901, &[said(REQUESTER, 12, "Не печатает"), said(ME, 0, "Сделал")]);
    pass(&e);
    update();
    assert_eq!(toggles(&e, "Мой ход"), [""; 0], "число 0 — кнопки нет");
    assert!(!e.app.window.get_mine_only(), "отпущена сама");
    assert_eq!(on_screen(&e, &ALL), [901, 902], "вся доска");
    assert_eq!(e.app.window.get_selected_key(), "", "проверка сама: ничего не выбрано");
    board_key(&e, Key::DownArrow);
    assert_ne!(e.app.window.get_selected_key(), "", "стрелка выбирает карточку: фокус у доски");
    talk(&e, 901, &[said(REQUESTER, 0, "Опять")]);
    pass(&e);
    assert!(!pressed(&e, "Мой ход", 1), "отметка вернулась — кнопка не нажата");
}

fn moving_and_dragging_work_under_my_turn(jobs: &Jobs) {
    let e = seven("tb-move", jobs);
    pass(&e);
    click_toggle(&e, "Мой ход", 3);
    select(&e, 901);
    e.app.window.invoke_focus_board();
    update();
    board_key(&e, Key::DownArrow);
    assert_eq!(e.app.window.get_selected_key(), card_key(905).as_str(), "через спрятанные");
    board_key(&e, Key::RightArrow);
    assert_eq!(ids(&e)[2], [905], "перенесли стрелкой — видна, пока ход мой");
    let w = e.app.window.window();
    let from = look::place(&e.app.window, &label(901), Role::ListItem).centre();
    let to = look::place(&e.app.window, "Ждёт ответа", Role::List);
    look::drag(w, from, (to.centre().0, to.bottom() - 20.0));
    update();
    assert_eq!(ids(&e)[2], [905, 901], "перетащили — легла и видна");
    let from = look::place(&e.app.window, &label(901), Role::ListItem).centre();
    let done = look::place(&e.app.window, "Готово", Role::List);
    look::drag(w, from, (done.centre().0, done.bottom() - 20.0));
    update();
    assert_eq!(on_screen(&e, &ALL), [905, 906], "в «Готово» хода нет — ушла с отобранной доски");
    assert!(pressed(&e, "Мой ход", 2), "число уменьшилось");
    click_toggle(&e, "Мой ход", 2);
    assert!(ids(&e)[3].contains(&901), "а на доске она в «Готово»");
}

fn the_own_mode_and_a_read_only_board_have_neither_button(jobs: &Jobs) {
    let mut e = seven("tb-own", jobs);
    pass(&e);
    click_toggle(&e, "Мой ход", 3);
    apply(&e, |s| s.use_intraservice = false);
    update();
    assert_eq!((toggles(&e, "Мой ход"), toggles(&e, "Молчат")), (vec![], vec![]), "свой режим");
    assert!(!e.app.window.get_mine_only());
    assert_eq!(ids(&e).concat().len(), 7, "вся доска");
    check(&e, "свой режим", &[none(901), none(903)]);
    apply(&e, |s| s.use_intraservice = true);
    update();
    pass(&e);
    assert!(!pressed(&e, "Мой ход", 3), "вернули — не нажата");
    reopen(&mut e, false);
    update();
    assert_eq!(toggles(&e, "Мой ход"), [""; 0], "только чтение");
    check(&e, "только чтение", &[none(901), none(903)]);
}

// ---------- 3. строка «Ход» в панели ----------

/// Элементы с ровно такой подписью или значением — их верх.
fn tops(e: &Env, text: &str) -> Vec<f32> {
    let wanted = text.to_string();
    ElementQuery::from_root(&e.app.window)
        .match_predicate(move |el| [el.accessible_label(), el.accessible_value()].iter().flatten().any(|v| v.as_str() == wanted))
        .find_all()
        .iter()
        .filter(|el| el.size().height > 0.0)
        .map(|el| el.absolute_position().y)
        .collect()
}

/// С 1.17.0 слова разбора — в строке под отрезками «Ход», сразу под «Приоритет»; прежней строки «Ход» под «Интрасервис» нет.
fn the_panel_shows_the_named_turn_under_the_priority(jobs: &Jobs) {
    let e = seven("tb-panel", jobs);
    let words = format!("Иванов И.И., звонок {}", dated(0));
    answer(&e, 902, &format!("Иванов И.И., **звонок** {}", dated(0)));
    pass(&e);
    select(&e, 902);
    assert_eq!(turn_line(&e), format!("ждём — из разбора: {words}"), "слова разбора без разметки");
    let label = tops(&e, "Ход");
    assert_eq!(label.len(), 1, "в панели одна строка «Ход»");
    let above = tops(&e, "Приоритет");
    let below = tops(&e, "Добавлена");
    assert!(above[0] < label[0] && label[0] < below[0], "между «Приоритет» и «Добавлена»: {above:?} {label:?} {below:?}");
    select(&e, 905);
    assert_eq!(turn_line(&e), "мой ход — из разбора: мы", "наш ход по разбору — тоже назван");
    // ход не назван разбором — строка о последнем слове
    let asked = format!("заявитель ждёт ответа с {}", (t0() - Days::new(12)).format("%d.%m"));
    let wrote = format!("пишет: Кузнецова О., {}", (t0() - Days::new(12)).format("%d.%m"));
    for (n, line) in [(901, asked), (904, format!("молчат {} дней", days(12))), (907, wrote)] {
        select(&e, n);
        assert_eq!(turn_line(&e), line, "#{n}: разбора нет");
    }
}

fn a_closed_ticket_has_no_turn_line(jobs: &Jobs) {
    let e = board("tb-closed", jobs, vec![silent(901, 12), silent(902, 12)], json!({}));
    answer(&e, 901, &format!("Петрова {}", dated(1)));
    answer(&e, 902, &format!("Петрова {}", dated(1)));
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 902).for_each(|r| r.status = 28);
    pass(&e);
    select(&e, 901);
    assert_eq!(turn_line(&e), format!("ждём — из разбора: Петрова {}", dated(1)), "открытая");
    select(&e, 902);
    assert_eq!(shown(&e.app.window).line, "", "закрытая в Интрасервисе — хода нет");
}

fn a_pass_updates_the_turn_in_the_open_panel(jobs: &Jobs) {
    let e = board("tb-panel-pass", jobs, vec![silent(901, 12)], json!({}));
    pass(&e);
    select(&e, 901);
    let silent = format!("молчат {} дней", days(12));
    assert_eq!(turn_line(&e), silent, "разбора ещё нет");
    for line in ["Петрова, акт", "Иванов И.И., звонок"] {
        answer(&e, 901, line);
        pass(&e);
        update();
        assert_eq!(turn_line(&e), format!("ждём — из разбора: {line}"), "заход принёс другой ход — панель открыта");
    }
    std::fs::remove_file(e.base.join("answers/901.md")).unwrap();
    pass(&e);
    update();
    assert_eq!(turn_line(&e), silent, "разбор убрали — строка о последнем слове");
}

// ---------- 4. услышанное окном ----------

fn a_word_heard_judges_the_turn_again_and_the_next_pass_agrees(jobs: &Jobs) {
    let e = board("tb-heard", jobs, vec![mine_turn(901), silent(902, 12), silent(903, 12), silent(904, 20)], json!({}));
    answer(&e, 902, &format!("Петрова {}", dated(6)));
    answer(&e, 903, &format!("мы {}", dated(3)));
    pass(&e);
    check(&e, "проверка сама: заход", &[ours(901), waits_long(902, PETROV, 6), ours(903), quiet(904, 20)]);
    assert_eq!(toggles(&e, "Мой ход"), ["Мой ход · 2"]);
    let asked = [said(REQUESTER, 12, "Не печатает"), said(ME, 7, "Проверьте тонер")];
    let reminded = [said(ME, 12, "Проверьте"), said(ME, 1, "Напоминаю про акт")];
    let done = [said(ME, 12, "Проверьте"), said(ME, 1, "Журнал проверил")];
    let petrova = format!("ждём — из разбора: Петрова {}", dated(6));
    let (seven, yesterday) = (format!("молчат {} дней", days(7)), my_word(1));
    // своё после слова заявителя — ждём с него; своё после «ждём» сдвигает дни, а ход в силе; своё после «мы» — ход сделан
    let want = [quiet(901, 7), waits(902, PETROV), none(903), quiet(904, 20)];
    for (i, (n, events, words, row)) in
        [(901, &asked, "тонер", &seven), (902, &reminded, "про акт", &petrova), (903, &done, "Журнал проверил", &yesterday)]
            .into_iter()
            .enumerate()
    {
        whisper(&e, n, events);
        read(&e, n, words);
        check(&e, &format!("#{n}: окно услышало новое — сразу"), &want[i..=i]);
        assert_eq!(turn_line(&e), *row, "#{n}: строка «Ход» в панели");
    }
    check(&e, "у соседней на месте", &[quiet(904, 20)]);
    assert_eq!(toggles(&e, "Мой ход"), [""; 0], "кнопка считает оставшиеся");
    assert_eq!(toggles(&e, "Молчат"), ["Молчат · 2"]);
    pass(&e);
    check(&e, "заход по прежним файлам", &want);
    talk(&e, 901, &asked);
    talk(&e, 902, &reminded);
    talk(&e, 903, &done);
    let heard = Heard::of(&e);
    pass(&e);
    check(&e, "заход по новым файлам", &want);
    assert_eq!(heard.take(), [] as [String; 0], "в них то же, что окно уже слышало");
    select(&e, 902);
    assert_eq!(turn_line(&e), petrova, "названный ход в силе");
    select(&e, 903);
    assert_eq!(turn_line(&e), yesterday);
}

fn what_the_file_already_has_keeps_the_mark(jobs: &Jobs) {
    let e = board("tb-same", jobs, vec![mine_turn(901), silent(902, 12)], json!({}));
    answer(&e, 902, &format!("Петрова {}", dated(6)));
    pass(&e);
    let want = [ours(901), waits_long(902, PETROV, 6)];
    check(&e, "проверка сама: заход", &want);
    read(&e, 901, "Не печатает");
    check(&e, "открыли и прочли то же самое", &want);
    read(&e, 902, "Проверьте");
    check(&e, "слово старше названного хода его не снимает", &want);
    assert_eq!(turn_line(&e), format!("ждём {} дней — из разбора: Петрова {}", days(6), dated(6)));
}

/// «Пишет: Имя» — с минуты его слова: окно слышит то же слово, что в файле, и отметка на месте.
fn a_colleagues_word_already_in_the_file_keeps_its_mark(jobs: &Jobs) {
    let e = board("tb-wrote", jobs, vec![nobodys(901)], json!({}));
    pass(&e);
    check(&e, "проверка сама: заход", &[wrote(901)]);
    read(&e, 901, "Посмотрю");
    check(&e, "открыли и прочли то же самое", &[wrote(901)]);
}

fn a_word_without_a_date_gives_way_to_anything_heard(jobs: &Jobs) {
    let mut undated = said(REQUESTER, 1, "Не помогло");
    undated.as_object_mut().unwrap().remove("Date");
    let e = board("tb-undated", jobs, vec![ticket(901, "InProgress", vec![undated.clone()])], json!({}));
    pass(&e);
    check(&e, "заявитель без даты — всё равно ваш ход", &[ours(901)]);
    // в переписке есть слово с датой: с какой минуты верна отметка, не сказать — и она уступает
    whisper(&e, 901, &[said(COLLEAGUE, 12, "Посмотрю"), undated]);
    read(&e, 901, "Посмотрю");
    check(&e, "последнее слово теперь — услышанное", &[wrote(901)]);
}

// ---------- 5. заметки ----------

const OLD_CAPTION: &str = "· не уходят в Интрасервис";
const NEW_CAPTION: &str = "· в базу знаний, не в Интрасервис";
const OLD_HINT: &str = "Что сделано — Enter добавит запись";
const NEW_HINT: &str = "Заметка себе и агенту: слова, Ctrl+V — скриншот или файл";

fn hinted(e: &Env, hint: &str) -> bool {
    let wanted = hint.to_string();
    !ElementQuery::from_root(&e.app.window)
        .match_predicate(move |el| el.accessible_placeholder_text().is_some_and(|t| t == wanted.as_str()))
        .find_all()
        .is_empty()
}

/// Что не так у заголовка «Заметки» и в подсказке поля.
fn notes_wrong(e: &Env, what: &str, base: bool) -> Vec<String> {
    update();
    let (caption, other) = if base { (NEW_CAPTION, OLD_CAPTION) } else { (OLD_CAPTION, NEW_CAPTION) };
    let (hint, former) = if base { (NEW_HINT, OLD_HINT) } else { (OLD_HINT, NEW_HINT) };
    let mut out = Vec::new();
    if tops(e, caption).is_empty() || !tops(e, other).is_empty() {
        out.push(format!("{what}: подпись должна быть «{caption}»"));
    }
    if !hinted(e, hint) || hinted(e, former) {
        out.push(format!("{what}: подсказка поля должна быть «{hint}»"));
    }
    out
}

/// Изменить настройку.
type Change = fn(&mut ticketboard::settings::Settings);

fn the_notes_say_where_they_go(jobs: &Jobs) {
    let own = Ticket { extra: json!({"IntraserviceId": null}), ..silent(902, 12) };
    let e = board("tb-notes", jobs, vec![silent(901, 12), own], json!({}));
    let mut out = Vec::new();
    select(&e, 901);
    if !e.app.window.get_notes_in_base() {
        out.push("открытые пишутся в базу — notes-in-base".into());
    }
    out.extend(notes_wrong(&e, "открытые пишутся в базу, ещё до захода", true));
    select(&e, 902);
    out.extend(notes_wrong(&e, "карточка без номера", false));
    select(&e, 901);
    let offs: [(&str, Change, Change); 2] = [
        (
            "открытые не пишутся, а отправка включена",
            |s| (s.knowledge_open_tickets, s.knowledge_git_push) = (false, true),
            |s| (s.knowledge_open_tickets, s.knowledge_git_push) = (true, false),
        ),
        ("автообновление выключено", |s| s.auto_sync_minutes = 0, |s| s.auto_sync_minutes = 15),
    ];
    for (what, off, on) in offs {
        apply(&e, off);
        if e.app.window.get_notes_in_base() {
            out.push(format!("{what}: notes-in-base снят"));
        }
        out.extend(notes_wrong(&e, what, false));
        apply(&e, on);
        if !e.app.window.get_notes_in_base() {
            out.push(format!("{what}, вернули: notes-in-base"));
        }
        out.extend(notes_wrong(&e, &format!("{what}, вернули"), true));
    }
    // свой режим: подписи нет вовсе, подсказка прежняя
    apply(&e, |s| s.use_intraservice = false);
    update();
    if e.app.window.get_notes_in_base() || !hinted(&e, OLD_HINT) || !tops(&e, NEW_CAPTION).is_empty() {
        out.push("свой режим: ни базы, ни новой подписи".into());
    }
    none_of(out);
}

fn a_read_only_board_does_not_promise_the_base(jobs: &Jobs) {
    let mut e = board("tb-notes-ro", jobs, vec![silent(901, 12)], json!({}));
    select(&e, 901);
    assert!(e.app.window.get_notes_in_base(), "своя доска: заметки уходят в базу");
    reopen(&mut e, false);
    e.app.use_panel_pause(Duration::from_secs(3600));
    select(&e, 901);
    assert!(!e.app.window.get_notes_in_base(), "только чтение — не пишется ничего");
    assert!(!tops(&e, OLD_CAPTION).is_empty() && tops(&e, NEW_CAPTION).is_empty(), "подпись прежняя");
}

// ---------- 6. перерисовка и файлы ----------

#[derive(Default)]
struct Log {
    changed: RefCell<Vec<usize>>,
    moved: Cell<usize>,
}

impl ModelChangeListener for Log {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.changed.borrow_mut().push(row);
    }
    fn row_added(self: Pin<&Self>, _: usize, count: usize) {
        self.moved.set(self.moved.get() + count);
    }
    fn row_removed(self: Pin<&Self>, _: usize, count: usize) {
        self.moved.set(self.moved.get() + count);
    }
    fn reset(self: Pin<&Self>) {
        self.moved.set(self.moved.get() + 1);
    }
}

type Ear = Pin<Box<ModelChangeListenerContainer<Log>>>;

fn listen<T>(model: &ModelRc<T>) -> Ear {
    let log = Box::pin(ModelChangeListenerContainer::<Log>::default());
    model.model_tracker().attach_peer(Pin::as_ref(&log).model_peer());
    log
}

/// Что модель доски сказала окну: номера перерисованных карточек и, если тронули больше, — что именно.
struct Heard<'a> {
    e: &'a Env,
    columns: Ear,
    cards: Vec<Ear>,
}

impl Heard<'_> {
    fn of(e: &Env) -> Heard<'_> {
        let columns = e.app.window.get_columns();
        Heard { e, columns: listen(&columns), cards: columns.iter().map(|c| listen(&c.cards)).collect() }
    }

    fn take(&self) -> Vec<String> {
        let columns = self.e.app.window.get_columns();
        let mut out = Vec::new();
        for (i, log) in self.cards.iter().enumerate() {
            let cards = columns.row_data(i).unwrap().cards;
            out.extend(log.changed.take().into_iter().map(|row| cards.row_data(row).unwrap().number.to_string()));
            if log.moved.take() > 0 {
                out.push(format!("карточки колонки {i} заново"));
            }
        }
        if !self.columns.changed.take().is_empty() || self.columns.moved.take() > 0 {
            out.push("колонки заново".into());
        }
        out.sort();
        out.dedup();
        out
    }
}

fn a_pass_redraws_only_the_cards_whose_mark_changed(jobs: &Jobs) {
    let e = board("tb-redraw", jobs, vec![mine_turn(901), silent(902, 12), silent(903, 12), silent(904, 1)], json!({}));
    answer(&e, 902, "Иванов И.И.");
    let heard = Heard::of(&e);
    pass(&e);
    assert_eq!(heard.take(), ["#901", "#902", "#903"], "первый заход: только с новой отметкой, а в 904 я ответил вчера");
    pass(&e);
    assert_eq!(heard.take(), [] as [String; 0], "без новостей");
    // вид и короткая форма те же — другое только имя
    answer(&e, 902, "Петрова");
    pass(&e);
    assert_eq!(heard.take(), ["#902"], "назвали другого");
    check(&e, "новое имя на карточке", &[waits(902, PETROV)]);
}

fn whose_turn_is_not_an_edit(jobs: &Jobs) {
    let e = seven("tb-files", jobs);
    let files = || ["tickets.json", "settings.json"].map(|f| std::fs::read_to_string(e.dir.join(f)).unwrap());
    let before = files();
    pass(&e);
    check(&e, "проверка сама: отметки есть", &[ours(901), waits(902, IVANOV)]);
    click_toggle(&e, "Мой ход", 3);
    click_toggle(&e, "Молчат", 2);
    assert!(!e.app.dirty(), "записывать нечего");
    e.app.save_now();
    assert_eq!(files(), before, "ни доска, ни настройки не переписаны");
}

#[test]
fn turn_board() {
    run(&[
        ("19: три отметки", the_card_says_whose_turn_it_is),
        ("19: порог и дни у названного", the_threshold_splits_waiting_with_and_without_days),
        ("19: номер, «Готово», закрытая, переданная", the_mark_needs_a_number_an_open_column_and_an_open_ticket),
        ("20: числа кнопок", each_button_counts_its_own_cards_over_the_whole_board),
        ("20: отбор «Мой ход»", pressed_my_turn_leaves_only_my_cards_together_with_search_and_priority),
        ("20: нажата одна из двух", only_one_of_the_two_buttons_is_pressed),
        ("20: Esc", esc_releases_my_turn_after_the_panel_and_before_the_selection),
        ("20: ноль и фокус", the_button_leaves_with_its_last_card_and_gives_the_keyboard_back),
        ("20: перенос под отбором", moving_and_dragging_work_under_my_turn),
        ("20: свой режим и только чтение", the_own_mode_and_a_read_only_board_have_neither_button),
        ("21: строка «Ход»", the_panel_shows_the_named_turn_under_the_priority),
        ("21: закрытая — без хода", a_closed_ticket_has_no_turn_line),
        ("21: заход меняет открытую панель", a_pass_updates_the_turn_in_the_open_panel),
        ("22: услышанное решает сразу", a_word_heard_judges_the_turn_again_and_the_next_pass_agrees),
        ("22: то же слово не снимает", what_the_file_already_has_keeps_the_mark),
        ("22: то же слово коллеги не снимает", a_colleagues_word_already_in_the_file_keeps_its_mark),
        ("22: слово без даты", a_word_without_a_date_gives_way_to_anything_heard),
        ("23: подпись у заметок", the_notes_say_where_they_go),
        ("23: только чтение", a_read_only_board_does_not_promise_the_base),
        ("24: перерисованы только изменившиеся", a_pass_redraws_only_the_cards_whose_mark_changed),
        ("24: отметка — не правка", whose_turn_is_not_an_edit),
    ]);
}
