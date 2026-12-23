//! Окно «База знаний» (1.5.0, проверки 11, 12, 17 и 21 из docs/HISTORY.md «1.5.0»): откуда открывается и чем закрывается; пока папка
//! и git читаются — прочерки, поздний ответ о прежней папке отброшен; таблица идёт за доской, щелчок и `Enter` показывают карточку;
//! другая учётная запись или папка забывают прежнее. Окно без экрана: платформа Slint ставится раз на процесс — сценарии под
//! `catch_unwind`, у каждого своя программа и папка.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use common::window::{posted, wait_posted};
use kit::*;
use look::Role;
use serde_json::json;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
#[cfg(unix)]
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;
use world::{card_key, run};

// ---------- 11. откуда открывается и чем закрывается ----------

fn the_board_button_opens_it(jobs: &Jobs) {
    let e = boot("cw-button", jobs, Setup::default());
    assert!(!visible(&e), "до нажатия окна нет");
    look::click(e.app.window.window(), &e.app.window, "База знаний", Role::Button);
    assert!(visible(&e), "кнопка «База знаний» в панели доски открывает окно");
}

fn the_tray_callback_of_the_board_opens_it(jobs: &Jobs) {
    let e = boot("cw-tray", jobs, Setup::default());
    e.app.window.invoke_open_centre();
    assert!(visible(&e), "«База знаний…» (open-centre доски) открывает окно");
}

fn the_base_line_of_the_search_window_opens_it(jobs: &Jobs) {
    let e = boot("cw-line", jobs, Setup::default());
    e.app.window.invoke_open_search();
    size(e.app.finder.window(), 1280, 800);
    let line = e.app.finder.get_base_line().to_string();
    assert_eq!(line, "База знаний обновляется сама", "проверка сама: строка о базе в окне поиска");
    look::click(e.app.finder.window(), &e.app.finder, &line, Role::Button);
    assert!(visible(&e), "щелчок по строке о базе открывает окно «База знаний»");
}

fn esc_hides_it_right_after_opening(jobs: &Jobs) {
    let e = boot("cw-esc", jobs, Setup::default());
    opened(&e);
    press(&e, Key::Escape);
    assert!(!visible(&e), "Esc прячет окно «База знаний»");
    assert!(e.app.window.window().is_visible(), "доска остаётся");
}

fn esc_still_works_after_a_switch_and_a_row(jobs: &Jobs) {
    let e = boot("cw-esc2", jobs, Setup::default());
    opened(&e);
    tick_box(&e, "Мои закрытые");
    press(&e, Key::Escape);
    assert!(!visible(&e), "после щелчка по галочке Esc прячет окно");
    open(&e);
    let name = row_name(&rows(&e)[0]);
    look::click(e.app.centre.window(), &e.app.centre, &name, Role::ListItem);
    press(&e, Key::Escape);
    assert!(!visible(&e), "после щелчка по строке таблицы Esc прячет окно");
}

fn opening_it_again_keeps_the_same_window_and_its_numbers(jobs: &Jobs) {
    let e = boot("cw-twice", jobs, Setup::default());
    put_ticket(&e.base, 1);
    opened(&e);
    assert_eq!(value(&e, 0), "1", "проверка сама: в базе одна заявка");
    put_ticket(&e.base, 2);
    open(&e);
    assert!(value(&e, 0) != "…", "открытое окно зовут снова — прежние числа не пропадают");
    e.wait("числа читаются заново", || value(&e, 0) == "2");
}

fn its_buttons_open_the_search_and_the_settings(jobs: &Jobs) {
    let e = boot("cw-doors", jobs, Setup::default());
    let _ = e.app.finder.hide();
    opened(&e);
    look::one(&e.app.centre, "Открыть папку", Role::Button);
    click(&e, "Поиск заявок и выгрузка…");
    assert!(e.app.finder.window().is_visible(), "«Поиск заявок и выгрузка…» открывает окно поиска");
    assert!(!e.app.settings.window().is_visible(), "проверка сама: настроек ещё нет");
    click(&e, "Настройки базы…");
    assert!(e.app.settings.window().is_visible(), "«Настройки базы…» открывает окно настроек");
}

fn a_read_only_board_opens_it_too(jobs: &Jobs) {
    let e = boot("cw-ro", jobs, Setup { owner: false, ..Setup::default() });
    look::click(e.app.window.window(), &e.app.window, "База знаний", Role::Button);
    assert!(visible(&e), "доска только для чтения окно всё равно открывает");
    loaded(&e);
}

// ---------- 12. пока читается ----------

fn dashes_until_the_folder_and_git_answer(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress"), card(902, "Inbox")];
    let e = boot("cw-dashes", jobs, Setup { cards, ..Setup::default() });
    put_ticket(&e.base, 1);
    open(&e);
    // ответы потоков не разобраны: окно ещё не знает ни папки, ни git
    let t = tiles(&e);
    assert_eq!(t.len(), 4, "плиток четыре сразу");
    assert_eq!((t[0].0.as_str(), t[0].1.as_str()), ("…", "читаю папку…"), "«В базе» — прочерки");
    assert_eq!((t[2].0.as_str(), t[2].1.as_str()), ("…", "спрашиваю git…"), "GitHub — прочерки");
    assert_eq!((t[1].0.as_str(), t[1].1.as_str()), ("2", "проверяю…"), "открытых на доске — сразу");
    assert_eq!(ids(&e), [902, 901], "таблица есть сразу, в порядке доски");
    assert!(rows(&e).iter().all(|r| r.base == 0 && r.sent == 0), "ещё не прочитано: о файлах и GitHub сказать нечего");
    assert!(!e.app.centre.get_can_push(), "git не прочитан — «Отправить в GitHub сейчас» серая");
    loaded(&e);
    let t = tiles(&e);
    assert_eq!((t[0].0.as_str(), t[2].1.as_str()), ("1", "папка не в git-репозитории"));
    assert_eq!(e.app.centre.get_folder().as_str(), e.base.display().to_string(), "папка базы названа");
    assert_eq!((e.app.centre.get_server().as_str(), e.app.centre.get_address().as_str()), ("", ""), "не репозиторий — пусто");
    let titles: Vec<String> = e.app.centre.get_tiles().iter().map(|t| t.title.into()).collect();
    assert_eq!(titles, ["В базе", "Открытые с доски", "GitHub", "Мои закрытые"]);
}

fn a_repository_is_named_by_its_branch_and_address(jobs: &Jobs) {
    let e = boot("cw-repo", jobs, Setup::default());
    let rig = Rig::new(&e);
    opened(&e);
    assert_eq!(e.app.centre.get_server().as_str(), "origin/main");
    // адрес — каким его держит git: в Windows он пишет путь через «/»
    assert_eq!(e.app.centre.get_address().as_str(), git(&rig.work, &["remote", "get-url", "origin"]));
    assert_eq!(tiles(&e)[2].1, "всё отправлено");
    assert!(e.app.centre.get_can_push(), "репозиторий прочитан — отправить можно");
}

fn reopened_it_keeps_the_last_values_until_the_new_ones(jobs: &Jobs) {
    let e = boot("cw-again", jobs, Setup::default());
    put_ticket(&e.base, 1);
    opened(&e);
    press(&e, Key::Escape);
    put_ticket(&e.base, 2);
    open(&e);
    assert_eq!(value(&e, 0), "1", "до ответа — последнее известное, а не «…»");
    e.wait("потом — новое", || value(&e, 0) == "2");
}

/// git, что читает базу, ждёт FIFO, подключённый из её config: (FIFO, config, каким он был). Отпустили — config снова прежний.
#[cfg(target_os = "linux")]
struct Gate(std::path::PathBuf, std::path::PathBuf, String);
#[cfg(target_os = "linux")]
impl Gate {
    fn new(e: &world::Env) -> Gate {
        let fifo = e.dir.join("gate");
        assert!(std::process::Command::new("mkfifo").arg(&fifo).status().unwrap().success(), "mkfifo");
        let config = e.base.join(".git").join("config");
        let plain = fs::read_to_string(&config).unwrap();
        fs::write(&config, format!("{plain}[include]\n\tpath = {}\n", fifo.display())).unwrap();
        Gate(fifo, config, plain)
    }

    fn release(&self) {
        let _ = fs::write(&self.1, &self.2);
        let until = std::time::Instant::now() + Duration::from_secs(5);
        // открыть на запись без читателя нельзя: получилось — git ждал, читает конец файла
        while std::time::Instant::now() < until {
            if fs::OpenOptions::new().write(true).custom_flags(0o4000).open(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
#[cfg(target_os = "linux")]
impl Drop for Gate {
    // проверка упала раньше — git всё равно не остаётся висеть
    fn drop(&mut self) {
        let _ = fs::write(&self.1, &self.2);
        let _ = fs::OpenOptions::new().write(true).custom_flags(0o4000).open(&self.0);
    }
}

/// Чтение прежней папки задержано (git ждёт FIFO, подключённый из её config); пока ждёт, папку меняют.
#[cfg(target_os = "linux")]
fn a_late_answer_about_the_old_folder_changes_nothing(jobs: &Jobs) {
    let e = boot("cw-late", jobs, Setup::default());
    let _rig = Rig::new(&e);
    put_ticket(&e.base, 1);
    let other = e.dir.join("other-base");
    for id in 1..=3 {
        put_ticket(&other, id);
    }
    let gate = Gate::new(&e);
    open(&e);
    let folder = other.display().to_string();
    apply(&e, |s| s.knowledge_dir = folder.clone());
    let new_is_shown = || value(&e, 0) == "3" && e.app.centre.get_folder().as_str() == folder;
    // окно может читать новую папку и не дожидаясь прежней, и после неё
    let early = settle(&e.jobs, Duration::from_secs(5), new_is_shown);
    assert!(value(&e, 0) != "1", "число прежней папки не показывается после смены папки");
    let since = posted();
    gate.release();
    if early {
        wait_posted("ответ о прежней папке", since, 1, Duration::from_secs(10));
        settle(&e.jobs, Duration::ZERO, || true);
    } else {
        e.wait("новая папка прочитана", new_is_shown);
    }
    assert!(new_is_shown(), "поздний ответ прежней папки ничего не меняет: {} {}", value(&e, 0), e.app.centre.get_folder());
    assert_eq!(e.app.centre.get_server().as_str(), "", "и репозиторий прежней папки не назван");
}

/// Два чтения одной папки: первое задержано и отвечает после второго — на экране остаётся второе.
#[cfg(target_os = "linux")]
fn an_earlier_reading_that_comes_later_is_dropped(jobs: &Jobs) {
    let e = boot("cw-order", jobs, Setup::default());
    let _rig = Rig::new(&e);
    put_ticket(&e.base, 1);
    let gate = Gate::new(&e);
    let since = posted();
    open(&e);
    // первое чтение счёт уже взяло и ждёт git: дождаться, пока git откроет FIFO, нечем — config возвращаем, когда он его прочёл
    std::thread::sleep(Duration::from_millis(500));
    fs::write(&gate.1, &gate.2).unwrap();
    put_ticket(&e.base, 2);
    open(&e);
    e.wait("второе чтение ответило", || value(&e, 0) == "2");
    gate.release();
    wait_posted("оба чтения ответили", since, 2, Duration::from_secs(10));
    settle(&e.jobs, Duration::ZERO, || true);
    assert_eq!(value(&e, 0), "2", "прежний ответ новее не стал");
}

/// Окно спрятали, пока папка читалась, и папку сменили: ответ о прежней — не для новой.
fn an_answer_that_comes_to_a_hidden_window_of_another_folder_is_dropped(jobs: &Jobs) {
    let e = boot("cw-hidden", jobs, Setup::default());
    put_ticket(&e.base, 1);
    let since = posted();
    open(&e);
    press(&e, Key::Escape);
    let other = e.dir.join("other-base").display().to_string();
    apply(&e, |s| s.knowledge_dir = other);
    wait_posted("ответ о прежней папке", since, 1, Duration::from_secs(10));
    settle(&e.jobs, Duration::ZERO, || true);
    open(&e);
    assert_eq!(value(&e, 0), "…", "новая папка ещё не прочитана — и числа прежней не показаны");
    e.wait("прочитана", || value(&e, 0) == "0");
}

// ---------- 17. таблица и доска ----------

/// Темы карточек трёх колонок сверху вниз, только с номером — порядок доски.
fn board_order(e: &world::Env, without: &str) -> Vec<String> {
    (0..3).flat_map(|i| e.column(i)).filter(|t| t != without).collect()
}

fn titles(e: &world::Env) -> Vec<String> {
    rows(e).iter().map(|r| r.title.to_string()).collect()
}

fn four_cards() -> Vec<serde_json::Value> {
    let mut own = card(7777, "Inbox");
    own.as_object_mut().unwrap().remove("IntraserviceId");
    own["Title"] = json!("Своя заметка");
    vec![card(7902, "InProgress"), card(7901, "Inbox"), own, card(7903, "Waiting"), card(7904, "Inbox"), card(7905, "Done")]
}

fn rows_go_in_the_order_of_the_board(jobs: &Jobs) {
    let e = boot("cw-order", jobs, Setup { cards: four_cards(), ..Setup::default() });
    opened(&e);
    let r = rows(&e);
    assert_eq!(r.len(), 4, "без «Готово» и карточки без номера: {:?}", ids(&e));
    assert_eq!(titles(&e), board_order(&e, "Своя заметка"), "колонки слева направо, сверху вниз");
    for row in &r {
        let column = match row.id {
            7901 | 7904 => "Входящие",
            7902 => "В работе",
            7903 => "Ждёт ответа",
            other => panic!("чужая строка {other}"),
        };
        assert_eq!(row.column.as_str(), column, "колонка заявки {}", row.id);
        assert_eq!(row.number.trim_start_matches('#'), row.id.to_string(), "номер заявки");
    }
    assert_eq!(value(&e, 1), "4");
}

fn the_table_follows_a_moved_deleted_and_added_card(jobs: &Jobs) {
    let e = boot("cw-follow", jobs, Setup { cards: four_cards(), ..Setup::default() });
    put_ticket(&e.base, 1);
    opened(&e);
    assert_eq!(ids(&e).len(), 4);
    put_ticket(&e.base, 2);
    let w = &e.app.window;
    w.invoke_select(card_key(7901).into());
    w.invoke_move_to(2);
    e.wait("перенесли в «Ждёт ответа» — строка переехала", || {
        rows(&e).iter().any(|r| r.id == 7901 && r.column.as_str() == "Ждёт ответа")
    });
    assert_eq!(titles(&e), board_order(&e, "Своя заметка"), "порядок — доски");
    w.invoke_move_to(3);
    e.wait("перенесли в «Готово» — строки нет", || !ids(&e).contains(&7901) && value(&e, 1) == "3");
    w.invoke_select(card_key(7902).into());
    w.invoke_delete_card();
    w.invoke_dialog_accept();
    e.wait("удалили — строки нет", || !ids(&e).contains(&7902) && value(&e, 1) == "2");
    e.app.show_capture();
    e.app.capture.set_text("7906".into());
    e.app.capture.invoke_edited("7906".into());
    e.app.capture.invoke_accepted();
    e.wait("добавили — строка есть", || ids(&e).contains(&7906) && value(&e, 1) == "3");
    assert_eq!(value(&e, 0), "1", "доска менялась, а папка заново не читалась");
}

fn a_row_click_shows_the_card_on_the_board(jobs: &Jobs) {
    let e = boot("cw-click", jobs, Setup { cards: four_cards(), ..Setup::default() });
    opened(&e);
    e.app.window.hide().unwrap();
    let r = rows(&e);
    let wanted = r.iter().find(|r| r.id == 7903).expect("строка 7903");
    look::click(e.app.centre.window(), &e.app.centre, &row_name(wanted), Role::ListItem);
    assert_eq!(e.app.window.get_selected_key().as_str(), card_key(7903), "карточка выбрана на доске");
    assert!(e.app.window.get_panel_open(), "панель открыта");
    assert!(e.app.window.window().is_visible(), "доска показана");
    assert!(visible(&e), "окно «База знаний» остаётся");
    let chosen = look::one(&e.app.centre, &row_name(wanted), Role::ListItem).accessible_item_selected();
    assert_eq!(chosen, Some(true), "строка отмечена текущей");
}

fn arrows_and_enter_choose_a_card(jobs: &Jobs) {
    let e = boot("cw-keys", jobs, Setup { cards: four_cards(), ..Setup::default() });
    opened(&e);
    let r = rows(&e);
    assert_eq!(r.len(), 4);
    let current = || -> Vec<usize> {
        (0..r.len())
            .filter(|&i| {
                look::find(&e.app.centre, &row_name(&r[i]), Role::ListItem).iter().any(|x| x.accessible_item_selected() == Some(true))
            })
            .collect()
    };
    let shows = |i: usize| {
        press(&e, Key::Return);
        assert_eq!(e.app.window.get_selected_key().as_str(), card_key(r[i].id), "Enter показывает карточку строки {i}");
        assert!(e.app.window.get_panel_open() && visible(&e), "панель открыта, окно остаётся");
    };
    look::click(e.app.centre.window(), &e.app.centre, &row_name(&r[0]), Role::ListItem);
    e.app.window.invoke_select("".into());
    press(&e, Key::DownArrow);
    assert_eq!(current(), [1], "↓ — следующая строка");
    assert_eq!(e.app.window.get_selected_key().as_str(), "", "стрелка сама карточку не выбирает");
    shows(1);
    press(&e, Key::UpArrow);
    assert_eq!(current(), [0], "↑ — прежняя");
    shows(0);
    press(&e, Key::UpArrow);
    assert_eq!(current(), [0], "выше первой некуда");
    for _ in 0..6 {
        press(&e, Key::DownArrow);
    }
    assert_eq!(current(), [3], "ниже последней некуда");
    shows(3);
}

fn arrows_work_without_a_click_first(jobs: &Jobs) {
    let e = boot("cw-keys2", jobs, Setup { cards: four_cards(), ..Setup::default() });
    opened(&e);
    press(&e, Key::DownArrow);
    press(&e, Key::Return);
    let key = e.app.window.get_selected_key().to_string();
    assert!(rows(&e).iter().any(|r| card_key(r.id) == key), "сразу после открытия ↓ и Enter выбирают заявку из таблицы: «{key}»");
}

// ---------- 21. другая учётная запись или папка ----------

/// Один заход с записью в журнал, окно открыто.
#[track_caller]
fn with_a_journal(e: &world::Env) {
    opened(e);
    assert!(e.app.auto_export_now(), "заход начат");
    e.wait("запись захода в журнале", || !said(e).is_empty());
    pass_over(e);
}

fn another_account_forgets_the_journal_and_counts(jobs: &Jobs) {
    let settings = json!({"AutoExportClosed": true, "KnowledgeOpenTickets": false});
    let e = boot("cw-account", jobs, Setup { settings, ..Setup::default() });
    *e.world.rows.lock().unwrap() = vec![closed_row(700001)];
    with_a_journal(&e);
    e.wait("счёт закрытых", || value(&e, 3) == "+1");
    apply(&e, |s| s.wip_limit = 3);
    assert_eq!(said(&e), ["#700001 Заявка 700001 — закрыта, добавлена"], "другие настройки журнал не трогают");
    assert_eq!(value(&e, 3), "+1");
    apply(&e, |s| s.login = "other".into());
    e.wait("учётная запись другая — журнал и счёт прежней забыты", || {
        said(&e).is_empty() && value(&e, 3) == "0"
    });
    assert_eq!(tiles(&e)[3].3, "захода ещё не было");
}

fn another_folder_forgets_the_journal_and_numbers(jobs: &Jobs) {
    let e = boot("cw-folder", jobs, Setup::default());
    with_a_journal(&e);
    e.wait("в базе одна заявка", || value(&e, 0) == "1");
    let other = e.dir.join("other-base");
    for id in 1..=3 {
        put_ticket(&other, id);
    }
    let folder = other.display().to_string();
    apply(&e, |s| s.knowledge_dir = folder.clone());
    assert!(value(&e, 0) != "1", "число прежней папки не показывается");
    e.wait("новая папка", || value(&e, 0) == "3" && e.app.centre.get_folder().as_str() == folder);
    assert_eq!(said(&e), Vec::<String>::new(), "журнал прежней папки забыт");
}

fn the_folder_chosen_in_the_search_window_forgets_too(jobs: &Jobs) {
    let e = boot("cw-pick", jobs, Setup::default());
    with_a_journal(&e);
    let other = e.dir.join("picked-base");
    put_ticket(&other, 1);
    put_ticket(&other, 2);
    let folder = other.display().to_string();
    let chosen = folder.clone();
    e.app.use_folder_picker(move |_| Some(chosen.clone()));
    e.app.window.invoke_open_search();
    e.app.finder.invoke_choose_folder();
    e.wait("«Сменить…» — окно о новой папке", || {
        value(&e, 0) == "2" && e.app.centre.get_folder().as_str() == folder
    });
    assert_eq!(said(&e), Vec::<String>::new(), "журнал прежней папки забыт");
}

fn a_pass_of_the_old_folder_adds_nothing(jobs: &Jobs) {
    let e = boot("cw-oldpass", jobs, Setup { cards: vec![card(901, "InProgress")], ..Setup::default() });
    with_a_journal(&e);
    // второй заход держим на чтении карточки: строк автообновления у программы нет, и каждый заход читает её сам
    let asked = e.count("/api/task/901");
    e.world.holds.lock().unwrap().push("/api/task/901".into());
    assert!(e.app.auto_export_now(), "заход прежней папки начат");
    e.wait("заход спросил карточку", || e.count("/api/task/901") > asked);
    let other = e.dir.join("other-base").display().to_string();
    apply(&e, |s| s.knowledge_dir = other.clone());
    e.world.holds.lock().unwrap().clear();
    e.wait("прежний заход кончил", || !e.app.auto_export_running());
    settle(&e.jobs, Duration::ZERO, || true);
    assert_eq!(said(&e), Vec::<String>::new(), "заход прежней папки в журнал новой ничего не пишет");
}

#[cfg(unix)]
fn a_push_of_the_old_folder_adds_nothing(jobs: &Jobs) {
    let e = boot("cw-oldpush", jobs, Setup::default());
    let rig = Rig::new(&e);
    put_ticket(&e.base, 1);
    rig.change("правка");
    let hold = Hold::new(&e, &rig);
    opened(&e);
    click(&e, "Отправить в GitHub сейчас");
    hold.reached(&e);
    let other = e.dir.join("other-base");
    for id in 1..=3 {
        put_ticket(&other, id);
    }
    let folder = other.display().to_string();
    apply(&e, |s| s.knowledge_dir = folder.clone());
    assert!(value(&e, 0) != "1", "число прежней папки не показывается");
    settle(&e.jobs, Duration::from_secs(5), || value(&e, 0) == "3");
    let since = posted();
    hold.release();
    wait_posted("ответ отправки прежней папки", since, 1, Duration::from_secs(10));
    e.wait("новая папка, окно не занято", || value(&e, 0) == "3" && !e.app.centre.get_busy());
    assert_eq!(said(&e), Vec::<String>::new(), "отправка прежней папки в журнал новой ничего не пишет");
    assert_eq!(e.app.centre.get_server().as_str(), "", "новая папка — не репозиторий");
    assert!(e.app.centre.get_rows().row_count() == 1, "таблица открытых на месте");
}

#[test]
fn centre_window() {
    run(&[
        ("11: кнопка доски", the_board_button_opens_it),
        ("11: пункт трея (open-centre)", the_tray_callback_of_the_board_opens_it),
        ("11: строка о базе в окне поиска", the_base_line_of_the_search_window_opens_it),
        ("11: Esc сразу после открытия", esc_hides_it_right_after_opening),
        ("11: Esc после галочки и строки", esc_still_works_after_a_switch_and_a_row),
        ("11: второй раз — то же окно", opening_it_again_keeps_the_same_window_and_its_numbers),
        ("11: кнопки открывают поиск и настройки", its_buttons_open_the_search_and_the_settings),
        ("11: доска только для чтения", a_read_only_board_opens_it_too),
        ("12: прочерки, потом числа", dashes_until_the_folder_and_git_answer),
        ("12: репозиторий: ветка и адрес", a_repository_is_named_by_its_branch_and_address),
        ("12: открыли снова — прежние значения", reopened_it_keeps_the_last_values_until_the_new_ones),
        #[cfg(target_os = "linux")]
        ("12: поздний ответ прежней папки", a_late_answer_about_the_old_folder_changes_nothing),
        #[cfg(target_os = "linux")]
        ("12: раннее чтение ответило позже", an_earlier_reading_that_comes_later_is_dropped),
        ("12: ответ спрятанному окну", an_answer_that_comes_to_a_hidden_window_of_another_folder_is_dropped),
        ("17: порядок строк", rows_go_in_the_order_of_the_board),
        ("17: таблица идёт за доской", the_table_follows_a_moved_deleted_and_added_card),
        ("17: щелчок по строке", a_row_click_shows_the_card_on_the_board),
        ("17: стрелки и Enter", arrows_and_enter_choose_a_card),
        ("17: стрелки без щелчка", arrows_work_without_a_click_first),
        ("21: другая учётная запись", another_account_forgets_the_journal_and_counts),
        ("21: другая папка", another_folder_forgets_the_journal_and_numbers),
        ("21: папка из окна поиска", the_folder_chosen_in_the_search_window_forgets_too),
        ("21: заход прежней папки", a_pass_of_the_old_folder_adds_nothing),
        #[cfg(unix)]
        ("21: отправка прежней папки", a_push_of_the_old_folder_adds_nothing),
    ]);
}
