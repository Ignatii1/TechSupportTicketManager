//! «Вложения» в панели (карточка Б1-3), вторая половина: «Сохранить…», занятость строки, без API и «только чтение», пометка
//! «из интернета», смена учётной записи, ⟳ / F5 / автообновление у открытой карточки. Перенос `PanelCheck.cs` (разделы 11, 13, «без
//! API») на окно; первая половина — `tests/panel_files.rs`. Подробности способа — в её шапке.

mod common;

use common::files::*;
use common::window::Jobs;
use std::fs;
use std::time::Duration;
use ticketboard::app::PANEL_PAUSE;

const UNMARKED: &str = "без пометки «из интернета»: этот диск её не хранит";
const NO_API: &str = "API не настроен: трей → Настройки…";
const READ_ONLY: &str = "Доска только для чтения: вложения не скачиваются (программа ничего не пишет, пока доску держит TicketBoard.exe).";

/// Сохранение кончилось: строка свободна и в ней итог (`saved`: не пустая).
#[track_caller]
fn saved(env: &Env, name: &str) {
    env.until(&format!("итог «Сохранить…» у «{name}»"), || !env.status_of(name).is_empty() && !env.busy_of(name));
}

// =====================================================================================================================
// «Сохранить…» (PanelCheck 11)
// =====================================================================================================================

fn save_of_a_downloaded_file_is_a_copy_without_a_request(jobs: &Jobs) {
    // PC 172-178: скачанный — копией, побайтно по выбранному пути; имя в окне — исходное; запроса нет; «сохранено: …»
    let env = board("save-copy", jobs, images());
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    let before = env.server.all_file_requests();
    env.save_file("экран.png");
    saved(&env, "экран.png");
    let target = env.save_dir.join("экран.png");
    assert_eq!(fs::read(&target).unwrap_or_default(), bytes(3000, 1), "побайтно: {}", env.dump());
    assert_eq!(env.server.all_file_requests(), before, "без запроса: {}", env.dump());
    assert_eq!(*env.rec.asked.borrow(), ["экран.png"], "имя в окне — исходное");
    assert_eq!(env.status_of("экран.png"), format!("сохранено: {}", target.display()), "итог — путь сохранённого");
}

fn a_saved_copy_is_not_read_only(jobs: &Jobs) {
    // PC 185: копия унесла «только для чтения» папки временных, а сохранённый — уже файл пользователя
    let env = board("save-writable", jobs, images());
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    assert!(Env::read_only(&env.cached(7101, 900101, "экран.png")), "условие: в папке временных файл только для чтения");
    env.save_file("экран.png");
    saved(&env, "экран.png");
    assert!(env.save_dir.join("экран.png").exists(), "{}", env.dump());
    assert!(!Env::read_only(&env.save_dir.join("экран.png")), "копия — не только для чтения");
}

fn save_of_a_file_not_downloaded_yet_downloads_straight_there(jobs: &Jobs) {
    // PC 179-182: нескачанный — скачан сразу по выбранному пути; временного рядом нет; в папке временных файла не появилось
    let env = board("save-download", jobs, images());
    env.select(7101);
    env.save_file("смета.xlsx");
    saved(&env, "смета.xlsx");
    let target = env.save_dir.join("смета.xlsx");
    assert_eq!(fs::read(&target).unwrap_or_default(), bytes(9000, 5), "побайтно: {}", env.dump());
    assert_eq!(env.server.file_requests(900105, false), 1, "скачан одним запросом: {}", env.dump());
    assert!(env.temps(&env.save_dir).is_empty(), "временного рядом нет: {:?}", env.temps(&env.save_dir));
    assert_eq!(fs::read_dir(&env.save_dir).unwrap().count(), 1, "в папке один файл");
    assert_eq!(env.status_of("смета.xlsx"), format!("сохранено: {}", target.display()));
}

fn a_cancelled_save_dialog_changes_nothing_and_asks_nothing(jobs: &Jobs) {
    // PC 186-189: окно закрыли — ничего, без запроса, строка не тронута
    let env = board("save-cancel", jobs, images());
    lost(&env, &[900106]);
    env.select(7101);
    *env.rec.save_dir.borrow_mut() = None;
    let before = env.server.all_file_requests();
    env.save_file("пропал.pdf");
    env.until("окно «Сохранить» спрошено", || env.rec.asked.borrow().len() == 1);
    env.settle(Duration::from_millis(200));
    assert!(fs::read_dir(&env.save_dir).unwrap().next().is_none(), "ничего не сохранено");
    assert_eq!(env.server.all_file_requests(), before, "запроса нет: {}", env.dump());
    assert_eq!(env.status_of("пропал.pdf"), "", "строка не тронута");
    assert!(!env.busy_of("пропал.pdf"));
}

fn save_of_a_missing_file_says_not_found_and_leaves_nothing(jobs: &Jobs) {
    // PC 190-193: «не скачалось: файл не найден…», ни файла, ни временного рядом
    let env = board("save-404", jobs, images());
    lost(&env, &[900106]);
    env.select(7101);
    env.save_file("пропал.pdf");
    env.until("итог «не скачалось»", || {
        env.status_of("пропал.pdf").starts_with("не скачалось: ") && !env.busy_of("пропал.pdf")
    });
    assert!(env.status_of("пропал.pdf").starts_with("не скачалось: файл не найден"), "«{}»", env.status_of("пропал.pdf"));
    assert!(fs::read_dir(&env.save_dir).unwrap().next().is_none(), "ни файла, ни временного рядом: {}", env.dump());
}

fn a_shortcut_is_offered_to_the_dialog_as_url_underscore(jobs: &Jobs) {
    // PC 335-337: окну — «отчёт.url_», сохранён тоже «.url_»
    let env = board("save-url", jobs, vec![file(900155, "отчёт.url", bytes(80, 16))]);
    env.select(7101);
    env.save_file("отчёт.url");
    saved(&env, "отчёт.url");
    assert_eq!(*env.rec.asked.borrow(), ["отчёт.url_"], "{}", env.dump());
    assert!(env.save_dir.join("отчёт.url_").exists(), "{}", env.dump());
}

fn a_saved_file_replaces_the_one_that_was_there(jobs: &Jobs) {
    // C# 160 (`overwrite: true`) и подмена временного: окно уже спросило про замену — на месте новое содержимое, и копией, и скачиванием
    let env = board("save-overwrite", jobs, images());
    fs::write(env.save_dir.join("экран.png"), b"old").unwrap();
    fs::write(env.save_dir.join("смета.xlsx"), b"old").unwrap();
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    env.save_file("экран.png");
    saved(&env, "экран.png");
    env.save_file("смета.xlsx");
    saved(&env, "смета.xlsx");
    assert_eq!(fs::read(env.save_dir.join("экран.png")).unwrap_or_default(), bytes(3000, 1), "копия поверх: {}", env.dump());
    assert_eq!(fs::read(env.save_dir.join("смета.xlsx")).unwrap_or_default(), bytes(9000, 5), "скачивание поверх: {}", env.dump());
}

fn a_save_that_cannot_be_written_says_so(jobs: &Jobs) {
    // C# 168: ошибка диска — «не сохранилось: {текст}»; и копией, и скачиванием; строка свободна
    let env = board("save-io", jobs, images());
    *env.rec.save_dir.borrow_mut() = Some(env.save_dir.join("нет такой папки"));
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    env.save_file("экран.png");
    env.until("итог «не сохранилось» у копии", || {
        env.status_of("экран.png").starts_with("не сохранилось: ") && !env.busy_of("экран.png")
    });
    env.save_file("смета.xlsx");
    env.until("итог «не сохранилось» у скачивания", || {
        env.status_of("смета.xlsx").starts_with("не сохранилось: ") && !env.busy_of("смета.xlsx")
    });
    assert!(!env.save_dir.join("нет такой папки").exists(), "папку никто не создавал: {}", env.dump());
}

fn the_save_dialog_is_not_asked_while_the_row_is_busy_and_open_is_ignored_too(jobs: &Jobs) {
    // C# 133, 151 и docs: занятая строка (идёт «Сохранить») — «Открыть» и второй щелчок молча игнорируются: ни запроса, ни окна
    let env = board("busy-save", jobs, vec![file(900107, "второй.png", bytes(100, 7))]);
    env.select(7101);
    let gate = Gate::new();
    env.server.with(|w| {
        let f = w.files.get_mut(&900107).unwrap();
        (f.body_hold, f.hold_after) = (Some(gate.clone()), 40);
    });
    env.save_file("второй.png");
    env.until("скачивание дошло до сервера и ждёт", || gate.arrived());
    env.until("строка занята", || env.busy_of("второй.png"));
    env.open_file("второй.png");
    env.save_file("второй.png");
    env.settle(Duration::from_millis(200));
    assert_eq!(env.server.file_requests(900107, false), 1, "ни «Открыть», ни второй щелчок запроса не дали: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty(), "«Открыть» проигнорирован");
    assert_eq!(env.rec.asked.borrow().len(), 1, "окно «Сохранить» второй раз не спрошено");
    gate.open();
    saved(&env, "второй.png");
    assert_eq!(fs::read(env.save_dir.join("второй.png")).unwrap_or_default(), bytes(100, 7));
}

// =====================================================================================================================
// Пометка «из интернета» (только где пометки значат — `marks_matter`)
// =====================================================================================================================

fn marks_board(tag: &str, jobs: &Jobs, matter: bool) -> Env {
    Env::open(tag, jobs, Opts { cards: vec![card(7101, images()), card(7102, vec![])], marks_matter: matter, ..Opts::default() })
}

fn a_saved_file_is_marked_with_the_ticket_and_file_addresses(jobs: &Jobs) {
    // PC 183-184, C# 165: сохранённый помечается (адрес заявки как есть в её поле, адрес файла `{сервер}/api/taskfile/{номер}`);
    // пометка легла — строка без оговорки
    let env = marks_board("save-marked", jobs, true);
    env.select(7101);
    env.save_file("смета.xlsx");
    saved(&env, "смета.xlsx");
    let target = env.save_dir.join("смета.xlsx");
    assert_eq!(env.status_of("смета.xlsx"), format!("сохранено: {}", target.display()), "{}", env.dump());
    let marks = env.rec.marks.borrow();
    let want = ("https://hd/Task/View/7101".to_string(), format!("{}/api/taskfile/900105", env.server.url));
    assert!(
        marks.iter().any(|(p, t, f)| *p == target && (t.clone(), f.clone()) == want),
        "пометка сохранённого: {marks:?}; ждали {want:?}"
    );
    assert!(marks.iter().all(|(_, t, f)| (t.clone(), f.clone()) == want), "адреса у всех пометок те же: {marks:?}");
}

fn a_save_marks_the_files_own_ticket_when_the_selection_moved_behind_the_dialog(jobs: &Jobs) {
    // C# хранит `TicketUrl` в строке при её создании: пока открыто окно «Сохранить» (у Rust оно без хозяина — доска
    // принимает щелчки), выбрали другую заявку, — пометка всё равно с адресом заявки файла
    let env = marks_board("save-moved", jobs, true);
    env.select(7101);
    let window = slint::ComponentHandle::as_weak(&env.app.window);
    *env.rec.while_asked.borrow_mut() = Some(Box::new(move || {
        if let Some(w) = window.upgrade() {
            w.invoke_select(key(7102).into());
        }
    }));
    env.save_file("смета.xlsx");
    env.until("итог «Сохранить…»", || env.rec.marks.borrow().len() == 1);
    let marks = env.rec.marks.borrow();
    assert_eq!(marks[0].1, "https://hd/Task/View/7101", "адрес заявки файла, не выбранной: {marks:?}");
}

fn a_copy_is_marked_too(jobs: &Jobs) {
    // PC 184: «копия скачанного — тоже»
    let env = marks_board("save-copy-marked", jobs, true);
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    env.rec.marks.borrow_mut().clear();
    env.save_file("экран.png");
    saved(&env, "экран.png");
    let target = env.save_dir.join("экран.png");
    assert!(env.rec.marks.borrow().iter().any(|(p, ..)| *p == target), "копия помечена: {:?}", env.rec.marks.borrow());
}

fn on_windows_a_save_that_could_not_be_marked_says_so(jobs: &Jobs) {
    // C# 166, 173: пометка не легла (диск без потоков NTFS) — «сохранено: {путь} (без пометки …)»
    let env = marks_board("save-unmarked", jobs, true);
    env.rec.mark_result.set(false);
    env.select(7101);
    env.save_file("смета.xlsx");
    saved(&env, "смета.xlsx");
    let target = env.save_dir.join("смета.xlsx");
    assert_eq!(env.status_of("смета.xlsx"), format!("сохранено: {} ({UNMARKED})", target.display()), "{}", env.dump());
}

fn off_windows_a_save_that_could_not_be_marked_says_nothing(jobs: &Jobs) {
    // C# 166: `!OperatingSystem.IsWindows()` — оговорка только на Windows (`marks_matter`)
    let env = marks_board("save-unmarked-off", jobs, false);
    env.rec.mark_result.set(false);
    env.select(7101);
    env.save_file("смета.xlsx");
    saved(&env, "смета.xlsx");
    assert_eq!(env.status_of("смета.xlsx"), format!("сохранено: {}", env.save_dir.join("смета.xlsx").display()), "{}", env.dump());
}

// =====================================================================================================================
// Без API и доска только для чтения
// =====================================================================================================================

fn without_an_api_open_and_save_say_where_to_set_it_up(jobs: &Jobs) {
    // PC 406-414: вложение видно, «Открыть» говорит, куда идти; «Сохранить…» — до окна выбора, тоже (C# 152)
    let env = Env::open("no-api", jobs, Opts { cards: vec![card(7101, images())], no_client: true, ..Opts::default() });
    env.select(7101);
    assert_eq!(env.names().len(), 6, "вложения видны: {}", env.dump());
    env.open_file("экран.png");
    env.until("строка «API не настроен» после «Открыть»", || env.status_of("экран.png") == NO_API);
    env.save_file("setup.exe");
    env.until("строка «API не настроен» после «Сохранить…»", || env.status_of("setup.exe") == NO_API);
    assert!(env.rec.asked.borrow().is_empty(), "окно выбора пути не спрошено: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty() && env.server.paths().is_empty(), "ни открытия, ни запросов: {}", env.dump());
}

fn without_an_api_a_cached_file_is_not_opened_either(jobs: &Jobs) {
    // C# MainViewModel.Attachments.cs ~189 (`_intraservice is null` — до всего, и до папки временных), PanelCheck ~406-414: файл
    // лежит в папке с прошлого запуска, API не настроен — «Открыть» всё равно говорит, куда идти, и ничего не открывает
    let env = Env::open("no-api-cached", jobs, Opts { cards: vec![card(7101, images())], no_client: true, ..Opts::default() });
    let earlier = env.cached(7101, 900101, "экран.png");
    fs::create_dir_all(earlier.parent().unwrap()).unwrap();
    fs::write(&earlier, bytes(3000, 1)).unwrap();
    env.select(7101);
    env.open_file("экран.png");
    env.until("строка «API не настроен» после «Открыть»", || env.status_of("экран.png") == NO_API);
    assert!(env.rec.opened.borrow().is_empty() && env.rec.shown.borrow().is_empty(), "лежащий файл не открыт: {}", env.dump());
    assert!(env.server.paths().is_empty(), "и запросов нет: {}", env.dump());
}

fn on_a_read_only_board_open_and_save_refuse_and_write_nothing(jobs: &Jobs) {
    // отличие (а): доска не своя (`store` нет) — «Открыть» и «Сохранить…» отказывают этим текстом; ни запросов, ни файлов
    let env = Env::open("read-only", jobs, Opts { cards: vec![card(7101, images())], read_only: true, ..Opts::default() });
    env.select(7101);
    assert_eq!(env.names().len(), 6, "вложения видны и на чужой доске: {}", env.dump());
    env.open_file("экран.png");
    env.until("отказ после «Открыть»", || env.status_of("экран.png") == READ_ONLY);
    env.save_file("setup.exe");
    env.until("отказ после «Сохранить…»", || env.status_of("setup.exe") == READ_ONLY);
    assert!(env.rec.asked.borrow().is_empty(), "окно «Сохранить» не спрошено: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty() && env.rec.shown.borrow().is_empty(), "ничего не открыто");
    assert_eq!(env.server.all_file_requests(), 0, "ни одного запроса файла: {}", env.dump());
    assert!(!env.cache_root.exists(), "папка временных не создана");
    assert!(fs::read_dir(&env.save_dir).unwrap().next().is_none(), "ничего не сохранено");
    assert!(!env.busy_of("экран.png"), "строка не занята");
}

// =====================================================================================================================
// Учётная запись (PanelCheck 13: «сохранили настройки»)
// =====================================================================================================================

/// Две строки; у первой скачивание придержано на сервере и началось (она занята), у второй размер известен.
fn two_rows_one_busy(tag: &str, jobs: &Jobs) -> (Env, std::sync::Arc<Gate>) {
    let env = board(tag, jobs, vec![file(900201, "a.bin", bytes(100, 1)), file(900202, "b.bin", bytes(200, 2))]);
    env.select(7101);
    sized(&env, "a.bin");
    sized(&env, "b.bin");
    let gate = Gate::new();
    env.server.with(|w| {
        let f = w.files.get_mut(&900201).unwrap();
        (f.body_hold, f.hold_after) = (Some(gate.clone()), 40);
    });
    env.open_file("a.bin");
    env.until("скачивание дошло до сервера и ждёт", || gate.arrived());
    env.until("строка занята", || env.busy_of("a.bin"));
    (env, gate)
}

fn a_save_of_the_same_account_asks_nothing_again(jobs: &Jobs) {
    // PC 389-394: настройки той же учётной записи (лимит, пороги) — ни карточки, ни размеров заново
    let (env, gate) = two_rows_one_busy("account-same", jobs);
    let cards = env.server.count("/api/task/7101");
    env.apply(|s| s.wip_limit = 9);
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.server.count("/api/task/7101"), cards, "карточка не перечитана: {}", env.dump());
    assert_eq!(
        (env.server.file_requests(900201, true), env.server.file_requests(900202, true)),
        (1, 1),
        "размеры не спрошены: {}",
        env.dump()
    );
    assert_eq!(env.size_of("b.bin"), "200 Б", "размер на месте");
    assert!(env.busy_of("a.bin"), "скачивание идёт");
    gate.open();
}

fn a_changed_account_forgets_the_sizes_but_keeps_the_busy_row(jobs: &Jobs) {
    // PC 395-404: сменили учётную запись — карточка и размеры спрошены заново; строка, что качается, — та же: иначе второй щелчок
    // качал бы второй раз
    let (env, gate) = two_rows_one_busy("account-changed", jobs);
    let cards = env.server.count("/api/task/7101");
    env.apply(|s| s.login = "me2".into());
    assert_eq!(env.size_of("b.bin"), "", "размер забытой строки пуст, пока не спросим: {}", env.dump());
    assert!(env.busy_of("a.bin"), "занятая строка осталась занятой: {}", env.dump());
    env.until("карточка и размер спрошены заново", || {
        env.server.count("/api/task/7101") == cards + 1 && env.server.file_requests(900202, true) == 2 && env.size_of("b.bin") == "200 Б"
    });
    assert_eq!(env.server.file_requests(900201, true), 1, "у занятой строки размер заново не спрашивался: {}", env.dump());
    env.open_file("a.bin");
    env.settle(Duration::from_millis(200));
    assert_eq!(env.server.file_requests(900201, false), 1, "второй щелчок по занятой строке запроса не дал: {}", env.dump());
    gate.open();
    env.until("скачанное открыто", || env.rec.opened.borrow().len() == 1);
}

// =====================================================================================================================
// ⟳, F5 и автообновление у открытой карточки (PanelCheck 12-13)
// =====================================================================================================================

/// Карточка 7101 выбрана и прочитана, размеры двух её файлов есть; потом на сервере к ней добавлен третий файл.
fn with_a_new_file_on_the_server(tag: &str, jobs: &Jobs, o: Opts) -> Env {
    let env = Env::open(tag, jobs, o);
    env.select(7101);
    sized(&env, "экран.png");
    sized(&env, "отчёт.docx");
    env.server.with(|w| {
        w.files.insert(900107, FileSpec { body: bytes(20, 7), fail_code: 503, ..FileSpec::default() });
        w.cards.get_mut(&7101).unwrap().files.push((900107, Some("второй.png".into())));
    });
    env.app.use_panel_pause(LONG);
    env
}

fn two_files() -> Vec<File> {
    vec![file(900101, "экран.png", bytes(3000, 1)), file(900104, "отчёт.docx", bytes(7000, 4))]
}

/// Пауза панели, до конца которой проверка не доживает: пришло — значит, спросили без неё, как бы ни тормозила машина.
const LONG: Duration = Duration::from_secs(600);

/// Размер нового файла спрошен сразу после чтения карточки, без паузы панели (она здесь — `LONG`).
#[track_caller]
fn the_new_file_is_asked_at_once(env: &Env) {
    env.until("размер нового вложения пришёл", || env.size_of("второй.png") == "20 Б");
    assert_eq!(env.server.file_requests(900107, true), 1, "{}", env.dump());
}

fn the_sync_button_brings_a_new_attachment_and_its_size_at_once(jobs: &Jobs) {
    // PC 196-204: ⟳ принёс новое вложение; размер — сразу, без паузы: карточку уже открыли
    let env = with_a_new_file_on_the_server("sync-new", jobs, Opts { cards: vec![card(7101, two_files())], ..Opts::default() });
    env.app.window.invoke_sync();
    env.until("новое вложение в панели", || env.names().contains(&"второй.png".to_string()));
    assert_eq!(env.names(), ["экран.png", "отчёт.docx", "второй.png"], "{}", env.dump());
    the_new_file_is_asked_at_once(&env);
    assert_eq!(env.server.count("/api/task/7101"), 2, "карточка: тихое чтение и ⟳, не больше: {}", env.dump());
}

fn f5_brings_a_new_attachment_and_reads_the_card_once(jobs: &Jobs) {
    // PC 377-386: F5 по открытой карточке, у которой сменились вложения, — карточка читается один раз: новая строка вложений не
    // запускает второе чтение, а F5 делает карточку свежей, и тихое чтение панели её не повторяет
    // первый раз — с настоящей паузой: она проходит, и второго чтения нет; второй — с долгой: размер спрошен без неё
    for (tag, pause) in [("f5-new", PANEL_PAUSE), ("f5-new-at-once", LONG)] {
        let env = Env::open(tag, jobs, Opts { cards: vec![card(7101, two_files())], ..Opts::default() });
        env.app.use_panel_pause(pause);
        env.select(7101);
        env.server.with(|w| {
            w.files.insert(900107, FileSpec { body: bytes(20, 7), fail_code: 503, ..FileSpec::default() });
            w.cards.get_mut(&7101).unwrap().files.push((900107, Some("второй.png".into())));
        });
        env.app.window.invoke_refresh_all();
        env.until("новое вложение в панели", || env.names().contains(&"второй.png".to_string()));
        the_new_file_is_asked_at_once(&env);
        env.settle(PANEL_PAUSE * 2);
        assert_eq!(env.server.count("/api/task/7101"), 1, "карточка прочитана один раз: {}", env.dump());
    }
}

fn a_sync_pass_that_sees_the_open_card_change_brings_its_new_attachment(jobs: &Jobs) {
    // PC 354-357: заход автообновления: открытая карточка изменилась (новый комментарий) — её перечитывают, новое вложение в панели
    let stamp = r#","CommentsCheckedFor":"2026-10-01T10:00:00+00:00","CommentsSeenAt":"2026-10-01T10:00:00+00:00""#;
    let mut c = card(7101, two_files());
    c.extra = stamp.into();
    let env = with_a_new_file_on_the_server("pass-new", jobs, Opts { cards: vec![c], sync_account: true, ..Opts::default() });
    env.server.with(|w| {
        w.list = vec![(7101, "Заявка 7101".into(), NEW.into())];
        w.lives.insert(
            7101,
            format!(
                r#"{{"TaskLifetimes":[{{"Date":"{COMMENT_AT}","Editor":"Сидоров С.","EditorId":9,"Comments":"Новый вопрос"}}],"Paginator":{{"Page":1,"PageCount":1}}}}"#
            ),
        );
    });
    env.sync_pass();
    env.until("новое вложение в панели", || env.names().contains(&"второй.png".to_string()));
    the_new_file_is_asked_at_once(&env);
}

fn a_sync_pass_that_only_changes_the_open_cards_files_asks_the_new_size_at_once(jobs: &Jobs) {
    // C# `OnTicketChanged` → изменились `Files` выбранной → `LookupPanel(t, pause: false)`: и без нового комментария
    // (новый снимок карточки без нового комментария) заход, давший карточке новое вложение, спрашивает его размер сразу
    let stamp = r#","CommentsCheckedFor":"2026-10-01T10:00:00+00:00","CommentsSeenAt":"2026-10-01T10:00:00+00:00""#;
    let mut c = card(7101, two_files());
    c.extra = stamp.into();
    let env = with_a_new_file_on_the_server("pass-files", jobs, Opts { cards: vec![c], sync_account: true, ..Opts::default() });
    env.server.with(|w| w.list = vec![(7101, "Заявка 7101".into(), NEW.into())]);
    env.sync_pass();
    env.until("новое вложение в панели", || env.names().contains(&"второй.png".to_string()));
    the_new_file_is_asked_at_once(&env);
}

fn a_sync_pass_that_changes_nothing_of_the_open_card_leaves_its_rows(jobs: &Jobs) {
    // PC 352-353: заход без новостей у открытой карточки её строки не стирает и ничего не спрашивает заново
    let mut c = card(7101, two_files());
    c.extra = r#","CommentsCheckedFor":"2026-10-01T10:00:00+00:00","CommentsSeenAt":"2026-10-01T10:00:00+00:00""#.into();
    let env = Env::open("pass-quiet", jobs, Opts { cards: vec![c], sync_account: true, ..Opts::default() });
    env.select(7101);
    sized(&env, "экран.png");
    sized(&env, "отчёт.docx");
    env.sync_pass();
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.names(), ["экран.png", "отчёт.docx"], "{}", env.dump());
    assert_eq!(env.size_of("экран.png"), "2,9 КБ", "размер на месте: {}", env.dump());
    assert_eq!((env.server.file_requests(900101, true), env.server.file_requests(900104, true)), (1, 1), "{}", env.dump());
}

// =====================================================================================================================
// Карточка Б1-7: ⟳ не запускается, пока идёт; строка при копировании и скачивании (ревью раунда Б1)
// =====================================================================================================================

fn a_second_sync_while_the_first_runs_reads_nothing(jobs: &Jobs) {
    // C#: `RefreshFromIntraservice` — AsyncRelayCommand (MainViewModel.Intraservice.cs ~19-20), пока идёт, не запускается снова:
    // второй ⟳ при «обновляю…» читает карточку и историю не второй раз, а ⟳ панели остаётся занятым до ответа первого
    let env = Env::open("sync-twice", jobs, Opts { cards: vec![card(7101, two_files())], ..Opts::default() });
    env.select(7101);
    sized(&env, "экран.png");
    let gate = Gate::new();
    let _release = Release(gate.clone());
    env.server.with(|w| {
        w.card_holds.insert(7101, gate.clone());
    });
    let (cards, lives) = (env.server.count("/api/task/7101"), env.server.count("/api/tasklifetime"));
    env.app.window.invoke_sync();
    env.until("чтение карточки ⟳ дошло до сервера и ждёт", || gate.arrived());
    assert!(env.app.window.get_syncing(), "«обновляю…» идёт");
    env.app.window.invoke_sync();
    gate.open();
    env.until("ответ ⟳ в панели: «обновляю…» кончилось", || {
        !env.app.window.get_syncing() && env.server.finished("/api/")
    });
    assert_eq!(env.server.count("/api/task/7101"), cards + 1, "второй ⟳ карточку не читал: {}", env.dump());
    assert_eq!(env.server.count("/api/tasklifetime"), lives + 1, "и историю не читал: {}", env.dump());
}

fn a_copy_from_the_cache_keeps_the_previous_status_until_its_result(jobs: &Jobs) {
    // C# MainViewModel.Attachments.cs ~155, ~192: «Сохранить…» только ставит IsBusy; прежняя строка стоит до итога
    let env = Env::open(
        "copy-status",
        jobs,
        Opts { cards: vec![card(7101, images()), card(7102, vec![])], marks_matter: true, ..Opts::default() },
    );
    env.rec.marked.set(false);
    env.rec.mark_result.set(false);
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    let before = env.status_of("экран.png");
    assert_eq!(before, format!("открыт {UNMARKED}"), "условие проверки: в строке прежняя запись: {}", env.dump());
    env.save_file("экран.png");
    assert!(env.busy_of("экран.png"), "копирование идёт: {}", env.dump());
    assert_eq!(env.status_of("экран.png"), before, "прежняя строка стоит, пока копия не дала итога: {}", env.dump());
    saved(&env, "экран.png");
    assert!(env.status_of("экран.png").starts_with("сохранено: "), "итог заменил её: {}", env.dump());
}

fn a_save_whose_move_fails_says_not_saved(jobs: &Jobs) {
    // C# SaveAttachment ~168: IOException при подмене (`MoveWhenFreeAsync` в DownloadToAsync) — «не сохранилось: …», не
    // «не записалось» (то — у «Открыть»); ни файла на месте, ни временного рядом
    let env = board("save-move-fails", jobs, images());
    env.select(7101);
    REFUSE_MOVES.store(true, std::sync::atomic::Ordering::SeqCst);
    env.save_file("смета.xlsx");
    env.until("итог «не сохранилось»", || {
        env.status_of("смета.xlsx").starts_with("не сохранилось: ") && !env.busy_of("смета.xlsx")
    });
    assert_eq!(env.status_of("смета.xlsx"), "не сохранилось: диск полон", "{}", env.dump());
    assert!(!env.save_dir.join("смета.xlsx").exists(), "на месте файла нет: {}", env.dump());
    assert!(env.temps(&env.save_dir).is_empty(), "временного рядом нет: {:?}", env.temps(&env.save_dir));
}

fn a_download_keeps_the_previous_status_until_its_progress_or_result(jobs: &Jobs) {
    // там же: прежнее «не скачалось: …» стоит до первого хода или итога скачивания
    let env = board("download-status", jobs, images());
    lost(&env, &[900103]);
    env.select(7101);
    env.open_file("акт.pdf");
    env.until("строка «не скачалось»", || {
        env.status_of("акт.pdf").starts_with("не скачалось: ") && !env.busy_of("акт.pdf")
    });
    let before = env.status_of("акт.pdf");
    let gate = Gate::new();
    let _release = Release(gate.clone());
    env.server.with(|w| {
        let f = w.files.get_mut(&900103).unwrap();
        (f.missing, f.body_hold, f.hold_after) = (false, Some(gate.clone()), 40);
    });
    env.open_file("акт.pdf");
    assert!(env.busy_of("акт.pdf"), "скачивание идёт: {}", env.dump());
    assert_eq!(env.status_of("акт.pdf"), before, "прежняя строка стоит, пока нет хода и итога: {}", env.dump());
    gate.open();
    opened(&env, 1, "акт.pdf");
    assert_eq!(env.status_of("акт.pdf"), "", "итог заменил её: {}", env.dump());
}

// =====================================================================================================================

#[test]
fn the_panel_saves_attachments_and_follows_the_card_like_the_csharp_app() {
    let (_windows, jobs) = common::window::install();
    type Check = fn(&Jobs);
    let sections: &[(&str, Check)] = &[
        ("11. «Сохранить» скачанного — копия без запроса", save_of_a_downloaded_file_is_a_copy_without_a_request),
        ("11. копия — не только для чтения", a_saved_copy_is_not_read_only),
        ("11. «Сохранить» нескачанного — прямо туда", save_of_a_file_not_downloaded_yet_downloads_straight_there),
        ("11. окно закрыли — ничего", a_cancelled_save_dialog_changes_nothing_and_asks_nothing),
        ("11. 404 — ошибка, ничего не осталось", save_of_a_missing_file_says_not_found_and_leaves_nothing),
        ("5б. .url → .url_ в окне и на диске", a_shortcut_is_offered_to_the_dialog_as_url_underscore),
        ("11. сохранённое заменяет лежавшее", a_saved_file_replaces_the_one_that_was_there),
        ("11. не записалось — «не сохранилось»", a_save_that_cannot_be_written_says_so),
        (
            "12. занятая строка: «Открыть» и второй щелчок игнорируются",
            the_save_dialog_is_not_asked_while_the_row_is_busy_and_open_is_ignored_too,
        ),
        ("пометка: адреса заявки и файла", a_saved_file_is_marked_with_the_ticket_and_file_addresses),
        (
            "Б1 итог. пометка — с адресом заявки файла, хоть выбор и сменился за окном",
            a_save_marks_the_files_own_ticket_when_the_selection_moved_behind_the_dialog,
        ),
        ("пометка: копия тоже", a_copy_is_marked_too),
        ("пометка (Windows): не легла — сказано", on_windows_a_save_that_could_not_be_marked_says_so),
        ("пометка (не Windows): не легла — молча", off_windows_a_save_that_could_not_be_marked_says_nothing),
        ("без API — куда идти настраивать", without_an_api_open_and_save_say_where_to_set_it_up),
        ("без API — лежащий файл тоже не открывается", without_an_api_a_cached_file_is_not_opened_either),
        ("только чтение — отказ, ничего не записано", on_a_read_only_board_open_and_save_refuse_and_write_nothing),
        ("13. та же учётная запись — ничего заново", a_save_of_the_same_account_asks_nothing_again),
        ("13. другая учётная запись — заново, занятая строка та же", a_changed_account_forgets_the_sizes_but_keeps_the_busy_row),
        ("12. ⟳: новое вложение и размер сразу", the_sync_button_brings_a_new_attachment_and_its_size_at_once),
        ("13. F5: новое вложение, карточка один раз", f5_brings_a_new_attachment_and_reads_the_card_once),
        ("13. заход автообновления: новое вложение", a_sync_pass_that_sees_the_open_card_change_brings_its_new_attachment),
        (
            "13. заход сменил только вложения открытой — размер сразу",
            a_sync_pass_that_only_changes_the_open_cards_files_asks_the_new_size_at_once,
        ),
        ("13. заход без новостей — строки целы", a_sync_pass_that_changes_nothing_of_the_open_card_leaves_its_rows),
        ("Б1-7 (1). второй ⟳ при «обновляю…» ничего не читает", a_second_sync_while_the_first_runs_reads_nothing),
        ("Б1-7 (6а). копирование не стирает прежнюю строку", a_copy_from_the_cache_keeps_the_previous_status_until_its_result),
        ("Б1-7 (6а). скачивание не стирает прежнюю строку", a_download_keeps_the_previous_status_until_its_progress_or_result),
        ("Б1-7 (6б). «Сохранить…»: подмена не удалась — «не сохранилось»", a_save_whose_move_fails_says_not_saved),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
