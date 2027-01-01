//! Скриншот, файл, письмо — заметкой на открытую карточку (1.15.0) для проверок `paste_app` и `paste_look`: доска над поддельным Интрасервисом
//! (`finder_world.rs`), папка базы, свой буфер обмена, файлы «из Проводника» и оболочка Windows, которая только записывает. Клавиши — событиями
//! окна, перетаскивание — событиями winit тому же `repaint::on_event`, которому их отдаёт фильтр окна. Часы окна стоят, пока проверка их не
//! передвинет: шестьдесят миллисекунд броска и пять секунд до захода проходят ровно. Подключается `#[path = "common/paste_kit.rs"] mod desk;`
//! рядом с `mod common;`, `mod kit;` (centre_kit), `mod look;` и `mod world;`. Люди и заявки придуманы.
//!
//! Имена, по которым проверки (и чтец экрана) находят новое: поле заметки — «Новая заметка» (text-input, набранное — accessible-value); файл
//! заметки — кнопка (button) с его именем, как оно показано: «скриншот 14:05», «письмо.msg»; ✕ — по-прежнему «Удалить заметку». Строка под
//! заголовком «Заметки» — `note-message` окна, подсказка перетаскивания — `drop-hint`; на экране обе — своими словами.

#![allow(dead_code)]

use crate::common::index_kit;
use crate::common::window::{Headless, Jobs, Windows, set_clipboard};
use crate::kit::{self, Setup};
use crate::look::{self, Rect, Role};
use crate::world::{Env, card_key};
use i_slint_backend_testing::ElementHandle;
use serde_json::{Value, json};
use slint::platform::software_renderer::PremultipliedRgbaColor;
use slint::platform::{Clipboard, EventLoopProxy, Key, Platform, WindowAdapter, WindowEvent};
use slint::winit_030::winit::dpi::PhysicalPosition;
use slint::winit_030::winit::event::{DeviceId, WindowEvent as WinitEvent};
use slint::{ComponentHandle, SharedString};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::{Duration, Instant};
use ticketboard::MainWindow;
use ticketboard::app::repaint::on_event;
use ticketboard::board::{Note, Ticket, parse_tickets};
use ticketboard::clipboard::Pasted;
use ticketboard::intraservice::Found;
use ticketboard::shell::Shell;

/// Файл заявки лежит в базе, и создана она по нему в августе, хотя у сервера — в октябре: видно, откуда взят месяц.
pub const A: i32 = 901;
/// Файла в базе нет: месяц — у сервера, 2026-10.
pub const B: i32 = 902;
/// Своя карточка, без номера.
pub const OWN: i32 = 1;

pub const STORING: &str = "кладу в базу…";
pub const FIELD: &str = "Новая заметка";
pub const DELETE: &str = "Удалить заметку";
/// Время в именах файлов, что уже лежат у заметок.
pub const STAMP: &str = "заметка 2026-12-29 14-05-12";
/// Столько после последней правки заметок начинается заход, мс.
pub const PAUSE: u64 = 5_000;
/// Столько после последнего брошенного файла бросок считается оконченным, мс.
pub const GATHER: u64 = 60;

// ---------- часы ----------

static CLOCK: AtomicU64 = AtomicU64::new(1_000);

/// Окно без экрана (`window.rs`), но с часами проверки.
struct Clocked(Headless);

impl Platform for Clocked {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        self.0.create_window_adapter()
    }
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(CLOCK.load(SeqCst))
    }
    fn cursor_flash_cycle(&self) -> Duration {
        Duration::ZERO
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        self.0.new_event_loop_proxy()
    }
    fn set_clipboard_text(&self, text: &str, which: Clipboard) {
        self.0.set_clipboard_text(text, which);
    }
    fn clipboard_text(&self, which: Clipboard) -> Option<String> {
        self.0.clipboard_text(which)
    }
}

/// Передвинуть часы окна: таймеры, чей срок вышел, срабатывают здесь же.
pub fn pass_time(ms: u64) {
    CLOCK.fetch_add(ms, SeqCst);
    update();
}

pub fn update() {
    slint::platform::update_timers_and_animations();
}

// ---------- сценарии ----------

pub type Scenario = (&'static str, fn(&Jobs));

thread_local! {
    static WINDOWS: RefCell<Option<Windows>> = const { RefCell::new(None) };
}

/// Все окна процесса, по порядку создания.
pub fn windows() -> Windows {
    WINDOWS.with(|w| w.borrow().clone().expect("окна ставит run"))
}

/// Один `#[test]` на файл: платформа окна ставится раз; каждый сценарий под `catch_unwind`, упавший не прячет следующий.
pub fn run(scenarios: &[Scenario]) {
    let (windows, jobs): (Windows, Jobs) = Default::default();
    let headless = Headless { windows: windows.clone(), start: Instant::now(), jobs: jobs.clone() };
    crate::common::window::stand_on_day();
    slint::platform::set_platform(Box::new(Clocked(headless))).unwrap();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows));
    // `PASTE=часть имени` — только эти сценарии: круг при работе
    let only = std::env::var("PASTE").unwrap_or_default();
    let mut failed = Vec::new();
    for &(name, scenario) in scenarios.iter().filter(|(name, _)| name.contains(&only)) {
        let start = Instant::now();
        if catch_unwind(AssertUnwindSafe(|| scenario(&jobs))).is_err() {
            eprintln!("УПАЛ: {name}");
            failed.push(name);
        }
        jobs.lock().unwrap().clear(); // ответы закрытой программы
        eprintln!("{} мс: {name}", start.elapsed().as_millis());
    }
    assert!(failed.is_empty(), "упали сценарии ({} из {}): {failed:#?}", failed.len(), scenarios.len());
}

/// Всё неверное — сразу: первое не прячет остальные.
#[track_caller]
pub fn none_of(wrong: Vec<String>) {
    let shown = &wrong[..wrong.len().min(12)];
    assert!(wrong.is_empty(), "неверно {}:\n  {}", wrong.len(), shown.join("\n  "));
}

// ---------- доска ----------

/// Что сказали оболочке Windows и что она отвечает.
#[derive(Default)]
pub struct Told {
    pub opened: RefCell<Vec<PathBuf>>,
    /// Показанное в папке.
    pub shown: RefCell<Vec<PathBuf>>,
    /// Окончание имени, которое Windows считает опасным.
    pub dangerous: RefCell<String>,
    /// Почему файл не открывается.
    pub refuses: RefCell<String>,
    /// Файлы с пометкой «из интернета».
    pub marked: RefCell<Vec<PathBuf>>,
    /// Какие файлы пометили и адрес заявки в пометке.
    pub marks: RefCell<Vec<(PathBuf, String)>>,
    /// Диск пометок не хранит.
    pub no_marks: Cell<bool>,
}

pub struct Desk {
    pub e: Env,
    pub shell: Rc<Told>,
    copied: Rc<RefCell<Pasted>>,
}

/// Сочетания, которыми вставляют.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    CtrlV,
    /// Та же клавиша на русской раскладке.
    CtrlM,
    /// Она же при Caps Lock.
    CtrlBigM,
    ShiftInsert,
    /// Правый Shift: для Slint это другая клавиша.
    RightShiftInsert,
}

pub const PRESSES: [Press; 5] = [Press::CtrlV, Press::CtrlM, Press::CtrlBigM, Press::ShiftInsert, Press::RightShiftInsert];

/// Файл заявки, каким его пишет выгрузка; `created` — когда заявку создали.
pub fn ticket_file(n: i32, created: Option<&str>) -> String {
    let found =
        Found { created: created.map(index_kit::date), ..index_kit::ticket(n, &format!("Заявка {n}"), "Не печатает") };
    index_kit::file_of(&found, &[], &url_of(n))
}

/// Ссылка карточки.
pub fn url_of(n: i32) -> String {
    format!("https://hd.example/Task/View/{n}")
}

/// Заметка карточки в `tickets.json`: `n` — для номера и порядка.
pub fn note(n: i32, text: &str, files: &[&str]) -> Value {
    json!({"Id": format!("9b2f6c1e-0000-4000-8000-{n:012}"), "CreatedAt": format!("2026-12-29T14:{:02}:12+03:00", 59 - n), "Text": text, "Files": files})
}

pub fn desk(name: &str, jobs: &Jobs) -> Desk {
    desk_with(name, jobs, json!({}), &[], true)
}

/// Карточки A, B и своя; `settings` — поверх обычных (открытые заявки идут в базу, автообновление 15 минут), `notes` — заметки карточек.
pub fn desk_with(name: &str, jobs: &Jobs, settings: Value, notes: &[(i32, Vec<Value>)], owner: bool) -> Desk {
    let mut cards = vec![
        kit::card(A, "InProgress"),
        kit::card(B, "InProgress"),
        json!({"Id": card_key(OWN), "Title": "Своё дело", "Status": "InProgress"}),
    ];
    cards[0]["Description"] = "Не печатает с утра".into();
    cards[0]["Url"] = url_of(A).into();
    for (n, notes) in notes {
        let card = cards.iter_mut().find(|c| c["Id"] == card_key(*n).as_str()).expect("карточка есть");
        card["Notes"] = Value::from(notes.clone());
    }
    let d = Desk::around(kit::boot(name, jobs, Setup { cards, settings, owner }));
    fs::create_dir_all(d.desktop()).unwrap();
    d.lay(&format!("tickets/2026-08/{A} — Заявка {A}.md"), ticket_file(A, Some("2026-08-15T10:00:00+03:00")));
    d
}

/// Нарисованное окно: точки строками сверху.
#[derive(PartialEq)]
pub struct Picture {
    pub points: Vec<(u8, u8, u8)>,
    pub width: usize,
}

/// Картинка из буфера: разная для каждого `n`.
pub fn picture(n: u8) -> Vec<u8> {
    [&b"\x89PNG\r\n\x1a\n"[..], &[n; 40]].concat()
}

/// Имя файла заметки в базе: без своего имени — картинка из буфера.
pub fn stored(name: &str) -> String {
    if name.is_empty() { format!("{STAMP}.png") } else { format!("{STAMP} — {name}") }
}

/// Имена файлов заметки без времени: «.png», « — отчёт.xlsx»; начало — «заметка» и миг заметки, иначе — имя целиком.
pub fn ends(note: &Note) -> Vec<String> {
    let start = format!("заметка {}", note.created_at.format("%Y-%m-%d %H-%M-%S"));
    note.files.iter().map(|name| name.strip_prefix(&start).unwrap_or(name).to_string()).collect()
}

pub fn texts(notes: &[Note]) -> Vec<String> {
    notes.iter().map(|n| n.text.clone()).collect()
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            walk(&entry.path(), out);
        } else {
            out.push(entry.path());
        }
    }
}

impl Desk {
    /// Буфер, файлы и оболочка проверки — вокруг открытой программы.
    pub fn around(e: Env) -> Desk {
        // панель сама ничего не читает: запросы — только те, что нужны заметке
        e.app.use_panel_pause(Duration::from_secs(1_000_000));
        e.app.use_answer_watch(Duration::from_secs(1_000_000));
        e.app.use_index_pause(Duration::ZERO);
        let copied = Rc::new(RefCell::new(Pasted::Nothing));
        let from = copied.clone();
        e.app.use_pasted(move || from.borrow().clone());
        e.app.use_clipboard_text(crate::common::window::clipboard);
        let shell = Rc::new(Told::default());
        let (open, show, danger, mark, marked) = (shell.clone(), shell.clone(), shell.clone(), shell.clone(), shell.clone());
        e.app.use_shell(Shell {
            open: Rc::new(move |path| {
                open.opened.borrow_mut().push(path.to_path_buf());
                let why = open.refuses.borrow().clone();
                if why.is_empty() { Ok(()) } else { Err(why) }
            }),
            show_in_folder: Rc::new(move |path| show.shown.borrow_mut().push(path.to_path_buf())),
            is_dangerous: Rc::new(move |path| {
                let end = danger.dangerous.borrow().clone();
                !end.is_empty() && path.to_string_lossy().ends_with(&end)
            }),
            mark: Rc::new(move |path, ticket, _| {
                mark.marks.borrow_mut().push((path.to_path_buf(), ticket.to_string()));
                !mark.no_marks.get()
            }),
            is_marked: Rc::new(move |path| marked.marked.borrow().iter().any(|p| p == path)),
            marks_matter: true, // как в Windows
            ..Shell::default()
        });
        let d = Desk { e, shell, copied };
        // весь раздел заметок на виду, без прокрутки
        d.size(1280, 1500);
        d
    }

    /// Та же папка, программа открыта заново.
    pub fn reopened(self) -> Desk {
        let mut e = self.e;
        kit::reopen(&mut e, true);
        Desk::around(e)
    }

    pub fn w(&self) -> &MainWindow {
        &self.e.app.window
    }

    pub fn window(&self) -> &slint::Window {
        self.w().window()
    }

    pub fn size(&self, width: u32, height: u32) {
        kit::size(self.window(), width, height);
    }

    // ----- карточки

    pub fn open(&self, n: i32) {
        self.w().invoke_select(card_key(n).into());
        update();
    }

    /// Карточка, как она записана на диск; удалённой нет.
    pub fn saved(&self, n: i32) -> Option<Ticket> {
        self.e.app.save_now();
        let all = parse_tickets(&fs::read_to_string(self.e.dir.join("tickets.json")).unwrap()).unwrap();
        all.into_iter().find(|t| t.id == card_key(n))
    }

    /// Заметки карточки, новые первыми.
    pub fn notes(&self, n: i32) -> Vec<Note> {
        self.saved(n).map_or(Vec::new(), |t| t.notes)
    }

    // ----- база

    pub fn lay(&self, rel: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.e.base.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    /// К заявке `n` приложены файлы с этими словами, и база их уже прочла: `texts/…` и строка в таблице базы.
    pub fn attach(&self, n: i32, files: &[(&str, &str)]) {
        use ticketboard::export::texts::{Owner, Shot, file_of, format};
        let owner = Owner { id: n, month: "2026-12".into() };
        let shot = |(k, (name, words)): (usize, &(&str, &str))| {
            let file = k as i32 + 5;
            Shot { file, name: format!("{file} — {name}"), size: 9, lines: Ok(words.lines().map(str::to_string).collect()) }
        };
        let shots: Vec<Shot> = files.iter().enumerate().map(shot).collect();
        self.lay(&file_of(&owner), format(&owner, &shots));
        self.lay("tickets.csv", format!("\u{FEFF}id;title;status;file\r\n{n};Отгрузки;Открыта;tickets/2026-12/{n} — Отгрузки.md\r\n"));
    }

    /// Всё, что лежит в `files` этой папки базы: «2026-08/901/имя» → байты.
    pub fn files_in(&self, base: &Path) -> BTreeMap<String, Vec<u8>> {
        let (root, mut all) = (base.join("files"), Vec::new());
        walk(&root, &mut all);
        let rel = |p: &Path| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        all.iter().map(|p| (rel(p), fs::read(p).unwrap_or_default())).collect()
    }

    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        self.files_in(&self.e.base)
    }

    pub fn journal(&self) -> String {
        fs::read_to_string(self.e.dir.join("errors.log")).unwrap_or_default()
    }

    // ----- сервер

    /// Сколько раз у сервера спросили эту заявку.
    pub fn asked(&self, n: i32) -> usize {
        self.e.fence();
        self.e.count(&format!("/api/task/{n}"))
    }

    /// Не отвечать про эту заявку, пока не `release`.
    pub fn hold(&self, n: i32) {
        self.e.world.holds.lock().unwrap().push(format!("/api/task/{n}"));
    }

    pub fn release(&self) {
        self.e.world.holds.lock().unwrap().clear();
    }

    // ----- буфер и файлы человека

    fn desktop(&self) -> PathBuf {
        self.e.dir.join("рабочий стол")
    }

    /// Файл на рабочем столе.
    pub fn file(&self, name: &str, bytes: &str) -> PathBuf {
        let path = self.desktop().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }

    /// Файл, которого не взять: нет такого, папка, больше пятидесяти мегабайт.
    pub fn missing(&self) -> PathBuf {
        self.desktop().join("пропал.txt")
    }

    pub fn folder(&self) -> PathBuf {
        let path = self.desktop().join("папка");
        fs::create_dir_all(&path).unwrap();
        path
    }

    pub fn huge(&self) -> PathBuf {
        let path = self.file("архив.zip", "");
        fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(50 * 1024 * 1024 + 1).unwrap();
        path
    }

    /// Скопировано не словами: слов в буфере нет.
    pub fn copy(&self, what: Pasted) {
        set_clipboard("");
        self.copy_only(what);
    }

    /// Что ответит программе её взгляд в буфер; слова, что в нём для полей, — прежние.
    pub fn copy_only(&self, what: Pasted) {
        *self.copied.borrow_mut() = what;
    }

    pub fn copy_text(&self, text: &str) {
        self.copy(Pasted::Text);
        set_clipboard(text);
    }

    // ----- клавиши

    pub fn key(&self, text: impl Into<SharedString>) {
        look::key(self.window(), text, false);
    }

    /// Новая строка в поле.
    pub fn shift_enter(&self) {
        self.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
        self.key(Key::Return);
        self.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
        update();
    }

    pub fn type_text(&self, text: &str) {
        text.chars().for_each(|c| self.key(c.to_string()));
    }

    pub fn press(&self, how: Press) {
        self.hold_down(how, 0);
    }

    /// Держать сочетание, пока Windows не повторит его `repeats` раз.
    pub fn hold_down(&self, how: Press, repeats: usize) {
        let (with, text): (Key, SharedString) = match how {
            Press::CtrlV => (Key::Control, "v".into()),
            Press::CtrlM => (Key::Control, "м".into()),
            Press::CtrlBigM => (Key::Control, "М".into()),
            Press::ShiftInsert => (Key::Shift, Key::Insert.into()),
            Press::RightShiftInsert => (Key::ShiftR, Key::Insert.into()),
        };
        let send = |event| {
            self.window().dispatch_event(event);
            update();
        };
        send(WindowEvent::KeyPressed { text: with.into() });
        send(WindowEvent::KeyPressed { text: text.clone() });
        (0..repeats).for_each(|_| send(WindowEvent::KeyPressRepeated { text: text.clone() }));
        send(WindowEvent::KeyReleased { text });
        send(WindowEvent::KeyReleased { text: with.into() });
    }

    /// Скопировали и нажали Ctrl+V.
    pub fn paste(&self, what: Pasted) {
        self.copy(what);
        self.press(Press::CtrlV);
    }

    /// То же, и дождаться конца.
    #[track_caller]
    pub fn put(&self, what: Pasted) {
        self.paste(what);
        self.settled();
    }

    pub fn focus_board(&self) {
        self.w().invoke_focus_board();
        update();
    }

    // ----- панель

    /// Строка под заголовком «Заметки».
    pub fn said(&self) -> String {
        self.w().get_note_message().to_string()
    }

    /// Дождаться, пока «кладу в базу…» сменится итогом.
    #[track_caller]
    pub fn settled(&self) {
        self.e.wait("файлы положены или сказано, почему нет", || self.said() != STORING);
    }

    /// Поле новой заметки; панель закрыта или доска только для чтения — его нет.
    pub fn field_at(&self) -> Option<ElementHandle> {
        look::find(self.w(), FIELD, Role::TextInput).into_iter().next()
    }

    #[track_caller]
    fn the_field(&self) -> ElementHandle {
        self.field_at().unwrap_or_else(|| panic!("в панели нет поля «{FIELD}»"))
    }

    /// Что набрано в поле заметки.
    #[track_caller]
    pub fn field(&self) -> String {
        self.the_field().accessible_value().unwrap_or_default().replace("\r\n", "\n")
    }

    /// Дописать в поле заметки, как руками: щелчок, конец текста, буквы.
    #[track_caller]
    pub fn write(&self, text: &str) {
        self.click_field();
        self.type_text(text);
    }

    #[track_caller]
    pub fn click_field(&self) {
        let (x, y) = look::rect(&self.the_field()).centre();
        look::click_at(self.window(), x, y);
        look::key(self.window(), Key::End, true);
    }

    /// Кнопки с этим именем сверху вниз.
    pub fn buttons(&self, name: &str) -> Vec<Rect> {
        let mut all: Vec<Rect> = look::find(self.w(), name, Role::Button).iter().map(look::rect).collect();
        all.sort_by(|a, b| a.y.total_cmp(&b.y));
        all
    }

    /// Щёлкнуть `n`-ю сверху кнопку с этим именем.
    #[track_caller]
    pub fn click(&self, name: &str, n: usize) {
        let all = self.buttons(name);
        let Some(at) = all.get(n) else { panic!("кнопок «{name}» на экране {}, а нужна {}-я", all.len(), n + 1) };
        let (x, y) = at.centre();
        look::click_at(self.window(), x, y);
    }

    /// Есть ли на экране такие слова.
    pub fn sees(&self, words: &str) -> bool {
        !look::texts_with(self.w(), words).is_empty()
    }

    // ----- перетаскивание

    /// Событие winit — фильтру окна доски.
    pub fn winit(&self, event: WinitEvent) {
        let _ = on_event(&self.w().as_weak(), &event);
        update();
    }

    /// Файлы внесли в окно.
    pub fn over(&self, files: &[PathBuf]) {
        files.iter().for_each(|f| self.winit(WinitEvent::HoveredFile(f.clone())));
    }

    /// И унесли.
    pub fn away(&self) {
        self.winit(WinitEvent::HoveredFileCancelled);
    }

    /// Отпустили.
    pub fn release_files(&self, files: &[PathBuf]) {
        files.iter().for_each(|f| self.winit(WinitEvent::DroppedFile(f.clone())));
    }

    /// Внесли и отпустили — весь бросок до конца его 60 мс.
    pub fn drag(&self, files: &[PathBuf]) {
        self.over(files);
        self.release_files(files);
        pass_time(GATHER);
    }

    /// Мышь ходит по окну: событие видит и фильтр, и само окно.
    pub fn mouse(&self, x: f32, y: f32) {
        self.winit(WinitEvent::CursorMoved { device_id: DeviceId::dummy(), position: PhysicalPosition::new(x.into(), y.into()) });
        look::move_to(self.window(), x, y);
    }

    /// Подсказка поверх окна; пусто — её нет.
    pub fn hint(&self) -> String {
        self.w().get_drop_hint().to_string()
    }

    // ----- картинка

    /// Окно доски, нарисованное сейчас (масштаб 1).
    pub fn drawn(&self) -> Picture {
        let window = {
            let all = windows();
            let all = all.borrow();
            all[all.len() - 5].clone() // пять окон на приложение, доска — первое
        };
        let size = self.window().size();
        let mut picture = vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
        window.request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut picture, size.width as usize);
        });
        Picture { points: picture.iter().map(|p| (p.red, p.green, p.blue)).collect(), width: size.width as usize }
    }
}
