//! Окно поиска показывает текст заявки так, как его получит агент (`export::build`), и «Копировать» кладёт его в буфер
//! (`SearchViewModel.ShowPreviewAsync`/`ContextAsync`/`TextOfAsync`/`Copy`/`ApplySettings`, карточка 4.1-3). Ожидаемый
//! текст берётся вызовом `build` (тот же поддельный сервер, та же строка, ссылка и контекст), без строки `exported:` с
//! обеих сторон — у неё свой момент. Платформа Slint ставится один раз на процесс, поэтому проверка одна; каждый
//! сценарий — со своим окном и своим сервером и под `catch_unwind`: упавший не прячет следующий.

mod common;

use chrono::DateTime;
use common::window::Jobs;
use common::{Reply, serve_paths};
use slint::Model;
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticketboard::app::App;
use ticketboard::export::{AttachmentScope, Context, build};
use ticketboard::intraservice::{Client, Date, parse};
use ticketboard::rules::ClosedNames;

// ---------- сервер ----------

const CHANGED_A: &str = "2026-10-14T12:00:00+03:00";
const CHANGED_B: &str = "2026-10-15T09:30:00+03:00";
const NO_CLIENT: &str = "API не настроен: трей → Настройки…";

/// Что делает сервер сейчас: переключатели сценария.
struct World {
    /// Карточки не отвечают, пока флаг поднят (только окну; расчёт ожидаемого текста идёт мимо).
    hold: AtomicBool,
    card_down: AtomicBool,
    life_down: AtomicBool,
    me_down: AtomicBool,
    /// В строках списка нет «Changed» (сервер его не прислал): «не менялась» не доказать.
    no_changed: AtomicBool,
    /// Время изменения заявок («Changed») — и в списке, и в карточке.
    changed: Mutex<String>,
    /// Сколько строк в списке поиска (900, 901, …); по умолчанию две.
    rows: AtomicUsize,
    /// Запросов карточки от окна пришло / отвечено.
    card_in: AtomicUsize,
    card_done: AtomicUsize,
}

impl World {
    fn new() -> World {
        World {
            hold: AtomicBool::new(false),
            card_down: AtomicBool::new(false),
            life_down: AtomicBool::new(false),
            me_down: AtomicBool::new(false),
            no_changed: AtomicBool::new(false),
            changed: Mutex::new(CHANGED_A.into()),
            rows: AtomicUsize::new(2),
            card_in: AtomicUsize::new(0),
            card_done: AtomicUsize::new(0),
        }
    }

    fn changed(&self) -> String {
        self.changed.lock().unwrap().clone()
    }

    /// Список поиска: две заявки, у обеих одно время изменения. Описание — длинное, в строке списка: текст для агента
    /// берёт его из строки (`WithDetails` у C# оставляет описание строки), и итог копирования перевалит за тысячу знаков.
    /// В конце описания — смайлик вне BMP: в UTF-16 он два знака, в `char` один.
    fn list(&self) -> String {
        let changed = if self.no_changed.load(Ordering::SeqCst) { String::new() } else { format!(r#""Changed":"{}","#, self.changed()) };
        let description = "Длинное описание заявки, чтобы текст перевалил за тысячу знаков. ".repeat(30) + "\u{1f600}";
        let row = |id: i32| {
            format!(r#"{{"Id":{id},"Name":"Заявка {id}","StatusId":31,"Creator":"Петров Пётр",{changed}"Description":"{description}"}}"#)
        };
        let n = self.rows.load(Ordering::SeqCst);
        let rows: Vec<String> = (900..900 + n as i32).map(row).collect();
        format!(
            r#"{{"Tasks":[{}],"Statuses":[{{"Id":31,"Name":"Открыта"}}],"Paginator":{{"Count":{n},"Page":1,"PageCount":1}}}}"#,
            rows.join(",")
        )
    }

    /// Карточка с длинным описанием: текст заведомо длиннее тысячи знаков (разделитель тысяч в итоге).
    fn card(&self, id: i32) -> String {
        let description = "Длинное описание заявки, чтобы текст перевалил за тысячу знаков. ".repeat(30);
        format!(
            r#"{{"Task":{{"Id":{id},"Name":"Тема из карточки {id}","StatusName":"Открыта","Creator":"Петров Пётр","Created":"2026-10-14T11:00:00+03:00","Changed":"{}","ServiceName":"Печать","Description":"{description}"}}}}"#,
            self.changed()
        )
    }

    /// История заявки: «Я Сам» (№ 7, как в «кто я») закрыл её с комментарием — в тексте есть роль и закрытие.
    fn life(&self) -> &'static str {
        r#"{"TaskLifetimes":[{"Comments":"Готово, закрываю.","IsPublic":true,"Date":"2026-10-02T14:30:00","EditorId":7,"Editor":"Я Сам","StatusId":28},{"Date":"2026-10-02T14:00:48","EditorId":40800,"Editor":"Иванов Иван Иванович","StatusId":31}],"Statuses":[{"Id":31,"Name":"Открыта"},{"Id":28,"Name":"Закрыта"}],"Paginator":{"Count":2,"Page":1,"PageCount":1,"PageSize":50,"CountOnPage":2,"HasNextPage":null}}"#
    }

    /// `counted` — запрос от окна: его считают и его держат; расчёт ожидаемого текста идёт мимо.
    fn answer(&self, path: &str, counted: bool) -> Reply {
        if path == "/api/user?getcurrentuserinfo=true" {
            return if self.me_down.load(Ordering::SeqCst) {
                Reply::new(503, "text/plain", "")
            } else {
                Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#)
            };
        }
        if let Some(rest) = path.strip_prefix("/api/task/") {
            let id: i32 = rest.split('?').next().unwrap_or("").parse().unwrap_or(0);
            if counted {
                self.card_in.fetch_add(1, Ordering::SeqCst);
                let until = Instant::now() + Duration::from_secs(20);
                while self.hold.load(Ordering::SeqCst) && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                }
                self.card_done.fetch_add(1, Ordering::SeqCst);
            }
            return if self.card_down.load(Ordering::SeqCst) {
                Reply::new(404, "text/plain", "нет такой")
            } else {
                Reply::json(&self.card(id))
            };
        }
        if path.starts_with("/api/tasklifetime?") {
            return if self.life_down.load(Ordering::SeqCst) {
                Reply::new(500, "text/plain", "история упала")
            } else {
                Reply::json(self.life())
            };
        }
        if path.starts_with("/api/task?") {
            return Reply::json(&self.list());
        }
        if path == "/api/taskstatus" {
            return Reply::json("[]");
        }
        Reply::new(404, "text/plain", "мимо")
    }
}

// ---------- окно ----------

struct Env {
    app: App,
    jobs: Jobs,
    world: Arc<World>,
    seen: Arc<Mutex<Vec<String>>>,
    url: String,
    /// Второй вход в тот же мир — только для расчёта ожидаемого текста.
    oracle_url: String,
    /// Что положили в буфер обмена, по порядку.
    clip: Rc<RefCell<Vec<String>>>,
    /// Буфер занят другой программой.
    clip_busy: Rc<Cell<bool>>,
}

fn client(url: &str, login: &str) -> Client {
    Client::new(url, login, "p", Duration::from_secs(10))
}

fn env(name: &str, jobs: &Jobs) -> Env {
    let world = Arc::new(World::new());
    let w = world.clone();
    let (url, seen) = serve_paths(move |p| w.answer(p, true));
    let w = world.clone();
    let (oracle_url, _) = serve_paths(move |p| w.answer(p, false));
    let dir = std::env::temp_dir().join(format!("tb-rs-finder-copy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), "[]").unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"WipLimit": 0, "IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#),
    )
    .unwrap();
    let app = App::open(&dir, false).unwrap();
    app.use_client(Some(client(&url, "me")));
    let clip = Rc::new(RefCell::new(Vec::new()));
    let clip_busy = Rc::new(Cell::new(false));
    let (c, b) = (clip.clone(), clip_busy.clone());
    app.use_clipboard(move |text| {
        if b.get() {
            return false;
        }
        c.borrow_mut().push(text.to_string());
        true
    });
    Env { app, jobs: jobs.clone(), world, seen, url, oracle_url, clip, clip_busy }
}

/// Целое с разделителем тысяч U+00A0 (`ToString("N0")` у ru-RU).
fn n0(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

/// Текст без строки `exported:` — у неё свой момент у каждой стороны.
fn plain(text: &str) -> String {
    text.split('\n').filter(|l| !l.starts_with("exported: ")).collect::<Vec<_>>().join("\n")
}

fn exported() -> Date {
    DateTime::parse_from_rfc3339("2026-11-17T10:00:00+03:00").unwrap()
}

/// Итог «Копировать»: одна заявка, N — длина текста в UTF-16.
fn summary(text: &str) -> String {
    format!("В буфере обмена — заявок: 1, {} символов. Вставьте в чат.", n0(text.encode_utf16().count()))
}

impl Env {
    fn count(&self, prefix: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|p| p.starts_with(prefix)).count()
    }

    fn requests(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    fn pump(&self) {
        let pending = std::mem::take(&mut *self.jobs.lock().unwrap());
        for job in pending {
            job();
        }
    }

    /// Выполнять ответы потоков, пока не выполнится условие (до 8 с), иначе — упасть с названием условия.
    #[track_caller]
    fn wait(&self, what: &str, done: impl Fn() -> bool) {
        common::window::wait_for(&self.jobs, what, Duration::from_secs(8), done);
    }

    /// Ждать, пока значение не станет таким; не стало — упасть, показав, что есть вместо него.
    #[track_caller]
    fn wait_is(&self, what: &str, get: impl Fn() -> String, want: &str) {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            self.pump();
            if get() == want || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
        assert_eq!(get(), want, "{what}");
    }

    /// Выполнить ответы потоков, пока не выполнится хотя бы один: ответ, который не меняет окна, виден только так.
    #[track_caller]
    fn pump_one(&self, what: &str) {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            let pending = std::mem::take(&mut *self.jobs.lock().unwrap());
            let ran = !pending.is_empty();
            for job in pending {
                job();
            }
            if ran {
                return;
            }
            assert!(Instant::now() < until, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(10));
            slint::platform::update_timers_and_animations();
        }
    }

    /// Быстрый поиск с доски: окно показано, список из двух заявок на месте.
    #[track_caller]
    fn find(&self) {
        let f = &self.app.finder;
        self.app.window.invoke_server_search("слово".into());
        let n = self.world.rows.load(Ordering::SeqCst);
        self.wait("список поиска", || f.get_rows().row_count() == n && !f.get_busy());
        // справочники окна читаются рядом со списком (типы и фильтры в этом мире — 404, их не прочитали — это подпись):
        // пока их ответы не доставлены, они лежали бы в очереди окна и попали бы под счёт «поздних ответов»
        self.wait("справочники окна", || !f.get_reference_notes().is_empty());
    }

    /// Поиск ещё раз по тем же условиям.
    #[track_caller]
    fn find_again(&self) {
        let f = &self.app.finder;
        let before = self.count("/api/task?");
        let n = self.world.rows.load(Ordering::SeqCst);
        f.invoke_search();
        self.wait("список поиска ещё раз", || {
            self.count("/api/task?") > before && f.get_rows().row_count() == n && !f.get_busy()
        });
    }

    /// Просмотр выбранной заявки пришёл: не занят и что-то показано.
    #[track_caller]
    fn wait_preview(&self) {
        let f = &self.app.finder;
        self.wait("просмотр", || !f.get_preview_busy() && !f.get_preview_text().is_empty());
    }

    fn preview(&self) -> String {
        self.app.finder.get_preview_text().to_string()
    }

    fn message(&self) -> String {
        self.app.finder.get_work_message().to_string()
    }

    /// Текст заявки, как его собирает `build` (тот же мир, строка из списка, ссылка и контекст — «я» и закрытые названия).
    fn agent_text(&self, id: i32) -> String {
        let c = client(&self.oracle_url, "me");
        let page = parse::search(&self.world.list()).expect("список");
        let row = page.found.into_iter().find(|r| r.id == id).expect("строка");
        let closed = ["Выполнена", "Ожидание ответа с автозакрытием", "Закрыта", "Отменена"].map(String::from);
        let context = Context { me: c.get_current_user().ok(), closed: ClosedNames::new(&closed), attachments: AttachmentScope::None };
        let url = format!("{}/Task/View/{id}", self.url.trim_end_matches('/'));
        build(&c, &row, &url, &context, &exported()).expect("build собрал текст")
    }

    /// Ошибки, какими их говорит клиент: карточки и страницы истории.
    fn card_error(&self) -> String {
        client(&self.oracle_url, "me").get_task(900).map(|_| ()).expect_err("карточка должна не читаться")
    }

    fn life_error(&self) -> String {
        client(&self.oracle_url, "me").get_lifetime_page(900, 1).map(|_| ()).expect_err("история должна не читаться")
    }

    fn other_client(&self) -> Option<Client> {
        Some(client(&self.url, "other"))
    }
}

type Scenario<'a> = (&'a str, fn(&Jobs));

// ---------- сценарии ----------

/// 1. Выбрали строку: в просмотре — текст для агента; пока читается — занято.
fn preview_shows_the_agent_text(jobs: &Jobs) {
    let e = env("preview", jobs);
    let want = plain(&e.agent_text(900));
    e.find();
    e.world.hold.store(true, Ordering::SeqCst);
    e.app.finder.invoke_select(0);
    assert!(e.app.finder.get_preview_busy(), "пока заявка читается — «читаю заявку…»");
    e.world.hold.store(false, Ordering::SeqCst);
    e.wait_preview();
    assert_eq!(plain(&e.preview()), want, "просмотр — текст для агента, как собирает `build`");
    assert!(!e.preview().is_empty() && !want.is_empty(), "текст не пуст");
    // «я» (№ 7) писал в истории — роль; закрыта по названию из настроек — закрытие с комментарием
    assert!(e.preview().contains(r#"my_role: "участник""#), "роль «участник» из «кто я»: {}", e.preview());
    assert!(e.preview().contains("closing_comment: \"Готово"), "закрытие по названию «Закрыта» из настроек: {}", e.preview());
}

/// 2. «Кто я» спрашивается один раз на клиента; сменили клиента — спросили снова.
fn who_am_i_is_asked_once_per_client(jobs: &Jobs) {
    let e = env("me-once", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.app.finder.invoke_select(1);
    e.wait("просмотр второй заявки", || {
        e.app.finder.get_preview_title().contains("901") && !e.app.finder.get_preview_busy()
    });
    e.wait("текст второй заявки", || e.preview().contains("901"));
    assert_eq!(e.count("/api/user?getcurrentuserinfo"), 1, "два просмотра — один вопрос «кто я»");
    e.app.use_client(e.other_client());
    e.find();
    e.app.finder.invoke_select(0);
    e.wait("текст после смены клиента", || e.preview().contains("900"));
    assert_eq!(e.count("/api/user?getcurrentuserinfo"), 2, "другой клиент — спросили снова");
}

/// 2б. «Кто я» не ответил: текст всё равно пришёл, без роли, ошибки в окне нет.
fn text_comes_without_who_am_i(jobs: &Jobs) {
    let e = env("me-down", jobs);
    e.world.me_down.store(true, Ordering::SeqCst);
    let want = plain(&e.agent_text(900));
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    assert_eq!(plain(&e.preview()), want, "текст пришёл и без «кто я»");
    assert!(!e.preview().contains("my_role:"), "роли нет: {}", e.preview());
    assert!(e.preview().contains("closing_comment: \"Готово"), "закрытие в тексте и без «кто я»: {}", e.preview());
    assert!(e.count("/api/user?getcurrentuserinfo") >= 1, "«кто я» спрашивали");
}

/// 3. Карточка не читается: просмотр — «Не удалось прочитать заявку:» и текст ошибки клиента.
fn unreadable_card_is_told_in_the_preview(jobs: &Jobs) {
    let e = env("card-404", jobs);
    e.world.card_down.store(true, Ordering::SeqCst);
    let error = e.card_error();
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    assert_eq!(e.preview(), format!("Не удалось прочитать заявку:\n{error}"));
}

/// 3б. Страница истории не читается: то же.
fn unreadable_history_is_told_in_the_preview(jobs: &Jobs) {
    let e = env("life-500", jobs);
    e.world.life_down.store(true, Ordering::SeqCst);
    let error = e.life_error();
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    assert_eq!(e.preview(), format!("Не удалось прочитать заявку:\n{error}"));
}

/// 4. «Копировать» доступна: нет выбранной — нет; выбрана — да; идёт копирование — нет.
fn copy_is_available_by_state(jobs: &Jobs) {
    let e = env("can-copy", jobs);
    let f = &e.app.finder;
    e.find();
    assert!(!f.get_can_copy(), "ничего не выбрано — копировать нечего");
    e.world.hold.store(true, Ordering::SeqCst);
    f.invoke_select(0);
    assert!(f.get_can_copy(), "строка выбрана — копировать можно");
    f.invoke_copy();
    assert!(!f.get_can_copy(), "идёт копирование — кнопка недоступна");
    e.world.hold.store(false, Ordering::SeqCst);
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    let copied = e.clip.borrow()[0].clone();
    e.wait_is("итог копирования", || e.message(), &summary(&copied));
    assert!(f.get_can_copy(), "копирование кончилось — кнопка снова доступна");
}

/// 5. Копирование после просмотра: в буфере ровно показанный текст, новых запросов нет, итог с разделителем тысяч.
fn copy_after_the_preview_reuses_it(jobs: &Jobs) {
    let e = env("copy-after", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    let shown = e.preview();
    let (cards, lives) = (e.count("/api/task/"), e.count("/api/tasklifetime"));
    e.app.finder.invoke_copy();
    e.wait_is("итог копирования", || e.message(), &summary(&shown));
    assert_eq!(*e.clip.borrow(), vec![shown.clone()], "в буфере — ровно показанный текст");
    assert_eq!((e.count("/api/task/"), e.count("/api/tasklifetime")), (cards, lives), "прочитанное повторно не читается");
    assert!(shown.encode_utf16().count() >= 1000, "в проверке текст длиннее тысячи знаков: разделитель тысяч виден");
    assert!(e.message().contains('\u{a0}'), "тысячи разделены неразрывным пробелом: {}", e.message());
}

/// 6. Копирование заявки, текст которой ещё не прочитан: «Готовлю текст…», потом буфер и итог.
fn copy_of_an_unread_row_reads_it(jobs: &Jobs) {
    let e = env("copy-unread", jobs);
    let want = plain(&e.agent_text(900));
    e.find();
    e.world.hold.store(true, Ordering::SeqCst);
    e.app.finder.invoke_select(0);
    e.app.finder.invoke_copy();
    assert_eq!(e.message(), "Готовлю текст: 0 из 1…", "текста ещё нет — идёт чтение");
    assert!(e.clip.borrow().is_empty(), "пока читается — буфер не тронут");
    e.world.hold.store(false, Ordering::SeqCst);
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    let put = e.clip.borrow()[0].clone();
    assert_eq!(plain(&put), want, "в буфере — текст для агента");
    e.wait_is("итог копирования", || e.message(), &summary(&put));
}

/// 6б. У строки другое «изменено» (поиск снова, сервер ответил другим временем): в буфере — текст по новому.
fn a_changed_row_is_read_again(jobs: &Jobs) {
    let e = env("copy-changed", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.app.finder.invoke_copy();
    e.wait("первый текст в буфере", || e.clip.borrow().len() == 1);
    *e.world.changed.lock().unwrap() = CHANGED_B.into();
    let want = plain(&e.agent_text(900));
    e.find_again();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.app.finder.invoke_copy();
    e.wait("второй текст в буфере", || e.clip.borrow().len() == 2);
    let put = e.clip.borrow()[1].clone();
    assert_eq!(plain(&put), want, "строка с новым «изменено» — текст по ней");
    assert_ne!(plain(&e.clip.borrow()[0]), plain(&put), "прежний текст не взят");
}

/// 7. Не прочиталась карточка: «Ничего не скопировано.» и первая ошибка, буфер не тронут.
fn failed_copy_puts_nothing(jobs: &Jobs) {
    let e = env("copy-fails", jobs);
    e.world.card_down.store(true, Ordering::SeqCst);
    let error = e.card_error();
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.app.finder.invoke_copy();
    e.wait_is("итог копирования", || e.message(), &format!("Ничего не скопировано.\nНе прочитались: 1. Первая ошибка — #900: {error}"));
    assert!(e.clip.borrow().is_empty(), "буфер не тронут");
}

/// 8. Буфер занят другой программой: сказано, нажать ещё раз; нажали — положено.
fn busy_clipboard_is_told(jobs: &Jobs) {
    let e = env("clip-busy", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.clip_busy.set(true);
    e.app.finder.invoke_copy();
    e.wait_is("сказано про занятый буфер", || e.message(), "Буфер обмена занят другой программой — нажмите «Копировать» ещё раз.");
    assert!(e.clip.borrow().is_empty(), "занятый буфер — ничего не положено");
    e.clip_busy.set(false);
    e.app.finder.invoke_copy();
    e.wait("текст в буфере со второго раза", || e.clip.borrow().len() == 1);
}

/// 9. Клиента нет: «Копировать» говорит его причину и ничего не спрашивает.
fn no_client_copy_says_why(jobs: &Jobs) {
    let e = env("no-client", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.app.use_client(None);
    let before = e.requests();
    e.app.finder.invoke_copy();
    assert_eq!(e.message(), NO_CLIENT);
    assert_eq!(e.requests(), before, "без клиента ничего не спрашивается");
    assert!(e.clip.borrow().is_empty());
}

/// 10. Клиента сменили, пока копируется: поздний ответ ни в буфер, ни в итог; сказано «Остановлено…».
fn client_change_stops_the_copy(jobs: &Jobs) {
    let e = env("copy-stop", jobs);
    e.find();
    e.world.hold.store(true, Ordering::SeqCst);
    e.app.finder.invoke_select(0);
    e.app.finder.invoke_copy();
    // оба запроса — просмотра и копирования: одного (просмотра) мало — рабочий копирования мог ещё не взять свою строку, и
    // «три отправки» ниже не набрались бы
    e.wait("запросы карточки просмотра и копирования ушли", || {
        e.world.card_in.load(Ordering::SeqCst) >= 2
    });
    e.app.use_client(e.other_client());
    assert_eq!(e.message(), "Остановлено, в буфер ничего не положено.");
    // поздние ответы — в очередь окна: просмотра, «ход» копирования и его итог (три отправки двух потоков); ничего не выполняя,
    // ждём именно их: окну (с выполнением) они дошли бы раньше проверки, и ей было бы не за что взяться. Потоки в пути —
    // только эти два, оба держит сервер, пока не отпустим (с двух, как было, итог копирования мог ещё не прийти)
    let since = common::window::posted();
    e.world.hold.store(false, Ordering::SeqCst);
    common::window::wait_posted("поздние ответы просмотра и копирования", since, 3, Duration::from_secs(8));
    e.pump_one("поздние ответы доставлены окну");
    assert!(e.clip.borrow().is_empty(), "поздний ответ буфер не тронул");
    assert_eq!(e.message(), "Остановлено, в буфер ничего не положено.", "итог поздним ответом не затёрт");
}

/// 11. «Кто я» не ответил в первый раз — спросили снова при следующем тексте, и роль появилась.
fn failed_who_am_i_is_asked_again(jobs: &Jobs) {
    let e = env("me-again", jobs);
    e.world.me_down.store(true, Ordering::SeqCst);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    assert!(!e.preview().contains("my_role:"), "«кто я» не ответил — роли нет: {}", e.preview());
    assert_eq!(e.count("/api/user?getcurrentuserinfo"), 1, "спросили один раз");
    e.world.me_down.store(false, Ordering::SeqCst);
    let want = plain(&e.agent_text(901));
    e.app.finder.invoke_select(1);
    e.wait("текст второй заявки", || e.preview().contains("901") && !e.app.finder.get_preview_busy());
    assert_eq!(e.count("/api/user?getcurrentuserinfo"), 2, "не ответил — спросили снова");
    assert_eq!(plain(&e.preview()), want, "текст второй заявки — с ролью");
    assert!(e.preview().contains(r#"my_role: "участник""#), "роль появилась: {}", e.preview());
}

/// 12. Копирование не удалось: кнопка снова доступна, и второе нажатие снова спрашивает карточку.
fn failed_copy_can_be_repeated(jobs: &Jobs) {
    let e = env("copy-again", jobs);
    let f = &e.app.finder;
    e.world.card_down.store(true, Ordering::SeqCst);
    let error = e.card_error();
    e.find();
    f.invoke_select(0);
    e.wait_preview();
    f.invoke_copy();
    let failure = format!("Ничего не скопировано.\nНе прочитались: 1. Первая ошибка — #900: {error}");
    e.wait_is("итог первой неудачи", || e.message(), &failure);
    assert!(f.get_can_copy(), "копирование не удалось — кнопка снова доступна");
    let cards = e.count("/api/task/");
    f.invoke_copy();
    assert_eq!(e.message(), "Готовлю текст: 0 из 1…", "второе нажатие началось");
    e.wait("карточку спросили снова", || e.count("/api/task/") > cards);
    e.wait_is("итог второй неудачи", || e.message(), &failure);
    assert!(f.get_can_copy(), "и после второй неудачи — доступна");
}

/// 12б. Клиента сменили посреди копирования: у новой выбранной строки кнопка доступна.
fn client_change_frees_the_copy_button(jobs: &Jobs) {
    let e = env("copy-free", jobs);
    let f = &e.app.finder;
    e.find();
    e.world.hold.store(true, Ordering::SeqCst);
    f.invoke_select(0);
    f.invoke_copy();
    assert!(!f.get_can_copy(), "идёт копирование — кнопка недоступна");
    e.wait("запрос карточки ушёл", || e.world.card_in.load(Ordering::SeqCst) >= 1);
    e.app.use_client(e.other_client());
    e.find();
    f.invoke_select(1);
    assert!(f.get_can_copy(), "новая строка выбрана, копирование прежнего сервера остановлено — кнопка доступна");
    e.world.hold.store(false, Ordering::SeqCst);
}

/// Копирование читает карточку заново: после просмотра её запросили ещё раз.
#[track_caller]
fn assert_copy_reads_again(e: &Env, why: &str) {
    let f = &e.app.finder;
    f.invoke_select(0);
    e.wait_preview();
    let cards = e.count("/api/task/");
    f.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    assert_eq!(e.count("/api/task/"), cards + 1, "{why}");
}

/// 13. Строка списка без «Changed»: «не менялась» не доказать — «Копировать» читает заново (`CachedText`).
fn row_without_changed_is_read_again(jobs: &Jobs) {
    let e = env("no-changed", jobs);
    e.world.no_changed.store(true, Ordering::SeqCst);
    e.find();
    assert_copy_reads_again(&e, "без «Changed» в строке показанный текст не годится — карточка прочитана снова");
}

/// 14. Показанному тексту вышел срок: «Копировать» читает заново.
fn expired_text_is_read_again(jobs: &Jobs) {
    let e = env("ttl", jobs);
    e.app.use_text_ttl(Duration::ZERO);
    e.find();
    assert_copy_reads_again(&e, "срок текста вышел — карточка прочитана снова");
}

/// 15. Показана A, выбрана B (её просмотр ещё читается): «Копировать» читает B, и в буфере — текст B.
fn copy_while_the_next_preview_loads(jobs: &Jobs) {
    let e = env("copy-next", jobs);
    let want = plain(&e.agent_text(901));
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    e.world.hold.store(true, Ordering::SeqCst);
    e.app.finder.invoke_select(1);
    assert!(e.app.finder.get_preview_busy(), "просмотр второй ещё читается");
    e.app.finder.invoke_copy();
    e.world.hold.store(false, Ordering::SeqCst);
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    let put = e.clip.borrow()[0].clone();
    assert_eq!(plain(&put), want, "в буфере — текст второй заявки, не показанной первой");
}

/// 16. Эмодзи в описании: число знаков в итоге — в UTF-16 (`string.Length`), не в `char`.
fn summary_counts_utf16_units(jobs: &Jobs) {
    let e = env("utf16", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.wait_preview();
    let shown = e.preview();
    assert_ne!(shown.encode_utf16().count(), shown.chars().count(), "в тексте есть знак вне BMP");
    e.app.finder.invoke_copy();
    e.wait_is("итог копирования", || e.message(), &summary(&shown));
}

/// 17. Клиента сменили после законченного копирования: итог остаётся как был.
fn client_change_after_the_copy_keeps_the_summary(jobs: &Jobs) {
    let e = env("copy-done", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    e.app.finder.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    let put = e.clip.borrow()[0].clone();
    e.wait_is("итог копирования", || e.message(), &summary(&put));
    e.app.use_client(e.other_client());
    assert_eq!(e.message(), summary(&put), "копирование кончилось — смена клиента итог не трогает");
}

/// 18. Строка `exported:` — момент чтения: между отсчётами до и после копирования.
fn exported_line_is_the_moment_of_reading(jobs: &Jobs) {
    let e = env("exported", jobs);
    e.find();
    e.app.finder.invoke_select(0);
    let before = ticketboard::board::now().timestamp();
    e.app.finder.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    let after = ticketboard::board::now().timestamp();
    let put = e.clip.borrow()[0].clone();
    let line = put.lines().find_map(|l| l.strip_prefix("exported: ")).expect("строка exported");
    let at = DateTime::parse_from_rfc3339(line.trim()).expect("момент разбирается").timestamp();
    assert!((before..=after).contains(&at), "exported {at} не между {before} и {after}");
}

// ---------- пауза и кэш текстов просмотра (карточка В1-4; `SearchViewModel.cs:108-110, 628-705`) ----------

/// Выбрать строку и дождаться её текста (пауза просмотра — ноль).
#[track_caller]
fn previewed(e: &Env, i: i32) -> String {
    e.app.finder.invoke_select(i);
    e.wait(&format!("текст строки {i}"), || {
        !e.app.finder.get_preview_busy()
            && e.app.finder.get_preview_title().contains(&format!("#{}", 900 + i))
            && !e.app.finder.get_preview_text().is_empty()
    });
    e.preview()
}

/// Держим ↓ над пятью строками быстрее паузы: ни одного запроса в паузе, потом ровно один — за последней строкой, и не раньше
/// срока (`Task.Delay(PreviewDelay)` с отменой при смене выбора).
fn holding_down_reads_only_the_last_row_after_the_pause(jobs: &Jobs) {
    let e = env("pause", jobs);
    e.world.rows.store(5, Ordering::SeqCst);
    e.find();
    let delay = Duration::from_millis(1500);
    e.app.use_preview_delay(delay);
    let start = Instant::now();
    for _ in 0..5 {
        e.app.finder.invoke_list_key("down".into(), false);
    }
    assert_eq!(e.app.finder.get_selected(), 4, "проверка сама: пять ↓ — пятая строка");
    assert!(e.app.finder.get_preview_busy(), "в паузе — «читаю заявку…» (IsPreviewBusy у C#)");
    assert_eq!(e.count("/api/task/"), 0, "в паузе карточек не спрашивают");
    e.wait("запрос карточки последней строки", || e.world.card_in.load(Ordering::SeqCst) >= 1);
    assert!(start.elapsed() >= delay, "запрос пришёл через {:?} — раньше паузы {delay:?}", start.elapsed());
    e.wait_preview();
    assert_eq!(e.count("/api/task/"), 1, "прочитана одна заявка, не пять: {:?}", e.seen.lock().unwrap());
    assert_eq!(e.count("/api/task/904"), 1, "и это последняя строка");
    assert!(e.app.finder.get_preview_title().contains("904"), "просмотр — за последней строкой: {}", e.app.finder.get_preview_title());
}

/// Прочитанная недавно заявка, «изменена» та же: просмотр сразу, без запроса и без паузы (пауза — минута: ждать её нечем).
fn a_recent_text_is_shown_at_once_without_a_request(jobs: &Jobs) {
    let e = env("cache-hit", jobs);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    let first = previewed(&e, 0);
    previewed(&e, 1);
    let cards = e.count("/api/task/");
    e.app.use_preview_delay(Duration::from_secs(60));
    assert_eq!(previewed(&e, 0), first, "тот же текст");
    assert_eq!(e.count("/api/task/"), cards, "заявку 900 читали недавно, «изменена» та же — второго запроса нет");
}

/// Новый поиск прочитанные тексты не забывает (`_texts` у C# чистится только со сменой учётной записи).
fn the_cache_survives_a_new_search(jobs: &Jobs) {
    let e = env("cache-search", jobs);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    let first = previewed(&e, 0);
    e.app.use_preview_delay(Duration::from_secs(60));
    e.find_again();
    let cards = e.count("/api/task/");
    assert_eq!(previewed(&e, 0), first);
    assert_eq!(e.count("/api/task/"), cards, "новый поиск прочитанные тексты не забывает");
}

/// Другой клиент — кэш стёрт (`_texts.Clear()`): заявка читается снова.
fn a_new_client_empties_the_cache(jobs: &Jobs) {
    let e = env("cache-client", jobs);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    previewed(&e, 0);
    let cards = e.count("/api/task/");
    e.app.use_client(e.other_client());
    e.find();
    previewed(&e, 0);
    assert_eq!(e.count("/api/task/"), cards + 1, "другой клиент — кэш стёрт, заявка читается снова");
}

/// Изменилась «изменена» в строке — читаем заново (кэш «пока заявка не менялась»).
fn a_changed_stamp_reads_the_preview_again(jobs: &Jobs) {
    let e = env("cache-changed", jobs);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    let first = previewed(&e, 0);
    *e.world.changed.lock().unwrap() = CHANGED_B.into();
    let want = plain(&e.agent_text(900));
    e.find_again();
    let cards = e.count("/api/task/");
    let second = previewed(&e, 0);
    assert_eq!(e.count("/api/task/"), cards + 1, "«изменена» другая — карточка прочитана снова");
    assert_eq!(plain(&second), want, "и текст — по новой");
    assert_ne!(plain(&first), plain(&second));
}

/// В строках нет «изменена»: «не менялась» не доказать — кэша нет, даже у недавно прочитанной.
fn without_a_stamp_the_preview_is_never_cached(jobs: &Jobs) {
    let e = env("cache-nostamp", jobs);
    e.world.no_changed.store(true, Ordering::SeqCst);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    previewed(&e, 0);
    previewed(&e, 1);
    let cards = e.count("/api/task/");
    previewed(&e, 0);
    assert_eq!(e.count("/api/task/"), cards + 1, "без «изменена» кэша нет — заявка читается снова");
}

/// Шестьдесят записей: на 61-й кэш стирается целиком (`if (_texts.Count >= 60) _texts.Clear()`) — первая строка забыта, 61-я есть.
fn the_cache_is_cleared_at_sixty_entries(jobs: &Jobs) {
    let e = env("cache-60", jobs);
    e.world.rows.store(62, Ordering::SeqCst);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    for i in 0..61 {
        previewed(&e, i);
    }
    let cards = e.count("/api/task/");
    assert_eq!(cards, 61, "проверка сама: каждая из 61 строк прочитана один раз");
    previewed(&e, 0);
    assert_eq!(e.count("/api/task/"), cards + 1, "на 61-й записи кэш стёрт: строка 0 читается снова");
    previewed(&e, 60);
    assert_eq!(e.count("/api/task/"), cards + 1, "а 61-я строка в кэше осталась — без запроса");
}

/// «Копировать» берёт из того же кэша, не только показанное сейчас: просмотрели 900 и 901, добавили 900 Ctrl+щелчком — текст
/// обеих уходит в буфер без единого запроса.
fn copy_takes_every_recently_read_text_from_the_cache(jobs: &Jobs) {
    let e = env("cache-copy", jobs);
    e.find();
    e.app.use_preview_delay(Duration::ZERO);
    previewed(&e, 0);
    previewed(&e, 1);
    let cards = e.count("/api/task/");
    e.app.use_preview_delay(Duration::from_secs(60));
    e.app.finder.invoke_pick(0, true, false);
    e.wait("просмотр строки 900 из кэша", || {
        !e.app.finder.get_preview_busy() && e.app.finder.get_preview_title().contains("900")
    });
    e.app.finder.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    assert_eq!(e.count("/api/task/"), cards, "обе заявки читали недавно — буфер и просмотр на сервер за ними не ходят");
    assert!(e.message().starts_with("В буфере обмена — заявок: 2"), "в буфере обе: {}", e.message());
}

// ---------- порядок выбора и кэш после «Копировать» (карточка В1-5; `SearchViewModel.cs:696-705`) ----------

/// Просмотр не читает сам (пауза в минуту): ответы сервера — только от «Копировать».
fn quiet(e: &Env) {
    e.app.use_preview_delay(Duration::from_secs(60));
}

/// Ctrl+A оставляет прежних выбранных первыми, добавленные идут за ними по порядку списка (WPF `SelectAll`): 5, 2 и все —
/// [5, 2, 0, 1, 3, 4]; «Копировать» кладёт тексты в этом порядке; снятие последней — просмотр на последней из оставшихся
/// (`rows.LastOrDefault()`), то есть на 3.
fn ctrl_a_keeps_the_order_of_picking(jobs: &Jobs) {
    let e = env("all-order", jobs);
    e.world.rows.store(6, Ordering::SeqCst);
    e.find();
    quiet(&e);
    e.app.finder.invoke_pick(5, true, false);
    e.app.finder.invoke_pick(2, true, false);
    e.app.finder.invoke_list_key("all".into(), false);
    let order = [5, 2, 0, 1, 3, 4];
    let want: Vec<String> = order.iter().map(|i| plain(&e.agent_text(900 + i))).collect();
    e.app.finder.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    assert_eq!(plain(&e.clip.borrow()[0]), want.join("\n\n"), "тексты в буфере — в порядке выбора 5, 2, затем остальные по списку");
}

/// То же выбор (5, 2, Ctrl+A), без «Копировать»: снять строку 4 Ctrl+щелчком — просмотр на последней из оставшихся в порядке
/// выбора, то есть на 3 (`rows.LastOrDefault()`), а не на 5 — последней по списку.
fn after_ctrl_a_the_preview_goes_to_the_last_of_the_order(jobs: &Jobs) {
    let e = env("all-order-preview", jobs);
    e.world.rows.store(6, Ordering::SeqCst);
    e.find();
    quiet(&e);
    e.app.finder.invoke_pick(5, true, false);
    e.app.finder.invoke_pick(2, true, false);
    e.app.finder.invoke_list_key("all".into(), false);
    e.app.finder.invoke_pick(4, true, false);
    assert_eq!(e.app.finder.get_selected(), 3, "просмотр — на последней из оставшихся в порядке выбора: 3, не 5");
    assert!(e.app.finder.get_preview_title().contains("903"), "и в заголовке она: {}", e.app.finder.get_preview_title());
}

/// Выбрать подряд строки `from..=to` (щелчок и Shift+щелчок).
fn pick_range(e: &Env, from: i32, to: i32) {
    e.app.finder.invoke_untick(); // прежние галочки щелчок не сбрасывает
    e.app.finder.invoke_pick(from, false, false);
    e.app.finder.invoke_pick(to, false, true);
}

/// Тексты, прочитанные «Копировать», кладутся в кэш (`TextOfAsync` заполняет `_texts` для просмотра и копирования): щелчок по одной
/// из трёх — текст сразу, без запроса и без паузы.
fn copy_fills_the_cache(jobs: &Jobs) {
    let e = env("copy-cache", jobs);
    e.world.rows.store(3, Ordering::SeqCst);
    e.find();
    quiet(&e);
    pick_range(&e, 0, 2);
    e.app.finder.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    assert_eq!(e.count("/api/task/"), 3, "проверка сама: «Копировать» прочитала три карточки");
    e.app.finder.invoke_pick(1, false, false);
    assert!(!e.app.finder.get_preview_busy(), "текст прочитан копированием — просмотр не занят");
    assert_eq!(plain(&e.preview()), plain(&e.agent_text(901)), "текст строки 901 показан сразу");
    assert_eq!(e.count("/api/task/"), 3, "нового запроса карточки нет");
}

/// Без «изменена» в строках кэша нет и после «Копировать»: щелчок читает заново.
fn copy_without_a_stamp_fills_no_cache(jobs: &Jobs) {
    let e = env("copy-nostamp", jobs);
    e.world.no_changed.store(true, Ordering::SeqCst);
    e.world.rows.store(3, Ordering::SeqCst);
    e.find();
    quiet(&e);
    pick_range(&e, 0, 2);
    e.app.finder.invoke_copy();
    e.wait("текст в буфере", || !e.clip.borrow().is_empty());
    e.app.use_preview_delay(Duration::ZERO);
    e.app.finder.invoke_pick(1, false, false);
    e.wait("повторное чтение карточки", || e.count("/api/task/") == 4);
}

/// Кэш стирается на 61-й записи и от «Копировать»: 60 текстов двумя копированиями (30 + 30), потом ещё два — кэш остался из двух
/// последних (`if (_texts.Count >= 60) _texts.Clear()` перед добавлением).
fn copy_clears_the_cache_at_sixty(jobs: &Jobs) {
    let e = env("copy-60", jobs);
    e.world.rows.store(62, Ordering::SeqCst);
    e.find();
    quiet(&e);
    for (from, to) in [(0, 29), (30, 59), (60, 61)] {
        pick_range(&e, from, to);
        let done = e.clip.borrow().len();
        e.app.finder.invoke_copy();
        e.wait("текст в буфере", || e.clip.borrow().len() > done);
    }
    let cards = e.count("/api/task/");
    assert_eq!(cards, 62, "проверка сама: каждая из 62 строк прочитана один раз");
    e.app.use_preview_delay(Duration::ZERO);
    e.app.finder.invoke_pick(60, false, false); // не 61: она уже в просмотре, и щелчок по ней его не перечитывает
    assert!(!e.app.finder.get_preview_busy(), "строка 960 из последнего копирования в кэше — текст сразу, не «читаю заявку…»");
    assert_eq!(plain(&e.preview()), plain(&e.agent_text(960)), "и это её текст");
    e.app.finder.invoke_pick(0, false, false);
    assert!(e.app.finder.get_preview_busy(), "строки 900 в кэше нет — стёрт на 61-й записи, она читается заново");
    e.wait("повторное чтение строки 900", || e.count("/api/task/") == cards + 1);
}

#[test]
fn the_search_window_copies_the_agent_text() {
    let (_windows, jobs) = common::window::install();
    let scenarios: Vec<Scenario> = vec![
        ("просмотр — текст для агента", preview_shows_the_agent_text),
        ("«кто я» — один раз на клиента", who_am_i_is_asked_once_per_client),
        ("«кто я» не ответил — текст без роли", text_comes_without_who_am_i),
        ("карточка не читается — сказано в просмотре", unreadable_card_is_told_in_the_preview),
        ("история не читается — сказано в просмотре", unreadable_history_is_told_in_the_preview),
        ("«Копировать» доступна по состоянию", copy_is_available_by_state),
        ("копирование после просмотра берёт показанное", copy_after_the_preview_reuses_it),
        ("копирование непрочитанной заявки", copy_of_an_unread_row_reads_it),
        ("другое «изменено» — текст по новому", a_changed_row_is_read_again),
        ("копирование не удалось — ничего не положено", failed_copy_puts_nothing),
        ("буфер занят", busy_clipboard_is_told),
        ("клиента нет", no_client_copy_says_why),
        ("смена клиента останавливает копирование", client_change_stops_the_copy),
        ("«кто я» не ответил — спросили снова", failed_who_am_i_is_asked_again),
        ("копирование не удалось — можно ещё раз", failed_copy_can_be_repeated),
        ("смена клиента освобождает «Копировать»", client_change_frees_the_copy_button),
        ("строка без «изменено» — читается заново", row_without_changed_is_read_again),
        ("срок текста вышел — читается заново", expired_text_is_read_again),
        ("копирование, пока читается просмотр следующей", copy_while_the_next_preview_loads),
        ("итог считает знаки UTF-16", summary_counts_utf16_units),
        ("смена клиента после копирования — итог остался", client_change_after_the_copy_keeps_the_summary),
        ("exported — момент чтения", exported_line_is_the_moment_of_reading),
        ("↓ над пятью строками — одно чтение после паузы", holding_down_reads_only_the_last_row_after_the_pause),
        ("недавний текст — сразу, без запроса", a_recent_text_is_shown_at_once_without_a_request),
        ("кэш переживает новый поиск", the_cache_survives_a_new_search),
        ("другой клиент — кэш стёрт", a_new_client_empties_the_cache),
        ("другая «изменена» — чтение заново", a_changed_stamp_reads_the_preview_again),
        ("без «изменена» кэша нет", without_a_stamp_the_preview_is_never_cached),
        ("шестьдесят записей — кэш стирается", the_cache_is_cleared_at_sixty_entries),
        ("«Копировать» берёт из общего кэша", copy_takes_every_recently_read_text_from_the_cache),
        ("Ctrl+A — порядок выбора сохранён", ctrl_a_keeps_the_order_of_picking),
        ("после Ctrl+A просмотр — на последней в порядке выбора", after_ctrl_a_the_preview_goes_to_the_last_of_the_order),
        ("«Копировать» кладёт тексты в кэш", copy_fills_the_cache),
        ("без «изменена» кэша нет и после копирования", copy_without_a_stamp_fills_no_cache),
        ("копирование стирает кэш на 61-й записи", copy_clears_the_cache_at_sixty),
    ];
    let mut failed = Vec::new();
    for (name, run) in scenarios {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
