//! `Tab`, `Shift+Tab`, `Enter`, `Space` и `Esc` под вопросом поверх доски (1.13.0, проверка 28 из docs/HISTORY.md «1.13.0»): обход
//! ходит только по кнопкам вопроса, набранное до доски не доходит, кнопку в фокусе видно. Один `#[test]`, разделы — как в
//! `board_panel.rs`. Порядок кнопок не закреплён: какая первая, проверка узнаёт по тому, что изменилось на экране.

mod common;
#[path = "common/board_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::Jobs;
use kit::{Kit, Section, card, id, json, open, run_sections};
use look::{Rect, Role, click_at, find, input_with, key, place};
use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};

const DESCRIPTION: &str = "Не печатает с утра";

/// Карточка, открытая в панели, курсор — в описании, и вопрос об удалении поверх.
#[track_caller]
fn asked(name: &str) -> Kit {
    let extra = format!(r#", "Description": "{DESCRIPTION}""#);
    let k = open(name, &json(&[card(1, "Принтер", "Inbox", &extra)]), None);
    k.select(&id(1));
    let (x, y) = input_with(&k.app.window, DESCRIPTION).centre();
    click_at(k.w(), x, y);
    k.app.window.invoke_delete_card();
    settle();
    assert!(k.app.window.get_dialog_open(), "проверка сама: вопрос задан");
    k
}

fn settle() {
    std::thread::sleep(std::time::Duration::from_millis(20));
    slint::platform::update_timers_and_animations();
}

/// `Shift+Tab`: клавиша при зажатом Shift.
fn back_tab(k: &Kit) {
    k.w().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    key(k.w(), Key::Backtab, false);
    k.w().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
}

fn tabs(k: &Kit, n: usize) {
    for _ in 0..n {
        k.key(Key::Tab);
    }
}

fn button(k: &Kit, name: &str) -> Rect {
    assert_eq!(find(&k.app.window, name, Role::Button).len(), 1, "кнопка «{name}» на экране");
    place(&k.app.window, name, Role::Button)
}

/// Как кнопка нарисована сейчас, с полем в 3 точки вокруг (рамка фокуса бывает и снаружи).
fn picture(k: &Kit, r: Rect) -> Vec<(u8, u8, u8)> {
    let screen = k.screen();
    let (left, top) = ((r.x - 3.0).max(0.0) as usize, (r.y - 3.0).max(0.0) as usize);
    let (right, bottom) = ((r.right() + 3.0) as usize, (r.bottom() + 3.0) as usize);
    (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))).map(|(x, y)| screen.at(x as f32, y as f32)).collect()
}

/// Под вопросом ничего не набралось.
#[track_caller]
fn nothing_typed(k: &Kit, after: &str) {
    assert_eq!(k.app.window.get_search_text(), "", "{after}: набранное не попало в поиск по доске");
    assert_eq!(k.app.window.get_description_text(), DESCRIPTION, "{after}: и в поле панели");
}

/// Вопрос закрыт, карточка цела или удалена, клавиши доски снова слышны.
#[track_caller]
fn answered(k: &Kit, deleted: bool, how: &str) {
    settle();
    assert!(!k.app.window.get_dialog_open(), "{how}: вопрос закрыт");
    assert_eq!(k.column(0).len(), usize::from(!deleted), "{how}: карточка {}", if deleted { "удалена" } else { "цела" });
    k.key("n");
    assert!(k.app.capture.window().is_visible(), "{how}: после ответа клавиши доски слышны");
}

fn typing_after_tab_never_reaches_the_board(_: &Jobs) {
    let k = asked("q-typed");
    for n in 1..=8 {
        k.key(Key::Tab);
        k.key("щ");
        nothing_typed(&k, &format!("Tab × {n}"));
    }
    for n in 1..=8 {
        back_tab(&k);
        k.key("щ");
        nothing_typed(&k, &format!("Shift+Tab × {n}"));
    }
    k.key("/");
    k.key("щ");
    nothing_typed(&k, "«/»");
    k.key("n");
    assert!(!k.app.capture.window().is_visible(), "клавиши доски под вопросом молчат");
    assert!(k.app.window.get_dialog_open(), "вопрос всё ещё на экране");
}

fn the_focused_button_is_seen_and_tab_goes_round(_: &Jobs) {
    let k = asked("q-seen");
    let (yes, no) = (button(&k, "Удалить"), button(&k, "Отмена"));
    let plain = (picture(&k, yes), picture(&k, no));
    // какие из двух кнопок выглядят не так, как до первой клавиши
    let lit = || (picture(&k, yes) != plain.0, picture(&k, no) != plain.1);
    k.key(Key::Tab);
    let first = lit();
    assert!(first.0 != first.1, "после Tab выделена одна из кнопок: {first:?}");
    k.key(Key::Tab);
    assert_eq!(lit(), (first.1, first.0), "второй Tab — на другую кнопку");
    k.key(Key::Tab);
    assert_eq!(lit(), first, "третий — снова на первую: за кнопки обход не уходит");
    back_tab(&k);
    assert_eq!(lit(), (first.1, first.0), "Shift+Tab — назад");
    back_tab(&k);
    assert_eq!(lit(), first, "и по кругу");
}

/// `Enter` и `Space` нажимают кнопку, на которой стоит фокус: за два положения обхода — обе кнопки, по разу.
fn enter_and_space_press_the_focused_button(_: &Jobs) {
    for (name, press) in [("Enter", Key::Return), ("Space", Key::Space)] {
        let mut deleted = Vec::new();
        for n in [1, 2] {
            let k = asked(&format!("q-press-{name}-{n}"));
            tabs(&k, n);
            k.key(press);
            settle();
            assert!(!k.app.window.get_dialog_open(), "Tab × {n}, {name}: кнопка нажата");
            let gone = k.column(0).is_empty();
            answered(&k, gone, &format!("Tab × {n}, {name}"));
            deleted.push(gone);
        }
        assert!(deleted[0] != deleted[1], "{name}: на первой и второй кнопке — разные ответы, а удалена: {deleted:?}");
    }
}

/// `Shift+Tab` ходит по тем же двум кнопкам по кругу и за них не выходит.
fn shift_tab_goes_round_the_buttons_only(_: &Jobs) {
    let mut deleted = Vec::new();
    for n in 1..=4 {
        let k = asked(&format!("q-back-{n}"));
        for _ in 0..n {
            back_tab(&k);
        }
        k.key(Key::Space);
        settle();
        assert!(!k.app.window.get_dialog_open(), "Shift+Tab × {n}, Space: кнопка нажата");
        deleted.push(k.column(0).is_empty());
    }
    assert!(deleted[0] != deleted[1], "Shift+Tab ходит по обеим кнопкам, а удалена: {deleted:?}");
    assert_eq!(deleted[2..], deleted[..2], "третий и четвёртый — снова те же кнопки: {deleted:?}");
}

/// `Esc` — отказ, где бы ни стоял фокус.
fn esc_declines_wherever_the_focus_is(_: &Jobs) {
    for n in [0, 1, 2] {
        let k = asked(&format!("q-esc-{n}"));
        tabs(&k, n);
        k.key(Key::Escape);
        answered(&k, false, &format!("Tab × {n}, Esc"));
    }
}

fn with_nothing_chosen_enter_is_the_main_action(_: &Jobs) {
    let k = asked("q-enter");
    k.key(Key::Return);
    answered(&k, true, "Enter без Tab");
}

/// Отчёт — кнопка одна: обход остаётся на ней.
fn a_report_keeps_the_focus_on_its_only_button(_: &Jobs) {
    for press in [Key::Space, Key::Return] {
        let k = open("q-report", &json(&[card(1, "Принтер", "Inbox", "")]), None);
        let w = &k.app.window;
        w.set_dialog_heading("Отчёт".into());
        w.set_dialog_text("Всё сделано".into());
        w.set_dialog_action("".into());
        w.set_dialog_open(true);
        settle();
        let close = button(&k, "Закрыть");
        let plain = picture(&k, close);
        for n in 1..=3 {
            k.key(Key::Tab);
            assert!(picture(&k, close) != plain, "Tab × {n}: единственная кнопка выделена");
            k.key("щ");
        }
        back_tab(&k);
        assert!(picture(&k, close) != plain, "Shift+Tab: фокус на ней же");
        assert_eq!(k.app.window.get_search_text(), "", "набранное не попало в поиск по доске");
        k.key(press);
        settle();
        assert!(!k.app.window.get_dialog_open(), "кнопка отчёта нажата");
        k.key("n");
        assert!(k.app.capture.window().is_visible(), "после отчёта клавиши доски слышны");
    }
}

#[test]
fn question_keys() {
    let sections: &[Section] = &[
        ("28: набранное не уходит под вопрос", typing_after_tab_never_reaches_the_board),
        ("28: фокус виден и ходит по кругу", the_focused_button_is_seen_and_tab_goes_round),
        ("28: Enter и Space — кнопка в фокусе", enter_and_space_press_the_focused_button),
        ("28: Shift+Tab", shift_tab_goes_round_the_buttons_only),
        ("28: Esc — отказ", esc_declines_wherever_the_focus_is),
        ("28: Enter без выбора", with_nothing_chosen_enter_is_the_main_action),
        ("28: одна кнопка", a_report_keeps_the_focus_on_its_only_button),
    ];
    run_sections(sections);
}
