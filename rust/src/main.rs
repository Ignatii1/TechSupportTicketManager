//! Запуск программы: окно доски, трей, глобальная клавиша (быстрое добавление по клавише из настроек). Доску держит
//! другая копия программы (или прежняя TicketBoard.exe на C#) — выход без окна; папка не пишется или `tickets.json` не прочитан — окно с
//! причиной и выход (`startup`). Закрытие окна прячет его в трей, выход — из
//! меню трея, как у TicketBoard.exe; при выходе — запись доски.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![warn(clippy::unwrap_used, clippy::undocumented_unsafe_blocks, clippy::allow_attributes_without_reason)]

use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use ticketboard::Tray;
use ticketboard::app::{App, show_board};
use ticketboard::autoexport::FIRST_PASS;
use ticketboard::crash;
use ticketboard::diagnostics;
use ticketboard::metrics::since_start;
use ticketboard::tray::{self, TrayAction};

/// Окно с ошибкой: у exe нет консоли, без него падение было бы молчаливым. В `errors.log` — только когда доска своя
/// (`run` ставит свой обработчик): в режиме чтения программа ничего не пишет.
#[cfg(windows)]
fn fail(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    use windows::core::HSTRING;
    // SAFETY: строки живут до конца вызова
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Заявки"), MB_ICONERROR) };
}

/// Размер значка трея: `GetSystemMetrics(SM_CXSMICON)`, не меньше 16 (как `IconUtilities.GetRequiredCustomIconSize` у C#).
#[cfg(windows)]
fn tray_px() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    // SAFETY: вызов без указателей
    (unsafe { GetSystemMetrics(SM_CXSMICON) }).max(16) as u32
}

#[cfg(not(windows))]
fn tray_px() -> u32 {
    16
}

/// Панель задач тёмная: `SystemUsesLightTheme` = 0 (значения нет или не прочиталось — тёмная, как у старых Windows).
#[cfg(windows)]
fn taskbar_dark() -> bool {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::{HSTRING, w};
    let (mut light, mut size) = (1u32, 4u32);
    // SAFETY: указатели на локальные переменные живут до конца вызова, `size` — размер `light`
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    read.is_err() || light == 0
}

#[cfg(not(windows))]
fn taskbar_dark() -> bool {
    true
}

/// Что нарисовано на значке сейчас: размер, тема панели задач, тема окна, число и точка.
type Drawn = (u32, bool, bool, tray::Badge);

/// Рисует значок трея заново, только если изменилось то, что на нём нарисовано (`last`).
fn redraw_tray(tray: &Tray, window: &ticketboard::MainWindow, badge: tray::Badge, last: &Cell<Option<Drawn>>) {
    let dark = window.global::<ticketboard::Palette>().get_color_scheme() == slint::language::ColorScheme::Dark;
    let now = (tray_px(), taskbar_dark(), dark, badge);
    if last.get() == Some(now) {
        return;
    }
    last.set(Some(now));
    let pixels = tray::icon(now.0, now.1, now.2, badge);
    let buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pixels, now.0, now.0);
    tray.set_picture(slint::Image::from_rgba8(buffer));
}

#[cfg(not(windows))]
fn fail(text: &str) {
    eprintln!("{text}");
}

/// Раз в столько окно показывает, что отвечает.
const LOOKS_EVERY: Duration = Duration::from_secs(2);

fn main() {
    // запуск по этапам (строка цифр): до `main` — загрузка exe и библиотек, проверка антивирусом
    let started = since_start();
    crash::install(None, fail);
    match run(started) {
        Err(e) => fail(&format!("Окно не открылось: {e}")),
        // нажали «Перезапустить»: доска записана и отпущена — её возьмёт новая
        Ok(Some(exe)) => {
            if let Err(e) = std::process::Command::new(&exe).spawn() {
                fail(&format!("Новая версия не запустилась: {e}\nЗапустите её сами: {}", exe.display()));
            }
        }
        Ok(None) => {}
    }
}

/// Работа до выхода; ответ — что запустить после неё.
fn run(started: Option<Duration>) -> Result<Option<std::path::PathBuf>, slint::PlatformError> {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| ".".into());
    // порядок как у `App.OnStartup`: мьютекс → проба записи → `tickets.json`; доска своя, пока жив `owner`. Второй запуск
    // выходит молча, остальное — окном с причиной: доски «только для чтения» здесь больше нет
    let (owner, tickets) = match ticketboard::startup::prepare(&dir, ticketboard::single::take()) {
        Ok(started) => started,
        Err(ticketboard::startup::Stop::Quiet) => return Ok(None),
        Err(ticketboard::startup::Stop::Box(text)) => {
            fail(&text);
            return Ok(None);
        }
    };
    // доска своя — и журнал с диагностикой тоже
    ticketboard::journal::rotate(&dir);
    diagnostics::start(&dir);
    let app = Rc::new(App::open_with(&dir, true, tickets)?);
    // не вышло — выключение сочтётся обрывом, а замираний не видно
    ticketboard::session::watch(LOOKS_EVERY, || diagnostics::look(LOOKS_EVERY), diagnostics::stop);
    app.startup_stage("до main", started);
    app.startup_stage("доска и окна", since_start());
    let _owner = owner; // до конца `run`: после записи доски
    if app.writable() {
        crash::install(Some(dir.clone()), fail);
    }
    app.window.window().on_close_requested(|| CloseRequestResponse::HideWindow);
    // `--minimized` (автозапуск): доска остаётся в трее
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !ticketboard::startup::minimized(&args) {
        app.window.show()?;
    }
    app.startup_stage("окно", since_start());
    let shown = app.clone();
    Timer::single_shot(Duration::ZERO, move || shown.mark_shown());
    let _ticking = tick(&app);
    let tray = Tray::new()?;
    let autostart = show_autostart(&tray);
    wire_tray(&tray, &app, &dir, &autostart);
    let _menu = watch_tray(&tray, &app, &autostart);
    // автообновление и автовыгрузка — один таймер (`timer.Tick` у C#): первый заход через 15 с после запуска, дальше — по
    // периоду автообновления; сначала заход автообновления, после него — автовыгрузки (нет сервера, оба выключены, доска
    // только для чтения — таймера нет)
    let auto = Rc::new(Timer::default());
    arm_auto(&app, &auto);
    show_news(&app);
    let mut start_notes: Vec<(String, String)> = Vec::new();
    let _hotkey = take_hotkey(&app, &auto, &mut start_notes);
    start_notes.extend(tray::http_note(app.has_client(), &app.base_url()));
    start_notes.extend(tray::settings_problem_note(&app.settings_problem()));
    // уведомления запуска (проблема настроек, клавиша, http) — как у C#; окно значка Slint появляется с циклом событий, так что
    // показ — первым его делом
    Timer::single_shot(Duration::ZERO, move || {
        for (title, text) in &start_notes {
            ticketboard::notify::show(title, text, Box::new(|| {}));
        }
    });
    app.startup_stage("трей и клавиша", since_start());
    slint::run_event_loop_until_quit()?;
    app.finish(); // заход бросает работу, пришедшее от потоков разобрано (отметка выгрузки), правки последних 600 мс записаны
    diagnostics::stop();
    Ok(app.restart())
}

/// Память — раз в две секунды, день, диагностика и вопрос о новой версии — раз в минуту. Таймеры живут, пока жив ответ.
fn tick(app: &Rc<App>) -> [Timer; 2] {
    let memory = Timer::default();
    let watched = app.clone();
    memory.start(TimerMode::Repeated, Duration::from_secs(2), move || watched.look());
    let day = Timer::default();
    let aged = app.clone();
    day.start(TimerMode::Repeated, Duration::from_secs(60), move || {
        aged.tick();
        aged.note_facts();
        aged.ask_updates(); // не пора — ничего: раз в сутки, первый вопрос — через минуту после запуска
    });
    [memory, day]
}

/// Галочка «Запускать вместе с Windows» — по реестру.
fn show_autostart(tray: &Tray) -> Rc<Cell<bool>> {
    // 1.0 положили рядом с прежним exe (пре-релиз или C#-версия под другим именем): запись автозапуска, что вела на него,
    // переходит на этот — иначе Windows запускала бы старый exe, а галочка в трее стояла бы как ни в чём не бывало
    if let (Some(stored), Ok(exe)) = (ticketboard::autostart::stored(), std::env::current_exe())
        && ticketboard::autostart::repoint(&stored, &exe.display().to_string())
    {
        // не вышло — галочка ниже покажет, как есть
        let _ = ticketboard::autostart::set(true);
    }
    let autostart = Rc::new(Cell::new(ticketboard::autostart::is_enabled()));
    tray.set_autostart(autostart.get());
    autostart
}

/// Пункты меню значка.
fn wire_tray(tray: &Tray, app: &Rc<App>, dir: &std::path::Path, autostart: &Rc<Cell<bool>>) {
    let weak = app.window.as_weak();
    tray.on_open(move || {
        if let Some(w) = weak.upgrade() {
            show_board(&w, true);
        }
    });
    let shown = app.clone();
    tray.on_capture(move || shown.show_capture());
    // импорт и F5 из трея — без доски на экране, как у C#: итог показывает окно поверх доски, и доска выходит сама (`show_dialog`)
    let weak = app.window.as_weak();
    tray.on_import_mine(move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_import_mine();
        }
    });
    let weak = app.window.as_weak();
    tray.on_refresh_all(move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_refresh_all();
        }
    });
    // поиск из трея: окно поиска как было (`ShowSearch(null)`)
    let weak = app.window.as_weak();
    tray.on_open_search(move || {
        if let Some(w) = weak.upgrade() {
            w.invoke_open_search();
        }
    });
    let shown = app.clone();
    tray.on_open_centre(move || shown.show_centre());
    let data = dir.to_path_buf();
    tray.on_data_folder(move || open_folder(&data));
    let toggled = autostart.clone();
    let (journal, weak) = (dir.to_path_buf(), tray.as_weak());
    tray.on_toggle_autostart(move |on| {
        // запись не удалась — галочка встаёт по реестру, причина в журнале (как `LogError` у C#)
        if let Err(e) = ticketboard::autostart::set(on) {
            ticketboard::journal::append(&journal, &e);
        }
        toggled.set(ticketboard::autostart::is_enabled());
        if let Some(t) = weak.upgrade() {
            t.set_autostart(toggled.get());
        }
    });
    let shown = app.clone();
    tray.on_open_settings(move || shown.show_settings());
    tray.on_quit(|| {
        // цикл уже кончился — выходим и так
        let _ = slint::quit_event_loop();
    });
}

/// Значок, подсказка и подписи меню — по состоянию приложения. Таймер живёт, пока жив ответ.
fn watch_tray(tray: &Tray, app: &Rc<App>, autostart: &Rc<Cell<bool>>) -> Timer {
    // значок — число и точка с каждой сменой доски; размер и темы (панели задач, окна) могут смениться и без неё — их смотрит
    // таймер меню (`redraw_tray` рисует заново только при перемене)
    let (badge, drawn) = (Rc::new(Cell::new(app.tray_badge())), Rc::new(Cell::<Option<Drawn>>::new(None)));
    let (weak, window, shown) = (tray.as_weak(), app.window.as_weak(), badge.clone());
    let last = drawn.clone();
    app.on_tray_badge(move |b| {
        shown.set(b);
        // значок тот же — реестр и размер не читаем (это каждый набранный знак поиска доски); их смотрит таймер ниже
        if last.get().is_some_and(|d| d.3 == b) {
            return;
        }
        if let (Some(t), Some(w)) = (weak.upgrade(), window.upgrade()) {
            redraw_tray(&t, &w, b, &last);
        }
    });
    redraw_tray(tray, &app.window, badge.get(), &drawn);
    tray.set_tip(app.tray_tip().into());
    // ponytail: у `SystemTrayIcon` Slint нет сигнала «меню открывается» — подписи и серые пункты берутся из состояния
    // приложения каждые полсекунды (меню открыто дольше — оно обновится само); потолок — полсекунды отставания
    let menu = Timer::default();
    let (watched, weak) = (app.clone(), tray.as_weak());
    let mark = autostart.clone();
    let (window, shown, last) = (app.window.as_weak(), badge.clone(), drawn.clone());
    menu.start(TimerMode::Repeated, Duration::from_millis(500), move || {
        let Some(t) = weak.upgrade() else { return };
        let items = watched.tray_menu(mark.get());
        let by = |a: TrayAction| items.iter().find(|i| i.action == Some(a)).cloned();
        if let Some(capture) = by(TrayAction::Capture) {
            t.set_capture_title(capture.text.into());
        }
        // Интрасервис выключен — пунктов, которым он нужен, в меню нет
        let (import, refresh) = (by(TrayAction::Import), by(TrayAction::Refresh));
        t.set_alone(import.is_none());
        t.set_import_enabled(import.is_some_and(|i| i.enabled));
        t.set_refresh_enabled(refresh.is_some_and(|i| i.enabled));
        // размер значка и темы Windows меняются без событий для нас — тот же опрос
        if let Some(w) = window.upgrade() {
            redraw_tray(&t, &w, shown.get(), &last);
        }
    });

    // подсказка трея — число во «Входящих», перегруз и итог автовыгрузки (его присылает каждый заход: `auto_tick` после автообновления)
    let weak = tray.as_weak();
    app.on_tray_tip(move |tip| {
        if let Some(t) = weak.upgrade() {
            t.set_tip(tip.into());
        }
    });
    menu
}

/// Уведомление автообновления — у значка трея; щелчок — доска на экране, потом действие (`App.Notify` у C#).
fn show_news(app: &App) {
    let weak = app.window.as_weak();
    app.use_notify(move |note| {
        let weak = weak.clone();
        ticketboard::notify::show(
            &note.title,
            &note.text,
            Box::new(move || {
                if let Some(w) = weak.upgrade() {
                    show_board(&w, true);
                    w.invoke_notification_clicked();
                }
            }),
        )
    });
}

/// Клавиша, пока она занята.
type Hotkey = Rc<RefCell<Option<hotkey::Held>>>;

/// Клавиша занята — или почему нет: «не заработала» видно и в отчёте.
fn register_hotkey(app: &Rc<App>) -> Result<hotkey::Held, String> {
    let registered = hotkey::register(app);
    let why = registered.as_ref().err().map(String::as_str);
    diagnostics::done("Клавиша быстрого добавления", Duration::ZERO, why.map_or(Ok(()), Err));
    registered
}

/// Клавиша — сейчас и после каждого «Сохранить» в «Настройках»: тогда же таймер заново и предупреждение об http (`App.ApplySettings`).
fn take_hotkey(app: &Rc<App>, auto: &Rc<Timer>, start_notes: &mut Vec<(String, String)>) -> Hotkey {
    let hotkey: Hotkey = Rc::new(RefCell::new(match register_hotkey(app) {
        Ok(h) => Some(h),
        Err(e) => {
            start_notes.push(tray::hotkey_failure_note(&e));
            None
        }
    }));
    let held = hotkey.clone();
    let (weak, auto) = (Rc::downgrade(app), auto.clone());
    app.on_settings_applied(move |settings| {
        let Some(app) = weak.upgrade() else { return };
        arm_auto(&app, &auto);
        // новую берём после того, как прежняя снята: её снимает `Drop`
        hotkey.borrow_mut().take();
        match register_hotkey(&app) {
            Ok(h) => *hotkey.borrow_mut() = Some(h),
            Err(e) => {
                let (title, text) = tray::hotkey_failure_note(&e);
                ticketboard::notify::show(&title, &text, Box::new(|| {}));
            }
        }
        if let Some((title, text)) = tray::http_note(app.has_client(), &settings.base_url) {
            ticketboard::notify::show(&title, &text, Box::new(|| {}));
        }
    });
    held
}

/// Папка данных — в проводнике (`Process.Start(DataDir)` с оболочкой у C#).
#[cfg(windows)]
fn open_folder(dir: &std::path::Path) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // SAFETY: строки живут до конца вызова
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL) };
}

#[cfg(not(windows))]
fn open_folder(_dir: &std::path::Path) {}

/// Таймер автообновления и автовыгрузки заново: первый заход через 15 с, дальше — по периоду; нечему идти — таймера нет.
fn arm_auto(app: &Rc<App>, auto: &Rc<Timer>) {
    auto.stop();
    if let Some(every) = app.auto_every() {
        let (runner, timer) = (app.clone(), auto.clone());
        auto.start(TimerMode::Repeated, FIRST_PASS, move || {
            runner.auto_tick();
            timer.set_interval(every); // первый заход был один — дальше по периоду
        });
    }
}

/// Клавиши всей системы — только у Windows.
#[cfg(not(windows))]
mod hotkey {
    pub struct Held;
    pub fn register(_app: &ticketboard::app::App) -> Result<Held, String> {
        Ok(Held)
    }
}

#[cfg(windows)]
mod hotkey {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use slint::ComponentHandle;
    use std::str::FromStr;
    use ticketboard::app::App;
    use ticketboard::hotkey::{Key, Route, parse};

    pub type Held = GlobalHotKeyManager;

    /// Код клавиши для Windows — по имени W3C (`KeyA`, `Digit1`, `F5`, `Numpad0`…).
    fn code(key: Key) -> Option<Code> {
        let name = match key {
            Key::Space => "Space".into(),
            Key::Letter(c) => format!("Key{}", c as char),
            Key::Digit(d) => format!("Digit{d}"),
            Key::F(n) => format!("F{n}"),
            Key::NumPad(d) => format!("Numpad{d}"),
            Key::Left => "ArrowLeft".into(),
            Key::Up => "ArrowUp".into(),
            Key::Right => "ArrowRight".into(),
            Key::Down => "ArrowDown".into(),
            Key::Insert => "Insert".into(),
            Key::Delete => "Delete".into(),
            Key::Home => "Home".into(),
            Key::End => "End".into(),
            Key::PageUp => "PageUp".into(),
            Key::PageDown => "PageDown".into(),
            Key::Enter => "Enter".into(),
            Key::Tab => "Tab".into(),
        };
        Code::from_str(&name).ok()
    }

    /// Доска своя — клавиша из настроек открывает быстрое добавление, как у TicketBoard.exe; только чтение —
    /// Ctrl+Alt+Shift+Space показывает доску (клавиша TicketBoard.exe занята им самим).
    pub fn register(app: &App) -> Result<GlobalHotKeyManager, String> {
        let manager = GlobalHotKeyManager::new().map_err(|e| format!("глобальная клавиша не работает: {e}"))?;
        let (text, key) = if app.writable() {
            let text = app.hotkey();
            let (mods, key) = parse(&text).ok_or_else(|| ticketboard::hotkey::not_understood(&text))?;
            let mut m = Modifiers::empty();
            m.set(Modifiers::CONTROL, mods.ctrl);
            m.set(Modifiers::SHIFT, mods.shift);
            m.set(Modifiers::ALT, mods.alt);
            m.set(Modifiers::META, mods.win);
            let code = code(key).ok_or_else(|| ticketboard::hotkey::not_understood(&text))?;
            (text, HotKey::new(Some(m), code))
        } else {
            ("Ctrl+Alt+Shift+Space".to_string(), HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT), Code::Space))
        };
        manager.register(key).map_err(|e| format!("Хоткей «{text}» занят другой программой: {e}"))?;
        // обработчик `global-hotkey` ставится один раз (второй `set_event_handler` — тихий no-op), номер клавиши — общий
        static ROUTE: std::sync::OnceLock<std::sync::Arc<Route>> = std::sync::OnceLock::new();
        let route = ROUTE.get_or_init(Default::default);
        route.set(key.id());
        static HANDLER: std::sync::Once = std::sync::Once::new();
        HANDLER.call_once(|| {
            let (route, capture, window, cw) = (route.clone(), app.writable(), app.window.as_weak(), app.capture.as_weak());
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if route.is_ours(e.id) && e.state == HotKeyState::Pressed {
                    let cw = cw.clone();
                    let _ = window.upgrade_in_event_loop(move |w| match cw.upgrade() {
                        Some(c) if capture => ticketboard::app::toggle_capture_of(&w, &c),
                        _ => ticketboard::app::show_board(&w, false),
                    });
                }
            }));
        });
        Ok(manager)
    }
}
