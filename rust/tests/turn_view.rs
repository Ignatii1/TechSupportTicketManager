//! Доска по ходу в окне (1.17.0, docs/HISTORY.md «1.17.0», решения 1–6 и 9, проверки 10–16): вид включают кнопка и клавиша, выбор помнится;
//! карточка всегда стоит там, где велит `turns::place`, — что бы её ни сдвинуло: рука, заход выгрузки, F5, автообновление, ответ из
//! карточки, услышанное слово, порог молчания, полночь, свой режим; отказ переносу не меняет ничего; лишнего не перерисовано и не
//! спрошено. Само правило проверяет `tests/turns.rs`, прежний вид — `turn_board.rs`, `silent_board.rs` и соседи.
//!
//! Сервер поддельный (`finder_world.rs`; где нужна запись — `reply_kit.rs`), окно без экрана; часы окна проверка переводит вперёд
//! (`reply::pass_time`). Один `#[test]`, сценарии под `catch_unwind`; `REPLY=часть имени` — только эти. Имена и заявки придуманы.

mod common;
#[path = "common/ears.rs"]
mod ears;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/reply_kit.rs"]
mod reply;
#[path = "common/turn_kit.rs"]
mod turn;
#[path = "common/finder_world.rs"]
mod world;

use chrono::{DateTime, Days, Local};
use common::window::{Jobs, conversation_text};
use ears::Ears;
use kit::{apply, reopen, size};
use look::{Role, rect};
use reply::{A, B, pass_time, run};
use serde_json::{Value, json};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, Model, SharedString};
use std::fmt::{Debug, Display};
use std::fs;
use std::time::Duration;
use ticketboard::board::Date;
use ticketboard::{CardData, ColumnData};
use turn::*;
use world::{Env, card_key};

const TITLES: [&str; 4] = ["Мой ход", "Ждём", "Молчат", "Готово"];
const FORMER: [&str; 4] = ["Входящие", "В работе", "Ждёт ответа", "Готово"];
const SWITCH: &str = "Доска по ходу (V)";
const NO_TURNS: &str = "Ваших ходов нет — все ждут ответа.";
const NO_INBOX: &str = "Входящих нет — всё в работе.";
/// Клавиша V на обеих раскладках, и с Caps Lock: «М» и «м» — русские.
const V: [&str; 4] = ["v", "V", "м", "М"];

const MINE: usize = 0;
const WAITING: usize = 1;
const SILENT: usize = 2;
const DONE: usize = 3;

// ---------- сверка ----------

/// Не то — в список: одна неудача не прячет следующих.
fn same<T: PartialEq + Debug>(out: &mut Vec<String>, what: impl Display, got: T, want: T) {
    if got != want {
        out.push(format!("{what}: {got:?} вместо {want:?}"));
    }
}

#[track_caller]
fn none_of(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "\n  {}", wrong.join("\n  "));
}

/// Номера карточек по колонкам, сверху вниз.
type Sides<'a> = [&'a [i32]; 4];

fn stand(out: &mut Vec<String>, e: &Env, what: impl Display, want: Sides) {
    same(out, format!("{what}: где карточки"), ids(e), want.map(<[i32]>::to_vec));
}

#[track_caller]
fn stands(e: &Env, what: impl Display, want: Sides) {
    let mut out = Vec::new();
    stand(&mut out, e, what, want);
    none_of(out);
}

fn columns(e: &Env) -> Vec<ColumnData> {
    e.app.window.get_columns().iter().collect()
}

fn titles(e: &Env) -> Vec<String> {
    columns(e).iter().map(|c| c.title.to_string()).collect()
}

fn hints(e: &Env) -> Vec<String> {
    columns(e).iter().map(|c| c.hint.to_string()).collect()
}

fn marks(e: &Env) -> Vec<(i32, String, String, i32)> {
    let mut all: Vec<i32> = ids(e).concat();
    all.sort();
    all.into_iter().map(|n| (n, mark(e, n))).map(|(n, (text, short, kind))| (n, text, short, kind)).collect()
}

fn on(e: &Env) -> bool {
    e.app.window.get_by_turn()
}

#[track_caller]
fn view(e: &Env) {
    e.app.set_by_turn(true);
    update();
    assert!(on(e), "проверка сама: включена доска по ходу");
}

/// Выбрана `n`, её панель открыта, в панели — она.
fn chosen(out: &mut Vec<String>, e: &Env, what: impl Display, n: i32) {
    let w = &e.app.window;
    let got = (w.get_selected_key().to_string(), w.get_panel_open(), w.get_panel().number.to_string());
    same(out, format!("{what}: выбранная и её панель"), got, (card_key(n), true, format!("#{n}")));
}

fn text(e: &Env, name: &str) -> String {
    fs::read_to_string(e.dir.join(name)).unwrap_or_else(|err| format!("({name}: {err})"))
}

/// `tickets.json`, каким доску записывают: карточка заявки `n`.
fn saved(e: &Env, n: i32) -> Value {
    e.app.save_now();
    let all: Vec<Value> = serde_json::from_str(&text(e, "tickets.json")).unwrap();
    all.into_iter().find(|t| t["IntraserviceId"] == n).unwrap_or_else(|| panic!("карточки #{n} нет в tickets.json"))
}

/// `tickets.json` — уже такой, каким его пишет программа: сверять файлы до и после можно слово в слово.
fn rewrite(e: &Env, n: i32) {
    select(e, n);
    for title in ["Другое".to_string(), format!("Заявка {n}")] {
        e.app.window.invoke_edit_title(title.into());
    }
    e.app.save_now();
    e.app.window.set_panel_open(false);
    e.app.window.invoke_select("".into());
}

fn noon(days: u64) -> Date {
    (t0() + Days::new(days)).and_hms_opt(12, 0, 0).unwrap().and_local_timezone(Local).unwrap().fixed_offset()
}

// ---------- доска ----------

/// Поле «HandTurn»: ход, названный рукой `ago` дней назад; `until` — через сколько дней вернуться (меньше нуля — день прошёл).
fn hand(ours: bool, ago: u64, until: Option<i64>) -> Value {
    let at = (t0() - Days::new(ago)).and_hms_opt(10, 5, 33).unwrap().and_local_timezone(Local).unwrap();
    let mut turn = json!({"Ours": ours, "At": at.to_rfc3339()});
    if let Some(days) = until {
        turn["Until"] = (t0() + chrono::Duration::days(days)).to_string().into();
    }
    json!({"HandTurn": turn})
}

/// Карточка, чей ход назван рукой: заходу о ней знать не нужно.
fn by_hand(n: i32, status: &'static str, ours: bool, ago: u64, until: Option<i64>) -> Ticket {
    Ticket { extra: hand(ours, ago, until), ..ticket(n, status, Vec::new()) }
}

fn mine(n: i32, status: &'static str, ago: u64) -> Ticket {
    by_hand(n, status, true, ago, None)
}

fn waits(n: i32, status: &'static str, ago: u64) -> Ticket {
    by_hand(n, status, false, ago, None)
}

/// Последним писал я, `ago` дней назад.
fn told(n: i32, status: &'static str, ago: u64) -> Ticket {
    ticket(n, status, vec![said(ME, ago, "Проверьте")])
}

fn asked(n: i32, status: &'static str, ago: u64) -> Ticket {
    ticket(n, status, vec![said(REQUESTER, ago, "Не печатает")])
}

/// Карточка, о которой ничего не известно: заход её не прочтёт (404).
const LOST: [i32; 2] = [909, 910];

/// Все виды разом; в своих колонках карточки лежат не в том порядке, в каком встанут по ходу. Заход уже был, вид ещё прежний.
#[track_caller]
fn kinds(name: &str, jobs: &Jobs, settings: Value) -> Env {
    let done = Ticket { extra: json!({"CompletedAt": noon(0).to_rfc3339()}), ..asked(911, "Done", 3) };
    let tickets = vec![
        asked(902, "Inbox", 3),
        told(904, "Inbox", 1),
        by_hand(908, "Inbox", false, 9, Some(-1)),
        asked(901, "InProgress", 12),
        Ticket { n: 903, ..nobodys(903) },
        silent(906, 12),
        ticket(909, "InProgress", Vec::new()),
        told(905, "Waiting", 12),
        by_hand(907, "Waiting", false, 9, Some(5)),
        ticket(910, "Waiting", Vec::new()),
        done,
    ];
    let e = board(name, jobs, tickets, settings);
    answer(&e, 906, &format!("Петрова {}", dated(6)));
    e.world.errors.lock().unwrap().extend(LOST.map(|n| (n, 404)));
    pass(&e);
    e
}

/// Так `kinds` стоит по ходу: пора вернуться, ваш ход, пишет третий, ничего не известно | ждём, ничего не известно, с датой | молчат.
const KINDS: Sides = [&[908, 901, 902, 903, 909], &[904, 910, 907], &[905, 906], &[911]];
/// И так — в прежнем виде.
const KINDS_FORMER: Sides = [&[902, 904, 908], &[901, 903, 906, 909], &[905, 907, 910], &[911]];

// ---------- руки ----------

fn press(e: &Env, text: impl Into<SharedString>) {
    look::key(e.app.window.window(), text, false);
    update();
}

/// Клавиша с зажатой другой.
fn press_with(e: &Env, held: Key, text: &str) {
    let w = e.app.window.window();
    w.dispatch_event(WindowEvent::KeyPressed { text: held.into() });
    look::key(w, text, false);
    w.dispatch_event(WindowEvent::KeyReleased { text: held.into() });
    update();
}

fn focus_board(e: &Env) {
    e.app.window.invoke_focus_board();
    update();
}

fn select(e: &Env, n: i32) {
    e.app.window.invoke_select(card_key(n).into());
    update();
}

#[track_caller]
fn click(e: &Env, name: &str, role: Role) {
    look::click(e.app.window.window(), &e.app.window, name, role);
    update();
}

fn switches(e: &Env) -> usize {
    look::find(&e.app.window, SWITCH, Role::Button).len()
}

/// Кнопка вида: нажата ли; её нет — None.
fn pressed(e: &Env, name: &str) -> Option<bool> {
    look::find(&e.app.window, name, Role::Button).pop().and_then(|b| b.accessible_checked())
}

/// Место в колонке: на шапке, на верхней и на нижней половине первой карточки, внизу под карточками.
#[derive(Clone, Copy, Debug)]
enum Spot {
    Head,
    Above,
    Below,
    Bottom,
}

const SPOTS: [Spot; 4] = [Spot::Head, Spot::Above, Spot::Below, Spot::Bottom];

#[track_caller]
fn spot(e: &Env, column: usize, spot: Spot) -> (f32, f32) {
    let list = look::place(&e.app.window, &titles(e)[column], Role::List);
    let x = list.centre().0;
    let named = |c: CardData| if c.has_number { format!("{} {}", c.number, c.title) } else { c.title.to_string() };
    let first = columns(e)[column].cards.row_data(0).map(|c| look::place(&e.app.window, &named(c), Role::ListItem));
    match (spot, first) {
        (Spot::Head, _) => (x, list.y + 10.0),
        (Spot::Above, Some(c)) => (x, c.y + c.h * 0.2),
        (Spot::Below, Some(c)) => (x, c.y + c.h * 0.8),
        _ => (x, list.bottom() - 20.0),
    }
}

#[track_caller]
fn drag(e: &Env, n: i32, column: usize, to: Spot) {
    let from = look::place(&e.app.window, &label(n), Role::ListItem).centre();
    look::drag(e.app.window.window(), from, spot(e, column, to));
    update();
}

/// Пауза панели перед чтением — не ноль: выбор карточки и открытие панели, как в программе, сливаются в одно чтение.
const READING: Duration = Duration::from_millis(20);

/// Открыть заявку: панель читает её сразу, и переписка с такими словами пришла.
#[track_caller]
fn read(e: &Env, n: i32, words: &str) {
    e.app.use_panel_pause(READING);
    select(e, n);
    e.wait(&format!("в панели переписка заявки {n}: «{words}»"), || {
        conversation_text(&e.app.window).contains(words)
    });
    e.app.use_panel_pause(Duration::from_secs(1_000_000));
}

#[track_caller]
fn landed(e: &Env) {
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    e.wait("присланное разобрано", || true);
}

// ---------- 10. вид: кнопка, клавиша, память ----------

fn the_button_and_the_key_switch_the_view(jobs: &Jobs) {
    let e = kinds("tv-switch", jobs, json!({}));
    let w = &e.app.window;
    let mut out = Vec::new();
    stands(&e, "проверка сама: прежний вид", KINDS_FORMER);
    same(&mut out, "до нажатия: включён, можно включить", (w.get_by_turn(), w.get_can_by_turn()), (false, true));
    let button = look::one(w, SWITCH, Role::Button);
    same(&mut out, "переключатель, не нажат", (button.accessible_checkable(), pressed(&e, SWITCH)), (Some(true), Some(false)));
    let (list, at, next) =
        (look::place(w, "Приоритет на доске", Role::Combobox), rect(&button), look::place(w, "Мой ход · 3", Role::Button));
    if !(at.x >= list.right() && at.x - list.right() <= 9.0 && at.right() <= next.x) {
        out.push(format!("кнопка — сразу за списком приоритетов: {list:?}, {at:?}, {next:?}"));
    }
    let mut both = |what: &str, switch: &dyn Fn()| {
        for want in [true, false] {
            switch();
            let got = (on(&e), pressed(&e, SWITCH), titles(&e));
            let wanted = (want, Some(want), if want { TITLES } else { FORMER }.map(String::from).to_vec());
            same(&mut out, format!("{what}, включить — {want}"), got, wanted);
            stand(&mut out, &e, format!("{what}, включить — {want}"), if want { KINDS } else { KINDS_FORMER });
            e.app.set_by_turn(want); // следующий шаг — от верного места
        }
    };
    focus_board(&e);
    both("кнопка мышью", &|| click(&e, SWITCH, Role::Button));
    both("клавиша сразу после кнопки: доска клавиш не теряет", &|| press(&e, "v"));
    both("чтец экрана", &|| {
        look::one(&e.app.window, SWITCH, Role::Button).invoke_accessible_default_action();
        update();
    });
    for key in V {
        both(&format!("клавиша «{key}»"), &|| press(&e, key));
    }
    none_of(out);
}

/// Буква остаётся буквой, сочетания и слои поверх доски вид не трогают.
fn the_key_is_only_for_the_board(jobs: &Jobs) {
    let e = kinds("tv-typing", jobs, json!({}));
    let w = &e.app.window;
    let mut out = Vec::new();
    let mut typed = |what: &str, act: &dyn Fn()| {
        act();
        if on(&e) {
            out.push(format!("{what}: вид переключился"));
            e.app.set_by_turn(false);
        }
    };
    typed("поиск по доске", &|| {
        click(&e, "Поиск по доске", Role::TextInput);
        V.iter().for_each(|key| press(&e, *key));
        assert_eq!(w.get_search_text(), V.concat().as_str(), "проверка сама: буквы — в поиске");
        press(&e, Key::Escape);
    });
    select(&e, 901);
    typed("название в панели", &|| {
        let (x, y) = look::input_with(w, "Заявка 901").centre();
        look::click_at(w.window(), x, y);
        press(&e, "м");
        assert!(w.get_title_text().contains('м'), "проверка сама: буква — в названии");
    });
    typed("поле заметки", &|| {
        let (x, y) = look::input_asking(w, "Заметка себе и агенту: слова, Ctrl+V — скриншот или файл").centre();
        look::click_at(w.window(), x, y);
        press(&e, "v");
        assert_eq!(w.get_note_text(), "v", "проверка сама: буква — в заметке");
    });
    w.set_note_text("".into());
    w.set_panel_open(false);
    focus_board(&e);
    for (name, held) in [("Ctrl", Key::Control), ("Alt", Key::Alt), ("Win", Key::Meta)] {
        for key in V {
            typed(&format!("{name}+«{key}»"), &|| press_with(&e, held, key));
        }
    }
    typed("под вопросом", &|| {
        select(&e, 901);
        w.invoke_delete_card();
        assert!(w.get_dialog_open(), "проверка сама: вопрос открыт");
        V.iter().for_each(|key| press(&e, *key));
        w.invoke_dialog_close();
    });
    typed("под быстрым поиском", &|| {
        w.invoke_open_palette();
        update();
        V.iter().for_each(|key| press(&e, *key));
        assert!(w.get_palette_open(), "проверка сама: быстрый поиск открыт");
        w.set_palette_open(false);
        update();
    });
    focus_board(&e);
    press(&e, "v");
    same(&mut out, "а на доске та же клавиша включает", on(&e), true);
    none_of(out);
}

/// Выбор — в `settings.json` сразу, прочее в нём и доска целы, сервер ни при чём; запуск начинает с него.
fn the_choice_is_written_at_once_and_remembered(jobs: &Jobs) {
    let mut e = kinds("tv-memory", jobs, json!({"FieldOfTheFuture": 42}));
    apply(&e, |_| {}); // файл — уже такой, каким его пишет программа
    let (settings, tickets, asked) = (e.settings(), text(&e, "tickets.json"), e.paths());
    let mut out = Vec::new();
    e.app.set_by_turn(true);
    let mut want = settings.clone();
    want["BoardByTurn"] = true.into();
    same(&mut out, "включили: settings.json", e.settings(), want);
    same(&mut out, "доску записывать незачем", e.app.dirty(), false);
    e.app.save_now();
    same(&mut out, "tickets.json цел", text(&e, "tickets.json"), tickets.clone());
    e.fence();
    same(&mut out, "запросов не прибавилось", e.paths(), asked);
    reopen(&mut e, true);
    same(&mut out, "запустили заново", (on(&e), titles(&e)), (true, TITLES.map(String::from).to_vec()));
    e.app.set_by_turn(false);
    same(&mut out, "выключили: settings.json прежний", e.settings(), settings);
    reopen(&mut e, true);
    same(&mut out, "запустили заново после", (on(&e), titles(&e)), (false, FORMER.map(String::from).to_vec()));
    none_of(out);
}

fn the_settings_window_does_not_turn_the_view_back(jobs: &Jobs) {
    let mut out = Vec::new();
    for want in [true, false] {
        let e = board("tv-settings", jobs, vec![mine(901, "Inbox", 2)], json!({"BoardByTurn": !want}));
        same(&mut out, "проверка сама: вид до того", on(&e), !want);
        e.app.window.invoke_open_settings();
        e.app.set_by_turn(want);
        e.app.settings.set_wip_limit("8".into());
        e.app.settings.invoke_edited();
        e.app.settings.invoke_save();
        same(&mut out, "проверка сама: настройки сохранены", e.settings()["WipLimit"].clone(), json!(8));
        same(&mut out, format!("переключили на {want}, пока открыты настройки"), on(&e), want);
        same(&mut out, "и в файле", e.settings()["BoardByTurn"] == json!(true), want);
    }
    none_of(out);
}

fn a_read_only_board_switches_only_in_memory(jobs: &Jobs) {
    let mut e = board("tv-readonly", jobs, vec![mine(901, "InProgress", 2), waits(902, "Inbox", 2)], json!({}));
    let files = (text(&e, "settings.json"), text(&e, "tickets.json"));
    reopen(&mut e, false);
    let mut out = Vec::new();
    click(&e, SWITCH, Role::Button);
    same(&mut out, "кнопка", on(&e), true);
    stand(&mut out, &e, "вид", [&[901], &[902], &[], &[]]);
    focus_board(&e);
    press(&e, "v");
    same(&mut out, "клавиша", on(&e), false);
    press(&e, "v");
    // и в этом виде карточку не унести
    drag(&e, 901, WAITING, Spot::Bottom);
    drag(&e, 902, DONE, Spot::Head);
    select(&e, 901);
    focus_board(&e);
    press(&e, Key::RightArrow);
    stand(&mut out, &e, "тащили и нажимали →", [&[901], &[902], &[], &[]]);
    same(&mut out, "записывать нечего", e.app.dirty(), false);
    e.app.save_now();
    same(&mut out, "файлы целы", (text(&e, "settings.json"), text(&e, "tickets.json")), files);
    reopen(&mut e, false);
    same(&mut out, "запустили заново — вид прежний", on(&e), false);
    none_of(out);
}

/// Свой режим: ни кнопки, ни клавиши, доска прежняя; включили Интрасервис — вид, каким его оставили.
fn the_own_mode_has_only_the_former_view(jobs: &Jobs) {
    let mut e = kinds("tv-own", jobs, json!({"BoardByTurn": true}));
    let mut out = Vec::new();
    stand(&mut out, &e, "вид с запуска", KINDS);
    let own = |out: &mut Vec<String>, e: &Env, what: &str| {
        let w = &e.app.window;
        same(out, format!("{what}: включён, можно, кнопок"), (on(e), w.get_can_by_turn(), switches(e)), (false, false, 0));
        same(out, format!("{what}: названия"), titles(e), FORMER.map(String::from).to_vec());
        stand(out, e, what, KINDS_FORMER);
        focus_board(e);
        V.iter().for_each(|key| press(e, *key));
        press(e, "v"); // нечётное число нажатий
        same(out, format!("{what}, нажали V"), (on(e), titles(e)), (false, FORMER.map(String::from).to_vec()));
        same(out, format!("{what}: выбор помнится"), e.settings()["BoardByTurn"].clone(), json!(true));
        // ход рукой назван и здесь — отметка на карточке есть, а кнопок отбора в своём режиме нет
        let shown = ["Мой ход", "Молчат"].map(|name| toggles(e, name).len());
        same(out, format!("{what}: кнопки «Мой ход», «Молчат»"), (shown, w.get_mine_count(), w.get_silent_count()), ([0, 0], 0, 0));
    };
    apply(&e, |s| s.use_intraservice = false);
    update();
    own(&mut out, &e, "выключили");
    apply(&e, |s| s.use_intraservice = true);
    update();
    same(&mut out, "включили", (on(&e), e.app.window.get_can_by_turn(), switches(&e)), (true, true, 1));
    // что знали о заявках, забыто: стоят по карточке и по названному рукой
    stand(&mut out, &e, "включили, захода ещё не было", [&[908, 902, 904, 901, 903, 906, 909], &[905, 910, 907], &[], &[911]]);
    pass(&e);
    stand(&mut out, &e, "включили, новый заход", KINDS);
    apply(&e, |s| s.use_intraservice = false);
    reopen(&mut e, true);
    own(&mut out, &e, "запустили в своём режиме");
    none_of(out);
}

// ---------- 11. колонки, числа, подписи, пусто ----------

fn the_columns_of_the_view(jobs: &Jobs) {
    let e = kinds("tv-columns", jobs, json!({"ColumnTitles": ["Стол", "", "", "Сдано"]}));
    let former = (titles(&e), hints(&e), marks(&e));
    assert_eq!(former.0, ["Стол", "В работе", "Ждёт ответа", "Сдано"], "проверка сама: свои названия");
    select(&e, 905);
    view(&e);
    let mut out = Vec::new();
    chosen(&mut out, &e, "включили вид", 905);
    same(&mut out, "названия — свои у вида", titles(&e), TITLES.map(String::from).to_vec());
    stand(&mut out, &e, "порядок", KINDS);
    same(&mut out, "числа", columns(&e).iter().map(|c| c.count).collect(), vec![5, 3, 2, 1]);
    let usual = ["посмотреть: 1", "с датой: 1", "от 5 д", former.1[3].as_str()].map(String::from).to_vec();
    same(&mut out, "подписи", hints(&e), usual.clone());
    let day = |d: i64| (t0() + chrono::Duration::days(d)).format("%d.%m").to_string();
    let want = [
        (901, "ваш ход".to_string(), "ход".to_string(), 1),
        (902, "ваш ход".into(), "ход".into(), 1),
        (903, "пишет: Кузнецова О.".into(), "пишет".into(), 4),
        (904, String::new(), String::new(), 0),
        (905, format!("молчат {} д", days(12)), format!("{} д", days(12)), 3),
        (906, format!("ждём {} д: Петрова", days(6)), format!("{} д", days(6)), 3),
        (907, format!("ждём до {}", day(5)), format!("до {}", day(5)), 2),
        (908, "пора вернуться".into(), "ход".into(), 1),
        (909, String::new(), String::new(), 0),
        (910, String::new(), String::new(), 0),
        (911, String::new(), String::new(), 0),
    ];
    same(&mut out, "отметки", marks(&e), want.to_vec());
    same(&mut out, "в обоих видах они одни", former.2, want.to_vec());
    apply(&e, |s| s.silent_days = 4);
    same(&mut out, "порог 4", hints(&e)[2].clone(), "от 4 д".into());
    e.app.window.invoke_filter_text("901".into());
    // подпись — о том, что в колонке видно
    same(&mut out, "поиск спрятал их", hints(&e)[..2].to_vec(), vec![String::new(); 2]);
    e.app.window.invoke_filter_text("".into());
    e.app.set_by_turn(false);
    same(&mut out, "вернулись: названия и подписи", (titles(&e), hints(&e)), (former.0, former.1));
    stand(&mut out, &e, "вернулись", KINDS_FORMER);
    none_of(out);
}

/// Карточка осталась на месте, а отметка на ней другая: подпись колонки — о новой.
fn the_hint_follows_a_mark_that_moved_nothing(jobs: &Jobs) {
    let e = board("tv-hint", jobs, vec![asked(901, "Inbox", 2)], json!({"BoardByTurn": true}));
    pass(&e);
    let mut out = Vec::new();
    same(&mut out, "ждёт заявитель", (hints(&e)[0].clone(), mark(&e, 901).0), (String::new(), "ваш ход".to_string()));
    talk(&e, 901, &[said(REQUESTER, 2, "Не печатает"), said(COLLEAGUE, 0, "И у меня")]);
    pass(&e);
    same(&mut out, "написал третий", (hints(&e)[0].clone(), mark(&e, 901).0), ("посмотреть: 1".to_string(), "пишет: Кузнецова О.".into()));
    stand(&mut out, &e, "место то же", [&[901], &[], &[], &[]]);
    none_of(out);
}

/// Пробел держат — вид сменился один раз; а от кнопки остался значок — что она делает, говорит подсказка под мышью.
fn the_button_held_and_the_button_without_words(jobs: &Jobs) {
    let e = kinds("tv-held", jobs, json!({}));
    let w = &e.app.window;
    let mut out = Vec::new();
    click(&e, "Поиск по доске", Role::TextInput);
    (0..2).for_each(|_| press(&e, Key::Tab));
    w.window().dispatch_event(WindowEvent::KeyPressed { text: " ".into() });
    (0..5).for_each(|_| w.window().dispatch_event(WindowEvent::KeyPressRepeated { text: " ".into() }));
    w.window().dispatch_event(WindowEvent::KeyReleased { text: " ".into() });
    update();
    same(&mut out, "держали пробел", on(&e), true);
    let hinted = |width: u32| {
        size(w.window(), width, 720);
        let (x, y) = look::place(w, SWITCH, Role::Button).centre();
        look::move_to(w.window(), x, y);
        pass_time(2_000);
        look::texts_with(w, SWITCH).len() - 1 // само имя кнопки
    };
    same(&mut out, "со словами подсказки нет", hinted(1280), 0);
    same(&mut out, "без слов — есть", hinted(960), 1);
    none_of(out);
}

/// Дни в углу карточки и красная рамка — о ходе, а не о колонке прежнего вида: там карточка могла простоять месяц. Краснеет только «Мой ход».
fn the_days_on_a_card_are_of_the_turn(jobs: &Jobs) {
    let e = kinds("tv-days", jobs, json!({"OverdueDays": 4}));
    let ages = |e: &Env| -> Vec<(i32, String, i32)> {
        let mut all: Vec<_> = columns(e)
            .iter()
            .flat_map(|c| {
                c.cards
                    .iter()
                    .map(|c| (c.number.trim_start_matches('#').parse().unwrap(), c.age.to_string(), c.age_state))
                    .collect::<Vec<_>>()
            })
            .collect();
        all.sort();
        all
    };
    let former = ages(&e);
    assert!(former.iter().all(|(_, age, state)| age == "сегодня" && *state == 0), "проверка сама: в колонках — с сегодня: {former:?}");
    view(&e);
    let mut out = Vec::new();
    let d = |n: i64| format!("{} д", days(n));
    let mut want = vec![
        (901, d(12), 2),         // ждут от нас двенадцать дней
        (902, d(3), 1),          // завтра будет четыре
        (903, d(12), 2),         // третий написал тогда же, и никто не посмотрел
        (904, d(1), 0),          // последнее слово моё
        (905, String::new(), 0), // «молчат 12 д» уже сказано
        (906, String::new(), 0), // и «ждём 6 д»
        (907, String::new(), 0), // день назван — до него дней не считают
        (908, d(1), 0),          // вернуться надо было вчера
        (909, String::new(), 0), // ничего не известно
        (910, String::new(), 0),
        (911, "сегодня".into(), 0), // «Готово» — как в прежнем виде
    ];
    same(&mut out, "по ходу", ages(&e), want.clone());
    apply(&e, |s| s.silent_days = 30);
    (want[4].1, want[5].1) = (d(12), d(6));
    same(&mut out, "ждём и двенадцать дней — не красные: просрочили не мы", ages(&e), want);
    e.app.set_by_turn(false);
    same(&mut out, "прежний вид", ages(&e), former);
    none_of(out);
}

/// Подпись «Готово» — по-прежнему переключатель старых.
fn the_done_hint_still_shows_the_old_ones(jobs: &Jobs) {
    let old =
        |n, ago: u64| Ticket { extra: json!({"CompletedAt": (noon(0) - Days::new(ago)).to_rfc3339()}), ..ticket(n, "Done", Vec::new()) };
    let e = board("tv-old", jobs, vec![mine(901, "Inbox", 2), old(902, 0), old(903, 60)], json!({}));
    let hidden = hints(&e)[3].clone();
    view(&e);
    let mut out = Vec::new();
    stand(&mut out, &e, "старая спрятана", [&[901], &[], &[], &[902]]);
    same(&mut out, "подпись", hints(&e)[3].clone(), hidden.clone());
    click(&e, &hidden, Role::Button);
    stand(&mut out, &e, "нажали", [&[901], &[], &[], &[902, 903]]);
    same(&mut out, "подпись после", hints(&e)[3].clone(), "видны все".into());
    click(&e, "видны все", Role::Button);
    stand(&mut out, &e, "ещё раз", [&[901], &[], &[], &[902]]);
    none_of(out);
}

/// Лимит — правило колонки «В работе»: по ходу о нём не сказано ни слова, а значок в трее считает, как считал.
fn there_is_no_overload_in_the_view(jobs: &Jobs) {
    let tickets = vec![mine(901, "InProgress", 2), mine(902, "InProgress", 2), waits(903, "InProgress", 2), mine(904, "Inbox", 2)];
    let e = board("tv-limit", jobs, tickets, json!({"WipLimit": 1}));
    let overloads = || (columns(&e).iter().map(|c| c.overloaded).collect::<Vec<_>>(), look::named(&e.app.window, "перегруз").len());
    let tray = (e.app.tray_badge(), e.app.tray_tip());
    assert!(overloads().0[1] && overloads().1 > 0 && tray.0.overloaded, "проверка сама: «В работе» перегружена");
    view(&e);
    let mut out = Vec::new();
    same(&mut out, "перегруз", overloads(), (vec![false; 4], 0));
    same(&mut out, "лимит в подписях", look::texts_starting(&e.app.window, "лимит"), vec![]);
    same(&mut out, "трей", (e.app.tray_badge(), e.app.tray_tip()), tray);
    none_of(out);
}

fn an_empty_my_turn_says_everybody_is_waited_for(jobs: &Jobs) {
    let e = board("tv-empty", jobs, vec![waits(901, "InProgress", 2), waits(902, "Waiting", 1)], json!({}));
    // сколько раз на экране: «ходов нет», «входящих нет», «новая заявка»
    let said = |e: &Env| [NO_TURNS, NO_INBOX, "Новая заявка:"].map(|text| look::named(&e.app.window, text).len());
    let mut out = Vec::new();
    same(&mut out, "прежний вид", said(&e), [0, 1, 1]);
    view(&e);
    same(&mut out, "моих ходов нет", said(&e), [1, 0, 0]);
    select(&e, 901);
    focus_board(&e);
    press(&e, Key::LeftArrow);
    stand(&mut out, &e, "проверка сама: ←", [&[901], &[902], &[], &[]]);
    same(&mut out, "мой ход есть, хоть «Входящие» и пусты", said(&e), [0, 0, 0]);
    // поиск спрятал — это не «ходов нет»
    e.app.window.invoke_filter_text("902".into());
    update();
    same(&mut out, "мой ход спрятан поиском", said(&e), [0, 0, 0]);
    e.app.window.invoke_filter_text("".into());
    press(&e, Key::RightArrow);
    same(&mut out, "снова ни одного", said(&e), [1, 0, 0]);
    let e = board("tv-empty-done", jobs, vec![ticket(901, "Done", Vec::new())], json!({"BoardByTurn": true}));
    same(&mut out, "всё сделано — ждать некого", said(&e), [0, 0, 0]);
    let e = board("tv-empty-all", jobs, Vec::new(), json!({"BoardByTurn": true}));
    same(&mut out, "доска пуста", (said(&e), look::named(&e.app.window, "Заявок пока нет").len()), ([0, 0, 0], 1));
    none_of(out);
}

/// «Мой ход · N» и «Молчат · N» — прежнему виду: в новом то же говорят колонки. Считают они «ваш ход» и «пора вернуться», но не «пишет».
fn the_two_filter_buttons_belong_to_the_former_view(jobs: &Jobs) {
    let e = kinds("tv-buttons", jobs, json!({}));
    let w = &e.app.window;
    let shown = || (toggles(&e, "Мой ход"), toggles(&e, "Молчат"));
    let both = || (vec!["Мой ход · 3".to_string()], vec!["Молчат · 2".to_string()]);
    let mut out = Vec::new();
    same(&mut out, "прежний вид", shown(), both());
    let picks: [(&str, Sides); 2] = [("Мой ход · 3", [&[902, 908], &[901], &[], &[]]), ("Молчат · 2", [&[], &[906], &[905], &[]])];
    for (name, picked) in picks {
        click(&e, name, Role::Button);
        stand(&mut out, &e, format!("нажали «{name}»"), picked);
        e.app.set_by_turn(true);
        update();
        same(&mut out, format!("«{name}» нажата, включили вид: кнопки"), shown(), (vec![], vec![]));
        same(&mut out, "отпущены", (w.get_mine_only(), w.get_silent_only()), (false, false));
        stand(&mut out, &e, "вся доска", KINDS);
        e.app.set_by_turn(false);
        update();
        same(&mut out, "вернулись: кнопки", shown(), both());
        same(&mut out, format!("«{name}» не нажата"), pressed(&e, name), Some(false));
        stand(&mut out, &e, "вернулись", KINDS_FORMER);
    }
    // кнопка в фокусе уходит вместе с ним: клавиши снова слышит доска
    click(&e, "Поиск по доске", Role::TextInput);
    (0..3).for_each(|_| press(&e, Key::Tab));
    press(&e, " ");
    assert!(w.get_mine_only(), "проверка сама: Tab из поиска дошёл до «Мой ход», пробел её нажал");
    press(&e, "v");
    same(&mut out, "клавиша с фокусом на кнопке", (on(&e), shown()), (true, (vec![], vec![])));
    press(&e, Key::DownArrow);
    same(&mut out, "стрелка выбирает первую", w.get_selected_key().to_string(), card_key(908));
    none_of(out);
}

// ---------- 12. перенос: мышь и ←/→ ----------

/// Все ходы названы рукой — заход не нужен. Колонка (`Status`) у соседей разная: виду она ни при чём.
fn hands(name: &str, jobs: &Jobs) -> Env {
    let tickets = vec![
        mine(901, "Inbox", 5),
        mine(902, "InProgress", 4),
        mine(903, "Waiting", 3),
        waits(911, "Waiting", 3),
        waits(912, "Inbox", 2),
        waits(913, "InProgress", 1),
        waits(921, "InProgress", 20),
        waits(922, "Waiting", 19),
        waits(923, "Inbox", 18),
        waits(924, "InProgress", 17),
        ticket(931, "Done", Vec::new()),
        ticket(932, "Done", Vec::new()),
        ticket(933, "Done", Vec::new()),
    ];
    let e = board(name, jobs, tickets, json!({"BoardByTurn": true}));
    size(e.app.window.window(), 1280, 1500);
    rewrite(&e, 901);
    stands(&e, "проверка сама: доска по ходу", HANDS);
    e
}

const HANDS: Sides = [&[901, 902, 903], &[911, 912, 913], &[921, 922, 923, 924], &[931, 932, 933]];

/// Чем стала карточка: колонка доски, чей ход назван (None — ничей) и отметка.
type Became = (&'static str, Option<bool>, &'static str);

/// Один перенос рукой: что вышло на доске и в файле; остальные карточки не изменились.
fn moved(out: &mut Vec<String>, e: &Env, what: &str, n: i32, act: impl FnOnce(), want: Sides, became: Became) {
    let others = |e: &Env| -> Vec<Value> {
        e.app.save_now();
        let mut all: Vec<Value> = serde_json::from_str(&text(e, "tickets.json")).unwrap();
        all.retain(|t| t["IntraserviceId"] != n);
        all.sort_by_key(|t| t["IntraserviceId"].as_i64());
        all
    };
    let (was, before, start) = (saved(e, n), others(e), ticketboard::clock::now());
    act();
    stand(out, e, what, want);
    if !e.app.dirty() {
        out.push(format!("{what}: правка — её надо записать"));
    }
    let now = saved(e, n);
    let (status, ours, words) = became;
    let turn = &now["HandTurn"];
    same(out, format!("{what}: колонка и чей ход"), (now["Status"].as_str(), turn["Ours"].as_bool()), (Some(status), ours));
    same(out, format!("{what}: отметка"), mark(e, n).0, words.to_string());
    if ours.is_some() {
        let at = turn["At"].as_str().and_then(|at| DateTime::parse_from_rfc3339(at).ok());
        if !at.is_some_and(|at| at >= start - chrono::Duration::milliseconds(1) && at <= ticketboard::clock::now()) {
            out.push(format!("{what}: назван не сейчас — {turn}"));
        }
        same(out, format!("{what}: без даты"), turn.get("Until").cloned(), None);
    }
    if was["Status"] == now["Status"] {
        same(out, format!("{what}: с какого дня в колонке"), now["StatusChangedAt"].clone(), was["StatusChangedAt"].clone());
    }
    if others(e) != before {
        out.push(format!("{what}: изменилась и другая карточка"));
    }
}

/// Куда бы в колонке ни положили, порядок — программы: названный сейчас ждёт меньше всех, сделанный сейчас — первый в «Готово».
fn dragging_names_the_turn_finishes_or_reopens(jobs: &Jobs) {
    let e = hands("tv-drag", jobs);
    let mut out = Vec::new();
    let steps: [(i32, usize, Spot, Sides, Became); 9] = [
        (
            901,
            WAITING,
            Spot::Above,
            [&[902, 903], &[911, 912, 913, 901], &[921, 922, 923, 924], &[931, 932, 933]],
            ("Inbox", Some(false), "ждём"),
        ),
        (
            911,
            MINE,
            Spot::Head,
            [&[902, 903, 911], &[912, 913, 901], &[921, 922, 923, 924], &[931, 932, 933]],
            ("Waiting", Some(true), "ваш ход"),
        ),
        (
            921,
            MINE,
            Spot::Below,
            [&[902, 903, 911, 921], &[912, 913, 901], &[922, 923, 924], &[931, 932, 933]],
            ("InProgress", Some(true), "ваш ход"),
        ),
        (
            922,
            WAITING,
            Spot::Head,
            [&[902, 903, 911, 921], &[912, 913, 901, 922], &[923, 924], &[931, 932, 933]],
            ("Waiting", Some(false), "ждём"),
        ),
        (902, DONE, Spot::Above, [&[903, 911, 921], &[912, 913, 901, 922], &[923, 924], &[902, 931, 932, 933]], ("Done", None, "")),
        (912, DONE, Spot::Below, [&[903, 911, 921], &[913, 901, 922], &[923, 924], &[912, 902, 931, 932, 933]], ("Done", None, "")),
        (923, DONE, Spot::Bottom, [&[903, 911, 921], &[913, 901, 922], &[924], &[923, 912, 902, 931, 932, 933]], ("Done", None, "")),
        (
            931,
            MINE,
            Spot::Above,
            [&[903, 911, 921, 931], &[913, 901, 922], &[924], &[923, 912, 902, 932, 933]],
            ("InProgress", Some(true), "ваш ход"),
        ),
        (
            932,
            WAITING,
            Spot::Bottom,
            [&[903, 911, 921, 931], &[913, 901, 922, 932], &[924], &[923, 912, 902, 933]],
            ("Waiting", Some(false), "ждём"),
        ),
    ];
    for (n, to, spot, want, became) in steps {
        let what = format!("#{n} мышью в «{}» ({spot:?})", TITLES[to]);
        moved(&mut out, &e, &what, n, || drag(&e, n, to, spot), want, became);
    }
    none_of(out);
}

/// «Молчат» — это дни, рукой не назначают; положить туда же — ничего не сказать. Не меняется ничего: ни доска, ни файл, ни экран.
fn a_refused_drop_changes_nothing(jobs: &Jobs) {
    let e = hands("tv-refused", jobs);
    e.app.save_now();
    let before = text(&e, "tickets.json");
    let ears = Ears::of(&e.app.window);
    let mut out = Vec::new();
    let into_silent = [901, 913, 924, 933].map(|n| (n, SILENT));
    let into_own = [(903, MINE), (901, MINE), (913, WAITING), (933, DONE), (931, DONE)];
    for (n, to) in into_silent.into_iter().chain(into_own) {
        for spot in SPOTS {
            drag(&e, n, to, spot);
            let what = format!("#{n} в «{}» ({spot:?})", TITLES[to]);
            stand(&mut out, &e, &what, HANDS);
            same(&mut out, format!("{what}: записывать нечего"), e.app.dirty(), false);
            same(&mut out, format!("{what}: перерисовано"), ears.take(), vec![]);
        }
    }
    e.app.save_now();
    same(&mut out, "файл цел", text(&e, "tickets.json") == before, true);
    none_of(out);
}

fn arrows_step_over_the_silent_column(jobs: &Jobs) {
    let e = hands("tv-arrows", jobs);
    let mut out = Vec::new();
    let steps: [(i32, Key, Sides, Became); 6] = [
        (
            901,
            Key::RightArrow,
            [&[902, 903], &[911, 912, 913, 901], &[921, 922, 923, 924], &[931, 932, 933]],
            ("Inbox", Some(false), "ждём"),
        ),
        (912, Key::RightArrow, [&[902, 903], &[911, 913, 901], &[921, 922, 923, 924], &[912, 931, 932, 933]], ("Done", None, "")),
        (921, Key::RightArrow, [&[902, 903], &[911, 913, 901], &[922, 923, 924], &[921, 912, 931, 932, 933]], ("Done", None, "")),
        (
            911,
            Key::LeftArrow,
            [&[902, 903, 911], &[913, 901], &[922, 923, 924], &[921, 912, 931, 932, 933]],
            ("Waiting", Some(true), "ваш ход"),
        ),
        (
            922,
            Key::LeftArrow,
            [&[902, 903, 911, 922], &[913, 901], &[923, 924], &[921, 912, 931, 932, 933]],
            ("Waiting", Some(true), "ваш ход"),
        ),
        (
            932,
            Key::LeftArrow,
            [&[902, 903, 911, 922], &[913, 901, 932], &[923, 924], &[921, 912, 931, 933]],
            ("Waiting", Some(false), "ждём"),
        ),
    ];
    for (n, key, want, became) in steps {
        let what = format!("#{n} {}", if key == Key::RightArrow { "→" } else { "←" });
        select(&e, n);
        focus_board(&e);
        moved(&mut out, &e, &what, n, || press(&e, key), want, became);
        chosen(&mut out, &e, &what, n);
    }
    // дальше некуда
    let before = text(&e, "tickets.json");
    for (n, key) in [(902, Key::LeftArrow), (931, Key::RightArrow)] {
        select(&e, n);
        focus_board(&e);
        press(&e, key);
        stand(&mut out, &e, format!("#{n}: у края"), [&[902, 903, 911, 922], &[913, 901, 932], &[923, 924], &[921, 912, 931, 933]]);
        same(&mut out, format!("#{n}: у края записывать нечего"), e.app.dirty(), false);
    }
    e.app.save_now();
    same(&mut out, "у края файл цел", text(&e, "tickets.json") == before, true);
    none_of(out);
}

/// Отложенная до дня: рукой назван новый ход — день снят.
fn a_named_turn_takes_the_day_off(jobs: &Jobs) {
    let e = board(
        "tv-day",
        jobs,
        vec![by_hand(901, "Inbox", false, 3, Some(5)), by_hand(902, "Inbox", false, 3, Some(-1))],
        json!({"BoardByTurn": true}),
    );
    rewrite(&e, 901);
    let mut out = Vec::new();
    stand(&mut out, &e, "проверка сама", [&[902], &[901], &[], &[]]);
    moved(
        &mut out,
        &e,
        "день настал, а ещё ждём",
        902,
        || drag(&e, 902, WAITING, Spot::Bottom),
        [&[], &[902, 901], &[], &[]],
        ("Inbox", Some(false), "ждём"),
    );
    moved(
        &mut out,
        &e,
        "день впереди, а ход мой",
        901,
        || drag(&e, 901, MINE, Spot::Bottom),
        [&[901], &[902], &[], &[]],
        ("Inbox", Some(true), "ваш ход"),
    );
    none_of(out);
}

/// Перенос по ходу колонок не трогает: прежний вид — тот же, и порядок в нём свой.
fn the_former_view_does_not_notice_named_turns(jobs: &Jobs) {
    let e = kinds("tv-former", jobs, json!({}));
    view(&e);
    let mut out = Vec::new();
    drag(&e, 901, WAITING, Spot::Above);
    drag(&e, 905, MINE, Spot::Bottom);
    select(&e, 906);
    focus_board(&e);
    press(&e, Key::LeftArrow);
    stand(&mut out, &e, "назвали три хода", [&[908, 902, 905, 906, 903, 909], &[904, 901, 910, 907], &[], &[911]]);
    press(&e, "v");
    stand(&mut out, &e, "прежний вид", KINDS_FORMER);
    same(&mut out, "отметки — новые", [901, 905, 906].map(|n| mark(&e, n).0), ["ждём", "ваш ход", "ваш ход"].map(String::from));
    // и перенос в нём — прежний: колонка, а не ход
    select(&e, 902);
    focus_board(&e);
    press(&e, Key::RightArrow);
    stand(&mut out, &e, "→ в прежнем виде", [&[904, 908], &[902, 901, 903, 906, 909], &[905, 907, 910], &[911]]);
    same(&mut out, "ход рукой не назван", saved(&e, 902).get("HandTurn").cloned(), None);
    none_of(out);
}

/// Началось ли что-то за это время: идёт — видно сразу, успело кончиться — видно по запросам.
fn begins(e: &Env, ms: u64) -> bool {
    e.fence();
    let before = e.paths().len();
    pass_time(ms);
    let running = e.app.auto_export_running() || e.app.auto_sync_running();
    e.fence();
    running || e.paths().len() > before
}

/// Пять секунд после последней правки — как у заметок.
const PAUSE: u64 = 5_000;

/// Названный ход — правка: пишется, как всякая, и у заявки с номером начинает заход: `OPEN.md` скажет то же, что доска.
fn a_named_turn_reaches_open_md(jobs: &Jobs) {
    let own = Ticket { extra: json!({"IntraserviceId": null}), ..ticket(903, "InProgress", Vec::new()) };
    let e = board("tv-pass", jobs, vec![asked(901, "InProgress", 3), ticket(902, "Done", Vec::new()), own], json!({"BoardByTurn": true}));
    pass(&e);
    let open = || fs::read_to_string(e.base.join("OPEN.md")).unwrap_or_default();
    let mut out = Vec::new();
    let mut named = |what: &str, act: &dyn Fn(), begun: bool, line: &str| {
        act();
        if begins(&e, 0) {
            out.push(format!("{what}: заход — не сразу"));
        }
        if begins(&e, PAUSE) != begun {
            out.push(format!("{what}: заход {}", if begun { "не начался" } else { "начался" }));
        }
        landed(&e);
        if !open().contains(line) {
            out.push(format!("{what}: в OPEN.md нет «{line}»:\n{}", open()));
        }
    };
    named("мышью", &|| drag(&e, 901, WAITING, Spot::Bottom), true, "ждём — отмечено на карточке");
    let key = |n: i32, key: Key| {
        select(&e, n);
        focus_board(&e);
        press(&e, key);
    };
    named("клавишей", &|| key(901, Key::LeftArrow), true, "ход за нами — отмечено на карточке");
    named("вернули из «Готово»", &|| key(902, Key::LeftArrow), true, "ждём — отмечено на карточке");
    // у карточки без номера файла в базе нет
    let title = "Заявка 903";
    let own = |act: &dyn Fn()| {
        e.app.window.invoke_select(card_key(903).into());
        focus_board(&e);
        act();
    };
    named("без номера", &|| own(&|| press(&e, Key::RightArrow)), false, "");
    e.app.save_now();
    let file = text(&e, "tickets.json");
    let cards: Vec<Value> = serde_json::from_str(&file).unwrap();
    let own = cards.iter().find(|t| t["Title"] == title).unwrap();
    same(&mut out, "без номера: ход назван и записан", own["HandTurn"]["Ours"].clone(), json!(false));
    // открытые в базу не идут — и заходу не с чего
    e.app.window.invoke_select("".into());
    apply(&e, |s| (s.knowledge_open_tickets, s.auto_export_closed) = (false, true));
    key(901, Key::RightArrow);
    same(&mut out, "открытые не выгружаются: заход", begins(&e, PAUSE), false);
    none_of(out);
}

/// Записывается через ту же паузу, что всякая правка.
fn a_named_turn_is_saved_by_itself(jobs: &Jobs) {
    let mut e = board("tv-saved", jobs, vec![mine(901, "Inbox", 3)], json!({"BoardByTurn": true}));
    drag(&e, 901, WAITING, Spot::Bottom);
    pass_time(700);
    let mut out = Vec::new();
    same(&mut out, "записано", e.app.dirty(), false);
    let card: Value = serde_json::from_str::<Vec<Value>>(&text(&e, "tickets.json")).unwrap().remove(0);
    same(&mut out, "ход в файле", card["HandTurn"]["Ours"].clone(), json!(false));
    reopen(&mut e, true);
    stand(&mut out, &e, "запустили заново", [&[], &[901], &[], &[]]);
    none_of(out);
}

/// Унести карточку мышью в колонку вида (доска `reply_kit`).
#[track_caller]
fn drag_there(e: &reply::Env, name: &str, column: usize) {
    let from = look::place(e.w(), name, Role::ListItem).centre();
    let to = look::place(e.w(), TITLES[column], Role::List);
    look::drag(e.w().window(), from, (to.centre().0, to.y + 120.0));
    e.turn();
}

/// «Готово» и возврат из него — перенос рукой, как всегда: форма предлагает тот же шаг. Названный ход в Интрасервис не ведёт вовсе.
fn only_finishing_and_reopening_offer_a_status(jobs: &Jobs) {
    let status = |id: i32, name: &str| json!({"Id": id, "Name": name});
    // статус назначен каждой колонке: любой перенос по колонкам что-то предложил бы
    let map = json!({"Inbox": status(reply::OPENED, "Открыта"), "InProgress": status(reply::CANCELLED, "Отменена"),
        "Waiting": status(reply::WAITS, reply::WAITS_NAME), "Done": status(reply::DONE, "Выполнена")});
    let e = reply::boot("view-offer", jobs, json!({"AllowStatusWrite": true, "StatusOnMove": map, "BoardByTurn": true}));
    let name = "#702180 Принтер";
    let key = |key: Key| {
        e.select(A);
        e.w().invoke_focus_board();
        look::key(e.w().window(), key, false);
        e.turn();
    };
    let quiet = |what: &str, column: i32, act: &dyn Fn()| {
        let before = e.paths();
        act();
        assert_eq!(e.column(A), column, "{what}: где карточка{}", e.dump());
        assert!(!e.is_open(), "{what}: форма не открывается{}", e.dump());
        e.puts(0, what);
        assert_eq!(e.paths(), before, "{what}: запросов нет");
    };
    let offers = |what: &str, column: i32, wanted: &str, act: &dyn Fn()| {
        act();
        assert_eq!(e.column(A), column, "{what}: где карточка{}", e.dump());
        e.wait(&format!("{what}: форма открылась"), || e.is_open());
        e.loaded();
        assert_eq!(e.chosen(), wanted, "{what}: предложен статус колонки{}", e.dump());
        // под формой буква — буква
        V.iter().for_each(|v| look::key(e.w().window(), *v, false));
        assert!(e.w().get_by_turn(), "{what}: V под формой вида не переключает");
        e.write("");
        e.w().invoke_reply_close();
        e.turn();
        assert!(!e.is_open(), "проверка сама: форма закрыта");
    };
    e.select(B); // выбрана другая: форма — о той, что несли
    quiet("мышью в «Ждём»", 1, &|| drag_there(&e, name, WAITING));
    quiet("← в «Мой ход»", 0, &|| key(Key::LeftArrow));
    quiet("→ в «Ждём»", 1, &|| key(Key::RightArrow));
    offers("→ в «Готово»", 3, "Выполнена", &|| key(Key::RightArrow));
    offers("← из «Готово»", 1, reply::WAITS_NAME, &|| key(Key::LeftArrow));
    offers("мышью в «Готово»", 3, "Выполнена", &|| drag_there(&e, name, DONE));
    offers("мышью из «Готово» в «Мой ход»", 0, "Отменена", &|| drag_there(&e, name, MINE));
    e.puts(0, "кнопку отправки не нажимали");
}

// ---------- 13. стрелки, Esc, поиск, выбранная ----------

fn arrows_walk_the_shown_columns(jobs: &Jobs) {
    let e = kinds("tv-walk", jobs, json!({"BoardByTurn": true}));
    let mut out = Vec::new();
    let mut walk = |what: &str, key: Key, want: i32| {
        press(&e, key);
        same(&mut out, what, e.app.window.get_selected_key().to_string(), card_key(want));
    };
    focus_board(&e);
    walk("ничего не выбрано, ↓ — первая доски", Key::DownArrow, 908);
    walk("↓", Key::DownArrow, 901);
    walk("↓ ещё", Key::DownArrow, 902);
    walk("End", Key::End, 909);
    walk("↓ у края", Key::DownArrow, 909);
    walk("↑", Key::UpArrow, 903);
    walk("Home", Key::Home, 908);
    walk("↑ у края", Key::UpArrow, 908);
    select(&e, 910);
    walk("в «Ждём» ↓", Key::DownArrow, 907);
    walk("в «Ждём» Home", Key::Home, 904);
    select(&e, 905);
    walk("в «Молчат» End", Key::End, 906);
    // поиск прячет выбранную: стрелка начинает с первой видимой
    e.app.window.invoke_filter_text("903".into());
    walk("под поиском", Key::DownArrow, 903);
    e.app.window.invoke_filter_text("".into());
    none_of(out);
}

fn esc_and_the_search_work_as_before(jobs: &Jobs) {
    let e = kinds("tv-esc", jobs, json!({"BoardByTurn": true}));
    let w = &e.app.window;
    let mut out = Vec::new();
    select(&e, 901);
    focus_board(&e);
    press(&e, Key::Escape);
    same(&mut out, "Esc: сначала панель", (w.get_panel_open(), w.get_selected_key() == card_key(901).as_str()), (false, true));
    press(&e, Key::Escape);
    same(&mut out, "потом выбор", w.get_selected_key().to_string(), String::new());
    press(&e, Key::Escape);
    same(&mut out, "вид Esc не трогает", on(&e), true);
    w.invoke_filter_text("905".into());
    stand(&mut out, &e, "поиск", [&[], &[], &[905], &[]]);
    same(&mut out, "числа — по видимым", columns(&e).iter().map(|c| c.count).collect(), vec![0, 0, 1, 0]);
    w.invoke_filter_text("".into());
    select(&e, 902);
    w.invoke_set_priority(2);
    w.invoke_filter_priority(1);
    stand(&mut out, &e, "приоритет", [&[902], &[], &[], &[]]);
    w.invoke_set_priority(1);
    stand(&mut out, &e, "приоритет сменили — карточка ушла", [&[], &[], &[], &[]]);
    w.invoke_filter_priority(0);
    stand(&mut out, &e, "всё на месте", KINDS);
    none_of(out);
}

/// Две длинные колонки: ход назван рукой давно, порог молчания далеко. 1001… — «Мой ход», 2001… — «Ждём», 4001… — «Молчат»; 3001 ждёт
/// дольше всех в «Ждём» и через пять дней замолчит.
fn tall(name: &str, jobs: &Jobs) -> Env {
    let row = |from: i32, make: &dyn Fn(i32, u64) -> Ticket| (0..30).map(|i| make(from + i, 60 - i as u64)).collect::<Vec<_>>();
    let mut tickets = row(1001, &|n, ago| mine(n, "Inbox", ago));
    tickets.push(waits(3001, "InProgress", 297));
    tickets.extend(row(2001, &|n, ago| waits(n, "InProgress", ago)));
    tickets.extend(row(4001, &|n, ago| waits(n, "Waiting", 400 + ago)));
    let e = board(name, jobs, tickets, json!({"BoardByTurn": true, "SilentDays": 300}));
    let ids = ids(&e);
    assert_eq!((ids[MINE].len(), ids[WAITING].len(), ids[SILENT].len()), (30, 31, 30), "проверка сама: длинные колонки");
    e
}

/// Карточка целиком на экране: уехавшую за край поиск по именам не отдаёт, обрезанная — выходит за колонку.
fn seen(e: &Env, n: i32) -> bool {
    let bottom = look::place(&e.app.window, "Готово", Role::List).bottom();
    look::find(&e.app.window, &label(n), Role::ListItem).iter().map(rect).any(|c| c.y >= 48.0 + 12.0 && c.bottom() <= bottom + 0.5)
}

/// Колонка прокручивается следующим шагом цикла событий.
fn scrolled(e: &Env) {
    for _ in 0..5 {
        pass_time(20);
        let _ = look::inputs(&e.app.window);
    }
}

/// Перенёс рукой — видно, куда она встала; выбрана она по-прежнему, и панель открыта.
fn a_card_moved_by_hand_is_brought_into_view(jobs: &Jobs) {
    let mut out = Vec::new();
    type Way = (&'static str, fn(&Env));
    let ways: [Way; 2] = [
        ("→", |e| {
            focus_board(e);
            press(e, Key::RightArrow);
        }),
        ("мышью", |e| drag(e, 1001, WAITING, Spot::Above)),
    ];
    for (what, act) in ways {
        let e = tall("tv-reveal", jobs);
        select(&e, 1001);
        scrolled(&e);
        same(&mut out, format!("{what}: проверка сама: видна до"), (seen(&e, 1001), seen(&e, 3001)), (true, true));
        act(&e);
        same(&mut out, format!("{what}: встала последней в «Ждём»"), ids(&e)[WAITING].last().copied(), Some(1001));
        scrolled(&e);
        same(&mut out, format!("{what}: подведена под глаза"), seen(&e, 1001), true);
        chosen(&mut out, &e, what, 1001);
    }
    none_of(out);
}

/// Выбранную никто не двигал — к ней доска не едет.
fn moving_another_card_does_not_scroll_to_the_selected_one(jobs: &Jobs) {
    let e = tall("tv-other", jobs);
    select(&e, 1030);
    scrolled(&e);
    assert!(!seen(&e, 1030) && seen(&e, 1002), "проверка сама: выбранная — за краем, начало колонки видно");
    drag(&e, 1002, WAITING, Spot::Above);
    assert_eq!(ids(&e)[WAITING].last(), Some(&1002), "проверка сама: унесли другую");
    scrolled(&e);
    assert!(seen(&e, 1001) && !seen(&e, 1030), "«Мой ход» стоит, как стоял");
    assert!(seen(&e, 1002), "унесённую видно там, куда она встала, хоть она и не выбрана: иначе карточка пропала из-под мыши");
    assert_eq!(e.app.window.get_selected_key(), card_key(1030).as_str());
}

/// Переставила программа — колонки не едут, даже если выбранная уехала за край; она выбрана, и панель открыта.
fn a_card_moved_by_the_program_does_not_scroll_the_columns(jobs: &Jobs) {
    let e = tall("tv-still", jobs);
    focus_board(&e);
    press(&e, Key::DownArrow);
    press(&e, Key::End);
    scrolled(&e);
    assert!(seen(&e, 1030), "проверка сама: «Мой ход» прокручен до конца");
    select(&e, 3001);
    scrolled(&e);
    let at = |n: i32| look::find(&e.app.window, &label(n), Role::ListItem).first().map(|c| rect(c).y);
    let before = [1030, 2002, 4001].map(at);
    assert!(before.iter().all(Option::is_some), "проверка сама: по карточке из каждой колонки видно: {before:?}");
    e.app.tick_at(noon(5)); // 3001 ждёт уже 302 дня
    scrolled(&e);
    let mut out = Vec::new();
    same(&mut out, "проверка сама: ушла в «Молчат» последней", ids(&e)[SILENT].last().copied(), Some(3001));
    let mine_and_silent = [1030, 4001].map(at);
    same(&mut out, "«Мой ход» и «Молчат» не ехали", mine_and_silent, [before[0], before[2]]);
    same(&mut out, "«Ждём» — у начала", seen(&e, 2001), true);
    same(&mut out, "выбранная — за краем", seen(&e, 3001), false);
    chosen(&mut out, &e, "переставила программа", 3001);
    none_of(out);
}

// ---------- 14. карточка переезжает сама: каждый путь ----------

/// Отметка у карточки прежняя (или её нет), а место другое — заход переставляет и такую.
fn a_pass_moves_the_cards(jobs: &Jobs) {
    let tickets = vec![told(901, "InProgress", 1), asked(902, "InProgress", 12), asked(903, "Inbox", 3), silent(904, 12), nobodys(905)];
    let e = board("tv-path-pass", jobs, tickets, json!({"BoardByTurn": true}));
    let mut out = Vec::new();
    select(&e, 901);
    stand(&mut out, &e, "захода ещё не было", [&[903, 901, 902, 904, 905], &[], &[], &[]]);
    pass(&e);
    stand(&mut out, &e, "первый заход", [&[902, 903, 905], &[901], &[904], &[]]);
    same(&mut out, "у 901 отметки не было и нет", mark(&e, 901).2, 0);
    chosen(&mut out, &e, "первый заход", 901);
    talk(&e, 902, &[said(REQUESTER, 12, "Не печатает"), said(REQUESTER, 1, "Так и не печатает")]);
    pass(&e);
    stand(&mut out, &e, "«ваш ход» и был, а ждут теперь меньше", [&[903, 902, 905], &[901], &[904], &[]]);
    talk(&e, 901, &[said(ME, 1, "Проверьте"), said(REQUESTER, 0, "Не помогло")]);
    answer(&e, 903, "Петрова");
    pass(&e);
    stand(&mut out, &e, "ответили; ход назван разбором", [&[902, 901, 905], &[903], &[904], &[]]);
    chosen(&mut out, &e, "третий заход", 901);
    none_of(out);
}

/// Как о заявке узнают: что нажать и чего дождаться.
type Way = (&'static str, fn(&Env));

const F5: Way = ("F5", |e| {
    e.app.window.invoke_refresh_all();
    e.wait("F5 кончился", || !e.app.window.get_refreshing());
    e.app.window.invoke_dialog_close();
});
const SYNC: Way = ("⟳", |e| {
    e.app.window.invoke_sync();
    e.wait("⟳ кончился", || !e.app.window.get_syncing());
});
const AUTO: Way = ("автообновление", |e| {
    assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
    landed(e);
});

/// О заявке ничего не известно, кроме статуса: он сменился — карточка переехала, хотя доски (`Status`) никто не трогал.
fn a_new_status_moves_the_card(jobs: &Jobs) {
    let mut out = Vec::new();
    for (what, way) in [F5, SYNC, AUTO] {
        let tickets = [901, 902].map(|n| ticket(n, "InProgress", Vec::new()));
        let e = board("tv-path-status", jobs, tickets.into(), json!({"BoardByTurn": true, "KnowledgeOpenTickets": false}));
        let turn = |status: i32| e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 901).for_each(|r| r.status = status);
        select(&e, 901);
        way(&e);
        stand(&mut out, &e, format!("{what}, статус «Открыта»"), [&[901, 902], &[], &[], &[]]);
        turn(38);
        way(&e);
        stand(&mut out, &e, format!("{what}, «Ожидание ответа пользователя»"), [&[902], &[901], &[], &[]]);
        chosen(&mut out, &e, what, 901);
        turn(31);
        way(&e);
        stand(&mut out, &e, format!("{what}, снова «Открыта»"), [&[901, 902], &[], &[], &[]]);
        same(&mut out, format!("{what}: колонка доски"), saved(&e, 901)["Status"].clone(), json!("InProgress"));
    }
    none_of(out);
}

/// Заявитель ответил, и окно увидело это — каким бы путём ни пришла переписка: карточка уже в «Мой ход».
fn a_heard_word_moves_the_card(jobs: &Jobs) {
    let ways: [Way; 5] = [
        ("панель", |e| read(e, 901, "Не помогло")),
        ("«Обновить переписку»", |e| {
            e.app.window.invoke_refresh_comments();
            e.wait("переписка пришла", || conversation_text(&e.app.window).contains("Не помогло"));
        }),
        SYNC,
        F5,
        AUTO,
    ];
    let mut out = Vec::new();
    for (i, (what, way)) in ways.into_iter().enumerate() {
        let e = board("tv-path-heard", jobs, vec![told(901, "InProgress", 1), told(902, "InProgress", 1)], json!({"BoardByTurn": true}));
        e.app.auto_sync_now(); // первая встреча автообновления с карточками: переписку оно читает со второй
        landed(&e);
        pass(&e);
        stand(&mut out, &e, format!("{what}: проверка сама: заход"), [&[], &[901, 902], &[], &[]]);
        if i > 0 {
            read(&e, 901, "Проверьте"); // открыта: F5 перечитает и её переписку
        }
        talk(&e, 901, &[said(ME, 1, "Проверьте"), said(REQUESTER, 0, "Не помогло")]);
        way(&e);
        stand(&mut out, &e, what, [&[901], &[902], &[], &[]]);
        same(&mut out, format!("{what}: отметка"), mark(&e, 901).0, "ваш ход".to_string());
        if i > 0 {
            chosen(&mut out, &e, what, 901);
        }
    }
    none_of(out);
}

/// Ответил из карточки — ход сделан сразу: заход ещё не был, а карточка уже в «Ждём».
fn an_answer_from_the_card_moves_it(jobs: &Jobs) {
    let e = reply::boot("view-answer", jobs, json!({"BoardByTurn": true, "KnowledgeOpenTickets": true}));
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    e.wait("конец захода", || !e.app.auto_export_running());
    e.turn();
    let place = |n: i32| (e.column(n), e.card(n).mark.to_string());
    assert_eq!((place(A), place(B)), ((0, "ваш ход".into()), (0, "ваш ход".into())), "проверка сама: обе ждут меня{}", e.dump());
    e.open(A);
    e.write("Лоток отрегулирован, проверьте печать");
    e.send();
    e.sent();
    e.wait("карточка ушла из «Мой ход»", || e.column(A) == 1);
    assert_eq!(place(A), (1, String::new()), "ждём, но ещё недолго{}", e.dump());
    assert_eq!(place(B), (0, "ваш ход".into()), "соседняя на месте");
    assert_eq!((e.w().get_selected_key().as_str(), e.w().get_panel_open()), (reply::key(A).as_str(), true), "выбрана, панель открыта");
    e.puts(1, "один ответ");
}

fn another_threshold_moves_the_cards(jobs: &Jobs) {
    let e = kinds("tv-path-threshold", jobs, json!({"BoardByTurn": true}));
    let mut out = Vec::new();
    select(&e, 905);
    let asked = e.paths().len();
    e.app.window.invoke_select("".into()); // переписку открытой сохранение настроек перечитывает
    apply(&e, |s| s.silent_days = 20);
    stand(&mut out, &e, "порог 20", [&[908, 901, 902, 903, 909], &[905, 906, 904, 910, 907], &[], &[911]]);
    apply(&e, |s| s.silent_days = 9);
    stand(&mut out, &e, "порог 9", [&[908, 901, 902, 903, 909], &[906, 904, 910, 907], &[905], &[911]]);
    apply(&e, |s| s.silent_days = 5);
    stand(&mut out, &e, "снова 5", KINDS);
    e.fence();
    same(&mut out, "сервер для этого не нужен", e.paths().len(), asked);
    none_of(out);
}

fn midnight_moves_the_cards(jobs: &Jobs) {
    let tickets = vec![
        mine(901, "Inbox", 9),
        by_hand(902, "InProgress", false, 1, Some(3)),
        waits(903, "Inbox", 2),
        told(904, "Waiting", 1),
        by_hand(905, "Inbox", false, 9, Some(30)),
    ];
    let e = board("tv-midnight", jobs, tickets, json!({"BoardByTurn": true}));
    pass(&e);
    let mut out = Vec::new();
    select(&e, 902);
    let asked = e.paths().len();
    stand(&mut out, &e, "сегодня", [&[901], &[903, 904, 902, 905], &[], &[]]);
    e.app.tick_at(noon(2));
    stand(&mut out, &e, "через два дня", [&[901], &[903, 904, 902, 905], &[], &[]]);
    e.app.tick_at(noon(3));
    stand(&mut out, &e, "через три: день настал, порог подошёл", [&[902, 901], &[904, 905], &[903], &[]]);
    same(&mut out, "отметки", [902, 903].map(|n| mark(&e, n).0), ["пора вернуться", "ждём 5 д"].map(String::from));
    chosen(&mut out, &e, "полночь", 902);
    e.app.tick_at(noon(4));
    stand(&mut out, &e, "через четыре", [&[902, 901], &[905], &[903, 904], &[]]);
    e.fence();
    same(&mut out, "сервер для этого не нужен", e.paths().len(), asked);
    same(&mut out, "и записывать нечего", e.app.dirty(), false);
    none_of(out);
}

/// Знание о заявках забыто — карточки встают по самим себе, и те, у кого отметки не было.
fn forgotten_bases_move_the_cards(jobs: &Jobs) {
    let ways: [Way; 2] = [
        ("другая папка в настройках", |e| apply(e, |s| s.knowledge_dir = e.dir.join("other").display().to_string())),
        ("другая папка в окне поиска", |e| {
            let other = e.dir.join("picked");
            fs::create_dir_all(&other).unwrap();
            e.app.use_folder_picker(move |_| Some(other.display().to_string()));
            e.app.finder.invoke_choose_folder();
        }),
    ];
    let mut out = Vec::new();
    for (what, way) in ways {
        let e = board("tv-forget", jobs, vec![told(901, "InProgress", 1), asked(902, "Waiting", 3)], json!({"BoardByTurn": true}));
        pass(&e);
        stand(&mut out, &e, format!("{what}: проверка сама"), [&[902], &[901], &[], &[]]);
        way(&e);
        stand(&mut out, &e, what, [&[901], &[902], &[], &[]]);
    }
    none_of(out);
}

/// Правки в окне: колонка из панели и меню, новая карточка, удаление, вопрос о закрытых. И правка, что места не меняет, видна на карточке,
/// где бы та ни стояла.
fn edits_in_the_window_move_the_cards(jobs: &Jobs) {
    let e = kinds("tv-path-edits", jobs, json!({"BoardByTurn": true}));
    let w = &e.app.window;
    let mut out = Vec::new();
    // карточки стоят не в той колонке, что зовётся по их `Status`
    for (n, side) in [(904, WAITING), (906, SILENT), (908, MINE)] {
        let mut shown = |what: &str, title: &str, notes: i32, priority: i32| {
            let card = columns(&e)[side].cards.iter().find(|c| c.key == card_key(n).as_str());
            let got = card.map(|c| (c.title.to_string(), c.notes, c.priority_level));
            same(&mut out, format!("#{n}: {what} — на карточке"), got, Some((title.to_string(), notes, priority)));
        };
        let title = format!("Другое {n}");
        select(&e, n);
        w.invoke_edit_title(title.as_str().into());
        shown("название", &title, 0, 1);
        w.invoke_add_note("позвонить".into());
        shown("заметка", &title, 1, 1);
        w.invoke_set_priority(2);
        shown("приоритет", &title, 1, 2);
    }
    stand(&mut out, &e, "правили поля", KINDS);
    select(&e, 909);
    w.invoke_move_to(2);
    stand(&mut out, &e, "«Статус» в панели: «Ждёт ответа»", [&[908, 901, 902, 903], &[904, 909, 910, 907], &[905, 906], &[911]]);
    chosen(&mut out, &e, "перенесли из панели", 909);
    select(&e, 907);
    w.invoke_move_to(3);
    stand(&mut out, &e, "«Готово»", [&[908, 901, 902, 903], &[904, 909, 910], &[905, 906], &[907, 911]]);
    w.invoke_move_to(1);
    // в ней никто не ответил с октября: ждут меня дольше всех
    stand(&mut out, &e, "и назад: названный ход «Готово» стёрло", [&[908, 907, 901, 902, 903], &[904, 909, 910], &[905, 906], &[911]]);
    w.invoke_delete_card();
    w.invoke_dialog_accept();
    stand(&mut out, &e, "удалили", [&[908, 901, 902, 903], &[904, 909, 910], &[905, 906], &[911]]);
    e.app.capture.invoke_edited("Позвонить поставщику".into());
    e.app.capture.invoke_accepted();
    same(&mut out, "новая: о ней ничего не известно — в «Мой ход» последней", e.column(MINE).pop(), Some("Позвонить поставщику".into()));
    // F5 спросил о закрытой, и её перенесли
    e.world.cards.lock().unwrap().iter_mut().filter(|r| r.id == 905).for_each(|r| r.status = 28);
    w.invoke_select("".into());
    w.invoke_refresh_all();
    e.wait("вопрос о закрытых", || w.get_dialog_open() && w.get_dialog_action() != "");
    w.invoke_dialog_accept();
    same(&mut out, "перенесли закрытую", e.column(DONE), vec!["Заявка 905".to_string(), "Заявка 911".into()]);
    none_of(out);
}

// ---------- перерисовано только изменившееся; несомая карточка цела ----------

fn only_the_moved_cards_are_redrawn(jobs: &Jobs) {
    let e = kinds("tv-redraw", jobs, json!({"BoardByTurn": true}));
    let ears = Ears::of(&e.app.window);
    let mut out = Vec::new();
    pass(&e);
    same(&mut out, "заход без новостей", ears.take(), vec![]);
    talk(&e, 904, &[said(ME, 1, "Проверьте"), said(REQUESTER, 0, "Не помогло")]);
    pass(&e);
    stand(&mut out, &e, "ответили", [&[908, 901, 902, 904, 903, 909], &[910, 907], &[905, 906], &[911]]);
    same(&mut out, "ответили в одной", ears.cards(), vec!["#904 встала в 0".to_string(), "ушла из 1".into()]);
    read(&e, 902, "Не печатает");
    ears.take();
    whisper(&e, 902, &[said(REQUESTER, 3, "Не печатает"), said(ME, 1, "Готово, проверьте")]);
    e.app.window.invoke_refresh_comments();
    e.wait("переписка пришла", || conversation_text(&e.app.window).contains("Готово, проверьте"));
    stand(&mut out, &e, "окно услышало моё слово", [&[908, 901, 904, 903, 909], &[902, 910, 907], &[905, 906], &[911]]);
    let touched: Vec<String> = ears.cards().into_iter().filter(|line| line.starts_with('#') && !line.starts_with("#902")).collect();
    same(&mut out, "услышали об одной: другие", touched, vec![]);
    e.app.window.invoke_select("".into());
    drag(&e, 905, MINE, Spot::Bottom);
    let touched: Vec<String> = ears.cards().into_iter().filter(|line| line.starts_with('#') && !line.starts_with("#905")).collect();
    same(&mut out, "унесли одну: другие", touched, vec![]);
    none_of(out);
}

/// Пересозданную под мышью карточку уже не понести: нажатие было не на ней.
fn a_card_under_the_mouse_survives_a_pass_that_moves_its_neighbour(jobs: &Jobs) {
    let e = kinds("tv-carried", jobs, json!({"BoardByTurn": true}));
    let w = e.app.window.window();
    let from = look::place(&e.app.window, &label(902), Role::ListItem).centre();
    talk(&e, 901, &[said(REQUESTER, 12, "Не печатает"), said(ME, 1, "Проверьте")]);
    look::move_to(w, from.0, from.1);
    look::button(w, from.0, from.1, PointerEventButton::Left, true);
    pass(&e);
    stands(&e, "проверка сама: заход унёс соседнюю сверху", [&[908, 902, 903, 909], &[904, 901, 910, 907], &[905, 906], &[911]]);
    let to = spot(&e, WAITING, Spot::Bottom);
    for (x, y) in [(from.0 + 10.0, from.1 + 5.0), (from.0 + 30.0, from.1 + 10.0), to, to] {
        look::move_to(w, x, y);
    }
    look::button(w, to.0, to.1, PointerEventButton::Left, false);
    update();
    stands(&e, "нажали до конца захода, понесли после", [&[908, 903, 909], &[904, 901, 902, 910, 907], &[905, 906], &[911]]);
}

// ---------- запросов столько же ----------

/// Один и тот же день в обоих видах: заходы, тик таймера, выбор карточки, ⟳, F5 — сервер спрошен о том же и столько же раз.
fn the_view_asks_nothing_extra(jobs: &Jobs) {
    let day = |by_turn: bool| {
        let e = kinds("tv-requests", jobs, json!({"BoardByTurn": by_turn}));
        assert_eq!(on(&e), by_turn, "проверка сама: вид");
        pass(&e);
        e.app.auto_tick();
        landed(&e);
        talk(&e, 905, &[said(ME, 12, "Проверьте"), said(REQUESTER, 0, "Не помогло")]);
        read(&e, 905, "Не помогло");
        (SYNC.1)(&e);
        (F5.1)(&e);
        e.app.auto_tick();
        landed(&e);
        e.app.tick_at(noon(1));
        let path = "/api/tasklifetime?taskid=905";
        let read = e.count(path);
        apply(&e, |s| s.silent_days = 9); // открытую заявку сохранение настроек перечитывает: карточку, потом переписку
        e.wait("переписка перечитана", || e.count(path) > read);
        e.fence();
        let mut paths = e.paths();
        paths.sort();
        paths
    };
    let (former, by_turn) = (day(false), day(true));
    assert_eq!(by_turn, former, "запросы доски по ходу — те же, что в прежнем виде");
}

// ---------- услышанные слова ----------

const NO_FILE: i32 = 909;

/// Заход знает, кто я: новое слово решает сразу. По каждому человеку — самое новое: заявитель ответил, и я уже поблагодарил — ждать нечего.
fn every_heard_word_decides_at_once(jobs: &Jobs) {
    let mates = json!({"Executors": format!("{ME}, {EXECUTOR}"), "ExecutorIds": "7,9"});
    let old = || said(ME, 12, "Проверьте");
    let first = || said(REQUESTER, 12, "Не печатает");
    // заявка, что в файле, что услышано и где она после
    type Row = (Ticket, Vec<Value>, usize, &'static str);
    let rows: Vec<Row> = vec![
        (silent(901, 12), vec![old(), said(REQUESTER, 1, "Не помогло")], MINE, "ваш ход"),
        (silent(902, 12), vec![old(), said(COLLEAGUE, 1, "Посмотрю")], MINE, "пишет: Кузнецова О."),
        (mine_turn(903), vec![first(), said(ME, 1, "Проверьте")], WAITING, ""),
        (mine_turn(904), vec![first(), said(EXECUTOR, 1, "Забрал")], WAITING, ""),
        (mine_turn(905), vec![first(), said(ME, 6, "Проверьте")], SILENT, "молчат 6 д"),
        // ниже ход назван: разбором шесть дней назад — 906 и 907, рукой четыре дня назад — 908 и 910
        (silent(906, 12), vec![old(), said(ME, 1, "Напоминаю")], WAITING, "ждём: Петрова"),
        (silent(907, 12), vec![old(), said(REQUESTER, 2, "Не помогло"), said(ME, 1, "Спасибо, смотрю")], WAITING, ""),
        (mine(908, "InProgress", 4), vec![said(ME, 1, "Сделал")], WAITING, ""),
        (by_hand(910, "Inbox", false, 4, Some(5)), vec![said(REQUESTER, 1, "Уже не нужно")], MINE, "ваш ход"),
        (waits(NO_FILE, "InProgress", 4), vec![said(REQUESTER, 2, "Не помогло")], MINE, ""),
    ];
    let mut wants = Vec::new();
    let mut tickets = Vec::new();
    for (t, words, side, text) in rows {
        wants.push((t.n, words, side, text));
        tickets.push(t);
    }
    let e = board("tv-heard", jobs, tickets, json!({"BoardByTurn": true}));
    e.world.fields.lock().unwrap().insert(904, mates);
    [906, 907].iter().for_each(|&n| answer(&e, n, &format!("Петрова {}", dated(6))));
    e.world.errors.lock().unwrap().insert(NO_FILE, 404);
    pass(&e);
    e.world.errors.lock().unwrap().clear();
    stands(&e, "проверка сама: заход", [&[903, 904, 905, 908], &[909, 910], &[901, 902, 906, 907], &[]]);
    let mut out = Vec::new();
    let check = |out: &mut Vec<String>, when: &str, skip: i32| {
        for (n, _, side, text) in wants.iter().filter(|w| w.0 != skip) {
            let at = ids(&e).iter().position(|c| c.contains(n));
            let text = text.replace("6 д", &format!("{} д", days(6)));
            same(out, format!("#{n}, {when}"), (at, mark(&e, *n).0), (Some(*side), text));
        }
    };
    for (n, words, ..) in &wants {
        whisper(&e, *n, words);
        read(&e, *n, words.last().unwrap()["Comments"].as_str().unwrap());
    }
    check(&mut out, "услышано", 0);
    pass(&e);
    check(&mut out, "заход по прежним файлам", NO_FILE); // её файл появился — со словом заявителя
    same(&mut out, "у #909 файл появился", mark(&e, NO_FILE).0, "ваш ход".into());
    let heard = ids(&e);
    wants.iter().filter(|w| w.0 != NO_FILE).for_each(|(n, words, ..)| talk(&e, *n, words));
    let ears = Ears::of(&e.app.window);
    e.app.window.invoke_select("".into());
    pass(&e);
    // в файлах то же, что окно уже слышало: переставлять и рисовать нечего
    same(&mut out, "файлы догнали", ids(&e), heard);
    same(&mut out, "файлы догнали: перерисовано", ears.take(), vec![]);
    none_of(out);
}

/// Захода ещё не было — кто я, неизвестно: слово новее названного хода отметку снимает, чьё бы оно ни было, и до захода карточка стоит
/// по самой себе (как в 1.16). Слово старше ни на что не влияет.
fn before_the_first_pass_a_newer_word_only_takes_the_mark_away(jobs: &Jobs) {
    let with = |t: Ticket, who: &str, ago: u64, text: &str| Ticket { words: vec![said(who, ago, text)], ..t };
    let tickets = vec![
        with(waits(901, "InProgress", 4), REQUESTER, 1, "Не помогло"),
        with(waits(902, "Inbox", 4), ME, 1, "Напоминаю"),
        with(mine(903, "Waiting", 4), COLLEAGUE, 1, "Посмотрю"),
        with(waits(904, "Inbox", 4), REQUESTER, 6, "Не печатает"),
    ];
    let e = board("tv-nameless", jobs, tickets, json!({"BoardByTurn": true}));
    let mut out = Vec::new();
    let said = |e: &Env| [901, 902, 903, 904].map(|n| mark(e, n).0);
    stand(&mut out, &e, "проверка сама", [&[903], &[902, 904, 901], &[], &[]]);
    for (n, words) in [(901, "Не помогло"), (902, "Напоминаю"), (903, "Посмотрю"), (904, "Не печатает")]
    {
        read(&e, n, words);
    }
    stand(&mut out, &e, "прочли до захода", [&[902, 901], &[904, 903], &[], &[]]);
    same(&mut out, "прочли до захода: отметки", said(&e), ["", "", "", "ждём"].map(String::from));
    pass(&e);
    stand(&mut out, &e, "заход: теперь ясно, кто писал", [&[901, 903], &[904, 902], &[], &[]]);
    same(&mut out, "заход: отметки", said(&e), ["ваш ход", "ждём", "пишет: Кузнецова О.", "ждём"].map(String::from));
    none_of(out);
}

/// Учётная запись другая — и «я» другой: прежнее имя ничьих слов не судит.
fn the_name_is_forgotten_with_the_rest(jobs: &Jobs) {
    let t = Ticket { words: vec![said(ME, 1, "Напоминаю")], ..waits(901, "Inbox", 4) };
    let e = board("tv-forgotten", jobs, vec![t], json!({"BoardByTurn": true}));
    let mut out = Vec::new();
    let at = |e: &Env| (ids(e), mark(e, 901).0);
    let waiting = || ([vec![], vec![901], vec![], vec![]], "ждём".to_string());
    pass(&e);
    same(&mut out, "проверка сама: заход", at(&e), waiting());
    apply(&e, |s| s.login = "other".into());
    same(&mut out, "учётная запись другая: ход рукой — по карточке", at(&e), waiting());
    read(&e, 901, "Напоминаю");
    same(&mut out, "услышали слово, а чьё — не сказать", at(&e), ([vec![901], vec![], vec![], vec![]], String::new()));
    pass(&e);
    same(&mut out, "её заход", at(&e), waiting());
    none_of(out);
}

/// Страницы приходят и не по порядку: слово человека, что окно уже слышало, более старая страница не отменяет.
fn words_of_different_pages_add_up(jobs: &Jobs) {
    let e = board("tv-pages", jobs, vec![silent(901, 12)], json!({"BoardByTurn": true}));
    answer(&e, 901, &format!("Петрова {}", dated(6)));
    pass(&e);
    let mut out = Vec::new();
    read(&e, 901, "Проверьте");
    let page = |words: &[Value], last: &str| {
        whisper(&e, 901, words);
        e.app.window.invoke_refresh_comments();
        e.wait("страница пришла", || conversation_text(&e.app.window).contains(last));
    };
    page(&[said(ME, 12, "Проверьте"), said(REQUESTER, 2, "Не помогло")], "Не помогло");
    same(&mut out, "ответил заявитель", (ids(&e)[MINE].clone(), mark(&e, 901).0), (vec![901], "ваш ход".into()));
    page(&[said(ME, 12, "Проверьте"), said(ME, 1, "Смотрю")], "Смотрю");
    // «Петрову» уже не ждём: после разбора писал заявитель, и второй страницей это не забыто
    same(&mut out, "страница только с моим ответом", (ids(&e)[WAITING].clone(), mark(&e, 901).0), (vec![901], String::new()));
    page(&[said(ME, 12, "Прежняя страница")], "Прежняя страница");
    same(&mut out, "страница старше обоих", (ids(&e)[WAITING].clone(), mark(&e, 901).0), (vec![901], String::new()));
    none_of(out);
}

#[test]
fn turn_view() {
    run(&[
        ("10: кнопка и клавиша", the_button_and_the_key_switch_the_view),
        ("10: клавиша — только доске", the_key_is_only_for_the_board),
        ("10: выбор помнится", the_choice_is_written_at_once_and_remembered),
        ("10: открытые настройки", the_settings_window_does_not_turn_the_view_back),
        ("10: только чтение", a_read_only_board_switches_only_in_memory),
        ("10: свой режим", the_own_mode_has_only_the_former_view),
        ("11: колонки, числа, подписи", the_columns_of_the_view),
        ("11: старые «Готово»", the_done_hint_still_shows_the_old_ones),
        ("11: перегруза нет", there_is_no_overload_in_the_view),
        ("10: кнопку держат, кнопка без слов", the_button_held_and_the_button_without_words),
        ("11: подпись и отметка", the_hint_follows_a_mark_that_moved_nothing),
        ("11: дни на карточке", the_days_on_a_card_are_of_the_turn),
        ("11: ходов нет", an_empty_my_turn_says_everybody_is_waited_for),
        ("11: кнопки «Мой ход» и «Молчат»", the_two_filter_buttons_belong_to_the_former_view),
        ("12: мышью", dragging_names_the_turn_finishes_or_reopens),
        ("12: отказ ничего не меняет", a_refused_drop_changes_nothing),
        ("12: ← и →", arrows_step_over_the_silent_column),
        ("12: день снят", a_named_turn_takes_the_day_off),
        ("12: прежний вид не заметил", the_former_view_does_not_notice_named_turns),
        ("12: заход и OPEN.md", a_named_turn_reaches_open_md),
        ("12: пишется сам", a_named_turn_is_saved_by_itself),
        ("12: предложение статуса", only_finishing_and_reopening_offer_a_status),
        ("13: стрелки", arrows_walk_the_shown_columns),
        ("13: Esc, поиск, приоритет", esc_and_the_search_work_as_before),
        ("13: перенесённая рукой — на виду", a_card_moved_by_hand_is_brought_into_view),
        ("13: другую — к выбранной не едет", moving_another_card_does_not_scroll_to_the_selected_one),
        ("13: программа колонок не крутит", a_card_moved_by_the_program_does_not_scroll_the_columns),
        ("14: заход", a_pass_moves_the_cards),
        ("14: статус — F5, ⟳, автообновление", a_new_status_moves_the_card),
        ("14: услышанное — пятью путями", a_heard_word_moves_the_card),
        ("14: ответ из карточки", an_answer_from_the_card_moves_it),
        ("14: порог молчания", another_threshold_moves_the_cards),
        ("14: база забыта", forgotten_bases_move_the_cards),
        ("14: правки в окне", edits_in_the_window_move_the_cards),
        ("14: перерисованы только переехавшие", only_the_moved_cards_are_redrawn),
        ("14: карточка под мышью", a_card_under_the_mouse_survives_a_pass_that_moves_its_neighbour),
        ("14: запросов столько же", the_view_asks_nothing_extra),
        ("14: слова: каждый случай", every_heard_word_decides_at_once),
        ("14: слова с разных страниц", words_of_different_pages_add_up),
        ("14: слова до первого захода", before_the_first_pass_a_newer_word_only_takes_the_mark_away),
        ("14: имя забыто", the_name_is_forgotten_with_the_rest),
        ("15: полночь", midnight_moves_the_cards),
    ]);
}
