//! Группа «База знаний» в быстром поиске (1.8.0, Ctrl+K): где стоит, сколько строк, повторы, ход первого чтения, обновление и поздний
//! ответ, просмотр из файла, действия, свой режим и доска только для чтения — пункты 12–19 списка проверок (docs/HISTORY.md «1.8.0»,
//! карта 1.8.0-2). У C# этого нет. Файлы заявок в базе пишет сама выгрузка (`index_kit`).

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/own_kit.rs"]
mod own;
#[path = "common/palette_kit.rs"]
mod pal;
#[path = "common/finder_world.rs"]
mod world;

use common::index_kit::{comment, day, file_of, put_texts, rel, shot, ticket, url_of};
use common::window::{Jobs, clipboard, set_clipboard};
use i_slint_backend_testing::ElementHandle;
use kit::{apply, settle};
use look::{Role, click, find, rect};
use own::{asks_nothing, turn};
use pal::*;
use serde_json::json;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model};
use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};
use ticketboard::PaletteRow;
use ticketboard::export::index;
use ticketboard::intraservice::{Client, Event, Extra, Found};
use ticketboard::shell::Shell;
use world::{Env, card_key, row, run};

const ADDED: &str = "На доске, во «Входящих»";
const NOTHING: &str = "Ни на доске, ни в базе знаний нет";
const INDEX: &str = "base-index.tsv";

// ---------- база ----------

fn put_in(base: &Path, found: &Found, events: &[Event]) {
    let path = base.join(rel(found.id));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, file_of(found, events, &url_of(found.id))).unwrap();
}

/// Заявки «Картридж N» в базе. Дата у всех одна, поэтому по порядку — от большего номера к меньшему.
fn cartridges(base: &Path, ids: impl IntoIterator<Item = i32>) {
    for id in ids {
        put_in(base, &ticket(id, &format!("Картридж {id}"), ""), &[]);
    }
}

/// Много длинных заявок «Картридж N»: чтение базы идёт дольше, чем набирается строка. Файл пишется один раз, дальше меняется номер —
/// тысяча выгрузок сама заняла бы секунды.
fn many(base: &Path, ids: std::ops::RangeInclusive<i32>) {
    let long = "Замена картриджа в принтере на складе, перезагрузка не помогла. ".repeat(60);
    let pattern = file_of(&ticket(777_777, "Картридж 777777", &long), &[], &url_of(777_777));
    for id in ids {
        let path = base.join(rel(id));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, pattern.replace("777777", &id.to_string())).unwrap();
    }
}

/// Доска (сервер отдаёт 900, 901, 902), паузы — ноль.
#[track_caller]
fn start(name: &str, jobs: &Jobs, s: Setup) -> Env {
    let e = boot(name, jobs, s);
    e.app.use_index_pause(Duration::ZERO);
    e
}

#[track_caller]
fn plain(name: &str, jobs: &Jobs) -> Env {
    start(name, jobs, Setup::default())
}

/// Свой режим: Интрасервис выключен.
#[track_caller]
fn alone(name: &str, jobs: &Jobs) -> Env {
    let e = plain(name, jobs);
    turn(&e, false);
    e
}

// ---------- список ----------

fn text(s: &str) -> String {
    s.replace(['\u{a0}', '\u{202f}'], " ")
}

fn line_of(r: &PaletteRow) -> String {
    let name = if r.number.is_empty() { r.title.to_string() } else { format!("{} {}", r.number, r.title) };
    format!("{} {}", r.kind, text(&name))
}

/// Весь список: «вид текст».
fn list(e: &Env) -> Vec<String> {
    rows(e).iter().map(line_of).collect()
}

/// Группа базы знаний: заголовок (или строка хода) и всё до следующего заголовка.
fn group(e: &Env) -> Vec<PaletteRow> {
    let all = rows(e);
    let Some(at) = all.iter().position(|r| r.title.starts_with("База знаний · ")) else { return Vec::new() };
    let end = all[at + 1..].iter().position(|r| r.kind == 0).map_or(all.len(), |n| at + 1 + n);
    all[at..end].to_vec()
}

fn base_list(e: &Env) -> Vec<String> {
    group(e).iter().map(line_of).collect()
}

/// Номера заявок группы базы.
fn base_numbers(e: &Env) -> Vec<String> {
    group(e).iter().filter(|r| r.kind == 1).map(|r| r.number.to_string()).collect()
}

/// Номера заявок группы «Интрасервис».
fn server_numbers(e: &Env) -> Vec<String> {
    let all = rows(e);
    let Some(at) = all.iter().position(|r| r.kind == 0 && r.title.starts_with("Интрасервис")) else { return Vec::new() };
    all[at..].iter().filter(|r| r.kind == 1).map(|r| r.number.to_string()).collect()
}

fn numbers(ids: impl IntoIterator<Item = i32>) -> Vec<String> {
    ids.into_iter().map(|i| format!("#{i}")).collect()
}

/// Дождаться, что группа базы — ровно такая.
#[track_caller]
fn base_is(e: &Env, want: &[&str], what: &str) {
    settle(&e.jobs, Duration::from_secs(5), || base_list(e) == want);
    assert_eq!(base_list(e), want, "{what}; весь список: {:?}", list(e));
}

/// Дождаться заголовка «База знаний · N».
#[track_caller]
fn base_of(e: &Env, total: &str) {
    let head = format!("0 База знаний · {total}");
    settle(&e.jobs, Duration::from_secs(5), || base_list(e).first() == Some(&head));
    assert_eq!(base_list(e).first(), Some(&head), "заголовок группы базы; весь список: {:?}", list(e));
}

fn chosen(e: &Env) -> String {
    let i = selected(e);
    usize::try_from(i).ok().and_then(|i| rows(e).get(i).map(line_of)).unwrap_or_default()
}

/// Стрелками — на заявку с этим номером.
#[track_caller]
fn go_to(e: &Env, number: i32) {
    let want = format!("#{number}");
    let here = |e: &Env| usize::try_from(selected(e)).ok().and_then(|i| rows(e).get(i).map(|r| r.number == want.as_str()));
    for _ in 0..50 {
        press(e, Key::UpArrow);
    }
    for _ in 0..50 {
        if here(e) == Some(true) {
            return;
        }
        press(e, Key::DownArrow);
    }
    panic!("стрелками не дойти до {want}: {:?}", list(e));
}

fn said(e: &Env) -> String {
    e.app.window.get_palette().said.to_string()
}

fn on_screen(e: &Env, part: &str) -> bool {
    !look::texts_with(&e.app.window, part).is_empty()
}

fn shell_opens(e: &Env, answer: Result<(), String>) -> Rc<RefCell<Vec<std::path::PathBuf>>> {
    let opened = Rc::new(RefCell::new(Vec::new()));
    let o = opened.clone();
    e.app.use_shell(Shell {
        open: Rc::new(move |p| {
            o.borrow_mut().push(p.to_path_buf());
            answer.clone()
        }),
        ..Shell::default()
    });
    opened
}

fn opened_urls(e: &Env) -> Rc<RefCell<Vec<String>>> {
    let urls = Rc::new(RefCell::new(Vec::new()));
    let u = urls.clone();
    e.app.use_opener(move |url| u.borrow_mut().push(url.to_string()));
    urls
}

fn reopen_layer(e: &Env) {
    press(e, Key::Escape);
    assert!(!is_open(e), "проверка сама: закрыт");
    open(e);
}

// ---------- 12. группа, её место, сколько строк ----------

fn the_group_stands_between_the_board_and_the_server(jobs: &Jobs) {
    let cards = vec![card(901, "InProgress", "Картридж на складе", json!({}))];
    let e = start("pb-place", jobs, Setup { cards, ..Setup::default() });
    cartridges(&e.base, 807..=810);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "4");
    assert_eq!(
        list(&e),
        [
            "0 На доске · 1",
            "1 #901 Картридж на складе",
            "0 База знаний · 4",
            "1 #810 Картридж 810",
            "1 #809 Картридж 809",
            "1 #808 Картридж 808",
            "3 ещё 1 в базе",
            "0 Интрасервис · 3",
            "1 #900 Заявка 900",
            "1 #902 Заявка 902",
            "3 Все результаты — в окне поиска",
        ],
        "порядок групп, три строки базы и «ещё»"
    );
    assert_eq!(group(&e)[1].place, "Открыта · 01.10.2026", "справа — статус и дата из файла");
}

fn three_found_have_no_more_row(jobs: &Jobs) {
    let e = plain("pb-three", jobs);
    cartridges(&e.base, 808..=810);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_is(&e, &["0 База знаний · 3", "1 #810 Картридж 810", "1 #809 Картридж 809", "1 #808 Картридж 808"], "три найденных — без «ещё»");
    assert_eq!(chosen(&e), "1 #810 Картридж 810", "карточек нет — выбрана первая строка списка, из базы");
}

fn the_base_is_searched_from_three_letters(jobs: &Jobs) {
    let e = plain("pb-letters", jobs);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "кар");
    base_of(&e, "1");
    paste(&e, "ка");
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert!(base_list(&e).is_empty(), "две буквы — базу не спрашивают: {:?}", list(&e));
}

/// Номер — от четырёх цифр (`LinkParser`): три цифры — просто слово.
fn a_number_finds_the_ticket_of_the_base(jobs: &Jobs) {
    let e = plain("pb-number", jobs);
    e.world.cards.lock().unwrap().push(row(8810));
    // в названии номера нет, как и у живых заявок: слово «8810» её бы не нашло
    put_in(&e.base, &ticket(8810, "Картридж", ""), &[]);
    cartridges(&e.base, [8809]);
    open(&e);
    paste(&e, &format!("{}Task/View/8810", e.url));
    base_is(&e, &["0 База знаний · 1", "1 #8810 Картридж"], "ссылка — заявка с этим номером");
    paste(&e, "8810");
    base_is(&e, &["0 База знаний · 1", "1 #8810 Картридж"], "заявка с этим номером");
    e.wait("ответ сервера", || e.count("/api/task/8810") > 0 && !rows(&e).iter().any(|r| r.title.contains("ищу")));
    base_is(&e, &["0 База знаний · 1", "1 #8810 Картридж"], "сервер ответил — группа та же");
    assert_eq!(list(&e).iter().filter(|l| l.starts_with("1 #8810 ")).count(), 1, "заявка одна на весь список: {:?}", list(&e));
    assert_eq!(chosen(&e), "1 #8810 Картридж", "набран номер — выбрана его заявка");
}

/// Набран номер, а карточка его лишь упоминает: пока сервер думает, она не выбрана — Enter открыл бы не то. Такой заявки нет или
/// Интрасервис выключен — ждать нечего: выбрана она.
fn a_card_that_only_mentions_the_number_waits(jobs: &Jobs) {
    let cards = vec![card(900, "Waiting", "Звонок по 8810", json!({}))];
    let e = start("pb-mentions", jobs, Setup { cards, ..Setup::default() });
    e.world.holds.lock().unwrap().push("/api/task/8810".into());
    open(&e);
    paste(&e, "8810");
    settle(&e.jobs, Duration::from_millis(200), || false);
    assert!(list(&e).contains(&"1 #900 Звонок по 8810".to_string()), "проверка сама: карточка видна: {:?}", list(&e));
    assert_eq!(chosen(&e), "", "сервер ещё думает");
    e.world.holds.lock().unwrap().clear();
    answered(&e);
    assert_eq!(chosen(&e), "1 #900 Звонок по 8810", "такой заявки нет, ждать больше нечего: {:?}", list(&e));
    turn(&e, false);
    paste(&e, "8810");
    settle(&e.jobs, Duration::from_secs(3), || !chosen(&e).is_empty());
    assert_eq!(chosen(&e), "1 #900 Звонок по 8810");
}

fn a_number_that_is_a_card_is_not_repeated(jobs: &Jobs) {
    let cards = vec![card(8810, "Waiting", "Картридж на доске", json!({}))];
    let e = start("pb-number-card", jobs, Setup { cards, ..Setup::default() });
    cartridges(&e.base, [8809, 8810]);
    open(&e);
    paste(&e, "картридж");
    base_is(&e, &["0 База знаний · 1", "1 #8809 Картридж 8809"], "8810 показана карточкой");
    paste(&e, "8810");
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert_eq!(list(&e), ["0 На доске · 1", "1 #8810 Картридж на доске"], "номер карточки: только карточка");
}

fn without_a_tickets_folder_there_is_no_group(jobs: &Jobs) {
    // зелёная и без группы — сторожит, что пустой базе не рисуют заголовок
    for (i, make) in [false, true].into_iter().enumerate() {
        let e = plain(&format!("pb-nobase-{i}"), jobs);
        if make {
            fs::create_dir_all(&e.base).unwrap();
            fs::write(e.base.join("заметки.md"), "картридж").unwrap();
        }
        open(&e);
        paste(&e, "картридж");
        answered(&e);
        settle(&e.jobs, Duration::from_millis(500), || false);
        assert!(!list(&e).iter().any(|l| l.contains("База знаний") || l.contains("в базе")), "нет папки tickets: {:?}", list(&e));
    }
}

#[track_caller]
fn up_to_thirty(e: &Env, how: &str) {
    cartridges(&e.base, 801..=835);
    open(e);
    paste(e, "картридж");
    base_of(e, "35");
    // пока сервер не отказал (на Windows это секунды), строк три
    settle(&e.jobs, Duration::from_secs(10), || base_numbers(e).len() == 30);
    assert_eq!(base_numbers(e), numbers((806..=835).rev()), "{how}: до тридцати, «ещё» нажимать не надо");
    assert!(!group(e).iter().any(|r| r.kind == 3 && r.title == "ещё 32 в базе"), "{how}: свёрнутой группы нет: {:?}", base_list(e));
}

fn switched_off_shows_up_to_thirty(jobs: &Jobs) {
    let e = alone("pb-off", jobs);
    up_to_thirty(&e, "выключен");
}

fn not_set_up_shows_up_to_thirty(jobs: &Jobs) {
    let e = plain("pb-nosetup", jobs);
    e.app.use_client(None);
    up_to_thirty(&e, "не настроен");
}

fn a_failed_server_shows_up_to_thirty_above_its_error(jobs: &Jobs) {
    let e = plain("pb-failed", jobs);
    e.app.use_client(Some(Client::new("http://127.0.0.1:1/", "me", "p", Duration::from_secs(5))));
    up_to_thirty(&e, "сервер не отвечает");
    settle(&e.jobs, Duration::from_secs(5), || list(&e).iter().any(|l| l == "0 Интрасервис"));
    let all = list(&e);
    let server = all.iter().position(|l| l == "0 Интрасервис");
    assert!(server.is_some(), "проверка сама: ошибка сервера показана: {all:?}");
    assert_eq!(all[0], "0 База знаний · 35", "база — выше ошибки: {all:?}");
}

// ---------- 13. «ещё N в базе» ----------

#[track_caller]
fn twelve(name: &str, jobs: &Jobs) -> Env {
    let e = plain(name, jobs);
    cartridges(&e.base, 801..=812);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_is(
        &e,
        &["0 База знаний · 12", "1 #812 Картридж 812", "1 #811 Картридж 811", "1 #810 Картридж 810", "3 ещё 9 в базе"],
        "при живом сервере — три и «ещё»",
    );
    e
}

fn enter_on_more_shows_all(jobs: &Jobs) {
    let e = twelve("pb-more-enter", jobs);
    for _ in 0..3 {
        press(&e, Key::DownArrow);
    }
    assert_eq!(chosen(&e), "3 ещё 9 в базе", "«ещё» выбирается стрелками");
    let lists = e.lists().len();
    press(&e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || base_numbers(&e).len() == 12);
    assert_eq!(base_numbers(&e), numbers((801..=812).rev()), "раскрылись все");
    assert!(!group(&e).iter().any(|r| r.kind == 3), "«ещё» больше нет: {:?}", base_list(&e));
    assert!(is_open(&e), "палитра остаётся");
    assert!(!e.app.finder.window().is_visible(), "это не «все результаты»: окно поиска не открывается");
    assert_eq!(chosen(&e), "1 #809 Картридж 809", "выбор — на первой из открывшихся");
    e.fence();
    assert_eq!(e.lists().len(), lists, "раскрытие не спрашивает сервер");
}

fn a_click_on_more_keeps_the_choice(jobs: &Jobs) {
    let e = twelve("pb-more-click", jobs);
    go_to(&e, 811);
    click(e.app.window.window(), &e.app.window, "ещё 9 в базе", Role::ListItem);
    settle(&e.jobs, Duration::from_secs(3), || base_numbers(&e).len() == 12);
    assert_eq!(base_numbers(&e), numbers((801..=812).rev()), "раскрылись все");
    assert_eq!(chosen(&e), "1 #811 Картридж 811", "выбранная заявка осталась выбранной");
}

fn expanding_stops_at_thirty(jobs: &Jobs) {
    let e = plain("pb-more-thirty", jobs);
    cartridges(&e.base, 801..=835);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "35");
    assert_eq!(base_numbers(&e), numbers([835, 834, 833]));
    for _ in 0..3 {
        press(&e, Key::DownArrow);
    }
    assert!(chosen(&e).starts_with("3 ещё "), "проверка сама: выбрано «ещё»: {}", chosen(&e));
    press(&e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || base_numbers(&e).len() > 3);
    assert_eq!(base_numbers(&e), numbers((806..=835).rev()), "не больше тридцати");
}

fn a_new_line_is_folded_again(jobs: &Jobs) {
    let e = twelve("pb-fold", jobs);
    for _ in 0..3 {
        press(&e, Key::DownArrow);
    }
    press(&e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || base_numbers(&e).len() == 12);
    assert_eq!(base_numbers(&e).len(), 12, "проверка сама: раскрыто");
    paste(&e, "картрид");
    answered(&e);
    settle(&e.jobs, Duration::from_secs(3), || base_numbers(&e).len() == 3);
    assert_eq!(base_numbers(&e), numbers([812, 811, 810]), "новая строка — снова три и «ещё»");
}

fn the_group_comes_before_the_server_and_stays(jobs: &Jobs) {
    let e = plain("pb-early", jobs);
    cartridges(&e.base, 806..=810);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    open(&e);
    paste(&e, "картридж");
    let want = ["0 База знаний · 5", "1 #810 Картридж 810", "1 #809 Картридж 809", "1 #808 Картридж 808", "3 ещё 2 в базе"];
    base_is(&e, &want, "группа — до ответа сервера");
    assert!(list(&e).contains(&"0 Интрасервис · ищу…".to_string()), "проверка сама: сервер ещё думает: {:?}", list(&e));
    assert_eq!(chosen(&e), "1 #810 Картридж 810", "сервера не ждут: Enter уже есть что открыть");
    go_to(&e, 809);
    e.world.holds.lock().unwrap().clear();
    answered(&e);
    base_is(&e, &want, "ответ сервера группу не убрал и не сменил");
    assert_eq!(chosen(&e), "1 #809 Картридж 809", "выбор человека остался на своей заявке");
    assert!(e.app.window.get_palette().title.contains("809"), "и просмотр о ней: {}", e.app.window.get_palette().title);
}

/// Первый щелчок раскрывает группу, и на месте «ещё» под мышью уже заявка: вторым её не открывают.
fn a_double_click_on_more_opens_no_ticket(jobs: &Jobs) {
    let e = twelve("pb-more-twice", jobs);
    let (x, y) = look::place(&e.app.window, "ещё 9 в базе", Role::ListItem).centre();
    look::double_click(e.app.window.window(), x, y);
    settle(&e.jobs, Duration::from_millis(300), || false);
    assert_eq!(base_numbers(&e).len(), 12, "раскрылись");
    assert!(is_open(&e), "палитра остаётся");
    assert!(!e.app.finder.window().is_visible(), "заявка под мышью не открыта");
    let (x, y) = look::place(&e.app.window, "#809 Картридж 809", Role::ListItem).centre();
    std::thread::sleep(Duration::from_millis(600)); // иначе это третий и четвёртый щелчки того же места
    look::double_click(e.app.window.window(), x, y);
    assert!(!is_open(&e), "двойной щелчок по самой заявке — открывает");
}

/// Набрано другое, а ответа базы на него ещё нет: найденное по прежней строке не выбрано, и Enter его не откроет.
fn a_row_of_the_older_line_is_not_chosen(jobs: &Jobs) {
    for (name, api) in [("pb-stale-alone", false), ("pb-stale-noapi", true)] {
        let e = plain(name, jobs);
        if api {
            e.app.use_client(None);
        } else {
            turn(&e, false);
        }
        put_in(&e.base, &ticket(811, "Сканер", ""), &[]);
        cartridges(&e.base, [810]);
        let opened = shell_opens(&e, Ok(()));
        open(&e);
        paste(&e, "картридж");
        base_of(&e, "1");
        assert_eq!(chosen(&e), "1 #810 Картридж 810", "проверка сама: {name}");
        e.app.use_index_pause(Duration::from_secs(60)); // базу спросят, когда скажет проверка
        paste(&e, "сканер");
        settle(&e.jobs, Duration::from_millis(150), || false);
        assert_eq!(base_numbers(&e), numbers([810]), "{name}: прежнее пока видно");
        assert!(group(&e)[1].stale, "{name}: и бледно");
        assert_eq!(chosen(&e), "", "{name}: но не выбрано");
        press(&e, Key::Return);
        settle(&e.jobs, Duration::from_millis(100), || false);
        assert!(opened.borrow().is_empty(), "{name}: Enter открыл не то, что набрано: {:?}", opened.borrow());
        e.app.use_index_pause(Duration::ZERO);
        e.app.window.invoke_palette_base();
        base_is(&e, &["0 База знаний · 1", "1 #811 Сканер"], name);
        assert_eq!(chosen(&e), "1 #811 Сканер", "{name}: ответ пришёл — выбрана");
        // короче трёх букв группы нет — сразу, а не после следующего ответа
        for short in ["ск", ""] {
            paste(&e, "сканер");
            base_is(&e, &["0 База знаний · 1", "1 #811 Сканер"], name);
            settle(&e.jobs, Duration::from_millis(100), || false); // и просмотр прочитан: ждать больше нечего
            if short.is_empty() {
                ctrl(&e, "a");
                press(&e, Key::Backspace);
                assert_eq!(line(&e), "", "проверка сама: строка стёрта");
            } else {
                paste(&e, short);
            }
            assert!(base_list(&e).is_empty(), "{name}, «{short}»: группы нет сразу: {:?}", list(&e));
            assert_eq!(chosen(&e), "", "{name}, «{short}»");
        }
    }
}

// ---------- 14. без повторов ----------

fn a_ticket_shown_as_a_card_is_not_repeated(jobs: &Jobs) {
    let cards = (801..=808).map(|n| card(n, "Inbox", &format!("Картридж у {n}"), json!({}))).collect();
    let e = start("pb-cards", jobs, Setup { cards, ..Setup::default() });
    turn(&e, false);
    cartridges(&e.base, 801..=808);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "2");
    let board: Vec<String> =
        rows(&e).iter().take_while(|r| !r.title.starts_with("База")).filter(|r| r.kind == 1).map(|r| r.number.to_string()).collect();
    assert_eq!(board.len(), 6, "проверка сама: шесть карточек показаны: {:?}", list(&e));
    let rest: Vec<String> = numbers((801..=808).rev()).into_iter().filter(|n| !board.contains(n)).collect();
    assert_eq!(base_numbers(&e), rest, "в базе — только те, что карточками не показаны (скрытые за «ещё на доске» — тоже)");
}

fn a_ticket_shown_in_the_base_is_not_repeated_by_the_server(jobs: &Jobs) {
    let e = start("pb-server-dup", jobs, Setup { rows: vec![900, 901, 902], ..Setup::default() });
    cartridges(&e.base, [900, 908, 909, 910]);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "4");
    assert_eq!(base_numbers(&e), numbers([910, 909, 908]));
    assert_eq!(server_numbers(&e), numbers([900, 901, 902]), "900 в базе спрятана за «ещё» — у сервера она есть");
    for _ in 0..3 {
        press(&e, Key::DownArrow);
    }
    press(&e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || base_numbers(&e).len() == 4);
    assert_eq!(base_numbers(&e), numbers([910, 909, 908, 900]), "раскрыли");
    assert_eq!(server_numbers(&e), numbers([901, 902]), "показанная в базе у сервера не повторяется");
}

/// Карточки доски — самые новые из подошедших: на место тех, что уже показаны ими, приходят следующие, и строк — всё равно тридцать.
fn cards_do_not_take_the_places_of_the_group(jobs: &Jobs) {
    let cards = (835..=840).map(|n| card(n, "Inbox", &format!("Картридж у {n}"), json!({}))).collect();
    let e = start("pb-reserve", jobs, Setup { cards, ..Setup::default() });
    turn(&e, false);
    cartridges(&e.base, 801..=840);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "34");
    assert_eq!(base_numbers(&e), numbers((805..=834).rev()));
    assert_eq!(base_list(&e).last().map(String::as_str), Some("2 ещё 4 — уточните слова"));
}

/// Условия — о сервере; без него «тип: дом» — такие же слова, как остальные.
fn conditions_belong_to_the_server(jobs: &Jobs) {
    let e = plain("pb-conditions", jobs);
    put_in(&e.base, &ticket(810, "Сканер", "Стоит в коридоре."), &[]);
    put_in(&e.base, &ticket(811, "Сканер", "Тип: домашний."), &[]);
    open(&e);
    paste(&e, "сканер статус: открыта");
    base_is(&e, &["0 База знаний · 2", "1 #811 Сканер", "1 #810 Сканер"], "условие словом не ищется");
    turn(&e, false);
    paste(&e, "сканер тип: дом");
    base_is(&e, &["0 База знаний · 1", "1 #811 Сканер"], "без сервера условий нет — это слова");
}

// ---------- 15. ход, обновление, поздний ответ ----------

/// Пока база читается, её опять меняют: после первого чтения — ещё одно, иначе новое нашлось бы только при следующем открытии.
fn a_change_during_the_reading_is_not_lost(jobs: &Jobs) {
    let e = alone("pb-again", jobs);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    // чтение кончилось, а его ответ ещё не разобран
    let until = Instant::now() + Duration::from_secs(5);
    while !e.dir.join(INDEX).is_file() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(e.dir.join(INDEX).is_file(), "проверка сама: указатель собран");
    cartridges(&e.base, [811]);
    e.app.window.invoke_palette_refresh();
    base_is(&e, &["0 База знаний · 2", "1 #811 Картридж 811", "1 #810 Картридж 810"], "и то, что добавили посреди чтения");
}

/// Указателю негде лечь (диск полон, нет прав): сказано, почему группы нет.
fn a_failed_reading_is_said(jobs: &Jobs) {
    let e = alone("pb-unreadable", jobs);
    cartridges(&e.base, [810]);
    fs::create_dir_all(e.dir.join(INDEX).join("занято")).unwrap();
    open(&e);
    paste(&e, "картридж");
    let failed = |e: &Env| list(e).iter().any(|l| l.starts_with("2 База знаний не прочиталась: ") && l.len() > 60);
    settle(&e.jobs, Duration::from_secs(8), || failed(&e));
    assert!(failed(&e), "{:?}", list(&e));
}

fn the_first_reading_shows_progress_and_then_the_results(jobs: &Jobs) {
    let e = alone("pb-progress", jobs);
    many(&e.base, 1001..=2200);
    open(&e);
    paste(&e, "картридж");
    // по одному ответу за раз: строка хода видна между ними
    let mut notes: Vec<String> = Vec::new();
    let until = Instant::now() + Duration::from_secs(60);
    let ready = |e: &Env| base_list(e).first().is_some_and(|h| h == "0 База знаний · 1 200");
    while !ready(&e) && Instant::now() < until {
        let job = {
            let mut all = e.jobs.lock().unwrap();
            (!all.is_empty()).then(|| all.remove(0))
        };
        match job {
            Some(job) => job(),
            None => std::thread::sleep(Duration::from_millis(1)),
        }
        slint::platform::update_timers_and_animations();
        notes.extend(rows(&e).iter().filter(|r| r.title.contains("читаю впервые")).map(line_of));
        assert!(!list(&e).iter().any(|l| l.contains("не прочиталась")), "читается, а не сломалась: {:?}", list(&e));
        if notes.is_empty() && !ready(&e) && Instant::now() > until - Duration::from_secs(40) {
            break;
        }
    }
    notes.dedup();
    let counted = notes.iter().any(|n| {
        n.strip_prefix("2 База знаний · читаю впервые: ")
            .and_then(|r| r.strip_suffix(" из 1 200"))
            .and_then(|r| r.replace(' ', "").parse::<usize>().ok())
            .is_some_and(|read| read <= 1200)
    });
    assert!(counted, "пока база читается впервые — строка «читаю впервые: N из 1 200»: {notes:?}; {:?}", list(&e));
    assert!(ready(&e), "дочитали — результаты пришли сами: {:?}", base_list(&e));
    assert!(!rows(&e).iter().any(|r| r.title.contains("читаю впервые")), "строки хода больше нет");
    assert_eq!(base_numbers(&e)[0], "#2200");
}

/// Указатель есть, а файлов прибавилось: ищется сразу по тому, что есть, дочитали — заново; «впервые» — неправда.
fn the_former_index_answers_while_the_new_one_is_built(jobs: &Jobs) {
    let e = alone("pb-former", jobs);
    cartridges(&e.base, [810]);
    index::refresh(&e.base, &e.dir.join(INDEX), &mut |_| {}, &|| false);
    many(&e.base, 1001..=2200);
    let step = || {
        let job = {
            let mut all = e.jobs.lock().unwrap();
            (!all.is_empty()).then(|| all.remove(0))
        };
        let any = job.is_some();
        job.map_or_else(|| std::thread::sleep(Duration::from_millis(1)), |job| job());
        slint::platform::update_timers_and_animations();
        any
    };
    let until = Instant::now() + Duration::from_secs(60);
    e.app.use_index_pause(Duration::from_secs(60));
    open(&e);
    while !step() && Instant::now() < until {} // первая партия прочитана
    paste(&e, "картридж");
    assert!(!list(&e).iter().any(|l| l.contains("впервые")), "база читается не впервые: {:?}", list(&e));
    e.app.use_index_pause(Duration::ZERO);
    e.app.window.invoke_palette_base();
    let mut heads: Vec<String> = Vec::new();
    while heads.last().is_none_or(|h| h != "0 База знаний · 1 201") && Instant::now() < until {
        step();
        assert!(!list(&e).iter().any(|l| l.contains("впервые")), "{:?}", list(&e));
        heads.extend(base_list(&e).into_iter().next());
        heads.dedup();
    }
    assert_eq!(heads, ["0 База знаний · 1", "0 База знаний · 1 201"], "сначала — что уже есть, потом — всё");
}

fn a_second_reading_does_not_say_first_time(jobs: &Jobs) {
    let e = alone("pb-second", jobs);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    press(&e, Key::Escape);
    cartridges(&e.base, [811]);
    open(&e);
    let seen = RefCell::new(false);
    settle(&e.jobs, Duration::from_secs(5), || {
        if rows(&e).iter().any(|r| r.title.contains("впервые")) {
            *seen.borrow_mut() = true;
        }
        base_numbers(&e).len() == 2
    });
    assert_eq!(base_numbers(&e), numbers([811, 810]), "новый файл подхвачен при открытии");
    assert!(!*seen.borrow(), "указатель уже есть — «читаю впервые» не говорится");
}

fn a_closed_layer_refreshes_at_the_next_opening(jobs: &Jobs) {
    let e = alone("pb-reopen", jobs);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    fs::remove_file(e.base.join(rel(810))).unwrap();
    cartridges(&e.base, [820]);
    press(&e, Key::Escape);
    let was = fs::read(e.dir.join(INDEX)).unwrap();
    e.app.window.invoke_palette_refresh(); // так говорит заход: база сменилась
    settle(&e.jobs, Duration::from_millis(400), || false);
    assert!(fs::read(e.dir.join(INDEX)).unwrap() == was, "закрытый слой базу после каждого захода не перечитывает");
    open(&e);
    base_is(&e, &["0 База знаний · 1", "1 #820 Картридж 820"], "удалённый исчез, новый появился");
}

fn a_changed_folder_refreshes_the_open_layer(jobs: &Jobs) {
    let e = alone("pb-folder", jobs);
    cartridges(&e.base, [810]);
    let other = e.dir.join("other-base");
    cartridges(&other, [830, 831]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    apply(&e, |s| s.knowledge_dir = other.display().to_string());
    base_is(&e, &["0 База знаний · 2", "1 #831 Картридж 831", "1 #830 Картридж 830"], "другая папка — другая база");
}

/// Папку сменили кнопкой окна поиска, а слой открыт: он ищет уже в новой.
fn a_folder_chosen_in_the_search_window_is_the_new_base(jobs: &Jobs) {
    let e = plain("pb-folder-finder", jobs);
    cartridges(&e.base, [810]);
    let other = e.dir.join("other-base");
    cartridges(&other, [830, 831]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    let dir = other.display().to_string();
    e.app.use_folder_picker(move |_| Some(dir.clone()));
    e.app.finder.invoke_choose_folder();
    base_is(&e, &["0 База знаний · 2", "1 #831 Картридж 831", "1 #830 Картридж 830"], "другая папка — другая база");
}

/// Ответ прежней базы пришёл, а папку уже сменили: её заявки в группе не появляются и на миг.
fn a_late_answer_of_the_former_folder_is_dropped(jobs: &Jobs) {
    let e = alone("pb-folder-late", jobs);
    put_in(&e.base, &ticket(810, "Сканер", ""), &[]);
    let other = e.dir.join("other-base");
    put_in(&other, &ticket(830, "Сканер", ""), &[]);
    open(&e);
    paste(&e, "картридж");
    settle(&e.jobs, Duration::from_millis(500), || false);
    paste(&e, "сканер");
    let until = Instant::now() + Duration::from_secs(5);
    while e.jobs.lock().unwrap().is_empty() && Instant::now() < until {
        slint::platform::update_timers_and_animations();
        std::thread::sleep(Duration::from_millis(5));
    }
    let late = std::mem::take(&mut *e.jobs.lock().unwrap());
    assert!(!late.is_empty(), "проверка сама: поиск по прежней базе ответил");
    // папку сменили — окно узнаёт об этом раньше, чем разберёт ответ
    apply(&e, |s| s.knowledge_dir = other.display().to_string());
    late.into_iter().for_each(|job| job());
    assert!(!list(&e).iter().any(|l| l.contains("#810")), "заявка прежней базы: {:?}", list(&e));
    base_is(&e, &["0 База знаний · 1", "1 #830 Сканер"], "новая база");
}

/// Папку сменили посреди чтения прежней: её не дочитывают — на медленном диске это минуты, — и её указатель не пишется.
fn a_changed_folder_stops_the_reading_of_the_former_one(jobs: &Jobs) {
    let e = alone("pb-folder-stop", jobs);
    many(&e.base, 1001..=2600);
    let other = e.dir.join("other-base");
    cartridges(&other, [830]);
    open(&e);
    paste(&e, "картридж");
    e.wait("читается прежняя", || rows(&e).iter().any(|r| r.title.contains("читаю впервые")));
    apply(&e, |s| s.knowledge_dir = other.display().to_string());
    let until = Instant::now() + Duration::from_secs(20);
    while !e.dir.join(INDEX).is_file() && Instant::now() < until {
        settle(&e.jobs, Duration::from_millis(1), || false);
    }
    let first = fs::read_to_string(e.dir.join(INDEX)).unwrap_or_default();
    assert!(
        first.lines().next().is_some_and(|l| l.contains("other-base")),
        "первым записан указатель новой папки: {:?}",
        first.lines().next()
    );
    base_is(&e, &["0 База знаний · 1", "1 #830 Картридж 830"], "новая база");
}

/// Папка базы на сетевом диске, а диск не подключён: ищется по указателю, что есть; в просмотре — почему текста нет.
fn an_unreachable_folder_is_still_searched(jobs: &Jobs) {
    let e = alone("pb-away", jobs);
    cartridges(&e.base, [810]);
    let away = format!("{}\0нет диска", e.base.display());
    index::refresh(&e.base, &e.dir.join(INDEX), &mut |_| {}, &|| false);
    let built = fs::read_to_string(e.dir.join(INDEX)).unwrap();
    let head = built.lines().next().unwrap();
    let away_head = head.replace(&e.base.display().to_string(), &ticketboard::export::one_line(&away));
    assert_ne!(head, away_head, "проверка сама: указатель той же базы, но с другим путём");
    fs::write(e.dir.join(INDEX), built.replacen(head, &away_head, 1)).unwrap();
    apply(&e, |s| s.knowledge_dir = away.clone());
    let opened = shell_opens(&e, Ok(()));
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert_eq!(list(&e), ["0 База знаний · 1", "1 #810 Картридж 810"], "обход папки не удался — найденное остаётся");
    assert_eq!(e.app.window.get_palette().failed, "папка базы знаний недоступна", "а не «файла нет»");
    press(&e, Key::Return);
    assert_eq!(said(&e), "папка базы знаний недоступна");
    assert!(opened.borrow().is_empty());
}

fn an_export_while_open_refreshes_the_group(jobs: &Jobs) {
    let e = start("pb-export", jobs, Setup { rows: vec![702185], ..Setup::default() });
    put_in(&e.base, &ticket(810, "Сканер", ""), &[]);
    open(&e);
    paste(&e, "описание");
    answered(&e);
    go_to(&e, 702185);
    assert!(base_numbers(&e).is_empty(), "проверка сама: в базе такого ещё нет: {:?}", list(&e));
    ctrl(&e, "e");
    e.wait("выгружено", || said(&e).starts_with("в базе знаний: "));
    base_of(&e, "1");
    assert_eq!(base_numbers(&e), numbers([702185]), "выгруженная — в группе базы");
    assert!(server_numbers(&e).is_empty(), "и у сервера не повторяется: {:?}", list(&e));
    assert!(chosen(&e).starts_with("1 #702185 "), "выбор на той же заявке: {}", chosen(&e));
}

fn a_late_answer_for_an_older_line_is_dropped(jobs: &Jobs) {
    let e = alone("pb-late", jobs);
    put_in(&e.base, &ticket(810, "Сканер", ""), &[]);
    cartridges(&e.base, [809]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    paste(&e, "ы");
    settle(&e.jobs, Duration::from_millis(500), || false);
    paste(&e, "сканер");
    // ответ про «сканер» прислан, но ещё не разобран
    let until = Instant::now() + Duration::from_secs(5);
    while e.jobs.lock().unwrap().is_empty() && Instant::now() < until {
        slint::platform::update_timers_and_animations();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!e.jobs.lock().unwrap().is_empty(), "проверка сама: поиск по базе идёт в потоке и ответил");
    e.app.use_index_pause(Duration::from_secs(30));
    paste(&e, "принтер");
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert!(!base_numbers(&e).contains(&"#810".to_string()), "ответ на прежнюю строку отброшен: {:?}", list(&e));
}

// ---------- 16. просмотр ----------

fn told() -> (Found, Vec<Event>) {
    let mut t = ticket(810, "Картридж в бухгалтерии", "Печатает полосами.");
    t.status = "Закрыта".into();
    t.extra = Some(Extra { service: Some("Печать".into()), closed: Some(day("2026-11-05")), ..Extra::default() });
    let mut internal = comment("Сидорова Мария", "Заказала новый картридж.");
    internal.is_public = Some(false);
    let mut last = comment("Петрова Анна", "Заменили, печатает.");
    last.status = "Закрыта".into();
    (t, vec![last, internal, comment("Иванов Иван", "Пришлите фото листа.")]) // как у сервера: свежие сверху
}

/// Переписка просмотра сверху вниз.
fn talk(e: &Env) -> Vec<(String, String, bool, String)> {
    e.app
        .window
        .get_palette()
        .talk
        .iter()
        .filter(|c| !c.text.is_empty())
        .map(|c| (c.author.to_string(), c.when.to_string(), c.internal, c.text.to_string()))
        .collect()
}

fn the_preview_shows_the_whole_file_and_asks_nothing(jobs: &Jobs) {
    let e = plain("pb-preview", jobs);
    e.world.cards.lock().unwrap().push(row(810));
    let (t, events) = told();
    put_in(&e.base, &t, &events);
    e.world.holds.lock().unwrap().push("/api/task/".into());
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "1");
    assert_eq!(group(&e)[1].place, "Закрыта · 05.11.2026");
    // сервер мог ответить раньше базы: тогда на миг выбрана его заявка, и просмотр о ней уже спросил
    settle(&e.jobs, Duration::from_millis(400), || false);
    asks_nothing(&e, "просмотр заявки из базы", 700, || {
        go_to(&e, 810);
    });
    e.wait("переписка из файла", || e.app.window.get_palette().talk.row_count() > 0);
    assert_eq!(e.count("/api/task/810"), 0, "карточку заявки из базы у сервера не спрашивают: {:?}", e.paths());
    let p = e.app.window.get_palette();
    assert!(p.title.contains("810") && p.title.contains("Картридж в бухгалтерии"), "название: {}", p.title);
    assert_eq!(p.meta, "Закрыта · Печать · 05.11.2026");
    assert_eq!(p.description, "Печатает полосами.");
    assert_eq!((p.failed.as_str(), p.busy), ("", false));
    let want = |a: &str, internal: bool, text: &str| (a.to_string(), "02.10.2026 12:00".to_string(), internal, text.to_string());
    assert_eq!(
        talk(&e),
        [
            want("Петрова Анна", false, "Заменили, печатает."),
            want("Сидорова Мария", true, "Заказала новый картридж."),
            want("Иванов Иван", false, "Пришлите фото листа."),
        ],
        "вся переписка, новые сверху: кто, когда, внутренний, текст"
    );
    for text in
        ["Пришлите фото листа.", "Заказала новый картридж.", "Заменили, печатает.", "Петрова Анна · Закрыта", "Сидорова Мария · внутр."]
    {
        assert!(on_screen(&e, text), "в просмотре видно «{text}»");
    }
    // дальше — чужая строка: переписки базы в ней нет
    press(&e, Key::DownArrow);
    assert!(!chosen(&e).starts_with("1 #810 "), "проверка сама: выбрана другая");
    assert_eq!(e.app.window.get_palette().talk.row_count(), 0, "переписка прежней не остаётся: {}", chosen(&e));
}

/// Стрелки идут с найденной сервером на заявку базы быстрее паузы чтения: спрашивать уже не о чём, просмотр — из файла.
fn a_pending_reading_does_not_ask_about_the_base(jobs: &Jobs) {
    let e = plain("pb-pending", jobs);
    e.world.cards.lock().unwrap().push(row(810));
    put_in(&e.base, &ticket(810, "Картридж", "Описание из файла."), &[]);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "1");
    e.app.use_preview_delay(Duration::from_millis(300));
    go_to(&e, 900);
    press(&e, Key::UpArrow);
    assert_eq!(chosen(&e), "1 #810 Картридж", "проверка сама: выбрана заявка базы");
    settle(&e.jobs, Duration::from_millis(800), || false);
    assert_eq!(e.count("/api/task/810"), 0, "о заявке базы сервер не спрашивают: {:?}", e.paths());
    assert_eq!(e.app.window.get_palette().description, "Описание из файла.");
}

fn a_long_talk_scrolls(jobs: &Jobs) {
    let e = alone("pb-scroll", jobs);
    let events: Vec<Event> = (1..=30).map(|i| comment("Иванов Иван", &format!("реплика номер {i:02}"))).collect();
    put_in(&e.base, &ticket(810, "Картридж", "Описание."), &events);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    e.wait("переписка из файла", || e.app.window.get_palette().talk.row_count() >= 30);
    let layer = rect(&layer(&e)[0]);
    let y = |e: &Env, text: &str| {
        ElementHandle::find_by_accessible_label(&e.app.window, text).map(|h| rect(&h)).find(|r| r.h > 0.0).map(|r| r.y)
    };
    let (first, last) = (y(&e, "реплика номер 01"), y(&e, "реплика номер 30"));
    let far =
        if first.unwrap_or(f32::MAX) > last.unwrap_or(f32::MAX) { "реплика номер 01" } else { "реплика номер 30" };
    assert!(y(&e, far).is_none_or(|y| y > layer.bottom() - 40.0), "проверка сама: переписка длиннее места");
    for _ in 0..80 {
        e.app.window.window().dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(layer.right() - 100.0, layer.y + 160.0),
            delta_x: 0.0,
            delta_y: -200.0,
        });
        slint::platform::update_timers_and_animations();
    }
    let at = y(&e, far);
    assert!(at.is_some_and(|y| y > layer.y && y < layer.bottom() - 30.0), "прокрутили — «{far}» на виду: {at:?}, слой {layer:?}");
}

fn a_file_that_is_gone_is_said(jobs: &Jobs) {
    let e = alone("pb-gone", jobs);
    put_in(&e.base, &ticket(809, "Картридж старый", "Текст пропавшей."), &[]);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "2");
    fs::remove_file(e.base.join(rel(809))).unwrap();
    go_to(&e, 809);
    settle(&e.jobs, Duration::from_secs(3), || on_screen(&e, "файла заявки в базе уже нет"));
    assert!(on_screen(&e, "файла заявки в базе уже нет"), "просмотр говорит, что файла нет: {:?}", own::shown(&e.app.window));
    assert_eq!(e.app.window.get_palette().talk.row_count(), 0);
    let opened = shell_opens(&e, Ok(()));
    press(&e, Key::Return);
    assert_eq!(said(&e), "файла заявки в базе уже нет");
    assert!(opened.borrow().is_empty(), "открывать нечего: {:?}", opened.borrow());
    // а эту прочитали, и только потом её удалили
    go_to(&e, 810);
    e.wait("прочитана", || !e.app.window.get_palette().busy);
    fs::remove_file(e.base.join(rel(810))).unwrap();
    press(&e, Key::Return);
    assert_eq!(said(&e), "файла заявки в базе уже нет");
    assert!(opened.borrow().is_empty(), "открывать нечего: {:?}", opened.borrow());
}

/// Файл выбранной переписали или вернули — просмотр читает его снова, а место в нём остаётся: это та же заявка.
fn a_rewritten_file_is_read_again(jobs: &Jobs) {
    let e = plain("pb-reread", jobs);
    e.world.cards.lock().unwrap().push(row(810));
    let old = ticket(810, "Заявка из базы", "Прежнее описание.");
    put_in(&e.base, &old, &[comment("Иванов Иван", "Прежний ответ.")]);
    open(&e);
    paste(&e, "заявка");
    answered(&e);
    base_of(&e, "1");
    go_to(&e, 810);
    let shown = |e: &Env, text: &str| e.app.window.get_palette().description.contains(text);
    e.wait("прежнее описание", || shown(&e, "Прежнее описание."));
    let about = e.app.window.get_palette().about;
    // переписали, пока слой закрыт
    put_in(&e.base, &ticket(810, "Заявка из базы", "Новое описание."), &[comment("Иванов Иван", "Новый ответ.")]);
    reopen_layer(&e);
    e.wait("новое описание", || shown(&e, "Новое описание."));
    assert_eq!(talk(&e).iter().map(|c| c.3.as_str()).collect::<Vec<_>>(), ["Новый ответ."]);
    assert_eq!(e.app.window.get_palette().about, about, "просмотр тот же: место в нём не сброшено");
    // пропал и вернулся под другим именем
    let file = e.base.join(rel(810));
    fs::remove_file(&file).unwrap();
    press(&e, Key::DownArrow);
    go_to(&e, 810);
    e.wait("файла нет", || e.app.window.get_palette().failed.contains("уже нет"));
    fs::write(file.with_file_name("810 — Заявка.md"), file_of(&old, &[], &url_of(810))).unwrap();
    reopen_layer(&e);
    e.wait("файл снова есть", || shown(&e, "Прежнее описание.") && e.app.window.get_palette().failed.is_empty());
    // «В базу знаний» переписывает его при открытом слое
    ctrl(&e, "e");
    e.wait("выгружено", || said(&e).starts_with("в базе знаний"));
    e.wait("выгруженное описание", || shown(&e, "Описание заявки 810."));
}

// ---------- 17. действия ----------

fn enter_on_a_ticket_that_is_a_card_shows_the_card(jobs: &Jobs) {
    let cards = vec![card(810, "Waiting", "Совсем другое название", json!({}))];
    let e = start("pb-enter-card", jobs, Setup { cards, ..Setup::default() });
    cartridges(&e.base, [810]);
    let opened = shell_opens(&e, Ok(()));
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    go_to(&e, 810);
    assert_eq!(e.app.window.get_palette().open_label, "Открыть на доске");
    press(&e, Key::Return);
    assert!(!is_open(&e), "палитра закрыта");
    assert_eq!(e.app.window.get_selected_key(), card_key(810).as_str(), "выбрана карточка");
    assert!(e.app.window.get_panel_open(), "панель открыта");
    assert!(!e.app.finder.window().is_visible());
    assert!(opened.borrow().is_empty(), "файл не открывается");
}

fn enter_with_a_server_opens_the_search_window(jobs: &Jobs) {
    let e = plain("pb-enter-finder", jobs);
    e.world.cards.lock().unwrap().push(row(8810));
    cartridges(&e.base, [8810]);
    let opened = shell_opens(&e, Ok(()));
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "1");
    go_to(&e, 8810);
    assert_eq!(e.app.window.get_palette().open_label, "Открыть в окне поиска");
    press(&e, Key::Return);
    e.wait("окно поиска показало заявку", || {
        !is_open(&e) && e.app.finder.window().is_visible() && e.app.finder.get_preview_title().starts_with("#8810")
    });
    assert!(opened.borrow().is_empty(), "при сервере файл не открывается");
}

#[track_caller]
fn opens_the_file(e: &Env) {
    cartridges(&e.base, [810]);
    let opened = shell_opens(e, Ok(()));
    open(e);
    paste(e, "картридж");
    base_of(e, "1");
    go_to(e, 810);
    press(e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || !opened.borrow().is_empty());
    assert_eq!(*opened.borrow(), [e.base.join(rel(810))], "файл заявки — в программе для .md");
    assert!(!e.app.finder.window().is_visible(), "окно поиска без сервера не открывается");
}

fn enter_without_intraservice_opens_the_file(jobs: &Jobs) {
    opens_the_file(&alone("pb-enter-file", jobs));
}

fn enter_with_no_api_opens_the_file(jobs: &Jobs) {
    let e = plain("pb-enter-noapi", jobs);
    e.app.use_client(None);
    opens_the_file(&e);
}

/// API настроен, а сервер не отвечает (VPN выключен): окно поиска спросило бы его же.
fn enter_with_a_dead_server_opens_the_file(jobs: &Jobs) {
    let e = plain("pb-enter-dead", jobs);
    e.app.use_client(Some(Client::new("http://127.0.0.1:1/", "me", "p", Duration::from_secs(5))));
    cartridges(&e.base, [810]);
    let opened = shell_opens(&e, Ok(()));
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    e.wait("ошибка сервера", || list(&e).iter().any(|l| l == "0 Интрасервис"));
    go_to(&e, 810);
    assert_eq!(e.app.window.get_palette().open_label, "Открыть файл заявки");
    press(&e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || !opened.borrow().is_empty());
    assert_eq!(*opened.borrow(), [e.base.join(rel(810))]);
    assert!(!e.app.finder.window().is_visible());
}

fn a_file_that_does_not_open_is_said(jobs: &Jobs) {
    let e = alone("pb-enter-fail", jobs);
    cartridges(&e.base, [810]);
    let opened = shell_opens(&e, Err("нет программы для .md".into()));
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    go_to(&e, 810);
    press(&e, Key::Return);
    settle(&e.jobs, Duration::from_secs(3), || said(&e).contains("нет программы для .md"));
    assert_eq!(opened.borrow().len(), 1, "пробовали открыть");
    assert!(said(&e).contains("нет программы для .md"), "сказано, почему не открылся: {}", said(&e));
    assert!(is_open(&e), "палитра остаётся — иначе прочитать негде");
    let opened = shell_opens(&e, Ok(()));
    press(&e, Key::Return);
    assert_eq!((opened.borrow().len(), said(&e).as_str()), (1, ""), "открылся — прежней ошибки нет");
}

fn ctrl_o_gives_the_link_from_the_file(jobs: &Jobs) {
    for (i, on) in [false, true].into_iter().enumerate() {
        let e = plain(&format!("pb-link-{i}"), jobs);
        turn(&e, on);
        cartridges(&e.base, [810]);
        let urls = opened_urls(&e);
        open(&e);
        paste(&e, "картридж");
        base_of(&e, "1");
        go_to(&e, 810);
        ctrl(&e, "o");
        assert_eq!(*urls.borrow(), [url_of(810)], "Интрасервис {on}: ссылка заявки из файла");
    }
}

#[track_caller]
fn chosen_from_base(name: &str, jobs: &Jobs) -> Env {
    let e = plain(name, jobs);
    e.world.cards.lock().unwrap().push(row(810));
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "1");
    go_to(&e, 810);
    e
}

fn ctrl_b_adds_a_ticket_of_the_base(jobs: &Jobs) {
    let e = chosen_from_base("pb-add", jobs);
    let before = e.count("/api/task/810");
    ctrl(&e, "b");
    assert_eq!(said(&e), ADDED);
    assert_eq!(e.column(0).len(), 1, "карточка во «Входящих»");
    e.wait("и прочитана с сервера", || e.count("/api/task/810") > before);
    e.app.save_now();
    let saved = fs::read_to_string(e.dir.join("tickets.json")).unwrap();
    assert!(saved.contains("810"), "записана: {saved}");
    assert_eq!(list(&e).iter().filter(|l| l.starts_with("1 #810 ")).count(), 1, "в списке одна: {:?}", list(&e));
    assert!(chosen(&e).starts_with("1 #810 "), "выбор на ней: {}", chosen(&e));
}

/// Название заявки подходит строке: она переходит в «На доске», и просмотр — о карточке, а не пустой.
fn ctrl_b_keeps_the_preview(jobs: &Jobs) {
    let e = plain("pb-add-shown", jobs);
    e.world.cards.lock().unwrap().push(world::Row { name: "Картридж 810".into(), ..row(810) });
    let life = json!({"TaskLifetimes": [{"Date": "2026-10-02T14:00:48", "EditorId": 1, "Editor": "Иванов Иван", "Comments": "Ответ с сервера."}],
        "Statuses": [], "Paginator": {"Count": 1, "Page": 1, "PageCount": 1}});
    e.world.lives.lock().unwrap().insert(810, life.to_string());
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "1");
    go_to(&e, 810);
    ctrl(&e, "b");
    assert_eq!(list(&e)[..2], ["0 На доске · 1", "1 #810 Картридж 810"], "карточка — в «На доске»");
    assert_eq!(chosen(&e), "1 #810 Картридж 810");
    assert_eq!(said(&e), ADDED, "сказанное не пропало");
    e.wait("описание и последний комментарий", || {
        let p = e.app.window.get_palette();
        p.description.contains("Описание заявки 810.") && p.note.contains("Ответ с сервера.")
    });
    assert_eq!(said(&e), ADDED);
}

/// Заявка уже на доске, а названа там иначе — строка о ней стоит в группе базы: второй карточки не будет.
fn ctrl_b_does_not_repeat_a_card(jobs: &Jobs) {
    let cards = vec![card(810, "Waiting", "Совсем другое название", json!({}))];
    let e = start("pb-add-twice", jobs, Setup { cards, ..Setup::default() });
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    go_to(&e, 810);
    assert!(!e.app.window.get_palette().can_add, "кнопка погашена");
    ctrl(&e, "b");
    assert_eq!(said(&e), "Уже на доске");
    assert!(e.column(0).is_empty(), "второй карточки нет");
}

/// Без сервера «На доску» нет: карточка осталась бы без ссылки и статуса, и сказать об этом было бы некому.
fn ctrl_b_needs_the_api(jobs: &Jobs) {
    let e = plain("pb-add-noapi", jobs);
    e.app.use_client(None);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    go_to(&e, 810);
    assert!(!e.app.window.get_palette().can_add, "кнопка погашена");
    ctrl(&e, "b");
    assert!(e.column(0).is_empty(), "на доску не добавлено");
}

fn ctrl_e_exports_a_ticket_of_the_base(jobs: &Jobs) {
    let e = chosen_from_base("pb-e", jobs);
    let before = e.count("/api/task/810");
    ctrl(&e, "e");
    e.wait("выгружено", || said(&e).starts_with("в базе знаний"));
    assert!(e.count("/api/task/810") > before, "заявка прочитана с сервера");
}

fn ctrl_enter_asks_about_a_ticket_of_the_base(jobs: &Jobs) {
    let e = chosen_from_base("pb-ask", jobs);
    ctrl(&e, Key::Return);
    e.wait("запрос готов", || said(&e).starts_with("запрос агенту в буфере ("));
    let clip = e.clip.borrow();
    assert_eq!(clip.len(), 1);
    assert!(clip[0].contains("810"), "{}", clip[0]);
}

// ---------- 18. свой режим ----------

fn own_mode_searches_the_base_without_a_request(jobs: &Jobs) {
    let e = alone("pb-own", jobs);
    let (t, events) = told();
    put_in(&e.base, &t, &events);
    put_in(&e.base, &ticket(8010, "Сканер", ""), &[]);
    asks_nothing(&e, "Ctrl+K по базе словами, номером, просмотр и клавиши", 700, || {
        open(&e);
        paste(&e, "фото листа");
        base_is(&e, &["0 База знаний · 1", "1 #810 Картридж в бухгалтерии"], "слова переписки");
        e.wait("переписка в просмотре", || e.app.window.get_palette().talk.row_count() > 0);
        paste(&e, "8010");
        base_is(&e, &["0 База знаний · 1", "1 #8010 Сканер"], "номер");
        for name in ["На доску (Ctrl+B)", "В базу знаний (Ctrl+E)", "Спросить базу знаний (Ctrl+Enter)"]
        {
            assert!(find(&e.app.window, name, Role::Button).is_empty(), "без Интрасервиса «{name}» нет");
        }
        ctrl(&e, "b");
        ctrl(&e, "e");
        ctrl(&e, Key::Return);
    });
    assert!(e.column(0).is_empty(), "на доску не добавлено");
    assert!(e.clip.borrow().is_empty(), "в буфер ничего");
    assert!(!list(&e).iter().any(|l| l.contains("нет") || l.contains("Интрасервис")), "нашлось — «нет» не говорится: {:?}", list(&e));
}

fn own_mode_says_nothing_found_anywhere(jobs: &Jobs) {
    let e = alone("pb-own-none", jobs);
    cartridges(&e.base, [810]);
    open(&e);
    for line in ["чего-то такого", "702999"] {
        paste(&e, line);
        settle(&e.jobs, Duration::from_secs(3), || list(&e) == [format!("2 {NOTHING}")]);
        assert_eq!(list(&e), [format!("2 {NOTHING}")], "«{line}»");
    }
}

fn own_mode_without_a_base_says_the_board_has_none(jobs: &Jobs) {
    // как в 1.7.0: зелёная и без группы
    let e = alone("pb-own-nobase", jobs);
    open(&e);
    paste(&e, "чего-то такого");
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert_eq!(list(&e), ["2 На доске нет"]);
    // база была, и её папку удалили: указатель ещё помнит заявки, а искать в них нечего
    cartridges(&e.base, [810]);
    reopen_layer(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    fs::remove_dir_all(e.base.join("tickets")).unwrap();
    reopen_layer(&e);
    settle(&e.jobs, Duration::from_secs(3), || list(&e) == ["2 На доске нет"]);
    assert_eq!(list(&e), ["2 На доске нет"], "заявок удалённой базы нет");
    paste(&e, "чего-то такого");
    settle(&e.jobs, Duration::from_millis(500), || false);
    assert_eq!(list(&e), ["2 На доске нет"], "и о ней не говорится");
}

// ---------- 19. указатель и доска только для чтения ----------

fn the_index_lives_beside_the_data_not_in_the_base(jobs: &Jobs) {
    let e = alone("pb-index", jobs);
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    assert_eq!(index::INDEX_FILE, INDEX);
    assert!(e.dir.join(INDEX).is_file(), "указатель — рядом с tickets.json");
    assert!(!e.base.join(INDEX).exists(), "в папке базы его нет");
}

fn a_read_only_board_reads_the_index_and_never_writes_it(jobs: &Jobs) {
    let e = start("pb-readonly", jobs, Setup { owner: false, ..Setup::default() });
    cartridges(&e.base, [810]);
    let at = e.dir.join(INDEX);
    index::refresh(&e.base, &at, &mut |_| {}, &|| false);
    let was = fs::read(&at).expect("проверка сама: указатель собран");
    cartridges(&e.base, [811]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "1");
    assert_eq!(base_numbers(&e), numbers([810]), "ищется по тому, что есть в указателе");
    reopen_layer(&e);
    settle(&e.jobs, Duration::from_millis(700), || false);
    assert_eq!(fs::read(&at).unwrap(), was, "только для чтения: указатель не переписан");
}

fn a_read_only_board_writes_no_index(jobs: &Jobs) {
    // зелёная и без группы — сторожит запись
    let e = start("pb-readonly-none", jobs, Setup { owner: false, ..Setup::default() });
    cartridges(&e.base, [810]);
    open(&e);
    paste(&e, "картридж");
    answered(&e);
    settle(&e.jobs, Duration::from_millis(700), || e.dir.join(INDEX).exists());
    assert!(!e.dir.join(INDEX).exists(), "только для чтения: указатель не создаётся");
}

// ---------- 1.12.0: слова на снимках ----------

const PICTURES: &str = "Текст на скриншотах, в письмах и таблицах";
const QUIET: &str = "Распознано программой: номера сверяйте со скриншотом";

/// Снимки заявки базы: по строке на снимок.
fn pictures(base: &Path, id: i32, lines: &[&str]) {
    let shots: Vec<_> = lines.iter().enumerate().map(|(i, line)| shot(i as i32 + 1, &[line])).collect();
    put_texts(base, "2026-10", id, &shots);
}

fn shown_pictures(e: &Env) -> String {
    e.app.window.get_palette().pictures.to_string()
}

#[track_caller]
fn pictures_are(e: &Env, want: &str, what: &str) {
    settle(&e.jobs, Duration::from_secs(5), || shown_pictures(e) == want);
    assert_eq!(shown_pictures(e), want, "{what}; выбрано «{}»", chosen(e));
}

/// Верх первого видимого элемента с такой подписью или значением.
fn top_of(e: &Env, text: &str) -> Option<f32> {
    let labelled = ElementHandle::find_by_accessible_label(&e.app.window, text).map(|h| rect(&h));
    labelled.chain(look::inputs(&e.app.window).into_iter().filter(|(v, _)| v == text).map(|(_, r)| r)).find(|r| r.h > 0.0).map(|r| r.y)
}

fn a_ticket_found_by_a_picture_says_so(jobs: &Jobs) {
    let e = alone("pb-pic-row", jobs);
    let mut t = ticket(811, "Накладная не открывается", "");
    t.status = "Закрыта".into();
    t.extra = Some(Extra { closed: Some(day("2026-10-14")), ..Extra::default() });
    put_in(&e.base, &t, &[]);
    put_in(&e.base, &ticket(805, "Сканер", "пропала квитанция"), &[]);
    pictures(&e.base, 811, &["квитанция"]);
    open(&e);
    paste(&e, "квитанция");
    base_is(&e, &["0 База знаний · 2", "1 #805 Сканер", "1 #811 Накладная не открывается"], "своим текстом — выше, чем по снимку");
    let places: Vec<String> = group(&e).iter().filter(|r| r.kind == 1).map(|r| r.place.to_string()).collect();
    assert_eq!(places, ["Открыта · 01.10.2026", "Закрыта · 14.10.2026 · слова на скриншоте, в письме или таблице"]);
    paste(&e, "накладная");
    base_of(&e, "1");
    assert_eq!(group(&e)[1].place, "Закрыта · 14.10.2026", "та же заявка, найденная по названию, — без приписки");
}

fn the_preview_shows_the_text_of_the_pictures(jobs: &Jobs) {
    let e = plain("pb-pic-preview", jobs);
    e.world.cards.lock().unwrap().push(row(810));
    let (t, events) = told();
    put_in(&e.base, &t, &events);
    put_texts(&e.base, "2026-10", 810, &[shot(1, &["первая строка снимка", "вторая строка"]), shot(2, &["третья строка"])]);
    // снимки другого месяца — не этой заявки
    put_texts(&e.base, "2026-11", 810, &[shot(1, &["чужая строка"])]);
    let text = "первая строка снимка\nвторая строка\n\nтретья строка";
    open(&e);
    // найдена по названию, а не по снимку
    paste(&e, "картридж");
    answered(&e);
    base_of(&e, "1");
    go_to(&e, 810);
    pictures_are(&e, text, "все снимки по порядку, между ними пустая строка");
    assert!(on_screen(&e, PICTURES) && on_screen(&e, QUIET), "заголовок раздела и тихая строка: {:?}", own::shown(&e.app.window));
    assert!(on_screen(&e, "третья строка"), "сам текст виден");
    let (talk_end, head) = (top_of(&e, "Пришлите фото листа."), top_of(&e, PICTURES));
    assert!(talk_end.is_some() && head.is_some_and(|y| y > talk_end.unwrap()), "раздел — после переписки: {talk_end:?} и {head:?}");
    assert_eq!(e.count("/api/task/810"), 0, "у сервера не спрашивают: {:?}", e.paths());
}

/// У заявки `810` раздел есть, у `id` — нет: перейти туда и обратно.
#[track_caller]
fn no_section(e: &Env, id: i32, why: &str) {
    go_to(e, 810);
    pictures_are(e, "квитанция", "проверка сама: у этой раздел есть");
    go_to(e, id);
    e.wait("файл прочитан", || e.app.window.get_palette().description == format!("Описание {id}."));
    assert_eq!(shown_pictures(e), "", "{why}");
    assert!(!on_screen(e, PICTURES) && !on_screen(e, QUIET), "{why}: раздела нет");
}

fn without_text_on_pictures_there_is_no_section(jobs: &Jobs) {
    let e = alone("pb-pic-none", jobs);
    for id in 806..=810 {
        put_in(&e.base, &ticket(id, "Картридж", &format!("Описание {id}.")), &[]);
    }
    pictures(&e.base, 810, &["квитанция"]);
    let failed = ticketboard::export::texts::Shot { lines: Err("повреждённый файл".into()), ..shot(1, &[]) };
    put_texts(&e.base, "2026-10", 808, &[failed, shot(2, &[])]);
    put_texts(&e.base, "2026-11", 807, &[shot(1, &["накладная"])]);
    fs::write(e.base.join("texts/2026-10/806.md"), "накладная: заметка человека\n").unwrap();
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "5");
    no_section(&e, 809, "файла со снимками нет");
    no_section(&e, 808, "на снимках нет текста или они не прочитаны");
    no_section(&e, 807, "снимки другого месяца");
    no_section(&e, 806, "файл не наш");
}

fn a_very_long_text_of_pictures_is_cut(jobs: &Jobs) {
    let e = alone("pb-pic-long", jobs);
    // ровно 20 000 знаков: 199 строк по 99 и одна в 100, между ними переводы строк
    let line = format!("{}абвгдежзи", "абвгдежзи ".repeat(9));
    let mut lines = vec![line.clone(); 199];
    lines.push(format!("{line}я"));
    let exact = lines.join("\n");
    assert_eq!(exact.chars().count(), 20_000, "проверка сама");
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    put_in(&e.base, &ticket(810, "Картридж", ""), &[]);
    put_texts(&e.base, "2026-10", 810, &[shot(1, &refs)]);
    put_in(&e.base, &ticket(809, "Картридж", ""), &[]);
    put_texts(&e.base, "2026-10", 809, &[shot(1, &refs), shot(2, &["хвост"])]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "2");
    go_to(&e, 810);
    settle(&e.jobs, Duration::from_secs(10), || shown_pictures(&e) == exact);
    assert!(shown_pictures(&e) == exact, "20 000 знаков — целиком: получено {}", shown_pictures(&e).chars().count());
    go_to(&e, 809);
    settle(&e.jobs, Duration::from_secs(10), || shown_pictures(&e).ends_with('…'));
    let got = shown_pictures(&e);
    let count = got.chars().count();
    assert!(got.ends_with('…'), "длиннее — обрезано с «…»: получено {count} знаков");
    assert!((19_999..=20_001).contains(&count), "около 20 000 знаков, а не байт: {count}");
    assert!(exact.starts_with(got.trim_end_matches('…')), "это начало того же текста");
}

fn the_text_of_pictures_can_be_selected(jobs: &Jobs) {
    let e = alone("pb-pic-select", jobs);
    put_in(&e.base, &ticket(810, "Картридж", "Описание."), &[]);
    put_in(&e.base, &ticket(809, "Картридж", "Другая."), &[]);
    pictures(&e.base, 810, &["квитанция номер пять"]);
    open(&e);
    paste(&e, "картридж");
    base_of(&e, "2");
    go_to(&e, 810);
    pictures_are(&e, "квитанция номер пять", "раздел есть");
    let field = look::inputs(&e.app.window).into_iter().find(|(v, _)| v == "квитанция номер пять");
    let (_, at) = field.expect("текст снимков — выделяемый (поле только для чтения)");
    look::click_at(e.app.window.window(), at.x + 5.0, at.y + 5.0);
    set_clipboard("");
    ctrl(&e, "a");
    ctrl(&e, "c");
    assert_eq!(clipboard().as_deref(), Some("квитанция номер пять"), "выделили и скопировали");
    ctrl(&e, "x");
    press(&e, "щ");
    assert_eq!(shown_pictures(&e), "квитанция номер пять", "текст только для чтения");
    // фокус в тексте, а заявку сменили: раздел исчез, клавиши слоя работают дальше
    press(&e, Key::DownArrow);
    assert!(chosen(&e).starts_with("1 #809 "), "стрелка из текста ведёт по списку: {}", chosen(&e));
    pictures_are(&e, "", "у другой заявки раздела нет");
    press(&e, Key::Escape);
    assert!(!is_open(&e), "Esc закрывает и после щелчка по тексту снимков");
}

fn own_mode_finds_by_a_picture(jobs: &Jobs) {
    let e = alone("pb-pic-own", jobs);
    put_in(&e.base, &ticket(810, "Картридж", ""), &[]);
    pictures(&e.base, 810, &["квитанция"]);
    asks_nothing(&e, "поиск по снимку и просмотр", 700, || {
        open(&e);
        paste(&e, "квитанция");
        base_is(&e, &["0 База знаний · 1", "1 #810 Картридж"], "слово только на снимке");
        pictures_are(&e, "квитанция", "раздел в просмотре");
    });
    assert_eq!(group(&e)[1].place, "Открыта · 01.10.2026 · слова на скриншоте, в письме или таблице");
}

fn a_read_only_board_finds_by_a_picture_and_writes_nothing(jobs: &Jobs) {
    let e = start("pb-pic-readonly", jobs, Setup { owner: false, ..Setup::default() });
    cartridges(&e.base, [810, 811]);
    pictures(&e.base, 810, &["квитанция"]);
    let at = e.dir.join(INDEX);
    index::refresh(&e.base, &at, &mut |_| {}, &|| false);
    let was = fs::read(&at).expect("проверка сама: указатель собран");
    pictures(&e.base, 811, &["накладная"]);
    open(&e);
    paste(&e, "квитанция");
    base_of(&e, "1");
    assert_eq!(base_numbers(&e), numbers([810]), "по снимку — из готового указателя");
    go_to(&e, 810);
    pictures_are(&e, "квитанция", "и раздел в просмотре");
    reopen_layer(&e);
    paste(&e, "накладная");
    settle(&e.jobs, Duration::from_millis(700), || false);
    assert!(base_numbers(&e).is_empty(), "новые снимки без записи указателя не находятся: {:?}", list(&e));
    assert_eq!(fs::read(&at).unwrap(), was, "только для чтения: указатель не переписан");
}

#[test]
fn the_knowledge_base_in_the_quick_search() {
    run(&[
        ("12: место группы", the_group_stands_between_the_board_and_the_server),
        ("12: три — без «ещё»", three_found_have_no_more_row),
        ("12: с трёх букв", the_base_is_searched_from_three_letters),
        ("12: номер", a_number_finds_the_ticket_of_the_base),
        ("12: номер карточки", a_number_that_is_a_card_is_not_repeated),
        ("12: номер в названии карточки", a_card_that_only_mentions_the_number_waits),
        ("12: нет папки tickets", without_a_tickets_folder_there_is_no_group),
        ("12: выключен — тридцать", switched_off_shows_up_to_thirty),
        ("12: не настроен — тридцать", not_set_up_shows_up_to_thirty),
        ("12: ошибка сервера — тридцать", a_failed_server_shows_up_to_thirty_above_its_error),
        ("13: «ещё» Enter", enter_on_more_shows_all),
        ("13: «ещё» щелчком", a_click_on_more_keeps_the_choice),
        ("13: не больше тридцати", expanding_stops_at_thirty),
        ("13: новая строка свёрнута", a_new_line_is_folded_again),
        ("13: до ответа сервера", the_group_comes_before_the_server_and_stays),
        ("13: двойной щелчок по «ещё»", a_double_click_on_more_opens_no_ticket),
        ("13: прежняя строка не выбрана", a_row_of_the_older_line_is_not_chosen),
        ("14: карточка не повторяется", a_ticket_shown_as_a_card_is_not_repeated),
        ("14: сервер не повторяет базу", a_ticket_shown_in_the_base_is_not_repeated_by_the_server),
        ("14: карточки не занимают места", cards_do_not_take_the_places_of_the_group),
        ("14: условия — о сервере", conditions_belong_to_the_server),
        ("15: сменилась посреди чтения", a_change_during_the_reading_is_not_lost),
        ("15: не прочиталась", a_failed_reading_is_said),
        ("15: ход первого чтения", the_first_reading_shows_progress_and_then_the_results),
        ("15: прежний указатель отвечает сразу", the_former_index_answers_while_the_new_one_is_built),
        ("15: не первое чтение", a_second_reading_does_not_say_first_time),
        ("15: закрытый — при открытии", a_closed_layer_refreshes_at_the_next_opening),
        ("15: другая папка", a_changed_folder_refreshes_the_open_layer),
        ("15: другая папка — из окна поиска", a_folder_chosen_in_the_search_window_is_the_new_base),
        ("15: другая папка, поздний ответ", a_late_answer_of_the_former_folder_is_dropped),
        ("15: другая папка посреди чтения", a_changed_folder_stops_the_reading_of_the_former_one),
        ("15: папка недоступна", an_unreachable_folder_is_still_searched),
        ("15: выгрузка при открытом", an_export_while_open_refreshes_the_group),
        ("15: поздний ответ", a_late_answer_for_an_older_line_is_dropped),
        ("16: просмотр из файла", the_preview_shows_the_whole_file_and_asks_nothing),
        ("16: чтение с сервера в пути", a_pending_reading_does_not_ask_about_the_base),
        ("16: прокрутка переписки", a_long_talk_scrolls),
        ("16: файла нет", a_file_that_is_gone_is_said),
        ("16: файл переписан", a_rewritten_file_is_read_again),
        ("17: Enter — карточка", enter_on_a_ticket_that_is_a_card_shows_the_card),
        ("17: Enter — окно поиска", enter_with_a_server_opens_the_search_window),
        ("17: Enter — файл, выключен", enter_without_intraservice_opens_the_file),
        ("17: Enter — файл, нет API", enter_with_no_api_opens_the_file),
        ("17: Enter — файл, сервер молчит", enter_with_a_dead_server_opens_the_file),
        ("17: файл не открылся", a_file_that_does_not_open_is_said),
        ("17: Ctrl+O", ctrl_o_gives_the_link_from_the_file),
        ("17: Ctrl+B", ctrl_b_adds_a_ticket_of_the_base),
        ("17: Ctrl+B, просмотр", ctrl_b_keeps_the_preview),
        ("17: Ctrl+B, уже на доске", ctrl_b_does_not_repeat_a_card),
        ("17: Ctrl+B без API", ctrl_b_needs_the_api),
        ("17: Ctrl+E", ctrl_e_exports_a_ticket_of_the_base),
        ("17: Ctrl+Enter", ctrl_enter_asks_about_a_ticket_of_the_base),
        ("18: свой режим без запросов", own_mode_searches_the_base_without_a_request),
        ("18: нигде нет", own_mode_says_nothing_found_anywhere),
        ("18: без базы — как в 1.7.0", own_mode_without_a_base_says_the_board_has_none),
        ("19: где указатель", the_index_lives_beside_the_data_not_in_the_base),
        ("19: только чтение — читает", a_read_only_board_reads_the_index_and_never_writes_it),
        ("19: только чтение — не создаёт", a_read_only_board_writes_no_index),
        ("1.12.0: строка «слова на скриншоте, в письме или таблице»", a_ticket_found_by_a_picture_says_so),
        ("1.12.0: раздел в просмотре", the_preview_shows_the_text_of_the_pictures),
        ("1.12.0: нет текста — нет раздела", without_text_on_pictures_there_is_no_section),
        ("1.12.0: длинный текст обрезан", a_very_long_text_of_pictures_is_cut),
        ("1.12.0: текст выделяется", the_text_of_pictures_can_be_selected),
        ("1.12.0: свой режим", own_mode_finds_by_a_picture),
        ("1.12.0: только чтение", a_read_only_board_finds_by_a_picture_and_writes_nothing),
    ]);
}
