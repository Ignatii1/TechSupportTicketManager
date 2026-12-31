//! Снимки окна без экрана (программная отрисовка): `cargo run --example shot -- <папка>` пишет board-light.png,
//! board-dark.png, board-pages.png, palette-light.png, reply-ready-1280-light.png, centre-light.png, drag.png, capture.png, search.png, settings-light.png, settings-dark.png, settings-full.png, reply-phrases-12.png, marking-light.png, queries-light.png, board-empty.png, over-question.png, turns-1280-light.png, turn-row-waits-light.png и tray.png — вид прототипа до запуска на Windows. Данные — обезличенный образец доски.

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, ModelRc, PhysicalSize, SharedString, VecModel};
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

/// Отметка прямо на карточку: вид, слова, коротко, имя.
fn put_mark(card: &mut ticketboard::CardData, kind: i32, text: &str, short: &str, who: &str) {
    (card.mark, card.mark_short, card.mark_kind) = (text.into(), short.into(), kind);
    card.mark_head = if who.is_empty() { "" } else { text.strip_suffix(who).unwrap().trim_end() }.into();
    card.mark_who = who.into();
}

/// Отметки всех трёх видов и числа на переключателях — по кругу по карточкам, кроме «Готово» (люди выдуманы); ход по разбору — в панели.
fn marks(app: &App) {
    use slint::Model;
    // (вид, слова, коротко, имя)
    let kinds = [
        (1, "ваш ход", "ход", ""),
        (2, "ждём: Петрова Анна", "ждём", "Петрова Анна"),
        (3, "молчат 12 д", "12 д", ""),
        (3, "ждём 6 д: Бок-Полевая-Заречная", "6 д", "Бок-Полевая-Заречная"),
    ];
    let (mut n, mut mine, mut quiet) = (0, 0, 0);
    for column in app.window.get_columns().iter().take(3) {
        for i in 0..column.cards.row_count() {
            let mut card = column.cards.row_data(i).unwrap();
            let (kind, text, short, who) = kinds[n % kinds.len()];
            n += 1;
            mine += i32::from(kind == 1);
            quiet += i32::from(kind == 3);
            put_mark(&mut card, kind, text, short, who);
            column.cards.set_row_data(i, card);
        }
    }
    app.window.set_mine_count(mine);
    app.window.set_silent_count(quiet);
    let turn = app.window.global::<ticketboard::CardTurn>();
    turn.set_now(ticketboard::TurnData {
        waits: true,
        line: "ждём — из разбора: Петрова Анна, ответ по счёту (27.12.2026)".into(),
        ..turn.get_now()
    });
    app.window.set_notes_in_base(true);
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
    app.settings.set_about("exe … · память … · окно на экране через … — цифры покажет окно на Windows".into());
    let w = app.window.window();

    // перенос в процессе: карточка из «В работе» между первой и второй в «Ждёт ответа» (панель закрыта) — видна линия вставки
    mouse(w, 370.0, 130.0, Some(true));
    for (x, y) in [(380.0, 135.0), (450.0, 160.0), (560.0, 200.0), (640.0, 205.0)] {
        mouse(w, x, y, None);
    }
    save(&window, size, &out.join("drag.png"));
    mouse(w, 640.0, 205.0, Some(false));

    // выбранная карточка — панель справа; переписка — как её собирает app.rs (люди и номера выдуманы)
    mouse(w, 100.0, 130.0, Some(true));
    mouse(w, 100.0, 130.0, Some(false));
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
    // похожие решённые из базы знаний: одна раскрыта (снимок — без базы)
    let solved = |id: i32, title: &str, closed: &str, repeats: &str, solution: &str| ticketboard::SimilarData {
        id,
        number: format!("#{id}").into(),
        title: title.into(),
        closed: closed.into(),
        repeats: repeats.into(),
        solution: solution.into(),
        web: true,
    };
    app.window.set_similar(
        Rc::new(slint::VecModel::from(vec![
            solved(
                698214,
                "Не печатает принтер на складе",
                "14.10.2026",
                "ещё 4 такие же",
                "Очередь зависла: очистили и перезапустили службу печати.",
            ),
            solved(
                700377,
                "Принтер в приёмной не реагирует на печать",
                "02.11.2026",
                "",
                "Сменился адрес принтера — перенастроили порт. Проверено, печатает.",
            ),
            solved(691005, "Документы висят в очереди печати", "21.08.2026", "", ""),
        ]))
        .into(),
    );
    app.window.set_similar_comments(
        Rc::new(slint::VecModel::from(vec![
            comment("02.11.2026 11:20", "Иванов И. И.", "Принтер получил новый адрес после замены роутера.", true, "В работе"),
            comment("02.11.2026 11:48", "Сидорова О.", "Да, утром меняли роутер на этаже.", false, ""),
        ]))
        .into(),
    );
    // что написал в базе агент: разбор заявки и статья по теме
    let page = |file: &str, title: &str, beginning: &str| ticketboard::PageData {
        file: file.into(),
        title: title.into(),
        beginning: beginning.into(),
    };
    app.window.set_page_answer(true);
    app.window.set_pages(
        Rc::new(slint::VecModel::from(vec![
            page(
                "answers/702180.md",
                "Разбор заявки",
                "Суть. После обновления Windows сбросился порт принтера: задания уходят на старый адрес и висят в очереди. Так же было в приёмной \
                 02.11 — тогда помогла перенастройка порта.",
            ),
            page(
                "Knowledge Base/Печать/Очередь печати не движется.md",
                "Очередь печати не движется",
                "Симптом. Задания висят со статусом «Ошибка», другие принтеры печатают. Ключевые слова: очередь печати, порт, служба печати.",
            ),
        ]))
        .into(),
    );
    let section = |head: &str, text: &str| ticketboard::SectionData { head: head.into(), text: text.into() };
    app.window.set_page_sections(
        Rc::new(slint::VecModel::from(vec![
            section("", "Суть. После обновления Windows сбросился порт принтера: задания уходят на старый адрес и висят в очереди."),
            section(
                "Что сделать",
                "1. Свойства принтера → Порты: сверить адрес с наклейкой на принтере.\n2. Очистить очередь и перезапустить службу печати.\n\
                 3. Пробная страница — вместе с заявителем.",
            ),
            section("Похожие заявки", "• 700377 — тот же порт после замены роутера\n• 698214 — зависла очередь, помог перезапуск службы"),
            section(
                "Что сказать заявителю",
                "Причина — в настройках компьютера, принтер исправен. До конца дня успеваем: работы на десять минут.",
            ),
        ]))
        .into(),
    );
    // полоса «Вышла версия» внизу доски
    app.window.set_update_version("1.12.0".into());
    app.window.set_update_words("Вышла версия 1.12.0".into());
    app.window.set_update_action("Обновить".into());
    marks(&app); // чей ход приносит заход выгрузки — здесь отметки ставятся прямо на карточки
    settle();
    save(&window, size, &out.join("board-light.png"));
    app.window.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Dark);
    settle();
    save(&window, size, &out.join("board-dark.png"));
    app.window.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Light);

    // панель целиком, без прокрутки, и доска при размерах окна по умолчанию (1280)
    let tall = PhysicalSize::new(1280 * 2, 1560 * 2);
    app.window.set_similar_open(700377);
    window.set_size(tall);
    settle();
    save(&window, tall, &out.join("board-tall.png"));
    app.window.set_similar_open(0);
    app.window.set_page_open("answers/702180.md".into());
    settle();
    save(&window, tall, &out.join("board-pages.png"));
    app.window.set_page_open("".into());
    // узкое окно: панель поверх доски
    let narrow = PhysicalSize::new(1000 * 2, 720 * 2);
    window.set_size(narrow);
    settle();
    save(&window, narrow, &out.join("board-narrow.png"));
    app.window.set_panel_open(false);
    app.window.set_silent_only(true);
    settle();
    save(&window, narrow, &out.join("board-silent.png"));
    app.window.set_silent_only(false);
    app.window.set_panel_open(true);
    window.set_size(size);

    palette_shots(&app, &window, out, size);
    reply_shots(&app, &window, out, size);
    remind_shots(&app, &window, out, size);
    note_shots(&app, &window, out, size);
    marking_shots(&app, &window, out, size);
    query_shots(&app, &window, out, size);
    overlay_shots(&app, &window, out, size);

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

    search_shots(&app, &windows.borrow()[2].clone(), out);
    question_shot(&app, &windows.borrow()[2].clone(), out);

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
    app.settings.set_allow_reply(true); // раздел «Запись в Интрасервис» — с полем «Фразы для ответа»
    app.settings.set_marking_url("http://marking.example.ru/orders".into());
    app.settings.set_marking_login("reader".into());
    app.settings.invoke_edited();
    app.settings.set_marking_check_result(
        "Адрес и пароль верны. Сервер ответил: Не заполнено ни одно из полей запроса, укажите номер заказа или упаковки".into(),
    );
    let full = PhysicalSize::new(560 * 2, 2450 * 2);
    settings.set_size(full);
    settle();
    save(&settings, full, &out.join("settings-full.png"));

    let centre = windows.borrow()[4].clone();
    centre_shots(&app, &centre, out);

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
    own_shots(&windows, out, scale, size);
    turn_shots(&windows, out, scale);
    turn_row_shots(&windows, out, scale);
    std::fs::remove_dir_all(&dir).unwrap();
    tray_sheet(&out.join("tray.png"));
}

/// Доска по ходу (1.17.0): полная — в окнах от 960 до 1900, с панелью и без, светлая и тёмная; несомая карточка; прежний вид с кнопкой;
/// ни одного моего хода. Ход назван рукой (`HandTurn`); слова, что приносит только заход, — «пишет», «молчат», имена — ставятся на карточки.
fn turn_shots(windows: &std::cell::RefCell<Vec<Rc<MinimalSoftwareWindow>>>, out: &Path, scale: f32) {
    use slint::Model;
    use slint::language::ColorScheme::{Dark, Light};
    // (номер, название, колонка доски, приоритет, сервис, организация; ход рукой: мой ли, сколько дней назад, через сколько вернуться)
    type Row = (i32, &'static str, &'static str, &'static str, &'static str, &'static str, Option<(bool, i64, Option<i64>)>);
    let rows: [Row; 27] = [
        (701204, "Вернуть ноутбук со склада после ремонта", "Inbox", "Mid", "Рабочие места", "", Some((false, 9, Some(0)))),
        (701377, "Не печатает принтер в бухгалтерии, 3 этаж", "InProgress", "High", "Печать", "ООО Ромашка", Some((true, 12, None))),
        (701902, "Нет доступа к папке «Договоры 2026»", "Inbox", "Mid", "Файловые ресурсы", "ООО Лютик", Some((true, 6, None))),
        (702011, "Настроить VPN на ноутбуке руководителя", "Waiting", "High", "Удалённый доступ", "", Some((true, 2, None))),
        (702180, "Медленно открывается 1С", "Inbox", "Low", "1С", "ООО Ромашка", None),
        (702191, "Новый сотрудник: учётная запись и почта", "Inbox", "Mid", "Учётные записи", "", None),
        (702205, "Монитор мигает после перезагрузки", "Inbox", "Mid", "Рабочие места", "ООО Василёк", None),
        (702214, "Поставить программу для сканера", "Inbox", "Low", "Печать", "", None),
        (701455, "Не приходят письма с внешнего адреса", "Inbox", "High", "Почта", "", Some((false, 4, None))),
        (701954, "Сканер в приёмной не сохраняет в папку", "InProgress", "Mid", "Печать", "", Some((false, 3, None))),
        (701990, "Заменить картридж — жду номер модели", "Waiting", "Low", "Печать", "ООО Лютик", Some((false, 1, None))),
        (702087, "Выдать права на отчёты", "Waiting", "Mid", "1С", "", None),
        (701601, "Обновить сертификат на сайте", "Inbox", "Mid", "Сайт", "ООО Василёк", Some((false, 8, Some(4)))),
        (701733, "Перенести телефон в другой кабинет", "Inbox", "Low", "Телефония", "", Some((false, 7, Some(15)))),
        (698214, "Принтер на складе печатает полосы", "Inbox", "Mid", "Печать", "", Some((false, 96, None))),
        (699120, "Доступ подрядчику к тестовой базе", "Inbox", "High", "1С", "ООО Василёк", Some((false, 61, None))),
        (699877, "Учётная запись для практиканта", "Waiting", "Low", "Учётные записи", "", Some((false, 40, None))),
        (700112, "Не открывается общий календарь", "Inbox", "Mid", "Почта", "ООО Ромашка", Some((false, 33, None))),
        (700377, "Заменить клавиатуру на проходной", "Inbox", "Low", "Рабочие места", "", Some((false, 27, None))),
        (700415, "Ошибка при проведении накладной", "InProgress", "High", "1С", "ООО Лютик", Some((false, 21, None))),
        (700698, "Камера в переговорной не видна", "Inbox", "Mid", "Связь", "", Some((false, 14, None))),
        (700833, "Восстановить удалённый файл", "Waiting", "Mid", "Файловые ресурсы", "", Some((false, 11, None))),
        (701018, "Подключить принтер этикеток", "Inbox", "Low", "Печать", "ООО Ромашка", Some((false, 6, None))),
        (701876, "Перенести ярлыки на новый ПК", "Done", "Low", "Рабочие места", "", None),
        (701880, "Сбросить пароль в домене", "Done", "Mid", "Учётные записи", "", None),
        (701893, "Не включается компьютер в архиве", "Done", "High", "Рабочие места", "ООО Лютик", None),
        (701899, "Добавить адрес в рассылку", "Done", "Low", "Почта", "", None),
    ];
    // отметки захода: номер, вид, слова, коротко, имя
    let from_pass = [
        (702180, 4, "пишет: Кузнецова О.И.", "пишет", "Кузнецова О.И."),
        (702191, 4, "пишет: Бок-Полевая З.", "пишет", "Бок-Полевая З."),
        (701954, 2, "ждём: Петрова Анна", "ждём", "Петрова Анна"),
        (698214, 3, "молчат 96 д", "96 д", ""),
        (699120, 3, "ждём 61 д: Травина Т.А.", "61 д", "Травина Т.А."),
        (700112, 3, "молчат 33 д", "33 д", ""),
        (700698, 3, "молчат 14 д", "14 д", ""),
    ];
    let now = chrono::Local::now();
    let ago = |days: i64| (now - chrono::Duration::days(days)).to_rfc3339();
    let card = |i: usize, row: &Row, mine: bool| {
        let (id, title, status, priority, service, company, turn) = row;
        let mut extra = if *status == "Done" { format!(r#", "CompletedAt": "{}""#, ago(0)) } else { String::new() };
        // ни одного моего хода: каждый — «ждём»
        let turn = if mine || *status == "Done" { *turn } else { Some((false, i as i64 % 9, None)) };
        if let Some((ours, days, until)) = turn {
            let until = until.map(|d| format!(r#", "Until": "{}""#, now.date_naive() + chrono::Duration::days(d))).unwrap_or_default();
            extra += &format!(r#", "HandTurn": {{"Ours": {ours}, "At": "{}"{until}}}"#, ago(days));
        }
        let files: Vec<String> = (0..i % 3).map(|f| format!(r#"{{"Id": {f}, "Name": "файл{f}.png"}}"#)).collect();
        let notes = if i.is_multiple_of(4) { r#"{"Text": "позвонить"}"# } else { "" };
        format!(
            r#"{{"Id": "00000000-0000-4000-8000-{id:012}", "Title": "{title}", "Status": "{status}", "Priority": "{priority}", "IntraserviceId": {id}, "Url": "https://hd.example.ru/Task/View/{id}",
               "CreatedAt": "{0}", "StatusChangedAt": "{0}", "Service": "{service}", "CreatorCompany": "{company}", "Creator": "Петрова А.",
               "ExternalStatus": "В работе", "UnreadComments": {1}, "Files": [{2}], "Notes": [{notes}]{extra}}}"#,
            ago(i as i64 % 4),
            if i % 7 == 1 { 2 } else { 0 },
            files.join(","),
        )
    };
    let settings = r#"{"IntraserviceBaseUrl": "https://hd.example.ru", "IntraserviceLogin": "me", "BoardByTurn": true}"#;
    for (name, mine) in [("turns", true), ("turns-none-mine", false)] {
        let dir = std::env::temp_dir().join(format!("tb-rs-shot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cards: Vec<String> = rows.iter().enumerate().map(|(i, row)| card(i, row, mine)).collect();
        std::fs::write(dir.join("tickets.json"), format!("[{}]", cards.join(","))).unwrap();
        std::fs::write(dir.join("settings.json"), settings).unwrap();
        let at = windows.borrow().len();
        let app = App::open(&dir, true).unwrap();
        let window = windows.borrow()[at].clone();
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        window.set_size(PhysicalSize::new(1280 * 2, 720 * 2));
        app.window.show().unwrap();
        let marks = || {
            for column in app.window.get_columns().iter() {
                for (i, mut card) in column.cards.iter().enumerate().collect::<Vec<_>>() {
                    if let Some((_, kind, text, short, who)) = from_pass.iter().find(|m| card.number == format!("#{}", m.0)) {
                        put_mark(&mut card, *kind, text, short, who);
                        column.cards.set_row_data(i, card);
                    }
                }
            }
        };
        // снимок окна такой ширины: панель открыта у «Не печатает принтер…» или закрыта
        let shot = |name: &str, width: u32, panel: bool, dark: bool| {
            let size = PhysicalSize::new(width * 2, 720 * 2);
            window.set_size(size);
            app.window.global::<ticketboard::Palette>().set_color_scheme(if dark { Dark } else { Light });
            app.window.invoke_select(if panel { "00000000-0000-4000-8000-000000701377" } else { "" }.into());
            app.window.set_panel_open(panel);
            settle();
            save(&window, size, &out.join(format!("{name}.png")));
        };
        if !mine {
            shot("turns-none-mine", 1280, false, false);
            std::fs::remove_dir_all(&dir).unwrap();
            continue;
        }
        marks();
        let columns = app.window.get_columns();
        let columns = columns.as_any().downcast_ref::<VecModel<ticketboard::ColumnData>>().unwrap();
        let mut column = columns.row_data(0).unwrap();
        column.hint = "посмотреть: 2".into();
        columns.set_row_data(0, column);
        for (theme, dark) in [("light", false), ("dark", true)] {
            for width in [1280, 960] {
                shot(&format!("turns-{width}-{theme}"), width, false, dark);
                shot(&format!("turns-{width}-panel-{theme}"), width, true, dark);
            }
        }
        shot("turns-1100-panel-light", 1100, true, false);
        shot("turns-1900-light", 1900, true, false);
        // карточку несут из «Мой ход»: над «Ждём» подсвечена вся колонка, над «Молчат» — ничего
        shot("turns-1280-light", 1280, false, false);
        let w = app.window.window();
        mouse(w, 100.0, 130.0, Some(true));
        for (name, x) in [("turns-drag", 500.0), ("turns-drag-silent", 800.0)] {
            for x in [x - 60.0, x - 20.0, x, x] {
                mouse(w, x, 260.0, None);
            }
            save(&window, PhysicalSize::new(1280 * 2, 720 * 2), &out.join(format!("{name}.png")));
        }
        mouse(w, 100.0, 130.0, None);
        mouse(w, 100.0, 130.0, Some(false));
        app.set_by_turn(false);
        marks();
        // «Молчат» и «Мой ход» — рядом с кнопкой вида
        for width in [1900, 1280, 960] {
            shot(&format!("turns-off-{width}"), width, false, false);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Строка «Ход» панели и меню карточки (1.17.0): все состояния в самой узкой панели (окно 960), дни — и в широкой; светлая и тёмная. Ход,
/// названный рукой, — из карточки; слова, что приносит только заход, ставятся в строку.
fn turn_row_shots(windows: &std::cell::RefCell<Vec<Rc<MinimalSoftwareWindow>>>, out: &Path, scale: f32) {
    use i_slint_backend_testing::ElementQuery;
    use slint::language::ColorScheme::{Dark, Light};
    use slint::platform::Key;
    let dir = std::env::temp_dir().join(format!("tb-rs-shot-row-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let now = chrono::Local::now();
    let key = |n: usize| format!("00000000-0000-4000-8000-{n:012}");
    let hand = |days: i64, until: Option<i64>| {
        let until = until.map(|d| format!(r#", "Until": "{}""#, now.date_naive() + chrono::Duration::days(d))).unwrap_or_default();
        format!(r#", "HandTurn": {{"Ours": false, "At": "{}"{until}}}"#, (now - chrono::Duration::days(days)).to_rfc3339())
    };
    let hands = [String::new(), hand(1, None), hand(3, Some(14)), hand(9, Some(0))];
    let cards = hands.iter().enumerate().map(|(n, hand)| {
        format!(
            r#"{{"Id": "{}", "Title": "Не печатает принтер в бухгалтерии", "Status": "InProgress", "Priority": "Mid", "IntraserviceId": {}, "Url": "https://hd.example.ru/Task/View/1",
               "CreatedAt": "{2}", "StatusChangedAt": "{2}", "Creator": "Петрова А.", "ExternalStatus": "В работе"{hand}}}"#,
            key(n),
            702180 + n,
            now.to_rfc3339(),
        )
    });
    std::fs::write(dir.join("tickets.json"), format!("[{}]", cards.collect::<Vec<_>>().join(","))).unwrap();
    std::fs::write(dir.join("settings.json"), r#"{"IntraserviceBaseUrl": "https://hd.example.ru", "IntraserviceLogin": "me"}"#).unwrap();
    let at = windows.borrow().len();
    let app = App::open(&dir, true).unwrap();
    let window = windows.borrow()[at].clone();
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    app.window.show().unwrap();
    let w = &app.window;
    let turn = w.global::<ticketboard::CardTurn>();
    let shot = |name: &str, width: u32| {
        let size = PhysicalSize::new((width as f32 * scale) as u32, (560.0 * scale) as u32);
        window.set_size(size);
        settle();
        save(&window, size, &out.join(format!("turn-row-{name}.png")));
    };
    // слова захода: состояние, ждём ли, строка
    let long = "ждём 8 дней — из разбора: Петрова: акт сверки за декабрь, договор поставки и подписанный счёт от поставщика (21.12.2026)";
    let from_pass = [
        ("unknown", false, ""),
        ("mine", false, "заявитель ждёт ответа с 26.12"),
        ("silent", true, "молчат 12 дней"),
        ("answer", true, long),
    ];
    for (theme, scheme) in [("light", Light), ("dark", Dark)] {
        w.global::<ticketboard::Palette>().set_color_scheme(scheme);
        for (name, waits, line) in from_pass {
            w.invoke_select(key(0).into());
            turn.set_now(ticketboard::TurnData { waits, line: line.into(), ..turn.get_now() });
            shot(&format!("{name}-{theme}"), 960);
        }
        for (name, n) in [("waits", 1), ("until", 2), ("due", 3)] {
            w.invoke_select(key(n).into());
            shot(&format!("{name}-{theme}"), 960);
        }
        // дни открыты; набрано не то
        w.invoke_select(key(1).into());
        turn.invoke_offer_days();
        turn.set_days_open(true);
        shot(&format!("days-{theme}"), 960);
        shot(&format!("days-1366-{theme}"), 1366);
        shot(&format!("days-1900-{theme}"), 1900);
        window.set_size(PhysicalSize::new((960.0 * scale) as u32, (560.0 * scale) as u32));
        let field = ElementQuery::from_root(w).match_predicate(|el| el.accessible_placeholder_text().is_some_and(|hint| hint == "дд.мм"));
        let field = field.find_first().expect("поле дня");
        let (x, y) = (field.absolute_position().x + 10.0, field.absolute_position().y + 10.0);
        mouse(w.window(), x, y, Some(true));
        mouse(w.window(), x, y, Some(false));
        for c in ["3", "1", ".", "0", "2", "\n"] {
            w.window().dispatch_event(WindowEvent::KeyPressed { text: c.into() });
            w.window().dispatch_event(WindowEvent::KeyReleased { text: c.into() });
        }
        shot(&format!("wrong-{theme}"), 960);
        w.invoke_close_days();
        // меню карточки и дни в нём
        w.invoke_select("".into());
        let position = LogicalPosition::new(280.0, 220.0);
        let button = PointerEventButton::Right;
        w.window().dispatch_event(WindowEvent::PointerPressed { position, button });
        w.window().dispatch_event(WindowEvent::PointerReleased { position, button });
        for key in [Key::DownArrow, Key::DownArrow, Key::DownArrow, Key::Return] {
            w.window().dispatch_event(WindowEvent::KeyPressed { text: key.into() });
        }
        shot(&format!("menu-{theme}"), 1366);
        (0..2).for_each(|_| w.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Escape.into() }));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Личный трекер (1.7.0): Интрасервис выключен, колонки названы по-своему — доска, панель своей задачи, Ctrl+K, быстрое добавление,
/// пустая доска.
fn own_shots(windows: &std::cell::RefCell<Vec<Rc<MinimalSoftwareWindow>>>, out: &Path, scale: f32, size: PhysicalSize) {
    let settings = r#"{"UseIntraservice": false, "ColumnTitles": ["План на неделю", "Делаю", "Жду ответа от людей", "Сделано"]}"#;
    let ago = |days: i64| (chrono::Local::now() - chrono::Duration::days(days)).to_rfc3339();
    let key = |n: i32| format!("00000000-0000-4000-8000-{n:012}");
    let card = |n: i32, title: &str, status: &str, days: i64, more: &str| {
        format!(
            r#"{{"Id": "{}", "Title": "{title}", "Status": "{status}", "Priority": "Mid", "CreatedAt": "{}", "StatusChangedAt": "{}"{more}}}"#,
            key(n),
            ago(days + 1),
            ago(days)
        )
    };
    let note = format!(
        r#", "Description": "Взять у снабжения счёт, согласовать до пятницы.", "Notes": [{{"Id": "n", "Text": "Счёт прислали, жду подписи", "CreatedAt": "{}"}}]"#,
        ago(0)
    );
    let cards = [
        card(1, "Заказать картриджи на второй квартал", "Inbox", 0, &note),
        card(2, "Разобрать архив фотографий с объекта", "Inbox", 2, ""),
        card(3, "Собрать стенд для обучения", "InProgress", 1, r#", "Url": "https://wiki.example.ru/stand""#),
        card(
            4,
            "Сервер мониторинга: обновить сертификат",
            "InProgress",
            0,
            r#", "IntraserviceId": 702180, "ExternalStatus": "В работе", "Url": "https://hd.example.ru/Task/View/702180""#,
        ),
        card(5, "Договор с провайдером", "Waiting", 4, ""),
        card(6, "Отчёт за ноябрь", "Done", 1, ""),
    ];
    for (name, cards) in [("own-empty", String::new()), ("own", cards.join(","))] {
        let dir = std::env::temp_dir().join(format!("tb-rs-shot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tickets.json"), format!("[{cards}]")).unwrap();
        std::fs::write(dir.join("settings.json"), settings).unwrap();
        let at = windows.borrow().len();
        let app = App::open(&dir, true).unwrap();
        let window = windows.borrow()[at].clone();
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        window.set_size(size);
        app.window.show().unwrap();
        settle();
        save(&window, size, &out.join(format!("{name}.png")));
        if name == "own" {
            app.window.invoke_select(key(1).into());
            settle();
            save(&window, size, &out.join("own-panel.png"));
            app.window.invoke_select(key(4).into());
            settle();
            save(&window, size, &out.join("own-panel-numbered.png"));
            app.window.set_panel_open(false);
            app.window.invoke_open_palette();
            app.window.set_palette_line("сер".into());
            app.window.invoke_palette_edited("сер".into());
            settle();
            save(&window, size, &out.join("own-palette.png"));
            let small = PhysicalSize::new(480 * 2, 230 * 2);
            let capture = windows.borrow()[at + 1].clone();
            capture.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
            capture.set_size(small);
            app.show_capture();
            app.capture.set_text("".into());
            app.capture.invoke_edited("".into());
            save(&capture, small, &out.join("own-capture.png"));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Окно «База знаний»: обычный день (светлая и тёмная), самое маленькое окно с отказом git, база не обновляется. Слова — те, что
/// пишет centre.rs; карточки таблицы — с этой же доски.
fn centre_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path) {
    use ticketboard::{JournalData, OpenRowData, TileData};
    let size = PhysicalSize::new(1120 * 2, 700 * 2);
    window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
    window.set_size(size);
    app.show_centre();
    let w = &app.centre;
    let tile = |title: &str, value: &str, note: &str, note_tone, detail: &str, detail_tone| TileData {
        title: title.into(),
        value: value.into(),
        note: note.into(),
        note_tone,
        detail: detail.into(),
        detail_tone,
    };
    let tiles = |git: TileData| {
        ModelRc::new(VecModel::from(vec![
            tile("В базе", "4\u{a0}312", "заявок · 1,8 ГБ с вложениями", 1, "скриншоты: 1\u{a0}200 из 1\u{a0}859", 0),
            tile("Открытые с доски", "8", "устарело 1 · нет в базе 1", 3, "проверены: 12:04", 0),
            git,
            tile("Мои закрытые", "+2", "с запуска", 1, "заход: 11:59", 0),
        ]))
    };
    w.set_tiles(tiles(tile("GitHub", "12:05", "ждут отправки 3 файла", 1, "проверено: 12:05", 0)));
    let rows = [
        (702180, "Не печатает принтер в бухгалтерии, 3 этаж", "Входящие", 1, 1),
        (702191, "Новый сотрудник: учётная запись и почта", "Входящие", 1, 1),
        (702205, "Медленно открывается 1С", "Входящие", 3, 0),
        (702011, "Настроить VPN на ноутбуке руководителя", "В работе", 1, 1),
        (702087, "Сканер в приёмной не сохраняет в папку", "В работе", 2, 2),
        (702133, "Выдать права на папку «Договоры 2026»", "В работе", 1, 2),
        (701954, "Не приходят письма с внешнего адреса", "Ждёт ответа", 1, 1),
        (701990, "Заменить картридж — жду номер модели", "Ждёт ответа", 0, 0),
    ];
    let row = |&(id, title, column, base, sent): &(i32, &str, &str, i32, i32)| OpenRowData {
        id,
        number: format!("#{id}").into(),
        title: title.into(),
        column: column.into(),
        base,
        sent,
    };
    w.set_rows(ModelRc::new(VecModel::from(rows.iter().map(row).collect::<Vec<_>>())));
    let journal = [
        ("12:05", "Отправлено в GitHub", 2),
        ("12:04", "#702180 Не печатает принтер в бухгалтерии, 3 этаж — обновлена", 1),
        ("12:04", "#702133 Выдать права на папку «Договоры 2026» — добавлена", 1),
        ("11:59", "#701876 Перенести ярлыки на новый ПК — закрыта, добавлена", 1),
        ("11:44", "Всё свежее, отправлять нечего", 0),
        ("10:12", "GitHub: не отправлено — git push: fatal: unable to access 'https://github.com/': Could not resolve host", 3),
        ("22.12 18:40", "#702011: в базе знаний: tickets/2026-12/702011 — Настроить VPN на ноутбуке руководителя.md", 1),
    ];
    let line = |&(time, text, tone): &(&str, &str, i32)| JournalData { time: time.into(), text: text.into(), tone };
    w.set_journal(ModelRc::new(VecModel::from(journal.iter().map(line).collect::<Vec<_>>())));
    w.set_folder("D:\\База знаний\\Заявки".into());
    w.set_server("origin/main".into());
    w.set_address("https://github.com/me/knowledge.git".into());
    w.set_can_refresh(true);
    w.set_can_push(true);
    w.set_can_switch(true);
    w.set_keep_open(true);
    w.set_keep_closed(true);
    w.set_push_itself(true);
    w.set_read_images(true);
    w.set_closed_label("Мои закрытые".into());
    w.set_trouble("".into());
    settle();
    save(window, size, &out.join("centre-light.png"));
    w.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Dark);
    settle();
    save(window, size, &out.join("centre-dark.png"));
    w.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Light);
    // самое маленькое окно: длинный отказ git, база не обновляется
    let small = PhysicalSize::new(900 * 2, 560 * 2);
    window.set_size(small);
    let why = "папка базы — внутри репозитория C:/Work/Проекты, но не его корень и не хранилище Obsidian: не отправляю. Сделайте папку базы \
               корнем своего репозитория или выключите «Отправлять базу в GitHub»";
    w.set_tiles(tiles(tile("GitHub", "—", "отправка не выйдет", 3, "захода ещё не было", 0)));
    w.set_trouble(format!("База не обновляется: автообновление выключено (период 0 минут в настройках)\nGitHub: {why}").into());
    w.set_can_refresh(false);
    w.set_busy(true);
    settle();
    save(window, small, &out.join("centre-small.png"));
}

/// Быстрый поиск поверх доски: карточки, найденное и просмотр (светлый и тёмный), пустая строка, самое маленькое окно. Строки — какими их
/// собирает palette.rs; карточки — с этой же доски.
fn palette_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path, size: PhysicalSize) {
    use ticketboard::{PaletteData, PaletteRow};
    let w = &app.window;
    let panel = w.get_panel_open();
    w.set_panel_open(false);
    let normal = PhysicalSize::new(1280 * 2, 720 * 2);
    window.set_size(normal);
    w.invoke_open_palette();
    settle();
    save(window, normal, &out.join("palette-empty.png"));
    let row = |kind: i32, number: &str, title: &str, place: &str, tone: i32| PaletteRow {
        kind,
        number: number.into(),
        title: title.into(),
        place: place.into(),
        tone,
        stale: false,
    };
    // база знаний: группа между доской и сервером, просмотр — весь файл (1.8.0)
    let from_base = vec![
        row(0, "", "На доске · 1", "", 0),
        row(1, "#702180", "Не печатает принтер в бухгалтерии, 3 этаж", "Входящие", 0),
        row(0, "", "База знаний · 38", "", 0),
        row(1, "#698214", "Не печатает принтер на складе", "Закрыта · 14.10.2026", 0),
        row(1, "#700377", "Принтер в приёмной не реагирует на печать", "Закрыта · 02.11.2026", 0),
        row(1, "#691005", "Документы висят в очереди печати", "Закрыта · 21.08.2026", 0),
        row(3, "", "ещё 35 в базе", "", 0),
        row(0, "", "Интрасервис · 128", "", 0),
        row(1, "#702185", "Принтер не печатает на складе", "нет в базе", 0),
        row(1, "#701977", "Сетевой принтер не виден после смены IP-адреса", "нет в базе", 0),
        row(3, "", "Все результаты — в окне поиска", "", 0),
    ];
    let said = |when: &str, author: &str, text: &str, internal: bool, status: &str| ticketboard::CommentData {
        when: when.into(),
        author: author.into(),
        text: text.into(),
        internal,
        status: status.into(),
    };
    w.set_palette_line("принтер печат".into());
    w.set_palette_rows(ModelRc::new(VecModel::from(from_base)));
    w.set_palette(PaletteData {
        selected: 3,
        title: "#698214 Не печатает принтер на складе".into(),
        meta: "Закрыта · Печать · 14.10.2026".into(),
        description: "С утра не печатает принтер на складе, в очереди висят задания.".into(),
        talk: ModelRc::new(VecModel::from(vec![
            said("14.10.2026 11:48", "Иванов И. И.", "Очередь зависла: очистили и перезапустили службу печати.", false, "Закрыта"),
            said("14.10.2026 11:20", "Иванов И. И.", "Удалённо не пускает, иду на склад.", true, "В работе"),
            said("14.10.2026 09:05", "Сидорова О.", "Перезагрузили — не помогло.", false, ""),
        ])),
        pictures: "Очередь печати — HP LaserJet, склад\nОшибка: не удалось напечатать документ\nСостояние: приостановлен, документов: 14"
            .into(),
        open_label: "Открыть в окне поиска".into(),
        can_add: true,
        can_export: true,
        can_ask: true,
        can_browse: true,
        ..Default::default()
    });
    settle();
    save(window, normal, &out.join("palette-base.png"));
    let rows = vec![
        row(0, "", "На доске · 2", "", 0),
        row(1, "#702180", "Не печатает принтер в бухгалтерии, 3 этаж", "Входящие", 0),
        row(1, "#701990", "Заменить картридж — жду номер модели", "Ждёт ответа", 0),
        row(0, "", "Интрасервис · 1\u{A0}000+", "", 0),
        row(1, "#702185", "Принтер не печатает на складе", "в базе", 1),
        row(1, "#702140", "Принтер в бухгалтерии: замятие бумаги", "в базе устарела", 2),
        row(1, "#701977", "Сетевой принтер не виден после смены IP-адреса", "нет в базе", 0),
        row(1, "#701934", "Не печатает на МФУ в приёмной", "на доске", 0),
        row(1, "#701880", "Печать с ПК кассы: пустые листы", "в базе", 1),
        row(1, "#701812", "Картридж: полосы при печати", "в базе", 1),
        row(1, "#701790", "Принтер этикеток печатает со сдвигом", "нет в базе", 0),
        row(3, "", "Все результаты — в окне поиска", "", 0),
    ];
    w.set_palette_line("принтер исп: я статус: закрытые".into());
    w.set_palette_chips(ModelRc::new(VecModel::from(vec![SharedString::from("Исполнитель: я"), "Статус: закрытые".into()])));
    w.set_palette_rows(ModelRc::new(VecModel::from(rows)));
    w.set_palette(PaletteData {
        selected: 4,
        title: "#702185 Принтер не печатает на складе".into(),
        meta: "Закрыта · Печать · автор: Петрова А. · исполнители: Иванов И. И. · изменена 06.11.2026".into(),
        description: "Не печатает с утра, в очереди висят задания.".into(),
        note_head: "Последний комментарий · Иванов И. И. · 06.11.2026 11:30".into(),
        note: "Переустановил драйвер, очистил очередь — печатает.".into(),
        open_label: "Открыть в окне поиска".into(),
        can_add: true,
        can_export: true,
        can_ask: true,
        can_browse: true,
        said: "запрос агенту в буфере (2\u{A0}140 знаков) — вставьте в сессию с базой знаний".into(),
        ..Default::default()
    });
    settle();
    save(window, normal, &out.join("palette-light.png"));
    w.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Dark);
    settle();
    save(window, normal, &out.join("palette-dark.png"));
    w.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Light);
    let small = PhysicalSize::new(960 * 2, 480 * 2);
    window.set_size(small);
    settle();
    save(window, small, &out.join("palette-small.png"));
    w.set_palette_open(false);
    w.set_panel_open(panel);
    window.set_size(size);
    settle();
}

/// «Маркировка» в карточке: вопрос идёт, ответ под строками, номеров много (номера выдуманы).
fn marking_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path, size: PhysicalSize) {
    use slint::language::ColorScheme;
    use ticketboard::MarkingRow;
    let w = &app.window;
    let row = |number: &str, asking: &str, answer: &str, when: &str| MarkingRow {
        number: number.into(),
        asking: asking.into(),
        answer: answer.into(),
        when: when.into(),
    };
    let pack = |n: usize| format!("0024000000000000000{n:03}Me1");
    w.set_marking_there(true);
    w.set_marking_busy(true);
    w.set_marking_more("и ещё 37 упаковок — найдутся в ответе о заказе".into());
    w.set_marking_codes("Кодов в заявке: 12 — найдутся в ответе о заказе или упаковке".into());
    let summary = [
        "АБ000123-ПРИХОД-26: артикулов 2, упаковок 40, кодов 1 960".to_string(),
        format!("Упаковка {} — есть, внутри упаковок 0, кодов 49", pack(1)),
        format!("Упаковка {} — нет", pack(2)),
        "Код 09520000000011…Pg4x — есть".into(),
        "Код 09520000000028…Qh5y — похожий есть, сверьте".into(),
    ];
    let mut rows =
        vec![row("АБ000123-ПРИХОД-26", "", &summary.join("\n"), "спрошено 14:05"), row("ВГ000456-ВОЗВРАТ-26", "спрашиваю… 12 с", "", "")];
    rows.push(row(&pack(1), "", "Не удалось: логин или пароль не подошли (HTTP 401)", "спрошено 28.12 в 17:40"));
    rows.extend((2..=5).map(|n| row(&pack(n), "", "", "")));
    w.set_marking_rows(Rc::new(slint::VecModel::from(rows)).into());
    let tall = PhysicalSize::new(size.width, size.height * 3 / 2);
    window.set_size(tall);
    for (theme, name) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
        w.global::<ticketboard::Palette>().set_color_scheme(theme);
        w.set_marking_busy(name == "light");
        settle();
        save(window, tall, &out.join(format!("marking-{name}.png")));
    }
    w.global::<ticketboard::Palette>().set_color_scheme(ColorScheme::Light);
    w.set_marking_there(false);
    window.set_size(size);
}

/// «Запросы 1С» (1.21.0) в карточке: скопированный, такой, которому не хватает номеров, и «Показать все» (имена выдуманы).
fn query_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path, size: PhysicalSize) {
    use slint::language::ColorScheme;
    let w = &app.window;
    let row = |title: &str, about: &str, lacks: &str, copied: &str| ticketboard::QueryRow {
        file: title.into(),
        title: title.into(),
        about: about.into(),
        lacks: lacks.into(),
        copied: copied.into(),
    };
    let done = "Скопирован (2 документа, 1 заказ). Выполните его в консоли 1С, скопируйте ответ и вернитесь сюда";
    let lacks = "В карточке нет упаковки и кода маркировки — впишите в заметку";
    let rows = vec![
        row("Почему коды не ушли в отгрузку", "Нужны даты последних движений по упаковкам этой заявки.", lacks, ""),
        row("Документы: статус и дата", "Номер, дата, проведён ли, статус обмена.", "", done),
        row("Заказ: сколько кодов получено", "", "", ""),
        row("Последнее движение по каждому документу и кто его сделал", "Пустая дата — движений не было.", "", ""),
    ];
    w.set_query_rows(Rc::new(slint::VecModel::from(rows)).into());
    w.set_query_more("Показать все · 9".into());
    w.set_query_note("Ответ записан заметкой: 12 строк".into());
    let tall = PhysicalSize::new(size.width, size.height * 3 / 2);
    window.set_size(tall);
    for (theme, name) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
        w.global::<ticketboard::Palette>().set_color_scheme(theme);
        settle();
        save(window, tall, &out.join(format!("queries-{name}.png")));
    }
    w.global::<ticketboard::Palette>().set_color_scheme(ColorScheme::Light);
    w.set_query_rows(slint::ModelRc::default());
    window.set_size(size);
}

/// «Напомнить» (1.17.0): обе кнопки в панели — в самом узком окне и в обычном, с самой длинной надписью «Ответить…».
fn remind_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path, size: PhysicalSize) {
    let w = &app.window;
    w.set_can_reply(true);
    w.set_reply_draft(true);
    w.set_remind("Напомнить: #702180".into());
    w.set_next_silent(11);
    for width in [960, 1280] {
        let tall = PhysicalSize::new(width * 2, 1900 * 2);
        window.set_size(tall);
        settle();
        save(window, tall, &out.join(format!("remind-{width}.png")));
    }
    w.set_remind("".into());
    w.set_next_silent(0);
    w.set_reply_draft(false);
    w.set_can_reply(false);
    window.set_size(size);
}

/// Форма «Ответить…»: читается, готова (подсказка, статус), новые записи, «неизвестно», обязательный комментарий, список статусов, кнопка с
/// черновиком — в самом узком окне и в обычном, светлая и тёмная. Данные — какими их собирает app/reply.rs; люди выдуманы.
/// Заметки с файлами (1.15.0): строки, поле с вставленным письмом, подсказка перетаскивания — в обеих темах.
fn note_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path, size: PhysicalSize) {
    use slint::language::ColorScheme;
    use ticketboard::{NoteData, NoteFileData};
    let w = &app.window;
    let file = |shown: &str, message: &str| NoteFileData { name: shown.into(), shown: shown.into(), message: message.into() };
    let note = |id: &str, when: &str, text: &str, files: Vec<NoteFileData>| NoteData {
        id: id.into(),
        when: when.into(),
        text: text.into(),
        files: Rc::new(slint::VecModel::from(files)).into(),
    };
    w.set_notes(
        Rc::new(slint::VecModel::from(vec![
            note("1", "29.12 14:05", "Прислали в мессенджер: порт снова сбросился", vec![file("скриншот 14:05", "")]),
            note(
                "2",
                "29.12 11:20",
                "",
                vec![file("Ответ подрядчика о замене роутера.msg", ""), file("настройка порта.exe", "файл показан в папке")],
            ),
            note("3", "28.12 17:40", "Проверить завтра утром,\nдо первой печати актов.", vec![]),
        ]))
        .into(),
    );
    w.set_notes_in_base(true);
    // окно выше обычного: заметки — под полями карточки
    let tall = PhysicalSize::new(size.width, size.height * 3 / 2);
    window.set_size(tall);
    w.set_attachments(Default::default());
    w.set_comments(Default::default());
    w.set_pages(Default::default());
    w.set_similar(Default::default());
    w.set_note_done("скриншот 14:05 — в заметках".into());
    w.set_note_text(
        "Анна, добрый день!\n\nРоутер заменили вчера, адрес принтера теперь другой.\nНовый адрес — в карточке оборудования.".into(),
    );
    for (theme, name) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
        w.global::<ticketboard::Palette>().set_color_scheme(theme);
        settle();
        save(window, tall, &out.join(format!("notes-{name}.png")));
        w.set_drop_hint("Отпустите — файлы (2) лягут к заявке #702180".into());
        settle();
        save(window, tall, &out.join(format!("notes-drop-{name}.png")));
        w.set_drop_hint("".into());
    }
    w.global::<ticketboard::Palette>().set_color_scheme(ColorScheme::Light);
    w.set_note_text("".into());
    w.set_note_done("".into());
    window.set_size(size);
}

fn reply_shots(app: &App, window: &Rc<MinimalSoftwareWindow>, out: &Path, size: PhysicalSize) {
    use slint::language::ColorScheme;
    use ticketboard::{CommentData, ReplyData, ReplyRecord};
    let w = &app.window;
    let record = |when: &str, author: &str, text: &str, internal: bool, status: &str, fresh: bool| ReplyRecord {
        data: CommentData { when: when.into(), author: author.into(), text: text.into(), internal, status: status.into() },
        fresh,
    };
    let known = || {
        vec![
            record(
                "28.12 10:42",
                "Петрова А.",
                "Перезагрузили и принтер, и компьютер — не помогло. Акты нужны до конца дня.",
                false,
                "",
                false,
            ),
            record(
                "28.12 10:15",
                "Иванов И. И.",
                "Перезагрузите, пожалуйста, принтер и проверьте, что он в сети.",
                false,
                "В работе",
                false,
            ),
            record("28.12 10:12", "Сидорова О.", "Утром в приёмной было то же: сменился адрес после замены роутера.", true, "", false),
            record("28.12 09:40", "Петрова А.", "Не печатает принтер в бухгалтерии, задания висят в очереди.", false, "Открыта", false),
        ]
    };
    let words = "Здравствуйте!\nПричина — в настройках компьютера, принтер исправен: перенастроили порт и очистили очередь.\n\nПроверьте, пожалуйста, \
                 печать актов и напишите, если что-то не так.";
    let statuses = ["Ожидание ответа пользователя", "Выполнена", "Открыта", "Отложена", "Передана подрядчику", "Отменена"];
    let ready = ReplyData {
        heading: "Ответ в заявку #702180".into(),
        title: "Не печатает принтер в бухгалтерии, 3 этаж".into(),
        status: "В работе".into(),
        hint: "Причина — в настройках компьютера, принтер исправен.\n\nДо конца дня успеваем: работы на десять минут.".into(),
        chosen: 0,
        button: format!("Отправить заявителю и сменить статус на «{}»", statuses[0]).into(),
        enabled: true,
        close_text: "Закрыть".into(),
        ..ReplyData::default()
    };
    let reading =
        ReplyData {
            hint: "".into(), chosen: -1, button: "Отправить заявителю".into(), enabled: false, loading: true, ..ready.clone()
        };
    let news =
        ReplyData {
            note: "Не отправлено: пока вы писали, в заявке появились новые записи.".into(), note_problem: true, ..ready.clone()
        };
    let unknown = ReplyData {
        note: "неизвестно, дошёл ли: ошибка сервера — записано ли, неизвестно (HTTP 500):\nСбой записи\nВ переписке его пока не видно — \
               посмотрите в Интрасервисе, прежде чем отправлять снова"
            .into(),
        note_problem: true,
        ..ready.clone()
    };
    let internal = ReplyData {
        hint: "".into(),
        chosen: 5,
        internal: true,
        required: true,
        button: "Сменить статус на «Отменена»".into(),
        enabled: false,
        ..ready.clone()
    };
    let mut fresh = known();
    fresh.insert(0, record("28.12 11:03", "Петрова А.", "Ой, распечаталось. Но медленно — так и должно быть?", false, "", true));
    let states = [
        ("reading", reading, known()[1..].to_vec(), "Здравствуйте!"),
        ("ready", ready, known(), words),
        ("news", news, fresh, words),
        ("unknown", unknown, known(), words),
        ("required", internal, known(), ""),
    ];
    w.set_can_reply(true);
    w.set_reply_statuses(ModelRc::new(VecModel::from(statuses.map(SharedString::from).to_vec())));
    // свои фразы (1.18.0): обычные — во всех снимках формы
    let names = |all: Vec<String>| ModelRc::new(VecModel::from(all.into_iter().map(SharedString::from).collect::<Vec<_>>()));
    w.set_reply_phrases(names(ticketboard::reply::usual().into_iter().map(|p| p.name).collect()));
    // одна форма на все снимки: закрыть и открыть между кадрами — фокус остался бы у доски
    w.set_reply_open(true);
    for (width, height) in [(960, 600), (1280, 800)] {
        let size = PhysicalSize::new(width * 2, height * 2);
        window.set_size(size);
        for (name, data, records, text) in &states {
            w.set_reply_text((*text).into());
            w.set_reply(data.clone());
            w.set_reply_records(ModelRc::new(VecModel::from(records.clone())));
            for (scheme, theme) in [(ColorScheme::Light, "light"), (ColorScheme::Dark, "dark")] {
                w.global::<ticketboard::Palette>().set_color_scheme(scheme);
                settle();
                save(window, size, &out.join(format!("reply-{name}-{width}-{theme}.png")));
            }
            w.global::<ticketboard::Palette>().set_color_scheme(ColorScheme::Light);
        }
    }
    // двенадцать длинных названий: ряды переносятся
    let small = PhysicalSize::new(960 * 2, 600 * 2);
    window.set_size(small);
    w.set_reply(states[1].1.clone());
    w.set_reply_text(words.into());
    w.set_reply_records(ModelRc::new(VecModel::from(states[1].2.clone())));
    w.set_reply_phrases(names((1..=12).map(|i| ticketboard::reply::title(&format!("Подключение к базе номер {i}"))).collect()));
    settle();
    save(window, small, &out.join("reply-phrases-12.png"));
    w.set_reply_phrases(names(ticketboard::reply::usual().into_iter().map(|p| p.name).collect()));
    // раскрытый список «другой…»
    let wide = PhysicalSize::new(1280 * 2, 800 * 2);
    w.set_reply(states[1].1.clone());
    w.set_reply_text(words.into());
    settle();
    save(window, wide, &out.join("reply-list.png")); // раскладка готова — щёлкнуть есть по чему
    mouse(w.window(), 676.0, 688.0, Some(true));
    mouse(w.window(), 676.0, 688.0, Some(false));
    settle();
    save(window, wide, &out.join("reply-list.png"));
    w.set_reply_open(false);
    // кнопка у «Переписки» — внизу панели: окно, где панель видна вся
    let tall = PhysicalSize::new(1280 * 2, 1560 * 2);
    window.set_size(tall);
    w.set_reply_draft(true);
    settle();
    save(window, tall, &out.join("reply-button.png"));
    w.set_reply_draft(false);
    window.set_size(size);
}

/// Окно поиска: найденное с галочками и просмотр (светлое и тёмное), панель «Условия», «Всё найденное», узкое окно и пустое до
/// первого поиска. Строки, фишки и тексты — какими их собирают conditions.rs, search.rs и finder.rs; люди выдуманы.
fn search_shots(app: &App, search: &Rc<MinimalSoftwareWindow>, out: &Path) {
    let scale = 2.0;
    let big = PhysicalSize::new(1240 * 2, 800 * 2);
    search.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    search.set_size(big);
    let f = &app.finder;
    f.show().unwrap();
    f.set_folder(r"D:\Obsidian\База заявок".into());
    let chips = [("e", "Исполнитель: я"), ("s", "Статус: закрытые"), ("v", "Сервис: Печать")];
    let chip = |(key, text): (&str, &str)| ticketboard::ChipData { key: key.into(), text: text.into() };
    f.set_chips(slint::ModelRc::new(slint::VecModel::from(chips.map(chip).to_vec())));
    let ready = [
        ("Мои открытые", false, false),
        ("Мои закрытые за месяц", false, false),
        ("Ждут ответа", false, false),
        ("Печать — мои закрытые", true, true),
    ];
    f.set_ready(slint::ModelRc::new(slint::VecModel::from(
        ready.map(|(name, own, active)| ticketboard::ReadyData { name: name.into(), own, active }).to_vec(),
    )));
    f.set_can_forget_ready(true);
    f.set_base_line("База знаний: 12:05, открытых обновлено 2, в GitHub ✓".into());
    f.set_base_state(1);
    save(search, big, &out.join("search-empty.png"));

    f.set_words("принтер".into());
    let rows = [
        (
            702185,
            "Принтер не печатает на складе",
            "Печать · Инцидент · Петрова А. → Иванов И. И.",
            "Закрыта",
            2,
            "06.11.2026",
            1,
            false,
            true,
        ),
        (
            702140,
            "Принтер в бухгалтерии: замятие бумаги",
            "Печать · Сидорова М. → Иванов И. И.",
            "Закрыта",
            2,
            "30.10.2026",
            1,
            true,
            false,
        ),
        (
            701977,
            "Сетевой принтер не виден после смены IP-адреса сервера печати",
            "Сеть · Запрос на обслуживание · Кузнецова О. → Иванов И. И., Сидоров С. С.",
            "Выполнена",
            2,
            "24.10.2026",
            2,
            false,
            true,
        ),
        (
            701934,
            "Не печатает на МФУ в приёмной",
            "Печать · Орлова К. → Иванов И. И.",
            "Ожидание ответа пользователя",
            1,
            "21.10.2026",
            3,
            false,
            true,
        ),
        (701880, "Печать с ПК кассы: пустые листы", "Печать · Белова А. → Иванов И. И.", "В работе", 0, "17.10.2026", 3, false, false),
        (701812, "Картридж: полосы при печати", "Печать · Смирнова Е. → Иванов И. И.", "Закрыта", 2, "12.10.2026", 1, false, false),
        (701790, "Добавить принтер на новый ПК", "Печать · Петров П. → Иванов И. И.", "Открыта", 0, "09.10.2026", 1, false, false),
        (701744, "Медленная печать больших PDF", "Печать · Иванова О. → Иванов И. И.", "Закрыта", 2, "03.10.2026", 3, false, false),
        (701702, "Сканер не кладёт файлы в папку", "Печать · Волкова Н. → Иванов И. И.", "Закрыта", 2, "01.10.2026", 1, false, false),
        (701655, "Принтер этикеток печатает криво", "Склад · Жуков Р. → Иванов И. И.", "Закрыта", 2, "28.09.2026", 1, false, false),
    ];
    let rows = rows.map(|(id, title, meta, status, kind, changed, base, on_board, picked)| ticketboard::FoundRow {
        id,
        number: format!("#{id}").into(),
        title: title.into(),
        meta: meta.into(),
        status: status.into(),
        kind,
        changed: changed.into(),
        base,
        on_board,
        picked,
    });
    f.set_rows(slint::ModelRc::new(slint::VecModel::from(rows.to_vec())));
    f.set_message("Найдено: 1\u{A0}000+ · показано 50".into());
    f.set_has_more(true);
    f.set_writable(true);
    f.set_selected(0);
    f.set_ticked(3);
    f.set_picked_label("Выбрано: 3".into());
    f.set_can_copy(true);
    f.set_can_export(true);
    f.set_can_add(true);
    f.set_can_ask(true);
    f.set_can_export_found(true);
    f.set_found_label("Выгрузить найденные (500 из 1\u{A0}000+)".into());
    f.set_preview_title("#702185 Принтер не печатает на складе".into());
    f.set_preview_meta(
        "Закрыта · Печать · Инцидент · автор: Петрова А. · исполнители: Иванов И. И. · создана 03.11.2026 · изменена 06.11.2026".into(),
    );
    f.set_preview_description(
        "Не печатает с утра, в очереди висят задания. Перезагрузка принтера не помогла, другой принтер на этаже печатает.".into(),
    );
    let said = |when: &str, author: &str, text: &str, internal: bool, status: &str| ticketboard::CommentData {
        when: when.into(),
        author: author.into(),
        text: text.into(),
        internal,
        status: status.into(),
    };
    f.set_preview_comments(slint::ModelRc::new(slint::VecModel::from(vec![
        said("06.11 11:30", "Иванов И. И.", "Переустановил драйвер, очистил очередь — печатает.", false, "Закрыта"),
        said("06.11 09:40", "Петрова А.", "Перезагрузили, не помогло.", false, ""),
        said("06.11 09:12", "Иванов И. И.", "Проверить драйвер и очередь на сервере печати, посмотреть журнал ошибок.", true, ""),
        said("03.11 16:05", "Иванов И. И.", "", false, "В работе"),
    ])));
    f.set_preview_files(slint::ModelRc::new(slint::VecModel::from(vec![
        ticketboard::AttachmentData { name: "ошибка.png".into(), size: "214 КБ".into(), ..Default::default() },
        ticketboard::AttachmentData {
            name: "журнал печати.txt".into(), status: "скачиваю 40%".into(), busy: true, ..Default::default()
        },
    ])));
    save(search, big, &out.join("search.png"));
    f.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Dark);
    settle();
    save(search, big, &out.join("search-dark.png"));
    f.global::<ticketboard::Palette>().set_color_scheme(slint::language::ColorScheme::Light);

    // без галочек, выгрузка идёт, вкладка вложений
    f.set_ticked(0);
    f.set_picked_label("#702185".into());
    f.set_preview_tab(2);
    f.set_working(true);
    f.set_can_export(false);
    f.set_can_copy(false);
    f.set_work_message("Готово 120 из 500 · 3,1 заявки в секунду · осталось около 2 минут".into());
    settle();
    save(search, big, &out.join("search-working.png"));
    f.set_working(false);
    f.set_work_message("".into());
    f.set_preview_tab(0);

    f.set_form_open(true);
    f.set_mine(true);
    f.set_service_note("Весь список сервисов сервер не отдал (нет доступа (HTTP 403)) — здесь те, на которые вы назначены.".into());
    settle();
    save(search, big, &out.join("search-form.png"));
    f.set_form_open(false);
    f.set_found_open(true);
    settle();
    save(search, big, &out.join("search-found.png"));
    f.set_found_open(false);

    // самое узкое окно и много условий: фишки уступают место словам
    let many = [
        ("a", "Исполнитель: я, Петров"),
        ("b", "Заявитель: Сидорова"),
        ("c", "Статус: Ожидание ответа пользователя"),
        ("d", "Сервис: Печать (без вложенных)"),
        ("e", "Изменена: 01.11.2026 – 30.11.2026"),
    ];
    f.set_chips(slint::ModelRc::new(slint::VecModel::from(many.map(chip).to_vec())));
    f.set_ticked(3);
    f.set_picked_label("Выбрано: 3".into());
    f.set_naming(true);
    let small = PhysicalSize::new(900 * 2, 560 * 2);
    search.set_size(small);
    settle();
    save(search, small, &out.join("search-narrow.png"));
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

/// Что бывает поверх доски и под ней: строка о данных, новая версия, вопрос, отчёт, подсказка о файлах.
fn overlay_shots(app: &App, window: &MinimalSoftwareWindow, out: &Path, size: PhysicalSize) {
    let w = &app.window;
    let shot = |name: &str| {
        settle();
        save(window, size, &out.join(format!("{name}.png")));
    };
    let (notice, shown, version) = (w.get_notice(), w.get_notice_shown(), w.get_update_version());
    w.set_notice("Доску держит другая копия программы — доска только для чтения. Закройте её и запустите программу снова.".into());
    w.set_notice_shown(true);
    w.set_writable(false);
    shot("over-notice");
    w.set_notice_problem(true);
    w.set_update_version("9.9.0".into());
    w.set_update_words("Версия 9.9.0 на месте — заработает после перезапуска".into());
    w.set_update_action("Перезапустить".into());
    w.set_update_ready(true);
    shot("over-update");
    w.set_update_version(version);
    w.set_update_ready(false);
    w.set_notice_problem(false);
    w.set_writable(true);
    w.set_notice(notice);
    w.set_notice_shown(shown);
    w.set_dialog_heading("Удалить заявку с доски?".into());
    w.set_dialog_text("«Не печатает принтер в бухгалтерии» уйдёт с доски вместе с заметками.".into());
    w.set_dialog_action("Удалить".into());
    w.set_dialog_decline_text("Отмена".into());
    w.set_dialog_open(true);
    shot("over-question");
    w.set_dialog_heading("Обновление статусов".into());
    w.set_dialog_text((1..40).map(|i| format!("#{} — статус прочитан", 702000 + i)).collect::<Vec<_>>().join("\n").into());
    w.set_dialog_action("".into());
    shot("over-report");
    w.set_dialog_open(false);
    w.set_drop_hint("Отпустите — файлы лягут в базу к заявке #702180, а в карточке появится заметка".into());
    shot("over-drop");
    w.set_drop_hint("".into());
}

/// Вопрос перед большой выгрузкой в окне поиска.
fn question_shot(app: &App, search: &MinimalSoftwareWindow, out: &Path) {
    let f = &app.finder;
    let size = PhysicalSize::new(1240 * 2, 800 * 2);
    search.set_size(size);
    f.set_ask_title("Выгрузить 4 200 заявок?".into());
    f.set_ask_text("Это займёт около часа. Остановить можно в любой миг: повторная выгрузка продолжит с того же места.".into());
    f.set_asking(true);
    settle();
    save(search, size, &out.join("search-question.png"));
    f.set_asking(false);
}
