//! «Запросы 1С» в панели заявки (1.21.0, docs/HISTORY.md «1.21.0»): шаблоны из базы, «Скопировать» с номерами карточки, «Вставить ответ» —
//! заметкой, которую заход кладёт в файл заявки. Правила без окна — `queries.rs`. Доска, часы и буфер — `common/paste_kit.rs`. Имена объектов
//! в запросах выдуманы.

mod common;
#[path = "common/paste_kit.rs"]
mod desk;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use desk::{A, B, Desk, OWN, PAUSE, desk, desk_with, pass_time, picture, run, texts, update};
use kit::Setup;
use look::Role;
use serde_json::json;
use slint::ComponentHandle;
use slint::platform::Key;
use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::app::PANEL_PAUSE;
use ticketboard::clipboard::Pasted;

/// Настоящий по длине номер: по нему имя файла узнаёт свою заявку.
const TICKET: i32 = 702180;
const HEAD: &str = "Запросы 1С";
const PASTE: &str = "Вставить ответ";
const DOCS: &str = "ВЫБРАТЬ Д.Статус ИЗ Документ.Выдуманный КАК Д ГДЕ Д.Номер В ({документы})";

fn template(title: &str, about: &str, body: &str) -> String {
    format!("# {title}\n\n{about}\n\n```bsl\n{body}\n```\n")
}

/// Карточка открыта, и база к ней прочитана.
fn open(d: &Desk, n: i32) {
    // пустая таблица заявок: по словам «похожих нет» видно, что база прочитана
    if !d.e.base.join("tickets.csv").exists() {
        d.lay("tickets.csv", "\u{FEFF}id;title;status;file\r\n");
    }
    d.open(n);
    pass_time(PANEL_PAUSE.as_millis() as u64);
    d.e.fence();
    d.e.wait("база прочитана", || d.sees("в базе знаний похожих нет") || d.sees("Похожие решённые"));
}

/// Доска, у карточки A в описании два документа; в базе — эти шаблоны.
fn with(name: &str, jobs: &Jobs, templates: &[(&str, String)]) -> Desk {
    let d = desk(name, jobs);
    templates.iter().for_each(|(file, text)| drop(d.lay(&format!("queries/{file}.md"), text)));
    describe(&d, A, "Отгрузки 000198814 и 000198815 не ушли");
    open(&d, A);
    d
}

fn describe(d: &Desk, n: i32, text: &str) {
    d.open(n);
    d.w().invoke_edit_description(text.into());
    update();
}

fn button(title: &str) -> String {
    format!("Скопировать запрос: {title}")
}

/// Кнопки «Скопировать» сверху вниз: запрос и можно ли нажать.
fn rows(d: &Desk) -> Vec<(String, bool)> {
    let start = button("");
    let mut all: Vec<(f32, String, bool)> = i_slint_backend_testing::ElementQuery::from_root(d.w())
        .match_accessible_role(Role::Button)
        .find_all()
        .iter()
        .filter_map(|e| Some((look::rect(e).y, e.accessible_label()?.strip_prefix(&start)?.to_string(), e.accessible_enabled()?)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.dedup();
    all.into_iter().map(|(_, title, on)| (title, on)).collect()
}

fn titles(d: &Desk) -> Vec<String> {
    rows(d).into_iter().map(|r| r.0).collect()
}

/// Что программа кладёт в буфер; `busy` — буфер занят.
fn clipboard_of(d: &Desk) -> (Rc<RefCell<String>>, Rc<Cell<bool>>) {
    let (put, busy) = (Rc::new(RefCell::new(String::new())), Rc::new(Cell::new(false)));
    let (to, no) = (put.clone(), busy.clone());
    d.e.app.use_clipboard(move |text| {
        if no.get() {
            return false;
        }
        *to.borrow_mut() = text.to_string();
        true
    });
    (put, busy)
}

// ---------- что показано ----------

fn there_is_no_section_without_queries_or_without_numbers(jobs: &Jobs) {
    let d = with("qa-none", jobs, &[]);
    assert!(!d.sees(HEAD) && d.buttons(PASTE).is_empty(), "шаблонов нет");
    d.lay("queries/a.md", template("Документы", "Статус.", DOCS));
    describe(&d, B, "Без номеров");
    open(&d, B);
    assert!(!d.sees(HEAD), "номеров нет — общий шаблон ни к чему");
    // номер вписали в заметку — запрос появился сразу
    d.write("документ 0000079667");
    d.key(Key::Return);
    assert_eq!(rows(&d), [("Документы".to_string(), true)]);
    assert!(d.sees(HEAD) && d.sees("Статус."));
    // своё дело без номера заявки: база у него есть, номера — тоже бывают
    describe(&d, OWN, "Отгрузка 000198814");
    open(&d, OWN);
    assert_eq!(titles(&d), ["Документы"]);
}

fn the_tickets_own_query_comes_first_and_says_what_it_lacks(jobs: &Jobs) {
    let d = with(
        "qa-own",
        jobs,
        &[
            ("a", template("Документы", "Статус.", DOCS)),
            ("901 — просьба", template("Не тот номер", "", DOCS)),
            ("b", template("Упаковки", "", "В ({упаковки})")),
        ],
    );
    assert_eq!(titles(&d), ["Документы", "Не тот номер"], "«901» короче номера заявки — общий; упаковок в карточке нет");
    drop(d);
    // у карточек проверки номера короткие, а имя файла узнаёт номер от пяти цифр: своя доска с настоящим номером
    let mut card = kit::card(TICKET, "InProgress");
    card["Description"] = "Отгрузка 000198814".into();
    let d = Desk::around(kit::boot("qa-own-ticket", jobs, Setup { cards: vec![card], settings: json!({}), owner: true }));
    d.lay("queries/a.md", template("Документы", "Статус.", DOCS));
    d.lay(
        "queries/702180 — просьба агента.md",
        template("Что с упаковками", "Нужны даты.", "В ({упаковки}) И В ({коды}) И В ({документы})"),
    );
    d.lay("queries/702181.md", template("Чужой", "", DOCS));
    open(&d, TICKET);
    assert_eq!(rows(&d), [("Что с упаковками".to_string(), false), ("Документы".to_string(), true)]);
    assert!(d.sees("В карточке нет упаковки и кода маркировки — впишите в заметку"), "сказано, чего не хватает");
    assert!(d.sees("Нужны даты."));
}

fn more_than_five_are_shown_when_asked(jobs: &Jobs) {
    let all: Vec<(String, String)> = (1..=7).map(|i| (format!("q{i}"), template(&format!("Запрос {i}"), "", DOCS))).collect();
    let all: Vec<(&str, String)> = all.iter().map(|(file, text)| (file.as_str(), text.clone())).collect();
    let d = with("qa-many", jobs, &all);
    assert_eq!(titles(&d), ["Запрос 1", "Запрос 2", "Запрос 3", "Запрос 4", "Запрос 5"]);
    d.click("Показать все · 7", 0);
    assert_eq!(titles(&d).len(), 7);
    assert!(d.buttons("Показать все · 7").is_empty(), "кнопка своё сделала");
    // клавиши — у доски: кнопка ушла вместе с фокусом
    let was = d.w().get_selected_key();
    d.key(Key::DownArrow);
    d.key(Key::UpArrow);
    d.key(Key::DownArrow);
    assert_ne!(d.w().get_selected_key(), was, "стрелка ходит по карточкам");
    open(&d, A);
    assert_eq!(titles(&d).len(), 5, "открыли заново — снова пять");
    d.lay("queries/q6.md", "без кода");
    d.lay("queries/q7.md", "без кода");
    d.e.app.use_answer_watch(Duration::from_millis(50));
    open(&d, B);
    open(&d, A);
    assert!(titles(&d).len() == 5 && !d.sees("Показать все"), "ровно пять — просить нечего");
}

/// Номер стоит только в таблице, приложенной к заявке: его берут из слов таблицы, а номеру со снимка не верят.
fn the_numbers_of_an_attached_table_count_too(jobs: &Jobs) {
    let d = desk("qa-table", jobs);
    d.lay("queries/a.md", template("Документы", "", DOCS));
    let table = "Документ | Склад\n000198814 | 1\nитого | 1\n000198815 | 2";
    d.attach(A, &[("экран.png", "Отгрузка 000198810"), ("отгрузки.xlsx", table)]);
    describe(&d, A, "Отгрузка 000198816 и остальные в файле");
    describe(&d, B, "Отгрузка 000198817");
    open(&d, A);
    let (put, _) = clipboard_of(&d);
    d.click(&button("Документы"), 0);
    assert!(put.borrow().ends_with("В (\"000198816\", \"000198814\", \"000198815\")"), "{}", put.borrow());
    // другую карточку выбрали, а база к ней ещё не прочитана: чужих номеров у неё нет и в этот миг
    open(&d, B);
    d.click(&button("Документы"), 0);
    assert!(put.borrow().ends_with("В (\"000198817\")"), "{}", put.borrow());

    // база на миг отвалилась: прочитанное остаётся
    open(&d, A);
    fs::remove_file(d.e.base.join("tickets.csv")).unwrap();
    fs::create_dir_all(d.e.base.join("tickets.csv")).unwrap();
    d.open(B);
    d.open(A);
    pass_time(PANEL_PAUSE.as_millis() as u64);
    d.e.wait("запросы у карточки", || titles(&d) == ["Документы"]);
    d.click(&button("Документы"), 0);
    assert!(put.borrow().contains("000198814"), "{}", put.borrow());
}

/// Тысячи кодов одного файла не вытесняют документов другого, а что взято не всё — сказано.
fn a_long_table_gives_the_first_numbers_of_every_kind(jobs: &Jobs) {
    let d = desk("qa-long", jobs);
    d.lay("queries/a.md", template("Документы", "", DOCS));
    let many = (1..=450).map(|i| format!("{i:09}")).collect::<Vec<_>>();
    d.attach(A, &[("коды.txt", &many.join("\n")), ("заказы.xlsx", "Заказ | WMS0000123456")]);
    describe(&d, A, "Список в файле");
    d.lay("queries/b.md", template("Заказы", "", "В ({заказы})"));
    open(&d, A);
    assert_eq!(titles(&d), ["Документы", "Заказы"]);
    let (put, _) = clipboard_of(&d);
    d.click(&button("Документы"), 0);
    assert!(d.sees("Скопирован (первые 200 документов)."));
    assert!(put.borrow().contains("\"000000200\"") && !put.borrow().contains("\"000000201\""));
}

// ---------- скопировать ----------

fn the_copied_query_has_the_numbers_of_the_ticket(jobs: &Jobs) {
    let d = with("qa-copy", jobs, &[("a", template("Документы", "", DOCS)), ("b", template("Ещё", "", "{документы ПОДОБНО Д.Номер}"))]);
    let (put, busy) = clipboard_of(&d);
    d.click(&button("Документы"), 0);
    assert_eq!(*put.borrow(), "ВЫБРАТЬ Д.Статус ИЗ Документ.Выдуманный КАК Д ГДЕ Д.Номер В (\"000198814\", \"000198815\")");
    let said = "Скопирован (2 документа). Выполните его в консоли 1С, скопируйте ответ и вернитесь сюда";
    assert!(d.sees(said));
    d.click(&button("Ещё"), 0);
    assert!(put.borrow().starts_with("(Д.Номер ПОДОБНО "));
    assert_eq!(look::texts_with(d.w(), "Скопирован (").len(), 1, "сказано под последним");
    busy.set(true);
    d.click(&button("Документы"), 0);
    assert!(d.sees("Буфер обмена занят другой программой — нажмите ещё раз"));
    assert!(!d.sees("Скопирован ("));
    assert!(d.notes(A).is_empty(), "скопировать — ещё не заметка");
}

fn the_words_about_a_copy_do_not_come_along_to_another_card(jobs: &Jobs) {
    let d = with("qa-other", jobs, &[("a", template("Документы", "", DOCS))]);
    clipboard_of(&d);
    d.click(&button("Документы"), 0);
    d.copy(Pasted::Nothing);
    d.click(PASTE, 0);
    assert!(d.sees("Скопирован (") && d.sees("В буфере обмена пусто"), "проверка сама");
    describe(&d, B, "Отгрузка 000198816");
    assert!(!d.sees(HEAD), "другая карточка — прежние строки ушли сразу");
    open(&d, B);
    assert_eq!(titles(&d), ["Документы"]);
    assert!(!d.sees("Скопирован (") && !d.sees("В буфере обмена пусто"));
}

// ---------- вставить ответ ----------

fn an_answer_becomes_a_note_named_by_the_query(jobs: &Jobs) {
    let d = with("qa-answer", jobs, &[("a", template("Документы", "", DOCS))]);
    clipboard_of(&d);
    d.click(&button("Документы"), 0);
    // пока запрос выполняли, открывали другую карточку
    describe(&d, B, "Отгрузка 000198816");
    open(&d, B);
    d.copy_text("Номер\tСтатус\r\n000198816\tЧерновик\r\n");
    d.click(PASTE, 0);
    assert_eq!(texts(&d.notes(B)), ["Ответ 1С\nНомер | Статус\n000198816 | Черновик"], "из этой карточки ничего не копировали");
    open(&d, A);
    d.copy_text("Номер\tСтатус\r\n000198814\tПроведён\r\n");
    d.click(PASTE, 0);
    let note = "Ответ 1С: Документы\nНомер | Статус\n000198814 | Проведён";
    assert_eq!(texts(&d.notes(A)), [note]);
    assert!(d.sees("Ответ записан заметкой: 2 строки"));
    d.click(PASTE, 0);
    assert_eq!(texts(&d.notes(A)), [note], "второй раз — не вторая заметка");
    assert!(d.sees("Такой ответ уже есть в заметках"));
}

/// Номера из ответа в следующий запрос не попадают: иначе он спрашивал бы и о том, что ответил прежний. Нужен один из них — его вписывают сами.
fn the_numbers_of_an_answer_do_not_go_into_the_next_query(jobs: &Jobs) {
    let d = with("qa-again", jobs, &[("a", template("Документы", "", DOCS)), ("b", template("Упаковки", "", "В ({упаковки})"))]);
    let (put, _) = clipboard_of(&d);
    d.copy_text("Номер\r\n000199001\r\n0000460000000000000001AB\r\n");
    d.click(PASTE, 0);
    assert_eq!(d.notes(A).len(), 1, "проверка сама");
    assert_eq!(titles(&d), ["Документы"], "упаковка из ответа — не номер заявки");
    d.click(&button("Документы"), 0);
    assert!(put.borrow().ends_with("(\"000198814\", \"000198815\")"), "{}", put.borrow());
    d.write("нужен 000199001");
    d.key(Key::Return);
    d.click(&button("Документы"), 0);
    assert!(put.borrow().contains("\"000199001\""), "вписали сами — в счёт: {}", put.borrow());
}

/// Своё дело без номера заявки: в базе у него файла нет — и заходу делать нечего.
fn an_answer_in_a_card_without_a_number_starts_no_pass(jobs: &Jobs) {
    let d = with("qa-own-note", jobs, &[("a", template("Документы", "", DOCS))]);
    describe(&d, OWN, "Отгрузка 000198814");
    open(&d, OWN);
    pass_time(PAUSE);
    d.e.wait("заход кончился", || !d.e.app.auto_sync_running() && !d.e.app.auto_export_running());
    d.e.fence();
    let before = d.e.paths().len();
    d.copy_text("Номер\r\n1\r\n");
    d.click(PASTE, 0);
    assert_eq!(d.notes(OWN).len(), 1, "проверка сама");
    pass_time(PAUSE);
    assert!(!d.e.app.auto_sync_running() && !d.e.app.auto_export_running(), "заход не начат");
    d.e.fence();
    assert_eq!(d.e.paths().len(), before, "и сервер не спрошен");
}

fn what_is_not_an_answer_is_named_and_makes_no_note(jobs: &Jobs) {
    let d = with("qa-not", jobs, &[("a", template("Документы", "", DOCS))]);
    let says = |what: &str| {
        d.click(PASTE, 0);
        assert!(d.sees(what), "должно быть сказано «{what}», а сказано «{}»", d.w().get_query_note());
        assert!(d.notes(A).is_empty(), "{what}: заметки нет");
    };
    d.copy_text(DOCS);
    says("В буфере ещё сам запрос — выполните его в консоли 1С и скопируйте ответ");
    d.copy_text(" \r\n\t\r\n");
    says("В буфере обмена пусто — скопируйте ответ в консоли");
    d.copy(Pasted::Nothing);
    says("В буфере обмена пусто — скопируйте ответ в консоли");
    for other in [Pasted::Picture(picture(1)), Pasted::Unread, Pasted::Files(vec!["a.txt".into()])] {
        d.copy(other);
        says("В буфере не слова — скриншот ответа вставьте в карточку Ctrl+V");
    }
    d.copy(Pasted::Busy);
    says("Буфер обмена занят другой программой — нажмите ещё раз");
    d.e.app.use_clipboard_text(|| None);
    d.copy(Pasted::Text);
    says("Буфер обмена занят другой программой — нажмите ещё раз");
}

/// Ради этого всё и затеяно: ответ видит агент.
fn the_answer_goes_to_the_file_of_the_ticket(jobs: &Jobs) {
    let d = with("qa-pass", jobs, &[("a", template("Документы", "", DOCS))]);
    clipboard_of(&d);
    pass_time(PAUSE);
    d.e.wait("заход кончился", || !d.e.app.auto_sync_running() && !d.e.app.auto_export_running());
    d.copy_text("Номер\tСтатус\r\n000198814\tПроведён\r\n");
    d.click(PASTE, 0);
    d.e.fence();
    let file = || {
        let folder = fs::read_dir(d.e.base.join("tickets/2026-08")).unwrap().flatten();
        let path = folder.map(|f| f.path()).find(|p| p.to_string_lossy().contains(&format!("{A} — "))).unwrap();
        fs::read_to_string(path).unwrap()
    };
    assert!(!file().contains("Ответ 1С"), "проверка сама: ещё не положен");
    pass_time(PAUSE);
    d.e.wait("ответ в файле заявки", || file().contains("000198814 | Проведён"));
    assert!(file().contains("## Мои заметки"));
}

fn a_read_only_board_copies_and_does_not_paste(jobs: &Jobs) {
    let d = desk_with("qa-read-only", jobs, json!({}), &[(A, vec![desk::note(1, "Отгрузка 000198814", &[])])], false);
    d.lay("queries/a.md", template("Документы", "", DOCS));
    let (put, _) = clipboard_of(&d);
    open(&d, A);
    d.click(&button("Документы"), 0);
    assert!(put.borrow().contains("\"000198814\""));
    assert!(d.buttons(PASTE).is_empty(), "писать некуда");
    d.copy_text("Номер\r\n1\r\n");
    d.w().invoke_query_paste();
    assert!(!d.sees("Ответ 1С"));
}

fn a_query_that_comes_while_the_card_is_open_appears_by_itself(jobs: &Jobs) {
    let d = with("qa-arrives", jobs, &[]);
    d.e.app.use_answer_watch(Duration::from_millis(50));
    open(&d, B);
    open(&d, A);
    assert!(!d.sees(HEAD), "проверка сама");
    let look_again = || {
        pass_time(50);
        d.e.fence();
        pass_time(PANEL_PAUSE.as_millis() as u64);
        d.e.fence();
    };
    d.lay("queries/a.md", template("Документы", "", DOCS));
    d.e.wait("запрос приехал", || {
        look_again();
        titles(&d) == ["Документы"]
    });
    d.lay("queries/a.md", template("Документы и даты", "", DOCS));
    d.e.wait("запрос исправили", || {
        look_again();
        titles(&d) == ["Документы и даты"]
    });
    fs::remove_file(d.e.base.join("queries/a.md")).unwrap();
    d.e.wait("запрос убрали", || {
        look_again();
        !d.sees(HEAD)
    });
}

// ---------- вид ----------

fn long_words_stay_inside_the_panel(jobs: &Jobs) {
    let long = "Очень длинное название запроса о состоянии документов отгрузки и кодов маркировки в них";
    let about = "Показывает по каждому документу номер, дату, статус обмена и последнее движение; пустая дата — документ не проведён.";
    let d = with("qa-look", jobs, &[("a", template(long, about, DOCS)), ("b", template("Я последний", "", DOCS))]);
    clipboard_of(&d);
    for width in [1000, 1280, 1920] {
        d.size(width, 2200);
        d.click(&button(long), 0);
        let panel = look::place(d.w(), "Заявка", Role::Complementary);
        for part in [long, about, "Скопирован ("] {
            let (text, r) = look::placed_in(d.w(), panel)
                .into_iter()
                .find(|(text, _)| text.contains(part))
                .unwrap_or_else(|| panic!("{width}: нет «{part}»"));
            assert!(r.x >= panel.x && r.right() <= panel.right() + 0.5, "{width}: «{text}» вышел за панель: {r:?} {panel:?}");
        }
        let (first, second) = (d.buttons(&button(long))[0], d.buttons(&button("Я последний"))[0]);
        assert!((first.right() - second.right()).abs() < 1.0 && first.right() <= panel.right(), "{width}: кнопки — в один столбец");
        // и сам раздел — выше следующего, сколько бы строк ни заняли слова
        let (last, below) = (d.buttons(PASTE)[0], look::place(d.w(), "в базе знаний похожих нет", Role::Text));
        assert!((8.0..=24.0).contains(&(below.y - last.bottom())), "{width}: под разделом до следующего — {}", below.y - last.bottom());
        let said = look::placed_in(d.w(), panel).into_iter().find(|(text, _)| text.contains("Скопирован (")).unwrap().1;
        assert!(
            first.bottom() <= said.y + 0.5 && said.bottom() <= second.y + 0.5,
            "{width}: слова — между своей строкой и следующей: {first:?} {said:?} {second:?}"
        );
    }
}

/// Пояснение «Хода» в две строки: раньше панель отводила ему одну, и заголовок раздела ложился на кнопки над ним.
fn the_heading_stands_below_the_buttons_whatever_the_turn_says(jobs: &Jobs) {
    let d = with("qa-head", jobs, &[("a", template("Документы", "Статус.", DOCS))]);
    let gap = |d: &Desk| look::place(d.w(), HEAD, Role::Text).y - d.buttons("Спросить базу знаний")[0].bottom();
    let was = gap(&d);
    assert!(was >= 8.0, "проверка сама: {was}");
    let turn = "ждём — из разбора: Петрова Анна, ответ по счёту и новый список упаковок со склада (27.12.2026)";
    let mut now = d.w().global::<ticketboard::CardTurn>().get_now();
    now.line = turn.into();
    d.w().global::<ticketboard::CardTurn>().set_now(now);
    update();
    for width in [1000, 1280, 1920] {
        d.size(width, 1500);
        assert!((gap(&d) - was).abs() < 1.0, "{width}: заголовок — в {} от кнопок, а должен в {was}", gap(&d));
    }
}

#[test]
fn queries_for_the_console_of_1c() {
    run(&[
        ("раздела нет", there_is_no_section_without_queries_or_without_numbers),
        ("свой запрос заявки", the_tickets_own_query_comes_first_and_says_what_it_lacks),
        ("больше пяти", more_than_five_are_shown_when_asked),
        ("номера из таблицы", the_numbers_of_an_attached_table_count_too),
        ("номеров в таблице много", a_long_table_gives_the_first_numbers_of_every_kind),
        ("скопировать", the_copied_query_has_the_numbers_of_the_ticket),
        ("другая карточка", the_words_about_a_copy_do_not_come_along_to_another_card),
        ("ответ — заметкой", an_answer_becomes_a_note_named_by_the_query),
        ("ответ — не номера заявки", the_numbers_of_an_answer_do_not_go_into_the_next_query),
        ("ответ без номера заявки", an_answer_in_a_card_without_a_number_starts_no_pass),
        ("не ответ", what_is_not_an_answer_is_named_and_makes_no_note),
        ("ответ в файле заявки", the_answer_goes_to_the_file_of_the_ticket),
        ("только чтение", a_read_only_board_copies_and_does_not_paste),
        ("запрос приехал", a_query_that_comes_while_the_card_is_open_appears_by_itself),
        ("вид", long_words_stay_inside_the_panel),
        ("вид: заголовок", the_heading_stands_below_the_buttons_whatever_the_turn_says),
    ]);
}
