//! Значок и подсказка трея следуют за доской (карточка В1-1; `App.xaml.cs` 173-176, 342; `ColumnViewModel.IsOverloadedTotal`):
//! что окно отдаёт трею после новой карточки, переноса в «В работе» сверх лимита, удаления и смены лимита в настройках; поиск по
//! доске и скрытая старая «Готово» значок не трогают — он считает все карточки. Платформа Slint ставится один раз на процесс:
//! окно — в одной проверке, её разделы идут под `catch_unwind`, у каждого своя доска.

mod common;

use common::window::Jobs;
use slint::Model;
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use ticketboard::app::App;
use ticketboard::settings::read_settings;
use ticketboard::tray::Badge;

fn id(c: char) -> String {
    format!("00000000-0000-4000-8000-00000000000{c}")
}

/// Два входящих (a, b), одна в работе (c), одна ждёт (d), старая готовая (e); лимит «В работе» — 1.
const BOARD: &str = r#"[
  {"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox"},
  {"Id": "00000000-0000-4000-8000-00000000000b", "Title": "Доступ", "Status": "Inbox"},
  {"Id": "00000000-0000-4000-8000-00000000000c", "Title": "Своя", "Status": "InProgress"},
  {"Id": "00000000-0000-4000-8000-00000000000d", "Title": "Ждём", "Status": "Waiting"},
  {"Id": "00000000-0000-4000-8000-00000000000e", "Title": "Давно сделано", "Status": "Done", "CompletedAt": "2025-01-01T00:00:00+03:00"}
]"#;

struct Env {
    app: App,
    dir: std::path::PathBuf,
    badges: Rc<RefCell<Vec<Badge>>>,
    tips: Rc<RefCell<Vec<String>>>,
}

fn open(tag: &str) -> Env {
    let dir = std::env::temp_dir().join(format!("tb-tray-board-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("tickets.json"), BOARD).unwrap();
    fs::write(dir.join("settings.json"), r#"{"WipLimit": 1}"#).unwrap();
    let app = App::open(&dir, true).unwrap();
    let (badges, tips) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(Vec::new())));
    let (b, t) = (badges.clone(), tips.clone());
    app.on_tray_badge(move |badge| b.borrow_mut().push(badge));
    app.on_tray_tip(move |tip| t.borrow_mut().push(tip.to_string()));
    Env { app, dir, badges, tips }
}

fn badge(inbox: usize, overloaded: bool) -> Badge {
    Badge { inbox, overloaded }
}

impl Env {
    /// Что значок и подсказка должны быть сейчас — и что их получил трей (последним отданным значением).
    #[track_caller]
    fn expect(&self, what: &str, want: Badge, tip: &str) {
        assert_eq!(self.app.tray_badge(), want, "{what}: значок, как его спрашивают у окна");
        assert_eq!(self.app.tray_tip(), tip, "{what}: подсказка, как её спрашивают у окна");
        assert_eq!(self.badges.borrow().last(), Some(&want), "{what}: последний значок, отданный трею: {:?}", self.badges.borrow());
        assert_eq!(
            self.tips.borrow().last().map(String::as_str),
            Some(tip),
            "{what}: последняя подсказка, отданная трею: {:?}",
            self.tips.borrow()
        );
    }

    fn forget(&self) {
        self.badges.borrow_mut().clear();
        self.tips.borrow_mut().clear();
    }
}

const TIP_2: &str = "Заявки — входящих: 2";
const TIP_3: &str = "Заявки — входящих: 3";
const OVER: &str = "\n«В работе» больше лимита";

fn the_start_state_is_the_totals(_: &Jobs) {
    let e = open("start");
    assert_eq!(e.app.tray_badge(), badge(2, false), "два входящих, в работе одна при лимите 1 — не перегруз (строго больше)");
    assert_eq!(e.app.tray_tip(), TIP_2);
}

fn a_new_card_from_quick_capture_raises_the_count(_: &Jobs) {
    let e = open("capture");
    e.forget();
    e.app.show_capture();
    e.app.capture.set_text("Купить картридж".into());
    e.app.capture.invoke_edited("Купить картридж".into());
    e.app.capture.invoke_accepted();
    e.expect("после быстрого добавления", badge(3, false), TIP_3);
}

fn a_move_into_work_over_the_limit_lights_the_overload(_: &Jobs) {
    let e = open("move");
    e.forget();
    e.app.window.invoke_select(id('a').into());
    e.app.window.invoke_move_to(1); // «В работе»: теперь две при лимите 1
    e.expect("после переноса в «В работе»", badge(1, true), &format!("Заявки — входящих: 1{OVER}"));
    e.app.window.invoke_move_to(0);
    e.expect("и обратно во «Входящие»", badge(2, false), TIP_2);
}

fn a_deleted_card_lowers_the_count(_: &Jobs) {
    let e = open("delete");
    e.forget();
    e.app.window.invoke_select(id('b').into());
    e.app.window.invoke_delete_card();
    e.app.window.invoke_dialog_accept();
    e.expect("после удаления", badge(1, false), "Заявки — входящих: 1");
}

fn the_last_inbox_card_leaving_says_there_is_none(_: &Jobs) {
    let e = open("none");
    for key in ['a', 'b'] {
        e.app.window.invoke_select(id(key).into());
        e.app.window.invoke_move_to(3);
    }
    e.expect("входящих не осталось", badge(0, false), "Заявки — входящих нет");
}

fn a_new_limit_from_settings_moves_the_dot(_: &Jobs) {
    let e = open("limit");
    e.app.window.invoke_select(id('d').into());
    e.app.window.invoke_move_to(1); // в работе две
    e.forget();
    let mut s = read_settings(&e.dir).0;
    s.wip_limit = 2;
    s.clone().save(&e.dir).unwrap();
    e.app.apply_settings(s);
    e.expect("лимит 2 — две в работе уже не перегруз", badge(2, false), TIP_2);
    e.forget();
    let mut s = read_settings(&e.dir).0;
    s.wip_limit = 1;
    s.clone().save(&e.dir).unwrap();
    e.app.apply_settings(s);
    e.expect("лимит 1 — перегруз", badge(2, true), &format!("{TIP_2}{OVER}"));
}

fn a_board_search_that_hides_every_card_leaves_the_totals(_: &Jobs) {
    let e = open("search");
    e.app.window.invoke_select(id('d').into());
    e.app.window.invoke_move_to(1); // в работе две при лимите 1: перегруз
    let total = badge(2, true);
    e.forget();
    e.app.window.invoke_filter_text("такого нет ни на одной карточке".into());
    let shown: i32 = e.app.window.get_columns().iter().map(|c| c.count).sum();
    assert_eq!(shown, 0, "условие проверки: поиск скрыл все карточки");
    assert_eq!(e.app.tray_badge(), total, "поиск скрыл всё, а значок считает все карточки");
    assert_eq!(e.app.tray_tip(), format!("{TIP_2}{OVER}"), "и подсказка — по всем");
    assert!(e.badges.borrow().iter().all(|b| *b == total), "трею не отдавали других чисел: {:?}", e.badges.borrow());
    assert!(e.tips.borrow().iter().all(|t| *t == format!("{TIP_2}{OVER}")), "трею не отдавали другой подсказки: {:?}", e.tips.borrow());
}

fn a_filter_that_hides_the_overloaded_column_keeps_the_dot(_: &Jobs) {
    let e = open("priority");
    e.app.window.invoke_select(id('d').into());
    e.app.window.invoke_move_to(1);
    e.app.window.invoke_filter_priority(1); // «Высокий»: у карточек приоритет по умолчанию средний — видимых нет
    let visible_in_work = e.app.window.get_columns().row_data(1).unwrap().count;
    assert_eq!(visible_in_work, 0, "условие проверки: фильтр скрыл карточки «В работе»");
    assert_eq!(e.app.tray_badge(), badge(2, true), "перегруз — по всем карточкам «В работе», не по видимым");
}

fn hiding_old_done_does_not_touch_the_tray(_: &Jobs) {
    let e = open("olddone");
    let done = |e: &Env| e.app.window.get_columns().row_data(3).unwrap().count;
    assert_eq!(done(&e), 0, "условие проверки: старая «Готово» скрыта");
    e.forget();
    e.app.window.invoke_toggle_old_done();
    assert_eq!(done(&e), 1, "условие проверки: переключатель показал старую");
    assert_eq!(e.app.tray_badge(), badge(2, false));
    assert_eq!(e.app.tray_tip(), TIP_2);
    assert!(e.badges.borrow().iter().all(|b| *b == badge(2, false)), "{:?}", e.badges.borrow());
}

#[test]
fn the_tray_follows_the_board() {
    let (_windows, jobs) = common::window::install();
    type Check = fn(&Jobs);
    let sections: &[(&str, Check)] = &[
        ("начальные итоги", the_start_state_is_the_totals),
        ("быстрое добавление", a_new_card_from_quick_capture_raises_the_count),
        ("перенос в «В работе» сверх лимита", a_move_into_work_over_the_limit_lights_the_overload),
        ("удаление", a_deleted_card_lowers_the_count),
        ("входящих не осталось", the_last_inbox_card_leaving_says_there_is_none),
        ("лимит из настроек", a_new_limit_from_settings_moves_the_dot),
        ("поиск скрыл всё", a_board_search_that_hides_every_card_leaves_the_totals),
        ("фильтр скрыл «В работе»", a_filter_that_hides_the_overloaded_column_keeps_the_dot),
        ("старая «Готово» скрыта", hiding_old_done_does_not_touch_the_tray),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
