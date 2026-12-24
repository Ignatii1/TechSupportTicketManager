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
    rename(&next, &path);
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
    started(launch(&dir, owner, 1100, 1600))
}

/// Приложение проверки живёт до конца процесса: пока его не попросят, на диск оно не смотрит — ответы его потоков считали бы за чужие.
fn started(k: Kit) -> Kit {
    k.app.use_answer_watch(Duration::from_secs(3600));
    k
}

/// Подмена папки или файла: на Windows занятое в этот миг чтением не переименовать.
fn rename(from: &Path, to: &Path) {
    let until = Instant::now() + Duration::from_secs(3);
    while let Err(e) = fs::rename(from, to) {
        assert!(Instant::now() < until, "{} → {}: {e}", from.display(), to.display());
        std::thread::sleep(Duration::from_millis(5));
    }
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

/// Доска без Интрасервиса: заявок в ней нет — и в словах тоже.
fn a_board_of_its_own_speaks_of_tasks(jobs: &Jobs) {
    let dir = folder("pages-own");
    fs::write(dir.join("tickets.json"), json(&[card(1, TITLE, "Inbox", r#", "IntraserviceId": 702180"#)])).unwrap();
    fs::write(dir.join("settings.json"), r#"{"UseIntraservice": false}"#).unwrap();
    write_base(&dir.join("knowledge"), &[Tk { solution: "Доступ выдан".into(), ..tk(1011, "zulu yankee") }]);
    put(&dir.join("knowledge"), "answers/702180.md", &answer_text("служба стоит"));
    let k = started(launch(&dir, true, 1100, 1600));
    k.select(&id(1));
    shows(jobs, &k, &["Разбор задачи"], "свой режим");
}

/// Таблицу пересохранили в Excel не в UTF-8: выгрузка её не трогает и просит переименовать, а разбор и статьи ни при чём.
fn a_table_that_is_not_ours_does_not_hide_the_pages(jobs: &Jobs) {
    use common::window::posted;
    let k = full("foreign-table");
    fs::write(base(&k).join("tickets.csv"), b"id;title\r\n1;\xef\xf0\xe8\xed\xf2\xe5\xf0\r\n").unwrap();
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "чужая таблица");
    // и база не перечитывается с каждым взглядом на файл: на взгляд — один ответ, на вопрос — ещё один
    let since = posted();
    wait_for_the_watch(jobs, 2 * ticketboard::app::PANEL_PAUSE + 5 * SOON);
    let (looks, limit) = (posted() - since, (2 * ticketboard::app::PANEL_PAUSE + 5 * SOON).as_millis() / SOON.as_millis());
    assert!(looks > 5, "смотрим и дальше, не прерываясь на чтение базы: {looks} из {limit}");
    rest(&k);
}

/// Таблицу как раз переписывают: статьи на месте, а не по одним словам, без сервиса и редкости.
fn a_table_being_rewritten_keeps_the_articles(jobs: &Jobs) {
    let k = full("rewritten-table");
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER, "Принтер молчит"], "проверка сама");
    fs::write(base(&k).join("tickets.csv"), "\u{FEFF}id;title;status\r\n\"не закрыта").unwrap();
    put(&base(&k), ARTICLE, "# Уже не статья\n");
    put(&base(&k), "answers/702180.md", &answer_text("стоит очередь"));
    k.app.window.invoke_edit_description("ещё слово".into());
    until(jobs, || sees(&k.app.window, "Суть: стоит очередь."));
    assert_eq!(labels(lines(&k)), [ANSWER, "Принтер молчит"], "разбор — новый, статьи — прежние");
    assert!(sees(&k.app.window, "Суть: стоит очередь."));
}

/// Статья подходит лишь с сервисом: в ней слово только в тексте, и она ссылается на заявку того же сервиса — о том говорит таблица.
fn an_article_is_chosen_with_the_service_from_the_table(jobs: &Jobs) {
    let dir = folder("pages-service");
    fs::write(dir.join("tickets.json"), json(&[card(1, TITLE, "Inbox", r#", "Service": "Печать""#)])).unwrap();
    let ticket = |service: &str| Tk { service: service.into(), solution: "Доступ выдан".into(), ..tk(1011, "zulu yankee") };
    write_base(&dir.join("knowledge"), &[ticket("Печать")]);
    let text = "---\nключевые_слова: [alpha bravo, 1011]\n---\n\n# Принтер молчит\n\n## y\ncharlie\n";
    put(&dir.join("knowledge"), ARTICLE, text);
    let k = started(launch(&dir, true, 1100, 1600));
    k.select(&id(1));
    shows(jobs, &k, &["Принтер молчит"], "тот же сервис");
    write_base(&base(&k), &[ticket("Почта")]);
    k.app.window.invoke_edit_description("ещё".into());
    shows(jobs, &k, &[], "другой сервис");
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
    put(&base(&k), ARTICLE, &article("Принтер молчит", "Очередь печати не движется."));
    k.app.window.invoke_edit_description("ещё".into());
    until(jobs, || !sees(&k.app.window, "файла в базе уже нет"));
    no_longer(&k, "файла в базе уже нет", "файл вернулся, база прочитана снова");
    assert_eq!(open_lines(&k), ["Принтер молчит"]);
    fs::remove_file(base(&k).join(ARTICLE)).unwrap();
    click(k.w(), &k.app.window, "Открыть файл", Role::Button);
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
    let gone = base(&k).join("answers/702180.md");
    fs::remove_file(&gone).unwrap();
    shows(jobs, &k, &[], "разбор убрали");
    // git подменяет файл в два шага: вернулся — раскрыт, как был
    put(&base(&k), "answers/702180.md", &answer_text("вернулся"));
    shows(jobs, &k, &[ANSWER], "разбор вернулся");
    assert_eq!(open_lines(&k), [ANSWER]);
    click_in(&k, "Служба перезапущена.");
    fs::remove_file(&gone).unwrap();
    shows(jobs, &k, &[], "убрали, а в нём выделяли слово");
    esc_closes(&k, "раздел ушёл вместе с фокусом");
}

fn a_closed_panel_and_a_card_without_a_number_are_not_watched(jobs: &Jobs) {
    use common::window::posted;
    let k = answered("unwatched");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    let since = posted();
    assert!(until(jobs, || posted() > since + 1), "проверка сама: открытая карточка — смотрим");
    // окно убрали в трей: на карточку никто не смотрит
    use slint::ComponentHandle;
    k.app.window.hide().unwrap();
    wait_for_the_watch(jobs, 2 * SOON); // начатое чтение ответит
    let since = posted();
    wait_for_the_watch(jobs, 5 * SOON);
    assert_eq!(posted(), since, "окна не видно — диск не трогаем");
    k.app.window.show().unwrap();
    assert!(until(jobs, || posted() > since + 1), "окно вернули — смотрим снова");
    k.app.window.set_panel_open(false);
    slint::platform::update_timers_and_animations();
    wait_for_the_watch(jobs, 2 * SOON);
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
    rename(&base(&k), &away);
    let since = posted();
    assert!(until(jobs, || posted() > since + 3), "проверка сама: диск спрошен");
    wait_for_the_watch(jobs, 2 * ticketboard::app::PANEL_PAUSE);
    assert_eq!(open_lines(&k), [ANSWER], "читают — и пусть дочитают");
    rename(&away, &base(&k));
    put(&base(&k), "answers/702180.md", &answer_text("диск вернулся"));
    until(jobs, || sees(&k.app.window, "Суть: диск вернулся."));
    assert!(sees(&k.app.window, "Суть: диск вернулся."));
    rest(&k);
}

/// Файл разбора занят, сеть моргнула: показанное — на месте, а прочтётся — появится и новое.
fn an_answer_that_could_not_be_read_this_time_stays(jobs: &Jobs) {
    use common::window::posted;
    let k = answered("locked");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    let file = base(&k).join("answers/702180.md");
    // вместо файла — папка: отметка есть, а не читается
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let since = posted();
    until(jobs, || posted() > since + 12);
    wait_for_the_watch(jobs, 2 * ticketboard::app::PANEL_PAUSE);
    shows(jobs, &k, &[ANSWER], "не прочитался — не значит, что его нет");
    fs::remove_dir(&file).unwrap();
    put(&base(&k), "answers/702180.md", &answer_text("прочитали"));
    until(jobs, || sees(&k.app.window, "Суть: прочитали."));
    assert!(sees(&k.app.window, "Суть: прочитали."));
    rest(&k);
}

/// Разбор сменился, пока его читали: прочитан прежний, а отметка — до чтения, и новый не теряется.
#[cfg(target_os = "linux")]
fn an_answer_rewritten_while_it_is_read_is_read_again(jobs: &Jobs) {
    let k = answered("while-read");
    k.app.use_answer_watch(SOON);
    let gate = similar_kit::Gate::new(&base(&k).join("answers/702180.md"));
    k.select(&id(1));
    let reader = similar_kit::asked_for(jobs, &gate, "разбор читают");
    gate.restore(answer_text("новый").as_bytes());
    similar_kit::give(reader, &gate.bytes);
    until(jobs, || sees(&k.app.window, "Суть: новый."));
    assert!(sees(&k.app.window, "Суть: новый."), "показан и новый");
    rest(&k);
}

/// Выделяли слово в разделе, которого в новом разборе нет: текст ушёл вместе с фокусом — клавиши у доски.
fn a_rewritten_answer_does_not_leave_the_window_deaf(jobs: &Jobs) {
    let k = answered("deaf");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    press(&k, ANSWER);
    click_in(&k, "Служба перезапущена.");
    put(&base(&k), "answers/702180.md", "# x\n\nКоротко.\n");
    until(jobs, || sees(&k.app.window, "Коротко."));
    assert!(sees(&k.app.window, "Коротко.") && !sees(&k.app.window, "Служба перезапущена."), "проверка сама: раздела больше нет");
    esc_closes(&k, "текст ушёл вместе с фокусом");
    rest(&k);
}

#[track_caller]
fn click_in(k: &Kit, text: &str) {
    let place = inputs(&k.app.window).into_iter().find(|(v, _)| v == text).unwrap_or_else(|| panic!("текста «{text}» нет")).1;
    click_at(k.w(), place.x + 10.0, place.centre().1);
    slint::platform::update_timers_and_animations();
}

#[track_caller]
fn esc_closes(k: &Kit, what: &str) {
    look::key(k.w(), Key::Escape, false);
    assert!(!k.app.window.get_panel_open(), "{what}: Esc закрывает панель — доска слышит клавиши");
}

/// То же, пока смотрели в другое окно: неактивное фокуса не держит, а вернулись — он там, где был, то есть нигде.
fn a_rewritten_answer_does_not_leave_an_inactive_window_deaf(jobs: &Jobs) {
    use slint::platform::WindowEvent::WindowActiveChanged;
    let k = answered("inactive");
    k.app.use_answer_watch(SOON);
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    press(&k, ANSWER);
    // сперва один раздел, потом другой: помнится последний
    click_in(&k, "1. Перезапустить службу печати.");
    click_in(&k, "Служба перезапущена.");
    k.w().dispatch_event(WindowActiveChanged(false));
    slint::platform::update_timers_and_animations();
    put(&base(&k), "answers/702180.md", "# x\n\nКоротко.\n");
    until(jobs, || sees(&k.app.window, "Коротко."));
    k.w().dispatch_event(WindowActiveChanged(true));
    slint::platform::update_timers_and_animations();
    esc_closes(&k, "вернулись в окно");
    rest(&k);
}

/// Выделяли слово в переписке, а сменился разбор: выделенное на месте, и фокус у него.
fn a_rewritten_answer_leaves_the_focus_in_another_text(jobs: &Jobs) {
    let k = answered("elsewhere");
    k.app.use_answer_watch(SOON);
    k.app.window.invoke_edit_description("описание карточки".into());
    k.select(&id(1));
    shows(jobs, &k, &[ANSWER], "проверка сама");
    press(&k, ANSWER);
    // сперва слово в разборе, потом в поле карточки: помнится последнее
    click_in(&k, "Служба перезапущена.");
    click_in(&k, "ещё не обновлялась");
    put(&base(&k), "answers/702180.md", "# x\n\nКоротко.\n");
    until(jobs, || sees(&k.app.window, "Коротко."));
    assert!(!k.app.window.get_reading_base() && k.app.window.get_reading_text(), "фокус — в другом тексте, и он остался там");
    look::key(k.w(), "a", true);
    look::key(k.w(), "c", true);
    assert_eq!(common::window::clipboard().as_deref(), Some("ещё не обновлялась"), "текст слышит клавиши");
    rest(&k);
}

/// Статьи поменялись местами: строка с выделенным текстом нарисована заново — клавиши у доски.
fn a_reordered_article_does_not_leave_the_window_deaf(jobs: &Jobs) {
    // обе называют карточку — показаны при любом счёте, а он решает, которая первая; равны — по имени файла
    let named = |title: &str| article(title, "текст") + &format!("\n## Заявки\n702180, {title}\n");
    let k = setup("reordered", true, &[("Knowledge Base/а.md", named("Первая")), ("Knowledge Base/б.md", named("Вторая"))]);
    k.select(&id(1));
    shows(jobs, &k, &["Первая", "Вторая"], "проверка сама");
    press(&k, "Вторая");
    click_in(&k, "702180, Вторая");
    put(&base(&k), "Knowledge Base/а.md", &named("Первая").replace(TITLE, "alpha"));
    k.app.window.invoke_edit_description("ещё".into());
    shows(jobs, &k, &["Вторая", "Первая"], "у первой слов стало меньше");
    assert_eq!(open_lines(&k), ["Вторая"], "раскрытая — раскрыта");
    esc_closes(&k, "порядок сменился");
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
        assert!(places[0].h > places[1].h + 25.0, "{name}: начало разбора — четыре строки, у статьи — две: {places:?}");
        assert!(places[1].h > 55.0, "{name}: {places:?}");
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
        ("свой режим", a_board_of_its_own_speaks_of_tasks),
        ("чужая таблица", a_table_that_is_not_ours_does_not_hide_the_pages),
        ("таблицу переписывают", a_table_being_rewritten_keeps_the_articles),
        ("сервис из таблицы", an_article_is_chosen_with_the_service_from_the_table),
        ("только чтение", a_read_only_board_shows_the_pages_too),
        ("щелчок раскрывает", a_click_shows_the_whole_text_and_the_other_line_closes),
        ("раскрытая — не у другой карточки", an_open_line_does_not_come_along_to_another_card),
        ("фокус в тексте", the_text_can_be_selected_and_the_focus_in_it_is_not_lost_with_the_line),
        ("открыть файл", the_button_opens_the_file_and_says_when_it_could_not),
        ("разбор приехал, сменился, ушёл", an_answer_that_comes_while_the_card_is_open_appears_by_itself),
        ("когда не смотрим", a_closed_panel_and_a_card_without_a_number_are_not_watched),
        ("диск отвалился", a_disk_that_went_away_does_not_take_the_text_with_it),
        ("не прочитался", an_answer_that_could_not_be_read_this_time_stays),
        #[cfg(target_os = "linux")]
        ("сменился, пока читали", an_answer_rewritten_while_it_is_read_is_read_again),
        ("переписан под выделением", a_rewritten_answer_does_not_leave_the_window_deaf),
        ("переписан, пока окно неактивно", a_rewritten_answer_does_not_leave_an_inactive_window_deaf),
        ("фокус в другом тексте", a_rewritten_answer_leaves_the_focus_in_another_text),
        ("статьи поменялись местами", a_reordered_article_does_not_leave_the_window_deaf),
        ("вид", long_texts_stay_inside_the_panel),
    ]);
}
