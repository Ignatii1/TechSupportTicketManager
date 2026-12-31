//! «Молчат N д» на карточке (1.11.0, карточка S2 из docs/PLAN.md): что заход выгрузки прочёл в файлах базы, доходит до доски, не
//! переживает того, о чём сказано, и не врёт о том, чего заход не прочёл. Сервер поддельный (`finder_world.rs`), окно без экрана:
//! сценарии под `catch_unwind`, у каждого своя программа и папка. Где отметки быть не должно, она в том же сценарии сначала есть.
//!
//! Даты переписки — от одного «сегодня» на весь файл (`t0`), а доска перед каждым чтением — на тот же день, что и ожидание (`wrong`):
//! прогон через полночь не краснеет. Секунды у слов — всегда: сервер их шлёт, а файл хранит минуты.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use chrono::{Days, Local, NaiveDate};
use common::window::{Jobs, conversation_text, posted, wait_posted};
use kit::{Setup, apply, boot, card, reopen};
use look::Role;
use serde_json::{Value, json};
use slint::platform::PointerEventButton;
// ponytail: слушатель модели — скрытый `private_unstable_api` Slint, как в `finder_rows.rs`: пропадёт — файл не соберётся и скажет об этом
use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerContainer};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
use std::time::{Duration, Instant};
use ticketboard::board::Date;
use ticketboard::intraservice::Client;
use world::{Env, card_key, run};

// ---------- даты и переписка ----------

const ME: &str = "Я Сам";
const REQUESTER: &str = "Петрова Анна";
const COLLEAGUE: &str = "Кузнецова Ольга";
const EXECUTOR: &str = "Сидоров Семён";
const ROBOT: &str = "IntraService";

/// Когда сказано, если не сказано иначе: в файле будет 10:05.
const CLOCK: &str = "10:05:33.25";

/// «Сегодня» — одно на весь файл: от него считаются даты слов.
fn t0() -> NaiveDate {
    static DAY: OnceLock<NaiveDate> = OnceLock::new();
    *DAY.get_or_init(|| ticketboard::clock::now().date_naive())
}

fn noon(day: NaiveDate) -> Date {
    day.and_hms_opt(12, 0, 0).unwrap().and_local_timezone(Local).unwrap().fixed_offset()
}

/// Открытое слово: кто, сколько дней назад, во сколько (может быть и с поясом), что.
fn said_at(who: &str, days: u64, clock: &str, text: &str) -> Value {
    json!({"Date": format!("{}T{clock}", t0() - Days::new(days)), "Editor": who, "Comments": text, "IsPublic": true})
}

fn said(who: &str, days: u64, text: &str) -> Value {
    said_at(who, days, CLOCK, text)
}

/// Моё слово в заявке `n`.
fn mine(n: i32, days: u64) -> Value {
    said(ME, days, &asked_in(n))
}

/// Мои слова в заявке `n`: по ним видно, что в панели — её переписка.
fn asked_in(n: i32) -> String {
    format!("Проверьте заявку {n}")
}

fn with(mut event: Value, field: &str, value: Value) -> Value {
    event[field] = value;
    event
}

fn without(mut event: Value, field: &str) -> Value {
    event.as_object_mut().unwrap().remove(field);
    event
}

/// Переписка заявки на сервере — `events` по времени; `Changed` прежний: для захода её файл свеж, и того, чего в нём нет, заход не знает.
fn whisper(e: &Env, n: i32, events: &[Value]) {
    let fresh_first: Vec<&Value> = events.iter().rev().collect();
    let page = json!({"TaskLifetimes": fresh_first, "Statuses": [{"Id": 31, "Name": "Открыта"}],
        "Paginator": {"Count": events.len(), "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(n, page.to_string());
}

/// Заявка на сервере изменилась: ближайший заход перепишет её файл.
fn touch(e: &Env, n: i32) {
    static MINUTE: AtomicI64 = AtomicI64::new(1);
    let changed = chrono::DateTime::parse_from_rfc3339(world::CHANGED).unwrap() + chrono::Duration::minutes(MINUTE.fetch_add(1, SeqCst));
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == n).for_each(|r| r.changed = changed.to_rfc3339());
}

/// Написали, как на настоящем сервере: и переписка, и `Changed`.
fn talk(e: &Env, n: i32, events: &[Value]) {
    whisper(e, n, events);
    touch(e, n);
}

// ---------- доска ----------

/// Доска «В работе»: заявка и сколько дней назад я в ней ответил (None — открыто не писал никто). Тихое чтение панели выключено:
/// запросы и переписка — только те, что просит проверка.
fn board(name: &str, jobs: &Jobs, tickets: &[(i32, Option<u64>)]) -> Env {
    board_with(name, jobs, tickets, json!({}))
}

fn board_with(name: &str, jobs: &Jobs, tickets: &[(i32, Option<u64>)], settings: Value) -> Env {
    let cards = tickets.iter().map(|&(n, _)| card(n, "InProgress")).collect();
    let e = boot(name, jobs, Setup { cards, settings, ..Setup::default() });
    e.app.use_panel_pause(Duration::from_secs(3600));
    for &(n, days) in tickets {
        whisper(&e, n, &days.map(|d| mine(n, d)).into_iter().collect::<Vec<_>>());
    }
    e
}

/// Что на карточке заявки `n` сейчас.
fn mark(e: &Env, n: i32) -> String {
    let number = format!("#{n}");
    let columns = e.app.window.get_columns();
    let cards = columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>());
    cards.into_iter().find(|c| c.number == number.as_str()).map_or("карточки нет".into(), |c| c.mark.into())
}

/// Вместо дней: последним писал заявитель или не писал никто — на карточке «ваш ход» (1.13.0).
const MINE: Option<i64> = Some(-1);

/// Вместо дней: последним писал коллега, не исполнитель — на карточке его имя (1.17.0).
const WROTE: Option<i64> = Some(-2);

/// Чем отметки не такие. Ждём: заявка → сколько дней к `t0` молчат после нас (None — отметке не с чего быть; `MINE` — «ваш ход», `WROTE` — «пишет: …»);
/// «молчат» — от порога настроек (`SilentDays`, по умолчанию 5).
fn wrong(e: &Env, want: &[(i32, Option<i64>)]) -> Vec<String> {
    let day = ticketboard::clock::now().date_naive();
    e.app.tick_at(noon(day)); // день не сменился — ничего не делает
    let threshold = e.settings()["SilentDays"].as_i64().unwrap_or(5);
    let shown = |days: i64| if days >= threshold { format!("молчат {days} д") } else { String::new() };
    want.iter()
        .filter_map(|&(n, days)| {
            let want = match days {
                MINE => "ваш ход".into(),
                WROTE => "пишет: Кузнецова О.".into(),
                days => days.map_or(String::new(), |d| shown(d + (day - t0()).num_days())),
            };
            let got = mark(e, n);
            (got != want).then(|| format!("#{n}: «{got}» вместо «{want}»"))
        })
        .collect()
}

#[track_caller]
fn check(e: &Env, what: &str, want: &[(i32, Option<i64>)]) {
    let wrong = wrong(e, want);
    assert!(wrong.is_empty(), "{what} — {}", wrong.join("; "));
}

/// То же, но в список: одна неудача не прячет следующих.
fn note(out: &mut Vec<String>, e: &Env, what: &str, want: &[(i32, Option<i64>)]) {
    out.extend(wrong(e, want).into_iter().map(|w| format!("{what} — {w}")));
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

// ---------- заход ----------

#[track_caller]
fn begin(e: &Env) {
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
}

/// Выполнить всё, что потоки уже прислали окну.
fn hear(e: &Env) {
    e.wait("присланное разобрано", || true);
}

/// Заход (и автообновление перед ним) кончился, и окно разобрало, что он прислал: итог в очереди раньше, чем снято «идёт».
#[track_caller]
fn landed(e: &Env) {
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    hear(e);
}

/// Заход выгрузки от начала до конца.
#[track_caller]
fn pass(e: &Env) {
    begin(e);
    landed(e);
}

/// Заход кончил, а окно об этом ещё не знает: итог в очереди.
#[track_caller]
fn unheard(e: &Env) {
    begin(e);
    let until = Instant::now() + Duration::from_secs(10);
    while e.app.auto_export_running() {
        assert!(Instant::now() < until, "проверка сама: заход не кончился");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Заход начат и стоит: сервер не отвечает на карточку заявки `n`.
#[track_caller]
fn stuck_on(e: &Env, n: i32) {
    let path = format!("/api/task/{n}?");
    let before = e.count(&path);
    e.world.holds.lock().unwrap().push(path.clone());
    begin(e);
    e.wait("заход дошёл до карточки, что держит сервер", || e.count(&path) > before);
}

fn release(e: &Env) {
    e.world.holds.lock().unwrap().clear();
}

// ---------- руки ----------

fn select(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
}

fn move_to(e: &Env, n: i32, column: i32) {
    select(e, n);
    e.app.window.invoke_move_to(column);
}

fn delete(e: &Env, n: i32) {
    select(e, n);
    e.app.window.invoke_delete_card();
    e.app.window.invoke_dialog_accept();
    assert_eq!(mark(e, n), "карточки нет", "проверка сама: карточка #{n} удалена");
}

/// Быстрое добавление по ссылке.
fn add(e: &Env, n: i32) {
    e.app.capture.invoke_edited(format!("{}/Task/View/{n}", e.url.trim_end_matches('/')).into());
    e.app.capture.invoke_accepted();
    assert_ne!(mark(e, n), "карточки нет", "проверка сама: карточка #{n} на доске");
}

/// Переписка заявки `n` в панели — с такими словами.
#[track_caller]
fn heard(e: &Env, n: i32, words: &str) {
    e.wait(&format!("в панели переписка заявки {n}: «{words}»"), || {
        let text = conversation_text(&e.app.window);
        text.contains(&asked_in(n)) && text.contains(words)
    });
}

/// Пауза панели перед чтением — не ноль: выбор карточки и открытие панели, как в программе, сливаются в одно чтение.
const READING: Duration = Duration::from_millis(20);

/// Открыть заявку: панель читает её сразу, и её переписка пришла.
#[track_caller]
fn read(e: &Env, n: i32, words: &str) {
    e.app.use_panel_pause(READING);
    select(e, n);
    heard(e, n, words);
}

// ---------- 1. чьё слово и сколько дней ----------

fn the_mark_says_how_long_they_are_silent_after_us(jobs: &Jobs) {
    let tickets = [901, 902, 903, 904, 905, 906, 907, 908, 909, 910];
    let e = board("sb-who", jobs, &tickets.map(|n| (n, None)));
    let after_me = |who: &str| vec![mine(0, 20), said(who, 12, "Последнее слово")];
    for (n, events) in [
        (901, vec![said(REQUESTER, 20, "Не печатает"), mine(901, 12)]),
        (902, vec![mine(902, 5)]),
        (903, vec![mine(903, 4)]),
        (904, after_me(REQUESTER)),
        (905, after_me(COLLEAGUE)),
        (907, after_me(EXECUTOR)),
        (908, vec![mine(908, 12)]),
        (909, vec![mine(909, 12)]),
        (910, vec![mine(910, 0)]),
    ] {
        whisper(&e, n, &events);
    }
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 908).for_each(|r| r.status = 28);
    let executors = |names: &str| json!({"Executors": names, "ExecutorIds": "7"});
    e.world.fields.lock().unwrap().extend([(907, executors(&format!("{ME}, {EXECUTOR}"))), (909, executors(EXECUTOR))]);
    check(&e, "до первого захода отметок нет", &tickets.map(|n| (n, None)));
    pass(&e);
    check(
        &e,
        "после захода",
        &[
            (901, Some(12)), // моё слово
            (902, Some(5)),  // ровно порог
            (903, Some(4)),  // день до порога
            (904, MINE),     // заявитель
            (905, WROTE),    // участник
            (906, MINE),     // не писал никто
            (907, Some(12)), // исполнитель, не я
            (908, None),     // закрыта
            (909, None),     // передана другому
            (910, Some(0)),  // сегодня
        ],
    );
}

fn another_threshold_changes_the_marks_without_a_pass(jobs: &Jobs) {
    let e = board("sb-threshold", jobs, &[(901, Some(12)), (902, Some(4))]);
    pass(&e);
    let want = [(901, Some(12)), (902, Some(4))];
    check(&e, "порог 5", &want);
    let before = e.paths().len();
    let mut out = Vec::new();
    for days in [13, 12, 4, 5] {
        apply(&e, |s| s.silent_days = days);
        assert_eq!(e.settings()["SilentDays"], json!(days), "проверка сама: порог записан");
        note(&mut out, &e, &format!("порог {days}, сразу"), &want);
    }
    none_of(out);
    e.fence();
    assert_eq!(e.paths()[before..], [] as [String; 0], "сервер для этого не нужен");
    assert!(!e.app.auto_export_running() && !e.app.auto_sync_running(), "и заход тоже");
}

fn the_mark_stays_through_edits_and_filters(jobs: &Jobs) {
    let e = board("sb-edits", jobs, &[(901, Some(12)), (902, None)]);
    e.app.window.invoke_filter_text("902".into());
    assert_eq!(e.column(1), ["Заявка 902"], "проверка сама: отбор прячет 901");
    pass(&e);
    e.app.window.invoke_filter_text("".into());
    let want = [(901, Some(12)), (902, MINE)];
    check(&e, "заход кончился, пока карточку прятал отбор", &want);
    select(&e, 901);
    let mut out = Vec::new();
    e.app.window.invoke_edit_title("Другое название".into());
    note(&mut out, &e, "переименовали", &want);
    e.app.window.invoke_add_note("позвонить".into());
    note(&mut out, &e, "добавили заметку", &want);
    e.app.window.invoke_set_priority(2);
    note(&mut out, &e, "сменили приоритет", &want);
    move_to(&e, 901, 2);
    note(&mut out, &e, "перенесли в «Ждёт ответа»", &want);
    none_of(out);
}

// ---------- 2. «Готово» и без номера ----------

fn a_done_card_and_a_card_without_a_number_have_no_mark(jobs: &Jobs) {
    let own = json!({"Id": "00000000-0000-4000-8000-000000000001", "Title": "Своя", "Status": "InProgress"});
    let cards = vec![card(901, "InProgress"), card(902, "Done"), own];
    let e = boot("sb-done", jobs, Setup { cards, ..Setup::default() });
    e.app.use_panel_pause(Duration::from_secs(3600));
    [901, 902].iter().for_each(|&n| whisper(&e, n, &[mine(n, 12)]));
    pass(&e);
    check(&e, "после захода", &[(901, Some(12)), (902, None)]);
    let columns = e.app.window.get_columns();
    let own = columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>()).find(|c| c.title == "Своя").expect("своя карточка на доске");
    assert_eq!(own.mark, "", "карточка без номера");
    let before = e.paths().len();
    move_to(&e, 901, 3);
    assert_eq!(e.column(3).len(), 2, "проверка сама: карточка в «Готово»");
    check(&e, "перенесли в «Готово» — сразу", &[(901, None)]);
    move_to(&e, 901, 1);
    check(&e, "вернули — сразу", &[(901, Some(12))]);
    e.fence();
    assert_eq!(e.paths()[before..], [] as [String; 0], "сервер для этого не нужен");
}

fn a_card_moved_to_done_during_a_pass_has_no_mark(jobs: &Jobs) {
    let e = board("sb-done-mid", jobs, &[(901, Some(12)), (902, Some(12))]);
    stuck_on(&e, 902);
    move_to(&e, 901, 3);
    release(&e);
    landed(&e);
    check(&e, "заход кончился", &[(901, None), (902, Some(12))]);
    move_to(&e, 901, 1);
    check(&e, "вернули — заход о ней знает", &[(901, Some(12))]);
}

// ---------- 3. заход остановлен, не удался, не дочитал ----------

fn a_ticket_the_pass_could_not_read_keeps_its_mark(jobs: &Jobs) {
    let e = board("sb-failed", jobs, &[(901, Some(12)), (902, Some(12))]);
    let both = [(901, Some(12)), (902, Some(12))];
    let mut out = Vec::new();
    for (what, code) in [("заявки нет (404)", 404), ("нет доступа (403)", 403), ("сбой сервера (500)", 500), ("сервер лежит (503)", 503)]
    {
        e.world.errors.lock().unwrap().clear();
        pass(&e);
        check(&e, &format!("перед «{what}»"), &both);
        e.world.errors.lock().unwrap().insert(901, code);
        pass(&e);
        note(&mut out, &e, what, &both);
    }
    e.world.errors.lock().unwrap().clear();
    pass(&e);
    check(&e, "перед «связи нет»", &both);
    e.app.use_client(Some(Client::new("http://127.0.0.1:9/", "me", "p", Duration::from_secs(5))));
    let before = e.paths().len();
    pass(&e);
    assert_eq!(e.paths().len(), before, "проверка сама: до сервера заход не дошёл");
    note(&mut out, &e, "связи нет", &both);
    none_of(out);
}

fn the_tickets_that_were_read_change_next_to_one_that_was_not(jobs: &Jobs) {
    let e = board("sb-partly", jobs, &[(901, Some(12)), (902, Some(12)), (903, None)]);
    pass(&e);
    check(&e, "первый заход", &[(901, Some(12)), (902, Some(12)), (903, MINE)]);
    e.world.errors.lock().unwrap().insert(901, 404);
    talk(&e, 902, &[mine(902, 12), said(REQUESTER, 1, "Не помогло")]);
    talk(&e, 903, &[mine(903, 7)]);
    pass(&e);
    check(&e, "901 не прочитана, остальные прочитаны", &[(901, Some(12)), (902, MINE), (903, Some(7))]);
}

fn a_stopped_pass_keeps_the_marks(jobs: &Jobs) {
    let e = board("sb-stopped", jobs, &[(901, Some(12)), (902, Some(12))]);
    let both = [(901, Some(12)), (902, Some(12))];
    pass(&e);
    check(&e, "первый заход", &both);
    stuck_on(&e, 902);
    apply(&e, |s| s.auto_export_closed = true); // галочка посреди захода его останавливает
    check(&e, "галочку переключили", &both);
    release(&e);
    landed(&e);
    check(&e, "остановленный заход кончился", &both);
}

fn a_ticket_read_again_replaces_what_was_known(jobs: &Jobs) {
    let tickets = [901, 902, 903, 904, 905, 906];
    let e = board("sb-again", jobs, &tickets.map(|n| (n, Some(12))));
    pass(&e);
    check(&e, "первый заход", &tickets.map(|n| (n, Some(12))));
    talk(&e, 901, &[mine(901, 12), said(REQUESTER, 1, "Не помогло")]);
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 902).for_each(|r| r.status = 28);
    touch(&e, 902);
    e.world.fields.lock().unwrap().insert(903, json!({"Executors": EXECUTOR}));
    touch(&e, 903);
    talk(&e, 904, &[mine(904, 12), said(ME, 6, "Напоминаю")]);
    talk(&e, 905, &[mine(905, 12), said(ME, 0, "Ещё раз")]);
    pass(&e);
    check(
        &e,
        "второй заход",
        &[
            (901, MINE),     // заявитель ответил
            (902, None),     // закрыта
            (903, None),     // передана другому
            (904, Some(6)),  // я напомнил
            (905, Some(0)),  // я написал сегодня
            (906, Some(12)), // без новостей
        ],
    );
}

// ---------- 4. забыто сразу ----------

fn pick(e: &Env, folder: &str) {
    let dir = e.dir.join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    e.app.use_folder_picker(move |_| Some(dir.display().to_string()));
    e.app.finder.invoke_choose_folder();
    assert_eq!(e.settings()["KnowledgeDir"], json!(e.dir.join(folder).display().to_string()), "проверка сама: папка сменилась");
}

/// Что сменили — и как.
type Act = (&'static str, fn(&Env));

/// После чего прежнее знание уже ни к чему: что сменили и как вернули.
type Change = (&'static str, fn(&Env), fn(&Env));

const CHANGES: [Change; 7] = [
    (
        "другая папка в настройках",
        |e| apply(e, |s| s.knowledge_dir = e.dir.join("other").display().to_string()),
        |e| apply(e, |s| s.knowledge_dir = e.base.display().to_string()),
    ),
    ("другая папка в окне поиска", |e| pick(e, "picked"), |e| pick(e, "my-base")),
    ("другой логин", |e| apply(e, |s| s.login = "other".into()), |e| apply(e, |s| s.login = "me".into())),
    ("другой сервер", |e| apply(e, |s| s.base_url = "http://other.example.invalid/".into()), |e| apply(e, |s| s.base_url = e.url.clone())),
    ("свой режим", |e| apply(e, |s| s.use_intraservice = false), |e| apply(e, |s| s.use_intraservice = true)),
    // отправка в GitHub осталась включена: заходы идут, а открытых не читают
    ("открытые не пишутся", |e| apply(e, |s| s.knowledge_open_tickets = false), |e| apply(e, |s| s.knowledge_open_tickets = true)),
    ("автообновление выключено", |e| apply(e, |s| s.auto_sync_minutes = 0), |e| apply(e, |s| s.auto_sync_minutes = 15)),
];

fn a_mark_nobody_will_refresh_is_forgotten_at_once(jobs: &Jobs) {
    let mut out = Vec::new();
    for (i, (what, change, back)) in CHANGES.into_iter().enumerate() {
        let e = board_with(&format!("sb-forget-{i}"), jobs, &[(901, Some(12))], json!({"KnowledgeGitPush": true}));
        pass(&e);
        check(&e, &format!("перед «{what}»"), &[(901, Some(12))]);
        change(&e);
        note(&mut out, &e, &format!("{what}: сразу"), &[(901, None)]);
        back(&e);
        note(&mut out, &e, &format!("{what}, вернули как было: до нового захода"), &[(901, None)]);
        pass(&e);
        note(&mut out, &e, &format!("{what}, вернули: новый заход"), &[(901, Some(12))]);
    }
    none_of(out);
}

fn a_new_base_folder_gets_marks_from_its_own_pass(jobs: &Jobs) {
    let e = board("sb-other-base", jobs, &[(901, Some(12))]);
    pass(&e);
    check(&e, "прежняя папка", &[(901, Some(12))]);
    talk(&e, 901, &[mine(901, 12), said(ME, 6, "Напоминаю")]);
    apply(&e, |s| s.knowledge_dir = e.dir.join("other").display().to_string());
    check(&e, "другая папка", &[(901, None)]);
    pass(&e);
    check(&e, "заход в неё", &[(901, Some(6))]);
}

/// Итог захода, начатого до перемены, приходит после неё.
fn an_answer_from_before_the_change_is_not_taken(jobs: &Jobs) {
    let mut out = Vec::new();
    for (i, (what, change, back)) in CHANGES.into_iter().enumerate() {
        let e = board_with(&format!("sb-late-{i}"), jobs, &[(901, Some(12))], json!({"KnowledgeGitPush": true}));
        unheard(&e);
        hear(&e);
        check(&e, &format!("перед «{what}»: такой же итог, пришедший без перемен"), &[(901, Some(12))]);
        unheard(&e);
        change(&e);
        hear(&e);
        note(&mut out, &e, &format!("{what}: итог прежнего захода"), &[(901, None)]);
        back(&e);
        pass(&e);
        unheard(&e);
        change(&e);
        back(&e);
        hear(&e);
        note(&mut out, &e, &format!("{what} и обратно: итог прежнего захода"), &[(901, None)]);
    }
    none_of(out);
}

fn an_export_from_the_search_window_forgets_only_with_another_folder(jobs: &Jobs) {
    let e = board("sb-finder", jobs, &[(901, Some(12))]);
    *e.world.rows.lock().unwrap() = vec![world::row(905)];
    pass(&e);
    check(&e, "первый заход", &[(901, Some(12))]);
    e.app.window.invoke_open_search();
    e.find("");
    e.app.finder.invoke_toggle_all();
    let other = e.dir.join("other");
    let export = |into: &std::path::Path| {
        e.app.finder.set_folder(into.display().to_string().into());
        e.app.finder.invoke_export_selected();
        e.wait("заявка 905 выгружена из окна поиска", || {
            !e.app.finder.get_working()
                && in_folder(&into.join("tickets"), "905 ")
                && e.settings()["KnowledgeDir"] == json!(into.display().to_string())
        });
        hear(&e);
    };
    export(&e.base);
    check(&e, "выгрузили в ту же папку", &[(901, Some(12))]);
    export(&other);
    check(&e, "выгрузили в другую", &[(901, None)]);
    pass(&e);
    check(&e, "заход в другую папку", &[(901, Some(12))]);
}

/// В папке (по месяцам) есть файл, чьё имя начинается так.
fn in_folder(tickets: &std::path::Path, start: &str) -> bool {
    let list = |dir: &std::path::Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path()).collect::<Vec<_>>();
    list(tickets).iter().flat_map(|month| list(month)).any(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(start)))
}

fn unrelated_settings_keep_the_marks(jobs: &Jobs) {
    let e = board("sb-unrelated", jobs, &[(901, Some(12))]);
    pass(&e);
    check(&e, "первый заход", &[(901, Some(12))]);
    let changes: [Act; 9] = [
        ("лимит", |e| apply(e, |s| s.wip_limit = 7)),
        ("клавиша", |e| apply(e, |s| s.hotkey = "Ctrl+Alt+T".into())),
        ("просрочка", |e| apply(e, |s| s.overdue_days = 9)),
        ("автообновление реже", |e| apply(e, |s| s.auto_sync_minutes = 30)),
        ("выгрузка закрытых включена", |e| apply(e, |s| s.auto_export_closed = true)),
        ("выгрузка закрытых выключена", |e| apply(e, |s| s.auto_export_closed = false)),
        ("отправка в GitHub включена", |e| apply(e, |s| s.knowledge_git_push = true)),
        ("отправка в GitHub выключена", |e| apply(e, |s| s.knowledge_git_push = false)),
        ("та же папка с косой на конце", |e| apply(e, |s| s.knowledge_dir = format!("{}/", e.base.display()))),
    ];
    let mut out = Vec::new();
    for (what, change) in changes {
        change(&e);
        note(&mut out, &e, what, &[(901, Some(12))]);
    }
    none_of(out);
}

fn a_pass_that_outlived_unrelated_settings_brings_its_marks(jobs: &Jobs) {
    let e = board("sb-unrelated-late", jobs, &[(901, Some(12)), (902, Some(7))]);
    stuck_on(&e, 902);
    apply(&e, |s| s.wip_limit = 7);
    check(&e, "заход ещё идёт", &[(901, None), (902, None)]);
    release(&e);
    landed(&e);
    check(&e, "заход кончился", &[(901, Some(12)), (902, Some(7))]);
}

// ---------- 5. карточки удалили и добавили посреди захода ----------
// номера — от четырёх цифр: короче быстрое добавление за номер заявки не считает

fn cards_deleted_and_added_during_a_pass_dont_mix_the_marks_up(jobs: &Jobs) {
    let e = board("sb-deleted", jobs, &[(9001, Some(12)), (9002, Some(7)), (9003, None), (9005, None)]);
    e.world.cards.lock().unwrap().push(world::row(9004));
    whisper(&e, 9004, &[mine(9004, 12)]);
    stuck_on(&e, 9005);
    delete(&e, 9001);
    add(&e, 9004);
    release(&e);
    landed(&e);
    e.wait("добавленная карточка прочитана", || !e.app.window.get_syncing());
    // о 9004 заход не знал: её добавили после того, как он начался
    check(&e, "заход кончился", &[(9002, Some(7)), (9003, MINE), (9004, None), (9005, MINE)]);
    pass(&e);
    check(&e, "следующий заход", &[(9002, Some(7)), (9003, MINE), (9004, Some(12)), (9005, MINE)]);
}

/// Своего способа сменить карточке номер у программы нет; другая карточка с тем же номером — есть.
fn the_mark_belongs_to_the_number_not_to_the_card(jobs: &Jobs) {
    let e = board("sb-number", jobs, &[(9001, Some(12)), (9002, None)]);
    pass(&e);
    check(&e, "первый заход", &[(9001, Some(12)), (9002, MINE)]);
    delete(&e, 9001);
    check(&e, "соседняя карточка", &[(9002, MINE)]);
    add(&e, 9001);
    e.wait("добавленная карточка прочитана", || !e.app.window.get_syncing());
    check(&e, "заявку вернули новой карточкой", &[(9001, Some(12)), (9002, MINE)]);
}

// ---------- 6. дни — когда рисуем ----------

fn the_days_go_on_without_a_pass(jobs: &Jobs) {
    let e = board("sb-days", jobs, &[(901, Some(12)), (902, Some(4))]);
    pass(&e);
    check(&e, "сегодня", &[(901, Some(12)), (902, Some(4))]);
    let before = e.paths().len();
    let today = ticketboard::clock::now().date_naive();
    let gone = (today - t0()).num_days();
    let mut out = Vec::new();
    for later in [1, 3] {
        e.app.tick_at(noon(today + Days::new(later as u64)));
        for (n, days) in [(901, 12), (902, 4)] {
            let (got, want) = (mark(&e, n), format!("молчат {} д", days + gone + later));
            if got != want {
                out.push(format!("через {later} дн., #{n}: «{got}» вместо «{want}»"));
            }
        }
    }
    none_of(out);
    e.fence();
    assert_eq!(e.paths()[before..], [] as [String; 0], "сервер для этого не нужен");
}

// ---------- обход молчащих (1.22.0) ----------

fn next_button(e: &Env) -> i32 {
    slint::platform::update_timers_and_animations();
    e.app.window.get_next_silent()
}

fn selected(e: &Env) -> String {
    e.app.window.get_selected_key().to_string()
}

fn the_walk_goes_through_the_silent_ones(jobs: &Jobs) {
    let e = board("sb-walk", jobs, &[(901, Some(6)), (902, Some(12)), (903, Some(1)), (904, Some(9))]);
    select(&e, 901);
    assert_eq!(next_button(&e), 0, "до захода никто не молчит");
    pass(&e);
    let before = e.paths().len();
    assert_eq!(next_button(&e), 2, "заход узнал о молчащих — кнопка сразу");
    select(&e, 903);
    assert_eq!(next_button(&e), 0, "эта не молчит: обход начинают с молчащей");
    select(&e, 901);
    e.app.window.set_panel_open(false);
    e.app.window.invoke_go_next_silent();
    assert_eq!(selected(&e), card_key(902), "первая — та, что молчит дольше");
    assert!(e.app.window.get_panel_open(), "и карточка на виду");
    assert_eq!(next_button(&e), 1);
    e.app.window.invoke_go_next_silent();
    assert_eq!(selected(&e), card_key(904));
    assert_eq!(next_button(&e), 0, "остальных уже посмотрели");
    e.app.window.invoke_go_next_silent();
    assert_eq!(selected(&e), card_key(904), "нажатие, что опередило перерисовку, никуда не ведёт");
    // обход — это только показ: сервер ни при чём, доска не правлена
    e.fence();
    assert_eq!(e.paths()[before..], [] as [String; 0]);
    check(&e, "отметки те же", &[(901, Some(6)), (902, Some(12)), (903, Some(1)), (904, Some(9))]);
}

/// Отобрали часть доски — обход только по ней; настройки, что забывают узнанное, пройденных не возвращают.
fn the_walk_keeps_to_what_is_shown(jobs: &Jobs) {
    let e = board("sb-walk-filter", jobs, &[(901, Some(6)), (902, Some(12)), (904, Some(9))]);
    pass(&e);
    select(&e, 901);
    assert_eq!(next_button(&e), 2, "проверка сама");
    e.app.window.invoke_filter_text("904".into());
    assert_eq!(next_button(&e), 1, "видна одна — и число сразу другое");
    e.app.window.invoke_filter_text("нет таких".into());
    assert_eq!(next_button(&e), 0);
    e.app.window.invoke_filter_text("904".into());
    e.app.window.invoke_go_next_silent();
    assert_eq!(selected(&e), card_key(904));
    e.app.window.invoke_filter_text("".into());
    assert_eq!(next_button(&e), 1, "901 уже прошли, осталась 902");
    let (_, forget, back) = CHANGES[2];
    forget(&e);
    assert_eq!(next_button(&e), 0, "другой логин: кто молчит, уже не известно");
    back(&e);
    pass(&e);
    assert_eq!(next_button(&e), 1, "узнали снова — а пройденные остались пройденными");
}

// ---------- 7. доска только для чтения ----------

fn a_read_only_board_shows_nothing_and_asks_nothing(jobs: &Jobs) {
    let mut e = board("sb-readonly", jobs, &[(901, Some(12))]);
    pass(&e);
    check(&e, "проверка сама: своя доска", &[(901, Some(12))]);
    reopen(&mut e, false);
    e.app.use_panel_pause(Duration::from_secs(3600));
    let before = e.paths().len();
    check(&e, "только для чтения", &[(901, None)]);
    assert!(!e.app.auto_export_now(), "заход не начинается");
    e.app.auto_tick();
    assert!(!e.app.auto_sync_running(), "и по таймеру");
    landed(&e);
    e.app.tick_at(noon(ticketboard::clock::now().date_naive() + Days::new(1)));
    assert_eq!(mark(&e, 901), "", "и назавтра");
    e.fence();
    assert_eq!(e.paths()[before..], [] as [String; 0], "ни одного запроса");
}

// ---------- 8. переписка, которую окно видело позже файла: отметка меняется сразу (1.17.0, решение 9) ----------

const NEWS: &str = "Не помогло";

/// Заявитель вчера ответил; в файле этого нет.
fn answered(e: &Env, n: i32) {
    whisper(e, n, &[mine(n, 12), said(REQUESTER, 1, NEWS)]);
}

/// Доска, где 901 и 902 с отметками; новое слово в 901 окно видит на пути `path` — отметка сразу `after`, у соседней — прежняя.
fn seen_on(name: &str, jobs: &Jobs, after: Option<i64>, path: fn(&Env)) {
    let e = board(name, jobs, &[(901, Some(12)), (902, Some(12))]);
    e.app.auto_sync_now(); // первая встреча автообновления с карточками: переписку оно читает со второй
    landed(&e);
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12)), (902, Some(12))]);
    let passes = e.count("/api/task/902?");
    path(&e);
    check(&e, "новое слово окно видело", &[(901, after), (902, Some(12))]);
    assert!(!e.app.auto_export_running() && e.count("/api/task/902?") <= passes + 1, "проверка сама: заход выгрузки для этого не нужен");
}

fn an_answer_seen_in_the_panel_makes_it_my_turn(jobs: &Jobs) {
    seen_on("sb-panel", jobs, MINE, |e| {
        answered(e, 901);
        read(e, 901, NEWS);
    });
}

fn an_answer_seen_by_refresh_conversation_makes_it_my_turn(jobs: &Jobs) {
    seen_on("sb-comments", jobs, MINE, |e| {
        read(e, 901, "");
        check(e, "открыли — новостей нет", &[(901, Some(12)), (902, Some(12))]);
        answered(e, 901);
        e.app.window.invoke_refresh_comments();
        heard(e, 901, NEWS);
    });
}

/// Ответ пришёл, когда выбрана уже другая карточка: «прочитано» не ставится, поля не меняются — менять на карточке, кроме отметки, нечего.
fn an_answer_that_came_after_another_card_was_chosen_makes_it_my_turn(jobs: &Jobs) {
    seen_on("sb-left", jobs, MINE, |e| {
        read(e, 901, "");
        check(e, "открыли — новостей нет", &[(901, Some(12)), (902, Some(12))]);
        answered(e, 901);
        let path = "/api/tasklifetime?taskid=901";
        let before = e.count(path);
        e.world.holds.lock().unwrap().push(path.into());
        e.app.window.invoke_refresh_comments();
        e.wait("«Обновить переписку» спросило сервер", || e.count(path) > before);
        e.app.use_panel_pause(Duration::from_secs(3600));
        select(e, 902);
        check(e, "ответа ещё нет", &[(901, Some(12)), (902, Some(12))]);
        release(e);
        e.wait("переписка 901 пришла — ход мой", || wrong(e, &[(901, MINE)]).is_empty());
    });
}

fn an_answer_seen_by_the_card_refresh_makes_it_my_turn(jobs: &Jobs) {
    seen_on("sb-sync", jobs, MINE, |e| {
        read(e, 901, "");
        check(e, "открыли — новостей нет", &[(901, Some(12)), (902, Some(12))]);
        answered(e, 901);
        e.app.window.invoke_sync();
        heard(e, 901, NEWS);
    });
}

fn an_answer_seen_by_f5_makes_it_my_turn(jobs: &Jobs) {
    seen_on("sb-f5", jobs, MINE, |e| {
        read(e, 901, "");
        check(e, "открыли — новостей нет", &[(901, Some(12)), (902, Some(12))]);
        answered(e, 901);
        e.app.window.invoke_refresh_all();
        heard(e, 901, NEWS);
    });
}

fn an_answer_seen_by_auto_sync_makes_it_my_turn(jobs: &Jobs) {
    seen_on("sb-auto", jobs, MINE, |e| {
        answered(e, 901);
        touch(e, 901);
        assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
        landed(e);
        assert_eq!(
            e.count("/api/tasklifetime?taskid=901"),
            2,
            "проверка сама: переписку прочли выгрузка и автообновление: {:?}",
            e.paths()
        );
    });
}

/// Моё напоминание непрочитанных не прибавляет — на карточке меняется одна отметка: молчат уже не двенадцать дней, а день.
fn my_own_word_seen_by_auto_sync_takes_the_mark_away(jobs: &Jobs) {
    seen_on("sb-auto-mine", jobs, Some(1), |e| {
        talk(e, 901, &[mine(901, 12), said(ME, 1, "Напоминаю")]);
        assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
        landed(e);
    });
}

/// Одно и то же слово окно видит с секундами, а файл хранит до минуты — и так на каждом тике таймера.
fn a_tick_that_reads_the_conversation_and_writes_the_file_keeps_the_mark(jobs: &Jobs) {
    let e = board("sb-tick", jobs, &[(901, Some(12)), (902, Some(12))]);
    e.app.auto_tick();
    landed(&e);
    check(&e, "первый тик", &[(901, Some(12)), (902, Some(12))]);
    talk(&e, 901, &[mine(901, 12), said(ME, 6, "Напоминаю")]);
    talk(&e, 902, &[mine(902, 12), said(REQUESTER, 1, NEWS)]);
    e.app.auto_tick();
    landed(&e);
    check(&e, "второй тик: я напомнил, во второй ответили", &[(901, Some(6)), (902, MINE)]);
}

/// Второй исполнитель заявки 904 — и только её.
fn second_executor(e: &Env) {
    e.world.fields.lock().unwrap().insert(904, json!({"Executors": format!("{ME}, {EXECUTOR}"), "ExecutorIds": "7,9"}));
}

/// Что пришло после моего слова, как это назвать и что на карточке после.
type Case = (&'static str, Vec<Value>, &'static str);

/// Открыть по очереди все заявки, чья переписка — `cases`, и сверить отметки: сразу и после захода по прежним файлам.
fn after_reading(name: &str, jobs: &Jobs, cases: Vec<Case>) {
    let numbers: Vec<i32> = (0..cases.len() as i32).map(|i| 901 + i).collect();
    let e = board(name, jobs, &numbers.iter().map(|&n| (n, Some(12))).collect::<Vec<_>>());
    second_executor(&e);
    pass(&e);
    check(&e, "проверка сама: заход", &numbers.iter().map(|&n| (n, Some(12))).collect::<Vec<_>>());
    let mut out = Vec::new();
    for (&n, (_, more, _)) in numbers.iter().zip(&cases) {
        let mut events = vec![mine(n, 12)];
        events.extend(more.iter().cloned());
        whisper(&e, n, &events);
        read(&e, n, "");
    }
    let gone = (ticketboard::clock::now().date_naive() - t0()).num_days(); // прогон через полночь: молчат на день дольше
    for when in ["сразу", "после захода"] {
        for (&n, (what, _, want)) in numbers.iter().zip(&cases) {
            let want = [6, 12].iter().fold(want.to_string(), |w, d| w.replace(&format!("{d} д"), &format!("{} д", d + gone)));
            let got = mark(&e, n);
            if got != want {
                out.push(format!("{what}, {when} — #{n}: «{got}» вместо «{want}»"));
            }
        }
        pass(&e);
    }
    none_of(out);
}

/// Кто написал, тот и решает — сразу: в файле этого слова ещё нет.
fn any_newer_public_word_of_a_person_decides_at_once(jobs: &Jobs) {
    let news = || said(REQUESTER, 1, NEWS);
    let cases = vec![
        ("заявитель", vec![news()], "ваш ход"),
        ("участник", vec![said(COLLEAGUE, 1, "Посмотрю")], "пишет: Кузнецова О."),
        ("не исполнитель этой заявки", vec![said(EXECUTOR, 1, "Забрал")], "пишет: Сидоров С."),
        // заявка 904: он в ней исполнитель (`second_executor`)
        ("исполнитель", vec![said(EXECUTOR, 1, "Забрал")], ""),
        ("я сам, вчера", vec![said(ME, 1, "Напоминаю")], ""),
        ("я сам, шесть дней назад", vec![said(ME, 6, "Напоминаю")], "молчат 6 д"),
        ("заявитель, и я ответил", vec![said(REQUESTER, 2, NEWS), said(ME, 1, "Проверьте")], ""),
        ("сервер не сказал, открытая ли запись", vec![without(news(), "IsPublic")], "ваш ход"),
        (
            "о согласовании пишет человек, не тот, кто согласовал",
            vec![said(COLLEAGUE, 1, "Пользователь Петров Пётр согласовал заявку.")],
            "пишет: Кузнецова О.",
        ),
        (
            "после ответа — внутренняя, робот и пустая",
            vec![
                news(),
                with(said(COLLEAGUE, 0, "Между собой"), "IsPublic", json!(false)),
                said(ROBOT, 0, "Эскалирована"),
                said(COLLEAGUE, 0, "  "),
            ],
            "ваш ход",
        ),
        ("минутой позже", vec![said_at(REQUESTER, 12, "10:06:00", NEWS)], "ваш ход"),
    ];
    after_reading("sb-goes", jobs, cases);
}

fn other_records_and_old_words_leave_the_mark(jobs: &Jobs) {
    let cases = vec![
        ("новостей нет", vec![]),
        ("внутренняя", vec![with(said(COLLEAGUE, 1, "Между собой"), "IsPublic", json!(false))]),
        ("пустая", vec![said(REQUESTER, 1, "   ")]),
        ("пустая разметка", vec![said(REQUESTER, 1, "<p>&nbsp;</p>")]),
        ("смена статуса без слов", vec![with(without(said(REQUESTER, 1, ""), "Comments"), "StatusId", json!(31))]),
        ("робот", vec![said(ROBOT, 1, "Эскалирована: до просрочки 2 часа")]),
        ("согласование", vec![said(REQUESTER, 1, &format!("Пользователь {REQUESTER} согласовал заявку."))]),
        ("слово без даты", vec![without(said(REQUESTER, 1, NEWS), "Date")]),
        ("слово до моего", vec![said_at(REQUESTER, 12, "10:04:59", "Не печатает")]),
        ("моё же слово под конец той же минуты", vec![said_at(ME, 12, "10:05:59.9", "И ещё")]),
    ];
    after_reading("sb-stays", jobs, cases.into_iter().map(|(what, more)| (what, more, "молчат 12 д")).collect());
}

/// Файл хранит время по часам самой записи, а не этого компьютера: и сравнивать надо так же.
fn words_are_compared_by_their_own_clock(jobs: &Jobs) {
    let e = board("sb-zone", jobs, &[(901, None), (902, None)]);
    let west = said_at(ME, 12, "10:05:33-05:00", &asked_in(901));
    let east = said_at(ME, 12, "10:05:33+05:00", &asked_in(902));
    whisper(&e, 901, std::slice::from_ref(&west));
    whisper(&e, 902, std::slice::from_ref(&east));
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12)), (902, Some(12))]);
    whisper(&e, 902, &[east, said_at(REQUESTER, 12, "12:00:00+05:00", NEWS)]);
    read(&e, 901, "");
    read(&e, 902, NEWS);
    check(&e, "в 901 новостей нет, в 902 ответили через два часа", &[(901, Some(12)), (902, MINE)]);
}

fn a_pass_over_the_old_file_does_not_take_the_answer_back(jobs: &Jobs) {
    let e = board("sb-old-file", jobs, &[(901, Some(12)), (902, Some(12))]);
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12)), (902, Some(12))]);
    let want = [(901, MINE), (902, Some(12))];
    stuck_on(&e, 902);
    answered(&e, 901);
    read(&e, 901, NEWS);
    check(&e, "ответ прочитан посреди захода", &want);
    release(&e);
    landed(&e);
    check(&e, "заход по старому файлу кончился", &want);
    pass(&e);
    check(&e, "и следующий по нему же", &want);
}

/// Программу открыли заново: переписку прочли раньше, чем первый заход — прежний файл.
fn an_answer_seen_before_the_first_pass_counts_too(jobs: &Jobs) {
    let mut e = board("sb-before", jobs, &[(901, Some(12)), (902, Some(12))]);
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12)), (902, Some(12))]);
    reopen(&mut e, true);
    check(&e, "открыли заново, захода ещё не было", &[(901, None), (902, None)]);
    answered(&e, 901);
    read(&e, 901, NEWS);
    // кто я, ещё не знаем, и файла окно не видело: сказать нечего
    check(&e, "переписку прочли до захода", &[(901, None), (902, None)]);
    pass(&e);
    check(&e, "первый заход", &[(901, MINE), (902, Some(12))]);
}

fn a_pass_over_the_new_file_decides_again(jobs: &Jobs) {
    let e = board("sb-new-file", jobs, &[(901, Some(12)), (902, Some(12))]);
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12)), (902, Some(12))]);
    whisper(&e, 901, &[mine(901, 12), said(ME, 6, "Напоминаю")]);
    answered(&e, 902);
    read(&e, 901, "Напоминаю");
    read(&e, 902, NEWS);
    check(&e, "обе прочитаны", &[(901, Some(6)), (902, MINE)]);
    touch(&e, 901);
    talk(&e, 902, &[mine(902, 12), said(REQUESTER, 1, NEWS), said(ME, 0, "Исправил")]);
    pass(&e);
    check(&e, "в файле 901 — моё напоминание, в 902 я уже ответил", &[(901, Some(6)), (902, Some(0))]);
}

fn words_heard_on_another_server_are_about_another_ticket(jobs: &Jobs) {
    let e = board("sb-other-server", jobs, &[(901, Some(12))]);
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12))]);
    answered(&e, 901);
    read(&e, 901, NEWS);
    check(&e, "ответ прочитан", &[(901, MINE)]);
    e.app.window.invoke_select("".into());
    talk(&e, 901, &[mine(901, 12)]); // у другой учётной записи под этим номером — другая заявка
    apply(&e, |s| s.login = "other".into());
    pass(&e);
    check(&e, "заход под другой учётной записью", &[(901, Some(12))]);
}

fn a_late_conversation_of_the_former_server_is_not_heard(jobs: &Jobs) {
    let e = board("sb-late-words", jobs, &[(901, Some(12))]);
    answered(&e, 901);
    e.world.holds.lock().unwrap().push("/api/tasklifetime".into());
    e.app.use_panel_pause(READING);
    select(&e, 901);
    e.wait("панель спросила переписку", || e.count("/api/tasklifetime") == 1);
    e.app.window.invoke_select("".into());
    apply(&e, |s| s.login = "other".into());
    let before = posted();
    release(&e);
    wait_posted("ответ на прежний запрос", before, 1, Duration::from_secs(6));
    hear(&e);
    talk(&e, 901, &[mine(901, 12)]);
    pass(&e);
    check(&e, "заход под другой учётной записью", &[(901, Some(12))]);
}

/// Страница, прочитанная до ответа, пришла после него: что окно уже слышало, она не отменяет.
fn an_older_page_does_not_take_the_answer_back(jobs: &Jobs) {
    let e = board("sb-older", jobs, &[(901, Some(12))]);
    pass(&e);
    answered(&e, 901);
    read(&e, 901, NEWS);
    check(&e, "проверка сама: ответ прочитан", &[(901, MINE)]);
    whisper(&e, 901, &[mine(901, 12)]);
    e.app.window.invoke_refresh_comments();
    e.wait("в панели страница без ответа", || !conversation_text(&e.app.window).contains(NEWS));
    check(&e, "страница без ответа", &[(901, MINE)]);
}

/// ⟳ и F5 ушли, а настройки сохранили раньше ответа: другая учётная запись — слова не о той заявке, другое поле — о той же.
fn an_answer_that_outlived_the_settings_is_heard_only_from_the_same_account(jobs: &Jobs) {
    type Way = (&'static str, fn(&Env));
    let ways: [Way; 2] = [("⟳", |e| e.app.window.invoke_sync()), ("F5", |e| e.app.window.invoke_refresh_all())];
    let mut out = Vec::new();
    for (i, (what, ask)) in ways.into_iter().enumerate() {
        for other in [true, false] {
            let e = board(&format!("sb-outlived-{i}-{other}"), jobs, &[(901, Some(12))]);
            pass(&e);
            read(&e, 901, "");
            check(&e, "проверка сама: заход, переписка открыта", &[(901, Some(12))]);
            answered(&e, 901);
            let before = e.count("/api/tasklifetime");
            e.world.holds.lock().unwrap().push("/api/tasklifetime".into());
            ask(&e);
            e.wait("переписку спросили", || e.count("/api/tasklifetime") > before);
            if other {
                e.app.window.invoke_select("".into()); // открытую новая учётная запись перечитала бы сама — и услышала бы по праву
            }
            apply(&e, |s| if other { s.login = "other".into() } else { s.wip_limit = 7 });
            let before = posted();
            release(&e);
            if other {
                wait_posted("ответ на прежний запрос", before, 1, Duration::from_secs(6));
                hear(&e);
                talk(&e, 901, &[mine(901, 12)]);
                pass(&e);
                note(&mut out, &e, &format!("{what}: другая учётная запись, её заход"), &[(901, Some(12))]);
            } else {
                heard(&e, 901, NEWS);
                note(&mut out, &e, &format!("{what}: сменили лимит"), &[(901, MINE)]);
            }
        }
    }
    none_of(out);
}

// ---------- 9. новости захода доску не пересоздают ----------

/// Что модель сказала окну: какие строки изменены; добавлено, убрано и «всё заново» — `moved`.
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

/// Доска, которую слушают: сами колонки и карточки каждой.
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

    /// Что сказано с прошлого раза: номера перерисованных карточек и, если тронули больше, — что именно.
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
    let cards = vec![card(901, "InProgress"), card(902, "InProgress"), card(903, "InProgress"), card(904, "Inbox"), card(905, "Waiting")];
    let e = boot("sb-redraw", jobs, Setup { cards, ..Setup::default() });
    [901, 903, 905].iter().for_each(|&n| whisper(&e, n, &[mine(n, 12)]));
    // в этих я ответил вчера: ждать ещё недолго — отметки нет
    [902, 904].iter().for_each(|&n| whisper(&e, n, &[mine(n, 1)]));
    let heard = Heard::of(&e);
    pass(&e);
    assert_eq!(heard.take(), ["#901", "#903", "#905"], "первый заход: только карточки с новой отметкой");
    check(&e, "первый заход", &[(901, Some(12)), (902, Some(1)), (903, Some(12)), (904, Some(1)), (905, Some(12))]);
    heard.take();
    pass(&e);
    assert_eq!(heard.take(), [] as [String; 0], "второй заход без новостей");
    talk(&e, 903, &[mine(903, 12), said(REQUESTER, 1, NEWS)]);
    pass(&e);
    assert_eq!(heard.take(), ["#903"], "третий: ответили в одной");
    check(&e, "третий заход", &[(901, Some(12)), (903, MINE), (905, Some(12))]);
}

/// Пересозданную под мышью карточку уже не понести: нажатие было не на ней.
fn a_card_under_the_mouse_survives_the_end_of_a_pass(jobs: &Jobs) {
    let e = boot("sb-drag", jobs, Setup { cards: vec![card(901, "InProgress"), card(902, "Waiting")], ..Setup::default() });
    e.app.use_panel_pause(Duration::from_secs(3600));
    [901, 902].iter().for_each(|&n| whisper(&e, n, &[mine(n, 12)]));
    let w = e.app.window.window();
    let at = |name: &str, role| look::place(&e.app.window, name, role).centre();
    let press = |(x, y): (f32, f32)| {
        look::move_to(w, x, y);
        look::button(w, x, y, PointerEventButton::Left, true);
    };
    let carry = |(x, y): (f32, f32)| [(10.0, 5.0), (30.0, 10.0)].iter().for_each(|(dx, dy)| look::move_to(w, x + dx, y + dy));
    let drop_at = |(x, y): (f32, f32)| {
        look::move_to(w, x, y);
        look::move_to(w, x, y);
        look::button(w, x, y, PointerEventButton::Left, false);
    };

    let from = at("#901 Заявка 901", Role::ListItem);
    stuck_on(&e, 902);
    press(from);
    release(&e);
    landed(&e);
    check(&e, "заход кончился, кнопка мыши нажата на карточке", &[(901, Some(12)), (902, Some(12))]);
    carry(from);
    drop_at(at("#902 Заявка 902", Role::ListItem));
    assert_eq!((e.column(1).len(), e.column(2).len()), (0, 2), "нажали до конца захода, понесли после — карточка перенесена");
    check(&e, "и отметка с ней", &[(901, Some(12)), (902, Some(12))]);

    talk(&e, 901, &[mine(901, 12), said(REQUESTER, 1, NEWS)]);
    let from = at("#901 Заявка 901", Role::ListItem);
    stuck_on(&e, 902);
    press(from);
    carry(from);
    release(&e);
    landed(&e);
    check(&e, "заход кончился, карточку несут", &[(901, MINE), (902, Some(12))]);
    drop_at(at("В работе", Role::List));
    assert_eq!((e.column(1).len(), e.column(2).len()), (1, 1), "карточка легла туда, куда её несли");
}

// ---------- 10. запросов столько же; доска и настройки не переписаны ----------

/// Запросы после первых `since`, по видам и по порядку букв.
fn asked(e: &Env, since: usize) -> Vec<String> {
    e.fence();
    let kind = |path: &String| {
        let (what, query) = path.split_once('?').unwrap_or((path, ""));
        match (what, query.split('&').find_map(|p| p.strip_prefix("taskid="))) {
            ("/api/tasklifetime", Some(n)) => format!("переписка {n}"),
            ("/api/task", _) => "список".into(),
            ("/api/user", _) => "кто я".into(),
            ("/api/taskstatus", _) => "статусы".into(),
            _ => what.strip_prefix("/api/task/").map_or(path.clone(), |n| format!("заявка {n}")),
        }
    };
    let mut out: Vec<String> = e.paths()[since..].iter().map(kind).collect();
    out.sort();
    out
}

fn a_pass_asks_what_it_asked_before(jobs: &Jobs) {
    let e = board("sb-requests", jobs, &[(901, Some(12)), (902, None)]);
    let since = |e: &Env| e.paths().len();
    let mut from = since(&e);
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12)), (902, MINE)]);
    // автообновления не было: строку каждой заявки заход читает сам, а потом выгружает её — карточка и переписка
    let first = ["заявка 901", "заявка 901", "заявка 902", "заявка 902", "кто я", "переписка 901", "переписка 902"];
    assert_eq!(asked(&e, from), first, "первый заход");
    from = since(&e);
    pass(&e);
    assert_eq!(asked(&e, from), ["заявка 901", "заявка 902"], "второй: файлы свежие");
    from = since(&e);
    e.app.auto_tick();
    landed(&e);
    // автообновление: кто я, статусы, мои открытые, карточки доски, которых среди них нет; выгрузке после него спрашивать нечего
    assert_eq!(asked(&e, from), ["заявка 901", "заявка 902", "кто я", "список", "статусы"], "тик таймера");
    check(&e, "отметки на месте", &[(901, Some(12)), (902, MINE)]);
}

fn a_mark_is_not_an_edit(jobs: &Jobs) {
    let e = board("sb-files", jobs, &[(901, Some(12))]);
    let files = || ["tickets.json", "settings.json"].map(|f| std::fs::read_to_string(e.dir.join(f)).unwrap());
    let before = files();
    pass(&e);
    check(&e, "проверка сама: заход", &[(901, Some(12))]);
    assert!(!e.app.dirty(), "записывать нечего");
    e.app.save_now();
    assert_eq!(files(), before, "ни доска, ни настройки не переписаны");
}

#[test]
fn silent_board() {
    run(&[
        ("1: чьё слово и сколько дней", the_mark_says_how_long_they_are_silent_after_us),
        ("1: другой порог", another_threshold_changes_the_marks_without_a_pass),
        ("1: правки и отбор", the_mark_stays_through_edits_and_filters),
        ("2: «Готово» и без номера", a_done_card_and_a_card_without_a_number_have_no_mark),
        ("2: в «Готово» посреди захода", a_card_moved_to_done_during_a_pass_has_no_mark),
        ("3: заявка не прочитана", a_ticket_the_pass_could_not_read_keeps_its_mark),
        ("3: прочитаны не все", the_tickets_that_were_read_change_next_to_one_that_was_not),
        ("3: заход остановлен", a_stopped_pass_keeps_the_marks),
        ("3: прочитана снова", a_ticket_read_again_replaces_what_was_known),
        ("4: забыто сразу", a_mark_nobody_will_refresh_is_forgotten_at_once),
        ("4: новая папка", a_new_base_folder_gets_marks_from_its_own_pass),
        ("4: поздний итог", an_answer_from_before_the_change_is_not_taken),
        ("4: выгрузка из окна поиска", an_export_from_the_search_window_forgets_only_with_another_folder),
        ("4: прочие настройки", unrelated_settings_keep_the_marks),
        ("4: прочие настройки посреди захода", a_pass_that_outlived_unrelated_settings_brings_its_marks),
        ("5: удалили и добавили посреди захода", cards_deleted_and_added_during_a_pass_dont_mix_the_marks_up),
        ("5: отметка — номера, не карточки", the_mark_belongs_to_the_number_not_to_the_card),
        ("6: дни идут без захода", the_days_go_on_without_a_pass),
        ("7: только для чтения", a_read_only_board_shows_nothing_and_asks_nothing),
        ("8: ответ виден в панели", an_answer_seen_in_the_panel_makes_it_my_turn),
        ("8: ответ виден по «Обновить переписку»", an_answer_seen_by_refresh_conversation_makes_it_my_turn),
        ("8: ответ пришёл, когда выбрана другая", an_answer_that_came_after_another_card_was_chosen_makes_it_my_turn),
        ("8: ответ виден по ⟳", an_answer_seen_by_the_card_refresh_makes_it_my_turn),
        ("8: ответ виден по F5", an_answer_seen_by_f5_makes_it_my_turn),
        ("8: ответ видит автообновление", an_answer_seen_by_auto_sync_makes_it_my_turn),
        ("8: автообновление видит моё слово", my_own_word_seen_by_auto_sync_takes_the_mark_away),
        ("8: тик читает и переписку, и файл", a_tick_that_reads_the_conversation_and_writes_the_file_keeps_the_mark),
        ("8: чьё слово что решает", any_newer_public_word_of_a_person_decides_at_once),
        ("8: что не решает", other_records_and_old_words_leave_the_mark),
        ("8: часы самой записи", words_are_compared_by_their_own_clock),
        ("8: заход по старому файлу", a_pass_over_the_old_file_does_not_take_the_answer_back),
        ("8: переписка раньше первого захода", an_answer_seen_before_the_first_pass_counts_too),
        ("8: заход по новому файлу", a_pass_over_the_new_file_decides_again),
        ("8: слова с другого сервера", words_heard_on_another_server_are_about_another_ticket),
        ("8: поздняя переписка прежнего сервера", a_late_conversation_of_the_former_server_is_not_heard),
        ("8: страница старше услышанного", an_older_page_does_not_take_the_answer_back),
        ("8: ответ пережил сохранение настроек", an_answer_that_outlived_the_settings_is_heard_only_from_the_same_account),
        ("обход молчащих", the_walk_goes_through_the_silent_ones),
        ("обход: только видимые", the_walk_keeps_to_what_is_shown),
        ("9: перерисованы только изменившиеся", a_pass_redraws_only_the_cards_whose_mark_changed),
        ("9: карточка под курсором", a_card_under_the_mouse_survives_the_end_of_a_pass),
        ("10: запросов столько же", a_pass_asks_what_it_asked_before),
        ("10: отметка — не правка", a_mark_is_not_an_edit),
    ]);
}
