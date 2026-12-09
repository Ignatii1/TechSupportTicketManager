//! «Спросить базу знаний» в панели (карточка Б2-3): запрос агенту — в буфер обмена. Сценарии — `CardCheck.cs` раздел 9а (~425-516:
//! запрос, «пока готовился, скопировали другое», заметка и старый файл в базе, нет даты создания, карточка без номера, ошибки
//! карточки и переписки) и ~660-666 (без API), `MainViewModel.Ask.cs` `AskKnowledge`. Тексты — из C#. Запрос на буфере сверяется с
//! шаблоном C# по частям (`KnowledgeAsk.Request`): первая строка, ссылка, строка «где», указание, текст между `<ticket>` — не с
//! `export::ask::request` (его свои проверки — `tests/ask.rs`). Платформа Slint ставится один раз на процесс: проверка одна,
//! сценарии — каждый со своим окном и сервером, под `catch_unwind`. Ждём признака самого следствия (строка под ⟳, запрос на сервере).

mod common;

use common::base::*;
use common::window::Jobs;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering::SeqCst;

type Scenario = (&'static str, fn(&Jobs));

const NO_NUMBER: &str = "у заявки нет номера";
const COPIED_MEANWHILE: &str = "пока готовил запрос, в буфер скопировали другое — нажмите ещё раз";
const CLIPBOARD_BUSY: &str = "буфер обмена занят другой программой — нажмите ещё раз";

/// Текст заявки в запросе: между последним `<ticket>` и `</ticket>` (первые — в указании).
fn ticket_of(request: &str) -> String {
    let from = request.rfind("\n<ticket>\n").expect("<ticket> в запросе") + "\n<ticket>\n".len();
    let to = request.rfind("\n</ticket>").expect("</ticket> в запросе");
    request[from..to].to_string()
}

/// Знаков в запросе, как считает C# (`string.Length` — единицы UTF-16).
fn length(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Начало текста — для сообщения проверки.
fn head(text: &str) -> String {
    text.chars().take(300).collect()
}

fn month_dir(e: &Env) -> std::path::PathBuf {
    let dir = e.base().join("tickets").join("2026-09");
    fs::create_dir_all(&dir).unwrap();
    dir
}

// ---------- сценарии ----------

fn request_on_the_clipboard(jobs: &Jobs) {
    // C# «Спросить базу знаний»: запрос в буфере — номер, ссылка, путь (её ещё нет), задача, описание и переписка, без телефона;
    // роль — как в файле базы; карточка на доске не меняется
    let e = open("ask-request", jobs, true, true);
    e.open_card(70114);
    *e.world.description.lock().unwrap() = "новое описание с сервера".to_string();
    let panel_before = format!("{:?}", e.app.window.get_panel());
    let message = e.ask();
    assert_eq!(e.written(), 1, "в буфер — один раз: {message}");
    let asked = e.last();
    assert!(asked.starts_with("Заявка #70114 — Нет доступа к 1С\n"), "первая строка: {asked}");
    assert!(asked.contains("Ссылка: https://hd/Task/View/70114\n"), "строка ссылки: {asked}");
    assert!(
        asked.contains(&format!("\nВ базе знаний её ещё нет (будет: {FILE}) — полный текст ниже.\n\n")),
        "файла ещё нет — куда его положит выгрузка: {asked}"
    );
    assert!(asked.contains("Найди в базе знаний похожие решённые заявки"), "указание агенту: {asked}");
    assert!(asked.contains("Похожие заявки, 3–5 лучших"), "что ответить: {asked}");
    assert!(asked.ends_with("\n</ticket>"), "текст заявки закрыт: {asked}");
    let ticket = ticket_of(&asked);
    assert!(ticket.contains("\nmy_role: \"исполнитель\"\n"), "текст заявки — с моей ролью, как в файле базы: {ticket}");
    assert!(ticket.contains("новое описание с сервера"), "описание — свежее, с сервера: {ticket}");
    assert!(ticket.contains(COMMENT), "переписка целиком: {ticket}");
    assert!(!asked.contains(PHONE), "без телефона инициатора: {asked}");
    assert_eq!(message, format!("запрос агенту в буфере ({} знаков) — вставьте в сессию с базой знаний", n0(length(&asked))), "итог");
    assert_eq!(format!("{:?}", e.app.window.get_panel()), panel_before, "карточка на доске не менялась");
    assert!(!e.app.window.get_asking_base(), "кнопка снова доступна");
    assert!(e.base().join("tickets").read_dir().is_err(), "ничего не записано в базу");
}

fn where_line_follows_the_base(jobs: &Jobs) {
    // C#: заметка пользователя с номером в имени — не файл выгрузки; наш файл под прежним названием — найден по номеру, и он старше
    // заявки (у него нет версии); нет даты создания — файл всё равно найден, по всем папкам
    let e = open("ask-where", jobs, true, true);
    e.open_card(70114);
    let month = month_dir(&e);
    fs::write(month.join("70114 — мои заметки.md"), "Мои мысли о заявке\n").unwrap();
    let note = e.ask();
    assert!(note.starts_with("запрос агенту в буфере"), "{note}");
    assert!(
        e.last().contains(&format!("В базе знаний её ещё нет (будет: {FILE})")),
        "заметка пользователя с её номером в имени — не она: {}",
        e.last()
    );
    fs::write(month.join("70114 — Нет доступа.md"), "---\nsource: intraservice\n---\n").unwrap();
    e.fresh(70114);
    e.ask();
    let stale = "\nВ базе знаний: tickets/2026-09/70114 — Нет доступа.md — выгружена до последних изменений, свежий текст — ниже.\n";
    assert!(e.last().contains(stale), "заявка уже в базе, под прежним названием, и файл старше заявки: {}", e.last());
    e.world.no_created.store(true, SeqCst);
    e.fresh(70114);
    e.ask();
    e.world.no_created.store(false, SeqCst);
    assert!(
        e.last().contains("\nВ базе знаний: tickets/2026-09/70114 — Нет доступа.md — "),
        "в карточке нет даты создания — файл найден по номеру: {}",
        e.last()
    );
    assert_eq!(e.written(), 3, "по одной записи на нажатие");
}

fn the_title_is_masked_and_one_line(jobs: &Jobs) {
    // пароль в названии заявки не уходит в буфер: первая строка запроса — с «[скрыт]»
    let e = open("ask-mask", jobs, true, true);
    e.open_card(70116);
    let message = e.ask();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    let first = e.last().lines().next().unwrap_or("").to_string();
    assert_eq!(first, "Заявка #70116 — Не работает 1С, пароль: [скрыт]", "название — с закрытым паролем");
}

fn a_card_without_a_number_says_so(jobs: &Jobs) {
    // C# «у заявки нет номера»: буфер не тронут, на сервер — ни запроса
    let e = open("ask-plain", jobs, true, true);
    e.select_plain();
    let message = e.ask();
    assert_eq!(message, NO_NUMBER);
    assert_eq!((e.written(), e.count("/api/")), (0, 0), "буфер не тронут, запросов нет: {:?}", e.seen.lock().unwrap());
}

fn without_the_api_it_says_where_to_go(jobs: &Jobs) {
    // C# без API (~660): «API не настроен: трей → Настройки…», буфер не тронут
    let e = open("ask-noapi", jobs, true, false);
    e.select(70114);
    let message = e.ask();
    assert_eq!(message, NO_API);
    assert_eq!((e.written(), e.count("/api/")), (0, 0), "буфер не тронут, запросов нет");
}

fn a_card_that_does_not_read_is_the_server_error(jobs: &Jobs) {
    // C#: заявка не читается — ошибка сервера в строке, буфер не тронут
    let e = open("ask-card-error", jobs, true, true);
    e.open_card(70114);
    e.world.card_fails.store(true, SeqCst);
    let message = e.ask();
    assert!(message.contains("HTTP 500"), "ошибка сервера: {message}");
    assert_eq!(e.written(), 0, "буфер не тронут");
    assert!(!e.app.window.get_asking_base(), "кнопка снова доступна");
}

fn a_conversation_that_does_not_read_is_the_server_error(jobs: &Jobs) {
    // C#: переписка не читается — ошибка сервера, буфер не тронут (запрос без истории хуже, чем никакого)
    let e = open("ask-life-error", jobs, true, true);
    e.open_card(70114);
    e.world.life_fails.store(true, SeqCst);
    let message = e.ask();
    assert!(message.contains("HTTP 500"), "ошибка сервера: {message}");
    assert_eq!(e.written(), 0, "буфер не тронут");
}

fn who_am_i_unknown_still_gives_a_request(jobs: &Jobs) {
    // C# `AskKnowledge`: «кто я» не узнали — запрос без роли: он нужен и так
    let e = open("ask-no-me", jobs, true, true);
    e.open_card(70114);
    e.world.me_down.store(true, SeqCst);
    let message = e.ask();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    let ticket = ticket_of(&e.last());
    assert!(!ticket.contains("my_role:"), "роли в тексте нет: {ticket}");
    assert!(ticket.contains(COMMENT), "а переписка есть: {ticket}");
}

fn the_clipboard_changed_while_it_was_prepared(jobs: &Jobs) {
    // C#: пока запрос готовится, пользователь скопировал своё — его буфер не затёрт, «нажмите ещё раз»; кнопка недоступна, пока идёт
    let e = open("ask-meanwhile", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_ask_base();
    e.wait("карточка запроса дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    assert!(e.app.window.get_asking_base(), "кнопка недоступна, пока готовится запрос");
    assert!(!e.app.window.get_exporting_to_base(), "«В базу знаний» — своя команда, не занята");
    assert_eq!(e.message(), GATHERING, "ход — строкой под ⟳");
    e.seq.set(e.seq.get() + 1); // кто-то скопировал своё
    e.release_cards();
    let message = e.outcome();
    assert_eq!(message, COPIED_MEANWHILE);
    assert_eq!(e.written(), 0, "его буфер не затёрт");
    e.wait("кнопка снова доступна", || !e.app.window.get_asking_base());
}

fn the_clipboard_is_busy(jobs: &Jobs) {
    // C# `TrySetText` не вышло — «буфер обмена занят другой программой — нажмите ещё раз», об успехе — ни слова
    let e = open("ask-clipboard-busy", jobs, true, true);
    e.open_card(70114);
    e.clip_free.set(false);
    let message = e.ask();
    assert_eq!(message, CLIPBOARD_BUSY);
    e.clip_free.set(true);
    e.fresh(70114);
    let again = e.ask();
    assert!(again.starts_with("запрос агенту в буфере"), "нажали ещё раз — легло: {again}");
}

fn another_card_keeps_its_own_line(jobs: &Jobs) {
    // C# `if (SelectedTicket == t)`: выбрали другую карточку, пока готовился запрос, — чужая строка в её сообщение не попала;
    // запрос при этом в буфере — он про ту, что нажимали
    let e = open("ask-other-card", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    e.app.window.invoke_ask_base();
    e.wait("карточка запроса дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    e.select(70115);
    e.release_cards();
    e.wait("запрос лёг в буфер", || e.written() == 1);
    e.wait("кнопка снова доступна — команда кончила", || !e.app.window.get_asking_base());
    assert_eq!(e.message(), "", "у выбранной теперь карточки строки нет");
    assert!(e.last().starts_with("Заявка #70114"), "запрос — про нажатую заявку: {}", e.last());
}

fn a_read_only_board_still_asks(jobs: &Jobs) {
    // решение карточки: «Спросить» пишет только в буфер — на доске для чтения работает
    let e = open("ask-read-only", jobs, false, true);
    e.select(70114);
    let message = e.ask();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    assert_eq!(e.written(), 1);
    assert!(!e.base().exists(), "ни файла, ни папки базы");
}

fn a_ticket_without_its_own_link_gets_the_one_from_the_settings(jobs: &Jobs) {
    // C# `AskKnowledge` ~22: `string.IsNullOrWhiteSpace(t.Url) ? _settings.TicketUrl(n) : t.Url`; `TicketUrl` — адрес/Task/View/номер
    // (CardCheck: `Ссылка: {settings.TicketUrl(70114)}`)
    let e = open_with("ask-no-url", jobs, true, true, false);
    e.open_card(70114);
    let link = format!("{}/Task/View/70114", e.url.trim_end_matches('/'));
    let message = e.ask();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    let asked = e.last();
    assert!(asked.contains(&format!("\nСсылка: {link}\n")), "у карточки нет своей ссылки — берётся адрес из настроек: {}", head(&asked));
}

fn the_cut_mark_names_the_settings_link_when_the_card_has_none(jobs: &Jobs) {
    // C# `Whole(where, url)` с той же ссылкой: заявка длиннее предела режется, и пометка говорит «целиком — по ссылке», хотя у карточки
    // своей ссылки нет
    let e = open_with("ask-no-url-cut", jobs, true, true, false);
    e.open_card(70114);
    *e.world.comment.lock().unwrap() = "а".repeat(70_000);
    let message = e.ask();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    let asked = e.last();
    assert!(
        asked.contains(" — заявка целиком по ссылке] …"),
        "пометка выреза называет ссылку: {}",
        asked.lines().find(|l| l.contains("вырезано")).unwrap_or("пометки выреза нет")
    );
}

fn the_length_is_counted_in_utf16_units(jobs: &Jobs) {
    // C# `request.Length` — единицы UTF-16: знак вне BMP (эмодзи) — два
    let e = open("ask-utf16", jobs, true, true);
    e.open_card(70114);
    let emoji = char::from_u32(0x1F600).unwrap();
    *e.world.comment.lock().unwrap() = format!("{emoji}{emoji}{emoji} не печатает");
    let message = e.ask();
    let asked = e.last();
    assert!(length(&asked) > asked.chars().count(), "в запросе есть знаки вне BMP: {}", head(&asked));
    assert_eq!(
        message,
        format!("запрос агенту в буфере ({} знаков) — вставьте в сессию с базой знаний", n0(length(&asked))),
        "знаки — в единицах UTF-16 (в запросе их {}, а символов {})",
        length(&asked),
        asked.chars().count()
    );
}

fn the_card_on_the_board_is_not_changed_by_the_ask(jobs: &Jobs) {
    // C# `AskKnowledge` карточку не применяет (`ApplyCard` — у тихого чтения и ⟳): люди и поля на доске те же, `tickets.json` и панель — тоже
    let e = open("ask-board-intact", jobs, true, true);
    e.open_card(70114);
    e.app.save_now();
    let (panel, title) = (format!("{:?}", e.app.window.get_panel()), e.app.window.get_title_text().to_string());
    let saved = fs::read(e.dir.join("tickets.json")).unwrap();
    *e.world.creator.lock().unwrap() = "Сидоров Пётр".to_string();
    *e.world.executors.lock().unwrap() = ("9".to_string(), "Другой Исполнитель".to_string());
    let message = e.ask();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    assert!(e.last().contains("Сидоров Пётр"), "запрос — по свежей карточке с сервера: {}", head(&e.last()));
    assert_eq!(format!("{:?}", e.app.window.get_panel()), panel, "поля карточки в панели не менялись");
    assert_eq!(e.app.window.get_title_text(), title.as_str(), "название не менялось");
    assert!(!e.app.dirty(), "доска не изменена — сохранять нечего");
    e.app.save_now();
    assert_eq!(fs::read(e.dir.join("tickets.json")).unwrap(), saved, "tickets.json тот же");
}

fn a_second_press_while_it_runs_does_nothing(jobs: &Jobs) {
    // C# AsyncRelayCommand: пока команда идёт, второе нажатие не запускает вторую — карточка запроса одна, в буфер — одна запись
    let e = open("ask-twice", jobs, true, true);
    e.open_card(70114);
    let before = e.hold_cards();
    let cards = e.count("/api/task/70114");
    e.app.window.invoke_ask_base();
    e.app.window.invoke_ask_base();
    e.wait("карточка запроса дошла до сервера", || e.world.card_in.load(SeqCst) > before);
    e.release_cards();
    let message = e.outcome();
    assert!(message.starts_with("запрос агенту в буфере"), "{message}");
    e.wait("кнопка снова доступна", || !e.app.window.get_asking_base());
    assert_eq!(e.count("/api/task/70114") - cards, 1, "карточка запроса — одна: {:?}", e.seen.lock().unwrap());
    assert_eq!(e.written(), 1, "в буфер — одна запись, не две");
}

#[test]
fn the_ask_the_knowledge_base_button_puts_the_request_on_the_clipboard() {
    let (_windows, jobs) = common::window::install();
    let scenarios: Vec<Scenario> = vec![
        ("запрос в буфере: части шаблона, роль, без телефона, итог", request_on_the_clipboard),
        ("строка «где»: заметка, старый файл, нет даты создания", where_line_follows_the_base),
        ("название — с закрытым паролем", the_title_is_masked_and_one_line),
        ("карточка без номера", a_card_without_a_number_says_so),
        ("без API", without_the_api_it_says_where_to_go),
        ("карточка не читается", a_card_that_does_not_read_is_the_server_error),
        ("переписка не читается", a_conversation_that_does_not_read_is_the_server_error),
        ("«кто я» не узнать — запрос без роли", who_am_i_unknown_still_gives_a_request),
        ("в буфер скопировали другое, пока готовился запрос", the_clipboard_changed_while_it_was_prepared),
        ("буфер занят другой программой", the_clipboard_is_busy),
        ("выбрали другую карточку, пока готовился запрос", another_card_keeps_its_own_line),
        ("доска только для чтения", a_read_only_board_still_asks),
        ("нет своей ссылки — адрес из настроек", a_ticket_without_its_own_link_gets_the_one_from_the_settings),
        ("нет своей ссылки — она же в пометке выреза", the_cut_mark_names_the_settings_link_when_the_card_has_none),
        ("знаки — в единицах UTF-16", the_length_is_counted_in_utf16_units),
        ("карточка на доске не меняется", the_card_on_the_board_is_not_changed_by_the_ask),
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
