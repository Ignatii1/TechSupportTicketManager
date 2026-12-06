//! Окно поиска: строки списка обновляются на месте (карточка R-5). Щелчок, Ctrl, Shift, Ctrl+Shift и «+ На доску» не
//! создают модель строк заново (до тысячи строк без виртуализации), «Показать ещё» дописывает страницу, новый поиск и смена
//! клиента — новая модель. Тождество модели — `ModelRc ==` у Slint: это сравнение указателей на сами данные, а не по
//! содержимому; пустую модель с пустой не сравниваем (`None == None` у `ModelRc` истинно), поэтому всюду сначала «строк > 0».
//! Ожидаемые строки — из правила выбора (щелчок / Ctrl / Shift от прежней / Ctrl+Shift в добавок), не из кода окна.
//! Платформа Slint ставится один раз на процесс — проверка одна, сценарии под `catch_unwind`.

mod common;

use common::window::{Jobs, pump_until};
// ponytail: слушатель модели Slint отдаёт только через свой скрытый `private_unstable_api` (без новой зависимости и
// без привязки к версии); обновили Slint и путь пропал — проверка не соберётся и скажет об этом сразу
use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerContainer};
use slint::{Model, ModelRc};
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::time::Duration;
use ticketboard::FoundRow;
use ticketboard::app::App;
use ticketboard::intraservice::Client;

/// Заявка 3 уже на доске — её строка приглушена.
const BOARD: &str = r#"[{"Id":"8f0b6f3e-0000-4000-8000-000000000001","Title":"Уже здесь","Status":"Inbox","IntraserviceId":3}]"#;

fn tasks(ids: impl Iterator<Item = i32>, count: i32) -> common::Reply {
    let rows: Vec<String> = ids.map(|id| format!(r#"{{"Id":{id},"Name":"Заявка {id}","StatusId":28}}"#)).collect();
    common::Reply::json(&format!(
        r#"{{"Tasks":[{}],"Statuses":[{{"Id":28,"Name":"Закрыта"}}],"Paginator":{{"Count":{count},"Page":1,"PageCount":1}}}}"#,
        rows.join(",")
    ))
}

/// Что модель строк сказала окну: какие строки изменены, добавлены, убраны и сколько раз «всё заново».
#[derive(Default)]
struct Log {
    changed: RefCell<Vec<usize>>,
    added: RefCell<Vec<usize>>,
    removed: Cell<usize>,
    resets: Cell<usize>,
}

impl ModelChangeListener for Log {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.changed.borrow_mut().push(row);
    }
    fn row_added(self: Pin<&Self>, index: usize, count: usize) {
        self.added.borrow_mut().extend(index..index + count);
    }
    fn row_removed(self: Pin<&Self>, _index: usize, count: usize) {
        self.removed.set(self.removed.get() + count);
    }
    fn reset(self: Pin<&Self>) {
        self.resets.set(self.resets.get() + 1);
    }
}

/// Слушатель на модели строк; пока он жив, всё сказанное моделью — в его журнале.
fn listen(m: &ModelRc<FoundRow>) -> Pin<Box<ModelChangeListenerContainer<Log>>> {
    let log = Box::pin(ModelChangeListenerContainer::<Log>::default());
    m.model_tracker().attach_peer(Pin::as_ref(&log).model_peer());
    log
}

impl Log {
    /// Сказанное с прошлого раза: (изменённые по порядку, добавленные, убрано, сбросов); журнал очищается.
    fn take(&self) -> (Vec<usize>, Vec<usize>, usize, usize) {
        (self.changed.take(), self.added.take(), self.removed.take(), self.resets.take())
    }
}

/// Строки, чей вид (номер, выбрана, приглушена) стал другим.
fn differing(a: &[(i32, bool, bool)], b: &[(i32, bool, bool)]) -> Vec<usize> {
    (0..a.len()).filter(|&i| a[i] != b[i]).collect()
}

/// Сценарий 5: что сказано модели: щелчок правит ровно те строки, чей вид сменился, «+ На доску» — только добавленную, «Показать ещё» —
/// только дописывает; «всё заново» (reset) не звучит нигде, а старые строки не трогаются. (Та же `ModelRc` с `set_vec` на каждый
/// щелчок прошла бы проверки тождества, но сбросила бы список у человека — прокрутку и выбор.)
fn rows_say_only_what_changed(jobs: &Jobs) {
    let (app, _url, dir) = open("said");
    search(&app, jobs, "один", 5);
    let log = listen(&model(&app));
    for (what, i, ctrl, shift) in
        [("щелчок", 1, false, false), ("Ctrl", 3, true, false), ("Ctrl по выбранной", 1, true, false), ("Shift", 4, false, true)]
    {
        let before = shown(&app);
        app.finder.invoke_pick(i, ctrl, shift);
        let mut said = log.take();
        said.0.sort();
        assert_eq!(said, (differing(&before, &shown(&app)), vec![], 0, 0), "{what}: только строки, чей вид сменился, и никакого reset");
    }
    let before = shown(&app);
    app.finder.invoke_add(0);
    let mut said = log.take();
    said.0.sort();
    assert_eq!(said, (differing(&before, &shown(&app)), vec![], 0, 0), "«+ На доску»");
    assert_eq!(differing(&before, &shown(&app)), vec![0], "проверка сама: приглушена одна добавленная строка");
    app.finder.invoke_add(2); // заявка 3 уже на доске
    assert_eq!(log.take(), (vec![], vec![], 0, 0), "уже на доске — модель молчит");
    let _ = std::fs::remove_dir_all(dir);
}

/// Сценарий 6: «Показать ещё» говорит модели только о новых строках.
fn more_says_only_new_rows(jobs: &Jobs) {
    let (app, _url, dir) = open("said-more");
    search(&app, jobs, "много", 50);
    app.finder.invoke_pick(4, false, false);
    app.finder.invoke_pick(6, true, false);
    let log = listen(&model(&app));
    app.finder.invoke_more();
    pump_until(jobs, || app.finder.get_rows().row_count() == 100 && !app.finder.get_busy());
    let mut said = log.take();
    said.1.sort();
    assert_eq!(said, (vec![], (50..100).collect::<Vec<_>>(), 0, 0), "«Показать ещё»: только новые строки, старые не тронуты, без reset");
    let _ = std::fs::remove_dir_all(dir);
}

type Scenario<'a> = (&'a str, fn(&Jobs));

fn server() -> String {
    let (url, _) = common::route(move |p| match p {
        "/api/user?getcurrentuserinfo=true" => common::Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#),
        "/api/taskstatus" => common::Reply::json(r#"[{"Id":28,"Name":"Закрыта","IsFinal":true}]"#),
        p if p.starts_with("/api/tasktype?") => common::Reply::json(r#"{"TaskTypeList":{"TaskTypes":[]}}"#),
        p if p.starts_with("/api/filter?") => common::Reply::json("[]"),
        p if p.starts_with("/api/task?") && p.contains("search=%D0%BC%D0%BD%D0%BE%D0%B3%D0%BE&") && p.ends_with("&page=1") => {
            tasks(1..51, 120)
        }
        p if p.starts_with("/api/task?") && p.contains("search=%D0%BC%D0%BD%D0%BE%D0%B3%D0%BE&") && p.ends_with("&page=2") => {
            tasks(51..101, 120)
        }
        p if p.starts_with("/api/task?") && p.contains("search=%D0%B4%D1%80%D1%83%D0%B3%D0%BE%D0%B5&") => tasks(10..13, 3),
        p if p.starts_with("/api/task?") => tasks(1..6, 5),
        _ => common::Reply::new(404, "text/plain", "мимо"),
    });
    url
}

fn open(name: &str) -> (App, String, std::path::PathBuf) {
    let url = server();
    let dir = std::env::temp_dir().join(format!("tb-rs-finder-rows-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), BOARD).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"WipLimit": 0, "IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#),
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    (app, url, dir)
}

/// Что видит человек в строках: номер, выбрана ли, приглушена ли.
fn shown(app: &App) -> Vec<(i32, bool, bool)> {
    app.finder.get_rows().iter().map(|r: FoundRow| (r.id, r.picked, r.on_board)).collect()
}

fn model(app: &App) -> ModelRc<FoundRow> {
    app.finder.get_rows()
}

/// Ожидаемые строки: номера `1..=n`, выбраны `picked` (индексы), на доске — заявка 3 и добавленные `added`.
fn want(n: i32, picked: &[usize], added: &[i32]) -> Vec<(i32, bool, bool)> {
    (1..=n).map(|id| (id, picked.contains(&(id as usize - 1)), id == 3 || added.contains(&id))).collect()
}

fn search(app: &App, jobs: &Jobs, words: &str, n: usize) {
    app.finder.set_words(words.into());
    app.finder.invoke_search();
    pump_until(jobs, || !app.finder.get_busy() && app.finder.get_rows().row_count() == n);
}

#[track_caller]
fn same(app: &App, before: &ModelRc<FoundRow>, what: &str) {
    assert!(before.row_count() > 0, "проверка тождества не имеет смысла на пустой модели");
    assert!(*before == model(app), "{what}: модель строк создана заново, а должна обновляться на месте");
}

/// 1. Щелчок, Ctrl, Shift, Ctrl+Shift: модель та же, строки — как по правилу выбора.
fn clicks_keep_the_model(jobs: &Jobs) {
    let (app, _url, dir) = open("clicks");
    search(&app, jobs, "один", 5);
    let m = model(&app);
    assert_eq!(shown(&app), want(5, &[], &[]), "до щелчков: не выбрано, заявка 3 на доске");
    app.finder.invoke_pick(1, false, false);
    same(&app, &m, "щелчок");
    assert_eq!(shown(&app), want(5, &[1], &[]), "щелчок — выбрана одна");
    app.finder.invoke_pick(3, true, false);
    same(&app, &m, "Ctrl");
    assert_eq!(shown(&app), want(5, &[1, 3], &[]), "Ctrl — добавлена");
    app.finder.invoke_pick(1, true, false);
    same(&app, &m, "Ctrl по выбранной");
    assert_eq!(shown(&app), want(5, &[3], &[]), "Ctrl по выбранной — снята");
    app.finder.invoke_pick(1, false, true);
    same(&app, &m, "Shift");
    assert_eq!(shown(&app), want(5, &[1], &[]), "Shift от якоря (строка 1, последний Ctrl) — одна строка 1");
    app.finder.invoke_pick(3, false, true);
    assert_eq!(shown(&app), want(5, &[1, 2, 3], &[]), "Shift — подряд 1..=3 вместо выбранного");
    app.finder.invoke_pick(4, false, false);
    app.finder.invoke_pick(0, true, true);
    same(&app, &m, "Ctrl+Shift");
    assert_eq!(shown(&app), want(5, &[0, 1, 2, 3, 4], &[]), "Ctrl+Shift — диапазон 0..=4 в добавок к 4");
    app.finder.invoke_pick(2, false, false);
    app.finder.invoke_pick(0, true, true);
    assert_eq!(shown(&app), want(5, &[0, 1, 2], &[]), "Ctrl+Shift от якоря 2: 0..=2 к выбранной 2");
    same(&app, &m, "после всех щелчков");
    let _ = std::fs::remove_dir_all(dir);
}

/// 2. «+ На доску»: модель та же, строка приглушена, выбор не тронут, уже добавленная — без повторного добавления.
fn add_keeps_the_model(jobs: &Jobs) {
    let (app, _url, dir) = open("add");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(1, false, false);
    let m = model(&app);
    app.finder.invoke_add(0);
    same(&app, &m, "«+ На доску»");
    assert_eq!(shown(&app), want(5, &[1], &[1]), "строка 1 приглушена, выбрана по-прежнему строка с индексом 1");
    app.finder.invoke_add(2); // заявка 3 уже на доске
    assert_eq!(shown(&app), want(5, &[1], &[1]), "уже на доске — ничего не меняется");
    app.finder.invoke_add(1);
    same(&app, &m, "«+ На доску» по выбранной");
    assert_eq!(shown(&app), want(5, &[1], &[1, 2]), "выбранная тоже приглушается и остаётся выбранной");
    pump_until(jobs, || true);
    let _ = std::fs::remove_dir_all(dir);
}

/// 3. «Показать ещё»: первые 50 строк те же и с тем же выбором, модель та же, дописана следующая страница.
fn more_appends(jobs: &Jobs) {
    let (app, _url, dir) = open("more");
    search(&app, jobs, "много", 50);
    assert!(app.finder.get_has_more());
    app.finder.invoke_pick(4, false, false);
    app.finder.invoke_pick(6, true, false);
    let m = model(&app);
    let first = shown(&app);
    app.finder.invoke_more();
    pump_until(jobs, || app.finder.get_rows().row_count() == 100 && !app.finder.get_busy());
    same(&app, &m, "«Показать ещё»");
    let all = shown(&app);
    assert_eq!(all[..50], first[..], "строки первой страницы не изменились (в том числе выбор)");
    assert_eq!(all[50..], want(100, &[], &[])[50..], "дописана вторая страница: заявки 51..=100, не выбраны");
    assert!(!all[..50].iter().any(|r| r.0 > 50) && all[4].1 && all[6].1, "выбор остался на своих строках");
    let _ = std::fs::remove_dir_all(dir);
}

/// 4. Новый поиск и смена клиента — модель новая, а не дописанная.
fn new_search_replaces(jobs: &Jobs) {
    let (app, url, dir) = open("new");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(0, false, false);
    let m = model(&app);
    search(&app, jobs, "другое", 3);
    assert!(m != model(&app), "новый поиск — новая модель строк");
    assert_eq!(
        shown(&app).iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(),
        vec![(10, false), (11, false), (12, false)],
        "новый список без прежнего выбора"
    );
    let m2 = model(&app);
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    assert_eq!(app.finder.get_rows().row_count(), 0, "смена клиента — список забыт");
    assert!(m2 != model(&app), "смена клиента — модель сброшена");
    search(&app, jobs, "один", 5);
    assert_eq!(shown(&app), want(5, &[], &[]), "после смены клиента — свежий список без выбора");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_search_rows_are_updated_in_place() {
    let (_windows, jobs) = common::window::install();
    let scenarios: Vec<Scenario> = vec![
        ("щелчки не пересоздают строки", clicks_keep_the_model),
        ("«+ На доску» не пересоздаёт строки", add_keeps_the_model),
        ("«Показать ещё» дописывает", more_appends),
        ("новый поиск и смена клиента — новая модель", new_search_replaces),
        ("модель сообщает только об изменённом", rows_say_only_what_changed),
        ("«Показать ещё» сообщает только о новых строках", more_says_only_new_rows),
    ];
    let mut failed = Vec::new();
    for (name, run) in scenarios {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
