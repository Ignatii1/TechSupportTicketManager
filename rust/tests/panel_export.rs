//! «В базу знаний» в панели (карточка Б2-3): заявка — в базу сейчас, тем же движком, что окно поиска, но не вставая в очередь.
//! Сценарии — `CardCheck.cs` раздел 9б (~518-650: файл, второе нажатие, вложения, ошибки карточки, истории и «кто я», чужая
//! выгрузка, смена карточки и папки, заметки выгрузки, папку не создать) и ~660-666 (без API); `MainViewModel.Ask.cs`
//! `ExportToBase`, `ExportOneAsync`. Тексты — из C#, не из Rust (в том числе «занято» — буквально, не `export::run::BUSY`).
//! Платформа Slint ставится один раз на процесс: проверка одна, сценарии — каждый со своим окном и сервером, под `catch_unwind`.
//! Ждём признака самого следствия (строка под ⟳, файл, запрос на сервере); «ничего не произошло» — по состоянию и по запросам.

mod common;

use common::base::*;
use common::window::Jobs;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering::SeqCst;
use ticketboard::settings::read_settings;

type Scenario = (&'static str, fn(&Jobs));

/// `KnowledgeExport.Busy` — буквально, как у C#.
const BUSY: &str = "сейчас пишет другая выгрузка (окно «Поиск заявок» или автовыгрузка) — нажмите, когда она закончится";
const NO_NUMBER: &str = "у заявки нет номера";
const OK: &str = "в базе знаний: tickets/2026-09/70114 — Нет доступа к 1С.md";
const FRESH: &str = "в базе знаний уже свежая: tickets/2026-09/70114 — Нет доступа к 1С.md";

/// Настройки, как их сохраняет окно «Настройки»: изменить, записать, применить.
fn apply(e: &Env, change: impl FnOnce(&mut ticketboard::settings::Settings)) {
    let mut s = read_settings(&e.dir).0;
    change(&mut s);
    s.clone().save(&e.dir).unwrap();
    e.app.apply_settings(s);
}

// ---------- сценарии ----------

fn the_ticket_goes_to_the_base_with_the_engine(jobs: &Jobs) {
    // C# 9б: файл заявки — в своём месяце, с ролью и перепиской, без телефона; прежний наш файл под старым именем убран, заметка
    // пользователя с номером цела; карточка — дважды (строка для файла и движок), история — один раз
    let e = open("export-file", jobs, true, true);
    e.open_card(70114);
    let month = e.base().join("tickets").join("2026-09");
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join("70114 — мои заметки.md"), "Мои мысли о заявке\n").unwrap();
    fs::write(month.join("70114 — Нет доступа.md"), "---\nsource: intraservice\n---\n").unwrap();
    let (cards, lives) = (e.count("/api/task/70114"), e.count("/api/tasklifetime?taskid=70114"));
    let message = e.export();
    let text = e.own_text();
    assert!(
        text.contains("\nmy_role: \"исполнитель\"\n") && text.contains(COMMENT) && !text.contains(PHONE),
        "файл заявки: {message}\n{text}"
    );
    assert_eq!(message, OK, "строка — путь в базе");
    assert!(!month.join("70114 — Нет доступа.md").exists(), "прежний наш файл под старым именем убран");
    assert!(month.join("70114 — мои заметки.md").exists(), "заметка пользователя цела");
    assert_eq!(
        (e.count("/api/task/70114") - cards, e.count("/api/tasklifetime?taskid=70114") - lives),
        (2, 1),
        "карточка — дважды, история — один раз: {:?}",
        e.seen.lock().unwrap()
    );
    assert!(!e.app.window.get_exporting_to_base(), "кнопка снова доступна");
}

fn the_second_press_finds_the_file_fresh(jobs: &Jobs) {
    // C# 9б: второе нажатие — файл верен: «уже свежая», история не читалась, карточка — один раз; «Спросить» после — к этому файлу
    let e = open("export-again", jobs, true, true);
    e.open_card(70114);
    assert_eq!(e.export(), OK);
    e.fresh(70114);
    let (cards, lives) = (e.count("/api/task/70114"), e.count("/api/tasklifetime?taskid=70114"));
    let message = e.export();
    assert_eq!(message, FRESH);
    assert_eq!(
        (e.count("/api/task/70114") - cards, e.count("/api/tasklifetime?taskid=70114") - lives),
        (1, 0),
        "история не читалась, карточка — один раз"
    );
    e.fresh(70114);
    e.ask();
    assert!(e.last().contains(&format!("\nВ базе знаний: {FILE}\n")), "«Спросить базу знаний» после — к этому файлу: {}", e.last());
}

fn an_attachment_of_my_ticket_is_downloaded_and_the_notes_come_below(jobs: &Jobs) {
    // C# 9б: вложение моей заявки — в files/; что ещё сказала выгрузка, — строкой ниже, объём всей папки вложений не считается;
    // вложение не скачалось — ошибка заявки и итог выгрузки строками ниже, а «Спросить» файл не называет устаревшим
    let e = open("export-files", jobs, true, true);
    e.world.files.lock().unwrap().push((9711, "скрин.png".into(), vec![7, 1], false));
    e.open_card(70114);
    // C# CardCheck ~547: с вложением строка — путь и ниже «Вложения: скачано 1…» (`StartsWith`), не ровно путь
    let first = e.export();
    assert!(first.starts_with(&format!("{OK}\n")), "строка — путь, заметки ниже: {first}");
    e.fresh(70114);
    // у заявки на сервере новое вложение — и заявка изменилась (`Changed` растёт), иначе движок сочтёт файл верным
    e.world.files.lock().unwrap().push((9712, "лог.txt".into(), vec![1], true));
    *e.world.changed.lock().unwrap() = "2026-09-22T08:00:00+03:00".to_string();
    let saved = e.base().join("files").join("2026-09").join("70114").join("9711 — скрин.png");
    assert!(saved.exists(), "вложение моей заявки — скачано в files/: {:?}", common::base::files_under(&e.base()));
    let with_note = e.export();
    assert!(
        with_note.starts_with("не скачалось вложение") && with_note.contains("\nВложения: ") && with_note.contains("не скачались 1"),
        "вложение не скачалось — ошибка заявки и итог выгрузки строками ниже: {with_note}"
    );
    e.fresh(70114);
    e.ask();
    assert!(
        e.last().contains(&format!("\nВ базе знаний: {FILE}\n")),
        "«Спросить»: файл без версии, но заявка после него не менялась — не «старше»: {}",
        e.last()
    );
}

fn the_summary_of_attachments_does_not_count_the_whole_folder(jobs: &Jobs) {
    // C#: объём всей папки вложений не считается — обход всей базы ради одной заявки
    let e = open("export-files-note", jobs, true, true);
    e.world.files.lock().unwrap().push((9711, "скрин.png".into(), vec![7, 1], false));
    e.open_card(70114);
    let message = e.export();
    assert!(
        message.starts_with(&format!("{OK}\nВложения: скачано 1")) && !message.contains("Вложения в базе"),
        "строка ниже — что скачано, без объёма папки: {message}"
    );
}

fn a_card_without_a_number_and_without_the_api_and_a_read_only_board(jobs: &Jobs) {
    // C# 9б и ~660: без номера, без API — так и сказано; доска только для чтения (файлы пишет только владелец) — отказом; запросов нет
    let e = open("export-refusals", jobs, true, true);
    e.select_plain();
    assert_eq!((e.export(), e.count("/api/")), (NO_NUMBER.to_string(), 0), "у карточки без номера");
    let offline = open("export-no-api", jobs, true, false);
    offline.select(70114);
    assert_eq!((offline.export(), offline.count("/api/")), (NO_API.to_string(), 0), "без API");
    let read_only = open("export-read-only", jobs, false, true);
    read_only.select(70114);
    let message = read_only.export();
    assert!(message.starts_with("Доска только для чтения: выгрузка в файлы"), "доска только для чтения: {message}");
    assert_eq!(read_only.count("/api/"), 0, "ни одного запроса");
    assert!(!read_only.base().exists(), "ни файла, ни папки базы");
}

fn a_card_that_does_not_read_leaves_the_file(jobs: &Jobs) {
    // C# 9б: карточка не читается — ошибка сервера в строке, файл не тронут
    let e = open("export-card-error", jobs, true, true);
    e.open_card(70114);
    e.export();
    let written = e.own_text();
    e.fresh(70114);
    e.world.card_fails.store(true, SeqCst);
    let message = e.export();
    assert!(message.contains("HTTP 500"), "ошибка сервера: {message}");
    assert_eq!(e.own_text(), written, "файл не тронут");
}

fn a_history_that_does_not_read_leaves_the_file_and_the_ask_says_it_is_older(jobs: &Jobs) {
    // C# 9б: заявка изменилась, а переписка не читается — ошибка в строке, файл не тронут; «Спросить»: файл старше заявки
    let e = open("export-life-error", jobs, true, true);
    e.open_card(70114);
    e.export();
    let written = e.own_text();
    e.fresh(70114);
    *e.world.comment.lock().unwrap() = "Без доступа к переписке".to_string();
    *e.world.changed.lock().unwrap() = "2026-09-21T09:00:00+03:00".to_string();
    e.world.life_fails.store(true, SeqCst);
    let message = e.export();
    e.world.life_fails.store(false, SeqCst);
    assert!(message.contains("HTTP 500"), "ошибка движка в строке: {message}");
    assert_eq!(e.own_text(), written, "файл не тронут");
    e.fresh(70114);
    e.ask();
    assert!(
        e.last().contains(&format!("\nВ базе знаний: {FILE} — выгружена до последних изменений, свежий текст — ниже.\n")),
        "файл есть, но старше заявки — так и сказано агенту: {}",
        e.last()
    );
}

fn who_am_i_unknown_exports_nothing(jobs: &Jobs) {
    // C# 9б: «кто я» не узнать — не выгружаем: файл без роли считался бы верным
    let e = open("export-no-me", jobs, true, true);
    e.world.me_down.store(true, SeqCst);
    e.open_card(70114);
    let message = e.export();
    assert!(message.contains("HTTP 503"), "ошибка сервера: {message}");
    assert!(
        files_under(&e.base()).iter().all(|f| !f.to_string_lossy().ends_with(".md")),
        "ни одного файла заявки: {:?}",
        files_under(&e.base())
    );
}

fn who_am_i_is_asked_once_until_the_settings_change(jobs: &Jobs) {
    // C# `MeAsync`: «кто я» — раз за запуск, на доске; сохранили настройки (`ApplySettings`) — заново
    let e = open("export-me-once", jobs, true, true);
    e.open_card(70114);
    e.export();
    e.fresh(70114);
    e.export();
    e.fresh(70114);
    e.ask();
    assert_eq!(e.count("/api/user"), 1, "«кто я» спрошен один раз на три нажатия");
    apply(&e, |_| {});
    e.open_card(70114);
    e.fresh(70114);
    e.export();
    assert_eq!(e.count("/api/user"), 2, "после настроек — заново");
}

fn another_export_that_writes_is_said_at_once(jobs: &Jobs) {
    // C# 9б: пишет другая выгрузка — в очередь не встаёт, сказано сразу, запросов нет, файл не тронут; освободилась — выгрузила
    let e = open("export-busy", jobs, true, true);
    e.open_card(70114);
    let mut other = e.hold_the_turn();
    let before = e.count("/api/");
    let message = e.export();
    assert_eq!(message, BUSY);
    assert_eq!(e.count("/api/"), before, "ни одного запроса: {:?}", e.seen.lock().unwrap());
    assert_eq!(e.own_text(), "нет файла", "файл не тронут");
    assert!(!e.app.window.get_exporting_to_base(), "кнопка снова доступна");
    other.release();
    e.fresh(70114);
    assert_eq!(e.export(), OK, "освободилась — выгрузила");
}

fn the_turn_taken_while_the_card_is_read_is_busy_too(jobs: &Jobs) {
    // C# 9б: заняли, пока читалась карточка (очередь была свободна, когда нажали): выгрузка и тогда не встаёт в очередь
    let e = open("export-taken", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_export_to_base();
    e.wait("карточка выгрузки дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    let mut other = e.hold_the_turn();
    e.release_cards();
    let message = e.outcome();
    assert_eq!(message, BUSY);
    assert_eq!(e.own_text(), "нет файла", "файл не записан");
    other.release();
}

fn the_folder_is_the_one_at_the_click(jobs: &Jobs) {
    // C# 9б: сменили папку базы, пока шла выгрузка, — заявка туда, куда просили: папка — на миг нажатия
    let e = open("export-folder", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_export_to_base();
    e.wait("карточка выгрузки дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    let elsewhere = e.dir.join("другая база");
    apply(&e, |s| s.knowledge_dir = elsewhere.display().to_string());
    e.release_cards();
    let message = e.outcome();
    assert_eq!(message, OK, "итог");
    assert!(e.own().exists(), "заявка — в той папке, что была при нажатии");
    assert!(!elsewhere.exists(), "в новую — ничего: {:?}", files_under(&elsewhere));
}

fn the_button_is_disabled_while_it_runs_and_another_card_keeps_its_line(jobs: &Jobs) {
    // C#: AsyncRelayCommand — кнопка недоступна, пока идёт её команда; выбрали другую карточку, пока шла выгрузка, — её строка не
    // затёрта итогом чужой выгрузки
    let e = open("export-disabled", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_export_to_base();
    e.wait("карточка выгрузки дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    assert!(e.app.window.get_exporting_to_base(), "кнопка недоступна, пока идёт выгрузка");
    assert!(!e.app.window.get_asking_base(), "«Спросить базу знаний» — своя команда, не занята");
    assert_eq!(e.message(), EXPORTING, "ход — строкой под ⟳");
    e.select(70115);
    e.release_cards();
    e.wait("файл заявки записан", || e.own().exists());
    e.wait("кнопка снова доступна — команда кончила", || !e.app.window.get_exporting_to_base());
    assert_eq!(e.message(), "", "у выбранной теперь карточки чужой строки нет");
}

fn notes_of_the_export_come_below_the_result(jobs: &Jobs) {
    // C# 9б: что выгрузка сказала о папке (.gitignore не дописать в репозитории) — тоже строкой ниже
    let e = open("export-notes", jobs, true, true);
    e.open_card(70114);
    e.export();
    fs::create_dir_all(e.base().join(".git")).unwrap();
    fs::create_dir_all(e.base().join(".gitignore")).unwrap(); // на месте .gitignore — папка
    e.fresh(70114);
    let message = e.export();
    assert!(
        message.starts_with("в базе знаний уже свежая: tickets/2026-09/70114")
            && message.contains("\nПапка — в git-репозитории")
            && message.contains("допишите строку *.tmp"),
        "примечание о папке — строкой ниже итога: {message}"
    );
}

fn a_folder_that_cannot_be_made_is_a_line_not_a_crash(jobs: &Jobs) {
    // C# 9б: папку базы не создать (на её месте файл) — «не выгружена: …», без исключения; кнопка снова доступна
    let e = open("export-blocked", jobs, true, true);
    let blocker = e.dir.join("blocker.txt");
    fs::write(&blocker, "").unwrap();
    apply(&e, |s| s.knowledge_dir = blocker.join("kb").display().to_string());
    e.open_card(70114);
    let message = e.export();
    assert!(message.starts_with("не выгружена: "), "{message}");
    assert!(!e.app.window.get_exporting_to_base(), "кнопка снова доступна");
}

/// Строки `errors.log` без метки времени (`[гггг-мм-дд чч:мм:сс] текст`, между записями — пустая строка).
fn journal(e: &Env) -> Vec<String> {
    let text = fs::read_to_string(e.dir.join("errors.log")).unwrap_or_default();
    text.split("\n\n").filter(|b| !b.trim().is_empty()).map(|b| b.split_once("] ").map_or(b, |(_, t)| t).to_string()).collect()
}

fn a_folder_that_cannot_be_made_is_logged(jobs: &Jobs) {
    // C# `ExportToBase`: `Log?.Invoke($"«В базу знаний» #{n}: {ex}")` — в строке под ⟳ только «не выгружена: …», подробности — в журнал
    // (CardCheck ~641-650)
    let e = open("export-blocked-log", jobs, true, true);
    let blocker = e.dir.join("blocker.txt");
    fs::write(&blocker, "").unwrap();
    apply(&e, |s| s.knowledge_dir = blocker.join("kb").display().to_string());
    e.open_card(70114);
    let message = e.export();
    assert!(message.starts_with("не выгружена: "), "{message}");
    let lines = journal(&e);
    assert!(lines.iter().any(|l| l.starts_with("«В базу знаний» #70114: ")), "в errors.log нет строки про заявку: {lines:?}");
}

fn the_log_line_has_the_number_taken_at_the_click_when_the_card_is_gone(jobs: &Jobs) {
    // C# `ExportToBase`: `#{n}` — номер, снятый до начала (`t.IntraserviceId`), строка в журнале и тогда, когда карточку с доски уже
    // убрали, пока шла выгрузка
    let e = open("export-blocked-gone", jobs, true, true);
    let blocker = e.dir.join("blocker.txt");
    fs::write(&blocker, "").unwrap();
    apply(&e, |s| s.knowledge_dir = blocker.join("kb").display().to_string());
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_export_to_base();
    e.wait("карточка выгрузки дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    e.app.window.invoke_delete_card();
    e.app.window.invoke_dialog_accept();
    e.release_cards();
    e.wait("кнопка снова доступна — команда кончила", || !e.app.window.get_exporting_to_base());
    let lines = journal(&e);
    assert!(
        lines.iter().any(|l| l.starts_with("«В базу знаний» #70114: ")),
        "карточку убрали с доски — в errors.log всё равно строка с номером: {lines:?}"
    );
}

fn an_ordinary_failure_is_not_logged(jobs: &Jobs) {
    // C#: в журнал — только исключение; ошибка сервера — строка под ⟳ (она — не исключение), журнала нет
    let e = open("export-card-error-log", jobs, true, true);
    e.open_card(70114);
    e.world.card_fails.store(true, SeqCst);
    let message = e.export();
    assert!(message.contains("HTTP 500"), "{message}");
    assert_eq!(journal(&e), Vec::<String>::new(), "ошибка сервера — не исключение, в журнал не пишется");
}

fn who_am_i_of_the_old_settings_is_not_remembered(jobs: &Jobs) {
    // C# `MeAsync`: `ReferenceEquals(_intraservice, client)` — «кто я» с прежним сервером не запоминается: настройки сохранили, пока
    // шла выгрузка, — следующая спрашивает заново
    let e = open("export-me-old-settings", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_export_to_base();
    e.wait("карточка выгрузки дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    apply(&e, |s| s.login = "другой".to_string());
    e.release_cards();
    assert_eq!(e.outcome(), OK, "первая выгрузка");
    assert_eq!(e.count("/api/user"), 1, "«кто я» спрошен для первой");
    e.fresh(70114);
    e.export();
    assert_eq!(e.count("/api/user"), 2, "«кто я» со старого сервера не запомнен — спросили заново");
}

fn a_second_press_while_it_runs_does_nothing(jobs: &Jobs) {
    // C# AsyncRelayCommand: пока команда идёт, второе нажатие не запускает вторую — на выгрузку две карточки (строка и движок), не четыре
    let e = open("export-twice", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    let cards = e.count("/api/task/70114");
    e.app.window.invoke_export_to_base();
    e.app.window.invoke_export_to_base();
    e.wait("карточка выгрузки дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    e.release_cards();
    assert_eq!(e.outcome(), OK);
    e.wait("кнопка снова доступна", || !e.app.window.get_exporting_to_base());
    assert_eq!(e.count("/api/task/70114") - cards, 2, "одна выгрузка — две карточки: {:?}", e.seen.lock().unwrap());
}

#[test]
fn the_to_the_knowledge_base_button_exports_the_ticket_now() {
    let (_windows, jobs) = common::window::install();
    let scenarios: Vec<Scenario> = vec![
        ("файл заявки: роль, переписка, без телефона, запросы", the_ticket_goes_to_the_base_with_the_engine),
        ("второе нажатие — «уже свежая»; «Спросить» после", the_second_press_finds_the_file_fresh),
        ("вложение и не скачавшееся вложение", an_attachment_of_my_ticket_is_downloaded_and_the_notes_come_below),
        ("итог вложений без объёма папки", the_summary_of_attachments_does_not_count_the_whole_folder),
        ("без номера, без API, доска для чтения", a_card_without_a_number_and_without_the_api_and_a_read_only_board),
        ("карточка не читается — файл цел", a_card_that_does_not_read_leaves_the_file),
        ("история не читается — файл цел, «Спросить»: старше", a_history_that_does_not_read_leaves_the_file_and_the_ask_says_it_is_older),
        ("«кто я» не узнать — не выгружена", who_am_i_unknown_exports_nothing),
        ("«кто я» — раз, до смены настроек", who_am_i_is_asked_once_until_the_settings_change),
        ("пишет другая выгрузка — сразу «занято»", another_export_that_writes_is_said_at_once),
        ("заняли, пока читалась карточка", the_turn_taken_while_the_card_is_read_is_busy_too),
        ("папка — на миг нажатия", the_folder_is_the_one_at_the_click),
        ("кнопка недоступна, пока идёт; чужая карточка", the_button_is_disabled_while_it_runs_and_another_card_keeps_its_line),
        ("примечания выгрузки строкой ниже", notes_of_the_export_come_below_the_result),
        ("папку не создать", a_folder_that_cannot_be_made_is_a_line_not_a_crash),
        ("папку не создать — строка в errors.log", a_folder_that_cannot_be_made_is_logged),
        ("папку не создать, карточку убрали — строка с номером", the_log_line_has_the_number_taken_at_the_click_when_the_card_is_gone),
        ("ошибка сервера — в журнал не пишется", an_ordinary_failure_is_not_logged),
        ("«кто я» с прежних настроек не запоминается", who_am_i_of_the_old_settings_is_not_remembered),
        ("второе нажатие, пока идёт, — ничего", a_second_press_while_it_runs_does_nothing),
    ];
    let mut failed = Vec::new();
    for (name, run) in scenarios {
        if let Err(why) = catch_unwind(AssertUnwindSafe(|| run(&jobs))) {
            let text =
                why.downcast_ref::<String>().cloned().or_else(|| why.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failed.push(format!("{name}: {}", text.lines().next().unwrap_or("")));
        }
    }
    assert!(failed.is_empty(), "упали сценарии:\n{}", failed.join("\n"));
}

#[test]
fn the_panel_markup_has_the_two_buttons_next_to_refresh() {
    // `TicketPanel.xaml` ~200-222: «В базу знаний» и «Спросить базу знаний» рядом с «⟳ Обновить»; каждая недоступна, пока идёт её команда;
    // окно передаёт панели свойства и вызовы
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/board.slint")).unwrap();
    let start = source.find("component Panel inherits").expect("Panel");
    let end = source.find("\nexport component MainWindow").expect("MainWindow после Panel");
    assert!(end > start, "Panel объявлен раньше MainWindow");
    let panel = &source[start..end];
    let main = &source[source.find("export component MainWindow").expect("MainWindow")..];
    let mut missing: Vec<&str> = Vec::new();
    for (what, found) in [
        ("кнопка «В базу знаний»", panel.contains("В базу знаний")),
        ("кнопка «Спросить базу знаний»", panel.contains("Спросить базу знаний")),
        ("«В базу знаний» зовёт export-to-base", panel.contains("root.export-to-base()")),
        ("«Спросить» зовёт ask-base", panel.contains("root.ask-base()")),
        ("«В базу знаний» недоступна, пока идёт её команда", panel.contains("!root.exporting-to-base")),
        ("«Спросить» недоступна, пока идёт её команда", panel.contains("!root.asking-base")),
        ("окно передаёт панели export-to-base", main.contains("root.export-to-base()")),
        ("окно передаёт панели ask-base", main.contains("root.ask-base()")),
        ("окно передаёт панели exporting-to-base", main.contains("exporting-to-base: root.exporting-to-base;")),
        ("окно передаёт панели asking-base", main.contains("asking-base: root.asking-base;")),
    ] {
        if !found {
            missing.push(what);
        }
    }
    assert!(missing.is_empty(), "в разметке нет: {missing:?}");
}
