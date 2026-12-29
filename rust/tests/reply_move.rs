//! Перенёс карточку рукой — форма «Ответить…» предлагает тот же шаг в Интрасервисе (1.14.0, карточка Р4, часть B и «R4b»). Карточка на
//! доске переезжает всегда и сразу; в Интрасервис не уходит ничего, пока не нажата кнопка отправки. В конце каждого сценария — счёт
//! записей (`Env::puts`). Оракул: `MainViewModel.Status.cs` (`OfferStatusAsync`): кому предлагать, что выбрано и какими словами сказано,
//! почему не выбрано. Сервер и доска — `common/reply_kit.rs`; сама форма — `reply_app.rs`.

mod common;
#[path = "common/reply_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::Jobs;
use kit::*;
use look::{Role, drag, key as press, place};
use serde_json::{Value, json};
use slint::platform::{Key, PointerEventButton};
use slint::{ComponentHandle, Model};
use ticketboard::board::Status;

const WORDS: &str = "Лоток отрегулирован, проверьте печать накладной";
const ONLY_BOARD: &str = "Только на доске";
const HEADING_A: &str = "Ответ в заявку #702180";

const INBOX: i32 = 0;
const IN_PROGRESS: i32 = 1;
const WAITING: i32 = 2;
const COMPLETED: i32 = 3;

/// Разрешены обе галочки; `StatusOnMove` не задан — обычное правило по колонке.
fn on(name: &str, jobs: &Jobs) -> Env {
    boot(name, jobs, json!({"AllowStatusWrite": true}))
}

fn mapped(name: &str, jobs: &Jobs, map: Value) -> Env {
    boot(name, jobs, json!({"AllowStatusWrite": true, "StatusOnMove": map}))
}

fn status(id: i32, name: &str) -> Value {
    json!({"Id": id, "Name": name})
}

/// Статус назначен каждой колонке: любой перенос рукой что-то предложил бы.
fn every_column() -> Value {
    json!({"Inbox": status(OPENED, "Открыта"), "InProgress": status(CANCELLED, "Отменена"), "Waiting": status(WAITS, WAITS_NAME),
        "Done": status(DONE, "Выполнена")})
}

/// «Статус» в панели и пункт меню карточки зовут один обратный вызов окна.
fn move_to(e: &Env, n: i32, column: i32) {
    e.select(n);
    e.w().invoke_move_to(column);
}

/// После переноса рукой открылась форма этой заявки; закрывается она «Только на доске».
#[track_caller]
fn offered_form(e: &Env, n: i32) {
    e.wait("перенесли рукой — открылась форма «Ответить…»", || e.is_open());
    let r = e.r();
    assert_eq!(r.heading.as_str(), format!("Ответ в заявку #{n}"), "форма — о перенесённой заявке{}", e.dump());
    assert_eq!(r.close_text.as_str(), ONLY_BOARD, "кнопка закрытия после переноса{}", e.dump());
}

/// Форма после переноса прочитана, в ней выбран этот статус и сказать нечего.
#[track_caller]
fn offers(e: &Env, n: i32, column: i32, chosen: &str) {
    offered_form(e, n);
    e.loaded();
    assert_eq!(e.chosen(), chosen, "предложен статус колонки{}", e.dump());
    assert_eq!(e.column(n), column, "карточка на доске переехала{}", e.dump());
}

/// «Только на доске»: формы нет, карточка там, куда её положили, в Интрасервис ничего.
#[track_caller]
fn only_on_the_board(e: &Env, n: i32, column: i32) {
    e.w().invoke_reply_close();
    e.turn();
    assert!(!e.is_open(), "«Только на доске» закрывает форму{}", e.dump());
    assert_eq!(e.column(n), column, "карточка остаётся в новой колонке");
    e.puts(0, ONLY_BOARD);
}

/// Карточка переехала, а формы нет и Интрасервис не спрашивали.
#[track_caller]
fn silent(e: &Env, n: i32, column: i32, before: &[String], what: &str) {
    e.turn();
    assert!(!e.is_open(), "{what}: форма не открывается{}", e.dump());
    assert_eq!(e.column(n), column, "{what}: где карточка{}", e.dump());
    e.puts(0, what);
    assert_eq!(e.paths(), before, "{what}: запросов в Интрасервис нет");
}

/// Середина карточки на экране.
#[track_caller]
fn card_point(e: &Env, label: &str, part: f32) -> (f32, f32) {
    let r = place(e.w(), label, Role::ListItem);
    (r.x + r.w / 2.0, r.y + r.h * part)
}

/// Унести карточку мышью в колонку (ниже её шапки).
#[track_caller]
fn drag_to(e: &Env, label: &str, column: &str) {
    let from = card_point(e, label, 0.5);
    let to = place(e.w(), column, Role::List);
    drag(e.w().window(), from, (to.x + to.w / 2.0, to.y + 120.0));
}

// ---------- каждый путь руки ----------

fn dragging_with_the_mouse_offers(jobs: &Jobs) {
    let e = on("drag", jobs);
    // выбрана другая: форма — о той, что несли
    e.select(B);
    drag_to(&e, "#702180 Принтер", "Готово");
    assert_eq!(e.column(A), COMPLETED, "проверка сама: карточку унесли мышью{}", e.dump());
    offers(&e, A, COMPLETED, "Выполнена");
    only_on_the_board(&e, A, COMPLETED);
}

fn arrows_on_the_board_offer(jobs: &Jobs) {
    let e = on("arrows", jobs);
    e.select(A);
    press(e.w().window(), Key::RightArrow, false);
    assert_eq!(e.column(A), WAITING, "проверка сама: → перенесла{}", e.dump());
    offers(&e, A, WAITING, WAITS_NAME);
    only_on_the_board(&e, A, WAITING);
    // ← — тоже рука: у «Входящих» статус из настроек
    let e = mapped("arrows-left", jobs, every_column());
    e.select(A);
    press(e.w().window(), Key::LeftArrow, false);
    assert_eq!(e.column(A), INBOX, "проверка сама: ← перенесла{}", e.dump());
    offers(&e, A, INBOX, "Открыта");
    only_on_the_board(&e, A, INBOX);
}

fn the_status_list_of_the_panel_offers(jobs: &Jobs) {
    let e = on("panel", jobs);
    e.select(A);
    e.w().set_panel_open(true);
    slint::platform::update_timers_and_animations();
    look::click(e.w().window(), e.w(), "Колонка карточки", Role::Combobox);
    press(e.w().window(), Key::DownArrow, false);
    press(e.w().window(), Key::Return, false);
    assert_eq!(e.column(A), WAITING, "проверка сама: «Статус» в панели перенёс{}", e.dump());
    offers(&e, A, WAITING, WAITS_NAME);
    only_on_the_board(&e, A, WAITING);
}

fn the_card_menu_offers(jobs: &Jobs) {
    // открытого меню в дереве окна нет: пункт «Готово» зовёт `move-to(3)` у выбранной карточки (card_menu.rs держит разметку)
    let e = on("menu", jobs);
    let (x, y) = card_point(&e, "#702180 Принтер", 0.5);
    look::button(e.w().window(), x, y, PointerEventButton::Right, true);
    look::button(e.w().window(), x, y, PointerEventButton::Right, false);
    press(e.w().window(), Key::Escape, false);
    assert_eq!(e.w().get_selected_key().as_str(), key(A), "проверка сама: правая кнопка выбрала карточку");
    e.w().invoke_move_to(COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    only_on_the_board(&e, A, COMPLETED);
}

// ---------- что предложено ----------

fn a_status_from_the_settings_wins(jobs: &Jobs) {
    let e = mapped("map", jobs, json!({"Done": status(CANCELLED, "Отменена"), "InProgress": status(OPENED, "Открыта")}));
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Отменена");
    only_on_the_board(&e, A, COMPLETED);
    // своя настройка есть и у колонки, которой обычное правило не предлагает ничего
    move_to(&e, A, IN_PROGRESS);
    offers(&e, A, IN_PROGRESS, "Открыта");
    only_on_the_board(&e, A, IN_PROGRESS);
}

fn null_in_the_settings_is_the_usual_rule(jobs: &Jobs) {
    let e = mapped("null", jobs, Value::Null);
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    only_on_the_board(&e, A, COMPLETED);
}

fn columns_without_a_status_offer_nothing(jobs: &Jobs) {
    let cases = [
        ("обычное правило, «Входящие»", Value::Null, INBOX),
        ("в настройках только «Готово», переносят в «Ждёт ответа»", json!({"Done": status(DONE, "Выполнена")}), WAITING),
        ("в настройках только «Ждёт ответа», переносят в «Готово»", json!({"Waiting": status(WAITS, WAITS_NAME)}), COMPLETED),
        ("в настройках пустой список", json!({}), COMPLETED),
    ];
    for (what, map, column) in cases {
        let e = mapped("no-column", jobs, map);
        e.select(A);
        let before = e.paths();
        e.w().invoke_move_to(column);
        silent(&e, A, column, &before, what);
    }
    // в «В работе» по обычному правилу — тоже ничего
    let e = on("to-work", jobs);
    move_to(&e, A, INBOX);
    let before = e.paths();
    e.w().invoke_move_to(IN_PROGRESS);
    silent(&e, A, IN_PROGRESS, &before, "обычное правило, «В работе»");
}

#[track_caller]
fn says_why(e: &Env, note: &str) {
    move_to(e, A, COMPLETED);
    offered_form(e, A);
    e.loaded();
    assert_eq!((e.chosen().as_str(), e.note().as_str()), ("", note), "статус не выбран, и сказано почему{}", e.dump());
    only_on_the_board(e, A, COMPLETED);
}

fn a_status_of_another_server(jobs: &Jobs) {
    // название другое и номер другой: буква в букву, как у C#
    for (id, name) in [(DONE, "Закрыта подрядчиком"), (999, "Выполнена")] {
        let e = mapped("foreign", jobs, json!({"Done": status(id, name)}));
        says_why(
            &e,
            &format!("В настройках для «Готово» — «{name}», а на сервере такого статуса нет: выберите сами или «Только на доске»."),
        );
    }
}

fn a_status_the_rights_do_not_allow(jobs: &Jobs) {
    for (what, map) in [("из настроек", json!({"Done": status(DONE, "Выполнена")})), ("обычное правило", Value::Null)]
    {
        let e = mapped("rights", jobs, map);
        e.world.edit(A, |t| t.rights = Some(vec![OPENED, CANCELLED, WAITS]));
        eprintln!("  {what}");
        says_why(&e, "«Выполнена» этой заявке сейчас недоступен — права не дают. Можно выбрать из доступных.");
    }
}

fn a_ticket_already_in_that_status_closes_the_form(jobs: &Jobs) {
    let cases = [
        ("обычное правило", Value::Null, DONE),
        ("из настроек", json!({"Done": status(CANCELLED, "Отменена")}), CANCELLED),
        // сравнивают номер, как C#: название в настройках при этом не важно
        ("номер тот же, название чужое", json!({"Done": status(CANCELLED, "Снята")}), CANCELLED),
    ];
    for (what, map, now) in cases {
        let e = mapped("already", jobs, map);
        e.world.edit(A, |t| t.status = now);
        e.world.hold("GET");
        move_to(&e, A, COMPLETED);
        offered_form(&e, A);
        e.world.release();
        e.wait("в Интрасервисе статус уже тот — форма закрылась сама", || !e.is_open());
        assert!(!e.w().get_dialog_open() && e.w().get_sync_message().is_empty(), "{what}: молча{}", e.dump());
        assert_eq!(e.column(A), COMPLETED, "{what}: карточка переехала");
        e.puts(0, what);
    }
}

fn words_typed_keep_the_form_open(jobs: &Jobs) {
    let e = on("already-typed", jobs);
    e.world.edit(A, |t| t.status = DONE);
    e.world.hold("GET");
    move_to(&e, A, COMPLETED);
    offered_form(&e, A);
    e.write(WORDS);
    e.world.release();
    e.loaded();
    assert_eq!((e.w().get_reply_text().as_str(), e.chosen().as_str()), (WORDS, ""), "набранное не пропадает{}", e.dump());
    only_on_the_board(&e, A, COMPLETED);
}

fn a_draft_comes_with_its_words_and_the_offered_status(jobs: &Jobs) {
    let e = on("draft", jobs);
    e.select(A);
    e.open(A);
    e.write(WORDS);
    e.w().invoke_reply_internal(true);
    e.choose("Открыта");
    e.w().invoke_reply_close();
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    assert_eq!((e.w().get_reply_text().as_str(), e.r().internal), (WORDS, true), "слова и «кто увидит» — из черновика{}", e.dump());
    let was = e.world.ticket(A).changed;
    e.send();
    e.sent();
    let want = json!({"StatusId": DONE, "Comment": WORDS, "IsPrivateComment": true, "Changed": was});
    assert_eq!(e.puts(1, "черновик и статус переноса")[0].1, want);
}

/// Что осталось черновиком: признак на кнопке, а открыв снова — слова, «только сотрудники» и статус.
fn left(e: &Env) -> (bool, String, bool, String) {
    let marked = e.w().get_reply_draft();
    e.open(A);
    (marked, e.w().get_reply_text().to_string(), e.r().internal, e.chosen())
}

/// «Только на доске»: предложенный статус выбрал не человек — в черновике его нет; набранное человеком — остаётся.
fn what_is_left_of_an_offer_closed_with_only_the_board(jobs: &Jobs) {
    let none = || String::new();
    // не трогали: прежний черновик — как был, весь
    let e = on("left-old", jobs);
    e.select(A);
    e.open(A);
    e.write(WORDS);
    e.w().invoke_reply_internal(true);
    e.choose("Открыта");
    e.w().invoke_reply_close();
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    e.w().invoke_reply_close();
    assert_eq!(left(&e), (true, WORDS.into(), true, "Открыта".into()), "черновик до переноса цел{}", e.dump());
    // слов нет — и черновика нет, хоть статус и выбирали
    let e = on("left-empty", jobs);
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    e.choose("Открыта");
    e.w().invoke_reply_close();
    assert_eq!(left(&e), (false, none(), false, none()), "без слов оставлять нечего{}", e.dump());
    // слова — остаются, предложенный статус — нет
    let e = on("left-words", jobs);
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    e.write(WORDS);
    e.w().invoke_reply_close();
    assert_eq!(left(&e), (true, WORDS.into(), false, none()), "«Выполнена» предложила программа{}", e.dump());
    // а свой статус — выбор человека
    let e = on("left-own", jobs);
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    e.write(WORDS);
    e.choose("Открыта");
    e.w().invoke_reply_close();
    assert_eq!(left(&e), (true, WORDS.into(), false, "Открыта".into()), "статус выбрал человек{}", e.dump());
    e.puts(0, "закрывали, не отправляя");
}

// ---------- отправка ----------

fn sending_from_the_offer_is_one_put(jobs: &Jobs) {
    let e = on("send", jobs);
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    e.puts(0, "форма открыта, кнопку не нажимали");
    e.write(WORDS);
    let was = e.world.ticket(A).changed;
    e.send();
    e.sent();
    let puts = e.puts(1, "отправка после переноса");
    let want = json!({"StatusId": DONE, "Comment": WORDS, "IsPrivateComment": false, "Changed": was});
    assert_eq!(puts[0], (format!("/api/task/{A}"), want));
    assert_eq!(e.column(A), COMPLETED, "карточка там, куда её положили");
    e.turn();
    assert!(!e.is_open(), "отправка сама новую форму не открывает{}", e.dump());
}

fn the_card_stays_where_it_was_put(jobs: &Jobs) {
    // статус «Выполнена» обычно уводит в «Готово», а карточку положили во «Входящие»
    let e = mapped("stays", jobs, json!({"Inbox": status(DONE, "Выполнена")}));
    move_to(&e, A, INBOX);
    offers(&e, A, INBOX, "Выполнена");
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "статус после переноса")[0].1["StatusId"], json!(DONE));
    assert_eq!(e.column(A), INBOX, "карточка остаётся, куда её положили");
    e.app.save_now(); // доска пишется через паузу после правки
    assert_eq!(e.saved(A).0, Status::Inbox, "и на диске");
    // обычная «Ответить…» после этого снова переносит сама и закрывается словом «Закрыть»
    e.open(A);
    assert_eq!(e.r().close_text.as_str(), "Закрыть");
    e.choose(WAITS_NAME);
    e.send();
    e.sent();
    assert_eq!(e.column(A), WAITING, "обычный ответ переносит карточку по статусу");
    e.puts(2, "два ответа");
}

fn another_status_chosen_by_the_person_does_not_move_the_card(jobs: &Jobs) {
    let e = on("other", jobs);
    move_to(&e, A, COMPLETED);
    offers(&e, A, COMPLETED, "Выполнена");
    e.choose(WAITS_NAME);
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "выбрали другой статус")[0].1["StatusId"], json!(WAITS));
    assert_eq!(e.column(A), COMPLETED, "карточка там, куда её положила рука");
}

fn the_move_after_an_answer_offers_nothing(jobs: &Jobs) {
    let e = mapped("after-send", jobs, every_column());
    e.select(A);
    e.open(A);
    e.choose("Выполнена");
    e.send();
    e.sent();
    e.turn();
    assert!(!e.is_open(), "карточку перенёс сам ответ — формы нет{}", e.dump());
    assert_eq!(e.column(A), COMPLETED);
    e.puts(1, "один ответ");
}

fn a_ticket_not_read_is_retried_and_offered(jobs: &Jobs) {
    let e = on("retry", jobs);
    e.world.break_down(&format!("/api/task/{A}"), 500);
    move_to(&e, A, COMPLETED);
    offered_form(&e, A);
    e.wait("не прочиталось", || e.r().failed);
    assert_eq!(e.column(A), COMPLETED, "перенос стоит");
    e.world.mend();
    e.w().invoke_reply_retry();
    e.loaded();
    assert_eq!((e.chosen().as_str(), e.r().close_text.as_str()), ("Выполнена", ONLY_BOARD), "после «Повторить» — то же{}", e.dump());
    only_on_the_board(&e, A, COMPLETED);
}

// ---------- когда не предлагать ----------

fn switched_off_the_card_just_moves(jobs: &Jobs) {
    let cases = [
        ("перенос не предлагает", json!({"AllowStatusWrite": false})),
        ("поля AllowStatusWrite нет", json!({})),
        ("ответы выключены", json!({"AllowStatusWrite": true, "AllowIntraserviceWrite": false})),
        ("Интрасервис выключен", json!({"AllowStatusWrite": true, "UseIntraservice": false})),
    ];
    for (what, settings) in cases {
        let e = boot("off", jobs, settings);
        e.select(A);
        let before = e.paths();
        e.w().invoke_move_to(COMPLETED);
        silent(&e, A, COMPLETED, &before, what);
    }
}

fn without_a_client_or_a_number_the_card_just_moves(jobs: &Jobs) {
    let e = mapped("no-number", jobs, every_column());
    e.w().invoke_select(key(PLAIN).into());
    let before = e.paths();
    e.w().invoke_move_to(COMPLETED);
    e.turn();
    assert!(!e.is_open(), "у карточки без номера формы нет{}", e.dump());
    assert_eq!(e.w().get_columns().row_data(COMPLETED as usize).unwrap().cards.row_count(), 1, "карточка переехала");
    e.puts(0, "без номера");
    assert_eq!(e.paths(), before, "без номера: запросов нет");
    e.app.use_client(None);
    e.select(A);
    let before = e.paths();
    e.w().invoke_move_to(COMPLETED);
    silent(&e, A, COMPLETED, &before, "пароля нет");
}

fn a_read_only_board_moves_nothing_and_asks_nothing(jobs: &Jobs) {
    let e = boot_as("read-only", jobs, json!({"AllowStatusWrite": true}), false);
    e.select(A);
    let before = e.paths();
    e.w().invoke_move_to(COMPLETED);
    e.w().invoke_shift(1);
    silent(&e, A, IN_PROGRESS, &before, "доска только для чтения");
}

fn a_move_inside_a_column_is_no_move(jobs: &Jobs) {
    let e = mapped("inside", jobs, every_column());
    e.select(A);
    let before = e.paths();
    e.w().invoke_move_to(IN_PROGRESS);
    silent(&e, A, IN_PROGRESS, &before, "та же колонка из списка");
    let top = card_point(&e, "#702180 Принтер", 0.25);
    let from = card_point(&e, "#702181 Сканер", 0.5);
    drag(e.w().window(), from, top);
    let column = e.w().get_columns().row_data(IN_PROGRESS as usize).unwrap();
    assert_eq!(column.cards.row_data(0).unwrap().number.as_str(), "#702181", "проверка сама: карточку переставили мышью");
    silent(&e, B, IN_PROGRESS, &before, "перестановка мышью внутри колонки");
}

fn past_the_edge_there_is_no_move(jobs: &Jobs) {
    // карточку кладут в «Готово», пока перенос ничего не предлагает, и включают предложение
    let e = boot("edge", jobs, json!({"StatusOnMove": every_column()}));
    move_to(&e, A, COMPLETED);
    // выбранную карточку новые настройки перечитывают в потоке — её запрос попал бы между «до» и «после»
    e.w().invoke_select("".into());
    apply(&e, |s| s.set_allow_status_offer(true));
    e.select(A);
    let before = e.paths();
    e.w().invoke_shift(1);
    e.w().invoke_move_to(COMPLETED);
    silent(&e, A, COMPLETED, &before, "«Готово» → «Готово»");
}

fn f5_offers_nothing(jobs: &Jobs) {
    // F5: в Интрасервисе закрыта — «Перенести» в «Готово»
    let e = mapped("f5", jobs, every_column());
    e.world.turn(A, DONE);
    e.select(A);
    e.w().invoke_refresh_all();
    e.wait("F5 спросил о закрытых", || e.w().get_dialog_open());
    e.w().invoke_dialog_accept();
    e.turn();
    assert_eq!(e.column(A), COMPLETED, "проверка сама: F5 перенёс карточку{}", e.dump());
    assert!(!e.is_open(), "F5: форма не открывается{}", e.dump());
    e.puts(0, "F5");
}

/// Заявитель ответил — автообновление переносит из «Ждёт ответа» в «В работу».
fn auto_sync_offers_nothing(jobs: &Jobs) {
    let e = boot("auto", jobs, json!({"StatusOnMove": every_column()}));
    move_to(&e, A, WAITING);
    // переписка, что открыта в панели, считается прочитанной — карточку отпускаем
    e.w().invoke_select("".into());
    let synced = |e: &Env| {
        assert!(e.app.auto_sync_now(), "проверка сама: заход начат");
        e.wait("заход автообновления кончился", || !e.app.auto_sync_running());
    };
    synced(&e);
    apply(&e, |s| s.set_allow_status_offer(true));
    e.world.say(A, REQUESTER, "Всё равно не печатает");
    synced(&e);
    assert_eq!(e.column(A), IN_PROGRESS, "проверка сама: автообновление перенесло карточку{}", e.dump());
    assert!(!e.is_open(), "автообновление: форма не открывается{}", e.dump());
    e.puts(0, "автообновление");
}

// ---------- форма уже открыта, два переноса ----------

fn an_open_form_is_not_replaced(jobs: &Jobs) {
    let e = on("open-already", jobs);
    e.select(A);
    e.open(A);
    e.write(WORDS);
    e.w().invoke_move_to(COMPLETED);
    e.turn();
    assert_eq!(e.column(A), COMPLETED, "перенос стоит");
    let r = e.r();
    assert_eq!(
        (e.is_open(), r.heading.as_str(), r.close_text.as_str(), e.chosen().as_str(), e.w().get_reply_text().as_str()),
        (true, HEADING_A, "Закрыть", "", WORDS),
        "открытая форма остаётся как была{}",
        e.dump()
    );
    e.puts(0, "перенос под открытой формой");
}

/// Форму открыли кнопкой, и заявка ещё читается: перенос её не подменяет.
fn a_form_that_is_still_reading_is_not_replaced(jobs: &Jobs) {
    let e = on("reading-already", jobs);
    e.select(A);
    e.world.hold("GET");
    e.press_reply(A);
    e.w().invoke_move_to(COMPLETED);
    e.turn();
    let r = e.r();
    assert_eq!((e.is_open(), r.heading.as_str(), r.close_text.as_str()), (true, HEADING_A, "Закрыть"), "форма та же{}", e.dump());
    e.world.release();
    e.loaded();
    assert_eq!(e.chosen(), "", "и статус за человека не выбран{}", e.dump());
    e.puts(0, "перенос под читающей формой");
}

/// Ответ ещё в пути, а форму закрыли: перенос вторую форму этой заявки не открывает.
fn an_answer_on_its_way_is_not_joined_by_a_second_form(jobs: &Jobs) {
    let e = on("on-its-way", jobs);
    e.open(A);
    e.write(WORDS);
    e.world.hold("PUT");
    e.send();
    e.on_its_way(1);
    e.w().invoke_reply_close();
    assert!(!e.is_open(), "проверка сама: форму закрыли{}", e.dump());
    move_to(&e, A, COMPLETED);
    e.turn();
    assert_eq!((e.is_open(), e.column(A)), (false, COMPLETED), "перенос стоит, второй формы нет{}", e.dump());
    e.world.release();
    e.wait("ответ дошёл", || e.sent_line());
    e.puts(1, "ответ и перенос");
}

fn of_two_quick_moves_the_last_one_counts(jobs: &Jobs) {
    let e = on("twice", jobs);
    e.select(A);
    e.world.hold("GET");
    e.w().invoke_move_to(WAITING);
    e.w().invoke_move_to(COMPLETED);
    offered_form(&e, A);
    e.world.release();
    offers(&e, A, COMPLETED, "Выполнена");
    only_on_the_board(&e, A, COMPLETED);
    assert!(!e.is_open(), "второй формы за первой нет{}", e.dump());
}

#[test]
fn reply_move() {
    run(&[
        ("мышью", dragging_with_the_mouse_offers),
        ("стрелками", arrows_on_the_board_offer),
        ("«Статус» в панели", the_status_list_of_the_panel_offers),
        ("меню карточки", the_card_menu_offers),
        ("статус из настроек", a_status_from_the_settings_wins),
        ("StatusOnMove null", null_in_the_settings_is_the_usual_rule),
        ("колонка без статуса", columns_without_a_status_offer_nothing),
        ("статус другого сервера", a_status_of_another_server),
        ("права не дают", a_status_the_rights_do_not_allow),
        ("статус уже тот", a_ticket_already_in_that_status_closes_the_form),
        ("статус уже тот, а слова набраны", words_typed_keep_the_form_open),
        ("черновик", a_draft_comes_with_its_words_and_the_offered_status),
        ("отправка", sending_from_the_offer_is_one_put),
        ("карточка остаётся, куда положили", the_card_stays_where_it_was_put),
        ("выбрали другой статус", another_status_chosen_by_the_person_does_not_move_the_card),
        ("перенос после ответа", the_move_after_an_answer_offers_nothing),
        ("не прочиталась — «Повторить»", a_ticket_not_read_is_retried_and_offered),
        ("выключено", switched_off_the_card_just_moves),
        ("без номера и без пароля", without_a_client_or_a_number_the_card_just_moves),
        ("только для чтения", a_read_only_board_moves_nothing_and_asks_nothing),
        ("внутри колонки", a_move_inside_a_column_is_no_move),
        ("дальше края", past_the_edge_there_is_no_move),
        ("F5", f5_offers_nothing),
        ("автообновление", auto_sync_offers_nothing),
        ("что остаётся от закрытой формы", what_is_left_of_an_offer_closed_with_only_the_board),
        ("форма уже открыта", an_open_form_is_not_replaced),
        ("форма ещё читает", a_form_that_is_still_reading_is_not_replaced),
        ("ответ в пути", an_answer_on_its_way_is_not_joined_by_a_second_form),
        ("два быстрых переноса", of_two_quick_moves_the_last_one_counts),
    ]);
}
