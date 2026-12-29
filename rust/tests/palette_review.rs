//! Быстрый поиск поверх доски (1.4.0): что нашли рецензенты — номер важнее упоминаний, поздний ответ закрытому слою, просмотр после смены
//! учётной записи, и то, что проверки не видели: что нарисовано, мышь, прокрутка к выбранной, доска, менявшаяся под закрытым слоем.

mod common;
#[path = "common/palette_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, posted, wait_posted};
use kit::*;
use look::{Rect, Role, click_at, find, one, place, rect};
use serde_json::json;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use std::time::{Duration, Instant};
use world::{Env, board_picture, card_key, row, run};

const HINT: &str = "Карточки доски и база знаний — сразу, заявки Интрасервиса — через полсекунды.\nНомер или ссылка — сама заявка. Условия — прямо в строке: исп: я, статус: закрытые, сервис: печать, с: 01.11.2026.";

/// Сервер отдаёт 702185 и 702186, карточек с такими словами на доске нет.
fn found_env(name: &str, jobs: &Jobs) -> Env {
    boot(name, jobs, Setup { rows: vec![702185, 702186], ..Setup::default() })
}

fn searched(e: &Env) {
    open(e);
    paste(e, "принтер");
    answered(e);
}

/// Карточка, в заметке которой упомянут чужой номер.
fn mentions(n: i32, other: i32) -> serde_json::Value {
    card(n, "Inbox", "Похожая", json!({"Notes": [{"Id": card_key(n + 5000), "Text": format!("дубль {other}")}]}))
}

fn comment(e: &Env, id: i32, text: &str) {
    let life = json!({"TaskLifetimes": [{"Date": "2026-10-05T09:30:00", "EditorId": 1, "Editor": "Сидоров С.", "Comments": text}],
        "Statuses": [], "Paginator": {"Count": 1, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(id, life.to_string());
}

fn hold(e: &Env, path: &str) {
    e.world.holds.lock().unwrap().push(path.into());
}

fn release(e: &Env) {
    e.world.holds.lock().unwrap().clear();
}

/// Текст нарисован: такой элемент виден на экране.
fn drawn(e: &Env, text: &str) -> bool {
    !find(&e.app.window, text, Role::Text).is_empty()
}

#[track_caller]
fn is_drawn(e: &Env, text: &str) {
    e.wait(&format!("на экране «{text}»"), || drawn(e, text));
}

fn number_at(e: &Env, i: i32) -> String {
    usize::try_from(i).ok().and_then(|i| rows(e).get(i).map(|r| r.number.to_string())).unwrap_or_default()
}

#[track_caller]
fn finder_shows(e: &Env, number: i32) {
    e.wait("окно поиска показало заявку", || {
        !is_open(e) && e.app.finder.window().is_visible() && e.app.finder.get_preview_title().starts_with(&format!("#{number}"))
    });
}

// ---------- номер ----------

fn a_number_selects_its_own_card_not_the_ones_that_mention_it(jobs: &Jobs) {
    let mut cards: Vec<_> = (911..918).map(|n| mentions(n, 702185)).collect();
    cards.push(card(702185, "Waiting", "Та самая", json!({})));
    let e = boot("r-number-card", jobs, Setup { cards, ..Setup::default() });
    open(&e);
    paste(&e, "702185");
    assert_eq!((selected(&e), number_at(&e, 1).as_str()), (1, "#702185"), "сама карточка — первой: {:?}", shape(&e));
    press(&e, Key::Return);
    assert_eq!(e.app.window.get_selected_key(), card_key(702185).as_str(), "и открыта она");
}

fn a_number_off_the_board_waits_for_its_ticket(jobs: &Jobs) {
    let e = boot("r-number-wait", jobs, Setup { cards: vec![mentions(911, 702185)], ..Setup::default() });
    e.world.cards.lock().unwrap().push(row(702185));
    open(&e);
    hold(&e, "/api/task/702185");
    paste(&e, "702185");
    assert_eq!(selected(&e), -1, "карточка лишь упоминает номер — сама не выбирается: {:?}", shape(&e));
    release(&e);
    answered(&e);
    assert_eq!(number_at(&e, selected(&e)), "#702185", "пришла — выбрана она: {:?}", shape(&e));
    paste(&e, "7021850");
    answered(&e);
    paste(&e, "702185");
    press(&e, Key::Return);
    finder_shows(&e, 702185);
}

fn a_number_that_is_no_ticket_leaves_the_first_row(jobs: &Jobs) {
    let e = boot("r-number-none", jobs, Setup { cards: vec![mentions(911, 702999)], ..Setup::default() });
    open(&e);
    paste(&e, "702999");
    answered(&e);
    assert_eq!(number_at(&e, selected(&e)), "#911", "такой заявки нет — первая строка: {:?}", shape(&e));
}

fn an_answer_after_esc_or_under_a_question_opens_nothing(jobs: &Jobs) {
    for question in [false, true] {
        let e =
            boot(&format!("r-late-{question}"), jobs, Setup { cards: vec![card(905, "Inbox", "Другое", json!({}))], ..Setup::default() });
        e.world.cards.lock().unwrap().push(row(702185));
        e.app.window.invoke_select(card_key(905).into());
        open(&e);
        hold(&e, "/api/task/702185");
        paste(&e, "702185");
        press(&e, Key::Return);
        if question {
            e.app.window.invoke_delete_card();
            assert!(e.app.window.get_dialog_open(), "проверка сама: вопрос поверх слоя");
        } else {
            press(&e, Key::Escape);
        }
        release(&e);
        answered(&e);
        assert!(!e.app.finder.window().is_visible(), "вопрос {question}: ответ окна не открывает");
        assert_eq!((is_open(&e), e.app.window.get_dialog_open()), (question, question));
    }
}

fn enter_on_one_number_does_not_open_the_next(jobs: &Jobs) {
    let e = found_env("r-next-number", jobs);
    open(&e);
    hold(&e, "/api/task/70218");
    paste(&e, "702185");
    press(&e, Key::Return);
    paste(&e, "702186");
    release(&e);
    answered(&e);
    assert!(is_open(&e) && !e.app.finder.window().is_visible(), "вторую открыть не просили");
}

fn enter_after_an_error_asks_again_and_opens(jobs: &Jobs) {
    let e = found_env("r-retry", jobs);
    e.world.errors.lock().unwrap().insert(702185, 500);
    open(&e);
    paste(&e, "702185");
    e.wait("ошибка в списке", || shape(&e).iter().any(|r| r.contains("500")));
    e.world.errors.lock().unwrap().clear();
    press(&e, Key::Return);
    finder_shows(&e, 702185);
}

// ---------- открыть и закрыть ----------

fn a_held_ctrl_k_does_not_blink(jobs: &Jobs) {
    let e = found_env("r-held", jobs);
    let w = e.app.window.window();
    w.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    w.dispatch_event(WindowEvent::KeyPressed { text: "k".into() });
    for i in 0..3 {
        assert!(is_open(&e), "повтор {i}: открыт");
        w.dispatch_event(WindowEvent::KeyPressRepeated { text: "k".into() });
        slint::platform::update_timers_and_animations();
    }
    assert!(is_open(&e), "клавишу держат — слой остаётся открыт");
    w.dispatch_event(WindowEvent::KeyReleased { text: "k".into() });
    w.dispatch_event(WindowEvent::KeyPressed { text: "k".into() });
    assert!(!is_open(&e));
    w.dispatch_event(WindowEvent::KeyPressRepeated { text: "k".into() });
    assert!(!is_open(&e), "и закрытый не открывается повтором");
    w.dispatch_event(WindowEvent::KeyReleased { text: "k".into() });
    w.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
}

fn clicks_and_shift_tab_inside_keep_the_layer_and_the_line(jobs: &Jobs) {
    let e = found_env("r-inside", jobs);
    searched(&e);
    let r = place(&e.app.window, "Быстрый поиск", Role::Search);
    for (what, x, y) in [
        ("просмотр", r.right() - 100.0, r.y + 200.0),
        ("подвал", r.right() - 60.0, r.bottom() - 10.0),
        ("шапка", r.right() - 24.0, r.y + 10.0),
    ] {
        click_at(e.app.window.window(), x, y);
        assert!(is_open(&e), "щелчок: {what} — слой открыт");
    }
    press(&e, Key::Backtab);
    press(&e, "щ");
    assert_eq!(line(&e), "принтерщ", "Shift+Tab из строки не уводит");
}

fn the_wheel_beside_the_layer_does_not_scroll_the_board(jobs: &Jobs) {
    let cards = (900..930).map(|n| card(n, "Inbox", &format!("Карточка {n}"), json!({}))).collect();
    let e = boot("r-wheel", jobs, Setup { cards, ..Setup::default() });
    open(&e);
    let first = || place(&e.app.window, "#900 Карточка 900", Role::ListItem);
    let before = first();
    let position = LogicalPosition::new(60.0, 600.0);
    look::move_to(e.app.window.window(), position.x, position.y);
    e.app.window.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -40.0 });
    assert_eq!(first(), before, "доска под слоем стоит");
    press(&e, Key::Escape);
    look::move_to(e.app.window.window(), position.x, position.y);
    e.app.window.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -40.0 });
    assert_ne!(first(), before, "проверка сама: без слоя колесо крутит колонку");
}

fn a_double_click_opens_the_row(jobs: &Jobs) {
    let e = found_env("r-double", jobs);
    searched(&e);
    let (x, y) = place(&e.app.window, "#702186 Заявка 702186", Role::ListItem).centre();
    look::double_click(e.app.window.window(), x, y);
    finder_shows(&e, 702186);
}

fn a_card_picked_elsewhere_closes_the_layer(jobs: &Jobs) {
    let e = boot("r-picked", jobs, Setup { cards: vec![card(905, "Inbox", "Другое", json!({}))], ..Setup::default() });
    open(&e);
    e.app.window.invoke_select(card_key(905).into());
    assert!(!is_open(&e), "карточку выбрали (уведомление, «Открыть на доске») — её и видно");
}

fn a_board_changed_under_a_closed_layer_is_shown_as_it_is(jobs: &Jobs) {
    let cards = vec![card(901, "Inbox", "Принтер", json!({})), card(902, "Inbox", "Принтер два", json!({}))];
    let e = boot("r-changed", jobs, Setup { cards, rows: vec![900], ..Setup::default() });
    searched(&e);
    press(&e, Key::Escape);
    let w = &e.app.window;
    w.invoke_select(card_key(901).into());
    w.invoke_shift(1);
    w.invoke_select(card_key(902).into());
    w.invoke_delete_card();
    w.invoke_dialog_accept();
    open(&e);
    let cards: Vec<_> = rows(&e)
        .iter()
        .filter(|r| !r.place.is_empty() && r.number != "#900")
        .map(|r| (r.number.to_string(), r.place.to_string()))
        .collect();
    assert_eq!(cards, [("#901".to_string(), "В работе".to_string())], "перенесённая — в новой колонке, удалённой нет");
}

fn enter_brings_a_card_below_the_fold_into_view(jobs: &Jobs) {
    let mut cards: Vec<_> = (900..930).map(|n| card(n, "Inbox", &format!("Карточка {n}"), json!({}))).collect();
    cards.push(card(950, "Inbox", "Принтер", json!({})));
    let e = boot("r-reveal", jobs, Setup { cards, rows: vec![], ..Setup::default() });
    let seen = || !find(&e.app.window, "#950 Принтер", Role::ListItem).is_empty();
    assert!(!seen(), "проверка сама: карточка ниже видимого");
    searched(&e);
    press(&e, Key::Return);
    assert!(!is_open(&e));
    e.wait("карточка подведена под глаза", seen);
}

// ---------- список ----------

/// Строка списка с этим номером на экране целиком, внутри слоя.
fn row_in_view(e: &Env, n: i32) -> bool {
    let layer = place(&e.app.window, "Быстрый поиск", Role::Search);
    let inside = |r: &Rect| r.h > 30.0 && r.y >= layer.y + 50.0 && r.bottom() <= layer.bottom() - 34.0;
    find(&e.app.window, &format!("#{n} Заявка {n}"), Role::ListItem).iter().map(rect).any(|r| inside(&r))
}

fn the_list_follows_the_selected_row(jobs: &Jobs) {
    let e = boot("r-scroll", jobs, Setup { rows: (900..940).collect(), ..Setup::default() });
    searched(&e);
    assert!(!row_in_view(&e, 925), "проверка сама: дальняя строка ниже видимого");
    for _ in 0..3 {
        press(&e, Key::PageDown);
    }
    let n: i32 = number_at(&e, selected(&e)).trim_start_matches('#').parse().unwrap();
    assert_eq!(n, 924);
    e.wait("выбранная — под глазами", || row_in_view(&e, n));
    press(&e, Key::Escape);
    open(&e);
    e.wait("и после закрытия — тоже", || row_in_view(&e, n));
    for _ in 0..3 {
        press(&e, Key::PageUp);
    }
    e.wait("вверх — с заголовком", || row_in_view(&e, 900) && drawn(&e, "Интрасервис · 40"));
    press(&e, Key::PageDown);
    press(&e, Key::PageDown);
    e.wait("снова внизу", || !row_in_view(&e, 900));
    paste(&e, "сканер");
    answered(&e);
    e.wait("новый список — сверху", || row_in_view(&e, 900));
}

fn everything_said_is_on_the_screen(jobs: &Jobs) {
    let cards = (1..=7).map(|n| card(910 + n, "InProgress", &format!("Принтер {n}"), json!({}))).collect();
    let e = boot("r-drawn", jobs, Setup { cards, rows: vec![702185, 702186], ..Setup::default() });
    comment(&e, 702185, "Переустановил драйвер");
    open(&e);
    is_drawn(&e, HINT);
    hold(&e, "/api/tasklifetime?taskid=702185");
    paste(&e, "принтер исп: я");
    answered(&e);
    for text in ["На доске · 7", "Интрасервис · 2", "ещё 1 — уточните слова", "Исполнитель: я", "В работе"]
    {
        is_drawn(&e, text);
    }
    assert!(!drawn(&e, HINT), "строка не пуста — подсказки нет");
    for _ in 0..6 {
        press(&e, Key::DownArrow);
    }
    assert_eq!(number_at(&e, selected(&e)), "#702185", "проверка сама");
    is_drawn(&e, "читаю…");
    is_drawn(&e, "#702185 Заявка 702185");
    release(&e);
    is_drawn(&e, "Последний комментарий · Сидоров С. · 05.10.2026 09:30");
    for text in ["Переустановил драйвер", "Описание заявки 702185.", "нет в базе"] {
        is_drawn(&e, text);
    }
    assert!(!drawn(&e, "читаю…"), "прочитано");
    let meta = e.app.window.get_palette().meta.to_string();
    assert!(!meta.is_empty());
    is_drawn(&e, &meta);
    ctrl(&e, "b");
    is_drawn(&e, "На доске, во «Входящих»");
    e.world.errors.lock().unwrap().insert(702186, 500);
    press(&e, Key::DownArrow);
    e.wait("не прочиталась — сказано на экране", || {
        let failed = e.app.window.get_palette().failed.to_string();
        !failed.is_empty() && drawn(&e, &failed)
    });
    paste(&e, "принтер статус: ъъъ");
    e.wait("непонятое условие — на экране", || shape(&e).iter().any(|r| r.starts_with("2 Статус: «ъъъ»")));
    let why = rows(&e).iter().find(|r| r.kind == 2 && r.title.starts_with("Статус")).unwrap().title.to_string();
    is_drawn(&e, &why);
}

/// Самая тёмная точка строки: бледная строка светлее обычной.
fn darkest(r: Rect) -> u32 {
    let (picture, width) = board_picture();
    let mut dark = u32::MAX;
    for y in r.y as usize..r.bottom() as usize {
        for x in r.x as usize..r.right() as usize {
            let p = picture[y * width + x];
            dark = dark.min(p.red as u32 + p.green as u32 + p.blue as u32);
        }
    }
    dark
}

/// Есть ли в месте точка такого рода.
fn has(r: Rect, kind: impl Fn(i32, i32, i32) -> bool) -> bool {
    let (picture, width) = board_picture();
    (r.y as usize..r.bottom() as usize)
        .flat_map(|y| (r.x as usize..r.right() as usize).map(move |x| y * width + x))
        .any(|i| kind(picture[i].red.into(), picture[i].green.into(), picture[i].blue.into()))
}

fn base_marks_have_their_colours_and_old_rows_are_pale(jobs: &Jobs) {
    let e = found_env("r-colours", jobs);
    searched(&e);
    let mark = |text: &str| place(&e.app.window, text, Role::Text);
    let green = |r: i32, g: i32, b: i32| g > r + 40 && g > b + 40;
    let brown = |r: i32, g: i32, b: i32| r > b + 60 && r > g + 30;
    is_drawn(&e, "нет в базе");
    assert!(!has(find(&e.app.window, "нет в базе", Role::Text).iter().map(rect).next().unwrap(), |r, g, b| green(r, g, b)
        || brown(r, g, b)));
    ctrl(&e, "e");
    is_drawn(&e, "в базе");
    assert!(has(mark("в базе"), green), "свежая — зелёным");
    for r in e.world.rows.lock().unwrap().iter_mut() {
        r.changed = "2026-10-20T12:00:00+03:00".into();
    }
    paste(&e, "принтеры");
    answered(&e);
    is_drawn(&e, "в базе устарела");
    assert!(has(mark("в базе устарела"), brown), "устарела — жёлтым");
    let second = || place(&e.app.window, "#702186 Заявка 702186", Role::ListItem);
    let before = darkest(second());
    hold(&e, "/api/task?");
    paste(&e, "принтер");
    e.wait("прежние строки бледны", || rows(&e).iter().any(|r| r.stale));
    assert!(darkest(second()) > before + 150, "бледная: {} и {before}", darkest(second()));
}

// ---------- действия и просмотр ----------

fn a_ticket_added_by_its_own_words_moves_to_the_board_group(jobs: &Jobs) {
    let e = found_env("r-add-group", jobs);
    comment(&e, 702185, "Переустановил драйвер");
    open(&e);
    paste(&e, "заявка 702185");
    answered(&e);
    e.wait("просмотр прочитан", || !e.app.window.get_palette().note.is_empty());
    ctrl(&e, "b");
    assert_eq!(shape(&e)[..2], ["0 На доске · 1".to_string(), "1 #702185 Заявка 702185".to_string()], "{:?}", shape(&e));
    assert_eq!(rows(&e).iter().filter(|r| r.number == "#702185").count(), 1, "и не повторена среди найденных");
    let p = e.app.window.get_palette();
    assert_eq!((p.selected, p.said.as_str()), (1, "На доске, во «Входящих»"), "выбор и сказанное — о ней же");
    assert_eq!(p.note, "Переустановил драйвер", "просмотр не перечитывается");
    assert_eq!(p.open_label, "Открыть на доске");
}

fn a_late_read_of_another_row_is_not_shown(jobs: &Jobs) {
    let e = found_env("r-late-read", jobs);
    comment(&e, 702185, "о первой");
    comment(&e, 702186, "о второй");
    hold(&e, "/api/tasklifetime?taskid=702185");
    searched(&e);
    e.wait("первая спрошена", || e.count("/api/tasklifetime?taskid=702185") == 1);
    press(&e, Key::DownArrow);
    e.wait("вторая прочитана", || e.app.window.get_palette().note == "о второй");
    e.wait("пометки базы", || rows(&e).iter().any(|r| r.place == "нет в базе"));
    let since = posted();
    release(&e);
    wait_posted("поздний ответ о первой", since, 1, Duration::from_secs(6));
    e.wait("разобран", || e.jobs.lock().unwrap().is_empty());
    assert_eq!(e.app.window.get_palette().note, "о второй", "под второй — её комментарий");
}

fn a_read_ticket_is_not_read_twice(jobs: &Jobs) {
    let e = found_env("r-cached", jobs);
    comment(&e, 702185, "о первой");
    comment(&e, 702186, "о второй");
    searched(&e);
    e.wait("первая прочитана", || e.app.window.get_palette().note == "о первой");
    press(&e, Key::DownArrow);
    e.wait("вторая прочитана", || e.app.window.get_palette().note == "о второй");
    press(&e, Key::UpArrow);
    let p = e.app.window.get_palette();
    assert_eq!((p.note.as_str(), p.busy), ("о первой", false), "сразу, из памяти, и не читается");
    e.fence();
    assert_eq!(e.count("/api/tasklifetime?taskid=702185"), 1);
}

fn another_account_empties_the_preview(jobs: &Jobs) {
    let e = found_env("r-account", jobs);
    comment(&e, 702185, "тайна прежнего сервера");
    searched(&e);
    e.wait("просмотр прочитан", || !e.app.window.get_palette().note.is_empty());
    ctrl(&e, Key::Return);
    e.wait("сказано", || e.app.window.get_palette().said.contains("в буфере"));
    e.app.use_client(None);
    let p = e.app.window.get_palette();
    assert_eq!(p.said, "", "и сказанное — о прежнем сервере");
    assert_eq!((p.title.as_str(), p.description.as_str(), p.note.as_str(), p.busy), ("", "", "", false), "о прежней заявке — ничего");
}

fn an_export_from_the_search_window_updates_the_marks(jobs: &Jobs) {
    let e = found_env("r-window-export", jobs);
    e.app.finder.set_folder(e.base.display().to_string().into());
    e.listed("принтер", 2);
    e.app.finder.invoke_pick(0, false, false);
    e.previewed();
    searched(&e);
    e.wait("в базе её нет", || rows(&e).iter().any(|r| r.number == "#702185" && r.place == "нет в базе"));
    e.app.finder.invoke_export_selected();
    e.worked();
    e.wait("и пометка здесь сменилась", || rows(&e).iter().any(|r| r.number == "#702185" && r.place == "в базе"));
}

#[track_caller]
fn buttons(e: &Env) -> [bool; 4] {
    ["На доску (Ctrl+B)", "В базу знаний (Ctrl+E)", "Спросить базу знаний (Ctrl+Enter)", "В Интрасервисе (Ctrl+O)"]
        .map(|b| one(&e.app.window, b, Role::Button).accessible_enabled() == Some(true))
}

fn buttons_are_enabled_only_when_they_can_work(jobs: &Jobs) {
    let e = boot("r-buttons", jobs, Setup { cards: vec![numberless(7, "Принтер", json!({}))], rows: vec![702185], ..Setup::default() });
    searched(&e);
    assert_eq!(buttons(&e), [false; 4], "без номера — ничего из этого");
    press(&e, Key::DownArrow);
    assert_eq!(buttons(&e), [true; 4], "найденная — всё");
    hold(&e, "/api/task/702185");
    ctrl(&e, Key::Return);
    assert_eq!(buttons(&e), [true, false, false, true], "готовится запрос — базы знаний ждут его");
    press(&e, Key::DownArrow);
    release(&e);
    e.wait("готово — о какой заявке, сказано", || {
        e.app.window.get_palette().said.starts_with("#702185: запрос агенту в буфере")
    });
    let e = boot("r-buttons-ro", jobs, Setup { rows: vec![702185], owner: false, ..Setup::default() });
    searched(&e);
    assert_eq!(buttons(&e), [false, false, true, true], "только чтение — ни карточки, ни файла");
}

// ---------- проверка ведущего ----------

fn looking_at_another_row_cancels_the_promised_opening(jobs: &Jobs) {
    for (i, by_mouse) in [false, true].into_iter().enumerate() {
        let e = boot(&format!("r-look-{i}"), jobs, Setup { cards: vec![mentions(911, 702185)], ..Setup::default() });
        e.world.cards.lock().unwrap().push(row(702185));
        open(&e);
        hold(&e, "/api/task/702185");
        paste(&e, "702185");
        press(&e, Key::Return);
        if by_mouse {
            // карточка под слоем зовётся так же — строка списка ниже её
            let both = find(&e.app.window, "#911 Похожая", Role::ListItem);
            let (x, y) = both.iter().map(rect).find(|r| r.h < 40.0).expect("строка списка").centre();
            click_at(e.app.window.window(), x, y);
        } else {
            press(&e, Key::DownArrow);
        }
        assert_eq!(number_at(&e, selected(&e)), "#911", "проверка сама: смотрят другую");
        release(&e);
        answered(&e);
        assert!(is_open(&e) && !e.app.finder.window().is_visible(), "ничего само не открылось");
        assert_eq!(e.app.window.get_selected_key(), "", "и карточка на доске не выбрана");
        assert_eq!(number_at(&e, selected(&e)), "#911", "выбор — где его оставили");
    }
}

fn a_failed_number_is_retried_even_when_a_card_mentions_it(jobs: &Jobs) {
    let e = boot("r-retry-mention", jobs, Setup { cards: vec![mentions(911, 702185)], ..Setup::default() });
    e.world.cards.lock().unwrap().push(row(702185));
    e.world.errors.lock().unwrap().insert(702185, 500);
    open(&e);
    paste(&e, "702185");
    e.wait("ошибка в списке", || shape(&e).iter().any(|r| r.contains("500")));
    assert_eq!(selected(&e), -1, "карточка, что лишь упоминает номер, и теперь сама не выбирается");
    e.world.errors.lock().unwrap().clear();
    press(&e, Key::Return);
    finder_shows(&e, 702185);
}

fn a_failed_preview_is_read_again_on_reopening_and_on_a_new_line(jobs: &Jobs) {
    let e =
        boot("r-preview-retry", jobs, Setup { cards: vec![card(901, "Inbox", "Принтер", json!({}))], rows: vec![], ..Setup::default() });
    comment(&e, 901, "прочитано");
    let failed = |e: &Env| !e.app.window.get_palette().failed.is_empty();
    for (i, how) in ["открыли снова", "дописали строку"].into_iter().enumerate() {
        e.world.errors.lock().unwrap().insert(901, 500);
        if !is_open(&e) {
            open(&e);
        }
        paste(&e, if i == 0 { "принт" } else { "прин" });
        e.wait(&format!("{how}: не прочиталась"), || failed(&e));
        e.world.errors.lock().unwrap().clear();
        if i == 0 {
            press(&e, Key::Escape);
            open(&e);
        } else {
            press(&e, "т");
        }
        e.wait(&format!("{how}: прочитана"), || e.app.window.get_palette().note == "прочитано");
        assert!(!failed(&e));
        // к следующему кругу — просмотр другой: снова та же карточка читается заново
        paste(&e, "ъ");
    }
}

fn an_old_preview_is_read_again_on_reopening(jobs: &Jobs) {
    let e = boot("r-preview-old", jobs, Setup { cards: vec![card(901, "Inbox", "Принтер", json!({}))], rows: vec![], ..Setup::default() });
    comment(&e, 901, "вчерашний");
    searched(&e);
    e.wait("прочитана", || e.app.window.get_palette().note == "вчерашний");
    comment(&e, 901, "сегодняшний");
    press(&e, Key::Escape);
    open(&e);
    e.fence();
    assert_eq!(e.app.window.get_palette().note, "вчерашний", "только что прочитанное не перечитывается");
    press(&e, Key::Escape);
    e.app.use_text_ttl(Duration::ZERO);
    open(&e);
    e.wait("старое — перечитано", || e.app.window.get_palette().note == "сегодняшний");
}

fn a_result_that_came_to_a_closed_layer_is_said_on_reopening(jobs: &Jobs) {
    let e = boot("r-said", jobs, Setup { cards: vec![card(702185, "Inbox", "Та самая", json!({}))], ..Setup::default() });
    open(&e);
    paste(&e, "702185");
    e.wait("просмотр прочитан", || !e.app.window.get_palette().busy);
    e.world.errors.lock().unwrap().insert(702185, 500);
    hold(&e, "/api/task/702185");
    ctrl(&e, "e");
    press(&e, Key::Escape);
    release(&e);
    // присылают окну и другие потоки (указатель базы): по счёту посылок итог не узнать — слой открывают, пока он не сказан. Разбирают пришедшее,
    // только пока слой закрыт
    let until = Instant::now() + Duration::from_secs(6);
    let said = loop {
        e.wait("пришедшее разобрано", || e.jobs.lock().unwrap().is_empty());
        open(&e);
        let said = e.app.window.get_palette().said.to_string();
        if said.contains("500") || Instant::now() > until {
            break said;
        }
        press(&e, Key::Escape);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(said.contains("500"), "чем кончилась выгрузка — сказано: «{said}»");
    press(&e, "0");
    assert_eq!(e.app.window.get_palette().said, "", "новая строка — прежнее сказанное ни к чему");
}

fn another_preview_starts_from_its_top(jobs: &Jobs) {
    let long = "Не печатает с утра.\n".repeat(60);
    let cards = (1..=2).map(|n| card(900 + n, "Inbox", &format!("Принтер {n}"), json!({"Description": long}))).collect();
    let e = boot("r-top", jobs, Setup { cards, rows: vec![], ..Setup::default() });
    e.app.use_client(None);
    open(&e);
    paste(&e, "принтер");
    is_drawn(&e, "#901 Принтер 1");
    let r = place(&e.app.window, "Быстрый поиск", Role::Search);
    let position = LogicalPosition::new(r.right() - 100.0, r.y + 200.0);
    look::move_to(e.app.window.window(), position.x, position.y);
    e.app.window.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -300.0 });
    slint::platform::update_timers_and_animations();
    assert!(!drawn(&e, "#901 Принтер 1"), "проверка сама: просмотр прокручен");
    press(&e, Key::DownArrow);
    is_drawn(&e, "#902 Принтер 2");
}

// ---------- что нашли мутанты и подложенные ошибки ----------

fn typing_shows_the_new_list_from_its_top(jobs: &Jobs) {
    // карточка доски остаётся выбранной и после правки: сама она список к началу не вернёт
    let cards = vec![card(950, "Inbox", "Принтеры", json!({}))];
    let e = boot("r-list-top", jobs, Setup { cards, rows: (900..940).collect(), ..Setup::default() });
    searched(&e);
    let (x, y) = place(&e.app.window, "#903 Заявка 903", Role::ListItem).centre();
    let position = LogicalPosition::new(x, y);
    look::move_to(e.app.window.window(), x, y);
    e.app.window.window().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -300.0 });
    slint::platform::update_timers_and_animations();
    assert!(!row_in_view(&e, 900), "проверка сама: список прокручен");
    assert_eq!(selected(&e), 1, "проверка сама: выбрана карточка доски");
    press(&e, "ы");
    answered(&e);
    e.wait("список сверху", || row_in_view(&e, 900));
}

fn enter_while_the_answer_is_on_its_way_does_not_ask_twice(jobs: &Jobs) {
    let e = found_env("r-once", jobs);
    open(&e);
    hold(&e, "/api/task?");
    paste(&e, "принтер");
    e.wait("запрос дошёл", || e.lists().len() == 1);
    press(&e, Key::Return);
    release(&e);
    answered(&e);
    e.fence();
    assert_eq!(e.lists().len(), 1, "второй раз не спрошено");
}

fn a_card_without_a_link_says_so(jobs: &Jobs) {
    let e = boot("r-no-link", jobs, Setup { cards: vec![numberless(7, "Принтер", json!({}))], rows: vec![], ..Setup::default() });
    searched(&e);
    ctrl(&e, "o");
    let p = e.app.window.get_palette();
    assert_eq!((p.said.as_str(), p.busy), ("у заявки нет ссылки", false), "и читать у неё нечего");
}

fn what_was_said_goes_with_its_row_unless_it_still_runs(jobs: &Jobs) {
    let e = found_env("r-said-row", jobs);
    searched(&e);
    e.wait("просмотр прочитан", || !e.app.window.get_palette().busy);
    let said = || e.app.window.get_palette().said.to_string();
    hold(&e, "/api/task/702185");
    ctrl(&e, Key::Return);
    press(&e, Key::DownArrow);
    assert_eq!(said(), "готовлю запрос агенту…", "ещё идёт — видно и на другой строке");
    release(&e);
    e.wait("готово", || said().starts_with("#702185: "));
    press(&e, Key::UpArrow);
    assert_eq!(said(), "", "готово и прочитано — у другой строки его нет");
}

#[test]
fn what_the_reviewers_found() {
    run(&[
        ("номер: своя карточка, а не упоминания", a_number_selects_its_own_card_not_the_ones_that_mention_it),
        ("номер не на доске: ждёт заявку", a_number_off_the_board_waits_for_its_ticket),
        ("номера нет: первая строка", a_number_that_is_no_ticket_leaves_the_first_row),
        ("ответ после Esc и под вопросом", an_answer_after_esc_or_under_a_question_opens_nothing),
        ("Enter на одном номере не открывает другой", enter_on_one_number_does_not_open_the_next),
        ("Enter после ошибки", enter_after_an_error_asks_again_and_opens),
        ("Ctrl+K держат", a_held_ctrl_k_does_not_blink),
        ("щелчки и Shift+Tab внутри", clicks_and_shift_tab_inside_keep_the_layer_and_the_line),
        ("колесо мимо слоя", the_wheel_beside_the_layer_does_not_scroll_the_board),
        ("двойной щелчок", a_double_click_opens_the_row),
        ("карточку выбрали извне", a_card_picked_elsewhere_closes_the_layer),
        ("доска менялась под закрытым", a_board_changed_under_a_closed_layer_is_shown_as_it_is),
        ("Enter подводит карточку", enter_brings_a_card_below_the_fold_into_view),
        ("список за выбранной", the_list_follows_the_selected_row),
        ("всё сказанное нарисовано", everything_said_is_on_the_screen),
        ("цвета пометок, бледные строки", base_marks_have_their_colours_and_old_rows_are_pale),
        ("Ctrl+B: в группу «На доске»", a_ticket_added_by_its_own_words_moves_to_the_board_group),
        ("поздний просмотр", a_late_read_of_another_row_is_not_shown),
        ("прочитанная — из памяти", a_read_ticket_is_not_read_twice),
        ("другая учётная запись: просмотр пуст", another_account_empties_the_preview),
        ("выгрузка из окна поиска", an_export_from_the_search_window_updates_the_marks),
        ("кнопки", buttons_are_enabled_only_when_they_can_work),
        ("смотрят другую — номер сам не открывается", looking_at_another_row_cancels_the_promised_opening),
        ("номер не прочитался, а карточка его упоминает", a_failed_number_is_retried_even_when_a_card_mentions_it),
        ("непрочитанный просмотр — снова", a_failed_preview_is_read_again_on_reopening_and_on_a_new_line),
        ("старый просмотр — снова", an_old_preview_is_read_again_on_reopening),
        ("итог закрытому слою", a_result_that_came_to_a_closed_layer_is_said_on_reopening),
        ("просмотр другой — сверху", another_preview_starts_from_its_top),
        ("набрали — список сверху", typing_shows_the_new_list_from_its_top),
        ("ответ в пути — Enter не спрашивает снова", enter_while_the_answer_is_on_its_way_does_not_ask_twice),
        ("у карточки нет ссылки", a_card_without_a_link_says_so),
        ("сказанное — у своей строки", what_was_said_goes_with_its_row_unless_it_still_runs),
    ]);
}
