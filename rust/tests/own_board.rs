//! Личный трекер — доска без Интрасервиса (1.7.0, проверки 3–11 из docs/HISTORY.md «1.7.0», карта 1.7.0-1): выключенный
//! Интрасервис не получает ни одного запроса, с экрана уходит всё, что без сервера не работает, слова — о задачах; включили
//! обратно — всё на месте. Окно без экрана: сценарии под `catch_unwind`, у каждого своя программа и папка.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/own_kit.rs"]
mod own;
#[path = "common/palette_kit.rs"]
mod pal;
#[path = "common/similar_kit.rs"]
mod similar_kit;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, posted, set_clipboard, wait, wait_posted};
use kit::{Setup, apply, boot, card, settle};
use look::{Role, find, input_asking, named, one};
use own::*;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::app::PANEL_PAUSE;
use ticketboard::tray::{TrayAction, menu};
use world::{Env, card_key, row, run};

const MIDDLE: Duration = Duration::from_secs(6);

fn files_card(n: i32) -> Value {
    let mut c = card(n, "InProgress");
    c["Files"] = json!([{"Id": 1, "Name": "снимок.png"}]);
    c
}

fn numberless(n: i32, title: &str) -> Value {
    json!({"Id": card_key(n), "Title": title, "Status": "Inbox"})
}

fn cards() -> Vec<Value> {
    vec![files_card(901), card(902, "InProgress"), numberless(7, "Позвонить поставщику")]
}

fn show(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
    slint::platform::update_timers_and_animations();
}

// ---------- 3. ни одного запроса ----------

fn there_is_no_client(jobs: &Jobs) {
    let e = own("own-client", jobs, cards(), json!({}));
    assert!(!e.app.has_client(), "Интрасервис выключен — клиента нет");
    assert_eq!(e.app.auto_every(), None, "и ни таймера автообновления, ни автовыгрузки");
}

fn selecting_a_card_asks_nothing(jobs: &Jobs) {
    let e = own("own-select", jobs, cards(), json!({}));
    asks_nothing(
        &e,
        "выбор карточки с номером и вложением, дольше паузы панели",
        900,
        || {
            show(&e, 901);
            assert!(e.app.window.get_panel_open(), "проверка сама: панель открыта");
            wait(PANEL_PAUSE + Duration::from_millis(100));
        },
    );
}

fn f5_and_the_import_ask_nothing(jobs: &Jobs) {
    let e = own("own-f5", jobs, cards(), json!({}));
    asks_nothing(&e, "F5", 500, || {
        e.app.window.invoke_refresh_all();
        assert!(!e.app.window.get_refreshing(), "F5: обновление статусов не начинается");
    });
    asks_nothing(&e, "импорт моих", 500, || {
        e.app.window.invoke_import_mine();
        assert!(!e.app.window.get_importing(), "импорт не начинается");
    });
}

fn the_timer_and_the_export_ask_nothing(jobs: &Jobs) {
    let e = own("own-tick", jobs, cards(), json!({}));
    asks_nothing(&e, "тик таймера, auto_sync_now и auto_export_now", 700, || {
        e.app.auto_tick();
        assert!(!e.app.auto_sync_running() && !e.app.auto_export_running(), "тик ничего не начинает");
        assert!(!e.app.auto_sync_now(), "заход автообновления не начинается");
        assert!(!e.app.auto_export_now(), "заход автовыгрузки не начинается");
    });
}

fn the_card_actions_ask_nothing(jobs: &Jobs) {
    let e = own("own-card", jobs, cards(), json!({}));
    show(&e, 901);
    asks_nothing(&e, "⟳, ⟳ переписки и «В базу знаний»", 700, || {
        e.app.window.invoke_sync();
        e.app.window.invoke_refresh_comments();
        e.app.window.invoke_export_to_base();
    });
}

fn the_quick_search_asks_nothing(jobs: &Jobs) {
    let e = own("own-ask-palette", jobs, cards(), json!({}));
    asks_nothing(&e, "Ctrl+K словами и номером", 700, || {
        pal::open(&e);
        pal::paste(&e, "принтер");
        pal::paste(&e, "702180");
        pal::ctrl(&e, "e");
    });
}

fn quick_capture_of_a_link_asks_nothing(jobs: &Jobs) {
    let e = own("own-ask-capture", jobs, cards(), json!({}));
    let link = format!("{}Task/View/702180", e.url);
    asks_nothing(&e, "быстрое добавление ссылки", 900, || capture(&e, &link));
}

fn the_base_window_asks_nothing(jobs: &Jobs) {
    let e = own("own-ask-centre", jobs, cards(), json!({}));
    asks_nothing(&e, "«Обновить базу» окна «База знаний» и F5 в нём", 700, || {
        kit::opened(&e);
        kit::click(&e, "Обновить базу (F5)");
        kit::press(&e, slint::platform::Key::F5);
    });
}

// ---------- 4. выключили посреди ----------

/// Заголовок доски чист, трей без строки выгрузки, вопросов и сообщений нет.
#[track_caller]
fn quiet_after_off(e: &Env) {
    assert_eq!(e.app.window.get_sync_state().as_str(), "", "в заголовке только «Заявки»: ни «обновлено», ни «не удалось»");
    assert!(!e.app.tray_tip().contains("база знаний"), "в трее нет строки выгрузки: {}", e.app.tray_tip());
    assert!(!e.app.window.get_dialog_open(), "ни вопроса, ни сообщения: {}", e.app.window.get_dialog_heading());
}

/// Придержать ответы с путём на `prefix`, начать действие, выключить Интрасервис, отпустить и разобрать ответ.
#[track_caller]
fn turned_off_midway(e: &Env, prefix: &str, start: impl FnOnce(), ended: impl Fn() -> bool) {
    e.world.holds.lock().unwrap().push(prefix.into());
    let asked = e.count(prefix);
    start();
    e.wait("запрос дошёл до сервера", || e.count(prefix) > asked);
    turn(e, false);
    let since = posted();
    e.world.holds.lock().unwrap().clear();
    wait_posted("ответ потока после выключения", since, 1, MIDDLE);
    settle(&e.jobs, MIDDLE, &ended);
    assert!(ended(), "занятость кончилась");
    settle(&e.jobs, Duration::from_millis(500), || false); // поздний ответ, если он ещё в пути, разобран
}

fn the_late_auto_sync_changes_nothing(jobs: &Jobs) {
    let e = boot("own-mid-sync", jobs, Setup { cards: cards(), ..Setup::default() });
    let notes = Rc::new(RefCell::new(0));
    let n = notes.clone();
    e.app.use_notify(move |_| {
        *n.borrow_mut() += 1;
        true
    });
    assert!(e.app.auto_sync_now(), "проверка сама: первый заход");
    e.wait("первый заход кончился", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    assert!(e.app.window.get_sync_state().starts_with("обновлено"), "проверка сама: в заголовке «обновлено»");
    *notes.borrow_mut() = 0;
    e.world.rows.lock().unwrap().push(row(950));
    let before = board(&e);
    turned_off_midway(&e, "/api/task?", || assert!(e.app.auto_sync_now()), || !e.app.auto_sync_running());
    assert_eq!(board(&e), before, "поздний ответ автообновления доску не меняет");
    assert_eq!(*notes.borrow(), 0, "и уведомления нет");
    quiet_after_off(&e);
}

fn the_late_f5_changes_nothing(jobs: &Jobs) {
    let e = boot("own-mid-f5", jobs, Setup { cards: cards(), ..Setup::default() });
    e.world.cards.lock().unwrap().iter_mut().for_each(|r| r.status = 28);
    turned_off_midway(&e, "/api/task/", || e.app.window.invoke_refresh_all(), || !e.app.window.get_refreshing());
    show(&e, 901);
    assert_eq!(e.app.window.get_panel().external_status.as_str(), "", "поздний ответ F5 статус на карточку не кладёт");
    quiet_after_off(&e);
}

fn the_late_import_changes_nothing(jobs: &Jobs) {
    let e = boot("own-mid-import", jobs, Setup { cards: cards(), ..Setup::default() });
    e.world.rows.lock().unwrap().push(row(950));
    let before = board(&e);
    turned_off_midway(&e, "/api/task?", || e.app.window.invoke_import_mine(), || !e.app.window.get_importing());
    assert_eq!(board(&e), before, "поздний ответ импорта на доску ничего не добавляет");
    quiet_after_off(&e);
}

fn the_late_export_pass_leaves_no_line(jobs: &Jobs) {
    let e = boot("own-mid-pass", jobs, Setup { cards: cards(), ..Setup::default() });
    turned_off_midway(&e, "/api/task/", || assert!(e.app.auto_export_now()), || !e.app.auto_export_running());
    quiet_after_off(&e);
}

/// Выключили посреди работы, у которой впереди ещё много запросов: ни одного больше, и «обновляю статусы…» уходит сразу, а не после
/// всей доски (мёртвый сервер отвечал бы на каждую карточку по десять секунд).
#[track_caller]
fn asks_no_more_after_off(e: &Env, prefix: &str, first: usize, start: impl FnOnce(), ended: impl Fn() -> bool) {
    e.world.holds.lock().unwrap().push(prefix.into());
    start();
    e.wait("первые запросы дошли до сервера", || e.count(prefix) >= first);
    settle(&e.jobs, Duration::from_millis(200), || false); // соседние запросы той же работы — тоже
    turn(e, false);
    e.fence();
    let before = e.paths();
    e.world.holds.lock().unwrap().clear();
    e.wait("работа кончилась", &ended);
    settle(&e.jobs, Duration::from_millis(300), || false);
    e.fence();
    let new: Vec<String> = e.paths().split_off(before.len());
    assert!(new.is_empty(), "после выключения к серверу ушли {new:?}");
}

fn f5_asks_no_more_after_the_switch(jobs: &Jobs) {
    let many = (901..925).map(|n| card(n, "InProgress")).collect();
    let e = boot("own-more-f5", jobs, Setup { cards: many, ..Setup::default() });
    asks_no_more_after_off(&e, "/api/task/", 4, || e.app.window.invoke_refresh_all(), || !e.app.window.get_refreshing());
    quiet_after_off(&e);
}

fn auto_sync_asks_no_more_after_the_switch(jobs: &Jobs) {
    let many = (901..925).map(|n| card(n, "InProgress")).collect();
    let e = boot("own-more-sync", jobs, Setup { cards: many, ..Setup::default() });
    asks_no_more_after_off(&e, "/api/task/", 4, || assert!(e.app.auto_sync_now()), || !e.app.auto_sync_running());
    quiet_after_off(&e);
}

/// ⟳ на только что выбранной карточке (тихого чтения ещё не было), выключили до ответа, включили снова: ничего не «обновляю…», и карточка, что так и не прочлась, читается заново.
fn a_reading_cut_by_the_switch_leaves_no_trace(jobs: &Jobs) {
    let e = boot("own-cut-card", jobs, Setup { cards: cards(), ..Setup::default() });
    let w = &e.app.window;
    show(&e, 901);
    turned_off_midway(&e, "/api/task/901", || w.invoke_sync(), || !w.get_syncing());
    assert_eq!(w.get_sync_message().as_str(), "", "«обновляю…» ушло вместе с чтением");
    let asked = e.count("/api/task/901");
    turn(&e, true);
    assert_eq!(w.get_sync_message().as_str(), "", "и после включения его нет");
    e.wait("карточка прочитана заново", || e.count("/api/task/901") > asked);
}

/// То же с тихим чтением выбранной карточки.
fn a_quiet_reading_cut_by_the_switch_is_repeated(jobs: &Jobs) {
    let e = boot("own-cut-quiet", jobs, Setup { cards: cards(), ..Setup::default() });
    turned_off_midway(&e, "/api/task/901", || show(&e, 901), || true);
    let asked = e.count("/api/task/901");
    turn(&e, true);
    e.wait("карточка прочитана заново", || e.count("/api/task/901") > asked);
}

/// Выключили и тут же включили, а прежний ответ ещё в пути: его ошибки («Интрасервис выключен») — не про нынешний режим.
#[track_caller]
fn off_and_on(e: &Env, prefix: &str, first: usize, start: impl FnOnce(), ended: impl Fn() -> bool) {
    e.world.holds.lock().unwrap().push(prefix.into());
    start();
    e.wait("запросы дошли до сервера", || e.count(prefix) >= first);
    turn(e, false);
    turn(e, true);
    e.world.holds.lock().unwrap().clear();
    e.wait("работа кончилась", &ended);
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert!(!e.app.window.get_dialog_open(), "окна с ошибками нет: {}", e.app.window.get_dialog_text());
    assert!(!e.app.window.get_sync_state().contains("не удалось"), "в заголовке: {}", e.app.window.get_sync_state());
}

fn f5_across_off_and_on_says_nothing(jobs: &Jobs) {
    let many = (901..925).map(|n| card(n, "InProgress")).collect();
    let e = boot("own-flip-f5", jobs, Setup { cards: many, ..Setup::default() });
    off_and_on(&e, "/api/task/", 4, || e.app.window.invoke_refresh_all(), || !e.app.window.get_refreshing());
}

fn the_import_across_off_and_on_says_nothing(jobs: &Jobs) {
    let e = boot("own-flip-import", jobs, Setup { cards: cards(), ..Setup::default() });
    off_and_on(&e, "/api/user?", 1, || e.app.window.invoke_import_mine(), || !e.app.window.get_importing());
}

fn auto_sync_across_off_and_on_says_nothing(jobs: &Jobs) {
    let many = (901..925).map(|n| card(n, "InProgress")).collect();
    let e = boot("own-flip-sync", jobs, Setup { cards: many, ..Setup::default() });
    // с первого запроса: дальше у закрытого клиента не вышло бы ничего — «не удалось обновить» в заголовке
    off_and_on(&e, "/api/user?", 1, || assert!(e.app.auto_sync_now()), || !e.app.auto_sync_running());
    kit::pass_over(&e);
}

/// Режим сменили, не перезапуская: быстрое добавление понимает набранное уже по-новому, и обратно.
fn the_capture_window_follows_the_switch(jobs: &Jobs) {
    let e = boot("own-flip-capture", jobs, Setup { cards: cards(), ..Setup::default() });
    let c = &e.app.capture;
    let typed = |text: &str| {
        set_clipboard("");
        e.app.show_capture();
        c.window().set_size(slint::PhysicalSize::new(520, 320));
        c.set_text(text.into());
        c.invoke_edited(text.into());
        (c.get_number_text().to_string(), c.get_hint().to_string())
    };
    assert_eq!(typed("702180").0, "#702180", "проверка сама: обычный режим");
    turn(&e, false);
    let (number, hint) = typed("702180");
    assert!(number.is_empty() && hint.contains("задача"), "выключили — число это текст: «{number}», «{hint}»");
    // окно на экране, и в нём уже набрано: понято по-новому сразу, не дожидаясь следующей буквы
    turn(&e, true);
    assert_eq!(c.get_number_text().as_str(), "#702180", "набранное раньше снова номер");
    turn(&e, false);
    assert_eq!((c.get_number_text().as_str(), c.get_hint().contains("задача")), ("", true), "и снова текст");
    input_asking(c, "Введите название задачи");
    turn(&e, true);
    let (number, hint) = typed("702180");
    assert!(number == "#702180" && hint.contains("заявка"), "включили — снова номер: «{number}», «{hint}»");
}

/// Щёлкнули по старому уведомлению о закрытых, когда Интрасервис уже выключен: вопроса о нём нет.
fn an_old_notification_asks_nothing(jobs: &Jobs) {
    let e = boot("own-old-note", jobs, Setup { cards: cards(), ..Setup::default() });
    let notes = Rc::new(RefCell::new(0));
    let n = notes.clone();
    e.app.use_notify(move |_| {
        *n.borrow_mut() += 1;
        true
    });
    e.world.cards.lock().unwrap().iter_mut().for_each(|r| r.status = 28);
    assert!(e.app.auto_sync_now(), "проверка сама: заход");
    e.wait("уведомление о закрытых", || *notes.borrow() > 0);
    kit::pass_over(&e);
    turn(&e, false);
    e.app.notification_clicked();
    assert!(!e.app.window.get_dialog_open(), "вопроса нет: {}", e.app.window.get_dialog_heading());
}

/// Выделяли текст переписки, выключили Интрасервис — раздел ушёл вместе с фокусом, а клавиши доска слышит.
fn the_board_hears_the_keys_after_the_switch(jobs: &Jobs) {
    let e = boot("own-keys", jobs, Setup { cards: cards(), ..Setup::default() });
    let life = json!({"TaskLifetimes": [{"Date": "2026-10-02T14:00:48", "EditorId": 1, "Editor": "Иванов", "Comments": "Проверьте кабель"}],
        "Statuses": [], "Paginator": {"Count": 1, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(901, life.to_string());
    let w = &e.app.window;
    w.window().set_size(slint::PhysicalSize::new(1280, 1400));
    show(&e, 901);
    e.wait("переписка на экране", || !with(w, "Проверьте кабель").is_empty());
    let (x, y) = look::input_with(w, "Проверьте кабель").centre();
    look::click_at(w.window(), x, y);
    turn(&e, false);
    slint::platform::update_timers_and_animations();
    look::key(w.window(), slint::platform::Key::Escape, false);
    assert!(!w.get_panel_open(), "Esc закрывает панель — доска слышит клавиши");
}

fn a_finished_state_leaves_the_title_and_the_tray(jobs: &Jobs) {
    let e = boot("own-was", jobs, Setup { cards: cards(), ..Setup::default() });
    e.app.auto_tick(); // автообновление, а за ним выгрузка
    e.wait("обновлено в заголовке, строка выгрузки в трее", || {
        !e.app.window.get_sync_state().is_empty() && e.app.tray_tip().contains("база знаний")
    });
    kit::pass_over(&e);
    turn(&e, false);
    quiet_after_off(&e);
}

// ---------- 5 и 6. экран и слова ----------

fn the_toolbar_keeps_only_what_works(jobs: &Jobs) {
    let e = own("own-toolbar", jobs, cards(), json!({}));
    let w = &e.app.window;
    for gone in ["Поиск заявок", "Импорт моих заявок", "Обновить статусы (F5)", "Новая заявка"]
    {
        assert!(find(w, gone, Role::Button).is_empty(), "своё: на доске нет кнопки «{gone}»");
    }
    for stays in ["База знаний", "Настройки", "Найти везде (Ctrl+K)", "Новая задача"] {
        assert_eq!(find(w, stays, Role::Button).len(), 1, "своё: кнопка «{stays}» есть");
    }
    input_asking(w, "Название");
}

/// Запущена уже в своём режиме, настройки никто не сохранял: режим и названия знают все окна.
fn it_starts_in_the_mode(jobs: &Jobs) {
    let settings = json!({"UseIntraservice": false, "ColumnTitles": OWN});
    let e = boot("own-start", jobs, Setup { cards: cards(), settings, ..Setup::default() });
    assert_eq!(find(&e.app.window, "Новая задача", Role::Button).len(), 1, "доска");
    assert!(find(&e.app.window, "Поиск заявок", Role::Button).is_empty(), "доска");
    set_clipboard("");
    e.app.show_capture();
    e.app.capture.window().set_size(slint::PhysicalSize::new(520, 320));
    input_asking(&e.app.capture, "Введите название задачи");
    some_of(&e.app.capture, "в «Стол»", "подвал быстрого добавления");
    kit::opened(&e);
    none_of(&e.app.centre, "Поиск заявок и выгрузка", "окно «База знаний»");
    settings_form(&e);
    some_of(&e.app.settings, "Лимит «Дела»", "окно настроек");
}

fn an_empty_board_speaks_of_tasks(jobs: &Jobs) {
    let e = own("own-empty", jobs, Vec::new(), json!({}));
    let w = &e.app.window;
    some_of(w, "Задач пока нет", "пустая доска");
    assert_eq!(find(w, "Добавить задачу", Role::Button).len(), 1, "кнопка «Добавить задачу»");
    none_of(w, "Интрасервис", "пустая доска");
    none_of(w, "Заяв", "пустая доска");
}

/// Что написано на месте номера у карточки без номера (она одна во «Входящих»).
fn numberless_on_board(e: &Env) -> String {
    top(e, 0).number.to_string()
}

fn the_words_are_about_tasks(jobs: &Jobs) {
    let mut c = card(901, "InProgress");
    c["Url"] = "https://hd.example/Task/View/901".into();
    let e = own("own-said", jobs, vec![c, numberless(7, "Своя")], json!({}));
    let w = &e.app.window;
    show(&e, 901);
    assert_eq!(find(w, "Открыть ссылку", Role::Button).len(), 2, "↗ на карточке и в панели");
    assert!(find(w, "Задача", Role::Complementary).len() == 1, "и панель — задача");
    show(&e, 7);
    w.invoke_delete_card();
    assert_eq!(w.get_dialog_heading().as_str(), "Удалить задачу с доски?");
    w.invoke_dialog_close();
    // подпись кнопки скрыта от чтеца — её держит разметка
    let markup = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    assert!(markup.contains(r#"text: Mode.alone ? "Задача" : "Заявка";"#), "на кнопке — «+ Задача»");
}

fn a_card_without_a_number_does_not_say_so(jobs: &Jobs) {
    let e = own("own-nonumber", jobs, cards(), json!({}));
    // подпись номера на карточке скрыта от чтеца: её текст — в модели карточки
    assert_eq!(numberless_on_board(&e), "", "на карточке без номера «без номера» не написано");
    let numbered = e.app.window.get_columns().row_data(1).unwrap().cards.row_data(0).unwrap();
    assert_eq!(numbered.number.as_str(), "#901", "карточка с номером номер сохраняет");
    show(&e, 7);
    assert!(e.app.window.get_panel_open(), "проверка сама: панель открыта");
    none_of(&e.app.window, "без номера", "панель карточки без номера");
    some_of(&e.app.window, "Позвонить поставщику", "панель на месте");
}

/// «без номера» в своём режиме не написано — по этим буквам карточки и не находятся: ни в поиске доски, ни в Ctrl+K.
fn the_hidden_caption_is_not_found(jobs: &Jobs) {
    let e =
        own("own-caption", jobs, vec![numberless(7, "Позвонить"), numberless(8, "Купить без скидки"), card(901, "InProgress")], json!({}));
    let found = |text: &str| {
        e.app.window.invoke_filter_text(text.into());
        board(&e).concat()
    };
    assert_eq!(found("без").len(), 1, "«без» — только в «Купить без скидки»: {:?}", found("без"));
    assert!(found("номера").is_empty(), "«номера» нет нигде: {:?}", found("номера"));
    assert_eq!(found("901").len(), 1, "по номеру карточка находится");
    assert_eq!(found("").len(), 3, "пустой поиск — все");
    pal::open(&e);
    pal::paste(&e, "без");
    let rows: Vec<String> = pal::rows(&e).iter().filter(|r| r.kind == 1).map(|r| r.title.to_string()).collect();
    assert_eq!(rows, ["Купить без скидки"], "и в Ctrl+K");
}

/// Прочитать новые комментарии без Интрасервиса негде — и метки о них нет; включили — она на месте.
fn unread_comments_are_not_marked(jobs: &Jobs) {
    let mut c = card(901, "Inbox");
    c["UnreadComments"] = json!(2);
    let e = own("own-unread", jobs, vec![c], json!({}));
    assert_eq!(top(&e, 0).unread, 0, "метки новых комментариев нет");
    turn(&e, true);
    assert_eq!(top(&e, 0).unread, 2, "число не потеряно");
}

fn the_panel_of_a_numbered_card_loses_what_needs_the_server(jobs: &Jobs) {
    let mut c = card(901, "InProgress");
    c["ExternalStatus"] = "Ждём поставщика".into();
    c["Url"] = "https://hd.example/Task/View/901".into();
    let e = own("own-panel", jobs, vec![c, numberless(7, "Своя")], json!({}));
    show(&e, 901);
    let w = &e.app.window;
    some_of(w, "Ждём поставщика", "последний известный статус остаётся");
    some_of(w, "#901", "и номер");
    look::input_with(w, "https://hd.example/Task/View/901");
    none_of(w, "Переписка", "панель");
    none_of(w, "не уходят в Интрасервис", "заголовок заметок");
    some_of(w, "Заметки", "заметки остаются");
    for gone in ["Обновить переписку", "Обновить из Интрасервиса", "В базу знаний", "Спросить базу знаний"]
    {
        assert!(named(w, gone).is_empty(), "своё: в панели нет «{gone}»");
    }
    show(&e, 7);
    some_of(w, "добавить ссылку", "пустая ссылка своей задачи");
    none_of(w, "на заявку", "подсказка о ссылке");
}

fn the_ordinary_mode_keeps_numbers_and_drops_the_empty_conversation(jobs: &Jobs) {
    let e = boot("own-ordinary", jobs, Setup { cards: cards(), ..Setup::default() });
    assert_eq!(numberless_on_board(&e), "без номера", "обычный режим: на карточке без номера — как прежде");
    show(&e, 901);
    some_of(&e.app.window, "Переписка", "у карточки с номером переписка на месте");
    show(&e, 7);
    none_of(&e.app.window, "Переписка", "у карточки без номера раздела переписки нет");
    some_of(&e.app.window, "Заметки", "заметки на месте");
    assert_eq!(find(&e.app.window, "Новая заявка", Role::Button).len(), 1, "обычный режим: кнопка прежняя");
}

// ---------- Ctrl+K ----------

#[track_caller]
fn palette_actions(e: &Env, want: &[&str]) {
    let all = [
        "Открыть на доске (Enter)",
        "Открыть в окне поиска (Enter)",
        "На доску (Ctrl+B)",
        "В базу знаний (Ctrl+E)",
        "Спросить базу знаний (Ctrl+Enter)",
        "В Интрасервисе (Ctrl+O)",
        "В браузере (Ctrl+O)",
    ];
    let got: Vec<&str> = all.into_iter().filter(|n| !find(&e.app.window, n, Role::Button).is_empty()).collect();
    assert_eq!(got, want, "действия быстрого поиска");
}

fn web_card() -> Value {
    let mut c = card(901, "InProgress");
    c["Title"] = "принтер первый".into();
    c["Url"] = "https://hd.example/Task/View/901".into();
    c
}

fn the_quick_search_has_only_the_board(jobs: &Jobs) {
    let e = own("own-palette", jobs, vec![web_card(), numberless(7, "принтер второй")], json!({}));
    pal::open(&e);
    none_of(&e.app.window, "Интрасервис", "пустая строка быстрого поиска");
    none_of(&e.app.window, "условие:", "подсказки про условия (Tab) нет");
    pal::paste(&e, "принтер");
    e.wait("карточки нашлись", || pal::rows(&e).iter().filter(|r| r.kind == 1).count() == 2);
    none_of(&e.app.window, "Интрасервис", "со словами");
}

fn quotes_and_colons_are_just_words(jobs: &Jobs) {
    let e = own("own-quotes", jobs, vec![web_card(), numberless(7, "тип: дом, принтер")], json!({}));
    pal::open(&e);
    for (line, found) in [("\"принтер\"", 2), ("«первый»", 1), ("тип: дом", 1)] {
        pal::paste(&e, line);
        let rows: Vec<String> = pal::rows(&e).iter().filter(|r| r.kind == 1).map(|r| r.title.to_string()).collect();
        assert_eq!(rows.len(), found, "{line}: {rows:?}");
    }
}

/// Действий нет — и клавиш у них нет: ни слова в ответ, строка та же.
fn the_keys_of_the_missing_actions_do_nothing(jobs: &Jobs) {
    let mut c = web_card();
    c["Notes"] = json!([{"Id": "00000000-0000-4000-8000-0000000000aa", "Text": "Заменил валик", "CreatedAt": "2026-10-01T09:00:00+03:00"}]);
    let e = own("own-dead-keys", jobs, vec![c], json!({}));
    pal::open(&e);
    some_of(&e.app.window, "и всё, что есть в базе знаний", "пустая строка");
    input_asking(&e.app.window, "Слова из названия, описания или заметок");
    pal::paste(&e, "принтер ти");
    pal::paste(&e, "принтер");
    e.wait("карточка нашлась", || pal::selected(&e) >= 0);
    some_of(&e.app.window, "Заменил валик", "последняя заметка в просмотре — и у карточки с номером");
    pal::ctrl(&e, "b");
    pal::ctrl(&e, "e");
    pal::ctrl(&e, slint::platform::Key::Return);
    pal::press(&e, slint::platform::Key::Tab);
    assert_eq!(e.app.window.get_palette().said.as_str(), "", "в ответ ни слова");
    assert_eq!(pal::line(&e), "принтер", "Tab условий не дописывает");
    assert!(e.clip.borrow().is_empty() && pal::is_open(&e));
}

fn nothing_opens_the_search_window(jobs: &Jobs) {
    let e = own("own-no-search", jobs, cards(), json!({}));
    e.app.window.invoke_open_search();
    e.app.window.invoke_server_search("принтер".into());
    assert!(!e.app.finder.window().is_visible(), "окно поиска не открывается ни из трея, ни по Enter в поиске доски");
}

/// Карточка с номером, о которой ничего не знали: пустых строк «Интрасервис» и «Исполнители» нет; вложения — только именами.
fn a_bare_numbered_card_has_no_empty_rows(jobs: &Jobs) {
    let e = own("own-bare", jobs, vec![files_card(901)], json!({}));
    let w = &e.app.window;
    some_of(w, "Новая задача:", "первая колонка пуста");
    show(&e, 901);
    none_of(w, "Интрасервис", "панель");
    none_of(w, "Исполнители", "панель");
    some_of(w, "снимок.png", "имя вложения");
    for gone in ["Открыть: снимок.png", "Сохранить: снимок.png"] {
        assert!(named(w, gone).is_empty(), "файл лежит в Интрасервисе — «{gone}» нет");
    }
}

fn the_actions_of_a_card_with_a_link(jobs: &Jobs) {
    let e = own("own-acts", jobs, vec![web_card()], json!({}));
    pal::open(&e);
    pal::paste(&e, "принтер");
    e.wait("карточка нашлась", || pal::selected(&e) >= 0);
    palette_actions(&e, &["Открыть на доске (Enter)", "В браузере (Ctrl+O)"]);
}

fn the_actions_of_a_card_without_a_link(jobs: &Jobs) {
    let e = own("own-acts-bare", jobs, vec![numberless(7, "принтер")], json!({}));
    pal::open(&e);
    pal::paste(&e, "принтер");
    e.wait("карточка нашлась", || pal::selected(&e) >= 0);
    palette_actions(&e, &["Открыть на доске (Enter)"]);
    pal::ctrl(&e, "o");
    assert_eq!(e.app.window.get_palette().said.as_str(), "у задачи нет ссылки");
}

fn nothing_found_is_said_in_board_words(jobs: &Jobs) {
    let e = own("own-nothing", jobs, vec![web_card()], json!({}));
    pal::open(&e);
    for line in ["чего-то такого нет", "702999"] {
        pal::paste(&e, line);
        settle(jobs, Duration::from_millis(500), || false);
        let said: Vec<String> = pal::rows(&e).iter().map(|r| r.title.to_string()).collect();
        assert_eq!(said, ["На доске нет"], "«{line}»: ничего не нашлось");
        palette_actions(&e, &[]);
    }
}

// ---------- 7. быстрое добавление ----------

#[track_caller]
fn saved_ticket(e: &Env, title: &str) -> Value {
    e.app.save_now();
    let all: Value = serde_json::from_str(&fs::read_to_string(e.dir.join("tickets.json")).unwrap()).unwrap();
    all.as_array().unwrap().iter().find(|t| t["Title"] == title).unwrap_or_else(|| panic!("нет карточки «{title}»: {all}")).clone()
}

#[track_caller]
fn just_a_title(e: &Env, typed: &str) {
    capture(e, typed);
    let c = top(e, 0);
    assert_eq!((c.title.as_str(), c.has_number, c.has_link), (typed, false, false), "«{typed}» — это название, не номер");
    let t = saved_ticket(e, typed);
    assert!(t["IntraserviceId"].is_null(), "и номера в файле нет: {t}");
    assert!(t["Url"].as_str().unwrap_or("").is_empty(), "и ссылки: {t}");
}

fn a_number_is_a_title(jobs: &Jobs) {
    let e = own("own-num", jobs, Vec::new(), json!({}));
    just_a_title(&e, "702180");
}

fn a_number_in_words_is_a_title(jobs: &Jobs) {
    let e = own("own-words", jobs, Vec::new(), json!({}));
    just_a_title(&e, "Позвонить 702180");
}

fn a_full_link_still_gives_the_number_and_the_link(jobs: &Jobs) {
    let e = own("own-link", jobs, Vec::new(), json!({}));
    let link = format!("{}Task/View/702180", e.url);
    asks_nothing(&e, "название по ссылке не спрашивают", 900, || capture(&e, &link));
    let t = saved_ticket(&e, "Заявка #702180");
    assert_eq!((t["IntraserviceId"].as_i64(), t["Url"].as_str()), (Some(702180), Some(link.as_str())));
}

fn the_capture_window_speaks_of_tasks(jobs: &Jobs) {
    let e = own("own-hint", jobs, Vec::new(), json!({}));
    set_clipboard("");
    e.app.show_capture();
    e.app.capture.window().set_size(slint::PhysicalSize::new(520, 320));
    input_asking(&e.app.capture, "Введите название задачи");
    let empty = e.app.capture.get_hint().to_string();
    assert!(!empty.contains("номер") && !empty.contains("заявк"), "под пустым полем не про номера: «{empty}»");
    e.app.capture.set_text("702180".into());
    e.app.capture.invoke_edited("702180".into());
    let typed = e.app.capture.get_hint().to_string();
    assert!(!typed.contains("номер") && !typed.contains("заявк"), "и под набранным: «{typed}»");
    assert_eq!(e.app.capture.get_number_text().as_str(), "", "номер не распознаётся");
    assert_eq!(e.app.capture.get_preview().as_str(), "", "и «Ищу…» нет");
    assert!(!e.app.capture.get_digits_set_priority(), "без ссылки цифры 1/2/3 — текст");
    let link = format!("{}Task/View/702180", e.url);
    e.app.capture.set_text(link.as_str().into());
    e.app.capture.invoke_edited(link.as_str().into());
    assert!(e.app.capture.get_digits_set_priority(), "со ссылкой 1/2/3 меняют приоритет, как прежде");
    assert_eq!(e.app.capture.get_number_text().as_str(), "#702180");
}

// ---------- трей ----------

fn actions(items: &[ticketboard::tray::TrayItem]) -> Vec<Option<TrayAction>> {
    items.iter().map(|i| i.action).collect()
}

fn own_menu() -> Vec<Option<TrayAction>> {
    use TrayAction::*;
    vec![Some(Open), Some(Capture), Some(Centre), None, Some(Autostart), Some(DataFolder), Some(Settings), None, Some(Quit)]
}

fn the_tray_menu_of_the_app(jobs: &Jobs) {
    let e = own("own-tray", jobs, cards(), json!({}));
    assert_eq!(actions(&e.app.tray_menu(false)), own_menu(), "без импорта, обновления статусов и поиска, остальное в прежнем порядке");
}

// ---------- 8. похожие и «База знаний» ----------

fn similar_work_as_before(jobs: &Jobs) {
    let mut c = card(901, "InProgress");
    c["Title"] = "alpha bravo".into();
    let e = own("own-similar", jobs, vec![c], json!({}));
    similar_kit::write_base(&e.base, &[similar_kit::tk(11, "alpha bravo kilo")]);
    similar_kit::rules_give(&e.base, "alpha bravo", &["Закрыта"], &[11]);
    show(&e, 901);
    e.wait("похожие в панели", || similar_kit::rows(&e.app.window) == ["#11 alpha bravo kilo"]);
    look::click(e.app.window.window(), &e.app.window, "#11 alpha bravo kilo", Role::Button);
    slint::platform::update_timers_and_animations();
    some_of(&e.app.window, "Чем закрыли", "строка раскрыта");
    none_of(&e.app.window, "В окне поиска", "окна поиска без Интрасервиса нет");
}

fn the_base_window_says_why_it_is_not_refreshed(jobs: &Jobs) {
    let e = own("own-centre", jobs, cards(), json!({}));
    kit::opened(&e);
    assert!(!kit::enabled(&e, "Обновить базу (F5)", Role::Button), "«Обновить базу» серая");
    some_of(&e.app.centre, OFF, "причина строкой в окне «База знаний»");
    assert!(e.app.centre.get_idle().contains(OFF), "обычной строкой: «{}»", e.app.centre.get_idle());
    assert_eq!(e.app.centre.get_trouble().as_str(), "", "а не бедой");
    none_of(&e.app.centre, "Поиск заявок и выгрузка", "ссылки на окно поиска нет");
}

fn the_push_button_still_works(jobs: &Jobs) {
    let e = own("own-push", jobs, cards(), json!({}));
    let rig = kit::Rig::new(&e);
    rig.change("новое");
    kit::opened(&e);
    e.wait("отправить можно", || e.app.centre.get_can_push());
    asks_nothing(&e, "«Отправить в GitHub сейчас»", 300, || kit::click(&e, "Отправить в GitHub сейчас"));
    e.wait("ушло в «GitHub»", || rig.remote_seed() == "новое");
    kit::pass_over(&e);
}

// ---------- 9, 10. включили обратно ----------

fn on_again_everything_is_back_and_the_account_is_kept(jobs: &Jobs) {
    let e = boot("own-again", jobs, Setup { cards: cards(), ..Setup::default() });
    apply(&e, |_| {});
    let account = |v: &Value| ["IntraserviceBaseUrl", "IntraserviceLogin", "IntraservicePasswordProtected"].map(|k| v[k].clone());
    let before = account(&e.settings());
    turn(&e, false);
    assert_eq!(e.settings()["UseIntraservice"], json!(false), "выключили — записано");
    assert_eq!(account(&e.settings()), before, "адрес, логин и пароль целы после выключения");
    assert!(!e.app.has_client(), "клиента нет");
    assert!(find(&e.app.window, "Поиск заявок", Role::Button).is_empty(), "кнопки поиска нет");
    turn(&e, true);
    assert_eq!(e.settings()["UseIntraservice"], json!(true));
    assert_eq!(account(&e.settings()), before, "и после включения");
    assert!(e.app.has_client(), "клиент снова есть");
    for back in ["Поиск заявок", "Импорт моих заявок", "Обновить статусы (F5)", "Новая заявка"]
    {
        assert_eq!(find(&e.app.window, back, Role::Button).len(), 1, "кнопка «{back}» вернулась");
    }
    assert_eq!(e.app.tray_menu(false).len(), 12, "трей как прежде: {:?}", actions(&e.app.tray_menu(false)));
    show(&e, 901);
    some_of(&e.app.window, "Переписка", "переписка вернулась");
    assert!(e.app.auto_sync_now(), "автообновление начинается");
    kit::pass_over(&e);
}

// ---------- 11. галочка в «Настройках» ----------

const SWITCH: &str = "Работать с Интрасервисом";

#[track_caller]
fn settings_form(e: &Env) {
    e.app.show_settings();
    e.app.settings.window().set_size(slint::PhysicalSize::new(720, 2400));
    slint::platform::update_timers_and_animations();
}

#[track_caller]
fn toggle_switch(e: &Env) -> bool {
    let s = &e.app.settings;
    one(s, SWITCH, Role::Checkbox).invoke_accessible_default_action();
    slint::platform::update_timers_and_animations();
    one(s, SWITCH, Role::Checkbox).accessible_checked().unwrap_or(false)
}

fn the_tick_in_settings_saves(jobs: &Jobs) {
    let e = boot("own-tick-save", jobs, Setup { cards: cards(), ..Setup::default() });
    settings_form(&e);
    assert_eq!(one(&e.app.settings, SWITCH, Role::Checkbox).accessible_checked(), Some(true), "по умолчанию отмечена");
    assert!(!toggle_switch(&e), "сняли");
    e.app.settings.invoke_save();
    assert_eq!(e.settings()["UseIntraservice"], json!(false), "записано");
    assert!(!e.app.has_client(), "и в работе сразу");
    settings_form(&e);
    assert_eq!(one(&e.app.settings, SWITCH, Role::Checkbox).accessible_checked(), Some(false), "открывается на сохранённом");
    assert!(toggle_switch(&e));
    e.app.settings.invoke_save();
    assert_eq!(e.settings()["UseIntraservice"], json!(true));
    assert!(e.app.has_client());
}

/// Учётная запись та же — и запомненные поиски с номерами сервиса и типа целы; а само окно поиска закрывается: искать не у кого.
fn the_search_window_closes_and_its_searches_stay(jobs: &Jobs) {
    let filter = json!({"Words": "чек", "ServiceId": 900, "TypeId": 3});
    let settings = json!({"LastSearch": filter, "SearchPresets": [{"Name": "Чеки", "Filter": filter}]});
    let e = boot("own-searches", jobs, Setup { cards: cards(), settings, ..Setup::default() });
    e.app.window.invoke_open_search();
    assert!(e.app.finder.window().is_visible(), "проверка сама: окно поиска открыто");
    for step in 0..2 {
        settings_form(&e);
        toggle_switch(&e);
        e.app.settings.invoke_save();
        assert_eq!(e.app.settings.get_save_error().as_str(), "");
        assert!(!e.app.finder.window().is_visible(), "окна поиска на экране нет");
        let saved = e.settings();
        for f in [&saved["LastSearch"], &saved["SearchPresets"][0]["Filter"]] {
            assert_eq!((&f["ServiceId"], &f["TypeId"]), (&json!(900), &json!(3)), "шаг {step}: номера в условиях целы: {f}");
        }
    }
}

/// «Проверить подключение» — по галочке в окне, а не по сохранённой: включают — проверяют до сохранения; снята — кнопка серая.
fn the_connection_check_follows_the_tick(jobs: &Jobs) {
    let e = own("own-check", jobs, cards(), json!({}));
    settings_form(&e);
    let s = &e.app.settings;
    let button = || one(s, "Проверить подключение", Role::Button).accessible_enabled();
    assert_eq!(button(), Some(false), "Интрасервис выключен — проверять нечего");
    assert!(toggle_switch(&e), "отметили");
    assert_eq!(button(), Some(true));
    s.invoke_check_connection();
    e.wait("ответ проверки", || !s.get_checking());
    assert!(!s.get_check_result().contains("выключен") && !s.get_check_result().is_empty(), "ответил сервер: {}", s.get_check_result());
}

fn the_tick_in_settings_can_be_cancelled(jobs: &Jobs) {
    let e = boot("own-tick-cancel", jobs, Setup { cards: cards(), ..Setup::default() });
    apply(&e, |_| {});
    let file = fs::read(e.dir.join("settings.json")).unwrap();
    settings_form(&e);
    assert!(!toggle_switch(&e));
    e.app.settings.invoke_cancel();
    assert_eq!(fs::read(e.dir.join("settings.json")).unwrap(), file, "«Отмена» файл не трогает");
    assert!(e.app.has_client(), "и режим прежний");
    settings_form(&e);
    assert_eq!(one(&e.app.settings, SWITCH, Role::Checkbox).accessible_checked(), Some(true), "открыта заново — прежнее");
}

#[test]
fn the_tray_menu_without_intraservice() {
    let own = menu("Ctrl+Alt+Space", false, false, false, true);
    assert_eq!(actions(&own), own_menu());
    assert!(own.iter().any(|i| i.action == Some(TrayAction::Autostart) && i.checked == Some(true)), "галочка автозапуска на месте");
    assert_eq!(menu("Ctrl+Alt+Space", true, false, false, false).len(), 12, "с Интрасервисом — все пункты");
}

#[test]
fn own_board() {
    run(&[
        ("3: клиента нет", there_is_no_client),
        ("3: выбор карточки", selecting_a_card_asks_nothing),
        ("3: F5 и импорт", f5_and_the_import_ask_nothing),
        ("3: таймер и выгрузка", the_timer_and_the_export_ask_nothing),
        ("3: действия карточки", the_card_actions_ask_nothing),
        ("3: быстрый поиск", the_quick_search_asks_nothing),
        ("3: быстрое добавление ссылки", quick_capture_of_a_link_asks_nothing),
        ("3: окно базы", the_base_window_asks_nothing),
        ("4: посреди автообновления", the_late_auto_sync_changes_nothing),
        ("4: посреди F5", the_late_f5_changes_nothing),
        ("4: посреди импорта", the_late_import_changes_nothing),
        ("4: посреди захода выгрузки", the_late_export_pass_leaves_no_line),
        ("4: F5 больше не спрашивает", f5_asks_no_more_after_the_switch),
        ("4: автообновление больше не спрашивает", auto_sync_asks_no_more_after_the_switch),
        ("4: чтение карточки оборвано", a_reading_cut_by_the_switch_leaves_no_trace),
        ("4: тихое чтение оборвано", a_quiet_reading_cut_by_the_switch_is_repeated),
        ("4: F5, выключили и включили", f5_across_off_and_on_says_nothing),
        ("4: импорт, выключили и включили", the_import_across_off_and_on_says_nothing),
        ("4: автообновление, выключили и включили", auto_sync_across_off_and_on_says_nothing),
        ("7: быстрое добавление после переключения", the_capture_window_follows_the_switch),
        ("6: слова", the_words_are_about_tasks),
        ("4: старое уведомление", an_old_notification_asks_nothing),
        ("4: клавиши после выключения", the_board_hears_the_keys_after_the_switch),
        ("4: прежнее «обновлено» уходит", a_finished_state_leaves_the_title_and_the_tray),
        ("5: кнопки доски", the_toolbar_keeps_only_what_works),
        ("5: запущена в своём режиме", it_starts_in_the_mode),
        ("6: пустая доска", an_empty_board_speaks_of_tasks),
        ("6: без номера", a_card_without_a_number_does_not_say_so),
        ("5: метка новых комментариев", unread_comments_are_not_marked),
        ("5: Ctrl+K — кавычки", quotes_and_colons_are_just_words),
        ("6: подпись не ищется", the_hidden_caption_is_not_found),
        ("5: панель", the_panel_of_a_numbered_card_loses_what_needs_the_server),
        ("7р: обычный режим", the_ordinary_mode_keeps_numbers_and_drops_the_empty_conversation),
        ("5: Ctrl+K — только доска", the_quick_search_has_only_the_board),
        ("5: Ctrl+K — действия карточки со ссылкой", the_actions_of_a_card_with_a_link),
        ("5: Ctrl+K — без ссылки", the_actions_of_a_card_without_a_link),
        ("6: Ctrl+K — ничего не нашлось", nothing_found_is_said_in_board_words),
        ("7: число — название", a_number_is_a_title),
        ("7: число в словах — название", a_number_in_words_is_a_title),
        ("7: ссылка", a_full_link_still_gives_the_number_and_the_link),
        ("7: окно добавления", the_capture_window_speaks_of_tasks),
        ("5: меню трея", the_tray_menu_of_the_app),
        ("8: похожие решённые", similar_work_as_before),
        ("8: окно «База знаний»", the_base_window_says_why_it_is_not_refreshed),
        ("8: отправка в GitHub", the_push_button_still_works),
        ("9–10: включили обратно", on_again_everything_is_back_and_the_account_is_kept),
        ("11: галочка — сохранить", the_tick_in_settings_saves),
        ("11: проверка подключения", the_connection_check_follows_the_tick),
        ("5: Ctrl+K — клавиши без действий", the_keys_of_the_missing_actions_do_nothing),
        ("5: окно поиска не открыть", nothing_opens_the_search_window),
        ("5: панель без пустых строк", a_bare_numbered_card_has_no_empty_rows),
        ("11: окно поиска и запомненные поиски", the_search_window_closes_and_its_searches_stay),
        ("11: галочка — отменить", the_tick_in_settings_can_be_cancelled),
    ]);
}
