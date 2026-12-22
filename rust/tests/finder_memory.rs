//! Окно поиска помнит условия (`LastSearch`) и папку выгрузки (`KnowledgeDir`) в settings.json, как TicketBoard.exe (карточка А2-5;
//! `SearchViewModel`: конструктор ~214-221, `FillForm`, `StartWithAsync`/`OpenAsync(restoreQuick)`, `Search` + `Remember`
//! ~487-532/614-621, `Clear`, `RememberFolder`/`FolderOrNull` ~899-937; `SearchWindow.OnChooseFolder`). Ожидаемые значения — из C#:
//! таблицы `search-last-read` / `search-last-write` (ответы дал код C#), тексты и правила записаны по его коду. Платформа Slint
//! ставится один раз на процесс, поэтому оконная проверка одна; каждый сценарий — со своим окном и сервером, под `catch_unwind`.
//!
//! Ждём то, что видно в состоянии: в окне — строки списка, итог выгрузки; в файле — только после этого. «Не записано» —
//! значение в файле после того, как окно ответило (ошибка поиска, итог выгрузки), а не пауза.

mod common;

use common::Reply;
use common::window::{Jobs, wait_for};
use serde_json::{Value, json};
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::export::run::Options;
use ticketboard::intraservice::Client;
use ticketboard::search::{SearchFilter, SearchStatus, forget_account_ids};
use ticketboard::settings::{parse_settings, settings_json};

// ---------- таблицы C# ----------

/// Поля `SearchFilter` одной строкой — как таблица `search-last-read`.
fn line_of(f: &SearchFilter) -> String {
    let status = match f.status {
        SearchStatus::Any => "Any",
        SearchStatus::Closed => "Closed",
        SearchStatus::Open => "Open",
        SearchStatus::One => "One",
    };
    let t = |x: &str| format!("[{x}]");
    let b = |x: bool| if x { "true" } else { "false" };
    [
        format!("Words={}", t(&f.words)),
        format!("Mine={}", b(f.mine)),
        format!("Executor={}", t(&f.executor)),
        format!("Creator={}", t(&f.creator)),
        format!("Status={status}"),
        format!("StatusId={}", f.status_id),
        format!("ServiceId={}", f.service_id),
        format!("WithChildren={}", b(f.with_children)),
        format!("TypeId={}", f.type_id),
        format!("CreatedFrom={}", t(&f.created_from)),
        format!("CreatedTo={}", t(&f.created_to)),
        format!("ChangedFrom={}", t(&f.changed_from)),
        format!("ChangedTo={}", t(&f.changed_to)),
        format!("ClosedFrom={}", t(&f.closed_from)),
        format!("ClosedTo={}", t(&f.closed_to)),
        format!("SavedFilterId={}", f.saved_filter_id),
        format!("IncludeArchived={}", b(f.include_archived)),
        format!("Limit={}", f.limit),
        format!("ObserverMine={}", b(f.observer_mine)),
        format!("Observer={}", t(&f.observer)),
    ]
    .join("|")
}

#[test]
fn last_search_is_read_as_csharp_reads_it() {
    // значение `LastSearch` → поля или ОШИБКА (файл не читается — как у `AppSettings.Load`): числа статуса — по порядку C#
    // (Any 0, Closed 1, Open 2, One 3), пропущенное — по умолчанию, null у строки — пусто, не тот тип — ошибка
    let wrong = common::parity_mismatches("search-last-read", |c| match parse_settings(&format!("{{\"LastSearch\": {}}}", c[0])) {
        Err(_) => "ОШИБКА".into(),
        Ok(s) => s.last_search.as_ref().map_or("<null>".to_string(), |f| {
            // сознательное отличие (ponytail в `search::status`): число вне 0–3 у C# осталось бы значением вне перечисления
            // (`Status=-1`, `Status=4`), у Rust это «любой» — в таблице C# пишет число как есть, здесь оно подставляется
            let line = line_of(f);
            match serde_json::from_str::<serde_json::Value>(&c[0]).ok().and_then(|v| v.get("Status")?.as_i64()) {
                Some(n) if !(0..=3).contains(&n) => line.replace("Status=Any|", &format!("Status={n}|")),
                _ => line,
            }
        }),
    });
    assert!(wrong.is_empty(), "расходятся с C#:\n{}", wrong.join("\n"));
}

/// Текст JSON без пробелов между знаками, порядок и написание остального — как есть; не-ASCII — как пишет .NET: `\uXXXX`.
fn compact_ascii(raw: &str) -> String {
    let (mut out, mut in_string, mut escaped) = (String::new(), false, false);
    for ch in raw.chars() {
        if in_string {
            if ch.is_ascii() {
                out.push(ch);
            } else {
                let mut units = [0u16; 2];
                for u in ch.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{u:04X}"));
                }
            }
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else if !ch.is_whitespace() {
            out.push(ch);
            in_string = ch == '"';
        }
    }
    out
}

/// Сознательное отличие (решение ведущего): C# пишет null у строки назад как null, Rust читает его как "" (таблица
/// `search-last-read`) и пишет "" — null у строки позже уронил бы C# (NRE). Поэтому в ответе C# null у строк считается "".
fn null_strings_as_empty(text: &str) -> String {
    text.replace("\":null", "\":\"\"")
}

#[test]
fn last_search_is_written_as_csharp_writes_it() {
    // то, что Rust пишет в `LastSearch`: те же поля в том же порядке, статус именем, пишется и `Limit` — как `AppSettings.Save`
    let mut wrong = Vec::new();
    for (line, cells) in common::parity("search-last-write") {
        let (expected, inputs) = cells.split_last().expect("в строке есть ячейки");
        let expected = null_strings_as_empty(expected);
        let got = match parse_settings(&format!("{{\"LastSearch\": {}}}", inputs[0])) {
            Err(_) => "ОШИБКА".to_string(),
            Ok(s) => {
                let fields: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>> =
                    serde_json::from_str(&settings_json(&s)).expect("файл настроек — объект");
                compact_ascii(fields.get("LastSearch").expect("поле LastSearch есть всегда").get())
            }
        };
        if got != expected {
            wrong.push(format!("search-last-write.tsv, строка {line}: входы {inputs:?}\n   здесь: {got}\n   C#:    {expected}"));
        }
    }
    assert!(wrong.is_empty(), "расходятся с C#:\n{}", wrong.join("\n"));
}

#[test]
fn account_change_forgets_the_ids_of_the_old_server() {
    // `SearchViewModel` ~260-265: номера статуса, сервиса, типа и фильтра — того сервера, «один статус» → «любой»; слова, имена,
    // даты, «Я», предел остаются
    let mut f = SearchFilter {
        words: "vpn".into(),
        mine: true,
        executor: "макс".into(),
        created_from: "01.10.2026".into(),
        status: SearchStatus::One,
        status_id: 29,
        service_id: 844,
        type_id: 3,
        saved_filter_id: 9,
        with_children: false,
        limit: 120,
        ..SearchFilter::default()
    };
    forget_account_ids(&mut f);
    let want = SearchFilter {
        words: "vpn".into(),
        mine: true,
        executor: "макс".into(),
        created_from: "01.10.2026".into(),
        with_children: false,
        limit: 120,
        ..SearchFilter::default()
    };
    assert_eq!(f, want, "номера забыты, «один статус» стал «любым», остальное на месте");
    for kept in [SearchStatus::Closed, SearchStatus::Open, SearchStatus::Any] {
        let mut f = SearchFilter { status: kept, service_id: 5, ..SearchFilter::default() };
        forget_account_ids(&mut f);
        assert_eq!(f.status, kept, "«закрытые» и «открытые» от сервера не зависят: {kept:?}");
        assert_eq!(f.service_id, 0);
    }
}

// ---------- окно ----------

const CHANGED: &str = "2026-10-14T12:00:00+03:00";
const DONE: &str = "Готово. Выбрано — 1: новых файлов 1, обновлено 0, без изменений 0.";
const NOTE_AUTO: &str = "\nАвтовыгрузка теперь тоже пишет в эту папку (папка у них общая) и начнёт здесь с недели назад.";
const NOT_FULL: &str = "Папка — полный путь, например D:\\Obsidian\\База\\Заявки";

fn list() -> String {
    let row = |id: i32| {
        format!(
            r#"{{"Id":{id},"Name":"Заявка {id}","StatusId":31,"Creator":"Петров Пётр","Created":"2026-10-14T11:00:00+03:00","Changed":"{CHANGED}","ExecutorIds":"7","Description":"Описание заявки {id}."}}"#
        )
    };
    format!(
        r#"{{"Tasks":[{},{}],"Statuses":[{{"Id":31,"Name":"Открыта"}}],"Paginator":{{"Count":2,"Page":1,"PageCount":1}}}}"#,
        row(900),
        row(901)
    )
}

fn card(id: i32) -> String {
    format!(
        r#"{{"Task":{{"Id":{id},"Name":"Заявка {id}","StatusName":"Открыта","Creator":"Петров Пётр","Created":"2026-10-14T11:00:00+03:00","Changed":"{CHANGED}","ServiceName":"Печать","Description":"Описание заявки {id}."}}}}"#
    )
}

const LIFE: &str = r#"{"TaskLifetimes":[{"Date":"2026-10-02T14:00:48","EditorId":40800,"Editor":"Иванов Иван Иванович","StatusId":31}],"Statuses":[{"Id":31,"Name":"Открыта"}],"Paginator":{"Count":1,"Page":1,"PageCount":1,"PageSize":50,"CountOnPage":1,"HasNextPage":null}}"#;

struct Env {
    app: App,
    jobs: Jobs,
    /// Папка доски (`App.DataDir`).
    dir: PathBuf,
    me_down: Arc<AtomicBool>,
    /// Пути запросов к серверу.
    seen: Arc<Mutex<Vec<String>>>,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Окно со своим сервером; в settings.json — адрес сервера и `extra` (объект полей, значения — JSON, пути экранирует serde).
fn env(name: &str, jobs: &Jobs, owner: bool, extra: Value) -> Env {
    let me_down = Arc::new(AtomicBool::new(false));
    let down = me_down.clone();
    let (url, seen) = common::serve_paths(move |p| {
        if p == "/api/user?getcurrentuserinfo=true" {
            return if down.load(Ordering::SeqCst) {
                Reply::new(503, "text/plain", "")
            } else {
                Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#)
            };
        }
        if p.starts_with("/api/user?") && p.contains("search=") {
            return Reply::json(r#"{"Users":[{"Id":38472,"Name":"Максимов М. С."}],"Paginator":{"Count":1,"Page":1,"PageCount":1}}"#);
        }
        if let Some(rest) = p.strip_prefix("/api/task/") {
            return Reply::json(&card(rest.split('?').next().unwrap_or("").parse().unwrap_or(0)));
        }
        if p.starts_with("/api/tasklifetime?") {
            return Reply::json(LIFE);
        }
        if p.starts_with("/api/task?") {
            // вторая страница и дальше — пустая: выгрузка найденного идёт по страницам до конца
            let page: i32 = p.split("&page=").nth(1).and_then(|r| r.split('&').next()).and_then(|n| n.parse().ok()).unwrap_or(1);
            return Reply::json(&if page >= 2 {
                format!(r#"{{"Tasks":[],"Statuses":[],"Paginator":{{"Count":2,"Page":{page},"PageCount":1}}}}"#)
            } else {
                list()
            });
        }
        if p == "/api/taskstatus" {
            return Reply::json("[]");
        }
        Reply::new(404, "text/plain", "мимо")
    });
    let dir = std::env::temp_dir().join(format!("tb-rs-finder-memory-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), "[]").unwrap();
    let mut settings =
        json!({"WipLimit": 0, "IntraserviceBaseUrl": url, "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"});
    for (k, v) in extra.as_object().expect("extra — объект") {
        settings[k] = v.clone();
    }
    std::fs::write(dir.join("settings.json"), settings.to_string()).unwrap();
    let app = App::open(&dir, owner).unwrap();
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    app.use_export_options(Options { vanish_wait: Duration::ZERO, ..Options::default() });
    Env { app, jobs: jobs.clone(), dir, me_down, seen }
}

/// Условия `SearchFilter` в JSON, как их пишет C#: всё по умолчанию, кроме `over`.
fn last(over: Value) -> Value {
    let mut v = json!({
        "Words": "", "Mine": false, "Executor": "", "Creator": "", "Status": "Any", "StatusId": 0, "ServiceId": 0, "WithChildren": true,
        "TypeId": 0, "CreatedFrom": "", "CreatedTo": "", "ChangedFrom": "", "ChangedTo": "", "ClosedFrom": "", "ClosedTo": "",
        "SavedFilterId": 0, "IncludeArchived": true, "Limit": 500, "ObserverMine": false, "Observer": ""
    });
    for (k, x) in over.as_object().expect("over — объект") {
        v[k] = x.clone();
    }
    v
}

impl Env {
    fn settings(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.dir.join("settings.json")).expect("settings.json есть"))
            .expect("settings.json — JSON")
    }

    /// Что запомнено в `LastSearch` (Null — ничего).
    fn saved(&self) -> Value {
        self.settings().get("LastSearch").cloned().unwrap_or(Value::Null)
    }

    fn folder_saved(&self) -> Value {
        self.settings().get("KnowledgeDir").cloned().unwrap_or(Value::Null)
    }

    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        wait_for(&self.jobs, what, Duration::from_secs(8), done);
    }

    /// Найти: «Найти» по форме, как она сейчас; ждём конец поиска (строка под условиями сказала итог), потом — что список из двух заявок.
    #[track_caller]
    fn search(&self) {
        let f = &self.app.finder;
        f.invoke_search();
        self.search_done();
        assert_eq!(f.get_rows().row_count(), 2, "поиск удался: {}", f.get_message());
    }

    /// Поиск кончился — удачей или ошибкой (занято снято, строка итога не «ищу…»).
    #[track_caller]
    fn search_done(&self) {
        let f = &self.app.finder;
        self.wait("конец поиска", || !f.get_busy() && !f.get_message().is_empty() && f.get_message() != "ищу…");
    }

    /// Форма «слова» без остального: любой статус, не «я».
    fn plain_form(&self, words: &str) {
        let f = &self.app.finder;
        f.set_words(words.into());
        f.set_mine(false);
        f.set_status_index(0);
    }

    /// Найти и выгрузить выбранную заявку в папку; ждёт итог. Возвращает строку под кнопками.
    #[track_caller]
    fn export_to(&self, folder: &str) -> String {
        let f = &self.app.finder;
        self.plain_form("слово");
        self.search();
        f.invoke_pick(0, false, false);
        f.set_folder(folder.into());
        f.invoke_export_selected();
        self.wait("итог выгрузки", || !f.get_working());
        f.get_work_message().to_string()
    }

    fn in_dir(&self, name: &str) -> String {
        self.dir.join(name).display().to_string()
    }
}

type Scenario<'a> = (&'a str, fn(&Jobs));

// ---------- восстановление ----------

/// 1. Окно открыто с условиями из settings.json: каждое поле формы, статус числом по порядку C#, «Не больше» — текстом.
fn restored_at_start(jobs: &Jobs) {
    let stored = last(json!({
        "Words": "принтер", "Mine": true, "Executor": "макс", "Creator": "иван", "Status": 2, "ServiceId": 844, "WithChildren": false,
        "TypeId": 3, "CreatedFrom": "01.10.2026", "CreatedTo": "31.10.2026", "ChangedFrom": "02.10.2026", "ChangedTo": "03.10.2026",
        "ClosedFrom": "04.10.2026", "ClosedTo": "05.10.2026", "SavedFilterId": 9, "IncludeArchived": false, "Limit": 120,
        "ObserverMine": true, "Observer": "петр"
    }));
    let e = env("restore", jobs, true, json!({"LastSearch": stored}));
    let f = &e.app.finder;
    let got = (
        (f.get_words().to_string(), f.get_mine(), f.get_executor().to_string(), f.get_creator().to_string()),
        (f.get_observer_mine(), f.get_observer().to_string(), f.get_status_index(), f.get_with_children(), f.get_archived()),
        (
            f.get_created_from().to_string(),
            f.get_created_to().to_string(),
            f.get_changed_from().to_string(),
            f.get_changed_to().to_string(),
        ),
        (f.get_closed_from().to_string(), f.get_closed_to().to_string(), f.get_limit().to_string()),
    );
    let want = (
        ("принтер".to_string(), true, "макс".to_string(), "иван".to_string()),
        (true, "петр".to_string(), 2, false, false),
        ("01.10.2026".to_string(), "31.10.2026".to_string(), "02.10.2026".to_string(), "03.10.2026".to_string()),
        ("04.10.2026".to_string(), "05.10.2026".to_string(), "120".to_string()),
    );
    assert_eq!(got, want, "форма при запуске — из LastSearch (Status 2 у C# — «Открытые»)");
}

/// 2. Число статуса — по порядку C#, не Rust: 0 любой, 1 закрытые, 2 открытые; имя — тоже.
fn status_numbers_are_csharp_order(jobs: &Jobs) {
    for (status, index) in [(json!(0), 0), (json!(1), 1), (json!(2), 2), (json!("Closed"), 1), (json!("Open"), 2), (json!("Any"), 0)] {
        let e = env("restore-status", jobs, true, json!({"LastSearch": last(json!({"Status": status}))}));
        assert_eq!(e.app.finder.get_status_index(), index, "Status {status} в списке «Любой / Закрытые / Открытые»");
    }
}

/// 3. Нет запомненного (нет поля или null) — «мои закрытые», «Не больше» 500.
fn nothing_stored_is_mine_closed(jobs: &Jobs) {
    for (name, extra) in [("absent", json!({})), ("null", json!({"LastSearch": null}))] {
        let e = env(&format!("restore-none-{name}"), jobs, true, extra);
        let f = &e.app.finder;
        let got = (f.get_mine(), f.get_status_index(), f.get_words().to_string(), f.get_limit().to_string(), f.get_archived());
        assert_eq!(got, (true, 1, String::new(), "500".to_string(), true), "{name}: по умолчанию «Я» и «Закрытые»");
    }
}

/// 4. null в строках условий — пустые поля; пропущенные члены — по умолчанию (включая «с вложенными» и архив — да).
fn null_strings_are_empty(jobs: &Jobs) {
    let e = env(
        "restore-null",
        jobs,
        true,
        json!({"LastSearch": {"Words": null, "Executor": null, "Creator": null, "CreatedFrom": null, "Observer": null, "Mine": true}}),
    );
    let f = &e.app.finder;
    let got = (f.get_words().to_string(), f.get_executor().to_string(), f.get_creator().to_string(), f.get_created_from().to_string());
    assert_eq!(got, (String::new(), String::new(), String::new(), String::new()));
    assert!(f.get_mine() && f.get_with_children() && f.get_archived(), "что есть — прочитано, чего нет — по умолчанию C#");
    assert_eq!((f.get_status_index(), f.get_limit().to_string()), (0, "500".to_string()), "статус не задан — «Любой», предел — 500");
}

/// 5. Быстрый поиск с доски, окно спрятано, открыто снова: условия — из settings.json (с «Не больше»), список забыт; сам быстрый
///    поиск в settings.json ничего не меняет.
fn quick_search_reopens_with_the_stored(jobs: &Jobs) {
    let stored = last(json!({"Words": "vpn", "Mine": true, "Status": "Closed", "Limit": 77, "CreatedFrom": "01.10.2026"}));
    let e = env("quick", jobs, true, json!({"LastSearch": stored}));
    let f = &e.app.finder;
    e.app.window.invoke_server_search("слово".into());
    e.wait("список быстрого поиска", || f.get_rows().row_count() == 2 && !f.get_busy());
    assert_eq!(
        (f.get_words().to_string(), f.get_limit().to_string()),
        ("слово".to_string(), "500".to_string()),
        "быстрый поиск — условия по умолчанию"
    );
    assert_eq!(e.saved(), stored, "быстрый поиск с доски запоминать нечего");
    f.hide().unwrap();
    e.app.window.invoke_open_search();
    let got = (f.get_words().to_string(), f.get_mine(), f.get_status_index(), f.get_limit().to_string(), f.get_created_from().to_string());
    assert_eq!(got, ("vpn".to_string(), true, 1, "77".to_string(), "01.10.2026".to_string()), "условия человека вернулись");
    assert_eq!(f.get_rows().row_count(), 0, "список быстрого поиска убран");
    assert_eq!(e.saved(), stored, "и открытие окна ничего не меняет в файле");
}

// ---------- запоминание ----------

/// 6. Поиск человека удался — условия в файле, как их пишет C#; остальные настройки на месте.
fn user_search_is_saved(jobs: &Jobs) {
    let e = env("save", jobs, true, json!({"HideDoneOlderThanDays": 11}));
    let f = &e.app.finder;
    f.set_words("vpn".into());
    f.set_mine(false);
    f.set_executor("макс".into());
    f.set_creator("макс".into());
    f.set_status_index(0);
    f.set_created_from("01.10.2026".into());
    f.set_created_to("31.10.2026".into());
    f.set_with_children(false);
    f.set_archived(false);
    f.set_limit("77".into());
    e.search();
    let want = last(json!({"Words": "vpn", "Executor": "макс", "Creator": "макс", "CreatedFrom": "01.10.2026", "CreatedTo": "31.10.2026",
        "WithChildren": false, "IncludeArchived": false, "Limit": 77}));
    assert_eq!(e.saved(), want, "условия поиска человека — в LastSearch");
    assert_eq!(e.settings()["HideDoneOlderThanDays"], json!(11), "остальные настройки не потеряны");
}

/// 7. «Не больше, заявок»: число (с пробелами по краям) и 0 пишутся; не число — прежнее запомненное, а прежнего нет — 500.
fn limit_rule(jobs: &Jobs) {
    for (name, previous, typed, want) in [
        ("zero", None, "0", 0),
        ("spaces", None, " 15 ", 15),
        ("text-no-previous", None, "много", 500),
        ("text-previous", Some(120), "много", 120),
        ("negative-text", Some(120), "-5", 120),
    ] {
        let extra = previous.map_or(json!({}), |p| json!({"LastSearch": last(json!({"Limit": p}))}));
        let e = env(&format!("limit-{name}"), jobs, true, extra);
        e.plain_form("слово");
        e.app.finder.set_limit(typed.into());
        e.search();
        assert_eq!(e.saved()["Limit"], json!(want), "{name}: в поле «{typed}», запомнено {want}");
    }
}

/// 8. Ошибка условий (неверная дата) — поиск не начат, в файле прежнее.
fn resolve_error_saves_nothing(jobs: &Jobs) {
    let e = env("resolve-error", jobs, true, json!({}));
    let f = &e.app.finder;
    e.plain_form("слово");
    e.search();
    let before = last(json!({"Words": "слово"}));
    assert_eq!(e.saved(), before, "удачный поиск запомнен (иначе проверка ниже ничего не значит)");
    f.set_created_from("не дата".into());
    f.invoke_search();
    e.search_done();
    assert_eq!(f.get_rows().row_count(), 0, "ошибка — списка нет");
    assert_eq!(e.saved(), before, "условия с ошибкой не запоминаются");
}

/// 9. Enter на доске не запоминается, а следующий поиск человека — запоминается (флаг расходуется одним поиском).
fn board_enter_is_not_remembered(jobs: &Jobs) {
    let before = last(json!({"Words": "vpn", "Mine": true, "Status": "Closed", "Limit": 77}));
    let e = env("enter", jobs, true, json!({"LastSearch": before}));
    let f = &e.app.finder;
    e.app.window.invoke_server_search("слово".into());
    e.wait("список быстрого поиска", || f.get_rows().row_count() == 2 && !f.get_busy());
    assert_eq!(e.saved(), before, "поиск по Enter на доске в LastSearch не пишется");
    f.set_sort_index(1);
    f.invoke_sort_changed();
    e.wait("тот же список в другом порядке", || f.get_rows().row_count() == 2 && !f.get_busy());
    assert_eq!(e.saved(), before, "и от другого порядка он «последним» не становится");
    f.set_sort_index(0);
    e.plain_form("принтер");
    f.set_limit("500".into());
    e.search();
    assert_eq!(e.saved(), last(json!({"Words": "принтер"})), "а поиск человека после него — пишется");
}

/// 10. «Сбросить»: форма по умолчанию (предел 500), в файле — прежнее до следующего поиска.
fn clear_does_not_save(jobs: &Jobs) {
    let before = last(json!({"Words": "vpn", "Mine": true, "Status": "Closed", "Limit": 77}));
    let e = env("clear", jobs, true, json!({"LastSearch": before}));
    let f = &e.app.finder;
    assert_eq!(f.get_words(), "vpn", "до сброса условия из файла");
    f.invoke_clear();
    e.wait("форма сброшена", || f.get_words().is_empty());
    let got = (f.get_mine(), f.get_status_index(), f.get_limit().to_string());
    assert_eq!(got, (false, 0, "500".to_string()), "«Сбросить» — форма новых условий");
    assert_eq!(e.saved(), before, "сброс сам ничего не пишет");
}

/// 11. Выпадающий список не загрузился (справочников нет) — запомненные номера сервиса, типа, фильтра и статуса не стираются:
///     берутся «желаемые», а не видимый выбор.
fn unloaded_directories_keep_the_stored_ids(jobs: &Jobs) {
    let before =
        last(json!({"Status": "One", "StatusId": 29, "ServiceId": 844, "TypeId": 3, "SavedFilterId": 9, "Words": "vpn", "Limit": 77}));
    let e = env("ids", jobs, true, json!({"LastSearch": before}));
    let f = &e.app.finder;
    f.set_words("принтер".into());
    e.search();
    let want =
        last(json!({"Status": "One", "StatusId": 29, "ServiceId": 844, "TypeId": 3, "SavedFilterId": 9, "Words": "принтер", "Limit": 77}));
    assert_eq!(e.saved(), want, "справочники пусты — номера из запомненного остаются");
    // и ищется по ним, а не «по всем сервисам» молча; что условие есть, видно по фишке — и убирается ею (1.2.0)
    let asked = || e.seen.lock().unwrap().iter().rfind(|p| p.starts_with("/api/task?")).cloned().unwrap_or_default();
    for part in ["StatusIds=29&", "ServiceIds=844&", "TypeIds=3&", "filterid=9&"] {
        assert!(asked().contains(part), "в запросе есть {part}: {}", asked());
    }
    let chips = || f.get_chips().iter().map(|c| c.text.to_string()).collect::<Vec<_>>();
    assert_eq!(chips(), ["Статус: №29", "Сервис: №844", "Тип: №3", "Фильтр: №9"]);
    let service = f.get_chips().iter().find(|c| c.text.contains("844")).unwrap().key;
    f.invoke_drop_chip(service);
    e.search_done();
    assert!(!asked().contains("ServiceIds"), "фишка убрана — без сервиса: {}", asked());
    assert_eq!(chips(), ["Статус: №29", "Тип: №3", "Фильтр: №9"]);
    assert!(!f.get_stale(), "список — ровно по этим условиям");
}

/// 12. Доска только для чтения ничего не пишет: после поиска settings.json — те же байты.
fn read_only_board_writes_nothing(jobs: &Jobs) {
    let e = env("readonly", jobs, false, json!({"LastSearch": last(json!({"Words": "vpn"}))}));
    let path = e.dir.join("settings.json");
    let before = std::fs::read(&path).unwrap();
    e.plain_form("принтер");
    e.search();
    assert_eq!(std::fs::read(&path).unwrap(), before, "доска только для чтения не пишет настройки");
}

// ---------- папка выгрузки ----------

/// 13. Выгрузка выбранных пошла — папка в settings.json как набрана (без пробелов по краям); правка поля сама ничего не пишет.
fn folder_saved_after_export(jobs: &Jobs) {
    let e = env("folder-save", jobs, true, json!({}));
    let other = e.in_dir("my-base");
    let f = &e.app.finder;
    f.set_folder(format!("  {other}  ").into());
    f.hide().unwrap();
    e.app.window.invoke_open_search();
    assert_eq!(e.folder_saved(), json!(""), "правка поля без выгрузки в файл не идёт");
    let message = e.export_to(&format!("  {other}  "));
    assert_eq!(message, DONE, "итог без приписок: автовыгрузка выключена");
    assert_eq!(e.folder_saved(), json!(other), "папка выгрузки — в KnowledgeDir");
}

/// 14. Выгрузка найденного («По отбору») запоминает папку так же.
fn folder_saved_after_export_found(jobs: &Jobs) {
    let e = env("folder-found", jobs, true, json!({}));
    let f = &e.app.finder;
    let other = e.in_dir("found-base");
    e.plain_form("слово");
    e.search();
    f.set_folder(other.clone().into());
    f.invoke_export_found();
    e.wait("выгрузка найденного кончилась", || !f.get_working());
    assert!(f.get_work_message().starts_with("Готово. По отбору"), "итог: {}", f.get_work_message());
    assert_eq!(e.folder_saved(), json!(other), "папка выгрузки найденного — в KnowledgeDir");
}

/// 15. Папка по умолчанию («knowledge» рядом с данными) пишется пустой строкой, как её ни впиши — переедет вместе с exe.
fn default_folder_is_saved_empty(jobs: &Jobs) {
    for (name, suffix) in [("plain", ""), ("slash", "/")] {
        let old = std::env::temp_dir().join(format!("tb-rs-finder-memory-old-{name}-{}", std::process::id()));
        let e = env(&format!("folder-default-{name}"), jobs, true, json!({"KnowledgeDir": old.display().to_string()}));
        let message = e.export_to(&format!("{}{suffix}", e.in_dir("knowledge")));
        assert_eq!(message, DONE, "{name}");
        assert_eq!(e.folder_saved(), json!(""), "{name}: «knowledge» рядом с данными — пустая строка");
        let _ = std::fs::remove_dir_all(&old);
    }
}

/// Выгрузка в `to` при заданных настройках: итог и значение KnowledgeDir после.
fn export_with(jobs: &Jobs, name: &str, extra: Value, to: impl Fn(&Env) -> String) -> (String, Value) {
    let e = env(name, jobs, true, extra);
    let target = to(&e);
    let message = e.export_to(&target);
    (message, e.folder_saved())
}

/// 16. Автовыгрузка идёт, а её отметка у другой папки — к итогу приписка C#; во всех остальных случаях её нет.
fn auto_export_note(jobs: &Jobs) {
    let on = json!({"AutoExportClosed": true, "AutoSyncMinutes": 5});
    let with = |more: Value| {
        let mut v = on.clone();
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    // отметка — у прежней папки (KnowledgeDir пусто = «knowledge»), выгружаем в другую: приписка
    let (message, saved) = export_with(jobs, "note-yes", on.clone(), |e| e.in_dir("other"));
    assert_eq!(message, format!("{DONE}{NOTE_AUTO}"), "автовыгрузка идёт, папка другая — приписка");
    assert_eq!(saved, json!(ticket_dir("note-yes", "other")));
    // выгружаем в ту же «knowledge»: приписки нет
    let (message, _) = export_with(jobs, "note-same-default", on.clone(), |e| e.in_dir("knowledge"));
    assert_eq!(message, DONE, "та же папка, что у автовыгрузки (по умолчанию) — без приписки");
    // KnowledgeDir уже эта папка — приписки нет
    let (message, _) =
        export_with(jobs, "note-same-set", with(json!({"KnowledgeDir": ticket_dir("note-same-set", "other")})), |e| e.in_dir("other"));
    assert_eq!(message, DONE, "KnowledgeDir уже эта папка — без приписки");
    // отметка автовыгрузки у этой папки (AutoExportDir) — приписки нет, хоть KnowledgeDir другой
    let (message, _) =
        export_with(jobs, "note-mark-here", with(json!({"AutoExportDir": ticket_dir("note-mark-here", "other")})), |e| e.in_dir("other"));
    assert_eq!(message, DONE, "отметка автовыгрузки уже у этой папки — без приписки");
    // отметка у чужой папки, хоть KnowledgeDir и равен выбранной: сравнивается AutoExportDir, а не KnowledgeDir
    let (message, _) = export_with(
        jobs,
        "note-mark-elsewhere",
        with(
            json!({"KnowledgeDir": ticket_dir("note-mark-elsewhere", "other"), "AutoExportDir": ticket_dir("note-mark-elsewhere", "elsewhere")}),
        ),
        |e| e.in_dir("other"),
    );
    assert_eq!(message, format!("{DONE}{NOTE_AUTO}"), "AutoExportDir (если задан) важнее KnowledgeDir");
    // автообновление выключено (0 минут) — автовыгрузка не идёт
    let (message, _) = export_with(jobs, "note-no-sync", with(json!({"AutoSyncMinutes": 0})), |e| e.in_dir("other"));
    assert_eq!(message, DONE, "AutoSyncMinutes 0 — автовыгрузка не идёт, приписки нет");
    // автовыгрузка выключена
    let (message, _) = export_with(jobs, "note-off", json!({"AutoSyncMinutes": 5}), |e| e.in_dir("other"));
    assert_eq!(message, DONE, "AutoExportClosed выключен — приписки нет");
}

/// Путь папки внутри каталога доски сценария `name` (каталог — как в `env`).
fn ticket_dir(name: &str, sub: &str) -> String {
    std::env::temp_dir().join(format!("tb-rs-finder-memory-{name}-{}", std::process::id())).join(sub).display().to_string()
}

/// 24. Папка выгрузки, запомненная окном поиска, — и папка автовыгрузки (`AutoExportAsync` читает `KnowledgePath` на каждом заходе):
///     следующий заход пишет в новую папку, а отметка прежней папки забыта и ставится новой.
fn auto_export_follows_the_remembered_folder(jobs: &Jobs) {
    let (old, new) = (ticket_dir("auto-follows", "f"), ticket_dir("auto-follows", "g"));
    let e = env(
        "auto-follows",
        jobs,
        true,
        json!({"AutoExportClosed": true, "AutoSyncMinutes": 5, "KnowledgeDir": old, "AutoExportSince": "2026-11-20T10:00:00+00:00",
               "AutoExportSeen": [3], "AutoExportDir": old, "AutoExportMarkReach": "Mine"}),
    );
    assert_eq!(e.settings()["AutoExportDir"], json!(old), "исходно отметка — у папки F");
    assert_eq!(e.export_to(&new), format!("{DONE}{NOTE_AUTO}"), "выгрузка из окна поиска в G");
    assert_eq!(e.folder_saved(), json!(new), "G запомнена");
    assert!(e.app.auto_export_now(), "заход автовыгрузки начат");
    e.wait("заход автовыгрузки дошёл до итога", || e.app.tray_tip().contains("база знаний"));
    assert_eq!(e.settings()["AutoExportDir"], json!(new), "отметка теперь у G, а не у F");
}

/// 17. Настройки не записались — к итогу приписка C#; файлы заявок при этом легли.
fn failed_save_note(jobs: &Jobs) {
    let e = env("note-save", jobs, true, json!({}));
    std::fs::remove_file(e.dir.join("settings.json")).unwrap();
    std::fs::create_dir(e.dir.join("settings.json")).unwrap(); // на месте файла — каталог: переименовать поверх него нельзя
    let other = e.in_dir("other");
    let message = e.export_to(&other);
    let head = format!("{DONE}\nНастройки не сохранились (");
    let tail = "): новая папка пока только в памяти — после перезапуска она останется, только если настройки до того сохранятся.";
    assert!(message.starts_with(&head) && message.ends_with(tail) && message.len() > head.len() + tail.len(), "итог: {message}");
    assert!(PathBuf::from(&other).join("tickets").is_dir(), "выгрузка при этом прошла");
}

/// 18. Папка не полный путь — текст C#, ничего не начато и не запомнено.
fn relative_folder_saves_nothing(jobs: &Jobs) {
    let e = env("folder-relative", jobs, true, json!({}));
    let good = e.in_dir("good");
    assert_eq!(e.export_to(&good), DONE);
    assert_eq!(e.folder_saved(), json!(good), "удачная выгрузка запомнена (иначе проверка ниже ничего не значит)");
    assert_eq!(e.export_to("база/заявки"), NOT_FULL);
    assert_eq!(e.folder_saved(), json!(good), "отказ — папка в файле прежняя");
}

/// 19. «Кто я» не узнан — выгрузка не начата, папка не запомнена (запоминает только та, что дошла до записи); отвечает сервер —
///     следующая выгрузка запоминает.
fn not_started_export_saves_nothing(jobs: &Jobs) {
    let e = env("folder-not-started", jobs, true, json!({"KnowledgeDir": "/было/так"}));
    e.me_down.store(true, Ordering::SeqCst);
    let message = e.export_to(&e.in_dir("first"));
    assert!(message.starts_with("Выгрузка не начата"), "итог: {message}");
    assert_eq!(e.folder_saved(), json!("/было/так"), "не начата — папка в файле прежняя");
    e.me_down.store(false, Ordering::SeqCst);
    let second = e.in_dir("second");
    assert_eq!(e.export_to(&second), DONE);
    assert_eq!(e.folder_saved(), json!(second), "та, что дошла до записи, — запомнена");
}

// ---------- «Выбрать…» ----------

/// Окно с подставленным выбором папки: что спросили (папка, с которой начинать) и что ответить.
fn picking(e: &Env, answer: Option<String>) -> Rc<RefCell<Vec<String>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let seen = asked.clone();
    e.app.use_folder_picker(move |start| {
        seen.borrow_mut().push(start.to_string());
        answer.clone()
    });
    asked
}

/// 20. Выбор начинается с папки из поля (без пробелов по краям), если она есть; выбранная становится полем; в файл не пишется.
fn picker_starts_in_the_field_folder(jobs: &Jobs) {
    let e = env("pick-field", jobs, true, json!({}));
    let here = e.dir.join("уже есть");
    std::fs::create_dir_all(&here).unwrap();
    let chosen = e.in_dir("выбранная");
    let asked = picking(&e, Some(chosen.clone()));
    let f = &e.app.finder;
    f.set_folder(format!(" {} ", here.display()).into());
    f.invoke_choose_folder();
    assert_eq!(*asked.borrow(), vec![here.display().to_string()], "начало — папка из поля, как есть");
    assert_eq!(f.get_folder().as_str(), chosen, "выбранная папка — в поле");
    assert_eq!(
        e.folder_saved(),
        json!(chosen),
        "выбранная папка — и есть база: в settings.json сразу, туда же пишет автообновление (1.2.0)"
    );
}

/// 21. Папки из поля нет (нет такой, это файл, пусто) — выбор начинается с папки данных.
fn picker_starts_in_the_data_folder(jobs: &Jobs) {
    let e = env("pick-data", jobs, true, json!({}));
    let file = e.dir.join("я-файл");
    std::fs::write(&file, "не папка").unwrap();
    let asked = picking(&e, None);
    let f = &e.app.finder;
    for field in [e.in_dir("нет-такой"), file.display().to_string(), "   ".to_string()] {
        f.set_folder(field.as_str().into());
        f.invoke_choose_folder();
    }
    assert_eq!(*asked.borrow(), vec![e.dir.display().to_string(); 3], "нет папки в поле — начинаем с папки данных");
}

/// 22. Отмена выбора — поле как было.
fn picker_cancel_changes_nothing(jobs: &Jobs) {
    let e = env("pick-cancel", jobs, true, json!({}));
    let asked = picking(&e, None);
    let f = &e.app.finder;
    f.set_folder("/как/было".into());
    f.invoke_choose_folder();
    assert_eq!(asked.borrow().len(), 1, "окно выбора открывалось");
    assert_eq!(f.get_folder().as_str(), "/как/было", "отмена — поле прежнее");
}

#[test]
fn the_search_window_remembers_conditions_and_folder() {
    let (_windows, jobs) = common::window::install();
    let scenarios: Vec<Scenario> = vec![
        ("условия из settings.json при запуске", restored_at_start),
        ("число статуса — по порядку C#", status_numbers_are_csharp_order),
        ("ничего не запомнено — мои закрытые", nothing_stored_is_mine_closed),
        ("null в строках — пустые поля", null_strings_are_empty),
        ("быстрый поиск: окно открывается с запомненным", quick_search_reopens_with_the_stored),
        ("поиск человека запоминается", user_search_is_saved),
        ("«Не больше, заявок» при запоминании", limit_rule),
        ("ошибка условий не запоминается", resolve_error_saves_nothing),
        ("Enter на доске не запоминается", board_enter_is_not_remembered),
        ("«Сбросить» не пишет", clear_does_not_save),
        ("номера из запомненного, пока справочники пусты", unloaded_directories_keep_the_stored_ids),
        ("доска только для чтения не пишет", read_only_board_writes_nothing),
        ("папка запоминается после выгрузки выбранных", folder_saved_after_export),
        ("папка запоминается после выгрузки найденных", folder_saved_after_export_found),
        ("папка по умолчанию — пустая строка", default_folder_is_saved_empty),
        ("приписка про автовыгрузку", auto_export_note),
        ("приписка: настройки не сохранились", failed_save_note),
        ("папка не полный путь — ничего не запомнено", relative_folder_saves_nothing),
        ("выгрузка не начата — папка не запомнена", not_started_export_saves_nothing),
        ("автовыгрузка идёт в запомненную папку", auto_export_follows_the_remembered_folder),
        ("«Выбрать…»: начало — папка из поля", picker_starts_in_the_field_folder),
        ("«Выбрать…»: начало — папка данных", picker_starts_in_the_data_folder),
        ("«Выбрать…»: отмена", picker_cancel_changes_nothing),
    ];
    let mut failed = Vec::new();
    for (name, run) in scenarios {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
