//! Окно поиска: строки списка обновляются на месте (карточка R-5). Щелчок, Ctrl, Shift, Ctrl+Shift и «+ На доску» не
//! создают модель строк заново (до тысячи строк без виртуализации), «Показать ещё» дописывает страницу, новый поиск и смена
//! клиента — новая модель. Тождество модели — `ModelRc ==` у Slint: это сравнение указателей на сами данные, а не по
//! содержимому; пустую модель с пустой не сравниваем (`None == None` у `ModelRc` истинно), поэтому всюду сначала «строк > 0».
//! Ожидаемые строки — из правила выбора (щелчок / Ctrl / Shift от прежней / Ctrl+Shift в добавок), не из кода окна.
//! Платформа Slint ставится один раз на процесс — проверка одна, сценарии под `catch_unwind`.

mod common;

use common::window::{Jobs, pump_until};
// ponytail: слушатель модели Slint отдаёт только через свой скрытый `private_unstable_api` (без новой зависимости и
// без привязки к версии); обновили Slint и путь пропал — проверка не соберётся и скажет об этом сразу
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerContainer};
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, PhysicalSize};
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::FoundRow;
use ticketboard::app::App;
use ticketboard::intraservice::Client;

/// Заявка 3 уже на доске — её строка приглушена.
const BOARD: &str = r#"[{"Id":"8f0b6f3e-0000-4000-8000-000000000001","Title":"Уже здесь","Status":"Inbox","IntraserviceId":3}]"#;

fn tasks(ids: impl Iterator<Item = i32>, count: i32) -> common::Reply {
    let rows: Vec<String> = ids.map(|id| format!(r#"{{"Id":{id},"Name":"Заявка {id}","StatusId":28}}"#)).collect();
    common::Reply::json(&format!(
        r#"{{"Tasks":[{}],"Statuses":[{{"Id":28,"Name":"Закрыта"}}],"Paginator":{{"Count":{count},"Page":1,"PageCount":1}}}}"#,
        rows.join(",")
    ))
}

/// Что модель строк сказала окну: какие строки изменены, добавлены, убраны и сколько раз «всё заново».
#[derive(Default)]
struct Log {
    changed: RefCell<Vec<usize>>,
    added: RefCell<Vec<usize>>,
    removed: Cell<usize>,
    resets: Cell<usize>,
}

impl ModelChangeListener for Log {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.changed.borrow_mut().push(row);
    }
    fn row_added(self: Pin<&Self>, index: usize, count: usize) {
        self.added.borrow_mut().extend(index..index + count);
    }
    fn row_removed(self: Pin<&Self>, _index: usize, count: usize) {
        self.removed.set(self.removed.get() + count);
    }
    fn reset(self: Pin<&Self>) {
        self.resets.set(self.resets.get() + 1);
    }
}

/// Слушатель на модели строк; пока он жив, всё сказанное моделью — в его журнале.
fn listen(m: &ModelRc<FoundRow>) -> Pin<Box<ModelChangeListenerContainer<Log>>> {
    let log = Box::pin(ModelChangeListenerContainer::<Log>::default());
    m.model_tracker().attach_peer(Pin::as_ref(&log).model_peer());
    log
}

impl Log {
    /// Сказанное с прошлого раза: (изменённые по порядку, добавленные, убрано, сбросов); журнал очищается.
    fn take(&self) -> (Vec<usize>, Vec<usize>, usize, usize) {
        (self.changed.take(), self.added.take(), self.removed.take(), self.resets.take())
    }
}

/// Строки, чей вид (номер, выбрана, приглушена) стал другим.
fn differing(a: &[(i32, bool, bool)], b: &[(i32, bool, bool)]) -> Vec<usize> {
    (0..a.len()).filter(|&i| a[i] != b[i]).collect()
}

/// Сценарий 5: что сказано модели: щелчок правит ровно те строки, чей вид сменился, «+ На доску» — только добавленную, «Показать ещё» —
/// только дописывает; «всё заново» (reset) не звучит нигде, а старые строки не трогаются. (Та же `ModelRc` с `set_vec` на каждый
/// щелчок прошла бы проверки тождества, но сбросила бы список у человека — прокрутку и выбор.)
fn rows_say_only_what_changed(jobs: &Jobs) {
    let (app, _url, dir) = open("said");
    search(&app, jobs, "один", 5);
    let log = listen(&model(&app));
    for (what, i, ctrl, shift) in
        [("щелчок", 1, false, false), ("Ctrl", 3, true, false), ("Ctrl по выбранной", 1, true, false), ("Shift", 4, false, true)]
    {
        let before = shown(&app);
        app.finder.invoke_pick(i, ctrl, shift);
        let mut said = log.take();
        said.0.sort();
        assert_eq!(said, (differing(&before, &shown(&app)), vec![], 0, 0), "{what}: только строки, чей вид сменился, и никакого reset");
    }
    let before = shown(&app);
    app.finder.invoke_add(0);
    let mut said = log.take();
    said.0.sort();
    assert_eq!(said, (differing(&before, &shown(&app)), vec![], 0, 0), "«+ На доску»");
    assert_eq!(differing(&before, &shown(&app)), vec![0], "проверка сама: приглушена одна добавленная строка");
    app.finder.invoke_add(2); // заявка 3 уже на доске
    assert_eq!(log.take(), (vec![], vec![], 0, 0), "уже на доске — модель молчит");
    let _ = std::fs::remove_dir_all(dir);
}

/// Сценарий 6: «Показать ещё» говорит модели только о новых строках.
fn more_says_only_new_rows(jobs: &Jobs) {
    let (app, _url, dir) = open("said-more");
    search(&app, jobs, "много", 50);
    app.finder.invoke_pick(4, false, false);
    app.finder.invoke_pick(6, true, false);
    let log = listen(&model(&app));
    app.finder.invoke_more();
    pump_until(jobs, || app.finder.get_rows().row_count() == 100 && !app.finder.get_busy());
    let mut said = log.take();
    said.1.sort();
    assert_eq!(said, (vec![], (50..100).collect::<Vec<_>>(), 0, 0), "«Показать ещё»: только новые строки, старые не тронуты, без reset");
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- двойной щелчок по строке и клавиши списка (карточка В1-3) ----------
// C#: `SearchWindow.xaml.cs:97-103` — двойной щелчок по строке (не по кнопке в ней) открывает заявку в браузере;
// `SearchWindow.xaml:210-213` — ListBox `SelectionMode="Extended"`: ↓/↑ — одна строка, Shift — подряд от якоря, Home/End,
// Ctrl+A. Клавиши списка — обратный вызов `list-key(имя, shift)`; те же клавиши окна — отдельный раздел.

/// Окно поиска показано и растянуто; открывалка записывает адреса.
fn shown_window(app: &App) -> Rc<RefCell<Vec<String>>> {
    app.window.invoke_open_search();
    app.finder.window().set_size(PhysicalSize::new(1120, 1500));
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = opened.clone();
    app.use_opener(move |u| sink.borrow_mut().push(u.to_string()));
    opened
}

fn click(app: &App, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let w = app.finder.window();
    w.dispatch_event(WindowEvent::PointerMoved { position });
    w.dispatch_event(WindowEvent::PointerPressed { position, button: PointerEventButton::Left });
    w.dispatch_event(WindowEvent::PointerReleased { position, button: PointerEventButton::Left });
    slint::platform::update_timers_and_animations();
}

/// Середина полосы строк: ни условий слева, ни кнопок справа.
const ROW_X: f32 = 560.0;

/// Высота, на которой щелчок выбирает строку `i` одну (находим щупом, а не считаем по вёрстке; щелчок по строке безвреден).
fn row_y(app: &App, i: usize) -> f32 {
    (0..1500)
        .step_by(3)
        .map(|y| y as f32)
        .find(|&y| {
            click(app, ROW_X, y);
            shown(app).iter().enumerate().all(|(k, r)| r.1 == (k == i))
        })
        .unwrap_or_else(|| panic!("щелчком по окну строку {i} не выбрать: строки не видны"))
}

/// Где что в окне: щупаем на отдельном окне с теми же размерами и тем же списком — щелчки щупа сами бы сложились в двойные на
/// строках проверяемого окна. Строка щупа — первая высота, где щелчок выбирает её одну; кнопка «+ На доску» — где щелчок по
/// строке 1 добавляет её на доску (смещение вниз от верхнего края строки и `x`).
struct Geometry {
    row_y: Vec<f32>,
    plus: (f32, f32),
}

fn geometry(jobs: &Jobs) -> Geometry {
    let (app, _url, dir) = open("geometry");
    let _opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    let row_y: Vec<f32> = (0..5).map(|i| row_y(&app, i)).collect();
    let on_board = |app: &App| shown(app)[0].2;
    assert!(!on_board(&app), "проверка сама: строка 1 ещё не на доске");
    let plus = (0..60)
        .step_by(6)
        .find_map(|dy| {
            (0..1120)
                .rev()
                .step_by(4)
                .map(|x| x as f32)
                .find(|&x| {
                    click(&app, x, row_y[0] + dy as f32);
                    on_board(&app)
                })
                .map(|x| (x, dy as f32))
        })
        .expect("кнопки «+ На доску» в строке не нашли");
    let _ = std::fs::remove_dir_all(dir);
    Geometry { row_y, plus }
}

fn key_of(window: &slint::Window, text: impl Into<slint::SharedString>, mods: &[Key]) {
    let text = text.into();
    for m in mods {
        window.dispatch_event(WindowEvent::KeyPressed { text: (*m).into() });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    window.dispatch_event(WindowEvent::KeyReleased { text });
    for m in mods.iter().rev() {
        window.dispatch_event(WindowEvent::KeyReleased { text: (*m).into() });
    }
    slint::platform::update_timers_and_animations();
}

fn link(url: &str, id: i32) -> String {
    format!("{}/Task/View/{id}", url.trim_end_matches('/'))
}

/// Двойной щелчок по строке (не по кнопке) — её заявка в открывалке, один раз.
fn double_click_opens_the_row(jobs: &Jobs) {
    let y = geometry(jobs).row_y[1];
    let (app, url, dir) = open("dbl");
    let opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    click(&app, ROW_X, y);
    click(&app, ROW_X, y);
    assert_eq!(*opened.borrow(), [link(&url, 2)], "двойной щелчок по строке 2 — её заявка в браузер, один раз");
    let _ = std::fs::remove_dir_all(dir);
}

/// Одиночный щелчок по строке не открывает: открывает только двойной.
fn single_click_does_not_open(jobs: &Jobs) {
    let y = geometry(jobs).row_y[3];
    let (app, _url, dir) = open("single");
    let opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    click(&app, ROW_X, y);
    assert!(opened.borrow().is_empty(), "один щелчок — только выбор: {:?}", opened.borrow());
    assert_eq!(shown(&app), want(5, &[3], &[]));
    let _ = std::fs::remove_dir_all(dir);
}

/// Двойной щелчок по кнопке «+ На доску» в строке — дело кнопки (строка добавлена), а строка от себя заявку не открывает:
/// открывала бы — в открывалке был бы адрес.
fn double_click_on_a_button_is_the_buttons(jobs: &Jobs) {
    let g = geometry(jobs);
    let (x, y) = (g.plus.0, g.row_y[1] + g.plus.1);
    let (app, _url, dir) = open("dbl-button");
    let opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    click(&app, x, y);
    click(&app, x, y);
    assert!(shown(&app)[1].2, "проверка сама: кнопка «+ На доску» строки 2 сработала");
    assert!(opened.borrow().is_empty(), "двойной щелчок по кнопке строка своим двойным щелчком не открывает: {:?}", opened.borrow());
    let _ = std::fs::remove_dir_all(dir);
}

/// Выбрана строка 2 (щелчок), ходим клавишами списка через обратный вызов.
fn listed(jobs: &Jobs, name: &str) -> (App, std::path::PathBuf) {
    let (app, _url, dir) = open(name);
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(1, false, false);
    (app, dir)
}

#[track_caller]
fn press_list(app: &App, name: &str, shift: bool, picked: &[usize], current: usize) {
    app.finder.invoke_list_key(name.into(), shift);
    assert_eq!(shown(app), want(5, picked, &[]), "«{name}» (Shift: {shift}) — выбранные строки");
    assert_eq!(app.finder.get_selected(), current as i32, "«{name}» (Shift: {shift}) — текущая строка (в просмотре)");
    assert_eq!(app.finder.get_preview_title().to_string(), format!("#{} Заявка {}", current + 1, current + 1), "просмотр идёт за текущей");
}

/// ↓/↑ — текущая строка на одну и выбрана одна; на краю ничего не меняется.
fn arrows_move_by_one(jobs: &Jobs) {
    let (app, dir) = listed(jobs, "arrows");
    press_list(&app, "down", false, &[2], 2);
    press_list(&app, "up", false, &[1], 1);
    press_list(&app, "up", false, &[0], 0);
    press_list(&app, "up", false, &[0], 0); // выше первой — на месте
    app.finder.invoke_list_key("end".into(), false);
    press_list(&app, "down", false, &[4], 4); // ниже последней — на месте
    let _ = std::fs::remove_dir_all(dir);
}

/// Shift+↓/↑ — подряд от якоря до текущей; якорь — строка, откуда начали.
fn shift_arrows_select_a_range(jobs: &Jobs) {
    let (app, dir) = listed(jobs, "shift-arrows");
    press_list(&app, "down", false, &[2], 2); // якорь — строка 3
    press_list(&app, "down", true, &[2, 3], 3);
    press_list(&app, "down", true, &[2, 3, 4], 4);
    press_list(&app, "down", true, &[2, 3, 4], 4); // дальше края — на месте
    press_list(&app, "up", true, &[2, 3], 3);
    press_list(&app, "up", true, &[2], 2);
    press_list(&app, "up", true, &[1, 2], 1); // через якорь на другую сторону
    let _ = std::fs::remove_dir_all(dir);
}

/// Home/End — первая/последняя одна; с Shift — подряд от якоря.
fn home_and_end(jobs: &Jobs) {
    let (app, dir) = listed(jobs, "home-end");
    press_list(&app, "home", false, &[0], 0);
    press_list(&app, "end", false, &[4], 4);
    app.finder.invoke_pick(2, false, false);
    press_list(&app, "home", true, &[0, 1, 2], 0);
    press_list(&app, "end", true, &[2, 3, 4], 4);
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+A — все строки.
fn select_all(jobs: &Jobs) {
    let (app, dir) = listed(jobs, "all");
    app.finder.invoke_list_key("all".into(), false);
    assert_eq!(shown(&app), want(5, &[0, 1, 2, 3, 4], &[]), "Ctrl+A — выбраны все пять");
    // выбор «все» — настоящий выбор: «Копировать»/«Выгрузить» берут все; щелчок по одной снова оставляет одну
    app.finder.invoke_pick(3, false, false);
    assert_eq!(shown(&app), want(5, &[3], &[]));
    let _ = std::fs::remove_dir_all(dir);
}

/// Текущей строки нет (после поиска): ↓ и ↑ идут на первую.
fn without_a_current_row_arrows_go_to_the_first(jobs: &Jobs) {
    for key in ["down", "up"] {
        let (app, _url, dir) = open(&format!("none-{key}"));
        search(&app, jobs, "один", 5);
        assert_eq!((shown(&app), app.finder.get_selected()), (want(5, &[], &[]), -1), "проверка сама: ничего не выбрано");
        press_list(&app, key, false, &[0], 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Те же клавиши настоящими нажатиями: щелчок по строке даёт списку фокус, и стрелки, Shift, Home/End, Ctrl+A работают.
fn keys_of_the_window_reach_the_list(jobs: &Jobs) {
    let (app, _url, dir) = open("window-keys");
    let _opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    let y = row_y(&app, 1);
    click(&app, ROW_X, y);
    assert_eq!(shown(&app), want(5, &[1], &[]), "проверка сама: щелчок выбрал строку 2");
    let w = app.finder.window();
    key_of(w, Key::DownArrow, &[]);
    assert_eq!(shown(&app), want(5, &[2], &[]), "↓ после щелчка по строке 2 — строка 3 одна");
    key_of(w, Key::DownArrow, &[Key::Shift]);
    assert_eq!(shown(&app), want(5, &[2, 3], &[]), "Shift+↓ — строки 3..4");
    key_of(w, Key::Home, &[]);
    assert_eq!(shown(&app), want(5, &[0], &[]), "Home — строка 1 одна");
    key_of(w, Key::End, &[]);
    assert_eq!(shown(&app), want(5, &[4], &[]), "End — последняя");
    key_of(w, Key::UpArrow, &[]);
    assert_eq!(shown(&app), want(5, &[3], &[]), "↑ — предыдущая");
    key_of(w, "a", &[Key::Control]);
    assert_eq!(shown(&app), want(5, &[0, 1, 2, 3, 4], &[]), "Ctrl+A — все");
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+A с включённым Caps Lock приходит буквой «A»: список выбирает все строки так же, как с «a» (как Ctrl+F/Ctrl+N доски).
fn ctrl_a_with_caps_lock_selects_all(jobs: &Jobs) {
    let (app, _url, dir) = open("caps-a");
    let _opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    let y = row_y(&app, 1);
    click(&app, ROW_X, y);
    assert_eq!(shown(&app), want(5, &[1], &[]), "проверка сама: щелчок выбрал строку 2");
    key_of(app.finder.window(), "A", &[Key::Control]);
    assert_eq!(shown(&app), want(5, &[0, 1, 2, 3, 4], &[]), "Ctrl+A с Caps Lock — выбраны все пять");
    let _ = std::fs::remove_dir_all(dir);
}

/// Стрелки в поле условий — стрелки поля: список не двигается.
fn keys_in_a_query_field_stay_the_fields(jobs: &Jobs) {
    let (app, _url, dir) = open("field-keys");
    let _opened = shown_window(&app);
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(1, false, false);
    app.finder.invoke_focus_words();
    let w = app.finder.window();
    // проверка сама: фокус в поле условий (набранное доходит до него) — иначе «список не двигается» верно и без этого правила
    key_of(w, "x", &[]);
    assert_eq!(app.finder.get_words().to_string(), "x", "проверка сама: после focus-words набранная буква заменила выделенный текст поля");
    for k in [Key::DownArrow, Key::UpArrow, Key::End] {
        key_of(w, k, &[]);
    }
    assert_eq!(shown(&app), want(5, &[1], &[]), "в поле условий выбор в списке не двигается");
    assert_eq!(app.finder.get_selected(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- края списка, Shift без якоря, Ctrl+A, прокрутка (карточка В1-4) ----------

/// Края (`ListBox`): на последней строке ↓ ничего не меняет — ни выбор, ни якорь; то же Shift+↓ на последней и ↑ на первой.
fn at_the_ends_nothing_changes(jobs: &Jobs) {
    let (app, _url, dir) = open("ends");
    search(&app, jobs, "один", 5);
    press_list(&app, "home", false, &[0], 0); // якорь — строка 1
    press_list(&app, "end", true, &[0, 1, 2, 3, 4], 4); // Shift+End — все
    press_list(&app, "down", false, &[0, 1, 2, 3, 4], 4); // ↓ на последней: выбор не схлопнулся
    press_list(&app, "up", true, &[0, 1, 2, 3], 3); // якорь не сдвинулся — всё ещё строка 1
    let _ = std::fs::remove_dir_all(dir);
}

fn shift_down_on_the_last_row_changes_nothing(jobs: &Jobs) {
    let (app, _url, dir) = open("ends-shift-down");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(0, false, false);
    app.finder.invoke_pick(4, true, false); // Ctrl+щелчок: строки 1 и 5, текущая — 5
    press_list(&app, "down", true, &[0, 4], 4);
    let _ = std::fs::remove_dir_all(dir);
}

fn up_on_the_first_row_changes_nothing(jobs: &Jobs) {
    let (app, _url, dir) = open("ends-up");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(2, false, false); // якорь — строка 3
    press_list(&app, "home", true, &[0, 1, 2], 0);
    press_list(&app, "up", false, &[0, 1, 2], 0); // ↑ на первой: выбор остался
    press_list(&app, "down", true, &[1, 2], 1); // якорь — по-прежнему строка 3
    let _ = std::fs::remove_dir_all(dir);
}

/// Shift без якоря (список получил фокус без щелчка по строке): первое же движение ставит якорь — текущая строка, а нет её — цель.
fn shift_arrows_without_an_anchor_start_from_the_first_move(jobs: &Jobs) {
    let (app, _url, dir) = open("no-anchor");
    search(&app, jobs, "один", 5);
    press_list(&app, "down", true, &[0], 0);
    press_list(&app, "down", true, &[0, 1], 1);
    let _ = std::fs::remove_dir_all(dir);
}

/// Мышью — по-прежнему: Shift+щелчок без якоря выбирает одну строку.
fn a_shift_click_without_an_anchor_picks_that_row(jobs: &Jobs) {
    let (app, _url, dir) = open("no-anchor-click");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(2, false, true);
    assert_eq!(shown(&app), want(5, &[2], &[]));
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+A переносит просмотр на последнюю ДОБАВЛЕННУЮ строку по порядку списка (`SetSelection(rows, e.AddedItems.LastOrDefault())`);
/// добавленных нет — всё как было.
fn ctrl_a_moves_the_preview_to_the_last_added_row(jobs: &Jobs) {
    let (app, _url, dir) = open("all-preview");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(3, false, false);
    app.finder.invoke_pick(4, false, true); // строки 4..5, просмотр — 5
    press_list(&app, "all", false, &[0, 1, 2, 3, 4], 2); // добавлены 1, 2, 3 — последняя из них
    press_list(&app, "all", false, &[0, 1, 2, 3, 4], 2); // добавлять нечего — просмотр не двигается
    let _ = std::fs::remove_dir_all(dir);
}

fn ctrl_a_after_a_single_row_previews_the_last_row(jobs: &Jobs) {
    let (app, dir) = listed(jobs, "all-single");
    press_list(&app, "all", false, &[0, 1, 2, 3, 4], 4); // выбрана была 2-я; добавлены 1, 3, 4, 5
    let _ = std::fs::remove_dir_all(dir);
}

/// Клавиши подводят список к текущей строке (`ScrollIntoView`): End — последняя на виду, ↓ за нижний край — прокрутка на строку,
/// Home — наверх. 50 строк, окно ниже списка. Положение — `list-viewport-y` (≤ 0), размеры — `list-viewport-height` (все строки)
/// и `list-visible-height`.
fn keys_bring_the_current_row_into_view(jobs: &Jobs) {
    let (app, _url, dir) = open("scroll");
    let _opened = shown_window(&app);
    app.finder.window().set_size(PhysicalSize::new(1120, 640));
    search(&app, jobs, "много", 50);
    let f = &app.finder;
    let (all, visible) = (f.get_list_viewport_height(), f.get_list_visible_height());
    assert!(visible > 0.0 && all > visible * 2.0, "проверка сама: 50 строк не помещаются в список (все {all}, на виду {visible})");
    let row = all / 50.0;
    let offset = || -f.get_list_viewport_y();
    let near = |a: f32, b: f32| (a - b).abs() <= 1.5;
    f.invoke_list_key("end".into(), false);
    assert!(
        offset() + visible >= all - 1.5 && offset() <= all - visible + 1.5,
        "End: последняя строка на виду (сдвиг {}, на виду {visible}, всего {all})",
        offset()
    );
    f.invoke_list_key("home".into(), false);
    assert!(near(offset(), 0.0), "Home: список снова с верха (сдвиг {})", offset());
    let first_hidden = (visible / row).floor() as i32; // первая строка, чей низ ниже края
    let mut last = 0.0;
    for i in 1..=first_hidden + 1 {
        f.invoke_list_key("down".into(), false);
        assert_eq!(f.get_selected(), i, "проверка сама: ↓ идёт по строкам");
        if i < first_hidden {
            assert!(near(offset(), 0.0), "↓ на строку {i}, что на виду: список не двигается (сдвиг {})", offset());
        } else if i == first_hidden {
            let (top, bottom) = (i as f32 * row, (i + 1) as f32 * row);
            assert!(
                offset() <= top + 1.5 && offset() + visible >= bottom - 1.5,
                "↓ за нижний край: строка {i} целиком на виду (сдвиг {})",
                offset()
            );
        } else {
            assert!(near(offset() - last, row), "↓ ещё на строку: список прокручен ровно на строку {row} (был {last}, стал {})", offset());
        }
        last = offset();
    }
    let _ = std::fs::remove_dir_all(dir);
}

type Scenario<'a> = (&'a str, fn(&Jobs));

fn server() -> String {
    let (url, _) = common::route(move |p| match p {
        "/api/user?getcurrentuserinfo=true" => common::Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#),
        "/api/taskstatus" => common::Reply::json(r#"[{"Id":28,"Name":"Закрыта","IsFinal":true}]"#),
        p if p.starts_with("/api/tasktype?") => common::Reply::json(r#"{"TaskTypeList":{"TaskTypes":[]}}"#),
        p if p.starts_with("/api/filter?") => common::Reply::json("[]"),
        p if p.starts_with("/api/task?") && p.contains("search=%D0%BC%D0%BD%D0%BE%D0%B3%D0%BE&") && p.ends_with("&page=1") => {
            tasks(1..51, 120)
        }
        p if p.starts_with("/api/task?") && p.contains("search=%D0%BC%D0%BD%D0%BE%D0%B3%D0%BE&") && p.ends_with("&page=2") => {
            tasks(51..101, 120)
        }
        p if p.starts_with("/api/task?") && p.contains("search=%D0%B4%D1%80%D1%83%D0%B3%D0%BE%D0%B5&") => tasks(10..13, 3),
        p if p.starts_with("/api/task?") => tasks(1..6, 5),
        _ => common::Reply::new(404, "text/plain", "мимо"),
    });
    url
}

fn open(name: &str) -> (App, String, std::path::PathBuf) {
    let url = server();
    let dir = std::env::temp_dir().join(format!("tb-rs-finder-rows-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), BOARD).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"WipLimit": 0, "IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#),
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    (app, url, dir)
}

/// Что видит человек в строках: номер, выбрана ли, приглушена ли.
fn shown(app: &App) -> Vec<(i32, bool, bool)> {
    app.finder.get_rows().iter().map(|r: FoundRow| (r.id, r.picked, r.on_board)).collect()
}

fn model(app: &App) -> ModelRc<FoundRow> {
    app.finder.get_rows()
}

/// Ожидаемые строки: номера `1..=n`, выбраны `picked` (индексы), на доске — заявка 3 и добавленные `added`.
fn want(n: i32, picked: &[usize], added: &[i32]) -> Vec<(i32, bool, bool)> {
    (1..=n).map(|id| (id, picked.contains(&(id as usize - 1)), id == 3 || added.contains(&id))).collect()
}

fn search(app: &App, jobs: &Jobs, words: &str, n: usize) {
    app.finder.set_words(words.into());
    app.finder.invoke_search();
    pump_until(jobs, || !app.finder.get_busy() && app.finder.get_rows().row_count() == n);
}

#[track_caller]
fn same(app: &App, before: &ModelRc<FoundRow>, what: &str) {
    assert!(before.row_count() > 0, "проверка тождества не имеет смысла на пустой модели");
    assert!(*before == model(app), "{what}: модель строк создана заново, а должна обновляться на месте");
}

/// 1. Щелчок, Ctrl, Shift, Ctrl+Shift: модель та же, строки — как по правилу выбора.
fn clicks_keep_the_model(jobs: &Jobs) {
    let (app, _url, dir) = open("clicks");
    search(&app, jobs, "один", 5);
    let m = model(&app);
    assert_eq!(shown(&app), want(5, &[], &[]), "до щелчков: не выбрано, заявка 3 на доске");
    app.finder.invoke_pick(1, false, false);
    same(&app, &m, "щелчок");
    assert_eq!(shown(&app), want(5, &[1], &[]), "щелчок — выбрана одна");
    app.finder.invoke_pick(3, true, false);
    same(&app, &m, "Ctrl");
    assert_eq!(shown(&app), want(5, &[1, 3], &[]), "Ctrl — добавлена");
    app.finder.invoke_pick(1, true, false);
    same(&app, &m, "Ctrl по выбранной");
    assert_eq!(shown(&app), want(5, &[3], &[]), "Ctrl по выбранной — снята");
    app.finder.invoke_pick(1, false, true);
    same(&app, &m, "Shift");
    assert_eq!(shown(&app), want(5, &[1], &[]), "Shift от якоря (строка 1, последний Ctrl) — одна строка 1");
    app.finder.invoke_pick(3, false, true);
    assert_eq!(shown(&app), want(5, &[1, 2, 3], &[]), "Shift — подряд 1..=3 вместо выбранного");
    app.finder.invoke_pick(4, false, false);
    app.finder.invoke_pick(0, true, true);
    same(&app, &m, "Ctrl+Shift");
    assert_eq!(shown(&app), want(5, &[0, 1, 2, 3, 4], &[]), "Ctrl+Shift — диапазон 0..=4 в добавок к 4");
    app.finder.invoke_pick(2, false, false);
    app.finder.invoke_pick(0, true, true);
    assert_eq!(shown(&app), want(5, &[0, 1, 2], &[]), "Ctrl+Shift от якоря 2: 0..=2 к выбранной 2");
    same(&app, &m, "после всех щелчков");
    let _ = std::fs::remove_dir_all(dir);
}

/// 2. «+ На доску»: модель та же, строка приглушена, выбор не тронут, уже добавленная — без повторного добавления.
fn add_keeps_the_model(jobs: &Jobs) {
    let (app, _url, dir) = open("add");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(1, false, false);
    let m = model(&app);
    app.finder.invoke_add(0);
    same(&app, &m, "«+ На доску»");
    assert_eq!(shown(&app), want(5, &[1], &[1]), "строка 1 приглушена, выбрана по-прежнему строка с индексом 1");
    app.finder.invoke_add(2); // заявка 3 уже на доске
    assert_eq!(shown(&app), want(5, &[1], &[1]), "уже на доске — ничего не меняется");
    app.finder.invoke_add(1);
    same(&app, &m, "«+ На доску» по выбранной");
    assert_eq!(shown(&app), want(5, &[1], &[1, 2]), "выбранная тоже приглушается и остаётся выбранной");
    pump_until(jobs, || true);
    let _ = std::fs::remove_dir_all(dir);
}

/// 3. «Показать ещё»: первые 50 строк те же и с тем же выбором, модель та же, дописана следующая страница.
fn more_appends(jobs: &Jobs) {
    let (app, _url, dir) = open("more");
    search(&app, jobs, "много", 50);
    assert!(app.finder.get_has_more());
    app.finder.invoke_pick(4, false, false);
    app.finder.invoke_pick(6, true, false);
    let m = model(&app);
    let first = shown(&app);
    app.finder.invoke_more();
    pump_until(jobs, || app.finder.get_rows().row_count() == 100 && !app.finder.get_busy());
    same(&app, &m, "«Показать ещё»");
    let all = shown(&app);
    assert_eq!(all[..50], first[..], "строки первой страницы не изменились (в том числе выбор)");
    assert_eq!(all[50..], want(100, &[], &[])[50..], "дописана вторая страница: заявки 51..=100, не выбраны");
    assert!(!all[..50].iter().any(|r| r.0 > 50) && all[4].1 && all[6].1, "выбор остался на своих строках");
    let _ = std::fs::remove_dir_all(dir);
}

/// 4. Новый поиск и смена клиента — модель новая, а не дописанная.
fn new_search_replaces(jobs: &Jobs) {
    let (app, url, dir) = open("new");
    search(&app, jobs, "один", 5);
    app.finder.invoke_pick(0, false, false);
    let m = model(&app);
    search(&app, jobs, "другое", 3);
    assert!(m != model(&app), "новый поиск — новая модель строк");
    assert_eq!(
        shown(&app).iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(),
        vec![(10, false), (11, false), (12, false)],
        "новый список без прежнего выбора"
    );
    let m2 = model(&app);
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    assert_eq!(app.finder.get_rows().row_count(), 0, "смена клиента — список забыт");
    assert!(m2 != model(&app), "смена клиента — модель сброшена");
    search(&app, jobs, "один", 5);
    assert_eq!(shown(&app), want(5, &[], &[]), "после смены клиента — свежий список без выбора");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_search_rows_are_updated_in_place() {
    let (_windows, jobs) = common::window::install();
    let scenarios: Vec<Scenario> = vec![
        ("щелчки не пересоздают строки", clicks_keep_the_model),
        ("«+ На доску» не пересоздаёт строки", add_keeps_the_model),
        ("«Показать ещё» дописывает", more_appends),
        ("новый поиск и смена клиента — новая модель", new_search_replaces),
        ("модель сообщает только об изменённом", rows_say_only_what_changed),
        ("«Показать ещё» сообщает только о новых строках", more_says_only_new_rows),
        ("двойной щелчок по строке открывает заявку", double_click_opens_the_row),
        ("одиночный щелчок не открывает", single_click_does_not_open),
        ("двойной щелчок по кнопке строки — дело кнопки", double_click_on_a_button_is_the_buttons),
        ("↓/↑ на одну строку", arrows_move_by_one),
        ("Shift+↓/↑ — подряд от якоря", shift_arrows_select_a_range),
        ("Home/End, с Shift и без", home_and_end),
        ("Ctrl+A — все строки", select_all),
        ("без текущей строки ↓ и ↑ — первая", without_a_current_row_arrows_go_to_the_first),
        ("клавиши окна доходят до списка", keys_of_the_window_reach_the_list),
        ("Ctrl+A с Caps Lock — все строки", ctrl_a_with_caps_lock_selects_all),
        ("клавиши в поле условий — поля", keys_in_a_query_field_stay_the_fields),
        ("на краях ↓ ничего не меняет, якорь цел", at_the_ends_nothing_changes),
        ("Shift+↓ на последней — на месте", shift_down_on_the_last_row_changes_nothing),
        ("↑ на первой — на месте", up_on_the_first_row_changes_nothing),
        ("Shift без якоря — якорь ставит первое движение", shift_arrows_without_an_anchor_start_from_the_first_move),
        ("Shift+щелчок без якоря — одна строка", a_shift_click_without_an_anchor_picks_that_row),
        ("Ctrl+A — просмотр на последней добавленной", ctrl_a_moves_the_preview_to_the_last_added_row),
        ("Ctrl+A после одной строки — на последней", ctrl_a_after_a_single_row_previews_the_last_row),
        ("клавиши подводят список к текущей строке", keys_bring_the_current_row_into_view),
    ];
    let mut failed = Vec::new();
    for (name, run) in scenarios {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
