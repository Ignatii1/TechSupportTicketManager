//! «Переписка» и «Заметки» в панели (карточка Б2-2): строки переписки, как у TicketBoard.exe (`MainViewModel.Comments.cs`,
//! `TicketPanel.xaml` `CommentItem`), число рядом с заголовком, глаз, «⟳ Обновить переписку», сообщения и «показаны последние 50
//! записей». Строки считает `conversation::to_rows` (Б2-1, свои проверки); здесь — что видно в окне: модель `comments` и свойства
//! `hidden-events`, `show-all-events`, `comments-message`, `comments-truncated`, обратные вызовы `refresh-comments`,
//! `toggle-all-events`. Разметка (тексты заголовков, подсказок, поле заметки внизу) — `the_panel_markup_...`: окно без экрана
//! подписей не читает. Ожидаемые тексты — из C#, не из Rust; сервер и окно — `tests/common/files.rs`.
//!
//! Платформа Slint ставится один раз на процесс: окно — в одной проверке, разделы идут под `catch_unwind`, упавшие называются
//! все разом. Ждём признака самого следствия (строка модели, запрос на сервере), не «очередь выросла».

mod common;
#[path = "common/look.rs"]
mod look;

use common::files::*;
use common::window::{Jobs, clipboard, set_clipboard};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use std::fs;
use std::time::{Duration, Instant};
use ticketboard::app::PANEL_PAUSE;

// =====================================================================================================================
// Заготовки
// =====================================================================================================================

type Shown = (String, String, String, bool, String);

/// Запись истории, как её присылает сервер: ключи — только заданные.
fn event(date: Option<&str>, editor: Option<&str>, public: Option<bool>, comment: Option<&str>, status: Option<i32>) -> Value {
    let mut e = json!({});
    for (key, value) in [("Date", date.map(Value::from)), ("Editor", editor.map(Value::from)), ("Comments", comment.map(Value::from))] {
        if let Some(v) = value {
            e[key] = v;
        }
    }
    if let Some(p) = public {
        e["IsPublic"] = p.into();
    }
    if let Some(s) = status {
        e["StatusId"] = s.into();
    }
    e
}

/// Страница истории; `pages` — сколько страниц у сервера (больше одной — «есть ещё»).
fn life(events: Vec<Value>, pages: i32) -> String {
    json!({
        "TaskLifetimes": events,
        "Statuses": [{"Id": 31, "Name": "Открыта"}, {"Id": 32, "Name": "В работе"}],
        "Paginator": {"Page": 1, "PageCount": pages},
    })
    .to_string()
}

/// Образец `CardCheck.cs` §5: внутренний комментарий, комментарий заявителя, две смены статуса подряд без текста («В работе»,
/// «В работе»), самый старый комментарий со сменой на «Открыта».
fn main_life() -> String {
    life(
        vec![
            event(Some("2026-10-05T10:40:00"), Some("Иванов Иван Иванович"), Some(false), Some("Заказал картридж"), None),
            event(Some("2026-10-05T10:30:00"), Some("Петрова Анна"), Some(true), Some("Всё ещё не печатает"), None),
            event(Some("2026-10-05T10:25:00"), Some("Система"), None, None, Some(32)),
            event(Some("2026-10-05T10:20:00"), Some("Кузнецова О."), None, None, Some(32)),
            event(Some("2026-10-05T09:30:00"), Some("Сидоров С."), None, Some("Проверил, бумага есть"), Some(31)),
        ],
        1,
    )
}

fn row(when: &str, author: &str, text: &str, internal: bool, status: &str) -> Shown {
    (when.into(), author.into(), text.into(), internal, status.into())
}

/// Три строки, что видны с закрытым глазом.
fn three() -> Vec<Shown> {
    vec![
        row("05.10 10:40", "Иванов Иван Иванович", "Заказал картридж", true, ""),
        row("05.10 10:30", "Петрова Анна", "Всё ещё не печатает", false, ""),
        row("05.10 09:30", "Сидоров С.", "Проверил, бумага есть", false, "Открыта"),
    ]
}

/// Все пять — с открытым глазом.
fn five() -> Vec<Shown> {
    vec![
        three()[0].clone(),
        three()[1].clone(),
        row("05.10 10:25", "Система", "", false, ""),
        row("05.10 10:20", "Кузнецова О.", "", false, "В работе"),
        three()[2].clone(),
    ]
}

fn shown(env: &Env) -> Vec<Shown> {
    env.app
        .window
        .get_comments()
        .iter()
        .map(|r| (r.when.to_string(), r.author.to_string(), r.text.to_string(), r.internal, r.status.to_string()))
        .collect()
}

fn count(env: &Env) -> usize {
    env.app.window.get_comments().row_count()
}

fn message(env: &Env) -> String {
    env.app.window.get_comments_message().to_string()
}

/// Окно, что видит проверка, — для сообщения, когда не дождались.
fn view(env: &Env) -> String {
    let w = &env.app.window;
    format!(
        "строки: {:#?}\n  сообщение «{}», скрыто {}, глаз {}, «последние 50» {}\n  запросы: {:#?}",
        shown(env),
        w.get_comments_message(),
        w.get_hidden_events(),
        w.get_show_all_events(),
        w.get_comments_truncated(),
        env.server.paths()
    )
}

/// Окно с карточками 7101 (образец) и 7102 (одна строка с датой, одна без даты и автора).
fn board_with(tag: &str, jobs: &Jobs) -> Env {
    let env = Env::open(tag, jobs, Opts { cards: vec![card(7101, vec![]), card(7102, vec![])], ..Opts::default() });
    env.server.with(|w| {
        w.lives.insert(7101, main_life());
        w.lives.insert(
            7102,
            life(
                vec![
                    event(None, None, None, Some("Без даты и без автора"), None),
                    event(Some("2026-10-05T09:30:00"), Some("Сидоров С."), None, Some("С датой"), None),
                ],
                1,
            ),
        );
    });
    env
}

/// Первая страница истории 7101 прочитана и показана (глаз закрыт).
#[track_caller]
fn opened_main(tag: &str, jobs: &Jobs) -> Env {
    let env = board_with(tag, jobs);
    env.select(7101);
    env.until("переписка 7101 в панели", || count(&env) == 3);
    env
}

/// Ждать конца чтения: сообщение ни «загружаю…», ни пусто — признак ответа, когда строк нет.
#[track_caller]
fn answered(env: &Env) {
    env.until("ответ про историю: сообщение под заголовком", || {
        let m = message(env);
        m != "загружаю…" && !m.is_empty()
    });
}

fn lifetime_reads(env: &Env, n: i32) -> usize {
    env.server.count(&format!("/api/tasklifetime?taskid={n}"))
}

// =====================================================================================================================
// Строки (CardCheck.cs 213-227: «строки — свежие сверху; внутренний отмечен; чип статуса — где он сменился и у самой старой»)
// =====================================================================================================================

fn rows_are_newest_first_with_internal_and_status_chips(jobs: &Jobs) {
    // CardCheck 220-222 (`board.Comments`) и CommentItem: время, автор, текст, «внутр.», новый статус
    let env = opened_main("rows", jobs);
    assert_eq!(shown(&env), three(), "{}", view(&env));
    let w = &env.app.window;
    assert_eq!((message(&env).as_str(), w.get_comments_truncated()), ("", false), "строки есть — сообщения нет: {}", view(&env));
}

fn the_first_read_waits_for_the_pause(jobs: &Jobs) {
    // CardCheck 217: «спрошена после паузы, а не сразу» — по времени запроса на сервере, не по сну
    let env = board_with("pause", jobs);
    let pressed = Instant::now();
    env.select(7101);
    env.until("переписка 7101 в панели", || count(&env) == 3);
    let asked = env.server.arrival("/api/tasklifetime?taskid=7101", 0).expect("история спрошена");
    assert!(
        asked.duration_since(pressed) >= PANEL_PAUSE - Duration::from_millis(50),
        "история ушла через {:?} после выбора",
        asked.duration_since(pressed)
    );
}

fn the_count_is_the_visible_rows_and_the_eye_shows_the_status_only_ones(jobs: &Jobs) {
    // CardCheck 223-226: «видно 3, скрыта 1»; «глаз» — видно все; `OnShowAllEventsChanged` — скрытых по-прежнему «записей без
    // комментария» (в подсказке «Показать все события (N)» N не зависит от глаза)
    let env = opened_main("eye", jobs);
    let w = &env.app.window;
    assert_eq!((w.get_hidden_events(), w.get_show_all_events()), (2, false), "глаз закрыт: скрыто две записи без комментария");
    w.invoke_toggle_all_events();
    assert!(w.get_show_all_events(), "глаз открыт");
    assert_eq!(shown(&env), five(), "видны все пять, смены статуса — без текста: {}", view(&env));
    assert_eq!(w.get_hidden_events(), 2, "записей без комментария по-прежнему две");
    w.invoke_toggle_all_events();
    assert!(!w.get_show_all_events(), "глаз снова закрыт");
    assert_eq!(shown(&env), three(), "{}", view(&env));
}

/// Скопировать (Ctrl+C) выделенное в окне доски; ничего не выделено — "".
fn copied(env: &Env) -> String {
    set_clipboard("");
    look::key(env.app.window.window(), "c", true);
    clipboard().unwrap_or_default()
}

/// Выделенное слово остаётся на своём комментарии, когда над ним появились строки: глаз открыли, автообновление принесло новый
/// комментарий (а строк на странице сервера по-прежнему столько же — старая ушла), глаз закрыли.
fn the_selected_words_stay_with_their_comment(jobs: &Jobs) {
    let env = opened_main("selection", jobs);
    let w = &env.app.window;
    w.window().set_size(slint::LogicalSize::new(1100.0, 1400.0));
    slint::platform::update_timers_and_animations();
    let r = look::input_with(w, "Проверил, бумага есть");
    look::double_click(w.window(), r.x + 10.0, r.y + r.h / 2.0);
    assert_eq!(copied(&env), "Проверил", "проверка сама: слово выделено");
    w.invoke_toggle_all_events();
    assert_eq!((count(&env), copied(&env).as_str()), (5, "Проверил"), "глаз открыли");
    // F5 перечитывает и показанную переписку, не убирая строк
    let mut events = vec![event(Some("2026-10-06T08:00:00"), Some("Петрова Анна"), Some(true), Some("Свежий ответ заявителя"), None)];
    let old: Value = serde_json::from_str(&main_life()).unwrap();
    events.extend(old["TaskLifetimes"].as_array().unwrap().iter().filter(|e| e["Editor"] != "Кузнецова О.").cloned());
    env.server.with(|s| {
        s.lives.insert(7101, life(events, 1));
    });
    w.invoke_refresh_all();
    env.until("новый комментарий в панели", || shown(&env)[0].2 == "Свежий ответ заявителя");
    assert!(shown(&env).iter().any(|r| r.2 == "Проверил, бумага есть"), "{}", view(&env));
    w.invoke_dialog_close();
    assert_eq!((count(&env), copied(&env).as_str()), (5, "Проверил"), "пришёл новый комментарий");
    w.invoke_toggle_all_events();
    assert_eq!((count(&env), copied(&env).as_str()), (4, "Проверил"), "глаз закрыли");
}

/// Текст, где выделяли слово, ушёл из панели вместе с фокусом: клавиши слышит доска, а не никто.
fn keys_live_on_after_the_text_in_focus_is_gone(jobs: &Jobs) {
    type Go = fn(&Env);
    let cases: [(&str, &str, Go); 5] = [
        ("⟳ «Обновить переписку»", "Проверил, бумага есть", |env| {
            let before = lifetime_reads(env, 7101);
            look::click(env.app.window.window(), &env.app.window, "Обновить переписку", look::Role::Button);
            env.until("переписка прочитана снова", || lifetime_reads(env, 7101) > before && count(env) == 3);
        }),
        ("⟳ карточки, фокус в сообщении", "у заявки ошибка", |env| {
            look::click(env.app.window.window(), &env.app.window, "Обновить из Интрасервиса", look::Role::Button);
            env.until("сообщения больше нет", || {
                !env.app.window.get_syncing() && env.app.window.get_sync_message().is_empty()
            });
        }),
        ("другая карточка не щелчком", "Проверил, бумага есть", |env| {
            env.select(7102);
            env.until("её переписка", || count(env) == 2);
        }),
        ("новая карточка из быстрого добавления", "Проверил, бумага есть", |env| {
            quick_capture(env, "купить картридж")
        }),
        ("другая учётная запись", "Проверил, бумага есть", |env| {
            let before = lifetime_reads(env, 7101);
            env.apply(|s| s.login = "me2".into());
            env.until("переписка прочитана снова", || lifetime_reads(env, 7101) > before && count(env) == 3);
        }),
    ];
    let mut deaf = Vec::new();
    for (i, (what, text, go)) in cases.into_iter().enumerate() {
        let env = opened_main(&format!("deaf-{i}"), jobs);
        let w = &env.app.window;
        w.window().set_size(slint::LogicalSize::new(1100.0, 1400.0));
        slint::platform::update_timers_and_animations();
        if text == "у заявки ошибка" {
            w.set_sync_message(text.into());
        }
        let r = look::input_with(w, text);
        look::double_click(w.window(), r.x + 10.0, r.y + r.h / 2.0);
        assert!(text.contains(&copied(&env)) && !copied(&env).is_empty(), "проверка сама: слово выделено — {what}");
        go(&env);
        let _ = env.app.capture.hide();
        // поле, что ушло, исчезает при следующей раскладке
        let _ = look::inputs(w);
        env.settle(Duration::from_millis(30));
        look::key(w.window(), "n", false);
        if !env.app.capture.window().is_visible() {
            deaf.push(what);
        }
    }
    assert!(deaf.is_empty(), "N не слышно после: {deaf:?}");
}

/// Пишут заметку или ищут, а панель обновили или добавили карточку: набранное дальше идёт туда же, а не в клавиши доски.
fn typing_goes_on_where_it_was(jobs: &Jobs) {
    type Go = fn(&Env);
    let refresh: Go = |env| look::click(env.app.window.window(), &env.app.window, "Обновить переписку", look::Role::Button);
    let sync: Go = |env| look::click(env.app.window.window(), &env.app.window, "Обновить из Интрасервиса", look::Role::Button);
    let add: Go = |env| quick_capture(env, "купить картридж");
    let mut lost = Vec::new();
    for (i, (what, field, go)) in [
        ("⟳ переписки", "заметка", refresh),
        ("⟳ карточки", "заметка", sync),
        ("⟳ и название", "название", refresh),
        ("новая карточка", "поиск", add),
    ]
    .into_iter()
    .enumerate()
    {
        let env = opened_main(&format!("typing-{i}"), jobs);
        let w = &env.app.window;
        w.window().set_size(slint::LogicalSize::new(1100.0, 1400.0));
        slint::platform::update_timers_and_animations();
        // сперва выделяли слово в переписке, потом перешли в поле: помнится последнее
        let r = look::input_with(w, "Проверил, бумага есть");
        look::double_click(w.window(), r.x + 10.0, r.y + r.h / 2.0);
        let (x, y) = match field {
            "заметка" => look::input_asking(w, "Заметка себе и агенту: слова, Ctrl+V — скриншот или файл").centre(),
            "название" => look::input_with(w, &w.get_title_text()).centre(),
            _ => look::place(w, "Поиск по доске", look::Role::TextInput).centre(),
        };
        look::click_at(w.window(), x, y);
        look::key(w.window(), "щ", false);
        go(&env);
        env.settle(Duration::from_millis(100));
        look::key(w.window(), "ш", false);
        if !look::inputs(w).iter().any(|(text, _)| text.contains("щш")) {
            lost.push(what);
        }
    }
    assert!(lost.is_empty(), "набор прервали: {lost:?}");
}

fn the_eye_survives_selecting_another_card_and_coming_back(jobs: &Jobs) {
    // состояние глаза живёт, пока идёт запуск (`ShowAllEvents` — свойство доски, не карточки)
    let env = opened_main("eye-keeps", jobs);
    let w = &env.app.window;
    w.invoke_toggle_all_events();
    assert_eq!(count(&env), 5, "{}", view(&env));
    env.select(7102);
    env.until("переписка 7102 в панели", || shown(&env).iter().any(|r| r.2 == "С датой"));
    assert!(w.get_show_all_events(), "на другой карточке глаз так и открыт");
    env.select(7101);
    env.until("переписка 7101 снова — с открытым глазом", || count(&env) == 5);
    assert!(w.get_show_all_events() && shown(&env) == five(), "{}", view(&env));
}

fn a_row_without_a_date_has_a_dash_and_one_without_an_author_has_a_dash(jobs: &Jobs) {
    // CommentItem: `TargetNullValue='—'` у времени; `ToRows`: автор «—», запись без даты — в конце (`MinValue`)
    let env = board_with("dash", jobs);
    env.select(7102);
    env.until("переписка 7102 в панели", || count(&env) == 2);
    assert_eq!(
        shown(&env),
        vec![row("05.10 09:30", "Сидоров С.", "С датой", false, ""), row("—", "—", "Без даты и без автора", false, "")],
        "{}",
        view(&env)
    );
}

// =====================================================================================================================
// «показаны последние 50 записей» (CardCheck 223: `CommentsTruncated: true`)
// =====================================================================================================================

fn more_pages_on_the_server_mean_the_last_fifty_note(jobs: &Jobs) {
    let env = Env::open("truncated", jobs, Opts { cards: vec![card(7101, vec![]), card(7102, vec![])], ..Opts::default() });
    env.server.with(|w| {
        w.lives.insert(7101, life(vec![event(Some("2026-10-05T09:30:00"), Some("Сидоров С."), None, Some("Первая страница"), None)], 2));
        w.lives.insert(7102, life(vec![event(Some("2026-10-05T09:30:00"), Some("Сидоров С."), None, Some("Единственная"), None)], 1));
    });
    env.select(7101);
    env.until("переписка 7101 в панели", || count(&env) == 1);
    assert!(env.app.window.get_comments_truncated(), "у сервера есть вторая страница: {}", view(&env));
    env.select(7102);
    env.until("переписка 7102 в панели", || shown(&env).iter().any(|r| r.2 == "Единственная"));
    assert!(!env.app.window.get_comments_truncated(), "страница одна — приписки нет: {}", view(&env));
}

// =====================================================================================================================
// Сообщения под заголовком (CardCheck 213, 229, 236, 241, 244, 658)
// =====================================================================================================================

fn a_card_without_a_number_says_so_at_once(jobs: &Jobs) {
    // CardCheck 229: «у заявки нет номера» — сразу, без паузы и запроса
    let mut own = card(7107, vec![]);
    own.plain = true;
    let env = Env::open("no-number", jobs, Opts { cards: vec![own], ..Opts::default() });
    env.select(7107);
    assert_eq!((message(&env).as_str(), count(&env)), ("у заявки нет номера", 0), "{}", view(&env));
}

fn without_the_api_the_panel_says_so_at_once(jobs: &Jobs) {
    // CardCheck 658: «API не настроен»
    let env = Env::open("no-api", jobs, Opts { cards: vec![card(7101, vec![])], no_client: true, ..Opts::default() });
    env.select(7101);
    assert_eq!((message(&env).as_str(), count(&env)), ("API не настроен", 0), "{}", view(&env));
}

fn while_the_first_read_is_in_flight_the_message_is_loading(jobs: &Jobs) {
    // CardCheck 213: «переписка грузится» — «загружаю…» с выбора (в паузу тоже) и до ответа; ответ его гасит
    let env = board_with("loading", jobs);
    let gate = Gate::new();
    let _release = Release(gate.clone());
    env.server.with(|w| {
        w.life_holds.insert(7101, gate.clone());
    });
    env.select(7101);
    assert_eq!(message(&env), "загружаю…", "сразу после выбора, ещё в паузе: {}", view(&env));
    env.until("история дошла до сервера и ждёт", || gate.arrived());
    assert_eq!((message(&env).as_str(), count(&env)), ("загружаю…", 0), "запрос в пути: {}", view(&env));
    gate.open();
    env.until("переписка 7101 в панели", || count(&env) == 3);
    assert_eq!(message(&env), "", "пришла — сообщения нет: {}", view(&env));
}

fn the_servers_refusal_is_the_message(jobs: &Jobs) {
    // CardCheck 244: «переписку не дают — ответ сервера в панели» — как клиент его сказал, без своей приставки
    let env = board_with("refused", jobs);
    env.server.with(|w| {
        w.life_errors.insert(7101, 403);
    });
    env.select(7101);
    answered(&env);
    assert!(message(&env).starts_with("нет доступа (HTTP 403)"), "{}", view(&env));
    assert_eq!(count(&env), 0, "строк нет: {}", view(&env));
}

fn an_empty_history_says_there_is_no_conversation(jobs: &Jobs) {
    // CardCheck 241: «переписки нет»
    let env = Env::open("empty", jobs, Opts { cards: vec![card(7104, vec![])], ..Opts::default() });
    env.select(7104);
    answered(&env);
    assert_eq!((message(&env).as_str(), count(&env)), ("переписки нет", 0), "{}", view(&env));
}

fn only_status_changes_say_so_and_the_eye_still_shows_them(jobs: &Jobs) {
    // CardCheck 236: «только смены статуса»; глаз показывает строки, а сообщение — по записям, не по глазу (`ShowComments`)
    let env = Env::open("status-only", jobs, Opts { cards: vec![card(7103, vec![])], ..Opts::default() });
    env.server.with(|w| {
        w.lives.insert(
            7103,
            life(
                vec![
                    event(Some("2026-10-05T10:20:00"), Some("Система"), None, None, Some(32)),
                    event(Some("2026-10-05T09:30:00"), Some("Система"), None, None, Some(31)),
                ],
                1,
            ),
        );
    });
    env.select(7103);
    answered(&env);
    let w = &env.app.window;
    assert_eq!((message(&env).as_str(), count(&env), w.get_hidden_events()), ("только смены статуса", 0, 2), "{}", view(&env));
    w.invoke_toggle_all_events();
    assert_eq!(
        shown(&env),
        vec![row("05.10 10:20", "Система", "", false, "В работе"), row("05.10 09:30", "Система", "", false, "Открыта")],
        "{}",
        view(&env)
    );
    assert_eq!(message(&env), "только смены статуса", "сообщение не зависит от глаза");
}

// =====================================================================================================================
// «⟳ Обновить переписку» (CardCheck 250-258, `RefreshComments`)
// =====================================================================================================================

fn refresh_reads_the_lifetime_page_at_once_and_asks_nothing_else(jobs: &Jobs) {
    // ⟳ — мимо памяти и без паузы: память свежая (только что прочитано), а запрос уходит; «без паузы» — по времени запроса, три
    // попытки (одну могла бы сорвать задержка потока); карточку не читает; строки заменяет прочитанными
    let env = opened_main("refresh", jobs);
    env.server.with(|w| {
        w.lives.insert(7101, life(vec![event(Some("2026-10-06T08:00:00"), Some("Сидоров С."), None, Some("Новое после ⟳"), None)], 1));
    });
    let cards = env.server.count("/api/task/");
    let mut waited = None;
    for attempt in 0..3 {
        let (reads, pressed) = (lifetime_reads(&env, 7101), Instant::now());
        env.app.window.invoke_refresh_comments();
        assert_eq!(
            (message(&env).as_str(), count(&env)),
            ("загружаю…", 0),
            "попытка {attempt}: пока читает — сообщение вместо строк: {}",
            view(&env)
        );
        env.until("история дошла до сервера и строки заменены", || {
            lifetime_reads(&env, 7101) == reads + 1 && shown(&env).iter().any(|r| r.2 == "Новое после ⟳")
        });
        assert_eq!(message(&env), "", "прочитано — сообщения нет: {}", view(&env));
        let asked = env.server.arrival("/api/tasklifetime?taskid=7101", reads).expect("запрос был").duration_since(pressed);
        waited = Some(asked);
        if asked < PANEL_PAUSE {
            break;
        }
    }
    assert!(waited.is_some_and(|d| d < PANEL_PAUSE), "⟳ — без паузы панели, а запрос ушёл через {waited:?}");
    env.server.fence();
    assert_eq!(env.server.count("/api/task/"), cards, "⟳ переписки карточку не читает: {:?}", env.server.paths());
}

// =====================================================================================================================
// Карточка Б2-4: добавление новой заявки, время строки в её смещении, пауза панели
// =====================================================================================================================

/// Панель уже открыта на другой заявке (7101, истории у неё нет) и своё чтение кончила: новая заявка панель не «открывает» — само
/// открытие чтение не запускает, остаётся то, что начинает добавление.
#[track_caller]
fn panel_open_on_another_card(tag: &str, jobs: &Jobs) -> Env {
    let env = Env::open(tag, jobs, Opts { cards: vec![card(7101, vec![])], ..Opts::default() });
    env.select(7101);
    env.until("панель на 7101: история пуста", || message(&env) == "переписки нет");
    env
}

fn quick_capture(env: &Env, text: &str) {
    env.app.show_capture();
    env.app.capture.set_text(text.into());
    env.app.capture.invoke_edited(text.into());
    env.app.capture.invoke_accepted();
}

/// Строка под ⟳ — уже не «обновляю…»: ответ чтения новой заявки разобран (карточка не прочитана — ошибка сервера под ⟳).
#[track_caller]
fn sync_finished(env: &Env) {
    env.until("ответ чтения новой заявки: строка под ⟳", || {
        let m = env.app.window.get_sync_message();
        !m.is_empty() && m != "обновляю…"
    });
}

fn a_new_card_from_quick_capture_shows_its_conversation_when_the_card_does_not_read(jobs: &Jobs) {
    // C# `MainViewModel.cs` ~201 `SelectedTicket = t` → ~278 `LoadComments` (Comments.cs ~85-88): историю читают сами, что бы ни
    // случилось с карточкой. Сервер не отдаёт карточку (404 — заявки у него «нет»), история есть — «загружаю…» не остаётся
    let env = panel_open_on_another_card("new-capture", jobs);
    env.server.with(|w| {
        w.lives.insert(70114, life(vec![event(Some("2026-10-05T09:30:00"), Some("Сидоров С."), None, Some("Из истории"), None)], 1));
    });
    quick_capture(&env, "#70114");
    sync_finished(&env);
    assert_eq!(
        (shown(&env), message(&env).as_str()),
        (vec![row("05.10 09:30", "Сидоров С.", "Из истории", false, "")], ""),
        "история новой заявки при ошибке карточки: {}",
        view(&env)
    );
}

fn a_new_card_from_the_search_window_shows_its_conversation_when_the_card_does_not_read(jobs: &Jobs) {
    // то же для «+» в окне поиска (`finder.rs` → `sync_card`)
    let env = panel_open_on_another_card("new-finder", jobs);
    env.server.with(|w| {
        w.found = vec![(70114, "Принтер".to_string())];
        w.lives.insert(70114, life(vec![event(Some("2026-10-05T09:30:00"), Some("Сидоров С."), None, Some("Из истории"), None)], 1));
    });
    env.app.window.invoke_server_search("принтер".into());
    env.until("строки поиска", || env.app.finder.get_rows().row_count() == 1);
    env.app.finder.invoke_add(0);
    sync_finished(&env);
    assert_eq!(
        (shown(&env), message(&env).as_str()),
        (vec![row("05.10 09:30", "Сидоров С.", "Из истории", false, "")], ""),
        "история новой заявки из поиска при ошибке карточки: {}",
        view(&env)
    );
}

fn a_row_time_is_in_the_offset_of_its_own_date(jobs: &Jobs) {
    // C# `{0:dd.MM HH:mm}` на `DateTimeOffset` (TicketPanel.xaml ~91; Parse смещение сохраняет): «…T14:07:07+03:00» — «14:07», какой бы ни
    // была зона машины. Берём смещение, что не совпадает с местным на эту минуту
    use chrono::{Local, Offset, TimeZone};
    let local = Local.with_ymd_and_hms(2026, 10, 5, 14, 7, 7).unwrap().offset().fix().local_minus_utc();
    let own = if local == 3 * 3600 { "+05:00" } else { "+03:00" };
    let env = Env::open("row-offset", jobs, Opts { cards: vec![card(7109, vec![])], ..Opts::default() });
    env.server.with(|w| {
        w.lives.insert(
            7109,
            life(vec![event(Some(&format!("2026-10-05T14:07:07{own}")), Some("Сидоров С."), None, Some("Во столько"), None)], 1),
        );
    });
    env.select(7109);
    env.until("переписка 7109 в панели", || count(&env) == 1);
    assert_eq!(
        shown(&env),
        vec![row("05.10 14:07", "Сидоров С.", "Во столько", false, "")],
        "смещение даты {own}, местное {local} с: {}",
        view(&env)
    );
}

// =====================================================================================================================
// Карточка Б2-5: поправки итогового разбора раунда
// =====================================================================================================================

fn on_a_read_only_board_the_conversation_is_still_read_and_nothing_is_written(jobs: &Jobs) {
    // C# `LoadComments` ничего не пишет: доска «только для чтения» переписку всё равно показывает (только показ). Раньше при
    // `store == None` тихое чтение не шло, и «загружаю…» оставалось навсегда
    let env = Env::open("ro-conversation", jobs, Opts { cards: vec![card(7101, vec![])], read_only: true, ..Opts::default() });
    env.server.with(|w| {
        w.lives.insert(7101, main_life());
    });
    let (tickets, settings) = (fs::read(env.dir.join("tickets.json")).unwrap(), fs::read(env.dir.join("settings.json")).unwrap());
    env.select(7101);
    env.until("переписка 7101 на доске только для чтения", || message(&env) != "загружаю…");
    assert_eq!((shown(&env), message(&env).as_str()), (three(), ""), "{}", view(&env));
    env.server.fence();
    assert_eq!(fs::read(env.dir.join("tickets.json")).unwrap(), tickets, "tickets.json не тронут");
    assert_eq!(fs::read(env.dir.join("settings.json")).unwrap(), settings, "settings.json не тронут");
}

fn on_a_read_only_board_the_refusal_of_the_history_is_shown_too(jobs: &Jobs) {
    let env = Env::open("ro-refused", jobs, Opts { cards: vec![card(7101, vec![])], read_only: true, ..Opts::default() });
    env.server.with(|w| {
        w.lives.insert(7101, main_life());
        w.life_errors.insert(7101, 403);
    });
    env.select(7101);
    env.until("ответ про историю на доске только для чтения", || message(&env) != "загружаю…");
    assert!(message(&env).starts_with("нет доступа (HTTP 403)"), "{}", view(&env));
}

fn clicking_the_selected_card_again_keeps_what_the_panel_shows(jobs: &Jobs) {
    // C# `MainWindow.xaml.cs` ~81-85: выбор уже выбранной карточки ничего не меняет. Ошибка чтения в память не кладётся, и
    // повторный щелчок стирал её в «загружаю…», а чтение не начиналось (оно идёт только при смене выбора)
    let env = board_with("reselect", jobs);
    env.server.with(|w| {
        w.life_errors.insert(7101, 403);
    });
    env.select(7101);
    answered(&env);
    let (shown_before, reads) = (message(&env), lifetime_reads(&env, 7101));
    assert!(shown_before.starts_with("нет доступа (HTTP 403)"), "{}", view(&env));
    env.select(7101);
    assert_eq!(message(&env), shown_before, "щелчок по выбранной карточке: сообщение то же, не «загружаю…»: {}", view(&env));
    env.server.fence();
    assert_eq!(lifetime_reads(&env, 7101), reads, "и нового чтения не начато: {:?}", env.server.paths());
}

fn the_sync_button_keeps_the_shown_conversation_when_the_card_does_not_read(jobs: &Jobs) {
    // C# `MainViewModel.Intraservice.cs` ~19-25: `if (await SyncAsync(t) && SelectedTicket == t) LoadComments(t, force: true)` — ⟳
    // существующей карточки читает историю, только когда карточка прочиталась
    let env = opened_main("sync-card-fails", jobs);
    env.server.with(|w| {
        w.cards.remove(&7101); // карточку сервер не отдаёт (404)
        w.lives.insert(7101, life(vec![event(Some("2026-10-06T08:00:00"), Some("Сидоров С."), None, Some("Другая страница"), None)], 1));
    });
    let reads = lifetime_reads(&env, 7101);
    env.app.window.invoke_sync();
    sync_finished(&env);
    env.server.fence();
    assert_eq!(lifetime_reads(&env, 7101), reads, "карточка не прочиталась — историю ⟳ не читает: {:?}", env.server.paths());
    assert_eq!(shown(&env), three(), "строки на экране остались прежними: {}", view(&env));
}

fn a_late_sync_answer_does_not_overwrite_a_newer_refreshed_page(jobs: &Jobs) {
    // как `quiet_read_answered`: переписку, что принёс кто-то другой, пока шёл запрос, — новее; поздний ответ ⟳ её не затирает
    let env = opened_main("late-sync", jobs);
    let gate = Gate::new();
    let _release = Release(gate.clone());
    env.server.with(|w| {
        w.card_holds.insert(7101, gate.clone());
    });
    let reads = lifetime_reads(&env, 7101);
    env.app.window.invoke_sync();
    env.until("карточка ⟳ дошла до сервера и ждёт", || gate.arrived());
    env.server.with(|w| {
        w.lives.insert(
            7101,
            life(vec![event(Some("2026-10-06T08:00:00"), Some("Сидоров С."), None, Some("Новое после обновления"), None)], 1),
        );
    });
    env.app.window.invoke_refresh_comments();
    env.until("«Обновить переписку» принёс новую страницу", || {
        shown(&env).iter().any(|r| r.2 == "Новое после обновления")
    });
    env.server.with(|w| {
        w.lives.insert(7101, main_life()); // страница ⟳ — без нового комментария
    });
    gate.open();
    env.until("⟳ ответил и прочитал историю", || {
        !env.app.window.get_syncing() && lifetime_reads(&env, 7101) == reads + 2
    });
    assert!(shown(&env).iter().any(|r| r.2 == "Новое после обновления"), "поздний ответ ⟳ затёр более новую страницу: {}", view(&env));
}

#[test]
fn the_panels_pause_is_the_one_of_the_csharp_app() {
    // C# `Comments.cs` ~85 `Task.Delay(400)`, `MainViewModel.Attachments.cs` `LookupPanel`
    assert_eq!(PANEL_PAUSE, Duration::from_millis(400));
}

#[test]
fn the_line_under_the_sync_button_is_grey_not_red() {
    // C# `TicketPanel.xaml` ~221 `SelectableText` (TextTertiary, `Styles.xaml` ~391): строка под ⟳ — серая; красной она была бы у ошибки
    let source = source();
    let panel = panel_body(&source);
    let at = panel.find("text: root.sync-message;").expect("в Panel есть TextInput со строкой под ⟳");
    let open = panel[..at].rfind('{').expect("`{` TextInput");
    let block = &panel[open..=close_of(panel, open)];
    assert!(block.contains("color: Theme.text-tertiary;"), "цвет строки под ⟳ — Theme.text-tertiary:\n{block}");
}

// =====================================================================================================================
// Запуск
// =====================================================================================================================

#[test]
fn the_panel_shows_the_conversation_as_rows_like_the_csharp_app() {
    let (_windows, jobs) = common::window::install();
    type Check = fn(&Jobs);
    let sections: &[(&str, Check)] = &[
        ("строки: свежие сверху, «внутр.», чипы статуса", rows_are_newest_first_with_internal_and_status_chips),
        ("первое чтение — после паузы панели", the_first_read_waits_for_the_pause),
        ("число — видимые строки; глаз", the_count_is_the_visible_rows_and_the_eye_shows_the_status_only_ones),
        ("выделенные слова — на своём комментарии", the_selected_words_stay_with_their_comment),
        ("клавиши после ушедшего текста", keys_live_on_after_the_text_in_focus_is_gone),
        ("набор не прерывается", typing_goes_on_where_it_was),
        ("глаз переживает выбор другой карточки", the_eye_survives_selecting_another_card_and_coming_back),
        ("«—» без даты и без автора", a_row_without_a_date_has_a_dash_and_one_without_an_author_has_a_dash),
        ("«показаны последние 50 записей»", more_pages_on_the_server_mean_the_last_fifty_note),
        ("нет номера", a_card_without_a_number_says_so_at_once),
        ("нет API", without_the_api_the_panel_says_so_at_once),
        ("«загружаю…» пока чтение в пути", while_the_first_read_is_in_flight_the_message_is_loading),
        ("отказ сервера — сообщение", the_servers_refusal_is_the_message),
        ("«переписки нет»", an_empty_history_says_there_is_no_conversation),
        ("«только смены статуса»", only_status_changes_say_so_and_the_eye_still_shows_them),
        ("⟳: сразу, мимо памяти, без карточки", refresh_reads_the_lifetime_page_at_once_and_asks_nothing_else),
        (
            "новая из быстрого добавления: карточка не читается — история есть",
            a_new_card_from_quick_capture_shows_its_conversation_when_the_card_does_not_read,
        ),
        (
            "новая из окна поиска: карточка не читается — история есть",
            a_new_card_from_the_search_window_shows_its_conversation_when_the_card_does_not_read,
        ),
        ("время строки — в смещении её даты", a_row_time_is_in_the_offset_of_its_own_date),
        (
            "доска для чтения: переписка читается, ничего не пишется",
            on_a_read_only_board_the_conversation_is_still_read_and_nothing_is_written,
        ),
        ("доска для чтения: отказ истории виден", on_a_read_only_board_the_refusal_of_the_history_is_shown_too),
        ("щелчок по выбранной карточке ничего не стирает", clicking_the_selected_card_again_keeps_what_the_panel_shows),
        ("⟳: карточка не прочиталась — история не читается", the_sync_button_keeps_the_shown_conversation_when_the_card_does_not_read),
        ("поздний ответ ⟳ не затирает новую страницу", a_late_sync_answer_does_not_overwrite_a_newer_refreshed_page),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}

// =====================================================================================================================
// Разметка: заголовки, подсказки, «Заметки» (TicketPanel.xaml 284-290, 295-322, 343-359)
// =====================================================================================================================

/// Индекс закрывающей `}` для `{` в `at` (строки в кавычках пропускаются).
fn close_of(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    assert_eq!(bytes[at], b'{');
    let (mut depth, mut i, mut in_str) = (0i32, at, false);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'{' if !in_str => depth += 1,
            b'}' if !in_str => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    panic!("нет закрывающей скобки");
}

fn source() -> String {
    fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap()
}

/// Тело `component Panel`: от его `{` до парной `}`.
fn panel_body(source: &str) -> &str {
    let at = source.find("component Panel inherits").expect("в board.slint есть Panel");
    let open = at + source[at..].find('{').unwrap();
    &source[open..=close_of(source, open)]
}

#[test]
fn the_panel_markup_has_the_headings_notes_and_buttons_of_the_csharp_panel() {
    let source = source();
    let panel = panel_body(&source);
    let mut missing: Vec<String> = Vec::new();
    let mut need = |what: &str, found: bool| {
        if !found {
            missing.push(what.to_string());
        }
    };
    // «Переписка»: заголовок, число видимых строк, ⟳ и подсказки глаза, сообщение, приписка
    need("заголовок «Переписка»", panel.contains(r#""Переписка""#));
    need("число рядом с заголовком — comments.length", panel.contains("root.comments.length"));
    need("⟳ «Обновить переписку»", panel.contains("Обновить переписку"));
    need("⟳ зовёт refresh-comments", panel.contains("root.refresh-comments()"));
    need("глаз зовёт toggle-all-events", panel.contains("root.toggle-all-events()"));
    need("подсказка «Показать все события»", panel.contains("Показать все события"));
    need("подсказка «Скрыть записи без комментария»", panel.contains("Скрыть записи без комментария"));
    need("число скрытых — hidden-events", panel.contains("root.hidden-events"));
    // запись — свой компонент: такая же показывается у раскрытой похожей заявки (1.6.0) и в форме ответа (1.14.0), поэтому он в common.slint
    let common = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/common.slint")).unwrap();
    need("чип «внутр.»", panel.contains("in root.comments: CommentRow {") && common.contains(r#""внутр.""#));
    need("сообщение — comments-message", panel.contains("root.comments-message"));
    need("«показаны последние 50 записей»", panel.contains("показаны последние 50 записей") && panel.contains("root.comments-truncated"));
    need("строки идут из модели comments", panel.contains("in root.comments"));
    // «Заметки»: заголовок, число, пояснение, подсказка поля
    need("заголовок «Заметки»", panel.contains(r#""Заметки""#));
    need("число заметок — notes.length", panel.contains("root.notes.length"));
    need("«· не уходят в Интрасервис»", panel.contains("· не уходят в Интрасервис"));
    need("подсказка поля «Что сделано — Enter добавит запись»", panel.contains("Что сделано — Enter добавит запись"));
    need("старой подсказки «Заметка — Enter» нет", !panel.contains("Заметка — Enter"));
    // поле заметки — внизу панели, под прокруткой (`Grid.Row="5"`), а не среди заметок
    let scroll = panel.find("ScrollView {").expect("в Panel есть ScrollView");
    let scroll_end = scroll + panel[scroll..].find('{').map(|o| close_of(&panel[scroll..], o)).unwrap();
    match panel.find("Что сделано — Enter добавит запись") {
        Some(at) => need("поле заметки — после ScrollView, внизу панели", at > scroll_end),
        None => need("поле заметки — после ScrollView, внизу панели", false),
    }
    // окно передаёт панели свойства и вызовы; прежнего одного текста нет
    let main = &source[source.find("export component MainWindow").expect("MainWindow")..];
    let at = main.find(": Panel {").expect("Panel в MainWindow");
    let instance = &main[at..=at + main[at..].find('{').map(|o| close_of(&main[at..], o)).unwrap()];
    for name in ["comments", "hidden-events", "show-all-events", "comments-message", "comments-truncated"] {
        need(&format!("MainWindow передаёт панели {name}"), instance.contains(&format!("{name}: root.{name};")));
    }
    for name in ["refresh-comments", "toggle-all-events"] {
        need(&format!("MainWindow пересылает {name}"), instance.contains(&format!("root.{name}()")));
    }
    need("свойства conversation больше нет", !source.contains("property <string> conversation"));
    assert!(missing.is_empty(), "в разметке панели не хватает:\n  {}", missing.join("\n  "));
}
