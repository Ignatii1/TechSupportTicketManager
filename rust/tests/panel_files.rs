//! «Вложения» в панели (карточка Б1-3), первая половина: строки, размеры, «Открыть». Перенос `PanelCheck.cs` (разделы 5, 7, 6, 8,
//! 9, 10, 12, «без имён и без вложений», «медленный файл», «ревью 5б») на окно: `invoke_open_attachment(i)` и модель
//! `attachments`; вызовы Windows — через `Shell` (`App::use_shell`), запросы к серверу — по журналу поддельного сервера.
//! «Сохранить…», учётная запись, ⟳/F5/автообновление, без API и «только чтение» — `tests/panel_files_save.rs`.
//!
//! Платформа Slint ставится один раз на процесс: окно — в одной проверке, разделы идут под `catch_unwind`, упавшие называются
//! все разом. Ждём признака самого следствия (строка модели, запрос на сервере, файл на диске), не «очередь выросла».

mod common;

use common::files::*;
use common::window::{Jobs, conversation_text};
use slint::Model;
use std::fs;
use std::time::{Duration, Instant};
use ticketboard::app::PANEL_PAUSE;

const UNMARKED: &str = "без пометки «из интернета»: этот диск её не хранит";

// =====================================================================================================================
// Строки (PanelCheck 5, «без имён и без вложений»)
// =====================================================================================================================

fn rows_come_from_the_card_in_order_without_a_request(jobs: &Jobs) {
    // PC 5: «вложения карточки — в панели, по порядку»; номер и API есть, а запроса нет: список — из карточки доски
    let env = board("rows", jobs, images());
    env.select(7101);
    assert_eq!(env.names(), ["экран.png", "setup.exe", "акт.pdf", "отчёт.docx", "смета.xlsx", "пропал.pdf"], "{}", env.dump());
    assert!(
        env.rows().iter().all(|r| r.size.is_empty() && r.status.is_empty() && !r.busy),
        "размеров и строк состояния ещё нет: {}",
        env.dump()
    );
    assert!(env.server.paths().is_empty(), "список вложений идёт без запроса: {:?}", env.server.paths());
}

fn a_nameless_file_is_called_by_its_number(jobs: &Jobs) {
    // PC «без имён»: «файл №900120»
    let env = Env::open(
        "nameless",
        jobs,
        Opts { cards: vec![card(7104, vec![File { id: 900120, name: None, body: bytes(10, 9) }])], ..Opts::default() },
    );
    env.select(7104);
    assert_eq!(env.names(), ["файл №900120"], "{}", env.dump());
}

fn a_name_has_no_direction_marks_so_it_cannot_pose_as_another_one(jobs: &Jobs) {
    // PC 302: «счёт» + RLO + «fdp.exe» — не «счётexe.pdf»
    let env = board("rlo", jobs, vec![file(900153, "счёт\u{202E}fdp.exe", bytes(60, 14))]);
    env.select(7101);
    assert_eq!(env.names(), ["счётfdp.exe"], "{}", env.dump());
}

fn a_name_is_shown_as_it_is_not_masked_and_not_one_lined(jobs: &Jobs) {
    // docs/map/panel.md: имя в панели — текст как есть: пароль в имени не скрыт (это не база знаний), перевод строки не пробел
    let env = board("as-is", jobs, vec![file(900156, "пароль: схема.png", bytes(90, 17)), file(900160, "две\nстроки.txt", bytes(5, 3))]);
    env.select(7101);
    assert_eq!(env.names(), ["пароль: схема.png", "две\nстроки.txt"], "{}", env.dump());
}

fn a_card_without_files_has_no_rows(jobs: &Jobs) {
    // PC «у заявки без вложений раздела нет»: после карточки с вложениями — пусто
    let env = board("no-files", jobs, images());
    env.select(7101);
    assert_eq!(env.rows().len(), 6, "{}", env.dump());
    env.select(7102);
    assert!(env.rows().is_empty(), "у заявки без вложений строк нет: {}", env.dump());
}

fn a_card_without_a_number_has_no_rows_and_asks_nothing(jobs: &Jobs) {
    // строка вложения — только у карточки с номером Интрасервиса, хотя бы файлы и лежали в `tickets.json`
    let mut own = card(7120, vec![file(900140, "лежит.png", bytes(10, 1))]);
    own.plain = true;
    let env = Env::open("plain", jobs, Opts { cards: vec![card(7101, images()), own], ..Opts::default() });
    env.select(7101);
    assert_eq!(env.rows().len(), 6, "у карточки с номером строки есть: {}", env.dump());
    env.select(7120);
    assert!(env.rows().is_empty(), "у карточки без номера строк нет: {}", env.dump());
    env.settle(PANEL_PAUSE * 2);
    assert!(env.server.paths().is_empty(), "и ничего не спрашивается: {:?}", env.server.paths());
}

// =====================================================================================================================
// Размеры (PanelCheck 7, 6, «медленный файл»)
// =====================================================================================================================

/// Карточка 7101 из `images()` выбрана; у каждого файла сервер молчит 60 мс (запросы не должны идти разом); два файла пропали.
fn sized_board(tag: &str, jobs: &Jobs) -> (Env, Instant) {
    let env = board(tag, jobs, images());
    env.server.with(|w| w.files.values_mut().for_each(|f| f.delay = Duration::from_millis(60)));
    lost(&env, &[900103, 900106]);
    let at = Instant::now();
    env.select(7101);
    env.until("размеры четырёх существующих файлов", || {
        env.size_of("экран.png") == "2,9 КБ"
            && env.size_of("setup.exe") == "500 Б"
            && env.size_of("отчёт.docx") == "6,8 КБ"
            && env.size_of("смета.xlsx") == "8,8 КБ"
    });
    (env, at)
}

fn sizes_arrive_one_request_per_file(jobs: &Jobs) {
    // PC 118-123: каждому файлу — один запрос, у пропавшего тоже (его размер просто не пришёл)
    let (env, _) = sized_board("sizes", jobs);
    env.until("все шесть файлов спрошены", || env.server.all_file_requests() >= 6);
    let per: Vec<usize> = [900101, 900102, 900103, 900104, 900105, 900106].iter().map(|id| env.server.file_requests(*id, true)).collect();
    assert_eq!(per, [1; 6], "по одному запросу на файл: {}", env.dump());
}

fn the_size_is_asked_with_a_range_and_the_body_is_not_downloaded(jobs: &Jobs) {
    // PC 124 (`RangesServed == 4`): запрос одного байта; скачивания (без Range) нет вовсе
    let (env, _) = sized_board("range", jobs);
    env.until("все шесть файлов спрошены", || env.server.all_file_requests() >= 6);
    assert_eq!(env.server.all_file_requests(), 6, "{}", env.dump());
    for id in [900101, 900102, 900103, 900104, 900105, 900106] {
        assert_eq!(env.server.file_requests(id, false), 0, "файл {id} ради размера не скачивается: {}", env.dump());
    }
}

fn sizes_are_asked_one_at_a_time(jobs: &Jobs) {
    // docs: «по одному»: пока идёт запрос одного файла, второй не начат (сервер держит каждый 60 мс — разом они бы наложились)
    let (env, _) = sized_board("one-by-one", jobs);
    env.until("все шесть файлов спрошены", || {
        env.server.all_file_requests() >= 6 && env.server.finished("/api/taskfile/")
    });
    assert_eq!(env.server.most_files_at_once(), 1, "запросы размеров шли разом: {}", env.dump());
}

fn the_first_request_waits_for_the_pause_of_the_panel(jobs: &Jobs) {
    // PC 220: «после паузы, а не сразу» — бег стрелками по карточкам запросов не шлёт
    let (env, at) = sized_board("pause", jobs);
    let first = env.server.log.lock().unwrap().first().map(|r| r.at).expect("запрос был");
    assert!(
        first.duration_since(at) >= PANEL_PAUSE - Duration::from_millis(50),
        "запрос ушёл через {:?} после выбора",
        first.duration_since(at)
    );
}

fn a_missing_file_has_no_size_and_no_status(jobs: &Jobs) {
    // PC 121-123: у пропавшего размера нет, ошибки в строке нет — её скажет «Открыть»
    let (env, _) = sized_board("missing-size", jobs);
    env.until("пропавшие файлы спрошены", || {
        env.server.file_requests(900103, true) == 1 && env.server.file_requests(900106, true) == 1
    });
    env.settle(Duration::from_millis(100));
    for name in ["акт.pdf", "пропал.pdf"] {
        let r = env.row(name);
        assert!(r.size.is_empty() && r.status.is_empty(), "«{name}»: размер «{}», строка «{}»", r.size, r.status);
    }
}

fn the_panel_does_not_read_the_card_a_second_time_for_the_sizes(jobs: &Jobs) {
    // PC 126: карточку при открытии читаем один раз; её размеры — запросами файлов, не вторым чтением карточки
    let (env, _) = sized_board("one-read", jobs);
    assert_eq!(env.server.count("/api/task/7101"), 1, "карточка прочитана один раз: {}", env.dump());
}

fn coming_back_to_the_card_asks_nothing_again(jobs: &Jobs) {
    // PC 128-132: вернулись — ни карточки, ни размеров заново, и не пришедший (404) не спрашиваем снова; размеры на месте сразу
    let (env, _) = sized_board("again", jobs);
    env.until("пропавший файл спрошен", || env.server.file_requests(900103, true) == 1);
    env.select(7102);
    env.select(7101);
    assert_eq!(env.size_of("экран.png"), "2,9 КБ", "строка жила дальше, размер на месте: {}", env.dump());
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.server.count("/api/task/7101"), 1, "карточка не перечитана: {}", env.dump());
    for id in [900101, 900103, 900104] {
        assert_eq!(env.server.file_requests(id, true), 1, "файл {id} спрошен снова: {}", env.dump());
    }
}

fn a_probe_cut_off_by_another_selection_is_dropped_and_asked_again(jobs: &Jobs) {
    // PC 269-277 («медленный файл») и отличие (в): клиент не умеет оборвать запрос, поэтому ответ, что ещё придёт после ухода на
    // другую карточку, ОТБРАСЫВАЕТСЯ — строка не «спрошена»: откроют снова — спросят снова и размер придёт
    let env = Env::open(
        "slow-probe",
        jobs,
        Opts {
            cards: vec![card(7101, vec![file(900130, "медленный.bin", bytes(50, 10))]), card(7102, vec![])], ..Opts::default()
        },
    );
    let gate = Gate::new();
    env.server.with(|w| w.files.get_mut(&900130).unwrap().probe_hold = Some(gate.clone()));
    env.select(7101);
    env.until("запрос размера дошёл до сервера и ждёт", || gate.arrived());
    env.select(7102);
    gate.open();
    env.until("сервер дописал ответ на запрос размера", || env.server.finished("/api/taskfile/"));
    // у отброшенного ответа признака в окне нет: после признака сервера — запас, чтобы ответ клиента дошёл
    env.settle(Duration::from_millis(300));
    env.select(7101);
    assert_eq!(env.size_of("медленный.bin"), "", "отброшенный ответ размера не записан: {}", env.dump());
    env.until("размер спрошен снова и пришёл", || env.size_of("медленный.bin") == "50 Б");
    assert_eq!(env.server.file_requests(900130, true), 2, "спрошен дважды: {}", env.dump());
}

fn a_renamed_file_is_a_new_row_and_its_size_is_asked_again(jobs: &Jobs) {
    // PC (Dictionary по (заявка, файл)): переименованное — другая строка; здесь ⟳ принёс то же число под новым именем
    let env = board("renamed", jobs, vec![file(900101, "экран.png", bytes(3000, 1))]);
    env.select(7101);
    sized(&env, "экран.png");
    env.server.with(|w| w.cards.get_mut(&7101).unwrap().files[0].1 = Some("новое.png".into()));
    env.app.window.invoke_sync();
    env.until("вложение под новым именем в панели", || env.names() == ["новое.png"]);
    env.until("размер нового имени спрошен заново", || {
        env.server.file_requests(900101, true) == 2 && env.size_of("новое.png") == "2,9 КБ"
    });
}

// =====================================================================================================================
// «Открыть» (PanelCheck 8, 9, 10, 12, ревью 5б)
// =====================================================================================================================

fn open_downloads_into_the_temp_folder_and_opens(jobs: &Jobs) {
    // PC 134-140: скачано побайтно в папку временных (по серверу и заявке) и открыто; строка пуста; временного нет
    let env = board("open", jobs, images());
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    let path = env.cached(7101, 900101, "экран.png");
    assert_eq!(fs::read(&path).unwrap_or_default(), bytes(3000, 1), "файл побайтно: {}", env.dump());
    assert_eq!(env.rec.opened.borrow().as_slice(), std::slice::from_ref(&path), "открыт тот, что в папке временных: {}", env.dump());
    assert!(env.rec.shown.borrow().is_empty(), "в папке ничего не показывали");
    assert_eq!(env.server.file_requests(900101, false), 1, "скачан одним запросом: {}", env.dump());
    assert_eq!(env.status_of("экран.png"), "", "строка пуста");
    assert!(tmp_free(&env), "временного рядом нет: {:?}", env.temps(&env.cache_root));
}

fn a_downloaded_file_in_the_temp_folder_is_read_only(jobs: &Jobs) {
    // PC 142: правка в Word не ляжет поверх присланного
    let env = board("read-only", jobs, images());
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    assert!(Env::read_only(&env.cached(7101, 900101, "экран.png")), "{}", env.dump());
}

fn a_second_open_of_a_downloaded_file_asks_nothing(jobs: &Jobs) {
    // PC 144-145: второй раз — без запроса, открыт тот же путь
    let env = board("open-twice", jobs, images());
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    env.open_file("экран.png");
    opened(&env, 2, "экран.png");
    let path = env.cached(7101, 900101, "экран.png");
    assert_eq!(*env.rec.opened.borrow(), [path.clone(), path], "{}", env.dump());
    assert_eq!(env.server.file_requests(900101, false), 1, "второй раз файл не скачивается: {}", env.dump());
}

fn a_file_left_from_the_previous_run_is_opened_without_a_request(jobs: &Jobs) {
    // PC 146-151: папка временных переживает перезапуск — лежащий файл целый, открыт без запроса
    let env = board("previous-run", jobs, images());
    let earlier = env.cached(7101, 900104, "отчёт.docx");
    fs::create_dir_all(earlier.parent().unwrap()).unwrap();
    fs::write(&earlier, bytes(7000, 4)).unwrap();
    env.select(7101);
    env.open_file("отчёт.docx");
    opened(&env, 1, "отчёт.docx");
    assert_eq!(*env.rec.opened.borrow(), [earlier], "{}", env.dump());
    assert_eq!(env.server.file_requests(900104, false), 0, "запроса файла нет: {}", env.dump());
}

fn a_program_is_downloaded_and_shown_in_its_folder_not_run(jobs: &Jobs) {
    // PC 153-159: setup.exe скачан, не открыт, показан в папке, сказано почему
    let env = board("exe", jobs, images());
    env.select(7101);
    env.open_file("setup.exe");
    opened(&env, 1, "setup.exe");
    let path = env.cached(7101, 900102, "setup.exe");
    assert_eq!(fs::read(&path).unwrap_or_default(), bytes(500, 2), "скачан целиком: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty(), "программа не запускается: {}", env.dump());
    assert_eq!(*env.rec.shown.borrow(), [path], "показана в папке: {}", env.dump());
    assert_eq!(
        env.status_of("setup.exe"),
        "такие файлы Windows запускает — TicketBoard их не открывает: файл показан в папке",
        "сказано почему"
    );
}

fn open_of_a_missing_file_says_not_found_in_one_line_and_leaves_nothing(jobs: &Jobs) {
    // PC 161-165: «не скачалось: файл не найден (HTTP 404)» одной строкой, ни файла, ни временного
    let env = board("404", jobs, images());
    lost(&env, &[900103]);
    env.select(7101);
    env.open_file("акт.pdf");
    env.until("строка «не скачалось»", || env.status_of("акт.pdf").starts_with("не скачалось: "));
    env.until("строка свободна", || !env.busy_of("акт.pdf"));
    let status = env.status_of("акт.pdf");
    assert!(status.starts_with("не скачалось: файл не найден (HTTP 404)") && !status.contains('\n'), "«{status}»");
    assert!(!env.cached(7101, 900103, "акт.pdf").exists(), "файла нет");
    assert!(tmp_free(&env), "временного нет: {:?}", env.temps(&env.cache_root));
    assert!(env.rec.opened.borrow().is_empty() && env.rec.shown.borrow().is_empty(), "ничего не открыто");
    assert_eq!(env.server.file_requests(900103, false), 1, "404 не повторяется");
}

fn once_the_server_is_fixed_the_file_opens_and_the_error_goes(jobs: &Jobs) {
    // PC 166-169: сервер исправился — открывается, строка ошибки ушла
    let env = board("404-fixed", jobs, images());
    lost(&env, &[900103]);
    env.select(7101);
    env.open_file("акт.pdf");
    env.until("строка «не скачалось»", || env.status_of("акт.pdf").starts_with("не скачалось: "));
    env.until("строка свободна", || !env.busy_of("акт.pdf"));
    env.server.with(|w| w.files.get_mut(&900103).unwrap().missing = false);
    env.open_file("акт.pdf");
    opened(&env, 1, "акт.pdf");
    let path = env.cached(7101, 900103, "акт.pdf");
    assert_eq!(env.rec.opened.borrow().as_slice(), std::slice::from_ref(&path), "{}", env.dump());
    assert_eq!(fs::read(&path).unwrap_or_default(), bytes(4000, 3));
    assert_eq!(env.status_of("акт.pdf"), "", "строка ошибки ушла");
}

fn a_program_that_will_not_open_says_why(jobs: &Jobs) {
    // MainViewModel.Attachments.cs 141: «не открылся: {ошибка оболочки}»
    let env = board("open-error", jobs, images());
    *env.rec.open_error.borrow_mut() = Some("нет программы для этого файла".into());
    env.select(7101);
    env.open_file("экран.png");
    env.until("строка «не открылся»", || env.status_of("экран.png") == "не открылся: нет программы для этого файла");
    assert!(env.cached(7101, 900101, "экран.png").exists(), "файл при этом скачан");
}

fn an_ordinary_file_does_not_say_anything_about_marks_off_windows(jobs: &Jobs) {
    // C# 143: «без пометки» — только на Windows (`marks_matter`); здесь оболочка отвечает «не помечен», а строка пуста
    let env = board("marks-off", jobs, images());
    env.rec.marked.set(false);
    env.rec.mark_result.set(false);
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    assert_eq!(env.status_of("экран.png"), "", "{}", env.dump());
}

fn on_windows_a_file_without_the_internet_mark_is_opened_with_a_note(jobs: &Jobs) {
    // C# 143, 173 (только когда пометки значат — `marks_matter`): открыт, но диск пометку не хранит — сказано
    let env =
        Env::open("marks-on", jobs, Opts { cards: vec![card(7101, images()), card(7102, vec![])], marks_matter: true, ..Opts::default() });
    env.rec.marked.set(false);
    env.rec.mark_result.set(false);
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    assert_eq!(env.rec.opened.borrow().len(), 1, "файл всё же открыт: {}", env.dump());
    assert_eq!(env.status_of("экран.png"), "открыт без пометки «из интернета»: этот диск её не хранит");
}

fn on_windows_a_marked_file_opens_without_a_note(jobs: &Jobs) {
    // обратная сторона: пометка на месте — строка пуста; пометка просит адрес заявки как есть и адрес файла
    let env = Env::open(
        "marks-on-ok",
        jobs,
        Opts { cards: vec![card(7101, images()), card(7102, vec![])], marks_matter: true, ..Opts::default() },
    );
    env.select(7101);
    env.open_file("экран.png");
    opened(&env, 1, "экран.png");
    assert_eq!(env.status_of("экран.png"), "", "{}", env.dump());
    let marks = env.rec.marks.borrow();
    let want = ("https://hd/Task/View/7101".to_string(), format!("{}/api/taskfile/900101", env.server.url));
    assert!(!marks.is_empty() && marks.iter().all(|(_, t, f)| (t.clone(), f.clone()) == want), "пометка: {marks:?}; ждали {want:?}");
}

fn two_clicks_while_downloading_make_one_request_and_leaving_the_card_changes_nothing(jobs: &Jobs) {
    // PC 195-212: два щелчка во время скачивания — один запрос; ушли на другую карточку — файл всё равно скачан и открыт
    let env = board("two-clicks", jobs, vec![file(900107, "второй.png", bytes(100, 7))]);
    env.select(7101);
    let gate = Gate::new();
    env.server.with(|w| {
        let f = w.files.get_mut(&900107).unwrap();
        (f.body_hold, f.hold_after) = (Some(gate.clone()), 40);
    });
    env.open_file("второй.png");
    env.until("скачивание дошло до сервера и ждёт", || gate.arrived());
    env.until("строка занята", || env.busy_of("второй.png"));
    env.open_file("второй.png");
    env.select(7102);
    env.settle(Duration::from_millis(200));
    assert_eq!(env.server.file_requests(900107, false), 1, "второй щелчок запроса не дал: {}", env.dump());
    gate.open();
    let path = env.cached(7101, 900107, "второй.png");
    env.until("файл скачан и открыт, хотя карточку покинули", || {
        *env.rec.opened.borrow() == [path.clone()]
    });
    assert_eq!(fs::read(&path).unwrap_or_default(), bytes(100, 7));
    assert_eq!(env.server.file_requests(900107, false), 1, "и всё ещё один запрос");
}

fn a_running_download_survives_leaving_and_coming_back_to_the_card(jobs: &Jobs) {
    // docs/HISTORY «Б1» (3): строки живут за запуск — идущее скачивание в той же строке, ход виден по возвращении
    let env = board("come-back", jobs, vec![file(900107, "второй.png", bytes(100, 7))]);
    env.select(7101);
    sized(&env, "второй.png");
    let gate = Gate::new();
    env.server.with(|w| {
        let f = w.files.get_mut(&900107).unwrap();
        (f.body_hold, f.hold_after) = (Some(gate.clone()), 40);
    });
    env.open_file("второй.png");
    env.until("скачивание дошло до сервера и ждёт", || gate.arrived());
    env.select(7102);
    env.select(7101);
    assert!(env.busy_of("второй.png"), "строка всё ещё занята: {}", env.dump());
    assert_eq!(env.size_of("второй.png"), "100 Б", "размер сохранился: {}", env.dump());
    env.open_file("второй.png");
    gate.open();
    env.until("файл открыт", || env.rec.opened.borrow().len() == 1);
    assert_eq!(env.server.file_requests(900107, false), 1, "щелчок по занятой строке запроса не дал: {}", env.dump());
}

fn the_download_goes_through_a_temp_file_and_shows_its_progress_in_percent(jobs: &Jobs) {
    // PC 278-284 и MainViewModel.Attachments.cs 216: пока файл не пришёл целиком — под своим именем его нет, есть временный;
    // длина известна (проба) — «скачиваю N%»
    let env = board("progress", jobs, vec![file(900107, "второй.png", bytes(100, 7))]);
    env.select(7101);
    sized(&env, "второй.png");
    let gate = Gate::new();
    env.server.with(|w| {
        let f = w.files.get_mut(&900107).unwrap();
        (f.body_hold, f.hold_after) = (Some(gate.clone()), 50);
    });
    env.open_file("второй.png");
    env.until("ход в строке: «скачиваю 50%»", || env.status_of("второй.png") == "скачиваю 50%");
    let path = env.cached(7101, 900107, "второй.png");
    assert!(!path.exists(), "под своим именем файла нет, пока он не пришёл целиком");
    assert_eq!(env.temps(&env.cache_root).len(), 1, "есть временный рядом: {:?}", env.temps(&env.cache_root));
    assert!(env.rec.opened.borrow().is_empty(), "недокачанное не открыто");
    gate.open();
    opened(&env, 1, "второй.png");
    assert!(path.exists() && tmp_free(&env), "докачался — на своём месте, временного нет");
    assert_eq!(env.status_of("второй.png"), "", "итог не затёрт ходом");
}

fn without_a_known_length_the_progress_is_in_bytes(jobs: &Jobs) {
    // C# 216: длина неизвестна — «скачиваю {размер}»; а по скачанному размер узнан (PC 321-322: «2 КБ»)
    let mut big = file(900152, "без длины.bin", bytes(2048, 13));
    big.body.truncate(2048);
    let env = board("no-length", jobs, vec![big]);
    env.server.with(|w| w.files.get_mut(&900152).unwrap().no_length = true);
    env.select(7101);
    let gate = Gate::new();
    env.server.with(|w| {
        let f = w.files.get_mut(&900152).unwrap();
        (f.body_hold, f.hold_after) = (Some(gate.clone()), 1024);
    });
    env.open_file("без длины.bin");
    env.until("ход в строке: «скачиваю 1 КБ»", || env.status_of("без длины.bin") == "скачиваю 1 КБ");
    gate.open();
    opened(&env, 1, "без длины.bin");
    assert_eq!(env.size_of("без длины.bin"), "2 КБ", "размер — по скачанному: {}", env.dump());
}

fn a_server_without_a_length_gives_no_size_to_the_probe(jobs: &Jobs) {
    // PC 299-300: «разное: размеры, кроме ответа без длины» — у файла без длины размера после пробы нет
    let env =
        board("no-length-probe", jobs, vec![file(900152, "без длины.bin", bytes(2048, 13)), file(900154, "чертёж.xyz", bytes(70, 15))]);
    env.server.with(|w| w.files.get_mut(&900152).unwrap().no_length = true);
    env.select(7101);
    sized(&env, "чертёж.xyz");
    assert_eq!(env.server.file_requests(900152, true), 1, "спрошен: {}", env.dump());
    assert_eq!(env.size_of("без длины.bin"), "", "а размера нет: {}", env.dump());
}

fn a_file_held_by_an_antivirus_is_moved_into_place_after_a_retry(jobs: &Jobs) {
    // PC 304-315: подмена занята дважды — повтор, трёх подмен хватило, файл открыт
    let env = board("busy-move", jobs, vec![file(900150, "занят.txt", bytes(30, 11))]);
    env.select(7101);
    BUSY_MOVES.store(2, std::sync::atomic::Ordering::SeqCst);
    env.open_file("занят.txt");
    opened(&env, 1, "занят.txt");
    let moves = MOVES.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(moves, 3, "подмен: {moves}; {}", env.dump());
    assert_eq!(*env.rec.opened.borrow(), [env.cached(7101, 900150, "занят.txt")], "{}", env.dump());
    assert!(tmp_free(&env), "временного нет");
}

fn a_transient_error_is_retried_and_the_file_opens(jobs: &Jobs) {
    // PC 316-320: 503 один раз — повтор: запросов проба + сбой + удача = 3; открыт, строка пуста, временного нет
    let env = board("retry-503", jobs, vec![file(900151, "сбой.txt", bytes(40, 12))]);
    env.server.with(|w| w.files.get_mut(&900151).unwrap().fails = 1);
    env.select(7101);
    sized(&env, "сбой.txt");
    env.open_file("сбой.txt");
    opened(&env, 1, "сбой.txt");
    assert_eq!(env.server.file_requests(900151, true) + env.server.file_requests(900151, false), 3, "запросов: {}", env.dump());
    assert_eq!(env.status_of("сбой.txt"), "", "{}", env.dump());
    assert!(tmp_free(&env), "временного нет");
}

fn the_status_says_it_is_retrying_while_it_waits(jobs: &Jobs) {
    // C# 220: перед паузой — «повторяю: {кратко}», одной строкой; потом итог — пустая строка
    let env = Env::open(
        "retry-status",
        jobs,
        Opts {
            cards: vec![card(7101, vec![file(900151, "сбой.txt", bytes(40, 12))])],
            retry_delays: vec![Duration::from_millis(600); 3],
            ..Opts::default()
        },
    );
    env.server.with(|w| w.files.get_mut(&900151).unwrap().fails = 1);
    env.select(7101);
    env.open_file("сбой.txt");
    env.until("строка «повторяю: …»", || env.status_of("сбой.txt").starts_with("повторяю: "));
    assert!(!env.status_of("сбой.txt").contains('\n'), "одной строкой: «{}»", env.status_of("сбой.txt"));
    opened(&env, 1, "сбой.txt");
    assert_eq!(env.status_of("сбой.txt"), "");
}

fn an_http_500_is_retried_once_and_then_reported(jobs: &Jobs) {
    // KnowledgeExport.cs 751-763: HTTP 500 — не больше одного повтора; потом «не скачалось: …»
    let env = board("retry-500", jobs, vec![file(900151, "сбой.txt", bytes(40, 12))]);
    env.server.with(|w| {
        let f = w.files.get_mut(&900151).unwrap();
        (f.fails, f.fail_code) = (9, 500);
    });
    env.select(7101);
    env.open_file("сбой.txt");
    env.until("итог «не скачалось»", || {
        env.status_of("сбой.txt").starts_with("не скачалось: ") && !env.busy_of("сбой.txt")
    });
    assert_eq!(env.server.file_requests(900151, false), 2, "первая попытка и один повтор: {}", env.dump());
    assert!(tmp_free(&env) && env.rec.opened.borrow().is_empty());
}

fn an_http_503_is_retried_three_times_and_then_reported(jobs: &Jobs) {
    // там же: остальные временные сбои — до трёх повторов (паузы 2, 5, 15 с; здесь короткие)
    let env = board("retry-503-all", jobs, vec![file(900151, "сбой.txt", bytes(40, 12))]);
    env.server.with(|w| w.files.get_mut(&900151).unwrap().fails = 9);
    env.select(7101);
    env.open_file("сбой.txt");
    env.until("итог «не скачалось»", || {
        env.status_of("сбой.txt").starts_with("не скачалось: ") && !env.busy_of("сбой.txt")
    });
    assert_eq!(env.server.file_requests(900151, false), 4, "попытка и три повтора: {}", env.dump());
    assert!(tmp_free(&env) && env.rec.opened.borrow().is_empty());
}

fn a_not_found_is_not_retried(jobs: &Jobs) {
    // 404 — не временный сбой: одна попытка
    let env = board("no-retry-404", jobs, images());
    lost(&env, &[900103]);
    env.select(7101);
    env.open_file("акт.pdf");
    env.until("итог «не скачалось»", || env.status_of("акт.pdf").starts_with("не скачалось: ") && !env.busy_of("акт.pdf"));
    assert_eq!(env.server.file_requests(900103, false), 1, "{}", env.dump());
}

/// Имя из ревью 5б: путь не должен запускаться, и показ в папке — вместо открытия.
#[track_caller]
fn shown_not_opened(env: &Env, name: &str, id: i32) -> std::path::PathBuf {
    env.open_file(name);
    opened(env, 1, name);
    let path = env.cached(7101, id, name);
    assert!(path.exists(), "файл скачан: {}", env.dump());
    assert_eq!(env.rec.shown.borrow().as_slice(), std::slice::from_ref(&path), "показан в папке: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty(), "не открыт: {}", env.dump());
    assert_eq!(env.status_of(name), "такие файлы Windows запускает — TicketBoard их не открывает: файл показан в папке", "сказано почему");
    path
}

fn a_bidi_name_that_poses_as_a_pdf_is_a_program_and_is_not_run(jobs: &Jobs) {
    // PC 323-325
    let env = board("rlo-open", jobs, vec![file(900153, "счёт\u{202E}fdp.exe", bytes(60, 14))]);
    env.select(7101);
    shown_not_opened(&env, "счётfdp.exe", 900153);
}

fn what_windows_calls_dangerous_is_shown_not_opened(jobs: &Jobs) {
    // PC 326-330: AssocIsDangerous («.xyz») — тоже показывается в папке
    let env = board("dangerous", jobs, vec![file(900154, "чертёж.xyz", bytes(70, 15))]);
    *env.rec.dangerous.borrow_mut() = Some(".xyz".into());
    env.select(7101);
    shown_not_opened(&env, "чертёж.xyz", 900154);
}

fn a_shortcut_is_kept_as_url_underscore_shown_not_opened(jobs: &Jobs) {
    // PC 331-334: ярлык Проводник читает, даже показывая; в папке — «.url_», показан, не открыт
    let env = board("url", jobs, vec![file(900155, "отчёт.url", bytes(80, 16))]);
    env.select(7101);
    let path = shown_not_opened(&env, "отчёт.url", 900155);
    assert!(path.to_string_lossy().ends_with("отчёт.url_"), "{}", path.display());
}

fn a_name_cut_to_exe_by_the_path_length_is_not_run_either(jobs: &Jobs) {
    // PC 288-290, 342-345: имя длиннее места в пути: укороченное кончается на «.exe», хотя исходное — нет; решает и имя в папке
    let make = |folder: &std::path::Path| {
        let room = 250usize - folder.to_string_lossy().chars().count() - 1 - "900157".len() - " — ".chars().count();
        file(900157, &format!("{}.exe.{}", "a".repeat(room - 4), "z".repeat(40)), bytes(50, 18))
    };
    let env = Env::open("cut-exe", jobs, Opts { cards: vec![card(7101, vec![])], late_file: Some(Box::new(make)), ..Opts::default() });
    env.select(7101);
    let name = env.names().remove(0);
    let cached = env.cached(7101, 900157, &name);
    assert!(cached.to_string_lossy().ends_with(".exe"), "условие проверки: укороченное имя кончается на .exe: {}", cached.display());
    assert!(!ticketboard::attachments::runs(&name), "условие проверки: исходное имя программой не считается");
    env.open_file(&name);
    opened(&env, 1, &name);
    assert_eq!(*env.rec.shown.borrow(), [cached], "показан в папке: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty(), "не открыт: {}", env.dump());
}

fn a_name_with_a_colon_is_kept_in_the_temp_folder_with_its_ending(jobs: &Jobs) {
    // PC 338-341: «пароль: схема.png» — в папке временных «… пароль схема.png» (не скрыт, окончание цело) и открыт
    let env = board("password-name", jobs, vec![file(900156, "пароль: схема.png", bytes(90, 17))]);
    env.select(7101);
    env.open_file("пароль: схема.png");
    opened(&env, 1, "пароль: схема.png");
    let opened_path = env.rec.opened.borrow()[0].clone();
    assert!(opened_path.to_string_lossy().ends_with("пароль схема.png"), "{}", opened_path.display());
    assert!(env.rec.shown.borrow().is_empty(), "{}", env.dump());
}

fn a_download_that_cannot_be_written_says_so(jobs: &Jobs) {
    // MainViewModel.Attachments.cs 202: ошибка диска — «не записалось: {текст}», строка свободна
    let env = Env::open(
        "cache-blocked",
        jobs,
        Opts { cards: vec![card(7101, images()), card(7102, vec![])], cache_blocked: true, ..Opts::default() },
    );
    env.select(7101);
    env.open_file("экран.png");
    env.until("строка «не записалось»", || {
        env.status_of("экран.png").starts_with("не записалось: ") && !env.busy_of("экран.png")
    });
    assert!(env.rec.opened.borrow().is_empty(), "ничего не открыто: {}", env.dump());
}

// =====================================================================================================================
// Карточка Б1-7: ревью раунда Б1 (паритет и безопасность)
// =====================================================================================================================

/// Заявка, которой на доске нет (её приносят быстрый ввод, поиск или уведомление); у неё на сервере файл b.bin.
const NEW_TICKET: i32 = 710301;

/// На доске 7101 с файлом a.bin; её проба размера дошла до сервера и ждёт (`Release` отпустит её в конце проверки).
fn held_probe_of_a(tag: &str, jobs: &Jobs, account: bool) -> (Env, Release) {
    let o = Opts { cards: vec![card(7101, vec![file(900201, "a.bin", bytes(100, 1))])], sync_account: account, ..Opts::default() };
    let env = Env::open(tag, jobs, o);
    let gate = Gate::new();
    env.server.with(|w| {
        w.files.get_mut(&900201).unwrap().probe_hold = Some(gate.clone());
        let card =
            CardSpec { title: format!("Заявка {NEW_TICKET}"), files: vec![(900301, Some("b.bin".into()))], changed: String::new() };
        w.cards.insert(NEW_TICKET, card);
        w.files.insert(900301, FileSpec { body: bytes(60, 3), fail_code: 503, ..FileSpec::default() });
    });
    env.select(7101);
    env.until("проба размера a.bin дошла до сервера и ждёт", || gate.arrived());
    (env, Release(gate))
}

/// Размер файла новой заявки спрошен и пришёл, хотя ответ на пробу прежней карточки всё ещё держится.
#[track_caller]
fn new_ticket_is_sized_while_a_is_held(env: &Env) {
    env.until("размер b.bin спрошен, хотя ответ на a.bin ещё держится", || {
        env.server.file_requests(900301, true) == 1
    });
    env.until("размер b.bin в панели", || env.size_of("b.bin") == "60 Б");
}

fn a_quick_capture_selection_stops_the_probe_of_the_card_left(jobs: &Jobs) {
    // C#: любой выбор — `SelectedTicket` → `LookupPanel` → `_panelLookup?.Cancel()`; быстрый ввод выбирает новую карточку
    let (env, _release) = held_probe_of_a("probe-capture", jobs, false);
    env.app.show_capture();
    let text = NEW_TICKET.to_string();
    env.app.capture.set_text(text.as_str().into());
    env.app.capture.invoke_edited(text.as_str().into());
    env.app.capture.invoke_accepted();
    assert_ne!(env.app.window.get_selected_key().as_str(), key(7101), "новая карточка выбрана: {}", env.dump());
    new_ticket_is_sized_while_a_is_held(&env);
}

fn a_search_window_add_stops_the_probe_of_the_card_left(jobs: &Jobs) {
    // то же для «+ На доску» окна поиска
    let (env, _release) = held_probe_of_a("probe-finder", jobs, false);
    env.server.with(|w| w.found = vec![(NEW_TICKET, format!("Заявка {NEW_TICKET}"))]);
    env.app.window.invoke_server_search("слово".into());
    env.until("найденная заявка в окне поиска", || env.app.finder.get_rows().row_count() == 1);
    env.app.finder.invoke_add(0);
    assert_ne!(env.app.window.get_selected_key().as_str(), key(7101), "новая карточка выбрана: {}", env.dump());
    new_ticket_is_sized_while_a_is_held(&env);
}

fn a_notification_click_stops_the_probe_of_the_card_left(jobs: &Jobs) {
    // то же для щелчка по уведомлению: показанная им карточка выбрана, проба прежней не нужна
    let (env, _release) = held_probe_of_a("probe-click", jobs, true);
    env.server.with(|w| {
        w.list = vec![(7101, "Заявка 7101".into(), NEW.into()), (NEW_TICKET, format!("Заявка {NEW_TICKET}"), NEW.into())];
    });
    env.sync_pass();
    env.app.notification_clicked();
    assert_ne!(env.app.window.get_selected_key().as_str(), key(7101), "щелчок выбрал карточку из уведомления: {}", env.dump());
    new_ticket_is_sized_while_a_is_held(&env);
}

fn selecting_the_selected_card_again_keeps_the_answer_in_flight(jobs: &Jobs) {
    // C# MainWindow.xaml.cs ~81-85: `IsSelected = true` у выбранной ничего не меняет, `LookupPanel` не зовётся — ответ на запрос
    // размера, что идёт, не отбрасывается, и файл не спрашивается второй раз
    let (env, release) = held_probe_of_a("reselect", jobs, false);
    env.select(7101);
    release.0.open();
    env.until("размер a.bin в панели", || env.size_of("a.bin") == "100 Б");
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.server.file_requests(900201, true), 1, "файл спрошен один раз: {}", env.dump());
    assert_eq!(env.size_of("a.bin"), "100 Б", "{}", env.dump());
}

/// Две карточки: 7101 (файл a.bin) и 7102 (файл b.bin); чтение 7101 держится на сервере и дошло до него.
fn held_read_of_a(tag: &str, jobs: &Jobs) -> (Env, std::sync::Arc<Gate>, Release) {
    let env = Env::open(
        tag,
        jobs,
        Opts {
            cards: vec![card(7101, vec![file(900201, "a.bin", bytes(100, 1))]), card(7102, vec![file(900202, "b.bin", bytes(60, 2))])],
            ..Opts::default()
        },
    );
    let gate = Gate::new();
    env.server.with(|w| {
        w.card_holds.insert(7101, gate.clone());
    });
    (env, gate.clone(), Release(gate))
}

/// Первый запрос размера файла пришёл не раньше паузы панели после `since` (бег стрелками по карточкам запросов не шлёт).
#[track_caller]
fn first_range_waits_for_the_pause(env: &Env, file_id: i32, since: Instant) {
    let path = format!("/api/taskfile/{file_id}");
    let first = env.server.arrival(&path, 0).expect("запрос размера был");
    assert!(
        first.duration_since(since) >= PANEL_PAUSE - Duration::from_millis(50),
        "размер файла {file_id} спрошен через {:?} после выбора, а до паузы панели ({PANEL_PAUSE:?}) запросов нет: {}",
        first.duration_since(since),
        env.dump()
    );
}

fn the_quiet_read_of_a_card_left_does_not_start_the_probe_of_the_selected_one(jobs: &Jobs) {
    // C# MainViewModel.Attachments.cs ~79-82: проба — после паузы и своего тихого чтения карточки (`cts.IsCancellationRequested` —
    // выход); ответ чтения другой карточки пробу выбранной не начинает
    let (env, gate, _release) = held_read_of_a("answer-left", jobs);
    env.select(7101);
    env.until("чтение карточки 7101 дошло до сервера и ждёт", || gate.arrived());
    let at = Instant::now();
    env.select(7102);
    gate.open();
    env.until("размер b.bin в панели", || env.size_of("b.bin") == "60 Б");
    first_range_waits_for_the_pause(&env, 900202, at);
}

fn the_sync_answer_of_a_card_left_does_not_start_the_probe_of_the_selected_one(jobs: &Jobs) {
    // то же для ответа ⟳
    let (env, gate, _release) = held_read_of_a("sync-left", jobs);
    gate.open(); // тихое чтение при выборе не держим: держится только ⟳
    env.select(7101);
    sized(&env, "a.bin");
    let held = Gate::new();
    let _release = Release(held.clone());
    env.server.with(|w| {
        w.card_holds.insert(7101, held.clone());
    });
    env.app.window.invoke_sync();
    env.until("чтение карточки ⟳ дошло до сервера и ждёт", || held.arrived());
    let at = Instant::now();
    env.select(7102);
    held.open();
    env.until("размер b.bin в панели", || env.size_of("b.bin") == "60 Б");
    first_range_waits_for_the_pause(&env, 900202, at);
}

fn a_read_that_began_before_the_selection_changed_back_does_not_start_the_probe(jobs: &Jobs) {
    // C#: выбор сменился — `_panelLookup` отменён, продолжение чтения ничего не начинает; вернулись к той же карточке — пауза
    // отсчитывается от возвращения
    let (env, gate, _release) = held_read_of_a("changed-back", jobs);
    env.select(7101);
    env.until("чтение карточки 7101 дошло до сервера и ждёт", || gate.arrived());
    env.select(7102);
    env.select(7101);
    let at = Instant::now();
    gate.open();
    env.until("размер a.bin в панели", || env.size_of("a.bin") == "100 Б");
    first_range_waits_for_the_pause(&env, 900201, at);
}

fn an_apply_while_the_panel_reads_does_not_start_the_probe(jobs: &Jobs) {
    // C# `LookupPanel`: проба идёт после своего чтения. Сохранили настройки, пока тихое чтение панели ещё идёт, — размеры до
    // ответа чтения не спрашиваются (мутант `delete !` в apply.rs:106 жил: проверки этого не было). На нынешнем коде проверка
    // зелёная — она держит мутанта, не ошибку. Чтение, начатое применением (история), держится на сервере: законной пробы после
    // его ответа ещё нет, а мутантова ушла бы при применении; «не спросили» — после круга до сервера и обратно (`fence`), а не
    // гонки с ответом, после которого проба законна
    let (env, gate, _release) = held_read_of_a("apply-reads", jobs);
    let life = Gate::new();
    let _life = Release(life.clone());
    env.server.with(|w| {
        w.life_holds.insert(7101, life.clone());
        w.lives.insert(
            7101,
            format!(
                r#"{{"TaskLifetimes":[{{"Date":"{COMMENT_AT}","Editor":"Сидоров С.","EditorId":9,"Comments":"Вопрос про применение"}}],"Paginator":{{"Page":1,"PageCount":1}}}}"#
            ),
        );
    });
    env.select(7101);
    env.until("чтение карточки 7101 дошло до сервера и ждёт", || gate.arrived());
    env.apply(|s| s.wip_limit = 9);
    env.until("чтение истории, начатое применением, дошло до сервера и ждёт", || {
        life.arrived()
    });
    env.server.fence();
    assert_eq!(env.server.all_file_requests(), 0, "пока чтение панели не ответило, размеры не спрашиваются: {}", env.dump());
    life.open();
    env.until("переписка, прочитанная применением, в панели", || {
        conversation_text(&env.app.window).contains("Вопрос про применение")
    });
    gate.open();
    env.until("размер a.bin в панели", || env.size_of("a.bin") == "100 Б");
}

fn an_html_file_is_html_by_its_visible_name_when_sized(jobs: &Jobs) {
    // C# MainViewModel.Attachments.cs ~23, 120, 219: `Attachments.IsHtml(a.Name)`, а `Name` — без знаков Cf. «отчёт.html» + LRM
    // с сервера, отданный как text/html, — файл, а не страница входа: размер есть
    let raw = format!("отчёт.html{}", char::from_u32(0x200E).unwrap());
    let env = board("html-size", jobs, vec![file(900160, &raw, bytes(300, 19))]);
    env.server.with(|w| w.files.get_mut(&900160).unwrap().html = true);
    env.select(7101);
    assert_eq!(env.names(), ["отчёт.html"], "имя без знака направления: {}", env.dump());
    env.until("размер html-файла в панели", || env.size_of("отчёт.html") == "300 Б");
}

fn an_html_file_is_html_by_its_visible_name_when_opened(jobs: &Jobs) {
    // там же: «Открыть» качает его как html (не «сервер вернул страницу…»); .html Windows запускает — показан в папке, не открыт
    let raw = format!("отчёт.html{}", char::from_u32(0x200E).unwrap());
    let env = board("html-open", jobs, vec![file(900160, &raw, bytes(300, 19))]);
    env.server.with(|w| w.files.get_mut(&900160).unwrap().html = true);
    env.select(7101);
    env.open_file("отчёт.html");
    opened(&env, 1, "отчёт.html");
    let path = env.cached(7101, 900160, &raw);
    assert!(!env.status_of("отчёт.html").contains("страницу"), "не «страница вместо файла»: {}", env.dump());
    assert_eq!(fs::read(&path).unwrap_or_default(), bytes(300, 19), "скачан целиком: {}", env.dump());
    assert_eq!(*env.rec.shown.borrow(), [path], "показан в папке: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty(), "не запущен: {}", env.dump());
}

fn a_download_whose_move_fails_still_shows_the_downloaded_size(jobs: &Jobs) {
    // C# MainViewModel.Attachments.cs ~223 до ~225: `(Length, Size)` ставятся до `MoveWhenFreeAsync`; подмена не удалась — размер
    // скачанного рядом с «не записалось: …». Сервер без длины: проба размера не дала, он узнан только по скачанному
    let env = board("move-fails", jobs, vec![file(900152, "без длины.bin", bytes(2048, 13))]);
    env.server.with(|w| w.files.get_mut(&900152).unwrap().no_length = true);
    env.select(7101);
    REFUSE_MOVES.store(true, std::sync::atomic::Ordering::SeqCst);
    env.open_file("без длины.bin");
    env.until("итог «не записалось»", || {
        env.status_of("без длины.bin").starts_with("не записалось: ") && !env.busy_of("без длины.bin")
    });
    assert_eq!(env.status_of("без длины.bin"), "не записалось: диск полон", "{}", env.dump());
    assert_eq!(env.size_of("без длины.bin"), "2 КБ", "размер скачанного показан: {}", env.dump());
    assert!(env.rec.opened.borrow().is_empty(), "не открыт: {}", env.dump());
}

/// Лежит с прошлого запуска, только для чтения, без пометки; пометка, когда её ставят, ложится (`is_marked` — true).
fn left_unmarked_from_the_previous_run(tag: &str, jobs: &Jobs) -> (Env, std::path::PathBuf) {
    let o = Opts { cards: vec![card(7101, images()), card(7102, vec![])], marks_matter: true, ..Opts::default() };
    let env = Env::open(tag, jobs, o);
    env.rec.marked.set(false);
    env.rec.mark_sets_marked.set(true);
    let earlier = env.cached(7101, 900104, "отчёт.docx");
    fs::create_dir_all(earlier.parent().unwrap()).unwrap();
    fs::write(&earlier, bytes(7000, 4)).unwrap();
    let mut perms = fs::metadata(&earlier).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&earlier, perms).unwrap();
    env.select(7101);
    (env, earlier)
}

fn a_cached_file_without_the_mark_is_marked_before_it_opens(jobs: &Jobs) {
    // C# DownloadToAsync ~222-225 метит временный до подмены: файла без пометки под настоящим именем не бывает. У Rust пометка
    // ложится позже, и оборванный запуск оставляет непомеченный — «Открыть» его метит сам, до открытия
    let (env, earlier) = left_unmarked_from_the_previous_run("cached-unmarked", jobs);
    env.open_file("отчёт.docx");
    opened(&env, 1, "отчёт.docx");
    let want = ("https://hd/Task/View/7101".to_string(), format!("{}/api/taskfile/900104", env.server.url));
    assert_eq!(*env.rec.marks.borrow(), [(earlier.clone(), want.0, want.1)], "помечен: путь, адрес заявки, адрес файла: {}", env.dump());
    assert_eq!(*env.rec.marks_at_open.borrow(), [1], "пометка легла до открытия: {}", env.dump());
    assert_eq!(env.rec.opened.borrow().as_slice(), std::slice::from_ref(&earlier), "{}", env.dump());
    assert_eq!(env.status_of("отчёт.docx"), "", "«без пометки» не сказано: {}", env.dump());
    assert!(Env::read_only(&earlier), "и снова только для чтения");
    assert_eq!(env.server.file_requests(900104, false), 0, "запроса файла нет: {}", env.dump());
}

fn off_windows_a_cached_file_is_not_marked(jobs: &Jobs) {
    // пометка — только там, где она что-то значит (`marks_matter`, Windows): иначе лежащий файл открывается как есть
    let o = Opts { cards: vec![card(7101, images()), card(7102, vec![])], marks_matter: false, ..Opts::default() };
    let env = Env::open("cached-off-windows", jobs, o);
    env.rec.marked.set(false);
    let earlier = env.cached(7101, 900104, "отчёт.docx");
    fs::create_dir_all(earlier.parent().unwrap()).unwrap();
    fs::write(&earlier, bytes(7000, 4)).unwrap();
    env.select(7101);
    env.open_file("отчёт.docx");
    opened(&env, 1, "отчёт.docx");
    assert!(env.rec.marks.borrow().is_empty(), "не помечен: {}", env.dump());
    assert_eq!(env.status_of("отчёт.docx"), "", "{}", env.dump());
}

fn a_cached_file_that_cannot_be_marked_opens_with_the_note(jobs: &Jobs) {
    // правило строки после пометки прежнее: не легла — открыт, и «без пометки» сказано; но пометку попробовали
    let (env, earlier) = left_unmarked_from_the_previous_run("cached-unmarkable", jobs);
    env.rec.mark_result.set(false);
    env.open_file("отчёт.docx");
    opened(&env, 1, "отчёт.docx");
    assert_eq!(env.rec.marks.borrow().len(), 1, "пометку попробовали: {}", env.dump());
    assert_eq!(*env.rec.opened.borrow(), [earlier], "{}", env.dump());
    assert_eq!(env.status_of("отчёт.docx"), format!("открыт {UNMARKED}"), "{}", env.dump());
}

// =====================================================================================================================
// Карточка Б1-8: пробелы из проверки тестов раунда Б1
// =====================================================================================================================

const NOT_FOUND_JSON: &str = r#"{"Message":"file not found"}"#;
const UNAVAILABLE_JSON: &str = r#"{"Message":"Service Unavailable"}"#;

fn a_two_line_not_found_is_one_line_in_the_row(jobs: &Jobs) {
    // PanelCheck ~163-164 и BoardServer.cs ~338: сервер отвечает 404 с `{"Message":"file not found"}` — ошибка клиента из двух
    // строк, в строке панели — одна: фраза и первая строка ответа через « — » (`Brief`)
    let env = board("brief-404", jobs, images());
    lost(&env, &[900103]);
    env.select(7101);
    env.open_file("акт.pdf");
    env.until("итог «не скачалось»", || {
        env.status_of("акт.pдf".replace('д', "d").as_str()).starts_with("не скачалось: ") && !env.busy_of("акт.pdf")
    });
    assert_eq!(env.status_of("акт.pdf"), format!("не скачалось: файл не найден (HTTP 404) — {NOT_FOUND_JSON}"), "{}", env.dump());
}

fn the_final_failure_after_the_retries_is_one_line_with_the_servers_words(jobs: &Jobs) {
    // BoardServer.cs ~274: 503 с `{"Message":"Service Unavailable"}`; три повтора, итог — одной строкой
    let env = board("brief-503", jobs, vec![file(900151, "сбой.txt", bytes(40, 12))]);
    env.server.with(|w| w.files.get_mut(&900151).unwrap().fails = 9);
    env.select(7101);
    env.open_file("сбой.txt");
    env.until("итог «не скачалось»", || {
        env.status_of("сбой.txt").starts_with("не скачалось: ") && !env.busy_of("сбой.txt")
    });
    assert_eq!(env.status_of("сбой.txt"), format!("не скачалось: ошибка сервера (HTTP 503) — {UNAVAILABLE_JSON}"), "{}", env.dump());
}

fn the_retry_note_is_one_line_with_the_servers_words(jobs: &Jobs) {
    // C# 220: «повторяю: {Brief}» — фраза с кодом и первая строка ответа сервера, одной строкой
    let env = Env::open(
        "brief-retry",
        jobs,
        Opts {
            cards: vec![card(7101, vec![file(900151, "сбой.txt", bytes(40, 12))])],
            retry_delays: vec![Duration::from_millis(600); 3],
            ..Opts::default()
        },
    );
    env.server.with(|w| w.files.get_mut(&900151).unwrap().fails = 1);
    env.select(7101);
    env.open_file("сбой.txt");
    env.until("строка «повторяю: …»", || env.status_of("сбой.txt").starts_with("повторяю: "));
    assert_eq!(env.status_of("сбой.txt"), format!("повторяю: ошибка сервера (HTTP 503) — {UNAVAILABLE_JSON}"), "{}", env.dump());
    opened(&env, 1, "сбой.txt");
}

fn a_reselect_while_the_probe_is_held_asks_no_second_time(jobs: &Jobs) {
    // C# MainWindow.xaml.cs ~81-85: тот же выбор ничего не запускает. Ответ на пробу a.bin держится на сервере, выбор повторён,
    // прошла двойная пауза панели — второго запроса размера нет (одна цепочка проб на строку); отпустили — размер и всё
    let (env, release) = held_probe_of_a("probe-held-reselect", jobs, false);
    env.select(7101);
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.server.file_requests(900201, true), 1, "пока ответ держится, второго запроса размера нет: {}", env.dump());
    release.0.open();
    env.until("размер a.bin в панели", || env.size_of("a.bin") == "100 Б");
    env.settle(PANEL_PAUSE);
    assert_eq!(env.server.file_requests(900201, true), 1, "и после ответа файл спрошен один раз: {}", env.dump());
}

fn a_sync_while_the_probe_is_held_asks_no_second_time(jobs: &Jobs) {
    // то же с ⟳: его ответ при идущей пробе (`probing`) новую не начинает
    let (env, release) = held_probe_of_a("probe-held-sync", jobs, false);
    env.app.window.invoke_sync();
    assert!(env.app.window.get_syncing(), "«обновляю…» пошло");
    env.until("ответ ⟳ лёг в панель: «обновляю…» кончилось", || !env.app.window.get_syncing());
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.server.file_requests(900201, true), 1, "пока ответ держится, второго запроса размера нет: {}", env.dump());
    release.0.open();
    env.until("размер a.bin в панели", || env.size_of("a.bin") == "100 Б");
    env.settle(PANEL_PAUSE);
    assert_eq!(env.server.file_requests(900201, true), 1, "и после ответа файл спрошен один раз: {}", env.dump());
}

fn a_reselect_while_the_quiet_read_is_held_reads_nothing_again(jobs: &Jobs) {
    // C# MainWindow.xaml.cs ~81-85: `IsSelected = true` у выбранной ничего не поднимает — `LookupPanel` не зовётся. Тихое чтение
    // карточки держится на сервере; выбор повторён и прошла двойная пауза — ни второго `/api/task`, ни `/api/tasklifetime`
    let (env, gate, _release) = held_read_of_a("reselect-read", jobs);
    env.select(7101);
    env.until("чтение карточки 7101 дошло до сервера и ждёт", || gate.arrived());
    env.select(7101);
    env.settle(PANEL_PAUSE * 2);
    assert_eq!(env.server.count("/api/task/7101"), 1, "карточка не читается второй раз: {}", env.dump());
    assert_eq!(env.server.count("/api/tasklifetime"), 0, "история не читается, пока первое чтение идёт: {}", env.dump());
    gate.open();
    env.until("размер a.bin в панели", || env.size_of("a.bin") == "100 Б");
    assert_eq!(env.server.count("/api/task/7101"), 1, "{}", env.dump());
    assert_eq!(env.server.count("/api/tasklifetime"), 1, "историю читало одно чтение: {}", env.dump());
}

fn f5_that_changes_no_files_does_not_start_the_probe_before_the_pause(jobs: &Jobs) {
    // C# MainViewModel.cs ~414-419: размеры без паузы — только когда у открытой карточки сменились вложения; иначе единственный
    // путь — выбор: пауза, потом проба. Тихое чтение ушедшей A держится, выбрали B, F5 ответил, файлы B те же — запрос размера
    // файла B не раньше паузы панели
    let (env, gate, _release) = held_read_of_a("f5-same-files", jobs);
    env.select(7101);
    env.until("чтение карточки 7101 дошло до сервера и ждёт", || gate.arrived());
    let at = Instant::now();
    env.select(7102);
    env.app.window.invoke_refresh_all();
    env.until("размер b.bin в панели", || env.size_of("b.bin") == "60 Б");
    assert_eq!(env.server.count("/api/task/7102"), 1, "F5 прочитал карточку B, и тихое чтение её не повторяет: {}", env.dump());
    first_range_waits_for_the_pause(&env, 900202, at);
}

// =====================================================================================================================

#[test]
fn the_panel_shows_attachments_and_opens_them_like_the_csharp_app() {
    let (_windows, jobs) = common::window::install();
    type Check = fn(&Jobs);
    let sections: &[(&str, Check)] = &[
        ("5. строки — из карточки, по порядку, без запроса", rows_come_from_the_card_in_order_without_a_request),
        ("5. файл без имени — «файл №…»", a_nameless_file_is_called_by_its_number),
        ("5. имя без знаков направления", a_name_has_no_direction_marks_so_it_cannot_pose_as_another_one),
        ("5. имя как есть: без маски и в несколько строк", a_name_is_shown_as_it_is_not_masked_and_not_one_lined),
        ("5. нет вложений — нет строк", a_card_without_files_has_no_rows),
        ("5. карточка без номера — нет строк и запросов", a_card_without_a_number_has_no_rows_and_asks_nothing),
        ("7. размеры — по запросу на файл", sizes_arrive_one_request_per_file),
        ("7. размер — запросом Range, тело не скачивается", the_size_is_asked_with_a_range_and_the_body_is_not_downloaded),
        ("7. размеры — по одному", sizes_are_asked_one_at_a_time),
        ("7. запрос — после паузы панели", the_first_request_waits_for_the_pause_of_the_panel),
        ("7. у пропавшего размера и строки нет", a_missing_file_has_no_size_and_no_status),
        ("6. карточка читается один раз", the_panel_does_not_read_the_card_a_second_time_for_the_sizes),
        ("6. вернулись — ничего заново", coming_back_to_the_card_asks_nothing_again),
        ("7. прерванная проба — ответ отброшен, спрошена снова", a_probe_cut_off_by_another_selection_is_dropped_and_asked_again),
        ("5. переименованное — другая строка", a_renamed_file_is_a_new_row_and_its_size_is_asked_again),
        ("8. «Открыть»: скачано и открыто", open_downloads_into_the_temp_folder_and_opens),
        ("8. скачанное — только для чтения", a_downloaded_file_in_the_temp_folder_is_read_only),
        ("8. второй раз — без запроса", a_second_open_of_a_downloaded_file_asks_nothing),
        ("8. лежит с прошлого запуска — без запроса", a_file_left_from_the_previous_run_is_opened_without_a_request),
        ("9. программа — в папке, не запущена", a_program_is_downloaded_and_shown_in_its_folder_not_run),
        ("10. 404 — одной строкой, ничего не осталось", open_of_a_missing_file_says_not_found_in_one_line_and_leaves_nothing),
        ("10. сервер исправился — открывается", once_the_server_is_fixed_the_file_opens_and_the_error_goes),
        ("8. не открылся — причина в строке", a_program_that_will_not_open_says_why),
        ("8. без Windows «без пометки» не говорится", an_ordinary_file_does_not_say_anything_about_marks_off_windows),
        ("8. Windows: без пометки — сказано", on_windows_a_file_without_the_internet_mark_is_opened_with_a_note),
        ("8. Windows: с пометкой — молча; её адреса", on_windows_a_marked_file_opens_without_a_note),
        (
            "12. два щелчка — один запрос; ушли — скачано",
            two_clicks_while_downloading_make_one_request_and_leaving_the_card_changes_nothing,
        ),
        ("12. скачивание живёт, пока ушли и вернулись", a_running_download_survives_leaving_and_coming_back_to_the_card),
        ("«медленный файл»: временный и ход в процентах", the_download_goes_through_a_temp_file_and_shows_its_progress_in_percent),
        ("ход без длины — в байтах; размер по скачанному", without_a_known_length_the_progress_is_in_bytes),
        ("ответ без длины — размера у пробы нет", a_server_without_a_length_gives_no_size_to_the_probe),
        ("5б. занятая подмена — повтор", a_file_held_by_an_antivirus_is_moved_into_place_after_a_retry),
        ("5б. 503 — повтор, открыт", a_transient_error_is_retried_and_the_file_opens),
        ("5б. «повторяю: …» в строке", the_status_says_it_is_retrying_while_it_waits),
        ("5б. 500 — один повтор", an_http_500_is_retried_once_and_then_reported),
        ("5б. 503 — три повтора", an_http_503_is_retried_three_times_and_then_reported),
        ("5б. 404 не повторяется", a_not_found_is_not_retried),
        ("5б. RLO в имени — программа", a_bidi_name_that_poses_as_a_pdf_is_a_program_and_is_not_run),
        ("5б. AssocIsDangerous", what_windows_calls_dangerous_is_shown_not_opened),
        ("5б. .url → .url_", a_shortcut_is_kept_as_url_underscore_shown_not_opened),
        ("5б. укороченное до .exe", a_name_cut_to_exe_by_the_path_length_is_not_run_either),
        ("5б. «пароль: схема.png»", a_name_with_a_colon_is_kept_in_the_temp_folder_with_its_ending),
        ("5б. диск не записал — «не записалось»", a_download_that_cannot_be_written_says_so),
        ("Б1-7 (2). быстрый ввод останавливает пробу", a_quick_capture_selection_stops_the_probe_of_the_card_left),
        ("Б1-7 (2). «+ На доску» поиска останавливает пробу", a_search_window_add_stops_the_probe_of_the_card_left),
        ("Б1-7 (2). щелчок по уведомлению останавливает пробу", a_notification_click_stops_the_probe_of_the_card_left),
        ("Б1-7 (3). тот же выбор не отбрасывает ответ", selecting_the_selected_card_again_keeps_the_answer_in_flight),
        ("Б1-7 (4). тихое чтение ушедшей карточки", the_quiet_read_of_a_card_left_does_not_start_the_probe_of_the_selected_one),
        ("Б1-7 (4). ⟳ ушедшей карточки", the_sync_answer_of_a_card_left_does_not_start_the_probe_of_the_selected_one),
        ("Б1-7 (4). вернулись к карточке — пауза заново", a_read_that_began_before_the_selection_changed_back_does_not_start_the_probe),
        ("Б1-7 (4). применили настройки при чтении панели", an_apply_while_the_panel_reads_does_not_start_the_probe),
        ("Б1-7 (5). html по видимому имени: размер", an_html_file_is_html_by_its_visible_name_when_sized),
        ("Б1-7 (5). html по видимому имени: «Открыть»", an_html_file_is_html_by_its_visible_name_when_opened),
        ("Б1-7 (6б). подмена не удалась — размер показан", a_download_whose_move_fails_still_shows_the_downloaded_size),
        ("Б1-7 (7). лежащий без пометки метится до открытия", a_cached_file_without_the_mark_is_marked_before_it_opens),
        ("Б1-7 (7). не легла пометка — открыт с оговоркой", a_cached_file_that_cannot_be_marked_opens_with_the_note),
        ("Б1-7 (7). не Windows — лежащий не метится", off_windows_a_cached_file_is_not_marked),
        ("Б1-8 (1). 404: одна строка со словами сервера", a_two_line_not_found_is_one_line_in_the_row),
        ("Б1-8 (1). итог после повторов: одна строка", the_final_failure_after_the_retries_is_one_line_with_the_servers_words),
        ("Б1-8 (1). «повторяю: …» одной строкой со словами сервера", the_retry_note_is_one_line_with_the_servers_words),
        ("Б1-8 (2а). повторный выбор при held-пробе", a_reselect_while_the_probe_is_held_asks_no_second_time),
        ("Б1-8 (2б). ⟳ при held-пробе", a_sync_while_the_probe_is_held_asks_no_second_time),
        ("Б1-8 (2в). повторный выбор при held-чтении", a_reselect_while_the_quiet_read_is_held_reads_nothing_again),
        ("Б1-8 (3а). F5 без новых файлов — проба после паузы", f5_that_changes_no_files_does_not_start_the_probe_before_the_pause),
    ];
    let mut failed = Vec::new();
    for (what, check) in sections {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&jobs))).is_err() {
            failed.push(*what);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
