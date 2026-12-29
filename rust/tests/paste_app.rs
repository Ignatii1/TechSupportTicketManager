//! Скриншот, файл, письмо — заметкой на открытую карточку (1.15.0, карточка С2; docs/HISTORY.md, проверки 7–12): что делает программа. Главное:
//! ничего, что дал человек, не пропадает молча — ни слова в поле, ни файл; ничего не ложится не к той карточке и не дважды; в Интрасервис не
//! уходит ничего (сторож записи — в `common`, он следит за каждым ожиданием). Доска, клавиши и перетаскивание — `common/paste_kit.rs`; там же
//! имена, по которым находят новое. Правила без окна — `paste_rules.rs`, как выглядит — `paste_look.rs`, сами файлы в базе — `note_files.rs`.
//!
//! Как в `reply_app.rs`: один процесс — одно окно, сценарии по очереди, упавшие названы в конце все.

mod common;
#[path = "common/paste_kit.rs"]
mod desk;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, clipboard, posted, wait_posted};
use desk::{
    A, B, DELETE, Desk, GATHER, OWN, PAUSE, PRESSES, Press, STORING, desk, desk_with, ends, none_of, note, pass_time, picture, run, stored,
    texts, ticket_file, update, url_of,
};
use kit::apply;
use look::Role;
use serde_json::json;
use slint::ComponentHandle;
use slint::platform::Key;
use slint::winit_030::EventResult;
use slint::winit_030::winit::dpi::PhysicalSize as WinitSize;
use slint::winit_030::winit::event::WindowEvent as WinitEvent;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use ticketboard::app::repaint::on_event;
use ticketboard::board::{Note, now};
use ticketboard::clipboard::Pasted::{Busy, Files, Nothing, Picture, Unread};
use ticketboard::settings::Settings;
use world::card_key;

const NOT_WITH_REPLY: &str = "Файлы и скриншоты с ответом не уходят — положите их заметкой";
const NO_NUMBER: &str = "У карточки нет номера заявки — файл положить некуда";
const NOT_THERE: &str =
    "Файлы заметок лежат в базе знаний, а открытые заявки туда не идут — включите «Открытые заявки с доски — в базу знаний сами»";
const ALONE: &str = "В своём режиме базы знаний нет — файл положить некуда";
const NO_FOLDERS: &str = "папку не положить — только файлы";
const NOT_RUN: &str = "такие файлы Windows запускает — TicketBoard их не открывает: файл показан в папке";

/// Имена файлов заметок и байты: «2026-08/901/имя» → байты.
fn lying(rows: &[(String, Vec<u8>)]) -> BTreeMap<String, Vec<u8>> {
    rows.iter().cloned().collect()
}

/// Файл заметки в папке месяца.
fn place(month: &str, ticket: i32, note: &Note, file: usize) -> String {
    format!("{month}/{ticket}/{}", note.files.get(file).cloned().unwrap_or_else(|| format!("(у заметки нет файла {file})")))
}

/// Ничего не случилось: ни заметки, ни файла, ни «кладу в базу…».
fn untouched(d: &Desk, what: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    if d.said() == STORING {
        wrong.push(format!("{what}: файл кладётся"));
        d.settled();
    }
    for n in [A, B, OWN] {
        let notes = d.notes(n);
        if !notes.is_empty() {
            wrong.push(format!("{what}: у карточки {n} появились заметки: {notes:?}"));
        }
    }
    if !d.files().is_empty() {
        wrong.push(format!("{what}: в базе появились {:?}", d.files().keys()));
    }
    wrong
}

// ---------- 7. вставка ----------

fn a_picture_lies_beside_the_ticket_and_the_note_names_it(jobs: &Jobs) {
    let d = desk("pa-picture", jobs);
    d.open(A);
    d.write("прислали скрин");
    let before = now() - chrono::Duration::microseconds(1); // в файле доски — до 100 нс
    d.paste(Picture(picture(1)));
    let after = now();
    d.settled();
    let notes = d.notes(A);
    assert_eq!(texts(&notes), ["прислали скрин"], "слова из поля — слова заметки; сказано: «{}»", d.said());
    assert!(before <= notes[0].created_at && notes[0].created_at <= after, "время заметки — миг вставки: {}", notes[0].created_at);
    assert_eq!(ends(&notes[0]), [".png"], "имя — по тому же мигу: {:?}", notes[0].files);
    assert_eq!(d.files(), lying(&[(place("2026-08", A, &notes[0], 0), picture(1))]), "картинка — рядом с файлом заявки, байт в байт");
    assert_eq!((d.field(), d.said()), (String::new(), String::new()), "поле пусто, говорить больше не о чем");
    d.type_text("два");
    assert_eq!(d.field(), "два", "курсор остался в поле: пишут дальше");

    // без слов — заметка из одной картинки
    d.key(Key::Escape);
    d.click_field();
    look::key(d.window(), "a", true);
    d.key(Key::Delete);
    d.put(Picture(picture(2)));
    let notes = d.notes(A);
    assert_eq!(texts(&notes), ["", "прислали скрин"], "новая сверху, без слов");
    assert_eq!(notes[0].files.len(), 1);
    assert_eq!(d.files().get(&place("2026-08", A, &notes[0], 0)), Some(&picture(2)));
    assert_eq!(d.asked(A), 0, "файл заявки уже в базе: Интрасервис не спрошен");
    assert!(d.notes(B).is_empty() && d.notes(OWN).is_empty(), "у других карточек — ничего");
}

/// Что под курсором: щёлкнуть туда и прочесть, что там теперь написано.
struct Place {
    name: &'static str,
    go: fn(&Desk),
    text: fn(&Desk) -> String,
}

fn click_input(d: &Desk, value: &str) {
    let (x, y) = look::input_with(d.w(), value).centre();
    look::click_at(d.window(), x, y);
}

const PLACES: [Place; 6] = [
    Place { name: "доска", go: |d| d.focus_board(), text: |_| String::new() },
    Place { name: "поле заметки", go: |d| d.click_field(), text: |d| d.field() },
    Place { name: "название", go: |d| click_input(d, "Заявка 901"), text: |d| d.saved(A).unwrap().title },
    Place {
        name: "описание", go: |d| click_input(d, "Не печатает с утра"), text: |d| d.saved(A).unwrap().description
    },
    Place {
        name: "поиск по доске",
        go: |d| look::click(d.window(), d.w(), "Поиск по доске", Role::TextInput),
        text: |d| d.w().get_search_text().to_string(),
    },
    Place {
        name: "текст прежней заметки",
        go: |d| click_input(d, "прежняя"),
        text: |d| d.saved(A).unwrap().notes.last().unwrap().text.clone(),
    },
];

fn a_picture_goes_to_the_card_wherever_the_cursor_is(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for place in PLACES {
        let d = desk_with("pa-focus", jobs, json!({}), &[(A, vec![note(1, "прежняя", &[])])], true);
        d.open(A);
        (place.go)(&d);
        let was = (place.text)(&d);
        for (n, how) in PRESSES.into_iter().enumerate() {
            d.copy(Picture(picture(n as u8)));
            d.press(how);
            d.settled();
            let (notes, text) = (d.notes(A), (place.text)(&d));
            if notes.len() != n + 2 || notes[0].files.len() != 1 || d.files().len() != n + 1 {
                wrong.push(format!("{}, {how:?}: заметок {}, а надо {}; сказано «{}»", place.name, notes.len(), n + 2, d.said()));
                break;
            }
            if text != was {
                wrong.push(format!("{}, {how:?}: в поле попало лишнее — «{text}»", place.name));
            }
        }
    }
    none_of(wrong);
}

fn a_held_key_adds_one_note(jobs: &Jobs) {
    let d = desk("pa-held", jobs);
    let mut wrong = Vec::new();
    for (n, how) in PRESSES.into_iter().enumerate() {
        d.open(A);
        d.focus_board();
        let what = if n % 2 == 0 { Picture(picture(n as u8)) } else { Files(vec![d.file("a.txt", "а")]) };
        d.copy(what);
        d.hold_down(how, 5);
        d.settled();
        // следующее нажатие — новая вставка; лишние от повторов к этому времени были бы видны
        d.press(how);
        d.settled();
        let got = d.notes(A).len();
        if got != 2 * (n + 1) || d.files().len() != got {
            wrong.push(format!("{how:?}: заметок {got}, файлов {}, а нажали {} раз", d.files().len(), 2 * (n + 1)));
            break;
        }
    }
    none_of(wrong);
}

fn text_goes_where_the_cursor_is(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for how in PRESSES {
        for place in PLACES.iter().filter(|p| !matches!(p.name, "доска" | "текст прежней заметки")) {
            let d = desk_with("pa-text", jobs, json!({}), &[(A, vec![note(1, "прежняя", &[])])], true);
            d.open(A);
            (place.go)(&d);
            d.copy_text("слово");
            d.press(how);
            let (text, field) = ((place.text)(&d), d.field());
            if text.matches("слово").count() != 1 {
                wrong.push(format!("{}, {how:?}: в поле «{text}»", place.name));
            }
            if place.name != "поле заметки" && !field.is_empty() {
                wrong.push(format!("{}, {how:?}: и в поле заметки «{field}»", place.name));
            }
            if d.notes(A).len() != 1 {
                wrong.push(format!("{}, {how:?}: заметка добавилась сама", place.name));
            }
        }
    }
    none_of(wrong);
}

/// Курсора нет ни в одном поле: слова — в поле заметки, и курсор там; сами они заметкой не становятся.
fn text_without_a_cursor_goes_into_the_note_field(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for how in PRESSES {
        for place in PLACES.iter().filter(|p| matches!(p.name, "доска" | "текст прежней заметки")) {
            let d = desk_with("pa-word", jobs, json!({}), &[(A, vec![note(1, "прежняя", &[])])], true);
            d.open(A);
            (place.go)(&d);
            d.copy_text("слово");
            d.hold_down(how, 3);
            let what = format!("{}, {how:?}", place.name);
            if d.field() != "слово" {
                wrong.push(format!("{what}, клавишу держали: в поле заметки «{}»", d.field()));
                continue;
            }
            if d.notes(A).len() != 1 {
                wrong.push(format!("{what}: заметка добавилась сама"));
            }
            d.type_text("щ");
            d.key(Key::Return);
            let got = texts(&d.notes(A));
            if got != ["словощ", "прежняя"] {
                wrong.push(format!("{what}: набрали ещё букву и Enter — заметки {got:?}"));
            }
        }
    }
    // начатое не затирается; и у карточки без номера слова — это слова
    for n in [A, OWN] {
        let d = desk("pa-draft", jobs);
        d.open(n);
        d.write("начато ");
        d.focus_board();
        d.copy_text("слово");
        d.press(Press::CtrlV);
        let field = d.field();
        if !field.contains("начато") || !field.contains("слово") || !d.said().is_empty() {
            wrong.push(format!("карточка {n}: в поле «{field}», сказано «{}»", d.said()));
        }
    }
    none_of(wrong);
}

/// Письмо, скопированное текстом: строки целы, а «\r» из буфера Windows в заметку не попадает.
fn pasted_lines_stay_lines(jobs: &Jobs) {
    let letter = "Добрый день!\r\n\r\nНе печатает принтер.\r\nПетрова";
    let lines = "Добрый день!\n\nНе печатает принтер.\nПетрова";
    let d = desk("pa-lines", jobs);
    d.open(A);
    d.focus_board();
    d.copy_text(letter);
    d.press(Press::CtrlV);
    assert_eq!(d.field(), lines, "в поле — все строки");
    d.key(Key::Return);
    assert_eq!(texts(&d.notes(A)), [lines], "и в заметке");
    // те же слова — к файлу
    d.click_field();
    d.press(Press::CtrlV);
    d.put(Picture(picture(1)));
    let notes = d.notes(A);
    assert_eq!(texts(&notes), [lines, lines], "и в заметке с файлом");
    assert_eq!((notes[0].files.len(), notes[1].files.len()), (1, 0));
}

fn an_empty_or_busy_clipboard_adds_nothing(jobs: &Jobs) {
    let d = desk("pa-busy", jobs);
    d.open(A);
    d.write("слова");
    let mut wrong = Vec::new();
    for place in ["поле заметки", "доска"] {
        if place == "доска" {
            d.focus_board();
        }
        d.paste(Nothing);
        wrong.extend(untouched(&d, &format!("{place}, в буфере пусто")));
        if !d.said().is_empty() {
            wrong.push(format!("{place}, в буфере пусто: сказано «{}»", d.said()));
        }
        d.paste(Busy);
        wrong.extend(untouched(&d, &format!("{place}, буфер занят")));
        // нажали — и ничего: человек должен узнать, что нажать надо ещё раз
        if !d.said().to_lowercase().contains("буфер") {
            wrong.push(format!("{place}, буфер занят: сказано «{}»", d.said()));
        }
        if d.field() != "слова" {
            wrong.push(format!("{place}: в поле «{}»", d.field()));
        }
        d.open(B);
        d.open(A);
    }
    // пусто — и для доски: курсор не прыгнул в поле, клавиши слышит она
    d.focus_board();
    d.paste(Nothing);
    d.key("3");
    if (d.w().get_panel().priority_level, d.field().as_str()) != (2, "слова") {
        wrong.push(format!("в буфере пусто, а клавиша «3» — не приоритет: {}, в поле «{}»", d.w().get_panel().priority_level, d.field()));
    }
    d.put(Picture(picture(1)));
    if texts(&d.notes(A)) != ["слова"] || !d.said().is_empty() {
        wrong.push(format!("буфер освободился: заметки {:?}, сказано «{}»", texts(&d.notes(A)), d.said()));
    }
    none_of(wrong);
}

/// Программа в буфере ничего для себя не нашла, а поле ищет само — клавиша остаётся ему. Так живут и проверки окон на Windows: у окна там свой
/// буфер, а настоящий пуст (`keys.rs`, `reply_app.rs`, `own_board.rs`). На заготовке проходит: сторож, а не требование.
fn a_field_still_looks_into_the_clipboard_itself(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for place in PLACES.iter().filter(|p| !matches!(p.name, "доска" | "текст прежней заметки")) {
        let d = desk_with("pa-itself", jobs, json!({}), &[(A, vec![note(1, "прежняя", &[])])], true);
        d.open(A);
        (place.go)(&d);
        d.copy_text("слово");
        d.copy_only(Nothing);
        d.press(Press::CtrlV);
        if (place.text)(&d).matches("слово").count() != 1 {
            wrong.push(format!("{}: «{}»", place.name, (place.text)(&d)));
        }
    }
    none_of(wrong);
}

// ---------- 8. файлы ----------

fn several_files_are_one_note(jobs: &Jobs) {
    let d = desk("pa-files", jobs);
    d.open(A);
    d.write("из почты");
    let files = [d.file("письмо от Анны.msg", "письмо"), d.file("a.xlsx", "таблица"), d.file("снимок.png", "точки")];
    d.put(Files(files.to_vec()));
    let notes = d.notes(A);
    assert_eq!(texts(&notes), ["из почты"], "одна заметка на всех; сказано: «{}»", d.said());
    assert_eq!(ends(&notes[0]), [" — письмо от Анны.msg", " — a.xlsx", " — снимок.png"], "по порядку: {:?}", notes[0].files);
    let want: Vec<(String, Vec<u8>)> = ["письмо", "таблица", "точки"]
        .iter()
        .enumerate()
        .map(|(n, words)| (place("2026-08", A, &notes[0], n), words.as_bytes().to_vec()))
        .collect();
    assert_eq!(d.files(), lying(&want), "под каждым именем — свой файл");
    assert!(files.iter().all(|f| f.is_file()), "у человека файлы остались на месте");
    assert_eq!((d.field(), d.said()), (String::new(), String::new()));
}

fn what_cannot_be_stored_is_named_and_the_rest_is_kept(jobs: &Jobs) {
    let d = desk("pa-part", jobs);
    d.open(A);
    d.write("слова");
    let files = vec![d.file("первый.txt", "1"), d.folder(), d.missing(), d.huge(), d.file("второй.txt", "2")];
    d.put(Files(files));
    let notes = d.notes(A);
    assert_eq!(texts(&notes), ["слова"], "заметка — с теми, что легли; сказано: «{}»", d.said());
    assert_eq!(ends(&notes[0]), [" — первый.txt", " — второй.txt"]);
    assert_eq!(d.files().len(), 2, "в базе только они: {:?}", d.files().keys());
    assert_eq!(d.field(), "", "слова ушли в заметку");
    let said = d.said();
    let wrong = [NO_FOLDERS, "пропал.txt", "архив.zip", "50 МБ"].iter().filter(|part| !said.contains(*part));
    none_of(wrong.map(|part| format!("не сказано «{part}»: «{said}»")).collect());
    d.put(Picture(picture(1)));
    assert_eq!((d.notes(A).len(), d.said()), (2, String::new()), "следующая удача стирает строку");
}

fn nothing_stored_means_no_note_and_the_words_stay(jobs: &Jobs) {
    let mut wrong = Vec::new();
    type Given = fn(&Desk) -> ticketboard::clipboard::Pasted;
    let rows: [(&str, Given, &str); 4] = [
        ("одна папка", |d| Files(vec![d.folder()]), NO_FOLDERS),
        ("файла нет", |d| Files(vec![d.missing()]), "пропал.txt"),
        ("большой", |d| Files(vec![d.huge()]), "50 МБ"),
        ("в базу не пишется", |d| (d.lay("files", "файл на месте папки"), Picture(picture(1))).1, ""),
    ];
    for (what, given, words) in rows {
        let d = desk("pa-none", jobs);
        d.open(A);
        d.write("слова");
        d.put(given(&d));
        wrong.extend(untouched(&d, what));
        if d.said().is_empty() || !d.said().contains(words) {
            wrong.push(format!("{what}: сказано «{}», а должно быть «…{words}…»", d.said()));
        }
        if d.field() != "слова" {
            wrong.push(format!("{what}: в поле «{}»", d.field()));
        }
    }
    none_of(wrong);
}

// ---------- 11. некуда и нельзя ----------

type Change = fn(&mut Settings);

/// Где файл положить некуда: что поменять в настройках, карточка, слова.
fn nowhere() -> Vec<(&'static str, Change, i32, &'static str)> {
    let alone: Change = |s| s.use_intraservice = false;
    let closed_only: Change = |s| (s.knowledge_open_tickets, s.auto_export_closed) = (false, true);
    vec![
        ("нет номера", |_| {}, OWN, NO_NUMBER),
        ("открытые в базу не идут", closed_only, A, NOT_THERE),
        ("свой режим", alone, A, ALONE),
        // в своём режиме номер ни к чему, и дело не в нём
        ("свой режим, нет номера", alone, OWN, ALONE),
    ]
}

fn no_place_is_said_in_words_and_nothing_is_lost(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for (what, change, card, words) in nowhere() {
        let d = desk("pa-nowhere", jobs);
        apply(&d.e, change);
        d.open(card);
        d.write("слова");
        for given in [Picture(picture(1)), Files(vec![d.file("a.txt", "а")])] {
            d.paste(given.clone());
            wrong.extend(untouched(&d, what));
            if d.said() != words {
                wrong.push(format!("{what}: сказано «{}» вместо «{words}»", d.said()));
            }
            if d.field() != "слова" {
                wrong.push(format!("{what}: в поле «{}»", d.field()));
            }
        }
        if d.asked(card) > 0 {
            wrong.push(format!("{what}: заявку зачем-то спросили у сервера"));
        }
        // другая карточка — и строки нет; вернулись — тоже
        d.open(B);
        let other = d.said();
        d.open(card);
        if (other.as_str(), d.said().as_str()) != ("", "") {
            wrong.push(format!("{what}: у другой карточки «{other}», вернулись — «{}»", d.said()));
        }
        // записанная руками заметка строку тоже стирает
        d.paste(Picture(picture(1)));
        d.click_field();
        d.key(Key::Return);
        if texts(&d.notes(card)) != ["слова"] || !d.said().is_empty() {
            wrong.push(format!("{what}: записали слова — заметки {:?}, сказано «{}»", texts(&d.notes(card)), d.said()));
        }
    }
    none_of(wrong);
}

/// Заходов нет вовсе (автообновление на нуле): файл агенту не попал бы, — не кладём и не молчим.
fn without_passes_there_is_no_place_either(jobs: &Jobs) {
    let d = desk("pa-nopass", jobs);
    apply(&d.e, |s| s.auto_sync_minutes = 0);
    d.open(A);
    d.write("слова");
    d.paste(Picture(picture(1)));
    let mut wrong = untouched(&d, "автообновление выключено");
    // открытые заявки включены: назвать надо то, что мешает на самом деле
    if !d.said().contains("автообновление выключено") || d.field() != "слова" {
        wrong.push(format!("сказано «{}», в поле «{}»", d.said(), d.field()));
    }
    apply(&d.e, |s| s.auto_sync_minutes = 15);
    d.put(Picture(picture(1)));
    if d.notes(A).len() != 1 {
        wrong.push(format!("включили — и не легло: «{}»", d.said()));
    }
    none_of(wrong);
}

fn nothing_is_taken_where_it_has_no_card(jobs: &Jobs) {
    let mut wrong = Vec::new();
    // панель закрыта: карточка выбрана, но не открыта
    let d = desk("pa-closed", jobs);
    d.open(A);
    d.w().set_panel_open(false);
    d.focus_board();
    for given in [Picture(picture(1)), Files(vec![d.file("a.txt", "а")])] {
        d.paste(given);
        wrong.extend(untouched(&d, "панель закрыта"));
    }
    d.copy_text("слово");
    d.press(Press::CtrlV);
    if d.w().get_panel_open() {
        wrong.push("панель закрыта: слова её открыли".into());
    }
    d.w().invoke_select("".into());
    update();
    d.paste(Picture(picture(1)));
    wrong.extend(untouched(&d, "карточка не выбрана"));
    // поверх — вопрос
    d.open(A);
    d.w().invoke_delete_card();
    update();
    assert!(d.w().get_dialog_open(), "проверка сама: вопрос открыт");
    d.paste(Picture(picture(1)));
    wrong.extend(untouched(&d, "открыт вопрос"));
    if !d.w().get_dialog_open() {
        wrong.push("вопрос закрылся от вставки".into());
    }
    d.key(Key::Escape);
    // поверх — быстрый поиск: карточки под ним не видно
    d.w().invoke_open_palette();
    update();
    assert!(d.w().get_palette_open(), "проверка сама: быстрый поиск открыт");
    d.paste(Picture(picture(1)));
    d.drag(&[d.file("b.txt", "б")]);
    wrong.extend(untouched(&d, "открыт быстрый поиск"));
    d.key(Key::Escape);
    // и всё-таки можно: иначе «ничего» выше ничего не доказывает
    d.put(Picture(picture(1)));
    if d.notes(A).len() != 1 {
        wrong.push(format!("открытая карточка, вопроса нет: не легло, сказано «{}»", d.said()));
    }
    none_of(wrong);
}

fn a_read_only_board_takes_nothing(jobs: &Jobs) {
    let d = desk_with("pa-readonly", jobs, json!({}), &[], false);
    d.open(A);
    let file = d.file("a.txt", "а");
    let mut wrong = Vec::new();
    d.paste(Picture(picture(1)));
    wrong.extend(untouched(&d, "вставка"));
    d.over(std::slice::from_ref(&file));
    if d.hint().contains("ляжет к заявке") || d.hint().contains(NOT_THERE) {
        wrong.push(format!("подсказка обещает лишнее или зовёт в настройки: «{}»", d.hint()));
    }
    d.release_files(&[file]);
    pass_time(GATHER);
    wrong.extend(untouched(&d, "бросок"));
    if d.said().contains(NOT_THERE) {
        wrong.push(format!("дело не в настройке: «{}»", d.said()));
    }
    none_of(wrong);
    // та же папка, но доска своя
    let d = desk("pa-owner", jobs);
    d.open(A);
    d.put(Picture(picture(1)));
    assert_eq!(d.notes(A).len(), 1, "своя доска — берёт: «{}»", d.said());
}

fn files_do_not_go_with_a_reply(jobs: &Jobs) {
    let d = desk_with("pa-reply", jobs, json!({"AllowIntraserviceWrite": true}), &[], true);
    d.open(A);
    // форма каждый раз новая: её строка — не от прежней вставки
    let form = |d: &Desk| {
        d.w().invoke_reply_close();
        d.w().invoke_open_reply();
        d.e.wait("форма ответа прочла заявку", || d.w().get_reply_open() && !d.w().get_reply().loading);
        let _ = look::inputs(d.w()); // она встаёт на экран со следующим кадром
        update();
        assert_ne!(d.w().get_reply().note, NOT_WITH_REPLY, "проверка сама: строка формы — ещё не о файлах");
    };
    let mut wrong = Vec::new();
    let file = d.file("a.txt", "а");
    type Give = Box<dyn Fn(&Desk)>;
    let gives: [(&str, Give); 3] = [
        ("картинка", Box::new(|d| d.paste(Picture(picture(1))))),
        ("файлы", {
            let file = file.clone();
            Box::new(move |d| d.paste(Files(vec![file.clone()])))
        }),
        ("бросок", {
            let file = file.clone();
            Box::new(move |d| d.drag(std::slice::from_ref(&file)))
        }),
    ];
    for (what, give) in gives {
        form(&d);
        give(&d);
        wrong.extend(untouched(&d, what));
        if d.w().get_reply().note != NOT_WITH_REPLY {
            wrong.push(format!("{what}: форма говорит «{}»", d.w().get_reply().note));
        }
        if !d.w().get_reply_open() {
            wrong.push(format!("{what}: форма закрылась"));
        }
    }
    // картинка есть, да не читается — форме это всё равно: картинок она не берёт
    form(&d);
    d.paste(Unread);
    if d.w().get_reply().note != NOT_WITH_REPLY || !d.said().is_empty() {
        wrong.push(format!("картинка не читается: форма говорит «{}», у поля заметки «{}»", d.w().get_reply().note, d.said()));
    }
    // занятый буфер поле ответа попробует само, а у заметок, закрытых формой, о нём не говорят
    form(&d);
    d.paste(Busy);
    if d.w().get_reply().note == NOT_WITH_REPLY || !d.said().is_empty() {
        wrong.push(format!("буфер занят: форма говорит «{}», у поля заметки «{}»", d.w().get_reply().note, d.said()));
    }
    // а слова — в ответ, как всегда
    form(&d);
    d.copy_text("Добрый день");
    d.press(Press::CtrlV);
    if d.w().get_reply_text() != "Добрый день" {
        wrong.push(format!("слова: в ответе «{}»", d.w().get_reply_text()));
    }
    d.w().invoke_reply_close();
    update();
    if !d.field().is_empty() || !d.said().is_empty() {
        wrong.push(format!("в поле заметки «{}», под заголовком «{}»", d.field(), d.said()));
    }
    d.put(Picture(picture(1)));
    if d.notes(A).len() != 1 {
        wrong.push(format!("форму закрыли — и не легло: «{}»", d.said()));
    }
    none_of(wrong);
}

// ---------- куда лёг ----------

/// Месяц — тот, когда заявку создали: по её файлу в базе, где бы он ни лежал, а нет файла — по самой заявке. Все случаи файла — в
/// `paste_rules.rs`.
fn the_month_comes_from_the_base_and_else_from_the_ticket(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let june = ticket_file(B, Some("2026-06-10T10:00:00+03:00"));
    /// Что это, файлы базы, какой месяц, спрошен ли сервер.
    type Row<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str, bool);
    let rows: [Row; 4] = [
        ("файл заявки", &[("tickets/2026-06/902 — Сканер.md", &june)], "2026-06", false),
        ("файл не в папке своего месяца", &[("tickets/2026-07/902 — Сканер.md", &june)], "2026-06", false),
        ("файл человека, а не заявки", &[("tickets/2026-07/902 — мысли.md", "Мысли о сканере")], "2026-10", true),
        ("файла нет", &[], "2026-10", true),
    ];
    for (what, files, month, asked) in rows {
        let d = desk("pa-month", jobs);
        files.iter().for_each(|(name, text)| drop(d.lay(name, text)));
        d.open(B);
        d.put(Picture(picture(1)));
        let notes = d.notes(B);
        if notes.len() != 1 {
            wrong.push(format!("{what}: заметок {}, сказано «{}»", notes.len(), d.said()));
            continue;
        }
        if d.files() != lying(&[(place(month, B, &notes[0], 0), picture(1))]) {
            wrong.push(format!("{what}: лёг не в {month}: {:?}", d.files().keys()));
        }
        if d.asked(B) != usize::from(asked) {
            wrong.push(format!("{what}: сервер спрошен {} раз", d.asked(B)));
        }
    }
    // у сервера заявка без даты создания
    let d = desk("pa-undated", jobs);
    d.e.world.fields.lock().unwrap().insert(B, json!({"Created": null}));
    d.open(B);
    d.put(Picture(picture(1)));
    if d.files().keys().next().is_none_or(|name| !name.starts_with("без даты/902/")) {
        wrong.push(format!("заявка без даты: {:?}, сказано «{}»", d.files().keys(), d.said()));
    }
    none_of(wrong);
}

/// Файл скачан из интернета, и Windows это помнит: копия в базе — с той же пометкой, и Office откроет её с защитой. Своему файлу и снимку
/// пометка ни к чему, а диск, что её не хранит, — не повод для слов.
fn a_file_from_the_internet_stays_marked_in_the_base(jobs: &Jobs) {
    let d = desk("pa-mark", jobs);
    d.open(A);
    let (foreign, own) = (d.file("из интернета.xlsx", "x"), d.file("свой.xlsx", "x"));
    d.shell.marked.borrow_mut().push(foreign.clone());
    let mut wrong = Vec::new();
    for how in ["вставка", "бросок"] {
        if how == "вставка" {
            d.put(Files(vec![own.clone(), foreign.clone()]))
        } else {
            d.drag(&[own.clone(), foreign.clone()])
        }
        d.settled();
        let notes = d.notes(A);
        let copy = notes.first().map(|n| d.e.base.join("files").join(place("2026-08", A, n, 1)));
        let marks = std::mem::take(&mut *d.shell.marks.borrow_mut());
        if copy.is_none_or(|copy| marks != [(copy, url_of(A))]) {
            wrong.push(format!("{how}: помечены {marks:?}, а надо одну копию — с адресом заявки"));
        }
    }
    d.put(Picture(picture(1)));
    if !d.shell.marks.borrow().is_empty() {
        wrong.push(format!("снимок из буфера помечен: {:?}", d.shell.marks.borrow()));
    }
    d.shell.no_marks.set(true);
    d.put(Files(vec![foreign]));
    if d.notes(A).len() != 4 || !d.said().is_empty() {
        wrong.push(format!("диск не хранит пометок: заметок {}, сказано «{}»", d.notes(A).len(), d.said()));
    }
    d.click("свой.xlsx", 0);
    if d.shell.opened.borrow().len() != 1 || d.sees("пометки") {
        wrong.push(format!("свой файл: открыто {:?}, о пометке сказано — {}", d.shell.opened.borrow(), d.sees("пометки")));
    }
    none_of(wrong);
}

/// Быстрый поиск помнит файл заявки, а его в базе уже нет: указателю на слово не верят.
fn an_old_index_does_not_choose_the_month(jobs: &Jobs) {
    let d = desk("pa-index", jobs);
    let old = d.lay("tickets/2026-07/902 — Сканер.md", ticket_file(B, Some("2026-07-10T10:00:00+03:00")));
    d.open(B);
    d.focus_board();
    look::key(d.window(), "k", true);
    let index = d.e.dir.join("base-index.tsv");
    d.e.wait("проверка сама: указатель собран и помнит заявку", || {
        d.type_text("с");
        fs::read_to_string(&index).is_ok_and(|text| text.contains("902"))
    });
    d.w().set_palette_open(false);
    update();
    fs::remove_file(old).unwrap();
    d.put(Picture(picture(1)));
    let notes = d.notes(B);
    assert_eq!(notes.len(), 1, "сказано «{}»", d.said());
    assert_eq!(d.files(), lying(&[(place("2026-10", B, &notes[0], 0), picture(1))]), "месяц — у сервера, а не из указателя");
}

fn a_ticket_that_cannot_be_read_is_said(jobs: &Jobs) {
    let d = desk("pa-unread", jobs);
    d.open(B);
    d.write("слова");
    let mut wrong = Vec::new();
    for code in [500, 404, 403] {
        d.e.world.errors.lock().unwrap().insert(B, code);
        d.put(Picture(picture(1)));
        wrong.extend(untouched(&d, &format!("ответ {code}")));
        let start = "Заявку #902 не прочитать — файл положить некуда: ";
        if d.said().strip_prefix(start).is_none_or(|why| why.trim().is_empty()) {
            wrong.push(format!("ответ {code}: сказано «{}», а надо «{start}<почему>»", d.said()));
        }
        if d.field() != "слова" || d.e.base.join("files").exists() {
            wrong.push(format!("ответ {code}: в поле «{}», папка files есть — {}", d.field(), d.e.base.join("files").exists()));
        }
    }
    d.e.world.errors.lock().unwrap().clear();
    d.put(Picture(picture(1)));
    if texts(&d.notes(B)) != ["слова"] || !d.said().is_empty() || !d.field().is_empty() {
        wrong.push(format!("сервер ожил: заметки {:?}, сказано «{}»", texts(&d.notes(B)), d.said()));
    }
    none_of(wrong);
}

// ---------- пока кладётся ----------

/// Начать класть на карточку B и застать на полпути: сервер держит ответ о заявке.
#[track_caller]
fn begun(name: &str, jobs: &Jobs, words: &str) -> Desk {
    let d = desk(name, jobs);
    d.hold(B);
    d.open(B);
    d.write(words);
    d.paste(Picture(picture(1)));
    assert_eq!(d.said(), STORING, "нажали — сразу видно, что файл кладётся");
    assert_eq!(d.field(), words, "слова в поле, пока заметки нет");
    assert!(d.notes(B).is_empty(), "сначала файл, потом заметка");
    d
}

/// Отпустить сервер и дождаться заметки у B.
#[track_caller]
fn finished(d: &Desk, notes: usize) -> Vec<Note> {
    d.release();
    d.e.wait("заметка у своей карточки", || d.notes(B).len() >= notes);
    d.notes(B)
}

fn a_note_goes_to_its_own_card_whatever_is_open_now(jobs: &Jobs) {
    let mut wrong = Vec::new();
    type Go = fn(&Desk);
    let elsewhere: [(&str, Go); 3] = [
        ("открыли другую", |d| d.open(A)),
        ("панель закрыли", |d| {
            d.w().set_panel_open(false);
            update();
        }),
        ("ничего не выбрано", |d| {
            d.w().invoke_select("".into());
            update();
        }),
    ];
    for (what, go) in elsewhere {
        let d = begun("pa-switch", jobs, "слова");
        go(&d);
        if what == "открыли другую" && !d.said().is_empty() {
            wrong.push(format!("{what}: у неё сказано «{}»", d.said()));
        }
        let notes = finished(&d, 1);
        if texts(&notes) != ["слова"] || ends(&notes[0]) != [".png"] {
            wrong.push(format!("{what}: {notes:?}"));
        }
        if !d.notes(A).is_empty() || !d.notes(OWN).is_empty() {
            wrong.push(format!("{what}: заметка у чужой карточки"));
        }
        if d.files() != lying(&[(place("2026-10", B, &notes[0], 0), picture(1))]) {
            wrong.push(format!("{what}: в базе {:?}", d.files().keys()));
        }
        d.open(B);
        if (d.field().as_str(), d.said().as_str()) != ("", "") {
            wrong.push(format!("{what}: вернулись — в поле «{}» (слова уже в заметке), сказано «{}»", d.field(), d.said()));
        }
    }
    none_of(wrong);
}

fn words_typed_meanwhile_stay_in_the_field(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let d = begun("pa-typed", jobs, "раз");
    d.type_text(" два");
    let notes = finished(&d, 1);
    d.settled();
    if texts(&notes) != ["раз"] || d.field().trim() != "два" {
        wrong.push(format!("дописали: в заметке {:?}, в поле «{}»", texts(&notes), d.field()));
    }
    let d = begun("pa-rewritten", jobs, "раз");
    look::key(d.window(), "a", true);
    d.type_text("иное");
    let notes = finished(&d, 1);
    d.settled();
    if texts(&notes) != ["раз"] || d.field() != "иное" {
        wrong.push(format!("переписали: в заметке {:?}, в поле «{}»", texts(&notes), d.field()));
    }
    // набранное на другой карточке — тоже человека
    let d = begun("pa-elsewhere", jobs, "раз");
    d.open(A);
    d.click_field();
    look::key(d.window(), "a", true);
    d.type_text("другое");
    finished(&d, 1);
    d.e.fence();
    if d.field() != "другое" {
        wrong.push(format!("набрали на другой карточке: в поле «{}»", d.field()));
    }
    none_of(wrong);
}

fn two_pastes_in_a_row_are_two_notes(jobs: &Jobs) {
    let d = begun("pa-two", jobs, "слова");
    let file = d.file("a.txt", "а");
    d.paste(Files(vec![file]));
    let notes = finished(&d, 2);
    d.settled();
    let mut kept: Vec<Vec<String>> = notes.iter().map(ends).collect();
    kept.sort();
    assert_eq!(kept, [vec![" — a.txt".to_string()], vec![".png".to_string()]], "обе, у каждой свой файл: {notes:?}");
    assert_eq!(d.files().len(), 2, "{:?}", d.files().keys());
    let mut words = texts(&notes);
    words.sort();
    assert_eq!(words, ["", "слова"], "слова — в одной из них, а не в обеих");
    assert_eq!(d.field(), "");
    assert!(d.notes(A).is_empty());
}

/// Из двух вставок подряд первая не легла, вторая легла: слова ушли с первой — они снова в поле, и ни одной заметки с ними ещё нет.
fn words_of_the_paste_that_failed_come_back_and_are_not_doubled(jobs: &Jobs) {
    let d = desk("pa-first-failed", jobs);
    d.hold(B);
    d.open(B);
    d.write("слова");
    d.paste(Files(vec![d.missing()]));
    assert_eq!(d.said(), STORING, "проверка сама: первая кладётся");
    d.paste(Picture(picture(1)));
    let notes = finished(&d, 1);
    d.settled();
    let mut wrong = Vec::new();
    if texts(&notes) != [""] || ends(&notes[0]) != [".png"] {
        wrong.push(format!("вторая: {notes:?}"));
    }
    if d.field() != "слова" || !d.said().contains("пропал.txt") {
        wrong.push(format!("в поле «{}», сказано «{}»", d.field(), d.said()));
    }
    d.click_field();
    d.key(Key::Return);
    let mut words = texts(&d.notes(B));
    words.sort();
    if words != ["", "слова"] || !d.field().is_empty() {
        wrong.push(format!("Enter: заметки {words:?}, в поле «{}»", d.field()));
    }
    none_of(wrong);
}

/// Две неудачи: у каждой своя причина — обе на виду; причина одна — сказана один раз.
fn reasons_of_two_failures_are_told_once_each(jobs: &Jobs) {
    let d = desk("pa-reasons", jobs);
    let mut wrong = Vec::new();
    let mut want = |what: &str, lines: &[&str]| {
        d.settled();
        let said = d.said();
        if said.lines().count() != lines.len() || !lines.iter().all(|l| said.contains(l)) {
            wrong.push(format!("{what}: сказано «{said}», а надо про {lines:?}"));
        }
    };
    d.open(A);
    d.paste(Files(vec![d.folder(), d.folder()]));
    want("две папки сразу", &[NO_FOLDERS]);
    d.open(B);
    d.hold(B);
    d.paste(Files(vec![d.missing()]));
    d.paste(Files(vec![d.folder()]));
    d.release();
    want("разные причины подряд", &["пропал.txt", NO_FOLDERS]);
    d.hold(B);
    d.paste(Files(vec![d.folder()]));
    d.paste(Files(vec![d.folder()]));
    d.release();
    want("одна и та же подряд", &[NO_FOLDERS]);
    none_of(wrong);
}

/// Файл не лёг, а его карточка уже не на экране: человек узнаёт об этом всё равно — с номером и причиной.
fn a_failure_finds_the_person_whatever_is_open(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for how in ["открыли другую", "панель закрыли"] {
        let d = desk("pa-failed-away", jobs);
        d.hold(B);
        d.open(B);
        d.paste(Files(vec![d.missing()]));
        if how == "открыли другую" {
            d.open(A);
        } else {
            d.w().set_panel_open(false);
            update();
        }
        d.release();
        d.e.wait("сказано поверх доски", || d.w().get_dialog_open());
        let said = format!("{} / {}", d.w().get_dialog_heading(), d.w().get_dialog_text());
        if !said.contains("#902") || !said.contains("пропал.txt") {
            wrong.push(format!("{how}: «{said}»"));
        }
        if !d.said().is_empty() || !d.notes(A).is_empty() || !d.notes(B).is_empty() {
            wrong.push(format!("{how}: в панели «{}», заметок {} и {}", d.said(), d.notes(A).len(), d.notes(B).len()));
        }
    }
    none_of(wrong);
}

/// Вышли, пока файл клался: выход его дождался — и заметка записана; не дождался — строка в журнале.
fn leaving_waits_for_a_file_on_its_way(jobs: &Jobs) {
    let d = begun("pa-leave", jobs, "слова");
    let world = d.e.world.clone();
    let soon = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        world.holds.lock().unwrap().clear();
    });
    d.e.app.finish();
    soon.join().unwrap();
    let kept = d.saved(B).map(|t| t.notes).unwrap_or_default();
    assert_eq!((texts(&kept), kept[0].files.len()), (vec!["слова".to_string()], 1), "заметка — в tickets.json");
    assert_eq!(d.files().len(), 1, "и файл в базе: {:?}", d.files().keys());

    let d = begun("pa-left", jobs, "слова");
    d.e.app.use_leave_wait(Duration::from_millis(100));
    d.e.app.finish();
    assert!(d.saved(B).is_none_or(|t| t.notes.is_empty()), "не лёг — и заметки нет");
    assert!(d.journal().contains("#902"), "в журнале — чей файл: {}", d.journal());
    d.release();
}

/// Картинка в буфере есть, а прочесть её не вышло: сказать, а не промолчать.
fn a_picture_that_cannot_be_read_is_said(jobs: &Jobs) {
    let d = desk("pa-unreadable", jobs);
    d.open(A);
    d.write("слова");
    d.paste(Unread);
    let mut wrong = untouched(&d, "картинка не прочиталась");
    if !d.said().contains("не прочитать") || d.field() != "слова" {
        wrong.push(format!("сказано «{}», в поле «{}»", d.said(), d.field()));
    }
    d.put(Picture(picture(1)));
    if texts(&d.notes(A)) != ["слова"] || !d.said().is_empty() {
        wrong.push(format!("вторая попытка: {:?}, сказано «{}»", texts(&d.notes(A)), d.said()));
    }
    none_of(wrong);
}

/// Заметки в панели часто за краем: что файл лёг, сказано у поля — у своей карточки и пока не занялись другим.
fn what_was_stored_is_told_at_the_field(jobs: &Jobs) {
    let d = desk("pa-done", jobs);
    let done = || d.w().get_note_done().to_string();
    let mut wrong = Vec::new();
    let mut want = |what: &str, right: bool| {
        if !right {
            wrong.push(format!("{what}: «{}», «{}»", done(), d.said()));
        }
    };
    d.open(A);
    want("ничего не клали", done().is_empty());
    d.put(Picture(picture(1)));
    let shot = d.notes(A)[0].created_at.format("скриншот %H:%M — в заметках").to_string();
    want("скриншот", done() == shot);
    d.open(B);
    want("другая карточка", done().is_empty());
    d.open(A);
    want("вернулись", done().is_empty());
    d.put(Files(vec![d.file("a.xlsx", "а"), d.file("письмо.msg", "б")]));
    want("два файла", done() == "a.xlsx, письмо.msg — в заметках");
    d.click_field();
    d.type_text("д");
    want("пишут дальше", done().is_empty());
    d.key(Key::Return);
    d.put(Files(vec![d.file("a.xlsx", "а"), d.missing()]));
    want("часть не легла", d.said().contains("пропал.txt"));
    // начали снова: прежнее «в заметках» было не об этом
    d.put(Files(vec![d.missing()]));
    want("не легло ничего", done().is_empty() && !d.said().is_empty());
    // легло, когда открыта уже другая: у неё — ни слова
    d.hold(B);
    d.open(B);
    d.paste(Picture(picture(3)));
    want("кладётся", done().is_empty() && d.said() == STORING);
    d.open(A);
    finished(&d, 1);
    want("чужое", done().is_empty());
    none_of(wrong);
}

/// Нажали Enter, пока файл ещё кладётся: те же слова не становятся заметкой дважды.
fn enter_while_a_file_is_being_stored_does_not_double_the_words(jobs: &Jobs) {
    let d = begun("pa-enter", jobs, "слова");
    d.key(Key::Return);
    d.release();
    d.e.wait("файл лёг", || d.notes(B).iter().any(|n| !n.files.is_empty()));
    let notes = d.notes(B);
    assert_eq!(notes.iter().filter(|n| n.text == "слова").count(), 1, "слова записаны один раз: {notes:?}");
    assert_eq!(d.field(), "");
}

/// Удалить открытую карточку, как человек: вопрос и «Удалить».
#[track_caller]
fn delete_card(d: &Desk) {
    d.w().invoke_delete_card();
    update();
    d.click("Удалить", 0);
    assert!(!d.w().get_dialog_open(), "проверка сама: на вопрос ответили");
}

fn a_card_deleted_meanwhile_leaves_no_files(jobs: &Jobs) {
    let d = begun("pa-deleted", jobs, "слова");
    delete_card(&d);
    assert!(d.saved(B).is_none(), "проверка сама: карточка удалена");
    let since = posted();
    d.release();
    wait_posted("итог прерванной укладки", since, 1, Duration::from_secs(10));
    d.e.wait("файл удалённой карточки ушёл из базы", || d.files().is_empty());
    // и дальше всё как обычно; к этому времени поздний файл уже лежал бы
    d.open(A);
    d.put(Picture(picture(2)));
    let notes = d.notes(A);
    assert_eq!(notes.len(), 1, "сказано «{}»", d.said());
    assert_eq!(d.files(), lying(&[(place("2026-08", A, &notes[0], 0), picture(2))]), "в базе — только файл живой карточки");
}

fn a_base_moved_meanwhile_keeps_nothing_and_says_so(jobs: &Jobs) {
    let d = begun("pa-moved", jobs, "слова");
    let other = d.e.dir.join("другая база");
    fs::create_dir_all(&other).unwrap();
    let to = other.display().to_string();
    apply(&d.e, move |s| s.knowledge_dir = to);
    d.release();
    d.e.wait("сказано, что стало с файлом", || !d.said().is_empty() && d.said() != STORING);
    d.e.wait("в прежней базе ничего не осталось", || d.files().is_empty());
    let mut wrong = untouched(&d, "папку базы сменили");
    if !d.files_in(&other).is_empty() {
        wrong.push(format!("в новой базе {:?}", d.files_in(&other).keys()));
    }
    if d.field() != "слова" {
        wrong.push(format!("в поле «{}»", d.field()));
    }
    d.put(Picture(picture(1)));
    if d.files_in(&other).len() != 1 || texts(&d.notes(B)) != ["слова"] {
        wrong.push(format!("вставили снова: в новой базе {:?}, сказано «{}»", d.files_in(&other).keys(), d.said()));
    }
    none_of(wrong);
}

// ---------- 12. заход сам ----------

/// Начинается ли заход, когда проходит столько времени: идёт — видно сразу, успел кончиться — видно по запросам.
fn begins(d: &Desk, ms: u64) -> bool {
    d.e.fence();
    let before = d.e.paths().len();
    pass_time(ms);
    let running = d.e.app.auto_export_running() || d.e.app.auto_sync_running();
    d.e.fence();
    running || d.e.paths().len() > before
}

#[track_caller]
fn landed(d: &Desk) {
    d.e.wait("конец захода", || !d.e.app.auto_sync_running() && !d.e.app.auto_export_running());
}

/// Файл заявки в базе, какой он сейчас.
fn ticket_text(d: &Desk, n: i32) -> String {
    let months = fs::read_dir(d.e.base.join("tickets")).into_iter().flatten().flatten();
    let files = months.flat_map(|m| fs::read_dir(m.path()).into_iter().flatten().flatten());
    let path = files.map(|f| f.path()).find(|p| p.file_name().unwrap().to_string_lossy().starts_with(&format!("{n} — ")));
    path.map_or("(файла нет)".into(), |p| fs::read_to_string(p).unwrap())
}

fn a_note_with_a_file_starts_a_pass_and_so_does_its_deletion(jobs: &Jobs) {
    let d = desk("pa-pass", jobs);
    d.open(B);
    d.put(Picture(picture(1)));
    assert_eq!(d.notes(B).len(), 1, "проверка сама: заметка есть; сказано «{}»", d.said());
    assert!(!begins(&d, PAUSE - 1), "пять секунд ещё не прошли");
    assert!(begins(&d, 1), "через пять секунд после заметки начинается заход");
    landed(&d);
    assert_eq!(d.files().len(), 1, "заход файла не тронул: {:?}", d.files().keys());
    // агент видит его: ссылка в файле заявки ведёт туда, куда файл положен
    let link = format!("![[files/{}]]", place("2026-10", B, &d.notes(B)[0], 0));
    let ticket = ticket_text(&d, B);
    assert!(ticket.contains(&link), "в файле заявки нет «{link}»:\n{ticket}");
    d.click(DELETE, 0);
    d.click("Удалить", 0);
    d.e.wait("файл ушёл вместе с заметкой", || d.files().is_empty());
    assert!(!begins(&d, PAUSE - 1), "удалили: пять секунд ещё не прошли");
    assert!(begins(&d, 1), "и после удаления — заход");
    landed(&d);
    assert!(!ticket_text(&d, B).contains("## Мои заметки"), "и раздела в файле заявки больше нет");
}

// ---------- 9. перетаскивание ----------

fn the_hint_says_where_the_files_will_go(jobs: &Jobs) {
    let mut wrong = Vec::new();
    let mut check = |what: &str, d: &Desk, files: &[PathBuf], want: &str| {
        d.over(files);
        if d.hint() != want {
            wrong.push(format!("{what}: «{}» вместо «{want}»", d.hint()));
        }
        d.away();
        if !d.hint().is_empty() {
            wrong.push(format!("{what}: файлы унесли, а подсказка — «{}»", d.hint()));
        }
        wrong.extend(untouched(d, what));
    };
    let d = desk("pa-hint", jobs);
    let files = [d.file("a.txt", "а"), d.file("b.txt", "б"), d.file("c.txt", "в")];
    check("карточка не выбрана", &d, &files[..1], "Откройте карточку — файл ляжет к ней");
    d.open(A);
    check("один файл", &d, &files[..1], "Отпустите — файл ляжет к заявке #901");
    check("три файла", &d, &files, "Отпустите — файлы (3) лягут к заявке #901");
    check("снова один", &d, &files[..1], "Отпустите — файл ляжет к заявке #901");
    d.open(B);
    check("другая карточка", &d, &files[..1], "Отпустите — файл ляжет к заявке #902");
    d.w().set_panel_open(false);
    update();
    check("панель закрыта", &d, &files[..1], "Откройте карточку — файл ляжет к ней");
    for (what, change, card, words) in nowhere() {
        let d = desk("pa-hint-nowhere", jobs);
        apply(&d.e, change);
        d.open(card);
        check(what, &d, &files[..1], words);
    }
    let d = desk_with("pa-hint-reply", jobs, json!({"AllowIntraserviceWrite": true}), &[], true);
    d.open(A);
    d.w().invoke_open_reply();
    check("открыта форма ответа", &d, &files[..1], NOT_WITH_REPLY);
    d.w().invoke_reply_close();
    d.w().invoke_delete_card();
    update();
    d.over(&files[..1]);
    if d.hint().contains("Отпустите") {
        wrong.push(format!("открыт вопрос: подсказка обещает «{}»", d.hint()));
    }
    none_of(wrong);
}

fn files_of_one_drop_are_one_note_sixty_milliseconds_after_the_last(jobs: &Jobs) {
    let d = desk("pa-drop", jobs);
    d.open(A);
    d.write("из почты");
    let files = [d.file("a.txt", "а"), d.file("b.txt", "б"), d.file("c.txt", "в")];
    d.over(&files);
    d.release_files(&files[..1]);
    assert_eq!(d.hint(), "", "отпустили — подсказки нет, хотя «унесли» winit не говорит");
    pass_time(GATHER - 1);
    d.release_files(&files[1..2]);
    pass_time(GATHER - 1);
    d.release_files(&files[2..]);
    pass_time(GATHER - 1);
    none_of(untouched(&d, "шестьдесят миллисекунд после последнего ещё не прошли"));
    pass_time(1);
    d.settled();
    let notes = d.notes(A);
    assert_eq!(texts(&notes), ["из почты"], "одна заметка со словами из поля; сказано «{}»", d.said());
    assert_eq!(ends(&notes[0]), [" — a.txt", " — b.txt", " — c.txt"]);
    assert_eq!((d.files().len(), d.field()), (3, String::new()));
    pass_time(GATHER * 10);
    d.settled();
    assert_eq!((d.notes(A).len(), d.files().len()), (1, 3), "бросок один — и заметка одна");
    d.drag(&files[..1]);
    d.settled();
    assert_eq!(d.notes(A).len(), 2, "второй бросок — вторая заметка");
}

/// Отпустили над одной карточкой и тут же открыли другую: файл — той, что была в подсказке.
fn a_drop_belongs_to_the_card_it_was_dropped_on(jobs: &Jobs) {
    let d = desk("pa-drop-switch", jobs);
    d.open(A);
    let files = [d.file("a.txt", "а")];
    d.over(&files);
    d.release_files(&files);
    d.open(B);
    pass_time(GATHER);
    d.e.wait("заметка у той карточки, над которой отпустили", || d.notes(A).len() == 1);
    assert!(d.notes(B).is_empty(), "а не у открытой теперь");
    assert_eq!(d.files(), lying(&[(place("2026-08", A, &d.notes(A)[0], 0), "а".as_bytes().to_vec())]));
}

fn a_drop_without_a_place_stores_nothing(jobs: &Jobs) {
    let mut wrong = Vec::new();
    for (what, change, card, words) in nowhere() {
        let d = desk("pa-drop-nowhere", jobs);
        apply(&d.e, change);
        d.open(card);
        d.write("слова");
        d.drag(&[d.file("a.txt", "а")]);
        wrong.extend(untouched(&d, what));
        if d.said() != words || d.field() != "слова" || !d.hint().is_empty() {
            wrong.push(format!("{what}: сказано «{}», в поле «{}», подсказка «{}»", d.said(), d.field(), d.hint()));
        }
    }
    let d = desk("pa-drop-nocard", jobs);
    let file = d.file("a.txt", "а");
    d.drag(std::slice::from_ref(&file));
    wrong.extend(untouched(&d, "карточка не открыта"));
    // открыли карточку потом: брошенное раньше на неё не падает
    d.open(A);
    pass_time(GATHER * 10);
    wrong.extend(untouched(&d, "карточку открыли после броска"));
    d.w().invoke_delete_card();
    update();
    d.drag(std::slice::from_ref(&file));
    wrong.extend(untouched(&d, "открыт вопрос"));
    d.key(Key::Escape);
    pass_time(GATHER * 10);
    wrong.extend(untouched(&d, "вопрос закрыли после броска"));
    d.drag(&[d.folder()]);
    d.settled();
    wrong.extend(untouched(&d, "папка"));
    if !d.said().contains(NO_FOLDERS) {
        wrong.push(format!("папка: сказано «{}»", d.said()));
    }
    d.drag(&[file]);
    d.settled();
    if d.notes(A).len() != 1 || !d.said().is_empty() {
        wrong.push(format!("открытая карточка: заметок {}, сказано «{}»", d.notes(A).len(), d.said()));
    }
    none_of(wrong);
}

/// «Унесли» потерялось: мышь ходит по окну уже без файлов — и подсказка его не накрывает.
fn a_lost_goodbye_does_not_leave_the_window_covered(jobs: &Jobs) {
    let d = desk("pa-lost", jobs);
    d.open(A);
    let files = [d.file("a.txt", "а"), d.file("b.txt", "б")];
    d.over(&files);
    assert_eq!(d.hint(), "Отпустите — файлы (2) лягут к заявке #901");
    d.mouse(300.0, 300.0);
    assert_eq!(d.hint(), "", "мышь пошла по окну без файлов");
    d.over(&files[..1]);
    assert_eq!(d.hint(), "Отпустите — файл ляжет к заявке #901", "прежние два не посчитаны ещё раз");
    d.release_files(&files[..1]);
    d.mouse(310.0, 300.0); // мышь сразу после броска ничего не отменяет
    pass_time(GATHER);
    d.settled();
    assert_eq!(d.notes(A).len(), 1, "сказано «{}»", d.said());
    // окно по-прежнему слышит то, ради чего фильтр появился
    let weak = d.w().as_weak();
    let was = d.w().get_repaint_epoch();
    let resized = on_event(&weak, &WinitEvent::Resized(WinitSize::new(1280, 1500)));
    assert_eq!((d.w().get_repaint_epoch(), resized), (was + 1, EventResult::Propagate), "после `Resized` — кадр целиком");
    let hovered = on_event(&weak, &WinitEvent::Focused(true));
    assert_eq!(hovered, EventResult::Propagate, "остальные события идут дальше, в Slint");
}

// ---------- 10. строка заметки ----------

/// Папка заявки A в базе.
fn at_a(d: &Desk, name: &str) -> PathBuf {
    d.e.base.join("files/2026-08/901").join(stored(name))
}

fn a_click_opens_the_file_or_says_why_not(jobs: &Jobs) {
    let names = ["", "отчёт.xlsx", "setup.exe", "данные.xyz", "пропал.pdf"].map(stored);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let d = desk_with("pa-click", jobs, json!({}), &[(A, vec![note(1, "пять файлов", &names)])], true);
    for name in ["", "отчёт.xlsx", "setup.exe", "данные.xyz"] {
        d.lay(&format!("files/2026-08/901/{}", stored(name)), "x");
    }
    *d.shell.dangerous.borrow_mut() = ".xyz".into();
    d.open(A);
    assert!(!d.sees("файла нет"), "диск спрашивают по щелчку, а не рисуя панель");
    let mut wrong = Vec::new();
    for (shown, name) in [("скриншот 14:05", ""), ("отчёт.xlsx", "отчёт.xlsx")] {
        d.click(shown, 0);
        let opened = std::mem::take(&mut *d.shell.opened.borrow_mut());
        if opened != [at_a(&d, name)] || d.sees("не открылся") || !d.shell.shown.borrow().is_empty() {
            wrong.push(format!("«{shown}»: открыто {opened:?}, показано в папке {:?}", d.shell.shown.borrow()));
        }
    }
    for name in ["setup.exe", "данные.xyz"] {
        d.click(name, 0);
        let shown = std::mem::take(&mut *d.shell.shown.borrow_mut());
        if shown != [at_a(&d, name)] || !d.shell.opened.borrow().is_empty() {
            wrong.push(format!("«{name}»: показано {shown:?}, открыто {:?}", d.shell.opened.borrow()));
        }
        if !d.sees(NOT_RUN) {
            wrong.push(format!("«{name}»: не сказано, почему не открыт"));
        }
    }
    d.click("пропал.pdf", 0);
    if !d.sees("файла нет") || !d.shell.opened.borrow().is_empty() || !d.shell.shown.borrow().is_empty() {
        wrong.push(format!("файла нет: сказано — {}, открыто {:?}", d.sees("файла нет"), d.shell.opened.borrow()));
    }
    // приехал через git — и открывается
    d.lay(&format!("files/2026-08/901/{}", stored("пропал.pdf")), "x");
    d.click("пропал.pdf", 0);
    if d.sees("файла нет") || *d.shell.opened.borrow() != [at_a(&d, "пропал.pdf")] {
        wrong.push(format!("файл приехал: «файла нет» ещё на экране — {}", d.sees("файла нет")));
    }
    *d.shell.refuses.borrow_mut() = "нет программы".into();
    d.click("отчёт.xlsx", 0);
    if !d.sees("не открылся: нет программы") {
        wrong.push("не открылся — и ни слова".into());
    }
    none_of(wrong);
}

/// Заметка только что появилась, а захода ещё не было: файла заявки в базе нет, а её скриншот уже есть.
fn a_fresh_file_opens_and_goes_away_before_any_pass(jobs: &Jobs) {
    let d = desk("pa-fresh", jobs);
    d.open(B);
    d.put(Files(vec![d.file("a.txt", "а")]));
    let notes = d.notes(B);
    assert_eq!(notes.len(), 1, "проверка сама: сказано «{}»", d.said());
    d.click("a.txt", 0);
    let path = d.e.base.join("files").join(place("2026-10", B, &notes[0], 0));
    assert_eq!(*d.shell.opened.borrow(), [path], "открыт тот самый файл");
    d.click(DELETE, 0);
    d.click("Удалить", 0);
    assert!(d.notes(B).is_empty());
    d.e.wait("файл ушёл вместе с заметкой", || d.files().is_empty());
}

/// Вопрос перед удалением: что на экране.
fn asked(d: &Desk) -> [String; 4] {
    let w = d.w();
    assert!(w.get_dialog_open(), "у заметки с файлами удаление спрашивают; заметок осталось {}", d.notes(A).len());
    [w.get_dialog_heading(), w.get_dialog_text(), w.get_dialog_action(), w.get_dialog_decline_text()].map(|s| s.to_string())
}

fn a_note_with_files_is_deleted_only_after_a_question(jobs: &Jobs) {
    let (picture, msg, alone) = (stored(""), stored("письмо.msg"), stored("a.txt"));
    let notes = vec![note(1, "слова", &[]), note(2, "со скрином", &[&msg, &picture]), note(3, "", &[&alone])];
    let d = desk_with("pa-ask", jobs, json!({}), &[(A, notes)], true);
    for name in ["", "письмо.msg", "a.txt", "чужой.txt"] {
        d.lay(&format!("files/2026-08/901/{}", stored(name)), "x");
    }
    d.lay("files/2026-08/901/98765 — снимок.png", "сервера");
    d.open(A);
    // без файлов — сразу, как и было
    d.click(DELETE, 0);
    assert!(!d.w().get_dialog_open(), "заметка без файлов уходит без вопроса");
    assert_eq!(texts(&d.notes(A)), ["со скрином", ""]);

    d.click(DELETE, 0);
    let question = ["Удалить заметку?", "Вместе с ней из базы знаний уйдут файлы: письмо.msg, скриншот 14:05.", "Удалить", "Отмена"];
    assert_eq!(asked(&d), question);
    let (was, journal) = (d.files(), d.journal());
    d.key(Key::Escape);
    d.click(DELETE, 0);
    d.click("Отмена", 0);
    assert!(!d.w().get_dialog_open());
    assert_eq!((texts(&d.notes(A)), d.files()), (vec!["со скрином".into(), String::new()], was.clone()), "передумали — всё на месте");

    d.click(DELETE, 0);
    d.click("Удалить", 0);
    assert_eq!(texts(&d.notes(A)), [""], "заметка ушла сразу");
    let gone = |name: &str| !was.is_empty() && !d.files().contains_key(&format!("2026-08/901/{}", stored(name)));
    d.e.wait("оба файла ушли", || gone("") && gone("письмо.msg"));
    assert_eq!(d.files().len(), was.len() - 2, "и только они: {:?}", d.files().keys());
    d.key("3");
    assert_eq!(d.w().get_panel().priority_level, 2, "вопрос закрылся — клавиши снова слышит доска");
    assert_eq!(d.journal(), journal, "всё удалось — в журнале ни строки");
}

/// Одна заявка в двух карточках (файл доски правили руками), и обе заметки называют один файл.
fn a_file_another_note_of_the_ticket_names_stays(jobs: &Jobs) {
    let (shared, own) = (stored("общий.txt"), stored("a.txt"));
    let d = desk_with(
        "pa-shared",
        jobs,
        json!({}),
        &[(A, vec![note(1, "первая", &[&shared, &own])]), (OWN, vec![note(2, "вторая", &[&shared])])],
        true,
    );
    let path = d.e.dir.join("tickets.json");
    d.e.app.save_now();
    let mut board: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    board[2]["IntraserviceId"] = A.into();
    fs::write(&path, board.to_string()).unwrap();
    let d = d.reopened();
    let names = [shared, own].map(|name| d.lay(&format!("files/2026-08/901/{name}"), "x"));
    d.open(A);
    d.click(DELETE, 0);
    d.click("Удалить", 0);
    d.e.wait("свой файл ушёл", || !names[1].exists());
    assert!(names[0].exists(), "а этот называет заметка другой карточки той же заявки");
    assert_eq!((d.notes(A).len(), d.notes(OWN).len()), (0, 1));
}

/// Под вопросом открыли другую карточку (уведомление): удаляется та заметка, о которой спросили.
fn the_question_is_about_its_own_note(jobs: &Jobs) {
    let (mine, other) = (stored("a.txt"), stored("b.txt"));
    let d = desk_with("pa-own", jobs, json!({}), &[(A, vec![note(1, "эта", &[&mine])]), (B, vec![note(2, "чужая", &[&other])])], true);
    let files = [d.lay(&format!("files/2026-08/901/{mine}"), "x"), d.lay(&format!("files/2026-08/902/{other}"), "x")];
    d.open(A);
    d.click(DELETE, 0);
    asked(&d);
    d.w().invoke_select(card_key(B).into());
    update();
    d.click("Удалить", 0);
    d.e.wait("файл той заметки ушёл", || !files[0].exists());
    assert_eq!((texts(&d.notes(A)), texts(&d.notes(B))), (vec![], vec!["чужая".to_string()]));
    assert!(files[1].exists(), "файл чужой заметки цел");
}

fn a_file_that_cannot_go_is_one_line_in_the_journal(jobs: &Jobs) {
    let name = stored("a.txt");
    let d = desk_with("pa-stuck", jobs, json!({}), &[(A, vec![note(1, "слова", &[&name])])], true);
    // файл открыт в просмотрщике; здесь — на его месте папка
    d.lay(&format!("files/2026-08/901/{name}/внутри.txt"), "x");
    d.open(A);
    let before = d.journal();
    d.click(DELETE, 0);
    d.click("Удалить", 0);
    assert!(d.notes(A).is_empty(), "заметка ушла всё равно");
    d.e.wait("в журнале сказано, что файл остался", || d.journal() != before);
    // следующее дело — чтобы вторая строка успела появиться, если она есть
    d.put(Picture(picture(1)));
    let journal = d.journal();
    assert_eq!(journal[before.len()..].matches("\n\n").count(), 1, "одна строка: {journal}");
    assert!(!d.w().get_dialog_open(), "и окно об этом не открывается");
}

fn a_deleted_card_leaves_its_files_in_the_base(jobs: &Jobs) {
    let name = stored("a.txt");
    let d = desk_with("pa-card", jobs, json!({}), &[(A, vec![note(1, "слова", &[&name])])], true);
    let file = d.lay(&format!("files/2026-08/901/{name}"), "x");
    d.open(A);
    assert_eq!(d.buttons("a.txt").len(), 1, "проверка сама: файл в строке заметки");
    delete_card(&d);
    d.open(B);
    d.put(Picture(picture(1)));
    assert_eq!(d.notes(B).len(), 1);
    assert!(d.saved(A).is_none() && file.exists(), "заявка в базе осталась — и файл при ней");
}

// ---------- Интрасервис ----------

/// За весь путь — вставка, бросок, открытие, удаление, заход — до сервера дошли только чтения, и о файле он не узнал.
fn nothing_goes_to_intraservice(jobs: &Jobs) {
    let d = desk_with("pa-guard", jobs, json!({"AllowIntraserviceWrite": true}), &[], true);
    d.open(B);
    d.write("секретные слова");
    d.put(Picture(picture(1)));
    d.drag(&[d.file("секретный файл.txt", "а")]);
    d.settled();
    assert_eq!(d.notes(B).len(), 2, "проверка сама: обе заметки есть; сказано «{}»", d.said());
    d.click("секретный файл.txt", 0);
    d.click(DELETE, 0);
    d.click("Удалить", 0);
    d.e.wait("файл ушёл", || d.files().len() == 1);
    assert!(begins(&d, PAUSE), "проверка сама: заход начался");
    landed(&d);
    common::no_writes();
    let told: Vec<String> = d.e.paths().into_iter().filter(|p| p.contains("секрет") || !p.starts_with("/api/")).collect();
    assert!(told.is_empty(), "сервер узнал о заметке: {told:?}");
    assert_eq!(clipboard().as_deref().filter(|c| c.contains("секрет")), None, "и в буфер ничего не положено");
}

#[test]
fn paste_app() {
    run(&[
        ("7: картинка — заметкой", a_picture_lies_beside_the_ticket_and_the_note_names_it),
        ("7: где бы ни был курсор", a_picture_goes_to_the_card_wherever_the_cursor_is),
        ("7: клавишу держат", a_held_key_adds_one_note),
        ("7: слова — туда, где курсор", text_goes_where_the_cursor_is),
        ("7: слова без курсора", text_without_a_cursor_goes_into_the_note_field),
        ("7: строки письма", pasted_lines_stay_lines),
        ("7: пусто и занято", an_empty_or_busy_clipboard_adds_nothing),
        ("7: поле ищет само", a_field_still_looks_into_the_clipboard_itself),
        ("8: несколько файлов", several_files_are_one_note),
        ("8: часть не легла", what_cannot_be_stored_is_named_and_the_rest_is_kept),
        ("8: ничего не легло", nothing_stored_means_no_note_and_the_words_stay),
        ("11: некуда", no_place_is_said_in_words_and_nothing_is_lost),
        ("11: заходов нет", without_passes_there_is_no_place_either),
        ("11: не на карточку", nothing_is_taken_where_it_has_no_card),
        ("11: только чтение", a_read_only_board_takes_nothing),
        ("11: форма ответа", files_do_not_go_with_a_reply),
        ("месяц — из базы или у сервера", the_month_comes_from_the_base_and_else_from_the_ticket),
        ("месяц — не из указателя", an_old_index_does_not_choose_the_month),
        ("пометка «из интернета»", a_file_from_the_internet_stays_marked_in_the_base),
        ("заявку не прочитать", a_ticket_that_cannot_be_read_is_said),
        ("пока кладётся: другая карточка", a_note_goes_to_its_own_card_whatever_is_open_now),
        ("пока кладётся: пишут дальше", words_typed_meanwhile_stay_in_the_field),
        ("пока кладётся: вторая вставка", two_pastes_in_a_row_are_two_notes),
        ("пока кладётся: первая из двух не легла", words_of_the_paste_that_failed_come_back_and_are_not_doubled),
        ("две неудачи — две причины", reasons_of_two_failures_are_told_once_each),
        ("не легло, а карточка не на экране", a_failure_finds_the_person_whatever_is_open),
        ("вышли, пока клался", leaving_waits_for_a_file_on_its_way),
        ("картинка не прочиталась", a_picture_that_cannot_be_read_is_said),
        ("лёг — сказано у поля", what_was_stored_is_told_at_the_field),
        ("пока кладётся: Enter", enter_while_a_file_is_being_stored_does_not_double_the_words),
        ("пока кладётся: карточку удалили", a_card_deleted_meanwhile_leaves_no_files),
        ("пока кладётся: другая папка базы", a_base_moved_meanwhile_keeps_nothing_and_says_so),
        ("12: заход сам", a_note_with_a_file_starts_a_pass_and_so_does_its_deletion),
        ("9: подсказка", the_hint_says_where_the_files_will_go),
        ("9: один бросок — одна заметка", files_of_one_drop_are_one_note_sixty_milliseconds_after_the_last),
        ("9: карточку сменили сразу", a_drop_belongs_to_the_card_it_was_dropped_on),
        ("9: бросили, а некуда", a_drop_without_a_place_stores_nothing),
        ("9: «унесли» потерялось", a_lost_goodbye_does_not_leave_the_window_covered),
        ("10: открыть файл", a_click_opens_the_file_or_says_why_not),
        ("10: до первого захода", a_fresh_file_opens_and_goes_away_before_any_pass),
        ("10: удалить — с вопросом", a_note_with_files_is_deleted_only_after_a_question),
        ("10: файл назван дважды", a_file_another_note_of_the_ticket_names_stays),
        ("10: вопрос о своей заметке", the_question_is_about_its_own_note),
        ("10: файл не удалился", a_file_that_cannot_go_is_one_line_in_the_journal),
        ("10: карточку удалили", a_deleted_card_leaves_its_files_in_the_base),
        ("в Интрасервис — ничего", nothing_goes_to_intraservice),
    ]);
}
