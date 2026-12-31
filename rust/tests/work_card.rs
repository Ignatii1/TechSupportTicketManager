//! Сбой фоновой работы у карточки (1.19.0): ⟳ и тихое чтение, переписка, вложения, заметки с файлами, база знаний, похожие и разбор. Доска
//! над поддельным Интрасервисом — `common/centre_kit.rs`; один `#[test]` на файл.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/similar_kit.rs"]
mod similar_kit;
#[path = "common/work_kit.rs"]
mod work_kit;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, write_that_day};
use kit::{Setup, boot, card};
use serde_json::json;
use slint::Model;
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use ticketboard::clipboard::Pasted;
use ticketboard::shell::Shell;
use work_kit::{At, CRASHED, Job, Scenario, Suite, crash, fell, fell_unheard, only, retire_earlier, says, scenarios, turn, until};
use world::{Env, card_key, row, run};

const NEVER: Duration = Duration::from_secs(1_000_000);
const TITLE: &str = "Принтер не печатает этикетки";

/// Карточка 901; панель сама ничего не читает и на разбор не смотрит.
fn start(name: &str, jobs: &Jobs, settings: serde_json::Value) -> Env {
    let mut c = card(901, "InProgress");
    c["Title"] = TITLE.into();
    let e = boot(name, jobs, Setup { cards: vec![c], settings, owner: true });
    e.app.use_panel_pause(NEVER);
    e.app.use_answer_watch(NEVER);
    fs::create_dir_all(&e.base).unwrap();
    retire_earlier(&e.app.window);
    e
}

fn select(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
    slint::platform::update_timers_and_animations();
}

fn talk(e: &Env) {
    let life = json!({"TaskLifetimes": [{"Date": "2026-10-02T14:00:48", "EditorId": 1, "Editor": "Петрова Анна", "Comments": "Бумага есть",
        "IsPublic": true, "StatusId": 31}], "Statuses": [{"Id": 31, "Name": "Открыта"}], "Paginator": {"Count": 1, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(901, life.to_string());
}

fn line(e: &Env) -> String {
    e.app.window.get_sync_message().to_string()
}

fn comments_message(e: &Env) -> String {
    e.app.window.get_comments_message().to_string()
}

// ---------- чтение карточки ----------

fn refreshing_a_card(jobs: &Jobs) {
    let e = start("wc-sync", jobs, json!({}));
    select(&e, 901);
    let crashed = crash(Job::SyncCard, At::Start);
    e.app.window.invoke_sync();
    says(jobs, "⟳ упал — строка под заголовком", CRASHED, || line(&e));
    fell(jobs, crashed);
    assert_eq!(line(&e), CRASHED, "сеть и прокси тут ни при чём");
    assert!(!e.app.fresh(&card_key(901)), "карточка не прочитана — «свежей» не стала");
    assert_eq!(e.count("/api/task/901?"), 0, "запрос не повторяется сам");
    e.app.window.invoke_sync();
    until(jobs, "повтор прочитал", || e.count("/api/task/901?") == 1 && line(&e).is_empty());
}

/// Две строки поиска «На доску»: их читает один поток.
fn put_two_on_the_board(e: &Env) {
    *e.world.rows.lock().unwrap() = vec![row(910), row(911)];
    e.app.window.invoke_open_search();
    e.listed("", 2);
    e.app.finder.invoke_toggle(0, false);
    e.app.finder.invoke_toggle(1, false);
    e.app.finder.invoke_add_picked();
}

fn key_of(e: &Env, title: &str) -> String {
    let columns = e.app.window.get_columns();
    let cards = columns.iter().flat_map(|c| c.cards.iter().collect::<Vec<_>>());
    cards.filter(|c| c.title == title).map(|c| c.key.to_string()).next().unwrap_or_else(|| panic!("нет карточки «{title}»"))
}

fn reading_new_cards(jobs: &Jobs) {
    let e = start("wc-new", jobs, json!({}));
    let crashed = crash(Job::SyncNew, At::Start);
    put_two_on_the_board(&e);
    // ответы окну не выполняются, пока карточка не выбрана
    let key = key_of(&e, "Заявка 910");
    fell_unheard(crashed);
    select(&e, 0); // снять выбор
    e.app.window.invoke_select(key.as_str().into());
    turn(jobs);
    says(jobs, "у выбранной — то же, что при отказе", CRASHED, || line(&e));
    assert!(!e.app.fresh(&key), "не прочитана");
    assert_eq!(e.count("/api/task/910?"), 0, "сами не повторяем");
    e.app.window.invoke_sync();
    until(jobs, "⟳ не «уже идёт»: читает", || e.count("/api/task/910?") == 1 && line(&e).is_empty());
}

fn a_crash_after_new_cards_were_read(jobs: &Jobs) {
    let e = start("wc-new-end", jobs, json!({}));
    let crashed = crash(Job::SyncNew, At::End);
    put_two_on_the_board(&e);
    // ответы окну не выполняются, пока карточка не выбрана: сбой разбирается уже при ней
    let key = key_of(&e, "Заявка 910");
    fell_unheard(crashed);
    e.app.window.invoke_select(key.as_str().into());
    turn(jobs);
    assert_eq!((e.count("/api/task/910?"), e.count("/api/task/911?")), (1, 1), "обе прочитаны");
    assert!(!line(&e).contains(CRASHED), "карточка прочитана — о сбое у неё не говорят: {}", line(&e));
    assert!(e.app.fresh(&key) && e.app.fresh(&key_of(&e, "Заявка 911")), "прочитанное прочитанным и остаётся");
    e.app.window.invoke_sync();
    until(jobs, "⟳ работает", || e.count("/api/task/910?") == 2);
}

fn the_quiet_read(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress"), card(902, "InProgress")];
    let e = boot("wc-quiet", jobs, Setup { cards, ..Setup::default() });
    e.app.use_answer_watch(NEVER);
    e.app.use_panel_pause(NEVER);
    retire_earlier(&e.app.window);
    talk(&e);
    // панель уже открыта на соседней: её открытие само чтения не начинает
    select(&e, 902);
    turn(jobs);
    e.app.use_panel_pause(Duration::ZERO);
    let crashed = crash(Job::QuietRead, At::Start);
    select(&e, 901);
    says(jobs, "в переписке — почему не прочиталась", CRASHED, || comments_message(&e));
    fell(jobs, crashed);
    assert!(!e.app.fresh(&card_key(901)), "карточка не прочитана");
    assert_eq!(e.count("/api/task/901?"), 0, "запрос не повторяется сам");
    select(&e, 902);
    select(&e, 901);
    until(jobs, "выбрали снова — прочитано", || {
        e.count("/api/task/901?") == 1 && e.app.window.get_comments().row_count() == 1
    });
}

fn refreshing_the_conversation(jobs: &Jobs) {
    let e = start("wc-talk", jobs, json!({}));
    talk(&e);
    select(&e, 901);
    let crashed = crash(Job::Conversation, At::Start);
    e.app.window.invoke_refresh_comments();
    says(jobs, "в переписке — почему не прочиталась", CRASHED, || comments_message(&e));
    fell(jobs, crashed);
    e.app.window.invoke_refresh_comments();
    until(jobs, "повтор прочитал", || {
        e.app.window.get_comments().row_count() == 1 && !comments_message(&e).contains(CRASHED)
    });
}

// ---------- вложения ----------

struct Files {
    e: Env,
    opened: Rc<RefCell<Vec<PathBuf>>>,
    saved: PathBuf,
}

fn files(name: &str, jobs: &Jobs) -> Files {
    let e = start(name, jobs, json!({}));
    e.world.files.lock().unwrap().insert(901, vec![(5001, "a.txt".into(), vec![b'a'; 5]), (5002, "b.txt".into(), vec![b'b'; 7])]);
    let opened = Rc::new(RefCell::new(Vec::new()));
    let saved = e.dir.join("saved.txt");
    let (seen, target) = (opened.clone(), saved.clone());
    let shell = Shell {
        open: Rc::new(move |path: &Path| {
            seen.borrow_mut().push(path.to_path_buf());
            Ok(())
        }),
        ask_save_path: Rc::new(move |_| Some(target.clone())),
        cache_root: e.dir.join("cache"),
        retry_delays: Vec::new(),
        ..Shell::default()
    };
    e.app.use_shell(shell);
    e.app.use_panel_pause(Duration::ZERO);
    Files { e, opened, saved }
}

fn attached(f: &Files, i: usize) -> ticketboard::AttachmentData {
    f.e.app.window.get_attachments().row_data(i).unwrap_or_default()
}

fn sized(f: &Files, jobs: &Jobs) {
    select(&f.e, 901);
    until(jobs, "размеры обоих вложений", || !attached(f, 0).size.is_empty() && !attached(f, 1).size.is_empty());
}

fn the_size_probe(jobs: &Jobs) {
    let f = files("wc-probe", jobs);
    let crashed = crash(Job::Probe, At::Start);
    select(&f.e, 901);
    says(jobs, "строка вложения говорит о сбое", &format!("не удалось: {CRASHED}"), || {
        attached(&f, 0).status.to_string()
    });
    fell(jobs, crashed);
    assert!(!attached(&f, 0).busy, "не занята");
    until(jobs, "проба не «идёт»: размер второго узнан", || !attached(&f, 1).size.is_empty());
    f.e.app.window.invoke_open_attachment(0);
    until(jobs, "«Открыть» работает", || f.opened.borrow().len() == 1);
}

fn opening_and_saving(jobs: &Jobs) {
    let f = files("wc-open", jobs);
    sized(&f, jobs);
    let want = format!("не удалось: {CRASHED}");
    let crashed = crash(Job::Attachment, At::Start);
    f.e.app.window.invoke_open_attachment(0);
    says(jobs, "«Открыть» упало", &want, || attached(&f, 0).status.to_string());
    fell(jobs, crashed);
    assert!(!attached(&f, 0).busy && f.opened.borrow().is_empty(), "не занята и ничего не открыто");
    f.e.app.window.invoke_open_attachment(0);
    until(jobs, "повтор открыл", || f.opened.borrow().len() == 1 && !attached(&f, 0).busy);
    let crashed = crash(Job::Attachment, At::Start);
    f.e.app.window.invoke_save_attachment(1);
    says(jobs, "«Сохранить…» упало", &want, || attached(&f, 1).status.to_string());
    fell(jobs, crashed);
    assert!(!attached(&f, 1).busy && !f.saved.exists(), "не занята, файла нет");
    f.e.app.window.invoke_save_attachment(1);
    until(jobs, "повтор сохранил", || fs::read(&f.saved).is_ok_and(|b| b == vec![b'b'; 7]) && !attached(&f, 1).busy);
}

fn a_crash_after_opening_changes_nothing(jobs: &Jobs) {
    let f = files("wc-open-end", jobs);
    sized(&f, jobs);
    let crashed = crash(Job::Attachment, At::End);
    f.e.app.window.invoke_open_attachment(0);
    fell(jobs, crashed);
    until(jobs, "открыто", || !f.opened.borrow().is_empty() && !attached(&f, 0).busy);
    turn(jobs);
    assert_eq!(f.opened.borrow().len(), 1, "открыт один раз");
    assert!(!attached(&f, 0).status.contains(CRASHED), "открытое не называется неудачей: {}", attached(&f, 0).status);
}

// ---------- заметки с файлами ----------

fn notes(e: &Env) -> Vec<ticketboard::NoteData> {
    e.app.window.get_notes().iter().collect()
}

/// Файлы базы знаний с таким окончанием имени.
fn in_base(dir: &Path, end: &str) -> bool {
    fs::read_dir(dir).into_iter().flatten().flatten().any(|f| {
        let path = f.path();
        if path.is_dir() { in_base(&path, end) } else { f.file_name().to_string_lossy().ends_with(end) }
    })
}

fn paste(e: &Env, name: &str) {
    let file = e.dir.join(name);
    fs::write(&file, name).unwrap();
    e.app.use_pasted(move || Pasted::Files(vec![file.clone()]));
    e.app.window.invoke_paste();
}

fn a_note_from_a_file(jobs: &Jobs) {
    let e = start("wc-note", jobs, json!({}));
    select(&e, 901);
    let w = &e.app.window;
    w.set_note_text("замок сломан".into());
    let crashed = crash(Job::NoteFiles, At::Start);
    paste(&e, "замок.png");
    says(jobs, "строка над полем говорит о сбое", CRASHED, || w.get_note_message().to_string());
    fell(jobs, crashed);
    assert_eq!(w.get_note_text(), "замок сломан", "слова вернулись в поле");
    assert!(notes(&e).is_empty() && !in_base(&e.base, "замок.png"), "ни заметки, ни файла");
    paste(&e, "замок.png");
    until(jobs, "повтор: заметка с файлом", || notes(&e).len() == 1 && notes(&e)[0].text == "замок сломан");
}

fn removing_the_files_of_a_note(jobs: &Jobs) {
    let e = start("wc-drop", jobs, json!({}));
    select(&e, 901);
    paste(&e, "первый.txt");
    until(jobs, "первая заметка", || notes(&e).len() == 1);
    paste(&e, "второй.txt");
    until(jobs, "вторая заметка", || notes(&e).len() == 2);
    let delete = |id: slint::SharedString| {
        e.app.window.invoke_delete_note(id);
        assert!(e.app.window.get_dialog_open(), "проверка сама: про файлы спрашивают");
        e.app.window.invoke_dialog_accept();
    };
    // свежие первыми
    let (second, first) = (notes(&e)[0].id.clone(), notes(&e)[1].id.clone());
    let crashed = crash(Job::NoteDrop, At::Start);
    delete(first);
    until(jobs, "сбой или файл убран", || crashed.over() || !in_base(&e.base, "первый.txt"));
    fell(jobs, crashed);
    assert!(in_base(&e.base, "первый.txt"), "уборка упала — файл остался, программа жива");
    assert_eq!(notes(&e).len(), 1, "заметка удалена");
    delete(second);
    until(jobs, "следующая уборка работает", || !in_base(&e.base, "второй.txt"));
}

// ---------- база знаний ----------

fn asking_and_exporting(e: &Env, jobs: &Jobs) {
    let w = &e.app.window;
    select(e, 901);
    let crashed = crash(Job::AskBase, At::Start);
    w.invoke_ask_base();
    says(jobs, "сообщение карточки: «спросить базу» упало", CRASHED, || line(e));
    fell(jobs, crashed);
    assert!(!w.get_asking_base() && e.clip.borrow().is_empty(), "кнопка свободна, в буфере ничего");
    w.invoke_ask_base();
    until(jobs, "повтор: запрос в буфере", || e.clip.borrow().len() == 1 && !w.get_asking_base());
}

fn asking_the_base(jobs: &Jobs) {
    let e = start("wc-ask", jobs, json!({"KnowledgeOpenTickets": false}));
    asking_and_exporting(&e, jobs);
}

fn into_the_base(jobs: &Jobs) {
    let e = start("wc-export", jobs, json!({"KnowledgeOpenTickets": false}));
    let w = &e.app.window;
    select(&e, 901);
    let crashed = crash(Job::ExportCard, At::Start);
    w.invoke_export_to_base();
    says(jobs, "сообщение карточки: «в базу знаний» упало", CRASHED, || line(&e));
    fell(jobs, crashed);
    assert!(!w.get_exporting_to_base() && e.base_files().is_empty(), "кнопка свободна, файла нет");
    w.invoke_export_to_base();
    until(jobs, "повтор: файл в базе", || !e.base_files().is_empty() && !w.get_exporting_to_base());
}

// ---------- похожие и разбор ----------

fn similar_base(e: &Env) {
    let mut t = similar_kit::tk(1000, TITLE);
    t.solution = "Перезапустили службу печати".into();
    t.more = vec![similar_kit::said("2026-03-10T10:00", "Проверил кабель")];
    similar_kit::write_base(&e.base, &[t]);
    similar_kit::rules_give(&e.base, TITLE, &["Закрыта"], &[1000]);
}

fn rows(e: &Env) -> usize {
    e.app.window.get_similar().row_count()
}

fn similar_tickets(jobs: &Jobs) {
    let e = start("wc-similar", jobs, json!({"KnowledgeOpenTickets": false}));
    similar_base(&e);
    let crashed = crash(Job::Similar, At::Start);
    select(&e, 901);
    until(jobs, "сбой или похожие", || crashed.over() || rows(&e) > 0);
    fell(jobs, crashed);
    assert_eq!(rows(&e), 0, "не прочиталась");
    assert_eq!(e.app.window.get_similar_message(), "", "«похожих нет» не говорят: базу не прочли");
    select(&e, 0);
    select(&e, 901);
    until(jobs, "посмотрели снова — нашлась", || rows(&e) == 1);
}

fn the_text_of_a_similar_ticket(jobs: &Jobs) {
    let e = start("wc-text", jobs, json!({"KnowledgeOpenTickets": false}));
    similar_base(&e);
    select(&e, 901);
    until(jobs, "похожая нашлась", || rows(&e) == 1);
    let w = &e.app.window;
    let comments = || w.get_similar_comments().row_count();
    let crashed = crash(Job::SimilarText, At::Start);
    w.invoke_similar_toggle(1000);
    until(jobs, "сбой или текст", || crashed.over() || comments() > 0);
    fell(jobs, crashed);
    assert_eq!((comments(), w.get_similar_answer().as_str()), (0, ""), "текст не прочитан");
    assert_ne!(w.get_similar_note(), "читаю…", "и не «читаю»");
    w.invoke_similar_toggle(1000);
    w.invoke_similar_toggle(1000);
    until(jobs, "раскрыли снова — прочитан", || comments() > 0);
}

/// Что раздел базы показывает о разборе.
fn page(e: &Env) -> String {
    e.app.window.get_pages().iter().map(|p| p.beginning.to_string()).collect::<Vec<_>>().join("\n")
}

fn the_stamp_of_the_analysis(jobs: &Jobs) {
    let e = start("wc-stamp", jobs, json!({"KnowledgeOpenTickets": false}));
    similar_base(&e);
    let answer = e.base.join("answers").join("901.md");
    fs::create_dir_all(answer.parent().unwrap()).unwrap();
    write_that_day(&answer, "# 901 — разбор\n\nСуть: первое.\n");
    select(&e, 901);
    until(jobs, "разбор на экране", || page(&e).contains("первое") && rows(&e) == 1);
    write_that_day(&answer, "# 901 — разбор\n\nСуть: второе, подробнее.\n");
    let crashed = crash(Job::AnswerStamp, At::Start);
    e.app.window.invoke_page_watch();
    until(jobs, "сбой или новый разбор", || crashed.over() || page(&e).contains("второе"));
    fell(jobs, crashed);
    assert!(page(&e).contains("первое"), "взгляд упал — прежнее: {}", page(&e));
    e.app.window.invoke_page_watch();
    until(jobs, "следующий взгляд видит новое", || page(&e).contains("второе"));
}

// ---------- упало после ответа: сказанное и сделанное остаются, второго ответа нет ----------

fn the_card_synced(jobs: &Jobs) {
    let e = start("zc-sync", jobs, json!({}));
    select(&e, 901);
    let c = crash(Job::SyncCard, At::End);
    e.app.window.invoke_sync();
    fell(jobs, c);
    assert!(line(&e).is_empty() && e.app.fresh(&card_key(901)), "{}", line(&e));
}

fn the_card_read_quietly(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress"), card(902, "InProgress")];
    let e = boot("zc-quiet", jobs, Setup { cards, ..Setup::default() });
    e.app.use_answer_watch(NEVER);
    e.app.use_panel_pause(NEVER);
    retire_earlier(&e.app.window);
    talk(&e);
    select(&e, 902);
    turn(jobs);
    e.app.use_panel_pause(Duration::ZERO);
    let c = crash(Job::QuietRead, At::End);
    select(&e, 901);
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(e.app.fresh(&card_key(901)) && e.app.window.get_comments().row_count() == 1, "{}", comments_message(&e));
}

fn the_conversation_refreshed(jobs: &Jobs) {
    let e = start("zc-talk", jobs, json!({}));
    talk(&e);
    select(&e, 901);
    let c = crash(Job::Conversation, At::End);
    e.app.window.invoke_refresh_comments();
    fell(jobs, c);
    assert!(e.app.window.get_comments().row_count() == 1 && !comments_message(&e).contains(CRASHED), "{}", comments_message(&e));
}

fn the_size_probed(jobs: &Jobs) {
    let f = files("zc-probe", jobs);
    let c = crash(Job::Probe, At::End);
    select(&f.e, 901);
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    until(jobs, "размеры", || !attached(&f, 0).size.is_empty() && !attached(&f, 1).size.is_empty());
    assert_eq!((attached(&f, 0).status.as_str(), attached(&f, 1).status.as_str()), ("", ""));
}

fn the_files_stored(jobs: &Jobs) {
    let e = start("zc-note", jobs, json!({}));
    select(&e, 901);
    let c = crash(Job::NoteFiles, At::End);
    paste(&e, "замок.png");
    fell(jobs, c);
    assert!(notes(&e).len() == 1 && !e.app.window.get_note_message().contains(CRASHED));
}

fn the_base_asked(jobs: &Jobs) {
    let e = start("zc-ask", jobs, json!({"KnowledgeOpenTickets": false}));
    select(&e, 901);
    let c = crash(Job::AskBase, At::End);
    e.app.window.invoke_ask_base();
    fell(jobs, c);
    assert!(e.clip.borrow().len() == 1 && !line(&e).contains(CRASHED), "{}", line(&e));
}

fn the_card_exported(jobs: &Jobs) {
    let e = start("zc-export", jobs, json!({"KnowledgeOpenTickets": false}));
    select(&e, 901);
    let c = crash(Job::ExportCard, At::End);
    e.app.window.invoke_export_to_base();
    fell(jobs, c);
    assert!(!e.base_files().is_empty() && line(&e).contains("в базе знаний"), "{}", line(&e));
}

fn similar_found(jobs: &Jobs) {
    let e = start("zc-similar", jobs, json!({"KnowledgeOpenTickets": false}));
    similar_base(&e);
    let c = crash(Job::Similar, At::End);
    select(&e, 901);
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert_eq!(rows(&e), 1);
    let c = crash(Job::SimilarText, At::End);
    let w = &e.app.window;
    w.invoke_similar_toggle(1000);
    fell(jobs, c);
    assert!(w.get_similar_comments().row_count() > 0 && !w.get_similar_note().contains(CRASHED), "{}", w.get_similar_note());
}

fn the_answer_noticed(jobs: &Jobs) {
    let e = start("zc-stamp", jobs, json!({"KnowledgeOpenTickets": false}));
    similar_base(&e);
    let answer = e.base.join("answers").join("901.md");
    fs::create_dir_all(answer.parent().unwrap()).unwrap();
    write_that_day(&answer, "# 901 — разбор\n\nСуть: первое.\n");
    select(&e, 901);
    until(jobs, "разбор на экране", || page(&e).contains("первое") && rows(&e) == 1);
    write_that_day(&answer, "# 901 — разбор\n\nСуть: второе, подробнее.\n");
    let c = crash(Job::AnswerStamp, At::End);
    e.app.window.invoke_page_watch();
    fell(jobs, c);
    until(jobs, "новое", || page(&e).contains("второе"));
}

fn after_the_answer() -> Vec<Scenario> {
    vec![
        ("после ответа: ⟳ карточки", the_card_synced),
        ("после ответа: тихое чтение", the_card_read_quietly),
        ("после ответа: «Обновить переписку»", the_conversation_refreshed),
        ("после ответа: размер вложения", the_size_probed),
        ("после ответа: файлы заметкой", the_files_stored),
        ("после ответа: «Спросить базу знаний»", the_base_asked),
        ("после ответа: «В базу знаний»", the_card_exported),
        ("после ответа: похожие и текст похожей", similar_found),
        ("после ответа: новый разбор", the_answer_noticed),
    ]
}

fn of(job: Job) -> Vec<Scenario> {
    match job {
        Job::SyncCard => vec![("⟳ карточки", refreshing_a_card)],
        Job::SyncNew => vec![
            ("новые карточки «На доску»", reading_new_cards),
            ("новые карточки: упало после чтения", a_crash_after_new_cards_were_read),
        ],
        Job::QuietRead => vec![("тихое чтение карточки", the_quiet_read)],
        Job::Conversation => vec![("⟳ «Обновить переписку»", refreshing_the_conversation)],
        Job::Probe => vec![("вложения: размер", the_size_probe)],
        Job::Attachment => vec![
            ("вложения: «Открыть» и «Сохранить…»", opening_and_saving),
            ("вложения: упало после открытия", a_crash_after_opening_changes_nothing),
        ],
        Job::NoteFiles => vec![("заметка с файлом", a_note_from_a_file)],
        Job::NoteDrop => vec![("заметка: уборка файлов", removing_the_files_of_a_note)],
        Job::AskBase => vec![("«Спросить базу знаний»", asking_the_base)],
        Job::ExportCard => vec![("«В базу знаний»", into_the_base)],
        Job::Similar => vec![("похожие решённые", similar_tickets)],
        Job::SimilarText => vec![("текст похожей", the_text_of_a_similar_ticket)],
        Job::AnswerStamp => vec![("отметка разбора", the_stamp_of_the_analysis)],
        _ => Vec::new(),
    }
}

#[test]
fn work_card() {
    run(&[scenarios(Suite::Card, of), only(after_the_answer())].concat());
}
