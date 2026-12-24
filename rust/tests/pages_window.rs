//! «Из базы знаний» в панели заявки (1.9.0, docs/HISTORY.md «1.9.0», решения 1 и 5, проверки 19–25): разбор заявки агентом и статьи по теме —
//! текстом на карточке. База — настоящие файлы. У C# такой возможности нет. Один `#[test]`, разделы — по одному: упавший не прячет остальные.

#[path = "common/board_kit.rs"]
mod board;
mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/similar_kit.rs"]
mod similar_kit;

use board::{Kit, card, folder, id, json, launch, run_sections};
use common::window::Jobs;
use i_slint_backend_testing::{ElementHandle, ElementQuery};
use look::{Role, click, click_at, find, inputs, rect};
use similar_kit::{Tk, sees, shown_texts, tk, until, where_is, write_base};
use slint::platform::Key;
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const SHELF: &str = "Из базы знаний";
const ANSWER: &str = "Разбор заявки";
const TITLE: &str = "alpha bravo charlie";

// ---------- база и доска ----------

fn put(base: &Path, file: &str, text: &str) {
    let path = base.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // как git: новый файл на место прежнего
    let next = path.with_extension("next");
    fs::write(&next, text).unwrap();
    fs::rename(next, path).unwrap();
}

fn answer_text(what: &str) -> String {
    format!(
        "# 702180 — Не печатает\n\nСуть: {what}.\n\n## Что сделать\n1. Перезапустить службу **печати**.\n\n## Что сказать заявителю\n> Служба перезапущена.\n"
    )
}

/// Статья со словами названия карточки.
fn article(title: &str, lead: &str) -> String {
    format!(
        "---\nключевые_слова: [{TITLE}]\n---\n\n# {title}\n\n{lead}\n\n## Причины\n| Причина | Решение |\n|---|---|\n| Стоит служба | [[Перезапуск]] |\n"
    )
}

fn base(k: &Kit) -> PathBuf {
    k.dir.join("knowledge")
}

/// Карточка 1 — заявка 702180, карточка 2 — своя задача без номера; в базе — посторонняя заявка (таблица есть) и эти страницы.
fn setup(name: &str, owner: bool, pages: &[(&str, String)]) -> Kit {
    let dir = folder(&format!("pages-{name}"));
    let cards = [card(1, TITLE, "Inbox", r#", "IntraserviceId": 702180"#), card(2, "delta", "Inbox", "")];
    fs::write(dir.join("tickets.json"), json(&cards)).unwrap();
    write_base(&dir.join("knowledge"), &[Tk { solution: "Доступ выдан".into(), ..tk(1011, "zulu yankee") }]);
    pages.iter().for_each(|(file, text)| put(&dir.join("knowledge"), file, text));
    launch(&dir, owner, 1100, 1600)
}

fn answered(name: &str) -> Kit {
    setup(name, true, &[("answers/702180.md", answer_text("служба стоит"))])
}

const ARTICLE: &str = "Knowledge Base/06/Печать.md";

fn full(name: &str) -> Kit {
    setup(
        name,
        true,
        &[("answers/702180.md", answer_text("служба стоит")), (ARTICLE, article("Принтер молчит", "Очередь печати не движется."))],
    )
}

/// Строки раздела — раскрывающиеся кнопки, кроме похожих заявок («#номер …»), сверху вниз.
fn lines(k: &Kit) -> Vec<ElementHandle> {
    let mut out: Vec<ElementHandle> = Vec::new();
    for e in ElementQuery::from_root(&k.app.window).match_accessible_role(Role::Button).find_all() {
        let r = rect(&e);
        let ours = e.accessible_expanded().is_some() && !e.accessible_label().unwrap_or_default().starts_with('#');
        if ours && r.w > 0.0 && r.h > 0.0 && !out.iter().any(|o| rect(o) == r) {
            out.push(e);
        }
    }
    out.sort_by(|a, b| rect(a).y.total_cmp(&rect(b).y));
    out
}

fn labels(lines: Vec<ElementHandle>) -> Vec<String> {
    lines.iter().map(|e| e.accessible_label().unwrap_or_default().to_string()).collect()
}

fn open_lines(k: &Kit) -> Vec<String> {
    labels(lines(k).into_iter().filter(|e| e.accessible_expanded() == Some(true)).collect())
}

#[track_caller]
fn shows(jobs: &Jobs, k: &Kit, expected: &[&str], what: &str) {
    until(jobs, || labels(lines(k)) == expected);
    assert_eq!(labels(lines(k)), expected, "{what}");
    assert_eq!(!find(&k.app.window, SHELF, Role::Text).is_empty(), !expected.is_empty(), "{what}: заголовок раздела");
}

#[track_caller]
fn press(k: &Kit, label: &str) {
    let line = lines(k).into_iter().find(|e| e.accessible_label().is_some_and(|l| l == label));
    let (x, y) = rect(&line.unwrap_or_else(|| panic!("нет строки «{label}»"))).centre();
    click_at(k.w(), x, y);
    slint::platform::update_timers_and_animations();
}

#[track_caller]
fn no_longer(k: &Kit, part: &str, what: &str) {
    assert!(!sees(&k.app.window, part), "{what}: на экране всё ещё «{part}»");
}

// ---------- что показано ----------

fn a_base_with_nothing_for_the_card_has_no_section(jobs: &Jobs) {
    let k = setup("nothing", true, &[("answers/5.md", answer_text("не та")), ("Knowledge Base/a.md", "# Без ключевых слов\ntext".into())]);
    k.select(&id(1));
    until(jobs, || sees(&k.app.window, similar_kit::NONE));
    assert!(sees(&k.app.window, similar_kit::NONE), "проверка сама: база прочитана");
    shows(jobs, &k, &[], "ни разбора, ни статей");
}

fn the_answer_comes_first_and_the_articles_after_it_with_the_beginnings_of_their_texts(jobs: &Jobs) {
    let k = full("rows");
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "разбор и статья");
    assert!(sees(&k.app.window, "Суть: служба стоит."), "начало разбора видно, не раскрывая");
    assert!(sees(&k.app.window, "Очередь печати не движется."), "и начало статьи");
    no_longer(&k, "Перезапустить службу", "закрытая строка");
    let (shelf, similar) = (where_is(&k.app.window, SHELF), where_is(&k.app.window, similar_kit::NONE));
    assert!(shelf.bottom() <= similar.y, "раздел — над похожими решёнными");
    // своя задача без номера: разбора у неё быть не может, статьи — по словам
    k.select(&id(2));
    assert_eq!(labels(lines(&k)), Vec::<String>::new(), "другая карточка — прежние строки ушли сразу");
    k.app.window.invoke_edit_title(TITLE.into());
    shows(jobs, &k, &["Принтер молчит"], "своя задача");
}

fn a_folder_without_the_table_still_shows_the_answer(jobs: &Jobs) {
    let k = answered("no-table");
    fs::remove_file(base(&k).join("tickets.csv")).unwrap();
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "таблицы нет, а разбор есть");
}

fn a_read_only_board_shows_the_pages_too(jobs: &Jobs) {
    let k = setup("read-only", false, &[("answers/702180.md", answer_text("служба стоит"))]);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "доска только для чтения");
    press(&k, ANSWER);
    assert!(sees(&k.app.window, "Перезапустить службу печати."));
}

// ---------- раскрыть ----------

fn a_click_shows_the_whole_text_and_the_other_line_closes(jobs: &Jobs) {
    let k = full("open");
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "проверка сама");
    press(&k, ANSWER);
    assert_eq!(open_lines(&k), [ANSWER]);
    for part in ["Суть: служба стоит.", "Что сделать", "1. Перезапустить службу печати.", "Что сказать заявителю", "Служба перезапущена."]
    {
        assert!(sees(&k.app.window, part), "текст разбора целиком: «{part}»");
    }
    press(&k, "Принтер молчит");
    assert_eq!(open_lines(&k), ["Принтер молчит"], "раскрыта одна");
    no_longer(&k, "Служба перезапущена.", "разбор закрыт");
    assert!(sees(&k.app.window, "• Стоит служба — Перезапуск"), "таблица — строками");
    press(&k, "Принтер молчит");
    assert_eq!(open_lines(&k), Vec::<String>::new(), "щелчок по раскрытой закрывает");
    // клавишами: строка в очереди Tab, как у похожих
    press(&k, ANSWER);
    let answer = rect(&lines(&k)[0]);
    assert!(answer.bottom() <= where_is(&k.app.window, "Что сделать").y, "текст — под своей строкой");
    assert!(where_is(&k.app.window, "Служба перезапущена.").bottom() <= rect(&lines(&k)[1]).y, "и до следующей");
}

fn an_open_line_does_not_come_along_to_another_card(jobs: &Jobs) {
    let k = full("other-card");
    k.app.window.invoke_edit_title(TITLE.into());
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "проверка сама");
    press(&k, "Принтер молчит");
    k.select(&id(2));
    k.app.window.invoke_edit_title(TITLE.into());
    shows(jobs, &k, &["Принтер молчит"], "та же статья у другой карточки");
    assert_eq!(open_lines(&k), Vec::<String>::new(), "у другой карточки она не раскрыта");
}

fn the_text_can_be_selected_and_the_focus_in_it_is_not_lost_with_the_line(jobs: &Jobs) {
    let k = full("focus");
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "проверка сама");
    press(&k, ANSWER);
    let text = inputs(&k.app.window).into_iter().find(|(v, _)| v == "Служба перезапущена.").expect("текст раздела можно выделить").1;
    click_at(k.w(), text.x + 10.0, text.centre().1);
    press(&k, ANSWER);
    assert_eq!(open_lines(&k), Vec::<String>::new(), "проверка сама: закрыта");
    look::key(k.w(), Key::Escape, false);
    assert!(!k.app.window.get_panel_open(), "Esc закрывает панель — доска слышит клавиши");
}

// ---------- файл ----------

fn the_button_opens_the_file_and_says_when_it_could_not(jobs: &Jobs) {
    let k = full("file");
    let opened = Rc::new(RefCell::new(Vec::new()));
    let (sink, fails) = (opened.clone(), Rc::new(RefCell::new(false)));
    let failing = fails.clone();
    k.app.use_shell(ticketboard::shell::Shell {
        open: Rc::new(move |p| {
            sink.borrow_mut().push(p.to_path_buf());
            if *failing.borrow() { Err("нет программы".into()) } else { Ok(()) }
        }),
        ..Default::default()
    });
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "проверка сама");
    press(&k, "Принтер молчит");
    click(k.w(), &k.app.window, "Открыть файл", Role::Button);
    assert_eq!(*opened.borrow(), [base(&k).join(ARTICLE)]);
    no_longer(&k, "не открылся", "открылся");
    *fails.borrow_mut() = true;
    click(k.w(), &k.app.window, "Открыть файл", Role::Button);
    assert!(sees(&k.app.window, "не открылся: нет программы"), "сказано под текстом");
    // файл переименовали: программе по умолчанию отдавать нечего
    fs::remove_file(base(&k).join(ARTICLE)).unwrap();
    click(k.w(), &k.app.window, "Открыть файл", Role::Button);
    assert_eq!(opened.borrow().len(), 2);
    assert!(sees(&k.app.window, "файла в базе уже нет"));
    press(&k, ANSWER);
    no_longer(&k, "файла в базе уже нет", "у другой строки — своё");
}

// ---------- ответ приехал ----------

/// Приложение проверки живёт до конца процесса: чтобы оно не смотрело на диск, пока считают вопросы другого, панель закрывается.
fn rest(k: &Kit) {
    k.app.window.set_panel_open(false);
    slint::platform::update_timers_and_animations();
}

const SOON: Duration = Duration::from_millis(60);

/// Столько ждать, выполняя ответы потоков.
fn wait_for_the_watch(jobs: &Jobs, for_: Duration) {
    let since = Instant::now();
    until(jobs, || since.elapsed() > for_);
}

fn an_answer_that_comes_while_the_card_is_open_appears_by_itself(jobs: &Jobs) {
    let k = setup("arrives", true, &[]);
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    until(jobs, || sees(&k.app.window, similar_kit::NONE));
    shows(jobs, &k, &[], "проверка сама: разбора ещё нет");
    put(&base(&k), "answers/702180.md", &answer_text("служба стоит"));
    shows(jobs, &k, &[ANSWER], "разбор приехал");
    press(&k, ANSWER);
    put(&base(&k), "answers/702180.md", &answer_text("кончилась бумага, служба ни при чём"));
    until(jobs, || sees(&k.app.window, "Суть: кончилась бумага, служба ни при чём."));
    assert!(sees(&k.app.window, "Суть: кончилась бумага, служба ни при чём."), "разбор переписан — на карточке новый");
    assert_eq!(open_lines(&k), [ANSWER], "и строка по-прежнему раскрыта");
    fs::remove_file(base(&k).join("answers/702180.md")).unwrap();
    shows(jobs, &k, &[], "разбор убрали");
    rest(&k);
}

fn a_closed_panel_and_a_card_without_a_number_are_not_watched(jobs: &Jobs) {
    use common::window::posted;
    let k = answered("unwatched");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    let since = posted();
    assert!(until(jobs, || posted() > since + 1), "проверка сама: открытая карточка — смотрим");
    k.app.window.set_panel_open(false);
    slint::platform::update_timers_and_animations();
    wait_for_the_watch(jobs, 2 * SOON); // начатое чтение ответит
    let since = posted();
    wait_for_the_watch(jobs, 5 * SOON);
    assert_eq!(posted(), since, "панель закрыта — диск не трогаем");
    k.select(&id(2));
    until(jobs, || posted() > since);
    wait_for_the_watch(jobs, 2 * ticketboard::app::PANEL_PAUSE);
    let since = posted();
    wait_for_the_watch(jobs, 5 * SOON);
    assert_eq!(posted(), since, "у своей задачи разбора не бывает");
}

fn a_disk_that_went_away_does_not_take_the_text_with_it(jobs: &Jobs) {
    use common::window::posted;
    let k = answered("went-away");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    press(&k, ANSWER);
    let away = k.dir.join("away");
    fs::rename(base(&k), &away).unwrap();
    let since = posted();
    assert!(until(jobs, || posted() > since + 3), "проверка сама: диск спрошен");
    wait_for_the_watch(jobs, 2 * ticketboard::app::PANEL_PAUSE);
    assert_eq!(open_lines(&k), [ANSWER], "читают — и пусть дочитают");
    fs::rename(&away, base(&k)).unwrap();
    put(&base(&k), "answers/702180.md", &answer_text("диск вернулся"));
    until(jobs, || sees(&k.app.window, "Суть: диск вернулся."));
    assert!(sees(&k.app.window, "Суть: диск вернулся."));
    rest(&k);
}

/// Выделяли слово в разделе, которого в новом разборе нет: текст ушёл вместе с фокусом — клавиши у доски.
fn a_rewritten_answer_does_not_leave_the_window_deaf(jobs: &Jobs) {
    let k = answered("deaf");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    press(&k, ANSWER);
    let text = inputs(&k.app.window).into_iter().find(|(v, _)| v == "Служба перезапущена.").expect("последний раздел").1;
    click_at(k.w(), text.x + 10.0, text.centre().1);
    put(&base(&k), "answers/702180.md", "# x\n\nКоротко.\n");
    until(jobs, || sees(&k.app.window, "Коротко."));
    assert!(sees(&k.app.window, "Коротко.") && !sees(&k.app.window, "Служба перезапущена."), "проверка сама: раздела больше нет");
    look::key(k.w(), Key::Escape, false);
    assert!(!k.app.window.get_panel_open(), "Esc закрывает панель — доска слышит клавиши");
}

// ---------- вид ----------

fn long_texts_stay_inside_the_panel(jobs: &Jobs) {
    for (name, width) in [("narrow", 1100), ("wide", 1900)] {
        let long = "длинный текст про очередь печати и службу ".repeat(12);
        let solid = "непрерывнаястрока".repeat(14);
        let answer = format!("# x\n\n{long}\n\n## {long}\n{solid}\n\n## Конец\nпоследнее слово\n");
        let k = setup(&format!("layout-{name}"), true, &[("answers/702180.md", answer), (ARTICLE, article(&long, &long))]);
        k.size(width, 3000);
        k.select(&id(1));
        until(jobs, || lines(&k).len() == 2);
        let places: Vec<_> = lines(&k).iter().map(rect).collect();
        assert_eq!(places.len(), 2, "{name}");
        assert!(places[0].h < 110.0 && places[1].h < 110.0, "{name}: закрытая строка — начало текста, а не весь: {places:?}");
        assert!(places[0].h > 60.0, "{name}: начало разбора — в несколько строк: {places:?}");
        press(&k, ANSWER);
        assert!(sees(&k.app.window, "последнее слово"), "{name}");
        let (panel, head) = (k.panel(), where_is(&k.app.window, SHELF));
        let shown: Vec<_> = shown_texts(&k.app.window).into_iter().filter(|(_, r)| r.x >= panel.x - 1.0 && r.y >= head.y - 0.5).collect();
        for (text, r) in &shown {
            let text: String = text.chars().take(40).collect();
            assert!(
                r.x >= panel.x - 0.5 && r.right() <= panel.right() + 0.5,
                "{name}: «{text}» выходит за панель: {r:?} при панели {panel:?}"
            );
        }
        let [end, button, next] =
            [where_is(&k.app.window, "последнее слово"), where_is(&k.app.window, "Открыть файл"), rect(&lines(&k)[1])];
        assert!(
            end.bottom() <= button.y + 0.5 && button.bottom() <= next.y + 0.5,
            "{name}: текст, кнопка, следующая строка: {end:?} {button:?} {next:?}"
        );
        // низкое окно: до низа панели доезжает колесо
        k.size(width, 620);
        let at = slint::LogicalPosition::new(panel.x + panel.w / 2.0, 300.0);
        look::move_to(k.w(), at.x, at.y);
        k.w().dispatch_event(slint::platform::WindowEvent::PointerScrolled { position: at, delta_x: 0.0, delta_y: -20_000.0 });
        until(jobs, || sees(&k.app.window, "Удалить с доски"));
        assert!(sees(&k.app.window, "Удалить с доски"), "{name}: до самого низа панели");
    }
}

#[test]
fn pages_of_the_knowledge_base_in_the_panel() {
    run_sections(&[
        ("показать нечего", a_base_with_nothing_for_the_card_has_no_section),
        ("разбор, статьи, начала", the_answer_comes_first_and_the_articles_after_it_with_the_beginnings_of_their_texts),
        ("без таблицы", a_folder_without_the_table_still_shows_the_answer),
        ("только чтение", a_read_only_board_shows_the_pages_too),
        ("щелчок раскрывает", a_click_shows_the_whole_text_and_the_other_line_closes),
        ("раскрытая — не у другой карточки", an_open_line_does_not_come_along_to_another_card),
        ("фокус в тексте", the_text_can_be_selected_and_the_focus_in_it_is_not_lost_with_the_line),
        ("открыть файл", the_button_opens_the_file_and_says_when_it_could_not),
        ("разбор приехал, сменился, ушёл", an_answer_that_comes_while_the_card_is_open_appears_by_itself),
        ("когда не смотрим", a_closed_panel_and_a_card_without_a_number_are_not_watched),
        ("диск отвалился", a_disk_that_went_away_does_not_take_the_text_with_it),
        ("переписан под выделением", a_rewritten_answer_does_not_leave_the_window_deaf),
        ("вид", long_texts_stay_inside_the_panel),
    ]);
}
