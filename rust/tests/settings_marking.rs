//! Настройки системы маркировки (1.16.0, карточка М2; docs/HISTORY.md, проверка 6): три своих поля `settings.json` (`MarkingUrl`, `MarkingLogin`,
//! `MarkingPasswordProtected`) и раздел «Маркировка» окна «Настройки» с кнопкой «Проверить». Главное: файл прежней версии, C# и с чужими полями
//! остаётся байт в байт там, где ничего не меняли; сохранённый пароль не уходит на другой сервер — ни проверкой, ни записью; «Проверить» — один
//! запрос по нажатию, по форме, и ничего не сохраняет.
//!
//! Правила файла — отдельными проверками; окно — одной, сценарии внутри (платформа Slint ставится раз на процесс), упавшие названы все. Сервер —
//! `common/marking_server.rs`: свой, считает соединения. «Другой сервер» — 127.0.0.2 того же компьютера.

mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/marking_server.rs"]
mod marks;

use common::window::{Jobs, clipboard, install, posted, set_clipboard, wait_for, wait_posted};
use look::{Rect, Role};
use marks::{FOREIGN, LOGIN, Marks, NOT_FILLED, PASSWORD, PASSWORD_WORD, PATH, basic, locked, question};
use serde_json::{Value, json};
use slint::ComponentHandle;
use std::cell::Cell;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::settings::{Settings, load_settings, parse_settings, settings_json};

const URL: &str = "http://mark.example.ru/base/hs/exchange/orders";
const FIELDS: [&str; 3] = ["MarkingUrl", "MarkingLogin", "MarkingPasswordProtected"];

// ---------------------------------------------------------------------------------------------------------------------
// Файл
// ---------------------------------------------------------------------------------------------------------------------

/// Файл всех видов: C# со всеми полями, наш прежний, с чужими полями и вложенным.
fn files() -> Vec<(&'static str, String)> {
    let csharp = common::parity("settings-write").pop().expect("образец C#").1[2].clone();
    let own = settings_json(&Settings {
        base_url: "https://hd.example".into(),
        skipped_version: "1.15.0".into(),
        column_titles: ["Новое", "", "", "Сделано"].map(String::from),
        ..Settings::default()
    });
    let foreign = own.replacen("\n}", ",\n  \"FutureThing\": {\n    \"a\": [\n      1,\n      null\n    ]\n  },\n  \"ZLast\": \"я\"\n}", 1);
    vec![("C#", csharp), ("наш прежний", own), ("с чужими полями", foreign), ("пустой", "{}".into())]
}

fn marked(mut s: Settings) -> Settings {
    (s.marking_url, s.marking_login, s.marking_password_protected) = (URL.into(), LOGIN.into(), locked(PASSWORD));
    s
}

/// Без строк своих полей; прежняя последняя строка — снова без запятой.
fn without_ours(text: &str) -> String {
    let left: Vec<&str> = text.lines().filter(|l| !FIELDS.iter().any(|f| l.trim_start().starts_with(&format!("\"{f}\":")))).collect();
    left.join("\n").replace(",\n}", "\n}")
}

#[test]
fn nothing_is_written_until_something_is_set() {
    for (what, text) in files() {
        let written = settings_json(&parse_settings(&text).unwrap());
        assert!(!written.contains("Marking"), "{what}: маркировку не настраивали, а в файле — {written}");
        assert_eq!(settings_json(&parse_settings(&written).unwrap()), written, "{what}: файл, прочитанный и записанный, — байт в байт");
    }
    // заполнено одно — пишется одно
    for (i, field) in FIELDS.iter().enumerate() {
        let mut s = Settings::default();
        *[&mut s.marking_url, &mut s.marking_login, &mut s.marking_password_protected][i] = "x".into();
        let text = settings_json(&s);
        let there: Vec<&&str> = FIELDS.iter().filter(|f| text.contains(*f)).collect();
        assert_eq!(there, [field], "пишутся только непустые");
    }
}

/// Прочие поля — байт в байт; свои — за прежними своими и перед чужими.
#[test]
fn the_other_fields_stay_byte_for_byte() {
    for (what, text) in files() {
        let before = settings_json(&parse_settings(&text).unwrap());
        let after = settings_json(&marked(parse_settings(&text).unwrap()));
        assert_eq!(without_ours(&after), before, "{what}: остальное прежнее");
        let at = |name: &str| after.find(&format!("\n  \"{name}\": "));
        let places = FIELDS.map(|f| at(f).unwrap_or_else(|| panic!("{what}: нет поля {f}: {after}")));
        assert!(places.windows(2).all(|p| p[0] < p[1]), "{what}: адрес, логин, пароль — по порядку");
        for ours in ["KnowledgeImageText", "SkippedVersion"] {
            assert!(at(ours).is_none_or(|p| p < places[0]), "{what}: свои новые — за {ours}");
        }
        for foreign in ["FutureThing", "ZLast"] {
            assert!(at(foreign).is_none_or(|p| p > places[2]), "{what}: чужие — после своих: {foreign}");
        }
        assert_eq!(after.matches("\"Marking").count(), 3, "{what}: каждое поле — один раз");
    }
}

#[test]
fn what_is_written_is_read_back() {
    let usual = parse_settings(&settings_json(&Settings::default())).unwrap();
    let read = parse_settings(&settings_json(&marked(usual.clone()))).unwrap();
    assert_eq!(read, marked(usual), "записанное читается тем же");
    // прежняя версия и рука человека ставят поля где угодно; пароль — как прочитан
    let odd = format!(
        r#"{{"FutureThing": 1, "MarkingPasswordProtected": "не base64 !!", "WipLimit": 7, "MarkingLogin": " я ", "MarkingUrl": "{URL}"}}"#
    );
    let s = parse_settings(&odd).unwrap();
    assert_eq!((s.marking_url.as_str(), s.marking_login.as_str(), s.marking_password_protected.as_str()), (URL, " я ", "не base64 !!"));
    let text = settings_json(&s);
    assert_eq!(text.matches("\"Marking").count(), 3, "и пишутся один раз, а не ещё и среди чужих: {text}");
    assert_eq!((s.wip_limit, text.contains("\"FutureThing\": 1")), (7, true));
}

/// Своё поле не того вида — как нет поля: из-за него не теряются адрес Интрасервиса, логин и всё остальное.
#[test]
fn an_odd_value_does_not_spoil_the_file() {
    let dir = std::env::temp_dir().join(format!("tb-rs-settings-marking-odd-{}", std::process::id()));
    for odd in ["null", "7", "true", "[]", "{\"a\": 1}"] {
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let text =
            format!(r#"{{"IntraserviceLogin": "me", "MarkingUrl": {odd}, "MarkingLogin": {odd}, "MarkingPasswordProtected": "AQAA"}}"#);
        fs::write(dir.join("settings.json"), text).unwrap();
        let (s, problem) = load_settings(&dir);
        assert_eq!((problem.as_str(), s.login.as_str()), ("", "me"), "MarkingUrl = {odd}: файл не испорчен");
        assert_eq!((s.marking_url.as_str(), s.marking_login.as_str(), s.marking_password_protected.as_str()), ("", "", "AQAA"), "{odd}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "{odd}: в сторону ничего не отложено");
    }
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------------------------------------------------
// Окно
// ---------------------------------------------------------------------------------------------------------------------

const SECTION: &str = "Маркировка";
const NOTE: &str = "Программа спрашивает о заказе или упаковке по кнопке в карточке и ничего не записывает. Без адреса, логина или пароля раздела в карточке нет.";
const HTTP: &str = "По http пароль уходит открытым текстом — лучше https";
const OTHER_HOST: &str = "Адрес другой — введите пароль ещё раз";
const CHECKING: &str = "Проверяю…";
const FIX_FIELDS: &str = "Исправьте поля с ошибками";

struct Env {
    app: App,
    dir: PathBuf,
    marks: Marks,
    jobs: Jobs,
    applied: Rc<Cell<usize>>,
}

impl Env {
    /// Настройки: адрес сервера проверки, логин и пароль сохранены; `extra` — поверх.
    fn open(tag: &str, jobs: &Jobs, extra: Value) -> Env {
        let marks = Marks::new();
        marks.say(400, NOT_FILLED);
        let dir = std::env::temp_dir().join(format!("tb-rs-settings-marking-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let card = json!({"Id": "00000000-0000-4000-8000-000000000901", "Title": "Принять АБ000123-ПРИХОД-26", "Status": "InProgress", "IntraserviceId": 901});
        fs::write(dir.join("tickets.json"), json!([card]).to_string()).unwrap();
        // как пишет программа: чтобы «байт в байт» сравнивать с тем, что было
        let mut settings = json!({"IntraserviceBaseUrl": "https://hd.invalid", "IntraserviceLogin": "me", "KnowledgeOpenTickets": false,
            "AutoSyncAccount": "https://hd.invalid|me", "AutoSyncSkipIds": [5], "FutureThing": {"a": [1, null]},
            "MarkingUrl": marks.url, "MarkingLogin": LOGIN, "MarkingPasswordProtected": locked(PASSWORD)});
        for (name, value) in extra.as_object().expect("поля — объект") {
            settings[name] = value.clone();
        }
        fs::write(dir.join("settings.json"), settings.to_string()).unwrap();
        let (mut s, problem) = load_settings(&dir);
        assert_eq!(problem, "");
        s.save(&dir).unwrap();
        let app = App::open(&dir, true).unwrap();
        app.use_client_maker(|_| None);
        app.use_marking(marks::maker);
        app.use_protector(|plain| Ok(locked(plain)));
        let applied = Rc::new(Cell::new(0));
        let count = applied.clone();
        app.on_settings_applied(move |_| count.set(count.get() + 1));
        let e = Env { app, dir, marks, jobs: jobs.clone(), applied };
        e.show();
        e
    }

    /// Окно так высоко, что видны все разделы.
    fn show(&self) {
        self.app.window.invoke_open_settings();
        self.app.settings.window().set_size(slint::PhysicalSize::new(560, 3400));
        slint::platform::update_timers_and_animations();
    }

    fn w(&self) -> &ticketboard::SettingsWindow {
        &self.app.settings
    }

    /// Человек набрал: значения — в свойства, потом `edited`, как это делают поля.
    fn typed(&self, set: impl FnOnce(&ticketboard::SettingsWindow)) {
        set(self.w());
        self.w().invoke_edited();
        slint::platform::update_timers_and_animations();
    }

    fn check(&self) {
        self.w().invoke_check_marking();
    }

    fn result(&self) -> String {
        self.w().get_marking_check_result().to_string()
    }

    /// Нажать «Проверить» и дождаться, что она скажет.
    #[track_caller]
    fn checked(&self) -> String {
        self.check();
        self.until("ответ «Проверить»", || !self.w().get_marking_checking());
        self.result()
    }

    #[track_caller]
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        wait_for(&self.jobs, what, Duration::from_secs(6), done);
    }

    fn save(&self) -> bool {
        self.w().invoke_save();
        !self.w().window().is_visible()
    }

    fn text(&self) -> String {
        fs::read_to_string(self.dir.join("settings.json")).unwrap()
    }

    /// Свои поля в файле; нет поля — «нет».
    fn ours(&self) -> [String; 3] {
        let v: Value = serde_json::from_str(&self.text()).unwrap();
        FIELDS.map(|f| v[f].as_str().unwrap_or("нет").to_string())
    }

    fn see(&self, text: &str) -> usize {
        look::find(self.w(), text, Role::Text).len()
    }

    /// Слова на экране: надписи и значения полей.
    fn on_screen(&self, part: &str) -> bool {
        !look::texts_with(self.w(), part).is_empty()
    }

    /// Поле под подписью `label` раздела «Маркировка» (такие же подписи есть выше, у Интрасервиса).
    #[track_caller]
    fn field(&self, label: &str) -> Rect {
        let head = look::place(self.w(), SECTION, Role::Text);
        let labels = look::find(self.w(), label, Role::Text).into_iter().map(|e| look::rect(&e)).filter(|r| r.y > head.y);
        let label_at = labels.min_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or_else(|| panic!("в разделе «{SECTION}» нет подписи «{label}»"));
        let under = look::inputs(self.w()).into_iter().map(|(_, r)| r);
        let under = under.filter(|r| r.y > label_at.y && r.y < label_at.bottom() + 30.0 && (r.x - label_at.x).abs() < 30.0);
        under.min_by(|a, b| a.y.total_cmp(&b.y)).unwrap_or_else(|| panic!("под «{label}» нет поля"))
    }

    fn click(&self, at: Rect) {
        look::click_at(self.w().window(), at.centre().0, at.centre().1);
    }

    fn key(&self, text: impl Into<slint::SharedString>, ctrl: bool) {
        look::key(self.w().window(), text, ctrl);
    }

    fn type_into(&self, label: &str, text: &str) {
        self.click(self.field(label));
        self.key("a", true);
        text.chars().for_each(|c| self.key(c.to_string(), false));
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.marks.release();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn button(e: &Env) -> Option<Rect> {
    look::find(e.w(), "Проверить", Role::Button).first().map(look::rect)
}

fn the_section_is_in_its_place(jobs: &Jobs) {
    let e = Env::open("place", jobs, json!({}));
    let texts = [SECTION, "Адрес запроса", NOTE, HTTP].map(|t| e.see(t));
    assert_eq!((texts[0], texts[1], texts[2]), (1, 1, 1), "заголовок, «Адрес запроса» и пояснение");
    let title = look::place(e.w(), SECTION, Role::Text);
    let before = look::place(e.w(), "Запись в Интрасервис", Role::Text);
    let after = look::place(e.w(), "Новые версии", Role::Text);
    let (url, login, password) = (e.field("Адрес запроса"), e.field("Логин"), e.field("Пароль"));
    let check = button(&e).expect("кнопка «Проверить»");
    let note = look::place(e.w(), NOTE, Role::Text);
    assert!(before.y < title.y && title.y < url.y, "раздел — после «Записи в Интрасервис»: {before:?} {title:?} {url:?}");
    assert!(
        url.y < login.y && url.y < password.y && password.bottom() <= check.y,
        "адрес, логин и пароль, под ними — «Проверить»: {check:?}"
    );
    assert!([check, note].iter().all(|r| r.bottom() <= after.y), "всё это — до «Новых версий»: {note:?} {after:?}");
    assert!([url, login, password, check, note].iter().all(|r| r.x >= 0.0 && r.right() <= 560.0), "и в ширине окна");
    // http — предупреждение, как у Интрасервиса; адрес Интрасервиса здесь https
    assert_eq!((e.w().get_marking_url_warning().as_str(), texts[3]), (HTTP, 1), "адрес сервера проверки — http");
}

fn the_personal_mode_hides_the_section(jobs: &Jobs) {
    let e = Env::open("alone", jobs, json!({}));
    let shown = |e: &Env| [e.see(SECTION), e.see("Адрес запроса"), usize::from(button(e).is_some())];
    assert_eq!(shown(&e), [1, 1, 1]);
    e.typed(|w| w.set_use_intraservice(false));
    assert_eq!(shown(&e), [0, 0, 0], "сняли «Работать с Интрасервисом» — раздела нет сразу");
    let before = e.ours();
    assert!(e.save(), "сохранилось: {}", e.w().get_save_error());
    assert_eq!(e.ours(), before, "адрес, логин и пароль остались");
    e.show();
    assert_eq!(shown(&e), [0, 0, 0], "и открыв снова");
}

fn the_form_shows_what_is_saved(jobs: &Jobs) {
    let e = Env::open("fill", jobs, json!({}));
    let w = e.w();
    assert_eq!((w.get_marking_url().to_string(), w.get_marking_login().as_str()), (e.marks.url.clone(), LOGIN));
    assert_eq!(
        (w.get_marking_password().as_str(), w.get_marking_password_placeholder().as_str()),
        ("", "сохранён — пусто, чтобы не менять")
    );
    assert_eq!((e.result(), w.get_marking_checking(), w.get_marking_password_error().as_str()), (String::new(), false, ""));
    assert!(look::inputs(w).iter().any(|(text, _)| *text == e.marks.url), "адрес виден в поле");
    // правки забыты, если окно закрыли
    e.typed(|w| (w.set_marking_url("http://x.example/".into()), w.set_marking_password("набрали".into())).0);
    w.invoke_cancel();
    e.show();
    assert_eq!(
        (w.get_marking_url().to_string(), w.get_marking_password().as_str()),
        (e.marks.url.clone(), ""),
        "открыли заново — сохранённое"
    );
    let e = Env::open("fill-bare", jobs, json!({"MarkingUrl": "", "MarkingLogin": "", "MarkingPasswordProtected": ""}));
    assert_eq!(
        (e.w().get_marking_password_placeholder().as_str(), e.w().get_marking_url_warning().as_str()),
        ("Пароль", ""),
        "ничего не сохранено"
    );
    assert_eq!(e.see(SECTION), 1, "раздел в настройках есть и до того, как его заполнили");
}

/// Набрали руками, сохранили: файл, настройки в работе; остальное — байт в байт; никого не спросили.
fn typed_fields_are_saved(jobs: &Jobs) {
    let e = Env::open("save", jobs, json!({"MarkingUrl": "", "MarkingLogin": "", "MarkingPasswordProtected": ""}));
    let before = e.text();
    let url = e.marks.url.clone();
    e.type_into("Адрес запроса", &format!(" {url} "));
    e.type_into("Логин", " склад-2 ");
    e.type_into("Пароль", " с пробелом ");
    let w = e.w();
    assert_eq!((w.get_login().as_str(), w.get_password().as_str()), ("me", ""), "логин и пароль Интрасервиса не тронуты");
    assert!(e.save(), "сохранилось: {}", w.get_save_error());
    assert_eq!(
        e.ours(),
        [url, "склад-2".into(), locked(" с пробелом ")],
        "адрес и логин — без пробелов по краям, пароль — как набран и зашифрован"
    );
    assert_eq!(without_ours(&e.text()), before, "остальные поля — байт в байт");
    assert_eq!(e.applied.get(), 1);
    e.app.window.window().set_size(slint::PhysicalSize::new(1280, 1500));
    e.app.window.show().unwrap();
    e.app.window.invoke_select("00000000-0000-4000-8000-000000000901".into());
    slint::platform::update_timers_and_animations();
    let there = look::find(&e.app.window, "Спросить: АБ000123-ПРИХОД-26", Role::Button).len();
    assert_eq!((there, e.marks.counts()), (1, (0, 0)), "раздел в карточке — сразу, без перезапуска, и сам никого не спросил");
}

fn saving_something_else_leaves_it_alone(jobs: &Jobs) {
    // пароль зашифрован другой учётной записью: не расшифровать, но и терять нельзя
    for stored in [locked(PASSWORD), FOREIGN.to_string()] {
        let e = Env::open("else", jobs, json!({"MarkingPasswordProtected": stored}));
        let before = e.text();
        e.typed(|w| w.set_wip_limit("9".into()));
        assert!(e.save(), "сохранилось: {}", e.w().get_save_error());
        assert_eq!(e.text(), before.replace("\"WipLimit\": 5", "\"WipLimit\": 9"), "правили лимит — остальное байт в байт");
        assert_ne!(e.text(), before, "проверка сама: лимит записан");
    }
}

/// Тот же сервер: пароль прежний. Другой: пока не набран пароль — ни записи, ни запроса.
fn the_stored_password_does_not_go_to_another_host(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let e = Env::open("host", jobs, json!({}));
    let far = Marks::on("127.0.0.2");
    let before = e.text();
    e.typed(|w| w.set_marking_url(far.url.as_str().into()));
    let said = e.checked();
    if said.contains("Адрес и пароль верны") || far.counts() != (0, 0) || e.marks.counts() != (0, 0) {
        wrong.push(format!("«Проверить» с другим адресом: «{said}», соединений {:?} и {:?}", far.counts(), e.marks.counts()));
    }
    let shown = |e: &Env| e.w().get_marking_password_error() == OTHER_HOST && e.on_screen(OTHER_HOST);
    if !shown(&e) && said != OTHER_HOST {
        wrong.push(format!("не сказано «{OTHER_HOST}»: «{said}», у поля — «{}»", e.w().get_marking_password_error()));
    }
    if e.save() || e.text() != before {
        wrong.push(format!("сохранилось без пароля: {:?}", e.ours()));
        e.show();
    } else if !shown(&e) || e.w().get_save_error() != FIX_FIELDS {
        wrong.push(format!("«Сохранить»: у поля «{}», внизу «{}»", e.w().get_marking_password_error(), e.w().get_save_error()));
    }
    // адрес вернули — и пароль снова годится
    e.typed(|w| w.set_marking_url(e.marks.url.as_str().into()));
    if !e.w().get_marking_password_error().is_empty() {
        wrong.push("адрес прежний, а пароль всё ещё просят".into());
    }
    // набрали пароль — он и ушёл, а не прежний
    e.typed(|w| (w.set_marking_url(far.url.as_str().into()), w.set_marking_password("новый".into())).0);
    far.say(400, NOT_FILLED);
    e.checked();
    let sent: Vec<String> = far.requests().iter().map(|got| got.header("Authorization")).collect();
    if sent != [basic(LOGIN, "новый")] {
        wrong.push(format!("на новый адрес ушло {sent:?}"));
    }
    if !e.save() || e.ours() != [far.url.clone(), LOGIN.into(), locked("новый")] {
        wrong.push(format!("с набранным паролем не сохранилось: {:?}, «{}»", e.ours(), e.w().get_save_error()));
    }
    // другой порт — другая программа; https вместо http — тоже спросим: там может отвечать не тот
    for change in [|url: &str| url.replacen("http://", "https://", 1), |url: &str| url.replacen("/orders", "0/orders", 1)] {
        let e = Env::open("port", jobs, json!({"MarkingUrl": "http://mark.example.ru:808/orders"}));
        let url = change("http://mark.example.ru:808/orders");
        e.typed(|w| w.set_marking_url(url.as_str().into()));
        if !shown(&e) || e.save() {
            wrong.push(format!("«{url}» вместо порта 808 по http: пароль не спрошен"));
        }
    }
    none_of(wrong);
}

/// Адрес, по которому не спросить, — ошибка у поля, а не раздел, который всегда отвечает «не удалось».
fn an_address_must_be_whole(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for bad in ["mark.example.ru/orders", "ftp://mark.example.ru/", "http://", "заказы"] {
        let e = Env::open("whole", jobs, json!({}));
        let before = e.text();
        e.typed(|w| (w.set_marking_url(bad.into()), w.set_marking_password("п".into())).0);
        let error = e.w().get_marking_url_error().to_string();
        if !error.starts_with("Нужен полный адрес") || !e.on_screen(&error) {
            wrong.push(format!("«{bad}»: у поля «{error}»"));
        }
        let said = e.checked();
        if said.is_empty() || said.contains("верны") || e.marks.counts() != (0, 0) {
            wrong.push(format!("«{bad}»: «Проверить» сказала «{said}»"));
        }
        if e.save() || e.text() != before || e.w().get_save_error() != FIX_FIELDS {
            wrong.push(format!("«{bad}» сохранилось: {:?}", e.ours()));
        }
    }
    let e = Env::open("whole", jobs, json!({}));
    if !e.w().get_marking_url_error().is_empty() {
        wrong.push(format!("адрес годный, а у поля «{}»", e.w().get_marking_url_error()));
    }
    none_of(wrong);
}

/// Раздел спрятан — его поля ни при чём: сохранить не мешают (ошибки не видно) и сами не меняются.
fn a_hidden_section_is_not_saved(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for url in ["http://far.example.ru/orders", "не адрес", ""] {
        let e = Env::open("hidden", jobs, json!({}));
        let before = e.ours();
        e.typed(|w| w.set_marking_url(url.into()));
        e.typed(|w| w.set_use_intraservice(false));
        if !e.save() || e.ours() != before {
            wrong.push(format!("«{url}» и свой режим: {:?}, «{}»", e.ours(), e.w().get_save_error()));
        }
    }
    none_of(wrong);
}

fn another_path_of_the_same_host_keeps_the_password(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for change in
        [|url: &str| url.replace("orders", "prihod"), |url: &str| url.replace("http://", "HTTP://"), |url: &str| format!(" {url}/ ")]
    {
        let e = Env::open("path", jobs, json!({}));
        let url = change(&e.marks.url);
        e.typed(|w| w.set_marking_url(url.as_str().into()));
        if !e.w().get_marking_password_error().is_empty() {
            wrong.push(format!("«{url}»: просят пароль, хотя сервер тот же"));
        }
        if !e.save() || e.ours() != [url.trim().to_string(), LOGIN.into(), locked(PASSWORD)] {
            wrong.push(format!("«{url}»: {:?}, «{}»", e.ours(), e.w().get_save_error()));
        }
    }
    none_of(wrong);
}

/// Адрес стёрли — раздел выключен, и пароль для этого не нужен. Но и через пустой адрес прежний пароль на другой сервер не уходит.
fn an_empty_address_does_not_open_the_way_for_the_password(jobs: &Jobs) {
    let e = Env::open("empty", jobs, json!({}));
    let far = Marks::on("127.0.0.2");
    e.typed(|w| w.set_marking_url("".into()));
    assert_eq!(
        (e.w().get_marking_password_error().as_str(), e.w().get_marking_url_warning().as_str()),
        ("", ""),
        "пустой адрес — не «другой»"
    );
    assert!(e.save(), "адрес можно стереть, не зная пароля: {}", e.w().get_save_error());
    assert_eq!(e.ours()[0], "нет", "пустое не пишется");
    e.show();
    e.typed(|w| w.set_marking_url(far.url.as_str().into()));
    e.checked();
    e.save();
    let [url, _, password] = e.ours();
    assert_eq!(far.counts(), (0, 0), "«Проверить» ушла к новому серверу с прежним паролем: {:?}", far.requests());
    assert!(url != far.url || password == "нет", "в настройках новый сервер и прежний пароль: {:?}", e.ours());
}

// ---------- «Проверить» ----------

fn the_check_says_what_the_server_said(jobs: &Jobs) {
    let e = Env::open("check", jobs, json!({}));
    let before = e.text();
    let mut wrong = Vec::new();
    let mut check = |what: &str, want: &str| {
        let was = e.marks.counts().0;
        e.check();
        if e.result() != CHECKING || !e.w().get_marking_checking() {
            wrong.push(format!("{what}: сразу после нажатия — «{}», занята {}", e.result(), e.w().get_marking_checking()));
        }
        e.until("ответ «Проверить»", || !e.w().get_marking_checking());
        if e.result() != want || !e.on_screen(want) {
            wrong.push(format!("{what}: «{}» вместо «{want}»; на экране — {}", e.result(), e.on_screen(want)));
        }
        if e.marks.counts() != (was + 1, was + 1) {
            wrong.push(format!("{what}: одно нажатие — один запрос, а их {:?}", e.marks.counts()));
        }
    };
    let fine = format!("Адрес и пароль верны. Сервер ответил: {NOT_FILLED}");
    check("слова сервера", &fine);
    e.marks.say(401, "");
    check("пароль не тот", "Не удалось: логин или пароль не подошли (HTTP 401)");
    e.marks.say(400, NOT_FILLED);
    check("снова верно", &fine);
    none_of(wrong);
    let got = e.marks.requests().remove(0);
    assert_eq!(
        (got.body.clone(), got.header("Authorization")),
        (question("", ""), basic(LOGIN, PASSWORD)),
        "без номеров, с сохранённым паролем"
    );
    assert!(got.line().starts_with(&format!("POST {PATH} ")), "{}", got.line());
    assert_eq!((e.text(), e.applied.get()), (before, 0), "проверка ничего не сохраняет и не применяет");
}

/// По форме, а не по сохранённому; поле с ошибкой в другом разделе — не помеха.
fn the_check_takes_the_form(jobs: &Jobs) {
    let e = Env::open("form", jobs, json!({"MarkingUrl": "http://127.0.0.1:9/", "MarkingLogin": "прежний"}));
    let url = e.marks.url.clone();
    e.typed(|w| {
        w.set_marking_url(format!(" {url} ").into());
        w.set_marking_login(" набранный ".into());
        w.set_marking_password("пароль формы".into());
        w.set_wip_limit("".into());
    });
    assert_eq!(e.checked(), format!("Адрес и пароль верны. Сервер ответил: {NOT_FILLED}"));
    let sent: Vec<String> = e.marks.requests().iter().map(|got| got.header("Authorization")).collect();
    assert_eq!(sent, [basic("набранный", "пароль формы")]);
}

fn without_the_fields_nothing_is_asked(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let cases: [(&str, Value, &str); 3] = [
        ("нет адреса", json!({"MarkingUrl": ""}), ""),
        ("нет логина", json!({"MarkingLogin": ""}), "логин"),
        ("нет пароля", json!({"MarkingPasswordProtected": ""}), "парол"),
    ];
    for (what, extra, word) in cases {
        let e = Env::open("bare", jobs, extra);
        let said = e.checked();
        if said.is_empty() || said == CHECKING || said.contains("верны") || !said.to_lowercase().contains(word) {
            wrong.push(format!("{what}: сказано «{said}»"));
        }
        if e.marks.counts() != (0, 0) {
            wrong.push(format!("{what}: а сервер спрошен"));
        }
    }
    none_of(wrong);
}

fn while_it_checks_a_second_press_does_nothing(jobs: &Jobs) {
    let e = Env::open("twice", jobs, json!({}));
    let at = button(&e).expect("кнопка «Проверить»");
    e.marks.hold();
    e.click(at);
    assert!(e.marks.reached(1), "щелчок по «Проверить» — запрос");
    let enabled = look::one(e.w(), "Проверить", Role::Button).accessible_enabled();
    e.click(at);
    e.check();
    e.check();
    assert_eq!((e.marks.counts(), enabled), ((1, 1), Some(false)), "пока проверяется, кнопка не нажимается");
    e.marks.release();
    e.until("ответ", || !e.w().get_marking_checking());
    assert_eq!(e.marks.counts(), (1, 1));
}

/// Правили, закрыли окно, закрыли и открыли, сохранили — ответ был не об этом: его не видно, а кнопка свободна.
fn an_answer_to_another_form_is_not_shown(jobs: &Jobs) {
    let mut wrong = Vec::new();
    type Meanwhile = fn(&Env);
    let cases: [(&str, Meanwhile); 5] = [
        ("поправили логин", |e| e.typed(|w| w.set_marking_login("другой".into()))),
        ("набрали пароль", |e| e.typed(|w| w.set_marking_password("другой".into()))),
        ("поправили адрес", |e| e.typed(|w| w.set_marking_url(format!("{}/2", w.get_marking_url()).into()))),
        ("закрыли и открыли", |e| {
            e.w().invoke_cancel();
            e.show();
        }),
        ("закрыли", |e| e.w().invoke_cancel()),
    ];
    for (code, body) in [(400, NOT_FILLED), (401, "")] {
        for (what, meanwhile) in cases {
            let e = Env::open("stale", jobs, json!({}));
            e.marks.say(code, body);
            e.marks.hold();
            e.check();
            if !e.marks.reached(1) {
                wrong.push(format!("{what}: «Проверить» не спросила"));
                return none_of(wrong); // остальные ждали бы того же по шесть секунд
            }
            meanwhile(&e);
            let since = posted();
            e.marks.release();
            wait_posted("ответ «Проверить»", since, 1, Duration::from_secs(6));
            wait_for(&e.jobs, "очередь выполнена", Duration::from_secs(2), || true);
            if what == "закрыли" {
                e.show();
            }
            if !e.result().is_empty() || e.w().get_marking_checking() {
                wrong.push(format!("{what}, HTTP {code}: «{}», занята {}", e.result(), e.w().get_marking_checking()));
            }
            // а проверка заново отвечает уже об этой форме
            e.marks.say(400, NOT_FILLED);
            let said = e.checked();
            if !said.starts_with("Адрес и пароль верны") {
                wrong.push(format!("{what}, HTTP {code}: проверили снова — «{said}»"));
            }
        }
    }
    none_of(wrong);
}

/// Две проверки — Интрасервиса и маркировки — друг другу не мешают: у каждой свои слова.
fn the_two_checks_do_not_mix(jobs: &Jobs) {
    let e = Env::open("both", jobs, json!({}));
    e.marks.hold();
    e.check();
    assert!(e.marks.reached(1), "«Проверить» спросила");
    e.w().invoke_check_connection();
    let other = e.w().get_check_result().to_string();
    assert!(!other.is_empty() && !e.w().get_checking(), "проверка сама: Интрасервис отказал сразу — «{other}»");
    e.marks.release();
    e.until("ответ", || !e.w().get_marking_checking());
    let want = (format!("Адрес и пароль верны. Сервер ответил: {NOT_FILLED}"), other);
    assert_eq!((e.result(), e.w().get_check_result().to_string()), want);
}

// ---------- пароль ----------

fn the_password_is_seen_nowhere(jobs: &Jobs) {
    let e = Env::open("secret", jobs, json!({}));
    let token = basic(LOGIN, PASSWORD);
    let mut wrong = Vec::new();
    for code in [200, 400, 500] {
        e.marks.say(code, format!("Вход {token}, пароль {PASSWORD}"));
        let said = e.checked();
        for secret in [PASSWORD, PASSWORD_WORD, token.trim_start_matches("Basic ")] {
            if said.contains(secret) || e.on_screen(secret) {
                wrong.push(format!("HTTP {code}: «{secret}» виден: {said}"));
            }
        }
        if !said.contains("Вход") {
            wrong.push(format!("HTTP {code}: слова сервера потеряны: «{said}»"));
        }
    }
    // набранный — закрыт точками: значением поля чтец экрана его не прочтёт
    e.type_into("Пароль", "секрет1");
    if e.w().get_marking_password() != "секрет1" {
        wrong.push(format!("набрано не в то поле: «{}»", e.w().get_marking_password()));
    }
    e.save();
    for file in fs::read_dir(&e.dir).unwrap().flatten() {
        let text = String::from_utf8_lossy(&fs::read(file.path()).unwrap()).into_owned();
        for secret in [PASSWORD, PASSWORD_WORD, "секрет1", token.trim_start_matches("Basic ")] {
            if text.contains(secret) {
                wrong.push(format!("{}: «{secret}» в файле", file.path().display()));
            }
        }
    }
    none_of(wrong);
}

/// Как у пароля Интрасервиса: ни Ctrl+C, ни Ctrl+X, ни меню правой кнопки — буфер Windows помнит всё и уходит в облако.
fn the_password_is_not_copied(jobs: &Jobs) {
    let e = Env::open("copy", jobs, json!({}));
    e.type_into("Пароль", "секрет1");
    let mut wrong = Vec::new();
    for key in ["c", "x", "с", "ч", "С", "Ч"] {
        set_clipboard("прежнее");
        e.key("a", true);
        e.key(key, true);
        if clipboard().as_deref() != Some("прежнее") || e.w().get_marking_password() != "секрет1" {
            wrong.push(format!("Ctrl+{key}: в буфере {:?}, в поле «{}»", clipboard(), e.w().get_marking_password()));
        }
    }
    set_clipboard("вставленный");
    e.key("a", true);
    e.key("v", true);
    if e.w().get_marking_password() != "вставленный" {
        wrong.push(format!("вставить пароль нельзя: «{}»", e.w().get_marking_password()));
    }
    let markup = include_str!("../ui/board.slint");
    let opener = |at: usize| markup[..at].rfind('{').map(|i| markup[..i].trim_end()).unwrap_or("");
    match markup.find("text <=> root.marking-password;") {
        Some(at) if opener(at).ends_with("PasswordBox") => {}
        _ => wrong.push("поле пароля — `PasswordBox`: у `LineEdit` в меню правой кнопки есть «Копировать»".into()),
    }
    none_of(wrong);
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "неверно {}:\n  {}", wrong.len(), wrong.join("\n  "));
}

#[test]
fn the_marking_section_of_the_settings_window() {
    let (_windows, jobs) = install();
    type Section = (&'static str, fn(&Jobs));
    let sections: [Section; 20] = [
        ("раздел на месте", the_section_is_in_its_place),
        ("свой режим", the_personal_mode_hides_the_section),
        ("сохранённое показано", the_form_shows_what_is_saved),
        ("набранное сохранено", typed_fields_are_saved),
        ("сохранили другое", saving_something_else_leaves_it_alone),
        ("другой сервер", the_stored_password_does_not_go_to_another_host),
        ("адрес целиком", an_address_must_be_whole),
        ("спрятанный раздел", a_hidden_section_is_not_saved),
        ("тот же сервер, другой путь", another_path_of_the_same_host_keeps_the_password),
        ("через пустой адрес", an_empty_address_does_not_open_the_way_for_the_password),
        ("«Проверить»: слова", the_check_says_what_the_server_said),
        ("«Проверить»: по форме", the_check_takes_the_form),
        ("«Проверить»: полей нет", without_the_fields_nothing_is_asked),
        ("«Проверить»: второе нажатие", while_it_checks_a_second_press_does_nothing),
        ("«Проверить»: ответ другой форме", an_answer_to_another_form_is_not_shown),
        ("две проверки", the_two_checks_do_not_mix),
        ("пароль нигде", the_password_is_seen_nowhere),
        ("пароль не копируется", the_password_is_not_copied),
        ("адрес не для http", the_http_warning),
        ("пароль не шифруется", a_password_that_cannot_be_locked_is_not_saved),
    ];
    let only = std::env::var("MARKING").unwrap_or_default();
    let mut failed: Vec<String> = Vec::new();
    for (name, run) in sections.into_iter().filter(|(name, _)| name.contains(&only)) {
        if let Err(e) = catch_unwind(AssertUnwindSafe(|| run(&jobs))) {
            let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failed.push(format!("--- {name}\n{text}"));
        }
        jobs.lock().unwrap().clear();
    }
    assert!(failed.is_empty(), "не прошли разделы ({}):\n{}", failed.len(), failed.join("\n"));
}

fn the_http_warning(jobs: &Jobs) {
    let e = Env::open("http", jobs, json!({"MarkingUrl": "https://mark.example.ru/orders"}));
    assert_eq!((e.w().get_marking_url_warning().as_str(), e.see(HTTP)), ("", 0), "https — предупреждать не о чем");
    e.typed(|w| (w.set_marking_url("http://mark.example.ru/orders".into()), w.set_marking_password("п".into())).0);
    assert_eq!((e.w().get_marking_url_warning().as_str(), e.see(HTTP)), (HTTP, 1));
    assert_eq!(e.w().get_base_url_warning(), "", "а у Интрасервиса — своё");
    assert!(e.save(), "предупреждение сохранить не мешает: {}", e.w().get_save_error());
}

/// Пароль не зашифровать — не записано ничего, открытым текстом тем более.
fn a_password_that_cannot_be_locked_is_not_saved(jobs: &Jobs) {
    let e = Env::open("lock", jobs, json!({}));
    e.app.use_protector(|_| Err("нет ключа".into()));
    let before = e.text();
    e.typed(|w| w.set_marking_password("секрет1".into()));
    assert!(!e.save(), "окно остаётся открытым");
    assert_eq!((e.w().get_save_error().as_str(), e.text()), ("Не удалось сохранить: нет ключа", before));
    let said = e.checked();
    assert_eq!((said.as_str(), e.marks.counts()), ("Не удалось: нет ключа", (0, 0)), "и «Проверить» говорит почему, никого не спросив");
}
