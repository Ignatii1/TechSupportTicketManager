//! «Похожие решённые» в панели заявки (1.6.0, docs/HISTORY.md «1.6.0», решения 5–7, проверки 12–22): когда раздел спрашивает базу, что
//! показывает строка и раскрытая заявка, что делают кнопки. База — настоящие файлы и `tickets.csv` (`similar_kit.rs`). У C# такой
//! возможности нет. Один `#[test]`, разделы — по одному: упавший не прячет остальные.

#[path = "common/board_kit.rs"]
mod board;
#[path = "common/centre_kit.rs"]
mod centre;
mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/similar_kit.rs"]
mod similar_kit;
#[path = "common/finder_world.rs"]
mod world;

use board::{Kit, card, folder, id, json, launch, run_sections};
use common::window::Jobs;
use look::{Role, click, click_at, find, inputs};
use serde_json::{Value, json};
use similar_kit::*;
use slint::ComponentHandle;
use slint::platform::Key;
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use ticketboard::settings::read_settings;

const CLOSED: &[&str] = &["Закрыта"];
const DONE: i32 = 3;

/// Доска без сервера: карточки (номер, название, колонка, прочие поля) и база в «knowledge» рядом с данными. Окно высокое: панель
/// вся на экране.
fn setup(name: &str, cards: &[String], tickets: &[Tk], settings: Option<&str>, owner: bool) -> Kit {
    let dir = folder(&format!("similar-{name}"));
    fs::write(dir.join("tickets.json"), json(cards)).unwrap();
    if let Some(s) = settings {
        fs::write(dir.join("settings.json"), s).unwrap();
    }
    if !tickets.is_empty() {
        write_base(&dir.join("knowledge"), tickets);
    }
    launch(&dir, owner, 1100, 1600)
}

fn plain(name: &str, cards: &[String], tickets: &[Tk]) -> Kit {
    setup(name, cards, tickets, None, true)
}

fn inbox(n: u32, title: &str) -> String {
    card(n, title, "Inbox", "")
}

fn base(k: &Kit) -> PathBuf {
    k.dir.join("knowledge")
}

#[track_caller]
fn shows(jobs: &Jobs, k: &Kit, expected: &[&str], what: &str) {
    expect_rows(jobs, &k.app.window, expected, what);
}

#[track_caller]
fn head(k: &Kit, is: bool) {
    assert_eq!(!find(&k.app.window, HEAD, Role::Text).is_empty(), is, "заголовок «{HEAD}»");
}

#[track_caller]
fn nothing_alike(k: &Kit, is: bool) {
    assert_eq!(!find(&k.app.window, NONE, Role::Text).is_empty(), is, "строка «{NONE}»");
}

#[track_caller]
fn press_row(k: &Kit, label: &str) {
    let (x, y) = row_place(&k.app.window, label).centre();
    click_at(k.w(), x, y);
}

#[track_caller]
fn sees_after(jobs: &Jobs, k: &Kit, part: &str, what: &str) {
    until(jobs, || sees(&k.app.window, part));
    assert!(sees(&k.app.window, part), "{what}: на экране нет «{part}»");
}

fn alpha_and_charlie() -> Vec<Tk> {
    vec![tk(11, "alpha bravo"), tk(22, "charlie delta")]
}

// ---------- когда спрашивают ----------

fn the_section_appears_by_itself_when_a_card_is_selected(jobs: &Jobs) {
    let k = plain("appears", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    rules_give(&base(&k), "alpha bravo", CLOSED, &[11]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "открыли карточку — похожие появились сами");
    head(&k, true);
    nothing_alike(&k, false);
}

#[cfg(target_os = "linux")]
fn the_base_is_read_only_after_the_panel_pause(jobs: &Jobs) {
    let k = plain("pause", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    let gate = Gate::new(&base(&k).join("tickets.csv"));
    slint::platform::update_timers_and_animations();
    let selected = std::time::Instant::now();
    k.select(&id(1));
    let reader = asked_for(jobs, &gate, "чтение базы после паузы");
    let waited = selected.elapsed();
    assert!(waited >= ticketboard::app::PANEL_PAUSE, "базу читают после паузы панели, а не через {waited:?}");
    gate.restore(&gate.bytes);
    give(reader, &gate.bytes);
    shows(jobs, &k, &["#11 alpha bravo"], "прочитали — показали");
}

#[cfg(target_os = "linux")]
fn a_closed_panel_asks_nothing_and_opening_it_asks(jobs: &Jobs) {
    let card = json!({"Id": world::card_key(901), "Title": "alpha bravo", "Status": "InProgress", "IntraserviceId": 901});
    let e = centre::boot("sim-shut", jobs, centre::Setup { cards: vec![card], ..Default::default() });
    e.world.cards.lock().unwrap()[0].name = "alpha bravo".into();
    write_base(&e.base, &[tk(11, "alpha bravo")]);
    rules_give(&e.base, "alpha bravo", CLOSED, &[11]);
    let gate = Gate::new(&e.base.join("tickets.csv"));
    e.app.window.invoke_select(world::card_key(901).into());
    e.app.window.set_panel_open(false);
    // тихое чтение той же карточки идёт через ту же паузу: его ответ в панели — пауза прошла
    e.wait("тихое чтение карточки после паузы", || e.app.window.get_panel().creator == "Петрова Анна");
    assert!(gate.reader().is_none(), "панель закрыта — базу не читают");
    e.app.window.set_panel_open(true);
    let reader = asked_for(jobs, &gate, "открыли панель — базу читают");
    gate.restore(&gate.bytes);
    give(reader, &gate.bytes);
    expect_rows(jobs, &e.app.window, &["#11 alpha bravo"], "открыли панель — раздел появился");
}

fn another_card_takes_the_former_rows_away_at_once(jobs: &Jobs) {
    let k = plain("other-card", &[inbox(1, "alpha bravo"), inbox(2, "charlie delta")], &alpha_and_charlie());
    rules_give(&base(&k), "charlie delta", CLOSED, &[22]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "первая карточка");
    k.select(&id(2));
    assert_eq!(rows(&k.app.window), Vec::<String>::new(), "другая карточка — прежние строки ушли сразу, до паузы");
    head(&k, false);
    shows(jobs, &k, &["#22 charlie delta"], "потом — похожие на вторую");
}

#[cfg(target_os = "linux")]
fn a_late_answer_about_the_former_card_is_dropped(jobs: &Jobs) {
    let k = plain("late", &[inbox(1, "alpha bravo"), inbox(2, "charlie delta")], &alpha_and_charlie());
    let gate = Gate::new(&base(&k).join("tickets.csv"));
    k.select(&id(1));
    let reader = asked_for(jobs, &gate, "чтение базы для первой карточки");
    gate.restore(&gate.bytes);
    k.select(&id(2));
    // ответ о первой приходит, пока у второй ещё идёт пауза (что он отброшен и позже — «одно чтение за раз»)
    give(reader, &gate.bytes);
    shows(jobs, &k, &["#22 charlie delta"], "поздний ответ о прежней карточке отброшен");
}

fn a_typed_title_is_asked_about_again(jobs: &Jobs) {
    let k = plain("title", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама: прежнее название");
    k.app.window.invoke_edit_title("charlie delta".into());
    shows(jobs, &k, &["#22 charlie delta"], "изменили название — спросили снова");
}

fn a_typed_description_is_asked_about_again(jobs: &Jobs) {
    // с описанием «delta» заявка 22 с тем же сервисом проходит порог: 0,35 × 1,25 (tests/similar.rs)
    let tickets = [tk(11, "alpha one"), Tk { service: "Печать".into(), ..tk(22, "delta two") }];
    let k = plain("description", &[card(1, "alpha", "Inbox", r#", "Service": "Печать""#)], &tickets);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha one"], "проверка сама: без описания");
    k.app.window.invoke_edit_description("delta".into());
    shows(jobs, &k, &["#11 alpha one", "#22 delta two"], "изменили описание — спросили снова");
}

#[cfg(target_os = "linux")]
fn the_former_rows_stay_while_the_same_card_is_asked_again(jobs: &Jobs) {
    let k = plain("stay", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама");
    let gate = Gate::new(&base(&k).join("tickets.csv"));
    k.app.window.invoke_edit_title("charlie delta".into());
    let reader = asked_for(jobs, &gate, "чтение базы после правки названия");
    assert_eq!(rows(&k.app.window), ["#11 alpha bravo"], "пока спрашивают снова о той же карточке — прежние строки на месте");
    head(&k, true);
    gate.restore(&gate.bytes);
    give(reader, &gate.bytes);
    shows(jobs, &k, &["#22 charlie delta"], "ответ пришёл — новые");
}

fn a_service_read_from_the_server_is_asked_about_again(jobs: &Jobs) {
    let title = "alpha bravo charlie delta";
    let card = json!({"Id": world::card_key(901), "Title": title, "Status": "InProgress", "IntraserviceId": 901,
        "Description": "Описание заявки 901."});
    let e = centre::boot("sim-service", jobs, centre::Setup { cards: vec![card], ..Default::default() });
    e.world.cards.lock().unwrap()[0].name = title.into();
    let printing = Tk { service: "Печать".into(), ..tk(11, "alpha") };
    write_base(&e.base, &[printing, tk(22, "bravo"), tk(33, "charlie"), tk(44, "delta")]);
    e.world.holds.lock().unwrap().push("/api/task/901".into());
    e.app.window.invoke_select(world::card_key(901).into());
    // сервиса у карточки ещё нет: у каждой заявки четверть названия — мало
    until(jobs, || !find(&e.app.window, NONE, Role::Text).is_empty());
    assert!(!find(&e.app.window, NONE, Role::Text).is_empty(), "проверка сама: без сервиса похожих нет, строка «{NONE}»");
    e.world.holds.lock().unwrap().clear();
    expect_rows(jobs, &e.app.window, &["#11 alpha"], "сервер прислал сервис — спросили снова");
}

fn a_ticket_opened_or_closed_on_the_board_is_asked_about_again(jobs: &Jobs) {
    let other = card(2, "другое дело", "InProgress", r#", "IntraserviceId": 11"#);
    let k = plain("board", &[inbox(1, "alpha bravo"), other], &[tk(11, "alpha bravo")]);
    k.select(&id(1));
    until(jobs, || !find(&k.app.window, NONE, Role::Text).is_empty());
    nothing_alike(&k, true);
    assert_eq!(rows(&k.app.window), Vec::<String>::new(), "открытая на доске не предлагается");
    let move_to = |column: i32| {
        k.app.window.invoke_drop_card(k.app.window.invoke_payload(id(2).into()), column, 0);
        slint::platform::update_timers_and_animations();
    };
    move_to(DONE);
    assert_eq!(k.column(3), [id(2)], "проверка сама: перенесли в «Готово», выбрана прежняя");
    assert_eq!(k.selected(), id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "заявку на доске закрыли — спросили снова");
    move_to(1);
    shows(jobs, &k, &[], "и открыли снова — опять не предлагается");
    nothing_alike(&k, true);
}

/// Доска с сервером: карточка 901 «alpha bravo», в базе — одна похожая.
fn served(name: &str, jobs: &Jobs, settings: Value) -> world::Env {
    let card = json!({"Id": world::card_key(901), "Title": "alpha bravo", "Status": "InProgress", "IntraserviceId": 901});
    let e = centre::boot(name, jobs, centre::Setup { cards: vec![card], settings, ..Default::default() });
    e.world.cards.lock().unwrap()[0].name = "alpha bravo".into();
    write_base(&e.base, &[tk(11, "alpha bravo")]);
    centre::size(e.app.window.window(), 1280, 1600);
    e.app.window.invoke_select(world::card_key(901).into());
    e
}

fn an_export_into_the_base_is_asked_about_again(jobs: &Jobs) {
    let e = served("sim-export", jobs, json!({}));
    expect_rows(jobs, &e.app.window, &["#11 alpha bravo"], "проверка сама: база до выгрузки");
    // файл ещё одной решённой лежит в базе, а в таблицу его возьмёт выгрузка карточки
    put_file(&e.base, &Tk { day: "2026-02-15", ..tk(22, "alpha bravo charlie") });
    click(e.app.window.window(), &e.app.window, "В базу знаний", Role::Button);
    e.wait("выгрузка переписала таблицу", || {
        ticketboard::export::table::read(&e.base).is_some_and(|rows| rows.iter().any(|r| r.id == 22))
    });
    expect_rows(jobs, &e.app.window, &["#11 alpha bravo", "#22 alpha bravo charlie"], "после выгрузки спросили снова");
}

fn a_pass_that_wrote_the_base_is_asked_about_again(jobs: &Jobs) {
    let e = served("sim-pass", jobs, json!({"AutoExportClosed": true, "KnowledgeOpenTickets": false}));
    expect_rows(jobs, &e.app.window, &["#11 alpha bravo"], "проверка сама: база до захода");
    let mut closed = centre::closed_row(950);
    closed.name = "alpha bravo delta".into();
    e.world.rows.lock().unwrap().push(closed);
    assert!(e.app.auto_export_now(), "проверка сама: заход начался");
    centre::pass_over(&e);
    assert!(
        ticketboard::export::table::read(&e.base).is_some_and(|rows| rows.iter().any(|r| r.id == 950)),
        "проверка сама: заход дописал таблицу"
    );
    until(jobs, || rows(&e.app.window).len() == 2);
    let mut got = rows(&e.app.window);
    got.sort();
    assert_eq!(got, ["#11 alpha bravo", "#950 alpha bravo delta"], "заход переписал базу — спросили снова");
}

fn another_folder_in_the_settings_is_asked_about_again(jobs: &Jobs) {
    let k = plain("folder", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    let other = k.dir.join("other-base");
    write_base(&other, &[tk(33, "alpha bravo")]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама: прежняя папка");
    let mut s = read_settings(&k.dir).0;
    s.knowledge_dir = other.display().to_string();
    s.clone().save(&k.dir).unwrap();
    k.app.apply_settings(s);
    slint::platform::update_timers_and_animations();
    assert_eq!(rows(&k.app.window), Vec::<String>::new(), "другая папка — строки прежней ушли сразу");
    shows(jobs, &k, &["#33 alpha bravo"], "похожие из новой папки");
}

/// «Сменить…» в окне поиска: папка у базы одна, и панель узнаёт о новой сразу.
fn another_folder_chosen_in_the_search_window_is_asked_about_again(jobs: &Jobs) {
    let k = plain("chosen", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    let other = k.dir.join("other-base");
    write_base(&other, &[tk(33, "alpha bravo")]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама: прежняя папка");
    let chosen = other.display().to_string();
    k.app.use_folder_picker(move |_| Some(chosen.clone()));
    k.app.finder.invoke_choose_folder();
    slint::platform::update_timers_and_animations();
    assert_eq!(rows(&k.app.window), Vec::<String>::new(), "другая папка — строки прежней ушли сразу");
    shows(jobs, &k, &["#33 alpha bravo"], "похожие из новой папки");
}

/// Сетевой диск мигнул, таблица как раз переписывалась: вернулась — тот же щелчок по карточке спрашивает снова.
fn a_base_that_was_not_there_is_asked_again_when_the_card_is_chosen_again(jobs: &Jobs) {
    use common::window::posted;
    let k = plain("came-back", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    let (table, away) = (base(&k).join("tickets.csv"), base(&k).join("away"));
    for (what, again) in [("щелчок по карточке", true), ("панель закрыли и открыли", false)] {
        fs::rename(&table, &away).unwrap();
        k.select("");
        let since = posted();
        k.select(&id(1));
        assert!(until(jobs, || posted() > since), "ответ без базы пришёл");
        until(jobs, || true);
        assert_eq!(rows(&k.app.window), Vec::<String>::new(), "проверка сама: базы нет");
        fs::rename(&away, &table).unwrap();
        if again {
            k.select(&id(1));
        } else {
            k.app.window.set_panel_open(false);
            slint::platform::update_timers_and_animations();
            k.app.window.set_panel_open(true);
        }
        shows(jobs, &k, &["#11 alpha bravo"], what);
    }
}

/// Сетевой диск отвалился, пока раздел читают: прочитанное остаётся, раскрытая — раскрыта; вернулся — щелчок по карточке спрашивает снова.
fn a_base_that_went_away_does_not_take_the_section_with_it(jobs: &Jobs) {
    use common::window::posted;
    let k = opened("went-away", jobs, Tk { more: vec![said("2026-03-10T10:00", "комментарий")], ..tk(11, "alpha bravo") });
    let away = k.dir.join("away");
    fs::rename(base(&k), &away).unwrap();
    let since = posted();
    k.app.window.invoke_edit_description("ещё слово".into());
    assert!(until(jobs, || posted() > since), "ответ без базы пришёл");
    until(jobs, || true);
    assert_eq!(open_rows(&k.app.window), ["#11 alpha bravo"], "раздел и раскрытая строка на месте");
    assert!(sees(&k.app.window, "комментарий"));
    fs::rename(&away, base(&k)).unwrap();
    write_base(&base(&k), &[tk(33, "alpha bravo")]);
    k.select(&id(1));
    shows(jobs, &k, &["#33 alpha bravo"], "диск вернулся — щелчок спросил снова");
}

/// Выделили текст ответа мышью и свернули строку: клавиши снова слышит доска.
fn closing_a_row_with_the_focus_inside_gives_the_keys_back_to_the_board(jobs: &Jobs) {
    for (what, async_) in [("свернули щелчком", false), ("строка ушла сама", true)] {
        let k = opened(if async_ { "focus-gone" } else { "focus" }, jobs, tk(11, "alpha bravo"));
        let answer = inputs(&k.app.window).into_iter().find(|(v, _)| v == "Починили 11").expect("ответ раскрытой").1;
        click_at(k.w(), answer.x + 10.0, answer.centre().1);
        if async_ {
            k.app.window.invoke_edit_title("charlie".into());
            shows(jobs, &k, &[], "похожих больше нет");
        } else {
            press_row(&k, "#11 alpha bravo");
        }
        assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "проверка сама: строка закрыта");
        look::key(k.w(), Key::Escape, false);
        assert!(!k.app.window.get_panel_open(), "{what}: Esc закрывает панель — доска слышит клавиши");
    }
}

/// Печатают заметку, а строка раздела в это время закрылась сама: курсор остаётся в поле.
fn a_row_that_closes_by_itself_does_not_take_the_focus_from_a_field(jobs: &Jobs) {
    let k = opened("typing", jobs, tk(11, "alpha bravo"));
    let note = look::input_asking(&k.app.window, "Что сделано — Enter добавит запись");
    click_at(k.w(), note.centre().0, note.centre().1);
    look::key(k.w(), "а", false);
    k.app.window.invoke_edit_title("charlie".into());
    shows(jobs, &k, &[], "похожих больше нет");
    look::key(k.w(), "б", false);
    assert!(inputs(&k.app.window).iter().any(|(v, _)| v == "аб"), "печатают дальше в том же поле: {:?}", inputs(&k.app.window));
}

/// Диск не отвечает: пролистывают карточки — потоки не копятся, спрашивают по одному, и последним — о той, что открыта.
#[cfg(target_os = "linux")]
fn one_reading_of_the_base_at_a_time(jobs: &Jobs) {
    let k = plain("one-reader", &[inbox(1, "alpha bravo"), inbox(2, "charlie delta")], &alpha_and_charlie());
    let table = base(&k).join("tickets.csv");
    let first = Gate::new(&table);
    k.select(&id(1));
    let reader = asked_for(jobs, &first, "чтение базы для первой карточки");
    first.restore(&first.bytes);
    let second = Gate::new(&table);
    k.select(&id(2));
    // пауза прошла — с запасом: на медленной машине проверка лишь мягче
    let selected = std::time::Instant::now();
    until(jobs, || selected.elapsed() > 2 * ticketboard::app::PANEL_PAUSE);
    assert!(second.reader().is_none(), "пока читают для первой, второе чтение не начинается");
    give(reader, &first.bytes);
    let reader = asked_for(jobs, &second, "первое кончилось — читают для открытой");
    assert_eq!(rows(&k.app.window), Vec::<String>::new(), "ответ о прежней карточке отброшен, а не показан до своего");
    second.restore(&second.bytes);
    give(reader, &second.bytes);
    shows(jobs, &k, &["#22 charlie delta"], "похожие — на открытую");
}

/// Выгрузка из окна поиска дописала таблицу — открытой карточке ищется снова.
fn an_export_from_the_search_window_is_asked_about_again(jobs: &Jobs) {
    let e = served("sim-window-export", jobs, json!({}));
    expect_rows(jobs, &e.app.window, &["#11 alpha bravo"], "проверка сама: база до выгрузки");
    let closed = |id: i32, name: &str| {
        let mut row = centre::closed_row(id);
        row.name = name.into();
        row
    };
    *e.world.rows.lock().unwrap() = vec![closed(950, "другое дело"), closed(951, "alpha bravo delta")];
    e.app.window.invoke_open_search();
    e.find("");
    e.world.holds.lock().unwrap().push("/api/task/951".into());
    e.app.finder.invoke_toggle_all();
    let asked = e.count("/api/task/951");
    e.app.finder.invoke_export_selected();
    e.wait("вторая ждёт сервера", || e.count("/api/task/951") > asked);
    // первая легла — «выгрузка пошла» тоже спрашивает базу; дать ей ответить по прежней таблице, чтобы не заслонила ответ на конец
    let since = std::time::Instant::now();
    until(jobs, || since.elapsed() > 2 * ticketboard::app::PANEL_PAUSE);
    assert_eq!(rows(&e.app.window), ["#11 alpha bravo"], "проверка сама: таблица ещё прежняя");
    e.world.holds.lock().unwrap().clear();
    until(jobs, || rows(&e.app.window).len() == 2);
    assert!(
        rows(&e.app.window).contains(&"#951 alpha bravo delta".to_string()),
        "выгрузка кончилась — спросили снова: {:?}",
        rows(&e.app.window)
    );
}

/// Ничего не изменилось — базу больше не читают: ни сами по себе, ни когда панель перерисовали.
#[cfg(target_os = "linux")]
fn an_answered_question_is_not_asked_again(jobs: &Jobs) {
    let k = plain("once", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама");
    let gate = Gate::new(&base(&k).join("tickets.csv"));
    k.app.window.invoke_add_note("заметка".into());
    k.app.window.invoke_set_priority(2);
    let since = std::time::Instant::now();
    until(jobs, || since.elapsed() > 2 * ticketboard::app::PANEL_PAUSE);
    assert!(gate.reader().is_none(), "вопрос прежний — читать незачем");
    gate.restore(&gate.bytes);
}

/// Печатают название — базу не читают на каждую букву.
#[cfg(target_os = "linux")]
fn a_typed_title_waits_for_the_pause_too(jobs: &Jobs) {
    let k = plain("typed-pause", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама");
    let gate = Gate::new(&base(&k).join("tickets.csv"));
    slint::platform::update_timers_and_animations();
    let typed = std::time::Instant::now();
    k.app.window.invoke_edit_title("charlie delta".into());
    let reader = asked_for(jobs, &gate, "чтение базы после правки");
    assert!(typed.elapsed() >= ticketboard::app::PANEL_PAUSE, "после паузы, а не через {:?}", typed.elapsed());
    gate.restore(&gate.bytes);
    give(reader, &gate.bytes);
}

// ---------- есть ли раздел ----------

fn without_a_table_there_is_neither_section_nor_line(jobs: &Jobs) {
    let k = plain("no-table", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "проверка сама: с таблицей раздел есть");
    fs::remove_file(base(&k).join("tickets.csv")).unwrap();
    k.app.window.invoke_edit_title("alpha bravo charlie".into());
    shows(jobs, &k, &[], "таблицы нет — спросили снова и раздел убрали");
    head(&k, false);
    nothing_alike(&k, false);
}

fn a_base_with_nothing_alike_says_so_without_a_section(jobs: &Jobs) {
    let k = plain("none", &[inbox(1, "zulu yankee")], &alpha_and_charlie());
    k.select(&id(1));
    until(jobs, || !find(&k.app.window, NONE, Role::Text).is_empty());
    nothing_alike(&k, true);
    head(&k, false);
    assert_eq!(rows(&k.app.window), Vec::<String>::new());
}

fn only_closed_tickets_and_not_the_card_itself(jobs: &Jobs) {
    let done = |mut t: Tk, status: &str| {
        t.status = status.into();
        t
    };
    let tickets = [
        done(tk(702180, "alpha one"), "Сделано"),
        done(tk(11, "alpha two"), "Сделано"),
        done(tk(22, "alpha three"), OPEN),
        tk(33, "alpha four"),
    ];
    let cards = [card(1, "alpha", "Inbox", r#", "IntraserviceId": 702180"#)];
    let k = setup("closed", &cards, &tickets, Some(r#"{"ClosedStatusNames": ["Сделано"]}"#), true);
    rules_give(&base(&k), "alpha", &["Сделано"], &[702180, 33, 11]);
    k.select(&id(1));
    shows(jobs, &k, &["#33 alpha four", "#11 alpha two"], "закрытые — по настройке или по таблице; ни открытой, ни самой карточки");
}

fn a_read_only_board_gets_the_section_too(jobs: &Jobs) {
    let k = setup("read-only", &[inbox(1, "alpha bravo")], &alpha_and_charlie(), None, false);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "доска только для чтения, карточка без номера — похожие есть");
}

/// Все файлы папки с содержимым.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if path.is_dir() {
            out.extend(snapshot(&path));
        } else {
            out.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    out.sort();
    out
}

fn the_section_writes_nothing_and_asks_the_server_nothing(jobs: &Jobs) {
    let card = json!({"Id": world::card_key(1), "Title": "alpha bravo", "Status": "InProgress"});
    let e = centre::boot("sim-quiet", jobs, centre::Setup { cards: vec![card], ..Default::default() });
    write_base(&e.base, &[tk(11, "alpha bravo")]);
    centre::size(e.app.window.window(), 1280, 1600);
    e.fence();
    let (before, asked) = (snapshot(&e.dir), e.paths());
    e.app.window.invoke_select(world::card_key(1).into());
    expect_rows(jobs, &e.app.window, &["#11 alpha bravo"], "похожие у своей задачи");
    let (x, y) = row_place(&e.app.window, "#11 alpha bravo").centre();
    click_at(e.app.window.window(), x, y);
    until(jobs, || sees(&e.app.window, "других комментариев нет"));
    assert!(sees(&e.app.window, "других комментариев нет"), "проверка сама: раскрытая строка прочитана");
    e.fence();
    assert_eq!(e.paths(), asked, "раздел сервер не спрашивает");
    assert!(snapshot(&e.dir) == before, "раздел ничего не пишет");
}

// ---------- строка ----------

fn a_row_shows_title_solution_number_and_date(jobs: &Jobs) {
    let t = Tk { solution: "Очистил очередь печати".into(), day: "2026-03-07", ..tk(11, "alpha bravo") };
    let k = plain("row", &[inbox(1, "alpha bravo")], &[t]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "строка");
    let inside = inside_row(&k.app.window, "#11 alpha bravo");
    for part in ["alpha bravo", "Очистил очередь печати", "#11", "07.03.2026"] {
        assert!(inside.iter().any(|t| t.contains(part)), "в строке нет «{part}»: {inside:?}");
    }
    assert!(!inside.iter().any(|t| t.contains("ещё")), "повторов нет — о них ни слова: {inside:?}");
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "строка закрыта");
    assert_eq!(row_elements(&k.app.window)[0].accessible_expanded(), Some(false), "и это видно по имени");
}

fn a_ticket_closed_without_an_answer_says_so(jobs: &Jobs) {
    let k = plain("no-answer", &[inbox(1, "alpha bravo")], &[Tk { solution: String::new(), ..tk(11, "alpha bravo") }]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "строка");
    let inside = inside_row(&k.app.window, "#11 alpha bravo");
    assert!(inside.iter().any(|t| t.contains("ответа в заявке нет")), "{inside:?}");
    press_row(&k, "#11 alpha bravo");
    sees_after(jobs, &k, "Чем закрыли", "раскрытая");
    let heading = where_is(&k.app.window, "Чем закрыли").bottom();
    assert!(where_is(&k.app.window, "ответа в заявке нет").y >= heading - 0.5, "и в раскрытой, под «Чем закрыли»");
}

fn a_long_solution_of_many_lines_is_one_line_in_the_row(jobs: &Jobs) {
    let k = plain("one-line", &[inbox(1, "alpha bravo")], &alpha_and_charlie());
    // таблицу пишут и правят люди: перевод строки в ячейке — законный CSV
    let table = base(&k).join("tickets.csv");
    let text = fs::read_to_string(&table).unwrap();
    assert!(text.contains("Починили 11"), "проверка сама: ответ в таблице");
    fs::write(&table, text.replace("Починили 11", "\"Первая строка\nВторая строка\"")).unwrap();
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "строка");
    let inside = inside_row(&k.app.window, "#11 alpha bravo");
    let solution = inside.iter().find(|t| t.contains("Первая строка")).unwrap_or_else(|| panic!("начала ответа нет: {inside:?}"));
    assert!(!solution.contains('\n'), "начало ответа — одной строкой: {solution:?}");
}

fn repeats_are_counted_in_russian(jobs: &Jobs) {
    let cases = [
        ("alpha", 1, "такая же"),
        ("bravo", 2, "такие же"),
        ("charlie", 4, "такие же"),
        ("delta", 5, "таких же"),
        ("echo", 11, "таких же"),
        ("golf", 21, "такая же"),
    ];
    let mut tickets = Vec::new();
    for (n, (title, repeats, _)) in cases.iter().enumerate() {
        tickets.extend((0..=*repeats).map(|i| tk(100 * (n as i32 + 1) + i, title)));
    }
    let cards: Vec<String> = cases.iter().enumerate().map(|(n, c)| inbox(n as u32 + 1, c.0)).collect();
    let k = plain("repeats", &cards, &tickets);
    let mut wrong = Vec::new();
    for (n, (title, repeats, word)) in cases.iter().enumerate() {
        k.select(&id(n as u32 + 1));
        let label = format!("#{} {title}", 100 * (n as i32 + 1) + repeats);
        shows(jobs, &k, &[&label], "одинаковые — одной строкой");
        let inside = inside_row(&k.app.window, &label).join(" ");
        let expected = format!("· ещё {repeats} {word}");
        if !inside.contains(&expected) {
            wrong.push(format!("нет «{expected}» в «{inside}»"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---------- раскрытая строка ----------

fn a_click_opens_a_row_and_again_closes_it_one_at_a_time(jobs: &Jobs) {
    let tickets = [Tk { day: "2026-04-01", ..tk(11, "alpha bravo") }, Tk { day: "2026-02-01", ..tk(22, "alpha bravo charlie") }];
    let k = plain("open", &[inbox(1, "alpha bravo")], &tickets);
    k.select(&id(1));
    let (one, two) = ("#11 alpha bravo", "#22 alpha bravo charlie");
    shows(jobs, &k, &[one, two], "две строки");
    assert!(!sees(&k.app.window, "Чем закрыли"), "пока закрыты — подробностей нет");
    press_row(&k, one);
    assert_eq!(open_rows(&k.app.window), [one]);
    sees_after(jobs, &k, "Чем закрыли", "раскрытая");
    sees_after(jobs, &k, "Последние комментарии", "раскрытая");
    assert!(inputs(&k.app.window).iter().any(|(v, _)| v == "Починили 11"), "ответ — целиком и выделяется мышью");
    press_row(&k, two);
    assert_eq!(open_rows(&k.app.window), [two], "раскрыта одна");
    sees_after(jobs, &k, "Починили 22", "раскрытая вторая");
    assert!(!inputs(&k.app.window).iter().any(|(v, _)| v == "Починили 11"), "первая закрылась");
    press_row(&k, two);
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "щелчок по раскрытой — закрывает");
    assert!(!sees(&k.app.window, "Чем закрыли"));
    assert_eq!(rows(&k.app.window), [one, two], "строки на месте");
}

fn enter_and_space_open_and_close_a_row(jobs: &Jobs) {
    let k = plain("keys", &[inbox(1, "alpha bravo")], &[tk(11, "alpha bravo")]);
    k.select(&id(1));
    let label = "#11 alpha bravo";
    shows(jobs, &k, &[label], "строка");
    // с клавиатуры: щелчок в значение «В колонке» (за ним в панели без вложений только раздел) и Tab — на первую строку
    let age = k.app.window.get_panel().age.to_string();
    let (x, y) = look::input_with(&k.app.window, &age).centre();
    click_at(k.w(), x, y);
    k.key(Key::Tab);
    k.key(Key::Return);
    assert_eq!(open_rows(&k.app.window), [label], "Enter на строке раскрывает её");
    assert!(k.app.window.get_panel_open(), "и панель не закрывает");
    k.key(Key::Return);
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "Enter ещё раз — закрывает");
    k.key(" ");
    assert_eq!(open_rows(&k.app.window), [label], "пробел раскрывает");
    k.key(" ");
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "и закрывает");
}

fn an_open_row_stays_open_while_its_ticket_is_still_among_the_answers(jobs: &Jobs) {
    let tickets = [Tk { day: "2026-04-01", ..tk(11, "alpha bravo") }, Tk { day: "2026-02-01", ..tk(22, "charlie delta") }];
    let k = plain("kept", &[inbox(1, "alpha bravo")], &tickets);
    k.select(&id(1));
    let (one, two) = ("#11 alpha bravo", "#22 charlie delta");
    shows(jobs, &k, &[one], "проверка сама");
    press_row(&k, one);
    k.app.window.invoke_edit_title("alpha bravo charlie delta".into());
    shows(jobs, &k, &[one, two], "спросили снова, заявка среди ответов");
    assert_eq!(open_rows(&k.app.window), [one], "раскрытая осталась раскрытой");
    k.app.window.invoke_edit_title("charlie delta".into());
    shows(jobs, &k, &[two], "заявки среди ответов больше нет");
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "и другая сама не раскрывается");
    assert!(!sees(&k.app.window, "Чем закрыли"));
    k.app.window.invoke_edit_title("alpha bravo".into());
    shows(jobs, &k, &[one], "вернулась");
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "вернулась закрытой");
}

/// Одна заявка с такой перепиской, раскрытая.
fn opened(name: &str, jobs: &Jobs, t: Tk) -> Kit {
    let label = format!("#{} {}", t.id, t.title);
    let k = plain(name, &[inbox(1, &t.title)], std::slice::from_ref(&t));
    k.select(&id(1));
    shows(jobs, &k, &[&label], "строка");
    press_row(&k, &label);
    sees_after(jobs, &k, "Чем закрыли", "раскрытая");
    k
}

/// Раскрыта строка этой карточки: у другой та же заявка — закрыта.
fn an_open_row_does_not_come_along_to_another_card(jobs: &Jobs) {
    let k = plain("along", &[inbox(1, "alpha bravo"), inbox(2, "bravo alpha")], &[tk(11, "alpha bravo")]);
    k.select(&id(1));
    shows(jobs, &k, &["#11 alpha bravo"], "первая карточка");
    press_row(&k, "#11 alpha bravo");
    assert_eq!(open_rows(&k.app.window), ["#11 alpha bravo"], "проверка сама: раскрыта");
    k.select(&id(2));
    shows(jobs, &k, &["#11 alpha bravo"], "у второй — та же похожая");
    assert_eq!(open_rows(&k.app.window), Vec::<String>::new(), "и она закрыта");
}

fn the_last_three_comments_are_shown_oldest_first(jobs: &Jobs) {
    let more = vec![
        said("2026-03-10T10:00", "комментарий первый"),
        said("2026-03-11T10:00", "комментарий второй"),
        Said { internal: true, ..said("2026-03-12T10:00", "комментарий третий") },
        said("2026-03-13T10:00", ""),
        said("2026-03-16T10:00", "комментарий четвёртый"),
        said("2026-03-17T10:00", ""),
    ];
    let k = opened("comments", jobs, Tk { more, ..tk(11, "alpha bravo") });
    sees_after(jobs, &k, "комментарий четвёртый", "последние");
    assert!(!sees(&k.app.window, "комментарий первый"), "не больше трёх: самый старый не показан");
    let y = |part: &str| where_is(&k.app.window, part).y;
    let (two, three, four) = (y("комментарий второй"), y("комментарий третий"), y("комментарий четвёртый"));
    assert!(two < three && three < four, "старшие выше: {two}, {three}, {four}");
    // у каждого — своё: кто, когда и для своих ли
    let beside = |part: &str| -> Vec<String> {
        let line = where_is(&k.app.window, part).y - 24.0;
        shown_texts(&k.app.window).into_iter().filter(|(_, r)| (r.centre().1 - line - 9.0).abs() < 9.0).map(|p| p.0).collect()
    };
    for (part, when, internal) in [
        ("комментарий второй", "11.03.2026 10:00", false),
        ("комментарий третий", "12.03.2026 10:00", true),
        ("комментарий четвёртый", "16.03.2026 10:00", false),
    ] {
        let line = beside(part);
        let has = |text: &str| line.iter().any(|t| t == text);
        assert!(has("Мастер") && has(when) && has("внутр.") == internal, "строка над «{part}»: {line:?}");
        let y = where_is(&k.app.window, part).y;
        let left = |text: &str| shown_texts(&k.app.window).into_iter().rfind(|(t, r)| t == text && r.y < y).unwrap().1.x;
        assert!(left(when) < left("Мастер"), "когда — слева, кто — за ним");
    }
    // ответ, которым закрыли, — только в «Чем закрыли», вторым разом не повторяется
    let solutions = shown_texts(&k.app.window).into_iter().filter(|(t, r)| t.contains("Починили 11") && r.y > y("Последние комментарии"));
    assert_eq!(solutions.count(), 0, "решения среди комментариев нет");
    assert!(!sees(&k.app.window, "других комментариев нет"));
    assert!(!sees(&k.app.window, "читаю…"), "прочитано — пометки «читаю…» нет");
}

fn a_long_solution_is_not_repeated_among_the_comments(jobs: &Jobs) {
    // в таблице ответ обрезан до 300 знаков и идёт одной строкой, в файле — целиком и в две
    let solution = format!("Начало ответа мастера.\n{}конец-ответа", "переустановил драйвер и проверил печать ".repeat(20));
    let more = vec![said("2026-03-10T10:00", "комментарий до решения")];
    let k = opened("long-solution", jobs, Tk { solution, more, ..tk(11, "alpha bravo") });
    sees_after(jobs, &k, "комментарий до решения", "последние");
    let heading = where_is(&k.app.window, "Последние комментарии").y;
    let again = shown_texts(&k.app.window).into_iter().filter(|(t, r)| t.contains("Начало ответа мастера") && r.y > heading);
    assert_eq!(again.count(), 0, "длинный ответ, которым закрыли, среди комментариев не повторяется");
    let answer = shown_texts(&k.app.window).into_iter().find(|(t, r)| t.starts_with("Начало ответа мастера") && r.y < heading);
    let answer = answer.expect("ответ раскрытой — над комментариями").0;
    assert!(
        answer.ends_with("конец-ответа"),
        "ответ — целиком, а не 300 знаков из таблицы: …{:?}",
        answer.chars().rev().take(20).collect::<String>()
    );
}

/// «Да» — начало слова «Данные», но не тот же ответ.
fn a_short_answer_does_not_hide_a_comment_that_begins_like_it(jobs: &Jobs) {
    let more = vec![said("2026-03-10T10:00", "Проверьте порт"), said("2026-03-17T10:00", "Данные так и не появились")];
    let k = opened("short-answer", jobs, Tk { solution: "Да".into(), more, ..tk(11, "alpha bravo") });
    sees_after(jobs, &k, "Данные так и не появились", "сказанное после ответа");
    let heading = where_is(&k.app.window, "Последние комментарии").y;
    let again = shown_texts(&k.app.window).into_iter().filter(|(t, r)| t == "Да" && r.y > heading);
    assert_eq!(again.count(), 0, "сам ответ среди комментариев не повторяется");
}

/// Заявку выгрузили снова, пока строка раскрыта: под ней — новое, а не прочитанное в первый раз.
fn an_open_row_reads_its_file_again_after_a_new_answer(jobs: &Jobs) {
    let first = Tk { more: vec![said("2026-03-10T10:00", "комментарий прежний")], ..tk(11, "alpha bravo") };
    let k = opened("reread", jobs, first.clone());
    sees_after(jobs, &k, "комментарий прежний", "раскрытая");
    let more = vec![said("2026-03-10T10:00", "комментарий прежний"), said("2026-03-16T10:00", "комментарий новый")];
    write_base(&base(&k), &[Tk { more, ..first }]);
    k.app.window.invoke_edit_description("снова".into());
    sees_after(jobs, &k, "комментарий новый", "спросили снова");
    assert_eq!(open_rows(&k.app.window), ["#11 alpha bravo"], "строка всё это время раскрыта");
}

fn a_ticket_with_no_other_comments_says_so(jobs: &Jobs) {
    let k = opened("alone", jobs, Tk { more: vec![said("2026-03-10T10:00", "")], ..tk(11, "alpha bravo") });
    sees_after(jobs, &k, "других комментариев нет", "кроме решения ничего");
}

fn a_comment_over_600_characters_is_cut_at_a_word(jobs: &Jobs) {
    let long = "слово ".repeat(150).trim_end().to_string(); // 899 знаков
    let exact = format!("{}{}", "ровно ".repeat(99), "ровно!"); // 600 знаков
    assert_eq!(exact.chars().count(), 600, "проверка сама");
    let more = vec![said("2026-03-10T10:00", &long), said("2026-03-11T10:00", &exact)];
    let k = opened("cut", jobs, Tk { more, ..tk(11, "alpha bravo") });
    sees_after(jobs, &k, "слово слово", "длинный комментарий");
    let shown = shown_texts(&k.app.window).into_iter().map(|p| p.0).find(|t| t.starts_with("слово слово")).expect("длинный есть");
    let kept = shown.strip_suffix('…').unwrap_or_else(|| panic!("обрезанный кончается «…»: {shown:?}")).trim_end();
    assert!(kept.chars().count() <= 600 && kept.chars().count() > 550, "около 600 знаков, а не {}", kept.chars().count());
    assert!(long.starts_with(kept) && kept.ends_with("слово"), "обрезан по слову: …{:?}", kept.chars().rev().take(12).collect::<String>());
    assert!(shown_texts(&k.app.window).iter().any(|(t, _)| t == &exact), "ровно 600 знаков — целиком");
}

fn a_row_whose_file_is_gone_stays_and_says_so(jobs: &Jobs) {
    let k = plain("gone", &[inbox(1, "alpha bravo")], &[tk(11, "alpha bravo")]);
    k.select(&id(1));
    let label = "#11 alpha bravo";
    shows(jobs, &k, &[label], "строка");
    fs::remove_file(file_of(&base(&k), 11)).unwrap();
    press_row(&k, label);
    sees_after(jobs, &k, "файла заявки в базе уже нет", "файл удалили");
    assert_eq!(rows(&k.app.window), [label], "строка остаётся");
    assert_eq!(open_rows(&k.app.window), [label]);
    assert!(inputs(&k.app.window).iter().any(|(v, _)| v == "Починили 11"), "ответ из таблицы виден и без файла");
}

#[cfg(target_os = "linux")]
fn the_note_says_reading_until_the_file_is_read(jobs: &Jobs) {
    let tickets = [
        Tk { day: "2026-04-01", more: vec![said("2026-03-10T10:00", "комментарий первой")], ..tk(11, "alpha bravo") },
        Tk {
            day: "2026-02-01", more: vec![said("2026-01-10T10:00", "комментарий второй")], ..tk(22, "alpha bravo charlie")
        },
    ];
    let k = plain("reading", &[inbox(1, "alpha bravo")], &tickets);
    k.select(&id(1));
    let (one, two) = ("#11 alpha bravo", "#22 alpha bravo charlie");
    shows(jobs, &k, &[one, two], "две строки");
    let gate = Gate::new(&file_of(&base(&k), 11));
    // читай окно файл само, щелчок повис бы: через 10 с отдаём содержимое в любом случае
    let (path, bytes, done) = (gate.path.clone(), gate.bytes.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let finished = done.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(10));
        if !finished.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = fs::OpenOptions::new().write(true).open(path).map(|f| give(f, &bytes));
        }
    });
    press_row(&k, one);
    let reader = asked_for(jobs, &gate, "чтение файла раскрытой заявки");
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(sees(&k.app.window, "читаю…"), "пока файл читается — «читаю…»");
    assert!(!sees(&k.app.window, "других комментариев нет") && !sees(&k.app.window, "уже нет"), "и ничего сверх того");
    // другую раскрыли, не дождавшись: её комментарии — под ней, прежние не приходят к чужой строке
    press_row(&k, two);
    let early = until(jobs, || sees(&k.app.window, "комментарий второй"));
    let since = common::window::posted();
    give(reader, &gate.bytes);
    if early {
        common::window::wait_posted("поздний ответ о первой", since, 1, std::time::Duration::from_secs(5));
        until(jobs, || true);
    }
    sees_after(jobs, &k, "комментарий второй", "вторая");
    assert!(!sees(&k.app.window, "комментарий первой"), "поздние комментарии первой не показаны под второй");
    assert_eq!(open_rows(&k.app.window), [two]);
}

// ---------- кнопки ----------

fn the_search_button_opens_the_search_window_on_the_number(jobs: &Jobs) {
    let k = opened("search", jobs, tk(702181, "alpha bravo"));
    click(k.w(), &k.app.window, "В окне поиска", Role::Button);
    assert!(k.app.finder.window().is_visible(), "окно поиска открыто");
    assert_eq!(k.app.finder.get_words(), "702181", "на номере заявки");
}

fn the_browser_button_opens_the_url_through_the_opener(jobs: &Jobs) {
    let k = opened("browser", jobs, tk(11, "alpha bravo"));
    let opened_urls = Rc::new(RefCell::new(Vec::new()));
    let sink = opened_urls.clone();
    k.app.use_opener(move |u| sink.borrow_mut().push(u.to_string()));
    click(k.w(), &k.app.window, "В браузере", Role::Button);
    assert_eq!(*opened_urls.borrow(), ["https://is.example/Task/View/11"]);
}

fn a_ticket_without_a_web_url_has_no_browser_button(jobs: &Jobs) {
    let k = opened("no-url", jobs, Tk { site: "ftp://is.example", ..tk(11, "alpha bravo") });
    assert_eq!(find(&k.app.window, "В окне поиска", Role::Button).len(), 1, "проверка сама: кнопки раскрытой на месте");
    assert_eq!(find(&k.app.window, "В браузере", Role::Button).len(), 0, "не http(s) — кнопки нет");
}

#[test]
fn similar_solved_tickets_in_the_panel() {
    run_sections(&[
        ("раздел появляется сам", the_section_appears_by_itself_when_a_card_is_selected),
        ("другая карточка — прежние строки ушли", another_card_takes_the_former_rows_away_at_once),
        ("правка названия", a_typed_title_is_asked_about_again),
        ("правка описания", a_typed_description_is_asked_about_again),
        ("сервис с сервера", a_service_read_from_the_server_is_asked_about_again),
        ("открыли и закрыли на доске", a_ticket_opened_or_closed_on_the_board_is_asked_about_again),
        ("выгрузка карточки", an_export_into_the_base_is_asked_about_again),
        ("заход выгрузки", a_pass_that_wrote_the_base_is_asked_about_again),
        ("другая папка в настройках", another_folder_in_the_settings_is_asked_about_again),
        ("нет таблицы", without_a_table_there_is_neither_section_nor_line),
        ("похожих нет", a_base_with_nothing_alike_says_so_without_a_section),
        ("только закрытые и не сама", only_closed_tickets_and_not_the_card_itself),
        ("только чтение и без номера", a_read_only_board_gets_the_section_too),
        ("ничего не пишет и не спрашивает сервер", the_section_writes_nothing_and_asks_the_server_nothing),
        ("что в строке", a_row_shows_title_solution_number_and_date),
        ("без ответа", a_ticket_closed_without_an_answer_says_so),
        ("ответ одной строкой", a_long_solution_of_many_lines_is_one_line_in_the_row),
        ("повторы", repeats_are_counted_in_russian),
        ("щелчок раскрывает", a_click_opens_a_row_and_again_closes_it_one_at_a_time),
        ("Enter и пробел", enter_and_space_open_and_close_a_row),
        ("раскрытая переживает новый ответ", an_open_row_stays_open_while_its_ticket_is_still_among_the_answers),
        ("три последних комментария", the_last_three_comments_are_shown_oldest_first),
        ("длинное решение не повторяется", a_long_solution_is_not_repeated_among_the_comments),
        ("других комментариев нет", a_ticket_with_no_other_comments_says_so),
        ("обрезка по слову", a_comment_over_600_characters_is_cut_at_a_word),
        ("файл пропал", a_row_whose_file_is_gone_stays_and_says_so),
        ("в окне поиска", the_search_button_opens_the_search_window_on_the_number),
        ("в браузере", the_browser_button_opens_the_url_through_the_opener),
        ("без ссылки нет кнопки", a_ticket_without_a_web_url_has_no_browser_button),
        ("другая папка в окне поиска", another_folder_chosen_in_the_search_window_is_asked_about_again),
        ("не прочиталось — спросить снова", a_base_that_was_not_there_is_asked_again_when_the_card_is_chosen_again),
        ("базы не стало — раздел на месте", a_base_that_went_away_does_not_take_the_section_with_it),
        ("фокус был в раскрытой", closing_a_row_with_the_focus_inside_gives_the_keys_back_to_the_board),
        ("закрылась сама, а печатают заметку", a_row_that_closes_by_itself_does_not_take_the_focus_from_a_field),
        ("выгрузка из окна поиска", an_export_from_the_search_window_is_asked_about_again),
        ("раскрытая — не у другой карточки", an_open_row_does_not_come_along_to_another_card),
        #[cfg(target_os = "linux")]
        ("пауза и после правки", a_typed_title_waits_for_the_pause_too),
        #[cfg(target_os = "linux")]
        ("спрошено раз", an_answered_question_is_not_asked_again),
        ("раскрытую перечитывают", an_open_row_reads_its_file_again_after_a_new_answer),
        ("короткий ответ", a_short_answer_does_not_hide_a_comment_that_begins_like_it),
        #[cfg(target_os = "linux")]
        ("пауза перед чтением", the_base_is_read_only_after_the_panel_pause),
        #[cfg(target_os = "linux")]
        ("закрытая панель", a_closed_panel_asks_nothing_and_opening_it_asks),
        #[cfg(target_os = "linux")]
        ("поздний ответ о прежней карточке", a_late_answer_about_the_former_card_is_dropped),
        #[cfg(target_os = "linux")]
        ("прежние строки, пока спрашивают снова", the_former_rows_stay_while_the_same_card_is_asked_again),
        #[cfg(target_os = "linux")]
        ("«читаю…»", the_note_says_reading_until_the_file_is_read),
        #[cfg(target_os = "linux")]
        ("одно чтение за раз", one_reading_of_the_base_at_a_time),
    ]);
}
