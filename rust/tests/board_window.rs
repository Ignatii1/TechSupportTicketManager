//! Клавиши и пустые состояния окна доски (карточка В1-2): Esc и Ctrl+F/N из полей панели, пустая доска, «Входящих нет», ↗ на
//! карточке. Платформа Slint ставится раз на процесс — один `#[test]`, разделы: у каждого свои `App` и окно.

mod common;

use common::window::Jobs;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, SharedString};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use ticketboard::app::App;

type Windows = Rc<RefCell<Vec<Rc<slint::platform::software_renderer::MinimalSoftwareWindow>>>>;

thread_local! {
    static WINDOWS: RefCell<Option<Windows>> = const { RefCell::new(None) };
}

pub const A: &str = "00000000-0000-4000-8000-00000000000a";
pub const C: &str = "00000000-0000-4000-8000-00000000000c";
pub const B: &str = "00000000-0000-4000-8000-00000000000b";

pub struct Kit {
    pub app: App,
    pub dir: PathBuf,
    /// Номер окна доски среди окон процесса — для отрисовки.
    pub at: usize,
}

/// Доска из `tickets.json` (и `settings.json`, если дан), окно 1100×720 показано.
fn open(name: &str, tickets: &str, settings: Option<&str>) -> Kit {
    let dir = std::env::temp_dir().join(format!("tb-rs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), tickets).unwrap();
    if let Some(s) = settings {
        std::fs::write(dir.join("settings.json"), s).unwrap();
    }
    let at = WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow().len());
    let app = App::open(&dir, true).unwrap();
    WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow()[at].clone()).set_size(PhysicalSize::new(1100, 720));
    app.window.show().unwrap();
    Kit { app, dir, at }
}

/// Две карточки «Входящих» с номерами и ссылками — для клавиш.
pub const TWO: &str = r#"[
  {"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox", "IntraserviceId": 702180, "Priority": "Low"},
  {"Id": "00000000-0000-4000-8000-00000000000b", "Title": "Папка", "Status": "InProgress"}
]"#;

impl Kit {
    pub fn w(&self) -> &slint::Window {
        self.app.window.window()
    }

    /// Выбрать карточку, как щелчок: панель открыта, выбор в окне.
    pub fn select(&self, key: &str) {
        self.app.window.invoke_select(key.into());
    }

    pub fn click(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        self.w().dispatch_event(WindowEvent::PointerMoved { position });
        self.w().dispatch_event(WindowEvent::PointerPressed { position, button });
        self.w().dispatch_event(WindowEvent::PointerReleased { position, button });
        slint::platform::update_timers_and_animations();
    }

    /// Фокус — в поле названия панели (щелчок в него; поле Ghost у правого края окна 1100×720).
    pub fn focus_title(&self) {
        self.click(760.0, 80.0);
    }

    /// Фокус — в поле поиска по доске.
    pub fn focus_search(&self) {
        self.click(170.0, 28.0);
    }

    /// Клавиша: нажать и отпустить; `ctrl` — с зажатым Ctrl.
    pub fn key(&self, text: impl Into<SharedString>, ctrl: bool) {
        let text = text.into();
        if ctrl {
            self.w().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
        }
        self.w().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.w().dispatch_event(WindowEvent::KeyReleased { text });
        if ctrl {
            self.w().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
        }
        slint::platform::update_timers_and_animations();
    }

    pub fn esc(&self) {
        self.key(Key::Escape, false);
    }

    pub fn columns(&self) -> Vec<ticketboard::ColumnData> {
        use slint::Model;
        self.app.window.get_columns().iter().collect()
    }
}

const OLD_DONE: &str = r#"[{"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Давно сделано", "Status": "Done", "CompletedAt": "2025-01-01T00:00:00+03:00"}]"#;
const BOARD_11: &str = r#"[
  {"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox", "IntraserviceId": 702180, "Url": "https://hd.example/Task/View/702180"},
  {"Id": "00000000-0000-4000-8000-00000000000b", "Title": "Своя задача", "Status": "Inbox"},
  {"Id": "00000000-0000-4000-8000-00000000000c", "Title": "Папка", "Status": "InProgress", "IntraserviceId": 702190, "Url": "https://hd.example/Task/View/702190"}
]"#;
const BOARD_12: &str = r#"[
  {"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox", "IntraserviceId": 702180, "Url": "https://hd.example/Task/View/702180"},
  {"Id": "00000000-0000-4000-8000-00000000000b", "Title": "Своя задача", "Status": "Inbox"},
  {"Id": "00000000-0000-4000-8000-00000000000c", "Title": "Папка", "Status": "InProgress", "IntraserviceId": 702190, "Url": "https://hd.example/Task/View/702190"}
]"#;

fn esc_in_a_panel_field_keeps_the_panel_and_returns_to_the_board(_jobs: &Jobs) {
    let k = open("esc-field", TWO, None);
    k.select(A);
    assert!(k.app.window.get_panel_open());
    k.focus_title();
    k.esc();
    assert!(k.app.window.get_panel_open(), "Esc в поле панели не закрывает панель");
    assert_eq!(k.app.window.get_selected_key(), A, "и не снимает выбор");
    // фокус — у доски: «2» — приоритет выбранной карточки («Средний»), а не буква в названии
    k.key("2", false);
    assert_eq!(k.app.window.get_panel().priority_level, 1, "после Esc простая клавиша действует на доску");
    assert_eq!(k.app.window.get_title_text(), "Принтер", "в название ничего не напечаталось");
}

fn esc_in_the_search_box_clears_it_and_leaves_the_panel(_jobs: &Jobs) {
    let k = open("esc-search", TWO, None);
    k.select(A);
    k.focus_search();
    k.key("п", false);
    assert_eq!(k.app.window.get_search_text(), "п", "фокус в поле поиска");
    k.esc();
    assert_eq!(k.app.window.get_search_text(), "", "Esc очистил поиск");
    assert!(k.app.window.get_panel_open() && k.app.window.get_selected_key() == A, "панель и выбор — как были");
    k.key("3", false);
    assert_eq!(k.app.window.get_panel().priority_level, 2, "после Esc из поиска клавиши действуют на доску");
}

fn esc_closes_the_panel_then_deselects(_jobs: &Jobs) {
    let k = open("esc-deselect", TWO, None);
    k.select(A);
    k.click(550.0, 400.0); // фокус — доске, не полю
    k.esc();
    assert!(!k.app.window.get_panel_open(), "Esc на доске закрывает панель");
    assert_eq!(k.app.window.get_selected_key(), A, "выбор остаётся");
    k.esc();
    assert_eq!(k.app.window.get_selected_key(), "", "Esc при закрытой панели снимает выбор");
    assert!(!k.app.window.get_panel_open(), "панель по-прежнему закрыта (выбор «пусто» её не открывает)");
}

fn search_gets_focus_with_selection(k: &Kit, press: impl Fn(&Kit), what: &str) {
    k.app.window.set_search_text("старое".into());
    k.focus_title();
    press(k);
    k.key("щ", false);
    assert_eq!(k.app.window.get_search_text(), "щ", "{what}: фокус в поиске, текст выделен — буква его заменила");
    assert_eq!(k.app.window.get_title_text(), "Принтер", "{what}: в название ничего не напечаталось");
}

fn ctrl_f_from_a_panel_field_focuses_the_search(_jobs: &Jobs) {
    let k = open("ctrl-f", TWO, None);
    k.select(A);
    search_gets_focus_with_selection(&k, |k| k.key("f", true), "Ctrl+F");
}

fn ctrl_f_on_the_russian_layout_focuses_the_search(_jobs: &Jobs) {
    let k = open("ctrl-f-ru", TWO, None);
    k.select(A);
    search_gets_focus_with_selection(&k, |k| k.key("а", true), "Ctrl+«а»");
}

fn ctrl_n_from_a_panel_field_opens_quick_capture(_jobs: &Jobs) {
    let k = open("ctrl-n", TWO, None);
    k.select(A);
    k.focus_title();
    assert!(!k.app.capture.window().is_visible());
    k.key("n", true);
    assert!(k.app.capture.window().is_visible(), "Ctrl+N из поля панели — окно быстрого добавления");
    assert_eq!(k.app.window.get_title_text(), "Принтер");
}

fn an_empty_board_says_so_and_shows_the_hotkey_from_the_settings(_jobs: &Jobs) {
    let k = open("empty", "[]", Some(r#"{"Hotkey": "ctrl+Shift+K"}"#));
    assert!(k.app.window.get_board_empty(), "карточек на доске нет совсем — «Заявок пока нет»");
    assert_eq!(k.app.window.get_hotkey_text(), "ctrl+Shift+K", "клавиша — из настроек, как набрана там");
    assert!(k.columns().iter().all(|c| !c.empty_hint), "пуста вся доска — «Входящих нет» не говорится");
    // «Добавить заявку» (и N) — быстрое добавление
    assert!(!k.app.capture.window().is_visible());
    k.app.window.invoke_new_ticket();
    assert!(k.app.capture.window().is_visible(), "кнопка открывает быстрое добавление");
}

fn the_hotkey_text_follows_an_applied_settings_change(_jobs: &Jobs) {
    let k = open("empty-hotkey", "[]", None);
    assert_eq!(k.app.window.get_hotkey_text(), "Ctrl+Alt+Space", "клавиша по умолчанию — из настроек (как у C#)");
    let s = ticketboard::settings::Settings { hotkey: "Ctrl+Win+Q".into(), ..Default::default() };
    k.app.apply_settings(s);
    assert_eq!(k.app.window.get_hotkey_text(), "Ctrl+Win+Q", "применили настройки — подпись сменилась");
}

fn a_search_without_hits_is_not_an_empty_board(_jobs: &Jobs) {
    let k = open("empty-search", TWO, None);
    assert!(!k.app.window.get_board_empty());
    k.app.window.invoke_filter_text("нет такой заявки".into());
    assert_eq!(k.columns().iter().map(|c| c.count).sum::<i32>(), 0, "поиск скрыл все карточки");
    assert!(!k.app.window.get_board_empty(), "карточки на доске есть — поиск их только скрыл");
    k.app.window.invoke_filter_text("".into());
    for key in [A, B] {
        k.select(key);
        k.app.window.invoke_delete_card();
        k.app.window.invoke_dialog_accept();
    }
    assert!(k.app.window.get_board_empty(), "карточек не осталось — пусто");
}

fn a_hidden_old_done_card_still_makes_the_board_not_empty(_jobs: &Jobs) {
    let k = open("empty-olddone", OLD_DONE, None);
    assert_eq!(k.columns().iter().map(|c| c.count).sum::<i32>(), 0, "старая «Готово» скрыта");
    assert!(!k.app.window.get_board_empty(), "карточка на доске есть, хоть и скрыта");
    k.app.window.invoke_toggle_old_done();
    k.select(A);
    k.app.window.invoke_delete_card();
    k.app.window.invoke_dialog_accept();
    assert!(k.app.window.get_board_empty(), "карточку удалили — пусто");
}

fn the_inbox_hint_is_for_an_inbox_with_no_cards_while_the_board_has_some(_jobs: &Jobs) {
    let k = open("inbox-hint", TWO, None);
    let hint = |k: &Kit| k.columns().iter().map(|c| c.empty_hint).collect::<Vec<_>>();
    assert_eq!(hint(&k), [false; 4], "во «Входящих» есть карточка — подсказки нет");
    // единственную карточку «Входящих» — в работу: Входящие пусты, на доске карточки есть
    k.select(A);
    k.app.window.invoke_move_to(1);
    assert_eq!(hint(&k), [true, false, false, false], "«Входящих нет — всё в работе»: только у «Входящих»");
    // вернули — подсказки нет; поиск скрыл её — тоже нет (карточки во «Входящих» есть, только не видны)
    k.app.window.invoke_move_to(0);
    assert_eq!(hint(&k), [false; 4]);
    k.app.window.invoke_filter_text("Папка".into());
    assert_eq!(k.columns()[0].count, 0, "поиск скрыл карточку «Входящих»");
    assert_eq!(hint(&k), [false; 4], "скрытое поиском — не «Входящих нет»");
}

fn has_link_follows_the_url_of_a_card(_jobs: &Jobs) {
    let k = open("card-link", BOARD_11, None);
    let has_link = |col: usize, row: usize| k.app.window.get_columns().row_data(col).unwrap().cards.row_data(row).unwrap().has_link;
    assert_eq!(
        (has_link(0, 0), has_link(0, 1), has_link(1, 0)),
        (true, false, true),
        "has-link: адрес есть у «Принтера» и «Папки», нет у «Своей задачи»"
    );
}

fn the_card_arrow_opens_its_own_link_not_the_selected_ones(_jobs: &Jobs) {
    let k = open("card-arrow", BOARD_12, None);
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = opened.clone();
    k.app.use_opener(move |u| sink.borrow_mut().push(u.to_string()));
    // где ↗ у карточки «Принтер» — ищем щелчками по её строке (шаг 12 px: ближе — Slint счёл бы щелчки двойным); панель закрыта —
    // карточка шире. Выбор при этом уходит на неё: ниже выбирается «Папка»
    let mut at = None;
    'scan: for y in (95..200).step_by(12) {
        for x in (20..280).step_by(12) {
            k.app.window.set_panel_open(false);
            k.click(x as f32, y as f32);
            if !opened.borrow().is_empty() {
                at = Some((x as f32, y as f32));
                break 'scan;
            }
        }
    }
    let (x, y) = at.expect("у карточки со ссылкой есть ↗: щелчок по нему открывает ссылку");
    assert_eq!(*opened.borrow(), ["https://hd.example/Task/View/702180"]);

    // выбрана ДРУГАЯ карточка — ↗ всё равно открывает ссылку своей
    opened.borrow_mut().clear();
    k.select(C);
    k.app.window.set_panel_open(false);
    k.click(550.0, 500.0); // в сторону: следующий щелчок по ↗ не будет двойным
    k.click(x, y);
    assert_eq!(*opened.borrow(), ["https://hd.example/Task/View/702180"], "ссылка — карточки «Принтер», не выбранной «Папки»");
}

/// «Заявки без номера нет в Интрасервисе» — строки «Интрасервис» в панели у неё нет (`TicketPanel.xaml`: строка с номером). Смотрим на
/// нарисованное: подписи полей панели («Добавлена», «В колонке», «Инициатор»…) идут столбиком через одинаковый шаг; у карточки с номером
/// между «В колонке» и «Инициатором» ещё строка «Интрасервис» с кнопками — шаг там неравный. Окно 1100×720, подписи — в полосе x 700..790.
fn label_tops(k: &Kit, from_y: usize, to_y: usize) -> Vec<usize> {
    use slint::platform::software_renderer::PremultipliedRgbaColor;
    let (w, h) = (1100usize, 720usize);
    let mut px = vec![PremultipliedRgbaColor::default(); w * h];
    let window = WINDOWS.with(|ws| ws.borrow().as_ref().unwrap().borrow()[k.at].clone());
    window.request_redraw();
    window.draw_if_needed(|r| {
        r.render(&mut px, w);
    });
    let inked = |y: usize| {
        (700..790).any(|x| {
            let p = px[y * w + x];
            (255 - p.red as i32) + (255 - p.green as i32) + (255 - p.blue as i32) > 90
        })
    };
    // начало каждой строки текста: чернила есть, а строкой выше их нет
    (from_y..to_y).filter(|&y| inked(y) && !inked(y - 1)).collect()
}

fn the_panel_has_no_intraservice_row_for_a_card_without_a_number(_jobs: &Jobs) {
    const WITH: &str =
        r#"[{"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox", "IntraserviceId": 702180}]"#;
    const WITHOUT: &str = r#"[{"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Принтер", "Status": "Inbox"}]"#;
    let with = open("row-with", WITH, None);
    with.select(A);
    let without = open("row-without", WITHOUT, None);
    without.select(A);
    let (y0, y1) = (232, 405);
    let (tops_with, tops_without) = (label_tops(&with, y0, y1), label_tops(&without, y0, y1));
    let even = |t: &[usize]| t.windows(2).all(|p| p[1] - p[0] == t[1] - t[0]);
    assert!(
        !even(&tops_with) || tops_with.len() < 7,
        "проверка сама: у карточки с номером в панели есть строка «Интрасервис» с кнопками — подписи идут неравным шагом: {tops_with:?}"
    );
    // сколько подписей уместится в полосе — зависит от шрифта (на Windows строки ниже: восемь, под Linux — семь); правило — шаг
    assert!(tops_without.len() >= 6, "у карточки без номера подписи полей в полосе есть (Добавлена … Оборудование): {tops_without:?}");
    assert!(even(&tops_without), "у карточки без номера строки «Интрасервис» нет — подписи идут одним шагом: {tops_without:?}");
}

/// Слева, где «Добавить заявку» на пустой доске: щёлкаем по сетке шагом 12 px (ближе — двойной щелчок) в области доски под шапкой;
/// быстрое добавление открылось — кнопка нажата по-настоящему.
fn add_button_opens_capture(k: &Kit) -> Option<(f32, f32)> {
    for y in (100..650).step_by(12) {
        for x in (20..1080).step_by(12) {
            k.app.capture.window().hide().unwrap();
            k.click(x as f32, y as f32);
            if k.app.capture.window().is_visible() {
                k.app.capture.window().hide().unwrap();
                return Some((x as f32, y as f32));
            }
        }
    }
    None
}

fn the_add_button_of_an_empty_board_is_pressed_for_real(_jobs: &Jobs) {
    let k = open("empty-click", "[]", None);
    assert!(k.app.window.get_board_empty(), "проверка сама: доска пуста");
    assert!(add_button_opens_capture(&k).is_some(), "щелчок по «Добавить заявку» на пустой доске открывает быстрое добавление");
}

fn an_empty_board_overlay_is_not_over_a_board_with_cards(_jobs: &Jobs) {
    let k = open("nonempty-click", TWO, None);
    assert!(!k.app.window.get_board_empty(), "проверка сама: на доске есть карточки");
    assert_eq!(
        add_button_opens_capture(&k),
        None,
        "на доске с карточками «Добавить заявку» нет — щелчки по доске быстрого добавления не открывают"
    );
}

/// Щелчок по телу карточки («Принтер», у неё есть ссылка) выбирает её и ничего не открывает; по месту ↗ у карточки без ссылки — тоже.
fn only_the_arrow_of_a_linked_card_opens_a_link(_jobs: &Jobs) {
    let k = open("card-body", BOARD_12, None);
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = opened.clone();
    k.app.use_opener(move |u| sink.borrow_mut().push(u.to_string()));
    // тело карточки «Принтер» (название), панель закрыта
    k.app.window.set_panel_open(false);
    k.click(60.0, 135.0);
    assert_eq!(k.app.window.get_selected_key(), A, "проверка сама: щелчок по названию попал в карточку «Принтер»");
    assert!(opened.borrow().is_empty(), "щелчок по телу карточки выбирает её, ссылку не открывает: {:?}", opened.borrow());
    // ↗ у «Принтера» — найти; у «Своей задачи» без ссылки на том же месте ничего нет
    let mut at = None;
    'scan: for y in (95..200).step_by(12) {
        for x in (20..280).step_by(12) {
            k.app.window.set_panel_open(false);
            k.click(x as f32, y as f32);
            if !opened.borrow().is_empty() {
                at = Some((x as f32, y as f32));
                break 'scan;
            }
        }
    }
    let (x, y) = at.expect("у карточки со ссылкой есть ↗");
    opened.borrow_mut().clear();
    k.click(550.0, 500.0);
    for dy in [-24.0f32, -12.0, 0.0, 12.0, 24.0] {
        for dx in [-12.0f32, 0.0, 12.0] {
            k.app.window.set_panel_open(false);
            k.click(x + dx, y + 88.0 + dy);
        }
    }
    assert!(
        opened.borrow().is_empty(),
        "у карточки «Своя задача» без ссылки там, где был бы ↗, ничего не открывается: {:?}",
        opened.borrow()
    );
}

type Section = (&'static str, fn(&Jobs));

#[test]
fn the_board_window_keys_and_empty_states() {
    let (windows, jobs) = common::window::install();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows.clone()));
    let sections: &[Section] = &[
        ("Esc в поле панели: панель остаётся, клавиши — доске", esc_in_a_panel_field_keeps_the_panel_and_returns_to_the_board),
        ("Esc в поиске: очистить, панель не тронута", esc_in_the_search_box_clears_it_and_leaves_the_panel),
        ("Esc на доске: закрыть панель, потом снять выбор", esc_closes_the_panel_then_deselects),
        ("Ctrl+F из поля панели", ctrl_f_from_a_panel_field_focuses_the_search),
        ("Ctrl+«а» из поля панели", ctrl_f_on_the_russian_layout_focuses_the_search),
        ("Ctrl+N из поля панели", ctrl_n_from_a_panel_field_opens_quick_capture),
        ("пустая доска и клавиша", an_empty_board_says_so_and_shows_the_hotkey_from_the_settings),
        ("клавиша следует за настройками", the_hotkey_text_follows_an_applied_settings_change),
        ("поиск без находок — не пустая доска", a_search_without_hits_is_not_an_empty_board),
        ("скрытая старая «Готово» — не пустая доска", a_hidden_old_done_card_still_makes_the_board_not_empty),
        ("«Входящих нет»", the_inbox_hint_is_for_an_inbox_with_no_cards_while_the_board_has_some),
        ("has-link", has_link_follows_the_url_of_a_card),
        ("↗ открывает свою ссылку", the_card_arrow_opens_its_own_link_not_the_selected_ones),
        ("без номера нет строки «Интрасервис»", the_panel_has_no_intraservice_row_for_a_card_without_a_number),
        ("«Добавить заявку» нажимается", the_add_button_of_an_empty_board_is_pressed_for_real),
        ("«Добавить заявку» только на пустой доске", an_empty_board_overlay_is_not_over_a_board_with_cards),
        ("щелчок по телу карточки ничего не открывает", only_the_arrow_of_a_linked_card_opens_a_link),
    ];
    let mut failed = Vec::new();
    for (name, run) in sections {
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "упали разделы окна ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
