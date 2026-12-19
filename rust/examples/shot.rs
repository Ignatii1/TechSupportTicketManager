//! Снимки окна без экрана (программная отрисовка): `cargo run --example shot -- <папка>` пишет board-light.png,
//! board-dark.png, drag.png, capture.png, search.png, settings-light.png, settings-dark.png, settings-full.png, board-empty.png и tray.png — вид прототипа до запуска на Windows. Данные — обезличенный образец доски.

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalSize};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use ticketboard::app::App;

struct Headless {
    windows: Rc<std::cell::RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
    start: Instant,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.windows.borrow_mut().push(w.clone());
        Ok(w)
    }
    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }
}

/// Обезличенная доска: номера, названия и люди выдуманы.
fn sample(now: chrono::DateTime<chrono::FixedOffset>) -> String {
    let ago = |days: i64| (now - chrono::Duration::days(days)).to_rfc3339();
    let cards = [
        ("Inbox", 702180, "Не печатает принтер в бухгалтерии, 3 этаж", "High", 0, "Печать", "ООО Ромашка", 2, 1, 0),
        ("Inbox", 702191, "Новый сотрудник: учётная запись и почта", "Mid", 1, "Учётные записи", "", 0, 0, 1),
        ("Inbox", 702205, "Медленно открывается 1С", "Low", 2, "1С", "ООО Ромашка", 0, 0, 0),
        ("InProgress", 702011, "Настроить VPN на ноутбуке руководителя", "High", 3, "Удалённый доступ", "", 1, 2, 1),
        ("InProgress", 702087, "Сканер в приёмной не сохраняет в папку", "Mid", 1, "Печать", "", 0, 0, 0),
        ("InProgress", 702133, "Выдать права на папку «Договоры 2026»", "Mid", 0, "Файловые ресурсы", "ООО Лютик", 0, 0, 0),
        ("Waiting", 701954, "Не приходят письма с внешнего адреса", "High", 2, "Почта", "", 0, 3, 0),
        ("Waiting", 701990, "Заменить картридж — жду номер модели", "Low", 4, "Печать", "", 1, 0, 0),
        ("Done", 701876, "Перенести ярлыки на новый ПК", "Low", 1, "Рабочие места", "", 0, 0, 0),
        ("Done", 701902, "Сбросить пароль в домене", "Mid", 0, "Учётные записи", "", 0, 0, 0),
    ];
    let items: Vec<String> = cards
        .iter()
        .enumerate()
        .map(|(i, (status, id, title, priority, days, service, company, unread, files, notes))| {
            let completed = if *status == "Done" { format!(r#", "CompletedAt": "{}""#, ago(*days)) } else { String::new() };
            let files: Vec<String> = (0..*files).map(|f| format!(r#"{{"Id": {}, "Name": "файл{f}.png"}}"#, 900000 + f)).collect();
            let notes: Vec<String> = (0..*notes).map(|_| r#"{"Text": "позвонить"}"#.to_string()).collect();
            // у выбранной — длинное описание: панель показывает его целиком
            let description = if i == 0 {
                "Принтер в бухгалтерии (3 этаж, каб. 305) перестал печатать после обновления Windows.\\n\\nЗадания уходят \
                 в очередь и висят со статусом «Ошибка». Перезагрузка принтера и ПК не помогла, другой принтер на этаже \
                 печатает нормально.\\n\\nПросят до конца дня: закрывают месяц, нужны акты сверки. Модель — HP LaserJet, \
                 подключён по сети; драйвер ставили в прошлом году."
            } else {
                ""
            };
            format!(
                r#"{{"Id": "k{i}", "Title": "{title}", "Description": "{description}", "Status": "{status}", "Priority": "{priority}", "IntraserviceId": {id},
                   "Url": "https://hd.example.ru/Task/View/{id}", "StatusChangedAt": "{}"{completed}, "Service": "{service}", "CreatorCompany": "{company}", "UnreadComments": {unread},
                   "Files": [{}], "Notes": [{}], "ExternalStatus": "В работе", "Creator": "Петрова А."}}"#,
                ago(*days),
                files.join(","),
                notes.join(",")
            )
        })
        .collect();
    format!("[{}]", items.join(",\n"))
}

fn save(window: &MinimalSoftwareWindow, size: PhysicalSize, path: &Path) {
    let (w, h) = (size.width as usize, size.height as usize);
    let mut pixels = vec![PremultipliedRgbaColor::default(); w * h];
    window.request_redraw();
    window.draw_if_needed(|r| {
        r.render(&mut pixels, w);
    });
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.red, p.green, p.blue, 255]).collect();
    image::save_buffer(path, &bytes, size.width, size.height, image::ColorType::Rgba8).unwrap();
    println!("{}", path.display());
}

/// После смены темы: кнопки Fluent перекрашиваются анимацией (150 мс) — снимок сразу застал бы светлый фон на тёмном окне.
fn settle() {
    std::thread::sleep(Duration::from_millis(200));
    slint::platform::update_timers_and_animations();
}

fn mouse(window: &slint::Window, x: f32, y: f32, press: Option<bool>) {
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    match press {
        Some(true) => window.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left }),
        Some(false) => window.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left }),
        None => {}
    }
    slint::platform::update_timers_and_animations();
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let out = Path::new(&out);
    std::fs::create_dir_all(out).unwrap();
    let windows = Rc::new(std::cell::RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(Headless { windows: windows.clone(), start: Instant::now() })).unwrap();

    let dir = std::env::temp_dir().join(format!("tb-rs-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), sample(chrono::Local::now().fixed_offset())).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        // лимит «В работе» 1 при двух карточках — на снимке виден перегруз
        r#"{"IntraserviceBaseUrl": "https://hd.example.ru", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA", "WipLimit": 1}"#,
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    // как будто API настроен (снимок — без сети)
    app.use_client(Some(ticketboard::intraservice::Client::new("https://hd.example.ru", "me", "p", Duration::from_secs(1))));
    let (window, capture) = (windows.borrow()[0].clone(), windows.borrow()[1].clone());
    // снимки — вдвое крупнее (как экран 200 %): чётче на телефоне
    let scale = 2.0;
    let size = PhysicalSize::new(1100 * 2, 720 * 2);
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    window.set_size(size);
    app.window.show().unwrap();
    app.mark_shown();
    // цифры здесь — отладочной сборки под Linux: на снимке их нет, настоящие покажет окно на Windows
    app.window.set_metrics("exe … · память … · окно на экране через … — цифры покажет окно на Windows".into());
    let w = app.window.window();

    // перенос в процессе: карточка из «В работе» над «Ждёт ответа» (панель закрыта)
    mouse(w, 370.0, 110.0, Some(true));
    for (x, y) in [(380.0, 115.0), (450.0, 160.0), (560.0, 220.0), (640.0, 260.0)] {
        mouse(w, x, y, None);
    }
    save(&window, size, &out.join("drag.png"));
    mouse(w, 640.0, 260.0, Some(false));

    // выбранная карточка — панель справа; переписка — как её собирает app.rs (люди и номера выдуманы)
    mouse(w, 100.0, 110.0, Some(true));
    mouse(w, 100.0, 110.0, Some(false));
    let comment = |when: &str, author: &str, text: &str, internal: bool, status: &str| ticketboard::CommentData {
        when: when.into(),
        author: author.into(),
        text: text.into(),
        internal,
        status: status.into(),
    };
    app.window.set_comments(
        Rc::new(slint::VecModel::from(vec![
            comment("06.11 09:40", "Петрова А.", "Перезагрузили, не помогло.", false, ""),
            comment("06.11 09:12", "Иванов И. И.", "Проверить драйвер", true, "В работе"),
        ]))
        .into(),
    );
    app.window.set_hidden_events(1);
    app.window.set_comments_message("".into()); // строки подставлены сами — «загружаю…» ни к чему
    // вложения в разных состояниях: размер узнан, качается, запускаемый показан в папке (имена выдуманы)
    let row = |name: &str, size: &str, status: &str, busy: bool| ticketboard::AttachmentData {
        name: name.into(),
        size: size.into(),
        status: status.into(),
        busy,
    };
    app.window.set_attachments(
        Rc::new(slint::VecModel::from(vec![
            row("скриншот ошибки печати.png", "245 КБ", "", false),
            row("журнал очереди печати за неделю.xlsx", "1,4 МБ", "скачиваю 40%", true),
            row("драйвер.exe", "18 МБ", "такие файлы Windows запускает — TicketBoard их не открывает: файл показан в папке", false),
        ]))
        .into(),
    );
    save(&window, size, &out.join("board-light.png"));
    app.window.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Dark);
    settle();
    save(&window, size, &out.join("board-dark.png"));
    app.window.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Light);

    // широкое окно (как у пользователя, ~1900 px): панель шире, длинное описание — целиком
    let wide = PhysicalSize::new(1900, 1000);
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
    window.set_size(wide);
    save(&window, wide, &out.join("board-wide.png"));
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    window.set_size(size);

    // быстрое добавление: номер распознан, название — из Интрасервиса
    let small = PhysicalSize::new(480 * 2, 230 * 2);
    capture.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    capture.set_size(small);
    app.show_capture();
    app.capture.set_text("https://hd.example.ru/Task/View/702185".into());
    app.capture.set_number_text("#702185".into());
    app.capture.set_preview("Не открывается 1С на складе".into());
    app.capture.set_hint("Будет создана заявка с этим названием".into());
    save(&capture, small, &out.join("capture.png"));

    // окно поиска: найденное и просмотр выбранной (строки и текст — как их собирают search.rs и finder.rs; люди выдуманы)
    let search = windows.borrow()[2].clone();
    let big = PhysicalSize::new(1120 * 2, 740 * 2);
    search.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    search.set_size(big);
    app.finder.show().unwrap();
    app.finder.set_words("принтер".into());
    let row = |id: i32, title: &str, status: &str, service: &str, details: &str, on_board: bool| ticketboard::FoundRow {
        id,
        number: format!("#{id}").into(),
        title: title.into(),
        status: status.into(),
        service: service.into(),
        details: details.into(),
        on_board,
        picked: id == 702185,
    };
    let rows = vec![
        row(
            702185,
            "Принтер не печатает на складе",
            "Закрыта",
            "Печать · Инцидент",
            "автор: Петрова А. · исполнители: Иванов И. И. · создана 03.11.2026 · изменена 06.11.2026",
            false,
        ),
        row(
            702140,
            "Принтер в бухгалтерии: замятие бумаги",
            "Закрыта",
            "Печать",
            "автор: Сидорова М. · создана 28.10.2026 · изменена 30.10.2026",
            true,
        ),
        row(
            701977,
            "Сетевой принтер не виден после смены IP-адреса сервера печати",
            "Выполнена",
            "Сеть · Запрос на обслуживание",
            "автор: Кузнецова О. · исполнители: Иванов И. И., Сидоров С. С. · создана 12.10.2026 · изменена 14.10.2026",
            false,
        ),
    ];
    app.finder.set_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
    let model = |items: &[&str]| {
        slint::ModelRc::new(slint::VecModel::from(items.iter().map(|s| slint::SharedString::from(*s)).collect::<Vec<_>>()))
    };
    app.finder.set_service_choices(model(&["— любой —", "Печать", "   Принтеры", "Сеть"]));
    app.finder.set_service_index(1);
    app.finder
        .set_service_note("Весь список сервисов сервер не отдал (нет доступа (HTTP 403)) — здесь те, на которые вы назначены.".into());
    app.finder.set_type_choices(model(&["— любой —", "Инцидент", "Запрос на обслуживание"]));
    app.finder.set_filter_choices(model(&["— нет —", "Мои закрытые за месяц (по умолчанию)"]));
    app.finder.set_message("Найдено: 1\u{A0}000+ · показано 50".into());
    app.finder.set_has_more(true);
    app.finder.set_writable(true);
    app.finder.set_selected(0);
    app.finder.set_preview_title("#702185 Принтер не печатает на складе".into());
    app.finder.set_preview_text(
        "Не печатает с утра, в очереди висят задания.\n\nСвежие сверху: 2 комментария, 1 смена статуса\n\n06.11.2026 09:40 · Петрова А.\n\
         Перезагрузили, не помогло.\n\n06.11.2026 09:12 · Иванов И. И. · внутренний\nПроверить драйвер"
            .into(),
    );
    save(&search, big, &out.join("search.png"));

    // окно «Настройки»: поля из сохранённых настроек; ошибка под полем, пояснение выгрузки и результат проверки — как их ставит app/settings.rs
    let settings = windows.borrow()[3].clone();
    let tall = PhysicalSize::new(560 * 2, 720 * 2);
    settings.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    settings.set_size(tall);
    app.show_settings();
    app.settings.set_wip_limit("0".into());
    app.settings.invoke_edited();
    app.settings.set_check_result("Подключение есть".into());
    save(&settings, tall, &out.join("settings-light.png"));
    app.settings.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Dark);
    settle();
    save(&settings, tall, &out.join("settings-dark.png"));
    // всё окно настроек целиком, без прокрутки: нижние разделы (база знаний, 1.1.0) иначе на снимке не видны
    app.settings.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Light);
    let full = PhysicalSize::new(560 * 2, 1300 * 2);
    settings.set_size(full);
    settle();
    save(&settings, full, &out.join("settings-full.png"));

    // пустая доска: подсказка с клавишей из настроек (второе приложение в другой папке — окна встают в список следом)
    let empty_dir = std::env::temp_dir().join(format!("tb-rs-shot-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&empty_dir);
    std::fs::create_dir_all(&empty_dir).unwrap();
    std::fs::write(empty_dir.join("tickets.json"), "[]").unwrap();
    let at = windows.borrow().len();
    let empty = App::open(&empty_dir, true).unwrap();
    let empty_window = windows.borrow()[at].clone();
    empty_window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    empty_window.set_size(size);
    empty.window.show().unwrap();
    save(&empty_window, size, &out.join("board-empty.png"));
    std::fs::remove_dir_all(&empty_dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    tray_sheet(&out.join("tray.png"));
}

/// Значки трея крупно (×8, без сглаживания): строки — тёмная и светлая панель задач (окно светлое, затем тёмное), столбцы —
/// 16, 20, 24, 32 px × (пусто, 3, «9+» с перегрузом); фон клетки — цвет панели задач.
fn tray_sheet(path: &Path) {
    use ticketboard::tray::{Badge, icon};
    const ZOOM: usize = 8;
    let sizes = [16u32, 20, 24, 32];
    let badges = [Badge { inbox: 0, overloaded: false }, Badge { inbox: 3, overloaded: false }, Badge { inbox: 10, overloaded: true }];
    let rows = [(true, false), (false, false), (true, true), (false, true)];
    let cell = 32 * ZOOM + 16;
    let (w, h) = (cell * sizes.len() * badges.len(), cell * rows.len());
    let mut sheet = vec![0u8; w * h * 4];
    for (r, &(taskbar_dark, window_dark)) in rows.iter().enumerate() {
        let back: [u8; 3] = if taskbar_dark { [32, 32, 32] } else { [238, 238, 238] };
        for (c, (&px, &badge)) in sizes.iter().flat_map(|s| badges.iter().map(move |b| (s, b))).enumerate() {
            let pixels = icon(px, taskbar_dark, window_dark, badge);
            for y in 0..cell {
                for x in 0..cell {
                    let (sx, sy) = (x / ZOOM, y / ZOOM);
                    let src = (sx < px as usize && sy < px as usize).then(|| &pixels[(sy * px as usize + sx) * 4..][..4]);
                    let a = src.map_or(0, |p| p[3] as u32);
                    let at = ((r * cell + y) * w + c * cell + x) * 4;
                    for i in 0..3 {
                        let fg = src.map_or(0, |p| p[i] as u32);
                        sheet[at + i] = ((fg * a + back[i] as u32 * (255 - a)) / 255) as u8;
                    }
                    sheet[at + 3] = 255;
                }
            }
        }
    }
    image::save_buffer(path, &sheet, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
    println!("{}", path.display());
}
