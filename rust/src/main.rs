//! Запуск прототипа: окно доски, трей, глобальная клавиша (быстрое добавление по клавише из настроек). Доску держит
//! TicketBoard.exe или второй прототип — выход без окна; папка не пишется или `tickets.json` не прочитан — окно с
//! причиной и выход (`startup`). Закрытие окна прячет его в трей, выход — из
//! меню трея, как у TicketBoard.exe; при выходе — запись доски.

#![cfg_attr(windows, windows_subsystem = "windows")]

use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
use std::rc::Rc;
use std::time::Duration;
use ticketboard::Tray;
use ticketboard::app::{App, show_board};
use ticketboard::autoexport::FIRST_PASS;
use ticketboard::metrics::since_start;

/// Окно с ошибкой: у exe нет консоли, без него падение было бы молчаливым. В `errors.log` — только когда доска своя
/// (`run` ставит свой обработчик): в режиме чтения прототип ничего не пишет.
#[cfg(windows)]
fn fail(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    use windows::core::HSTRING;
    // SAFETY: строки живут до конца вызова
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("Заявки — прототип на Rust"), MB_ICONERROR) };
}

#[cfg(not(windows))]
fn fail(text: &str) {
    eprintln!("{text}");
}

fn main() {
    // запуск по этапам (строка цифр): до `main` — загрузка exe и библиотек, проверка антивирусом
    let started = since_start();
    std::panic::set_hook(Box::new(|info| fail(&format!("Прототип упал:\n{info}"))));
    if let Err(e) = run(started) {
        fail(&format!("Окно не открылось: {e}"));
    }
}

fn run(started: Option<Duration>) -> Result<(), slint::PlatformError> {
    let dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| ".".into());
    // порядок как у `App.OnStartup`: мьютекс → проба записи → `tickets.json`; доска своя, пока жив `owner`. Второй запуск
    // выходит молча, остальное — окном с причиной: доски «только для чтения» здесь больше нет
    let (owner, tickets) = match ticketboard::startup::prepare(&dir, ticketboard::single::take()) {
        Ok(started) => started,
        Err(ticketboard::startup::Stop::Quiet) => return Ok(()),
        Err(ticketboard::startup::Stop::Box(text)) => {
            fail(&text);
            return Ok(());
        }
    };
    let app = Rc::new(App::open_with(&dir, true, tickets)?);
    app.startup_stage("до main", started);
    app.startup_stage("доска и окна", since_start());
    let _owner = owner; // до конца `run`: после записи доски
    if app.writable() {
        let journal = dir.clone();
        std::panic::set_hook(Box::new(move |info| {
            ticketboard::journal::append(&journal, &format!("Прототип упал: {info}"));
            fail(&format!("Прототип упал:\n{info}"));
        }));
    }
    app.window.window().on_close_requested(|| CloseRequestResponse::HideWindow);
    app.window.show()?;
    app.startup_stage("окно", since_start());
    let shown = app.clone();
    Timer::single_shot(Duration::ZERO, move || shown.mark_shown());
    let memory = Timer::default();
    let watched = app.clone();
    memory.start(TimerMode::Repeated, Duration::from_secs(2), move || watched.update_metrics());
    let day = Timer::default();
    let aged = app.clone();
    day.start(TimerMode::Repeated, Duration::from_secs(60), move || aged.tick());

    let tray = Tray::new()?;
    let weak = app.window.as_weak();
    tray.on_show_board(move || {
        if let Some(w) = weak.upgrade() {
            show_board(&w, true);
        }
    });
    // импорт и F5 из трея: итог — поверх доски, так что сначала показать её
    let weak = app.window.as_weak();
    tray.on_import_mine(move || {
        if let Some(w) = weak.upgrade() {
            show_board(&w, true);
            w.invoke_import_mine();
        }
    });
    let weak = app.window.as_weak();
    tray.on_refresh_all(move || {
        if let Some(w) = weak.upgrade() {
            show_board(&w, true);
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
    tray.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    // подсказка трея — с итогом автовыгрузки (его присылает каждый заход: `auto_tick` после автообновления)
    let weak = tray.as_weak();
    app.on_tray_tip(move |tip| {
        if let Some(t) = weak.upgrade() {
            t.set_tip(tip.into());
        }
    });
    // автообновление и автовыгрузка — один таймер (`timer.Tick` у C#): первый заход через 15 с после запуска, дальше — по
    // периоду автообновления; сначала заход автообновления, после него — автовыгрузки (нет сервера, оба выключены, доска
    // только для чтения — таймера нет)
    let auto = Rc::new(Timer::default());
    arm_auto(&app, &auto);
    // уведомление автообновления — у значка трея; щелчок — доска на экране, потом действие (`App.Notify` у C#)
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

    // клавиша: менеджер живёт, пока клавиша занята; новую берём после того, как прежний снят (его `Drop` снимает клавишу)
    #[cfg(windows)]
    let hotkey = Rc::new(std::cell::RefCell::new(match hotkey::register(&app) {
        Ok(h) => Some(h),
        Err(e) => {
            app.add_notice(&e);
            None
        }
    }));

    // настройки применены (окно «Настройки»): таймер заново, клавиша заново, предупреждение об http — как `App.ApplySettings`
    let (weak_app, auto) = (Rc::downgrade(&app), auto.clone());
    #[cfg(windows)]
    let hotkey = hotkey.clone();
    app.on_settings_applied(move |settings| {
        let Some(app) = weak_app.upgrade() else { return };
        arm_auto(&app, &auto);
        #[cfg(windows)]
        {
            hotkey.borrow_mut().take();
            match hotkey::register(&app) {
                Ok(h) => *hotkey.borrow_mut() = Some(h),
                Err(e) => {
                    ticketboard::notify::show("Хоткей не работает", &format!("{e}\nПоменяй хоткей в настройках"), Box::new(|| {}));
                }
            }
        }
        if app.has_client() && settings.base_url.trim().to_lowercase().starts_with("http://") {
            ticketboard::notify::show("Интрасервис по http", "Пароль передаётся открытым текстом. Лучше адрес https://", Box::new(|| {}));
        }
    });

    app.startup_stage("трей и клавиша", since_start());
    slint::run_event_loop_until_quit()?;
    app.finish(); // заход бросает работу, пришедшее от потоков разобрано (отметка выгрузки), правки последних 600 мс записаны
    Ok(())
}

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

#[cfg(windows)]
mod hotkey {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    use slint::ComponentHandle;
    use std::str::FromStr;
    use ticketboard::app::App;
    use ticketboard::hotkey::{Key, parse};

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
        let (id, capture, window) = (key.id(), app.writable(), app.window.as_weak());
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.id == id && e.state == HotKeyState::Pressed {
                let _ = window
                    .upgrade_in_event_loop(move |w| if capture { w.invoke_new_ticket() } else { ticketboard::app::show_board(&w, false) });
            }
        }));
        Ok(manager)
    }
}
