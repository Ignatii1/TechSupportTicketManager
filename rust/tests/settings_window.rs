//! Окно «Настройки» (карточка А2-3): как `SettingsWindow` и `SettingsViewModel` у C# (`Views/SettingsWindow.xaml(.cs)`,
//! `ViewModels/SettingsViewModel.cs`, `App.xaml.cs` ~321-331). Тексты, поля и порядок действий — оттуда; окно без экрана
//! (`common::window`), платформа Slint ставится раз на процесс — проверка одна, её разделы идут под `catch_unwind`, упавшие
//! называются все разом.
//!
//! Что окну даёт сборка: компонент `SettingsWindow` (`App::settings`), шестерёнка доски (`MainWindow::invoke_open_settings`),
//! `App::show_settings` (трей, карточка А2-4), шов `App::use_protector` (DPAPI на Linux нет: проверка шифрует «PROT:<пароль>») и
//! шов `App::use_client_maker` карточки А2-2. «Набрать в поле» = записать свойство и позвать `invoke_edited` (в окне это делает
//! `edited` каждого поля).
//!
//! «Ничего не случилось» проверяется состоянием: байтами папки с данными, счётчиком `on_settings_applied`, подписью «лимит N»
//! на доске, запросами к поддельному серверу. Ответ потока проверки приходит через очередь событий окна (`upgrade_in_event_loop`,
//! `Jobs`): проверка ждёт его в очереди, выполняет и только потом смотрит на окно.

mod common;
#[path = "common/look.rs"]
mod look;

use common::window::{Jobs, install, wait_for};
use common::{Reply, base64_of, route_parallel};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};
use std::cell::{Cell, RefCell};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::intraservice::Client;
use ticketboard::settings::{Settings, read_settings};

// ---------- поддельный сервер ----------

/// Придержанный ответ: сервер взял запрос (`arrived`) и ждёт, пока проверка скажет `release`.
#[derive(Default)]
struct Gate {
    arrived: AtomicBool,
    release: AtomicBool,
}

impl Gate {
    fn held(&self) {
        self.arrived.store(true, SeqCst);
        let asked = Instant::now();
        while !self.release.load(SeqCst) && asked.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Что отвечает сервер на `GET api/taskstatus` («Проверить подключение»).
#[derive(Clone)]
enum Mode {
    Fine,
    Denied,
    /// Придержать ответ; потом — `true`: отказ 401, `false`: успех.
    Hold(Arc<Gate>, bool),
}

const STATUSES: &str = r#"[{"Id":31,"Name":"Открыта"},{"Id":28,"Name":"Закрыта","IsFinal":true}]"#;
const DENIED: &str = "Не удалось: неверный логин или пароль (HTTP 401)";

type Seen = Arc<Mutex<Vec<String>>>;

fn requests(seen: &Seen) -> usize {
    seen.lock().unwrap().iter().filter(|h| h.starts_with("GET /api/taskstatus")).count()
}

// ---------- доска с окном ----------

struct Opts {
    /// В `settings.json` пароль сохранён.
    stored_password: bool,
    /// Доска пишущая (`App::open(dir, true)`) или только для чтения.
    writable: bool,
    /// `AutoExportReach` числом без имени (у списка окна такого значения нет).
    nameless_reach: bool,
    /// `AutoExportReach` по имени (`Mine`, `Closed`, `All`).
    reach: &'static str,
    /// `KnowledgeAttachments` по имени (`Mine`, `All`, `None`).
    attachments: &'static str,
    /// `SilentDays`; None — поля в файле нет.
    silent: Option<i64>,
    /// `CheckUpdates`; None — поля в файле нет.
    check_updates: Option<bool>,
    /// `KnowledgeImageText` в файле; None — поля нет.
    image_text: Option<bool>,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts {
            stored_password: true,
            writable: true,
            nameless_reach: false,
            reach: "Mine",
            attachments: "All",
            silent: Some(12),
            check_updates: None,
            image_text: None,
        }
    }
}

struct Env {
    app: App,
    dir: PathBuf,
    url: String,
    seen: Seen,
    mode: Arc<Mutex<Mode>>,
    jobs: Jobs,
    /// Сколько раз приложение применило настройки (`on_settings_applied`).
    applied: Rc<Cell<usize>>,
    /// Что спросила сборка клиента: (адрес, логин, пароль как в настройках).
    made: Rc<RefCell<Vec<(String, String, String)>>>,
}

impl Env {
    fn open(tag: &str, jobs: &Jobs, o: Opts) -> Env {
        let mode = Arc::new(Mutex::new(Mode::Fine));
        let m = mode.clone();
        let (url, seen) = route_parallel(move |path| {
            if path != "/api/taskstatus" {
                return Reply::new(404, "text/plain", "мимо");
            }
            let mode = m.lock().unwrap().clone();
            match mode {
                Mode::Fine => Reply::json(STATUSES),
                Mode::Denied => Reply::new(401, "text/plain", ""),
                Mode::Hold(gate, denied) => {
                    gate.held();
                    if denied { Reply::new(401, "text/plain", "") } else { Reply::json(STATUSES) }
                }
            }
        });
        let dir = std::env::temp_dir().join(format!("tb-rs-settings-window-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tickets.json"), r#"[{"Id":"00000000-0000-4000-8000-00000000000a","Title":"Первая","Status":"InProgress"}]"#)
            .unwrap();
        let mut settings = serde_json::json!({
            "Hotkey": "Ctrl+Alt+T",
            "IntraserviceIdPattern": r"Task/(\d+)",
            "IntraserviceBaseUrl": url,
            "IntraserviceLogin": "me",
            "IntraservicePasswordProtected": if o.stored_password { "AQAA" } else { "" },
            "HideDoneOlderThanDays": 3,
            "WipLimit": 5,
            "OverdueDays": 4,
            "AutoSyncMinutes": 15,
            "AutoExportClosed": false,
            "AutoExportReach": if o.nameless_reach { serde_json::json!(7) } else { serde_json::json!(o.reach) },
            "KnowledgeAttachments": o.attachments,
            "ClaudeRelayEnabled": true,
            "FieldOfTheFuture": 42
        });
        if let Some(days) = o.silent {
            settings["SilentDays"] = days.into();
        }
        if let Some(on) = o.check_updates {
            settings["CheckUpdates"] = on.into();
        }
        if let Some(on) = o.image_text {
            settings["KnowledgeImageText"] = on.into();
        }
        fs::write(dir.join("settings.json"), serde_json::to_string(&settings).unwrap()).unwrap();
        let app = App::open(&dir, o.writable).unwrap();
        let applied = Rc::new(Cell::new(0));
        let count = applied.clone();
        app.on_settings_applied(move |_| count.set(count.get() + 1));
        let made = Rc::new(RefCell::new(Vec::new()));
        let sink = made.clone();
        app.use_client_maker(move |s: &Settings| {
            sink.borrow_mut().push((s.base_url.clone(), s.login.clone(), s.password_protected.clone()));
            // пароль клиента — тот, что в настройках формы: набранный («PROT:<пароль>») или сохранённый как есть
            let password = s.password_protected.strip_prefix("PROT:").unwrap_or(&s.password_protected).to_string();
            (!s.base_url.trim().is_empty()).then(|| Client::new(&s.base_url, &s.login, &password, Duration::from_secs(10)))
        });
        app.use_protector(|plain: &str| Ok(format!("PROT:{plain}")));
        Env { app, dir, url, seen, mode, jobs: jobs.clone(), applied, made }
    }

    fn gear(&self) {
        self.app.window.invoke_open_settings();
    }

    fn settings_file(&self) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join("settings.json")).unwrap()).unwrap()
    }

    /// Папка целиком: имена и байты — «ничего не записано» = то же до и после.
    fn listing(&self) -> Vec<(String, Vec<u8>)> {
        let mut all: Vec<_> = fs::read_dir(&self.dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), fs::read(&p).unwrap_or_default()))
            .collect();
        all.sort();
        all
    }

    fn hints(&self) -> Vec<String> {
        self.app.window.get_columns().iter().map(|c| c.hint.to_string()).collect()
    }

    fn visible(&self) -> bool {
        self.app.settings.window().is_visible()
    }

    fn texts(&self) -> Vec<String> {
        let w = &self.app.settings;
        [
            w.get_hotkey(),
            w.get_id_pattern(),
            w.get_hide_done_days(),
            w.get_wip_limit(),
            w.get_overdue_days(),
            w.get_base_url(),
            w.get_login(),
            w.get_password(),
            w.get_auto_sync_minutes(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    /// Ошибки под полями в порядке окна: хоткей, регулярка, «скрывать», лимит, «просрочена», адрес, автообновление.
    fn errors(&self) -> Vec<String> {
        let w = &self.app.settings;
        [
            w.get_hotkey_error(),
            w.get_id_pattern_error(),
            w.get_hide_done_days_error(),
            w.get_wip_limit_error(),
            w.get_overdue_days_error(),
            w.get_base_url_error(),
            w.get_auto_sync_minutes_error(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    /// Человек набрал в поле: значение — в свойство, потом `edited`.
    fn typed(&self, set: impl FnOnce(&ticketboard::SettingsWindow)) {
        set(&self.app.settings);
        self.app.settings.invoke_edited();
    }

    fn check_text(&self) -> String {
        self.app.settings.get_check_result().to_string()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn esc(window: &slint::Window) {
    let text: slint::SharedString = Key::Escape.into();
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    slint::platform::update_timers_and_animations();
}

/// Ответ потока проверки уже прислан окну (не выполняя его): окно ещё «не знает» ответа. Ждём именно ответа проверки — `since`
/// это `posted()` до того, как запрос отпущен; другое, что лежит в очереди, не в счёт. Проверка одна на окно: её поток — единственный.
#[track_caller]
fn wait_for_the_answer(since: usize) {
    common::window::wait_posted("ответ потока проверки подключения", since, 1, Duration::from_secs(6));
}

/// Выполнить, что потоки успели прислать в окно.
fn run_jobs(jobs: &Jobs) {
    wait_for(jobs, "очередь выполнена", Duration::from_secs(2), || true);
}

#[track_caller]
fn until(env: &Env, what: &str, done: impl Fn() -> bool) {
    wait_for(&env.jobs, what, Duration::from_secs(8), done);
}

#[track_caller]
fn held_request(env: &Env, denied: bool) -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    *env.mode.lock().unwrap() = Mode::Hold(gate.clone(), denied);
    env.app.settings.invoke_check_connection();
    let g = gate.clone();
    until(env, "сервер взял запрос проверки", move || g.arrived.load(SeqCst));
    gate
}

const WINDOW_NOT_OPEN: &str = "окно открыто";
const FIX_FIELDS: &str = "Исправьте поля с ошибками";
const NOT_SAVED: &str = "Не удалось сохранить: ";

// ---------- разделы ----------

/// Открытие: поля — из сохранённых настроек, пароль пуст, подпись пароля — по «сохранён», пояснение выгрузки — C#.
fn opens_filled_from_the_saved_settings(jobs: &Jobs) {
    let e = Env::open("fill", jobs, Opts::default());
    assert!(!e.visible(), "пока шестерёнку не нажали, окна нет");
    e.gear();
    assert!(e.visible(), "шестерёнка на доске открывает окно «Настройки»");
    assert_eq!(e.texts(), ["Ctrl+Alt+T", r"Task/(\d+)", "3", "5", "4", &e.url, "me", "", "15"]);
    let w = &e.app.settings;
    assert!(!w.get_auto_export_closed(), "«Выгружать заявки в базу знаний» — как сохранено");
    assert_eq!((w.get_reach_index(), w.get_attachments_index()), (0, 1), "«Какие»: Мои закрытые; вложения: Всех выгружаемых");
    assert_eq!(w.get_password_placeholder(), "сохранён — пусто, чтобы не менять");
    assert_eq!(e.errors(), vec![String::new(); 7], "верные значения — ошибок нет");
    // адрес поддельного сервера — http: C# показывает предупреждение сразу при открытии (`OnBaseUrlChanged` в конструкторе)
    assert_eq!(w.get_base_url_warning(), "По http пароль уходит открытым текстом — лучше https");
    assert_eq!((w.get_check_result().to_string(), w.get_checking(), w.get_save_error().to_string()), (String::new(), false, String::new()));
    let folder = e.dir.join("knowledge").display().to_string();
    let note = w.get_auto_export_note().to_string();
    assert!(
        note.starts_with("При каждом автообновлении закрытые заявки, где вы исполнитель, инициатор, наблюдатель или участник"),
        "{note}"
    );
    assert!(note.contains(&format!("уходят в папку выгрузки: {folder} (её меняют в окне «Поиск заявок»)")), "{note}");
    assert!(note.ends_with("С автообновлением 0 минут не выгружает."), "{note}");

    // пояснение — по выбору «Какие» (C# `AutoExportNote`): зеркало называет бюджет захода и нужный статус полной выгрузки
    e.typed(|w| w.set_reach_index(1));
    let note = w.get_auto_export_note().to_string();
    assert!(note.starts_with("Зеркало: в базу — все закрытые заявки, что вам видны, а не только ваши."), "{note}");
    assert!(note.contains("статус «Закрытые»") && note.contains("по 30 заявок за заход"), "{note}");
    assert!(note.contains(&format!("Папка выгрузки: {folder} (её меняют в окне «Поиск заявок»)")), "{note}");
    e.typed(|w| w.set_reach_index(2));
    let note = w.get_auto_export_note().to_string();
    assert!(
        note.starts_with("Зеркало: в базу — все заявки, что вам видны, и открытые (изменилась — файл обновится), а не только ваши."),
        "{note}"
    );
    assert!(note.contains("статус «Любой»"), "{note}");

    // без сохранённого пароля — «Пароль»; значение охвата без строки в списке — первая строка
    let e = Env::open("fill-bare", jobs, Opts { stored_password: false, nameless_reach: true, ..Opts::default() });
    e.gear();
    assert_eq!(e.app.settings.get_password_placeholder(), "Пароль");
    assert_eq!(e.app.settings.get_reach_index(), 0, "охват без названия — первая строка списка");
}

/// Ошибки под полями по мере набора — тексты C#; предупреждение про http; «Сохранить» с ошибкой не пишет и не закрывает.
fn typing_shows_the_errors_and_save_refuses(jobs: &Jobs) {
    let e = Env::open("errors", jobs, Opts::default());
    e.gear();
    let before = e.listing();
    e.typed(|w| {
        w.set_hotkey("bad".into());
        w.set_id_pattern("abc".into());
        w.set_hide_done_days("366".into());
        w.set_wip_limit("0".into());
        w.set_overdue_days("x".into());
        w.set_base_url("helpdesk".into());
        w.set_auto_sync_minutes("121".into());
    });
    assert_eq!(
        e.errors(),
        [
            "Не понял хоткей. Пример: Ctrl+Alt+Space, Ctrl+Alt+T",
            r"Нужна группа 1 с номером, например (\d{4,8})",
            "Целое число от 0 до 365",
            "Целое число от 1 до 50",
            "Целое число от 1 до 90",
            "Нужен полный адрес: https://helpdesk.company.ru",
            "Целое число от 0 до 120",
        ]
    );
    e.typed(|w| w.set_id_pattern("(".into()));
    assert!(e.app.settings.get_id_pattern_error().starts_with("Не понял регулярку: "), "{}", e.app.settings.get_id_pattern_error());

    e.app.settings.invoke_save();
    assert_eq!(e.app.settings.get_save_error(), FIX_FIELDS, "с ошибками — не сохраняет, говорит почему");
    assert!(e.visible(), "окно остаётся открытым");
    assert_eq!(e.listing(), before, "ничего не записано");
    assert_eq!(e.applied.get(), 0, "ничего не применено");

    // исправили всё, кроме одного поля, — всё ещё отказ; ошибка исчезает, как только значение верно
    e.typed(|w| {
        w.set_hotkey("Ctrl+Alt+Space".into());
        w.set_id_pattern(r"(\d{4,8})".into());
        w.set_hide_done_days("0".into());
        w.set_wip_limit("50".into());
        w.set_overdue_days("90".into());
        w.set_auto_sync_minutes("0".into());
    });
    assert_eq!(e.errors(), ["", "", "", "", "", "Нужен полный адрес: https://helpdesk.company.ru", ""], "границы 0, 50, 90 верны");
    e.app.settings.invoke_save();
    assert_eq!((e.app.settings.get_save_error().to_string(), e.visible(), e.listing()), (FIX_FIELDS.to_string(), true, before));

    // http — не ошибка, а предупреждение; пустой адрес — «API выключен», ошибки нет
    e.typed(|w| w.set_base_url("http://hd.example.ru".into()));
    assert_eq!(e.app.settings.get_base_url_error(), "");
    assert_eq!(e.app.settings.get_base_url_warning(), "По http пароль уходит открытым текстом — лучше https");
    e.typed(|w| w.set_base_url("https://hd.example.ru".into()));
    assert_eq!(e.app.settings.get_base_url_warning(), "");
    e.typed(|w| w.set_base_url(String::new().into()));
    assert_eq!(
        (e.app.settings.get_base_url_error().to_string(), e.app.settings.get_base_url_warning().to_string()),
        (String::new(), String::new())
    );
    e.app.settings.invoke_save();
    assert!(!e.visible(), "без ошибок сохранилось и закрылось");
}

/// Удачное сохранение: файл — как у C# `Save`, настройки применены сразу (подпись «лимит N»), окно закрыто.
fn a_valid_save_writes_applies_and_closes(jobs: &Jobs) {
    let e = Env::open("save", jobs, Opts::default());
    e.gear();
    assert!(e.hints().contains(&"лимит 5".to_string()), "до сохранения лимит 5: {:?}", e.hints());
    let new_url = format!("  {}  ", e.url);
    e.typed(|w| {
        w.set_hotkey("Ctrl+Alt+Space".into());
        w.set_id_pattern(r"Task/View/(\d{4,8}) ".into());
        w.set_hide_done_days(" 10 ".into());
        w.set_wip_limit("7".into());
        w.set_overdue_days("2".into());
        w.set_base_url(new_url.as_str().into());
        w.set_login(" boss ".into());
        w.set_password("secret".into());
        w.set_auto_sync_minutes("30".into());
        w.set_auto_export_closed(true);
        w.set_reach_index(1);
        w.set_attachments_index(2);
    });
    e.app.settings.invoke_save();
    assert!(!e.visible(), "сохранили — окно закрыто");

    let v = e.settings_file();
    assert_eq!(v["Hotkey"], "Ctrl+Alt+Space", "новый хоткей записан");
    assert_eq!(v["IntraserviceIdPattern"], r"Task/View/(\d{4,8}) ", "регулярка — как набрана, не обрезана");
    assert_eq!(
        (v["HideDoneOlderThanDays"].clone(), v["WipLimit"].clone(), v["OverdueDays"].clone(), v["AutoSyncMinutes"].clone()),
        (10.into(), 7.into(), 2.into(), 30.into())
    );
    assert_eq!(v["IntraserviceBaseUrl"], e.url.as_str(), "адрес и логин — без пробелов");
    assert_eq!(v["IntraserviceLogin"], "boss");
    assert_eq!(v["IntraservicePasswordProtected"], "PROT:secret", "введённый пароль — через шифрование");
    assert_eq!(
        (v["AutoExportClosed"].clone(), v["AutoExportReach"].clone(), v["KnowledgeAttachments"].clone()),
        (true.into(), "Closed".into(), "None".into())
    );
    assert_eq!((v["ClaudeRelayEnabled"].clone(), v["FieldOfTheFuture"].clone()), (true.into(), 42.into()), "чужие поля файла целы");
    // применено без перезапуска: доска, хоткей, клиент
    assert_eq!(e.applied.get(), 1, "приложение применило настройки один раз");
    assert!(e.hints().contains(&"лимит 7".to_string()), "доска уже с лимитом 7: {:?}", e.hints());
    assert_eq!(e.app.hotkey(), "Ctrl+Alt+Space");
    assert_eq!(
        e.made.borrow().last().cloned(),
        Some((e.url.clone(), "boss".to_string(), "PROT:secret".to_string())),
        "клиент собран из новых настроек"
    );
    let saved = read_settings(&e.dir).0;
    assert_eq!((saved.wip_limit, saved.hotkey.as_str()), (7, "Ctrl+Alt+Space"));

    // следующее открытие — свежая форма из сохранённого; пароль пуст
    e.gear();
    assert_eq!(e.texts()[3], "7");
    assert_eq!(e.app.settings.get_password().to_string(), "", "пароль в форме не показывается");
    assert_eq!(e.app.settings.get_password_placeholder(), "сохранён — пусто, чтобы не менять");
    e.app.settings.invoke_cancel();

    // пароль не набран — сохранённый остаётся тем же
    let e = Env::open("save-keep", jobs, Opts::default());
    e.gear();
    e.typed(|w| w.set_wip_limit("6".into()));
    e.app.settings.invoke_save();
    let v = e.settings_file();
    assert_eq!((v["WipLimit"].clone(), v["IntraservicePasswordProtected"].clone()), (6.into(), "AQAA".into()), "пусто — пароль прежний");
    assert!(!e.made.borrow().iter().any(|m| m.2.starts_with("PROT:")), "пароль не шифровался заново");
}

/// Запись не удалась (`settings.json` — папка): «Не удалось сохранить: …», окно открыто, ничего не применено.
fn a_failed_write_says_why_and_applies_nothing(jobs: &Jobs) {
    let e = Env::open("failed", jobs, Opts::default());
    fs::remove_file(e.dir.join("settings.json")).unwrap();
    fs::create_dir(e.dir.join("settings.json")).unwrap();
    e.gear();
    e.typed(|w| {
        w.set_wip_limit("9".into());
        w.set_hotkey("Ctrl+Alt+Space".into());
    });
    e.app.settings.invoke_save();
    let error = e.app.settings.get_save_error().to_string();
    assert!(error.starts_with(NOT_SAVED) && error.len() > NOT_SAVED.len(), "причина после двоеточия: «{error}»");
    assert!(e.visible(), "окно остаётся открытым");
    assert_eq!(e.applied.get(), 0, "ничего не применено");
    assert!(e.hints().contains(&"лимит 5".to_string()), "лимит на доске прежний: {:?}", e.hints());
    assert_eq!(e.app.hotkey(), "Ctrl+Alt+T", "настройки в памяти не тронуты");
    assert!(e.dir.join("settings.json").is_dir());
}

/// «Отмена» и Esc ничего не пишут и закрывают; следующее открытие — свежая форма.
fn cancel_and_escape_write_nothing(jobs: &Jobs) {
    for how in ["cancel", "esc"] {
        let e = Env::open(&format!("cancel-{how}"), jobs, Opts::default());
        e.gear();
        let before = e.listing();
        e.typed(|w| {
            w.set_wip_limit("9".into());
            w.set_hotkey("bad".into());
            w.set_password("typed".into());
        });
        if how == "cancel" {
            e.app.settings.invoke_cancel();
        } else {
            esc(e.app.settings.window());
        }
        assert!(!e.visible(), "{how}: окно закрыто");
        assert_eq!(e.listing(), before, "{how}: ничего не записано");
        assert_eq!(e.applied.get(), 0, "{how}: ничего не применено");
        assert!(e.hints().contains(&"лимит 5".to_string()), "{how}: лимит прежний");
        e.gear();
        assert_eq!(e.texts()[3], "5", "{how}: правки забыты — форма свежая");
        assert_eq!(e.texts()[0], "Ctrl+Alt+T");
        assert_eq!(e.texts()[7], "", "{how}: набранный пароль забыт");
        assert_eq!((e.errors(), e.app.settings.get_save_error().to_string()), (vec![String::new(); 7], String::new()), "{how}: ошибок нет");
    }
}

/// Одно окно: второе открытие — то же (правки на месте), после закрытия — свежая форма.
fn a_second_open_is_the_same_window(jobs: &Jobs, windows: &common::window::Windows) {
    let e = Env::open("twice", jobs, Opts::default());
    e.gear();
    let created = windows.borrow().len();
    e.typed(|w| w.set_wip_limit("9".into()));
    e.gear();
    assert!(e.visible());
    assert_eq!(e.texts()[3], "9", "шестерёнка при открытом окне не сбрасывает правки");
    e.app.show_settings();
    assert_eq!(e.texts()[3], "9", "пункт трея — то же окно");
    assert_eq!(windows.borrow().len(), created, "второго окна не создано");
    assert_eq!(e.applied.get(), 0);
    e.app.settings.invoke_cancel();
    e.app.show_settings();
    assert!(e.visible());
    assert_eq!(e.texts()[3], "5", "после закрытия — свежая форма из сохранённого");
}

/// «Проверить подключение» до запроса: тексты C#, запроса нет.
fn the_connection_check_refuses_before_asking(jobs: &Jobs) {
    let e = Env::open("check-pre", jobs, Opts { stored_password: false, ..Opts::default() });
    e.gear();
    let click = |expected: &str| {
        e.app.settings.invoke_check_connection();
        assert_eq!(e.check_text(), expected);
        assert!(!e.app.settings.get_checking(), "до запроса кнопка не занята");
    };
    e.typed(|w| w.set_base_url(String::new().into()));
    click("Укажите адрес Интрасервиса");
    e.typed(|w| w.set_base_url("helpdesk".into()));
    click("Укажите адрес Интрасервиса");
    e.typed(|w| {
        w.set_base_url(e.url.as_str().into());
        w.set_login("  ".into());
        w.set_password("pw".into());
    });
    click("Нужны логин и пароль");
    e.typed(|w| {
        w.set_login("me".into());
        w.set_password(String::new().into());
    });
    click("Нужны логин и пароль"); // пароля нет ни набранного, ни сохранённого
    assert_eq!(requests(&e.seen), 0, "ни одного запроса к серверу");
    assert_eq!(e.made.borrow().len(), 0, "клиент не собирался");
}

/// Успех и отказ: «Проверяю…» сразу, потом текст C#; запрос — по форме (адрес, логин, набранный или сохранённый пароль);
/// ничего не сохранено и не применено.
fn the_connection_check_asks_with_the_form_values(jobs: &Jobs) {
    let e = Env::open("check-ok", jobs, Opts::default());
    // в файле — другой адрес (мёртвый): проверка идёт по форме, не по сохранённому
    let mut saved = e.settings_file();
    saved["IntraserviceBaseUrl"] = "http://127.0.0.1:9/".into();
    fs::write(e.dir.join("settings.json"), serde_json::to_string(&saved).unwrap()).unwrap();
    let before = e.listing();
    e.gear();
    e.typed(|w| {
        w.set_base_url(e.url.as_str().into());
        w.set_login(" formlogin ".into());
        w.set_password("typed".into());
    });
    e.app.settings.invoke_check_connection();
    assert_eq!(e.check_text(), "Проверяю…", "сразу после нажатия");
    assert!(e.app.settings.get_checking(), "пока идёт запрос, кнопка занята");
    until(&e, "«Подключение есть»", || e.check_text() == "Подключение есть");
    assert!(!e.app.settings.get_checking(), "ответ пришёл — кнопка свободна");
    let header = |seen: &Seen, n: usize| seen.lock().unwrap()[n].to_lowercase();
    assert!(header(&e.seen, 0).starts_with("get /api/taskstatus "), "{}", header(&e.seen, 0));
    assert!(
        header(&e.seen, 0).contains(&format!("authorization: basic {}", base64_of("formlogin:typed").to_lowercase())),
        "логин и пароль формы"
    );

    // пароль не набран — сохранённый
    e.typed(|w| w.set_password(String::new().into()));
    e.app.settings.invoke_check_connection();
    assert_eq!(e.check_text(), "Проверяю…", "старый результат сброшен");
    until(&e, "второй «Подключение есть»", || requests(&e.seen) == 2 && e.check_text() == "Подключение есть");
    assert!(
        header(&e.seen, 1).contains(&format!("authorization: basic {}", base64_of("formlogin:AQAA").to_lowercase())),
        "сохранённый пароль"
    );

    // отказ сервера
    *e.mode.lock().unwrap() = Mode::Denied;
    e.app.settings.invoke_check_connection();
    assert_eq!(e.check_text(), "Проверяю…");
    until(&e, "«Не удалось: …»", || e.check_text() != "Проверяю…");
    assert_eq!(e.check_text(), DENIED);
    assert!(!e.app.settings.get_checking());

    assert_eq!(e.listing(), before, "проверка ничего не сохраняет");
    assert_eq!(e.applied.get(), 0, "и ничего не применяет");
    assert!(e.made.borrow().iter().all(|m| m.0 == e.url && m.1 == "formlogin"), "клиент — из значений формы: {:?}", e.made.borrow());
}

/// Ответ, запоздавший после правки, не показывается — ни успех, ни отказ.
fn a_stale_answer_after_an_edit_is_dropped(jobs: &Jobs) {
    for denied in [false, true] {
        let e = Env::open(&format!("stale-edit-{denied}"), jobs, Opts::default());
        e.gear();
        let gate = held_request(&e, denied);
        assert_eq!(e.check_text(), "Проверяю…");
        assert!(e.app.settings.get_checking());
        e.typed(|w| w.set_login("other".into()));
        let since = common::window::posted();
        gate.release.store(true, SeqCst);
        wait_for_the_answer(since);
        run_jobs(&e.jobs);
        let shown = e.check_text();
        assert!(shown != "Подключение есть" && !shown.starts_with("Не удалось"), "denied={denied}: устаревший ответ показан: «{shown}»");
        assert!(
            shown != "Проверяю…" || e.app.settings.get_checking(),
            "denied={denied}: «Проверяю…» без запроса — кнопка свободна, а текст врёт"
        );
        assert!(!e.app.settings.get_checking(), "denied={denied}: ответ отброшен — кнопка снова свободна");
        // после правки проверка идёт заново и показывает свой ответ
        *e.mode.lock().unwrap() = if denied { Mode::Denied } else { Mode::Fine };
        e.app.settings.invoke_check_connection();
        until(&e, "новый ответ", || e.check_text() == if denied { DENIED } else { "Подключение есть" });
    }
}

/// Окно закрыли (и открыли снова) до ответа — ответ не показывается в новой форме.
fn an_answer_after_the_window_was_closed_is_dropped(jobs: &Jobs) {
    let e = Env::open("stale-closed", jobs, Opts::default());
    e.gear();
    let gate = held_request(&e, false);
    e.app.settings.invoke_cancel();
    assert!(!e.visible());
    e.gear();
    assert_eq!((e.check_text(), e.app.settings.get_checking()), (String::new(), false), "свежая форма: без результата, кнопка свободна");
    let since = common::window::posted();
    gate.release.store(true, SeqCst);
    wait_for_the_answer(since);
    run_jobs(&e.jobs);
    assert_eq!((e.check_text(), e.app.settings.get_checking()), (String::new(), false), "ответ прежнего окна в новом не показан");
    assert_eq!(e.applied.get(), 0);
}

/// «Проверить подключение» берёт из формы только адрес, логин и пароль (`CheckAsync`): другое поле с ошибкой — не помеха.
fn the_connection_check_ignores_unrelated_invalid_fields(jobs: &Jobs) {
    let e = Env::open("check-other-field", jobs, Opts::default());
    e.gear();
    e.typed(|w| {
        w.set_base_url(e.url.as_str().into());
        w.set_login("me".into());
        w.set_password("typed".into());
        w.set_wip_limit(String::new().into()); // лимит пуст — «Сохранить» отказал бы, проверке он ни к чему
    });
    assert!(!e.errors()[3].is_empty(), "поле лимита с ошибкой — исходное условие");
    e.app.settings.invoke_check_connection();
    until(&e, "«Подключение есть»", || e.check_text() == "Подключение есть" || e.check_text().starts_with("Не удалось"));
    assert_eq!(e.check_text(), "Подключение есть", "чужое поле с ошибкой проверку не отменяет");
    assert_eq!(requests(&e.seen), 1, "запрос ушёл");
}

/// Доска только для чтения: шестерёнка есть, «Сохранить» говорит, почему не пишет, и не пишет.
fn the_read_only_board_refuses_to_save(jobs: &Jobs) {
    let e = Env::open("readonly", jobs, Opts { writable: false, ..Opts::default() });
    let before = e.listing();
    e.gear();
    assert!(e.visible(), "шестерёнка и на доске только для чтения");
    assert_eq!(e.texts()[3], "5");
    e.typed(|w| w.set_wip_limit("9".into()));
    e.app.settings.invoke_save();
    let error = e.app.settings.get_save_error().to_string();
    assert!(error.starts_with(NOT_SAVED) && error.len() > NOT_SAVED.len(), "причина после двоеточия: «{error}»");
    assert!(e.visible(), "{WINDOW_NOT_OPEN}");
    assert_eq!(e.listing(), before, "доска для чтения не пишет");
    assert_eq!(e.applied.get(), 0);
    assert!(e.hints().contains(&"лимит 5".to_string()));
}

/// Клавиша в окне настроек (с Ctrl, если `ctrl`): нажать и отпустить.
fn press(window: &slint::Window, text: &str, ctrl: bool) {
    if ctrl {
        window.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: text.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: text.into() });
    if ctrl {
        window.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
    }
    slint::platform::update_timers_and_animations();
}

/// Фокус с первого поля (хоткей) на `n` полей дальше по Tab.
fn tab_to(w: &ticketboard::SettingsWindow, n: usize) {
    w.invoke_focus_first();
    for _ in 0..n {
        press(w.window(), &slint::SharedString::from(Key::Tab), false);
    }
}

/// Набранный пароль не уходит в буфер: ни Ctrl+C, ни Ctrl+X (и на русской раскладке — Ctrl+С, Ctrl+Ч), ни меню правой
/// кнопки (у `LineEdit` в нём «Копировать»): буфер попадает в историю Windows (Win+V) и в облако. C# — WPF-UI PasswordBox.
/// Вставить в поле пароля можно. Буфер проверяется вставкой: логин скопирован, после попыток с паролем в логин
/// вставляется он же, а в поле пароля — логин.
fn the_password_is_not_copied(jobs: &Jobs) {
    let e = Env::open("password-copy", jobs, Opts::default());
    e.gear();
    let w = &e.app.settings;
    let win = w.window();
    // у окна без размера фокус по Tab никуда не идёт (Slint обходит только видимое)
    win.set_size(slint::PhysicalSize::new(560, 2000));
    // сколько раз Tab от хоткея до логина — найдено набором, а не посчитано: полей над ним становится больше
    let to_login = (1..30)
        .find(|n| {
            tab_to(w, *n);
            press(win, "ю", false);
            w.get_login() != "me"
        })
        .expect("до поля логина доходит Tab");
    w.set_login("me".into());
    tab_to(w, to_login);
    press(win, "a", true);
    press(win, "c", true);
    tab_to(w, to_login + 1);
    for c in "секрет1".chars() {
        press(win, &c.to_string(), false);
    }
    assert_eq!(w.get_password(), "секрет1", "фокус в поле пароля (следующее после логина)");
    for key in ["c", "x", "с", "ч", "С", "Ч"] {
        press(win, "a", true);
        press(win, key, true);
        assert_eq!(w.get_password(), "секрет1", "Ctrl+{key}: пароль в поле остался");
    }
    tab_to(w, to_login);
    press(win, "a", true);
    press(win, "v", true);
    assert_eq!(w.get_login(), "me", "в буфере по-прежнему логин — пароль туда не попал");
    tab_to(w, to_login + 1);
    press(win, "a", true);
    press(win, "v", true);
    assert_eq!(w.get_password(), "me", "вставить в поле пароля можно (и буфер в проверке настоящий)");
    // меню правой кнопки: у `LineEdit` оно всегда есть и копирует выделенное — поле пароля не `LineEdit`
    let markup = common::markup();
    let at = markup.find("text <=> root.password;").expect("поле пароля в разметке");
    let opener = markup[..at].rfind('{').map(|i| markup[..i].trim_end()).unwrap_or("");
    let element = opener.rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
    assert_ne!(element, "LineEdit", "поле пароля — без меню «Копировать»");
}

/// Два списка «Какие»/«Вложения»: порядок строк — как у C# `SettingsViewModel.ReachChoices` (Mine, Closed, All) и
/// `AttachmentChoices` (Mine, All, None) (`SettingsViewModel.cs` ~83-96); окно открывается на сохранённом, выбор строки пишется
/// в `settings.json` именем перечисления.
fn the_two_lists_follow_the_csharp_order(jobs: &Jobs) {
    for (i, (name, index)) in [("Mine", 0), ("Closed", 1), ("All", 2)].into_iter().enumerate() {
        let e = Env::open(&format!("reach-open-{i}"), jobs, Opts { reach: name, ..Opts::default() });
        e.gear();
        assert_eq!(e.app.settings.get_reach_index(), index, "сохранён охват {name} — строка {index}");
        // выбор строки и «Сохранить»: имя в файле
        let e = Env::open(&format!("reach-save-{i}"), jobs, Opts { reach: "Mine", ..Opts::default() });
        e.gear();
        e.typed(|w| w.set_reach_index(index));
        e.app.settings.invoke_save();
        assert_eq!(e.settings_file()["AutoExportReach"], name, "строка {index} — охват {name}");
    }
    for (i, (name, index)) in [("Mine", 0), ("All", 1), ("None", 2)].into_iter().enumerate() {
        let e = Env::open(&format!("att-open-{i}"), jobs, Opts { attachments: name, ..Opts::default() });
        e.gear();
        assert_eq!(e.app.settings.get_attachments_index(), index, "сохранены вложения {name} — строка {index}");
        let e = Env::open(&format!("att-save-{i}"), jobs, Opts { attachments: "Mine", ..Opts::default() });
        e.gear();
        e.typed(|w| w.set_attachments_index(index));
        e.app.settings.invoke_save();
        assert_eq!(e.settings_file()["KnowledgeAttachments"], name, "строка {index} — вложения {name}");
    }
}

/// «Молчат, дней» (своё поле, у C# его нет): открытое окно показывает сохранённое, без поля в файле — пять.
fn the_silence_threshold_is_shown_as_saved(jobs: &Jobs) {
    let e = Env::open("silent-fill", jobs, Opts::default());
    e.gear();
    assert_eq!(e.app.settings.get_silent_days(), "12", "сохранённый порог");
    assert_eq!(e.app.settings.get_silent_days_error(), "");
    let e = Env::open("silent-default", jobs, Opts { silent: None, ..Opts::default() });
    e.gear();
    assert_eq!(e.app.settings.get_silent_days(), "5", "поля в файле нет — пять дней");
}

/// Поле — сразу после «Просрочена через, дней»: пятый Tab от хоткея (регулярка, «скрывать», лимит, «просрочена», «молчат»).
fn the_silence_field_is_right_after_the_overdue_one(jobs: &Jobs) {
    let e = Env::open("silent-place", jobs, Opts::default());
    e.gear();
    let w = &e.app.settings;
    let win = w.window();
    win.set_size(slint::PhysicalSize::new(560, 2000));
    tab_to(w, 5);
    press(win, "a", true);
    press(win, "7", false);
    assert_eq!(w.get_silent_days(), "7", "набранное после «Просрочена» — в «Молчат, дней»");
    assert_eq!(w.get_overdue_days(), "4", "«Просрочена» не тронута");
}

/// Неверный порог: ошибка под полем по мере набора, «Сохранить» отказывает и ничего не пишет; 1 и 90 верны.
fn a_wrong_silence_threshold_is_refused(jobs: &Jobs) {
    let e = Env::open("silent-errors", jobs, Opts::default());
    e.gear();
    let before = e.listing();
    for bad in ["0", "91", "пять", ""] {
        e.typed(|w| w.set_silent_days(bad.into()));
        assert_eq!(e.app.settings.get_silent_days_error(), "Целое число от 1 до 90", "«{bad}»");
        e.app.settings.invoke_save();
        assert_eq!(e.app.settings.get_save_error(), FIX_FIELDS, "«{bad}»: не сохраняет");
        assert!(e.visible(), "«{bad}»: окно открыто");
        assert_eq!(e.listing(), before, "«{bad}»: ничего не записано");
    }
    for good in ["1", "90"] {
        e.typed(|w| w.set_silent_days(good.into()));
        assert_eq!(e.app.settings.get_silent_days_error(), "", "«{good}»");
    }
    assert_eq!(e.applied.get(), 0);
}

/// Набранный порог — в settings.json и в работу; следующее открытие показывает его.
fn the_silence_threshold_is_saved_and_applied(jobs: &Jobs) {
    let e = Env::open("silent-save", jobs, Opts::default());
    e.gear();
    e.typed(|w| w.set_silent_days("21".into()));
    e.app.settings.invoke_save();
    assert!(!e.visible(), "сохранили — окно закрыто");
    assert_eq!(e.settings_file()["SilentDays"], 21, "записано");
    assert_eq!(read_settings(&e.dir).0.silent_days, 21);
    assert_eq!(e.applied.get(), 1, "применено");
    e.gear();
    assert_eq!(e.app.settings.get_silent_days(), "21", "открыли снова");
}

// ---------- «Сообщать о новых версиях» ----------

const UPDATES: &str = "Сообщать о новых версиях";

/// Открытое окно показывает сохранённое; поля в файле нет — включено.
fn the_update_switch_is_shown_as_saved(jobs: &Jobs) {
    for (tag, saved, shown) in [("updates-default", None, true), ("updates-on", Some(true), true), ("updates-off", Some(false), false)] {
        let e = Env::open(tag, jobs, Opts { check_updates: saved, ..Opts::default() });
        e.gear();
        assert_eq!(e.app.settings.get_check_updates(), shown, "сохранено {saved:?}: галочка «{UPDATES}»");
    }
}

/// Галочка в окне есть, щелчок по ней меняет значение.
fn the_update_switch_is_a_checkbox_of_the_window(jobs: &Jobs) {
    let e = Env::open("updates-box", jobs, Opts { check_updates: Some(false), ..Opts::default() });
    e.gear();
    let w = &e.app.settings;
    w.window().set_size(slint::PhysicalSize::new(560, 3000));
    slint::platform::update_timers_and_animations();
    assert_eq!(look::find(w, UPDATES, look::Role::Checkbox).len(), 1, "в окне «Настройки» есть галочка «{UPDATES}»");
    look::click(w.window(), w, UPDATES, look::Role::Checkbox);
    assert!(w.get_check_updates(), "щелчок по галочке включает «{UPDATES}»");
}

/// «Сохранить» пишет выбранное в settings.json и применяет; следующее открытие показывает его.
fn the_update_switch_is_saved_and_applied(jobs: &Jobs) {
    for (tag, saved, chosen) in [("updates-save-off", true, false), ("updates-save-on", false, true)] {
        let e = Env::open(tag, jobs, Opts { check_updates: Some(saved), ..Opts::default() });
        e.gear();
        e.typed(|w| w.set_check_updates(chosen));
        e.app.settings.invoke_save();
        assert!(!e.visible(), "сохранили — окно закрыто");
        assert_eq!(e.settings_file()["CheckUpdates"], chosen, "записано в settings.json");
        assert_eq!(read_settings(&e.dir).0.check_updates, chosen);
        assert_eq!(e.applied.get(), 1, "применено");
        e.gear();
        assert_eq!(e.app.settings.get_check_updates(), chosen, "открыли снова");
    }
}

// ---------- «Читать текст на снимках» (1.12.0) ----------

const PICTURES: &str = "Читать текст на скриншотах";
const PUSH_ITSELF: &str = "Отправлять базу в GitHub сами";

/// Окно открыто и так высоко, что видны все галочки.
fn tall(e: &Env) -> &ticketboard::SettingsWindow {
    e.gear();
    let w = &e.app.settings;
    w.window().set_size(slint::PhysicalSize::new(560, 3000));
    slint::platform::update_timers_and_animations();
    w
}

fn ticked(w: &ticketboard::SettingsWindow, name: &str) -> bool {
    look::one(w, name, look::Role::Checkbox).accessible_checked().unwrap_or(false)
}

/// Галочка показывает сохранённое; поля в файле нет — читать.
fn the_picture_switch_is_shown_as_saved(jobs: &Jobs) {
    for (tag, saved, shown) in [("pictures-default", None, true), ("pictures-on", Some(true), true), ("pictures-off", Some(false), false)] {
        let e = Env::open(tag, jobs, Opts { image_text: saved, ..Opts::default() });
        let w = tall(&e);
        assert_eq!(w.get_knowledge_image_text(), shown, "сохранено {saved:?}");
        assert_eq!(ticked(w, PICTURES), shown, "сохранено {saved:?}: галочка «{PICTURES}»");
    }
}

fn the_picture_switch_is_in_the_knowledge_section(jobs: &Jobs) {
    let e = Env::open("pictures-place", jobs, Opts::default());
    let w = tall(&e);
    let y = |name: &str| look::place(w, name, look::Role::Checkbox).y;
    assert!(y(PUSH_ITSELF) < y(PICTURES) && y(PICTURES) < y(UPDATES), "после «{PUSH_ITSELF}», до «{UPDATES}»");
}

/// Щелчок, «Сохранить» — записано, применено, при следующем открытии показано.
fn the_picture_switch_is_saved_and_applied(jobs: &Jobs) {
    for (tag, saved) in [("pictures-save-off", true), ("pictures-save-on", false)] {
        let e = Env::open(tag, jobs, Opts { image_text: Some(saved), ..Opts::default() });
        let w = tall(&e);
        look::click(w.window(), w, PICTURES, look::Role::Checkbox);
        assert_eq!(w.get_knowledge_image_text(), !saved, "щелчок переключает");
        w.invoke_save();
        assert!(!e.visible(), "сохранили — окно закрыто");
        assert_eq!(e.settings_file()["KnowledgeImageText"], !saved, "записано в settings.json");
        assert_eq!(read_settings(&e.dir).0.knowledge_image_text, !saved);
        assert_eq!(e.applied.get(), 1, "применено");
        e.gear();
        assert_eq!(e.app.settings.get_knowledge_image_text(), !saved, "открыли снова");
    }
}

// ---------- «Диагностика» (1.23.0) ----------

const REPORT: &str = "Класть в базу отчёт о работе программы";

/// Нового поля в файле нет — включено. Щелчок, «Сохранить» — записано и показано при следующем открытии.
fn the_report_switch_is_shown_saved_and_applied(jobs: &Jobs) {
    let e = Env::open("report-switch", jobs, Opts::default());
    let w = tall(&e);
    assert!(ticked(w, REPORT), "по умолчанию — класть");
    assert!(look::place(w, UPDATES, look::Role::Checkbox).y < look::place(w, REPORT, look::Role::Checkbox).y, "свой раздел — последним");
    for left in [false, true] {
        look::click(w.window(), w, REPORT, look::Role::Checkbox);
        w.invoke_save();
        assert_eq!((e.visible(), e.settings_file()["DiagnosticsReport"].as_bool()), (false, Some(left)));
        e.gear();
        assert_eq!(ticked(w, REPORT), left, "открыли снова");
    }
}

#[test]
fn the_settings_window() {
    let (windows, jobs) = install();
    let mut failed: Vec<String> = Vec::new();
    let mut section = |name: &str, run: &dyn Fn()| {
        if let Err(e) = catch_unwind(AssertUnwindSafe(run)) {
            let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failed.push(format!("--- {name}\n{text}"));
        }
    };
    section("поля из сохранённых настроек", &|| opens_filled_from_the_saved_settings(&jobs));
    section("ошибки при наборе, «Сохранить» с ошибкой", &|| {
        typing_shows_the_errors_and_save_refuses(&jobs)
    });
    section("удачное сохранение", &|| a_valid_save_writes_applies_and_closes(&jobs));
    section("сбой записи", &|| a_failed_write_says_why_and_applies_nothing(&jobs));
    section("«Отмена» и Esc", &|| cancel_and_escape_write_nothing(&jobs));
    section("второе открытие", &|| a_second_open_is_the_same_window(&jobs, &windows));
    section("проверка подключения: до запроса", &|| the_connection_check_refuses_before_asking(&jobs));
    section("проверка подключения: ответы", &|| the_connection_check_asks_with_the_form_values(&jobs));
    section("проверка подключения: чужое поле с ошибкой", &|| {
        the_connection_check_ignores_unrelated_invalid_fields(&jobs)
    });
    section("проверка подключения: ответ после правки", &|| {
        a_stale_answer_after_an_edit_is_dropped(&jobs)
    });
    section("проверка подключения: ответ после закрытия", &|| {
        an_answer_after_the_window_was_closed_is_dropped(&jobs)
    });
    section("доска только для чтения", &|| the_read_only_board_refuses_to_save(&jobs));
    section("пароль не копируется", &|| the_password_is_not_copied(&jobs));
    section("списки «Какие» и «Вложения»", &|| the_two_lists_follow_the_csharp_order(&jobs));
    section("«Молчат, дней»: сохранённое", &|| the_silence_threshold_is_shown_as_saved(&jobs));
    section("«Молчат, дней»: место поля", &|| the_silence_field_is_right_after_the_overdue_one(&jobs));
    section("«Молчат, дней»: ошибки", &|| a_wrong_silence_threshold_is_refused(&jobs));
    section("«Молчат, дней»: сохранение", &|| the_silence_threshold_is_saved_and_applied(&jobs));
    section("«Новые версии»: сохранённое", &|| the_update_switch_is_shown_as_saved(&jobs));
    section("«Новые версии»: галочка", &|| the_update_switch_is_a_checkbox_of_the_window(&jobs));
    section("«Новые версии»: сохранение", &|| the_update_switch_is_saved_and_applied(&jobs));
    section("«Текст на скриншотах»: сохранённое", &|| the_picture_switch_is_shown_as_saved(&jobs));
    section("«Текст на скриншотах»: место", &|| the_picture_switch_is_in_the_knowledge_section(&jobs));
    section("«Текст на скриншотах»: сохранение", &|| the_picture_switch_is_saved_and_applied(&jobs));
    section("«Диагностика»: отчёт в базу", &|| the_report_switch_is_shown_saved_and_applied(&jobs));
    assert!(failed.is_empty(), "не прошли разделы:\n{}", failed.join("\n"));
}
