//! Вид и работа доски как у C# (раунд 1.3.0, проверки 5–13): размеры и места — по доступным именам элементов. Образец —
//! `MainWindow.xaml`, `TicketPanel.xaml`, запись 1.3.0 в `docs/HISTORY.md`. Платформа Slint ставится раз на процесс —
//! один `#[test]`, разделы: у каждого свои `App` и окно.

mod common;
#[path = "common/look.rs"]
mod look;

use common::window::{Jobs, pump_until};
use look::{Rect, Role, click, click_at, drag, find, input_with, key, named, one, place, rect};
use slint::platform::Key;
use slint::{ComponentHandle, Model, ModelRc, PhysicalSize, VecModel};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::board::{Status, parse_tickets};
use ticketboard::intraservice::Client;
use ticketboard::{AttachmentData, CommentData, NoteData};

type Windows = Rc<RefCell<Vec<Rc<slint::platform::software_renderer::MinimalSoftwareWindow>>>>;

thread_local! {
    static WINDOWS: RefCell<Option<Windows>> = const { RefCell::new(None) };
}

struct Kit {
    app: App,
    dir: PathBuf,
    at: usize,
}

impl Kit {
    fn w(&self) -> &slint::Window {
        self.app.window.window()
    }

    fn size(&self, width: u32, height: u32) {
        WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow()[self.at].clone()).set_size(PhysicalSize::new(width, height));
        slint::platform::update_timers_and_animations();
    }

    fn select(&self, key: &str) {
        self.app.window.invoke_select(key.into());
        slint::platform::update_timers_and_animations();
    }

    fn selected(&self) -> String {
        self.app.window.get_selected_key().to_string()
    }

    fn column(&self, i: usize) -> Vec<String> {
        self.app.window.get_columns().row_data(i).unwrap().cards.iter().map(|c| c.key.to_string()).collect()
    }

    /// Порядок карточек колонки в `tickets.json` после записи.
    fn saved(&self, status: Status) -> Vec<String> {
        self.app.save_now();
        let all = parse_tickets(&std::fs::read_to_string(self.dir.join("tickets.json")).unwrap()).unwrap();
        all.into_iter().filter(|t| t.status == status).map(|t| t.id).collect()
    }

    fn col(&self, title: &str) -> Rect {
        place(&self.app.window, title, Role::List)
    }

    fn card(&self, label: &str) -> Rect {
        place(&self.app.window, label, Role::ListItem)
    }

    fn panel(&self) -> Rect {
        place(&self.app.window, "Заявка", Role::Complementary)
    }

    /// Фокус — доске: щелчок в пустой низ колонки «Готово».
    fn focus_board(&self) {
        let r = self.col("Готово");
        click_at(self.w(), r.x + r.w / 2.0, r.bottom() - 6.0);
    }

    fn key(&self, text: impl Into<slint::SharedString>) {
        key(self.w(), text, false);
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tb-rs-look-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Доска из этой папки, окно показано.
fn launch(dir: &Path, owner: bool, width: u32, height: u32) -> Kit {
    let at = WINDOWS.with(|w| w.borrow().as_ref().unwrap().borrow().len());
    let app = App::open(dir, owner).unwrap();
    let k = Kit { app, dir: dir.to_path_buf(), at };
    k.size(width, height);
    k.app.window.show().unwrap();
    k
}

fn open(name: &str, tickets: &str, settings: Option<&str>) -> Kit {
    let dir = folder(name);
    std::fs::write(dir.join("tickets.json"), tickets).unwrap();
    if let Some(s) = settings {
        std::fs::write(dir.join("settings.json"), s).unwrap();
    }
    launch(&dir, true, 1100, 720)
}

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// Карточка: номер в списке, название, колонка и прочие поля JSON (`, "X": …`).
fn card(n: u32, title: &str, status: &str, extra: &str) -> String {
    format!(r#"{{"Id": "{}", "Title": "{title}", "Status": "{status}"{extra}}}"#, id(n))
}

fn json(cards: &[String]) -> String {
    format!("[{}]", cards.join(","))
}

fn close(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() <= 0.5, "{what}: {a} вместо {b}");
}

const COLUMNS: [&str; 4] = ["Входящие", "В работе", "Ждёт ответа", "Готово"];
const PANEL_LABELS: [&str; 10] =
    ["Статус", "Приоритет", "Добавлена", "В колонке", "Интрасервис", "Инициатор", "Исполнители", "Сервис", "Категории", "Оборудование"];

// ---------- 5. название ----------

fn a_title_takes_at_most_two_lines(_: &Jobs) {
    let words = "принтер не печатает в кабинете триста пять ";
    let two = words.repeat(3);
    let six = words.repeat(14);
    let (two, six) = (two.trim(), six.trim());
    let cards = [card(1, "Принтер", "Inbox", ""), card(2, two, "InProgress", ""), card(3, six, "Waiting", "")];
    let k = open("title", &json(&cards), None);
    for width in [1100, 1920] {
        k.size(width, 720);
        let (a, b, c) = (k.card("Принтер"), k.card(two), k.card(six));
        assert!(b.h >= a.h + 10.0, "окно {width}: название в две строки выше однострочного: {} и {}", a.h, b.h);
        close(c.h, b.h, &format!("окно {width}: название в шесть строк — карточка не выше двухстрочной"));
    }
}

// ---------- 6. поля карточки в колонке ----------

fn a_card_stands_evenly_in_its_column_with_and_without_a_scrollbar(_: &Jobs) {
    let widths = [3u32, 30].map(|count| {
        let cards: Vec<String> = (1..=count).map(|n| card(n, &format!("Заявка {n}"), "Inbox", "")).collect();
        let k = open(&format!("even-{count}"), &json(&cards), None);
        let col = k.col("Входящие");
        let first = k.card("Заявка 1");
        close(first.x - col.x, col.right() - first.right(), &format!("карточек {count}: слева и справа от карточки поровну"));
        assert!(first.x >= col.x && first.right() <= col.right(), "карточка внутри колонки: {first:?}, колонка {col:?}");
        first.w
    });
    close(widths[1], widths[0], "с прокруткой карточка той же ширины, что без неё");
}

// ---------- 7. ширины окна ----------

const TOOLBAR: [(&str, Role); 7] = [
    ("Новая заявка", Role::Button),
    ("Поиск заявок", Role::Button),
    ("Импорт моих заявок", Role::Button),
    ("Обновить статусы (F5)", Role::Button),
    ("Настройки", Role::Button),
    ("Поиск по доске", Role::TextInput),
    ("Приоритет на доске", Role::Combobox),
];

fn overloaded_board(name: &str) -> Kit {
    let cards: Vec<String> = (1..=3).map(|n| card(n, &format!("Работа {n}"), "InProgress", "")).collect();
    open(name, &json(&cards), Some(r#"{"WipLimit": 1}"#))
}

fn the_toolbar_fits_every_window_width(_: &Jobs) {
    let k = overloaded_board("toolbar");
    let nav = |w: u32| {
        let r = place(&k.app.window, "Панель кнопок", Role::Navigation);
        close(r.y, 0.0, "панель кнопок — сверху окна");
        close(r.h, 48.0, "высота панели кнопок");
        close(r.x, 0.0, "панель кнопок — от левого края");
        close(r.w, w as f32, "панель кнопок — во всю ширину");
    };
    k.size(1920, 720);
    let wide: Vec<f32> = TOOLBAR[..5].iter().map(|(n, r)| place(&k.app.window, n, *r).w).collect();
    for name in ["Импорт моих заявок", "Обновить статусы (F5)", "Настройки"] {
        let r = place(&k.app.window, name, Role::Button);
        close(r.w, 32.0, &format!("значок «{name}» — 32 в ширину"));
        close(r.h, 32.0, &format!("значок «{name}» — 32 в высоту"));
    }
    for width in [960u32, 1100, 1280, 1920] {
        k.size(width, 720);
        for open_panel in [false, true] {
            k.select(&if open_panel { id(1) } else { String::new() });
            k.app.window.set_panel_open(open_panel);
            slint::platform::update_timers_and_animations();
            let at = format!("окно {width}, панель {}", if open_panel { "открыта" } else { "закрыта" });
            nav(width);
            let all: Vec<(&str, Rect)> = TOOLBAR.iter().map(|(n, r)| (*n, place(&k.app.window, n, *r))).collect();
            for (i, (name, r)) in all.iter().enumerate() {
                assert!(
                    r.x >= 0.0 && r.right() <= width as f32 + 0.5 && r.y >= 0.0 && r.bottom() <= 48.5,
                    "{at}: «{name}» вне панели: {r:?}"
                );
                for (other, o) in &all[i + 1..] {
                    assert!(!r.overlaps(o), "{at}: «{name}» {r:?} налез на «{other}» {o:?}");
                }
            }
            for (i, w) in wide.iter().enumerate() {
                close(all[i].1.w, *w, &format!("{at}: кнопка «{}» — целиком", all[i].0));
            }
        }
    }
}

fn the_columns_are_equal_and_twelve_apart(_: &Jobs) {
    let k = overloaded_board("columns");
    for width in [960u32, 1100, 1280, 1920] {
        k.size(width, 720);
        for open_panel in [false, true] {
            k.select(&if open_panel { id(1) } else { String::new() });
            k.app.window.set_panel_open(open_panel);
            slint::platform::update_timers_and_animations();
            let at = format!("окно {width}, панель {}", if open_panel { "открыта" } else { "закрыта" });
            let cols = COLUMNS.map(|t| k.col(t));
            close(cols[0].x, 16.0, &format!("{at}: поле доски слева"));
            for (i, pair) in cols.windows(2).enumerate() {
                assert!((pair[1].w - pair[0].w).abs() <= 1.0, "{at}: колонки «{}» и «{}» разной ширины", COLUMNS[i], COLUMNS[i + 1]);
                assert!(
                    (pair[1].x - pair[0].right() - 12.0).abs() <= 1.0,
                    "{at}: между колонками {} вместо 12",
                    pair[1].x - pair[0].right()
                );
            }
            assert!(cols[3].right() <= width as f32 + 0.5, "{at}: «Готово» вышла за окно: {:?}", cols[3]);
            if !open_panel {
                close(cols[3].right(), width as f32 - 16.0, &format!("{at}: поле доски справа"));
            }
        }
    }
}

fn a_column_header_stays_inside_its_column(_: &Jobs) {
    let k = overloaded_board("headers");
    for width in [960u32, 1100, 1280, 1920] {
        k.size(width, 720);
        for open_panel in [false, true] {
            k.select(&if open_panel { id(1) } else { String::new() });
            k.app.window.set_panel_open(open_panel);
            slint::platform::update_timers_and_animations();
            let at = format!("окно {width}, панель {}", if open_panel { "открыта" } else { "закрыта" });
            for (i, title) in COLUMNS.into_iter().enumerate() {
                let col = k.col(title);
                let in_header = |r: &Rect| r.x >= col.x - 0.5 && r.x < col.right() && r.y >= col.y - 0.5 && r.y < col.y + 40.0;
                let header = |name: &str, role: Option<Role>| -> Vec<Rect> {
                    let found = match role {
                        Some(role) => find(&k.app.window, name, role),
                        None => named(&k.app.window, name),
                    };
                    found.iter().map(rect).filter(in_header).collect()
                };
                let mut parts = vec![("название", header(title, Some(Role::Text)))];
                let count = k.app.window.get_columns().row_data(i).unwrap().count.to_string();
                parts.push(("счётчик", header(&count, Some(Role::Text))));
                if i == 1 {
                    parts.push(("перегруз", header("перегруз", None)));
                }
                if i == 3 {
                    parts.push(("подсказка «Готово»", header("скрыты >7 д", Some(Role::Button))));
                }
                let mut boxes = Vec::new();
                for (what, rects) in &parts {
                    assert!(!rects.is_empty(), "{at}: в шапке «{title}» нет: {what}");
                    // значок и слово «перегруз» — одна часть шапки
                    let x = rects.iter().map(|r| r.x).fold(f32::MAX, f32::min);
                    let y = rects.iter().map(|r| r.y).fold(f32::MAX, f32::min);
                    let right = rects.iter().map(|r| r.right()).fold(0.0, f32::max);
                    let bottom = rects.iter().map(|r| r.bottom()).fold(0.0, f32::max);
                    boxes.push((*what, Rect { x, y, w: right - x, h: bottom - y }));
                }
                for (n, (what, r)) in boxes.iter().enumerate() {
                    assert!(r.right() <= col.right() + 0.5, "{at}: «{title}», {what} вышло за колонку: {r:?}, колонка {col:?}");
                    for (other, o) in &boxes[n + 1..] {
                        assert!(!r.overlaps(o), "{at}: «{title}», {what} {r:?} налезло на {other} {o:?}");
                    }
                }
            }
        }
    }
}

fn the_done_hint_is_a_button_that_shows_the_old_ones(_: &Jobs) {
    let old = card(1, "Давно сделано", "Done", r#", "CompletedAt": "2025-01-01T00:00:00+03:00""#);
    let k = open("hint", &json(&[old]), None);
    assert!(k.column(3).is_empty(), "проверка сама: старая «Готово» скрыта");
    click(k.w(), &k.app.window, "скрыты >7 д", Role::Button);
    assert_eq!(k.column(3), [id(1)], "щелчок по «скрыты >7 д» показывает старые");
    click(k.w(), &k.app.window, "видны все", Role::Button);
    assert!(k.column(3).is_empty(), "и снова прячет");
}

// ---------- карточка ----------

fn a_card_is_named_by_number_and_title_and_says_it_is_selected(_: &Jobs) {
    let cards = [
        card(1, "Принтер", "Inbox", r#", "IntraserviceId": 702180, "Url": "https://hd.example/Task/View/702180""#),
        card(2, "Своя задача", "Inbox", ""),
    ];
    let k = open("card-name", &json(&cards), None);
    let chosen = |label: &str| one(&k.app.window, label, Role::ListItem).accessible_item_selected() == Some(true);
    assert!(!chosen("#702180 Принтер") && !chosen("Своя задача"), "ничего не выбрано");
    click(k.w(), &k.app.window, "#702180 Принтер", Role::ListItem);
    assert_eq!(k.selected(), id(1), "щелчок по карточке выбирает её");
    assert!(chosen("#702180 Принтер") && !chosen("Своя задача"), "выбранной названа только она");
    let links: Vec<Rect> = find(&k.app.window, "Открыть в Интрасервисе", Role::Button).iter().map(rect).collect();
    for (label, want) in [("#702180 Принтер", 1), ("Своя задача", 0)] {
        let r = k.card(label);
        let inside: Vec<&Rect> = links.iter().filter(|l| r.holds(l.centre().0, l.centre().1)).collect();
        assert_eq!(inside.len(), want, "кнопка «Открыть в Интрасервисе» на карточке «{label}» — только у карточки со ссылкой");
        for l in inside {
            close(l.w, 24.0, "кнопка открытия — 24 в ширину");
            close(l.h, 24.0, "кнопка открытия — 24 в высоту");
        }
    }
}

// ---------- 8. кнопки-значки ----------

fn server() -> String {
    common::route(|p| match p {
        p if p.starts_with("/api/task?") => common::Reply::json(r#"{"Tasks":[{"Id":702190,"Name":"c"}]}"#),
        p if p.starts_with("/api/task/") => common::Reply::json(r#"{"Task":{"Id":702180,"Name":"a","StatusName":"В работе"}}"#),
        "/api/taskstatus" => common::Reply::json(r#"[{"Id":28,"Name":"Закрыта","IsFinal":true}]"#),
        "/api/user?getcurrentuserinfo=true" => common::Reply::json(r#"{"Id":1,"Name":"Я"}"#),
        _ => common::Reply::new(404, "text/plain", "мимо"),
    })
    .0
}

fn connected(name: &str) -> Kit {
    let k = open(name, &json(&[card(1, "a", "Inbox", r#", "IntraserviceId": 702180"#)]), None);
    k.app.use_client(Some(Client::new(&server(), "me", "p", Duration::from_secs(10))));
    k
}

fn the_import_button_imports(jobs: &Jobs) {
    let k = connected("btn-import");
    click(k.w(), &k.app.window, "Импорт моих заявок", Role::Button);
    assert!(k.app.window.get_importing(), "щелчок по значку импорта начал импорт");
    pump_until(jobs, || !k.app.window.get_importing());
    assert_eq!(k.app.window.get_dialog_heading(), "Импорт моих заявок");
}

fn the_refresh_button_refreshes(jobs: &Jobs) {
    let k = connected("btn-refresh");
    click(k.w(), &k.app.window, "Обновить статусы (F5)", Role::Button);
    assert!(k.app.window.get_refreshing(), "щелчок по значку F5 начал обновление");
    pump_until(jobs, || !k.app.window.get_refreshing());
}

fn the_search_button_opens_the_search_window(_: &Jobs) {
    let k = open("btn-search", "[]", None);
    assert!(!k.app.finder.window().is_visible());
    click(k.w(), &k.app.window, "Поиск заявок", Role::Button);
    assert!(k.app.finder.window().is_visible(), "«Поиск заявок» открывает окно поиска");
}

fn the_settings_button_opens_the_settings_window(_: &Jobs) {
    let k = open("btn-settings", "[]", None);
    assert!(!k.app.settings.window().is_visible());
    click(k.w(), &k.app.window, "Настройки", Role::Button);
    assert!(k.app.settings.window().is_visible(), "значок настроек открывает окно настроек");
}

fn the_new_ticket_button_opens_quick_capture(_: &Jobs) {
    let k = open("btn-new", "[]", None);
    assert!(!k.app.capture.window().is_visible());
    click(k.w(), &k.app.window, "Новая заявка", Role::Button);
    assert!(k.app.capture.window().is_visible(), "«+ Заявка» открывает быстрое добавление");
}

fn a_busy_import_or_refresh_disables_its_button(_: &Jobs) {
    let k = open("btn-busy", "[]", None);
    let enabled = |name: &str| one(&k.app.window, name, Role::Button).accessible_enabled() != Some(false);
    let both = || (enabled("Импорт моих заявок"), enabled("Обновить статусы (F5)"));
    assert_eq!(both(), (true, true), "свободны — доступны");
    k.app.window.set_importing(true);
    assert_eq!(both(), (false, true), "идёт импорт — его значок недоступен");
    k.app.window.set_importing(false);
    k.app.window.set_refreshing(true);
    assert_eq!(both(), (true, false), "идёт F5 — его значок недоступен");
}

// ---------- 9. уже 1100 — панель поверх доски ----------

fn overlay_board(name: &str) -> Kit {
    let mut cards: Vec<String> = (1..=5).map(|n| card(n, &format!("Входящая {n}"), "Inbox", "")).collect();
    cards.push(card(6, "Работа", "InProgress", ""));
    open(name, &json(&cards), None)
}

fn a_narrow_window_puts_the_panel_over_the_board(_: &Jobs) {
    let k = overlay_board("overlay");
    k.size(1099, 720);
    let closed = COLUMNS.map(|t| k.col(t));
    k.select(&id(6));
    assert!(k.app.window.get_panel_open());
    assert_eq!(COLUMNS.map(|t| k.col(t)), closed, "окно 1099: колонки те же с панелью и без");
    let p = k.panel();
    close(p.right(), 1099.0, "панель — у правого края");
    assert!(p.y >= 47.5 && p.y <= 49.5, "панель — от панели кнопок вниз: {p:?}");
    close(p.bottom(), 720.0, "панель — до низа окна");
}

fn a_click_beside_the_overlay_panel_closes_it_and_picks_nothing(_: &Jobs) {
    let k = overlay_board("scrim");
    k.size(1099, 720);
    // карточка «Входящих», что ближе всего к (200, 300)
    let y = (1..=5)
        .map(|n| k.card(&format!("Входящая {n}")).centre().1)
        .min_by(|a, b| (a - 300.0).abs().total_cmp(&(b - 300.0).abs()))
        .unwrap();
    assert!((y - 300.0).abs() < 80.0, "проверка сама: у точки (200, 300) есть карточка");
    k.select(&id(6));
    let p = k.panel();
    click_at(k.w(), p.x + 4.0, p.y + p.h / 2.0);
    assert!(k.app.window.get_panel_open(), "щелчок по пустому месту панели её не закрывает");
    assert_eq!(k.selected(), id(6));
    click_at(k.w(), 200.0, y);
    assert!(!k.app.window.get_panel_open(), "щелчок мимо панели (по затемнению) закрывает её");
    assert_eq!(k.selected(), id(6), "карточка под затемнением не выбирается, выбранная остаётся");
}

fn from_1100_the_board_shrinks_beside_the_panel(_: &Jobs) {
    let k = overlay_board("beside");
    let closed = k.col("Входящие");
    k.select(&id(6));
    let p = k.panel();
    assert!(k.col("Входящие").w < closed.w - 20.0, "окно 1100: колонки сжимаются, когда панель открыта");
    for t in COLUMNS {
        assert!(k.col(t).right() <= p.x + 0.5, "панель не накрывает «{t}»: {:?}, панель {p:?}", k.col(t));
    }
    click(k.w(), &k.app.window, "Входящая 2", Role::ListItem);
    assert_eq!(k.selected(), id(2), "щелчок по другой карточке выбирает её");
    assert!(k.app.window.get_panel_open());
}

fn the_panel_is_thirty_percent_of_the_window_between_380_and_560(_: &Jobs) {
    let k = overlay_board("panel-width");
    k.select(&id(6));
    for (width, want) in [(1099, 380.0), (1100, 380.0), (1200, 380.0), (1600, 480.0), (1920, 560.0), (2560, 560.0)] {
        k.size(width, 720);
        let p = k.panel();
        close(p.w, want, &format!("окно {width}: ширина панели"));
        close(p.right(), width as f32, &format!("окно {width}: панель у правого края"));
    }
}

// ---------- 10. поля панели ----------

/// Какие подписи полей есть в панели, сверху вниз по списку `PANEL_LABELS`: (подпись, y).
fn panel_labels(k: &Kit) -> Vec<(&'static str, f32)> {
    let p = k.panel();
    PANEL_LABELS
        .iter()
        .filter_map(|l| find(&k.app.window, l, Role::Text).iter().map(rect).find(|r| r.x >= p.x - 0.5).map(|r| (*l, r.y)))
        .collect()
}

const SERVER_BUTTONS: [&str; 3] = ["Обновить из Интрасервиса", "В базу знаний", "Спросить базу знаний"];

fn panel_of(name: &str, extra: &str) -> Kit {
    let k = open(name, &json(&[card(1, "Принтер", "Inbox", extra)]), None);
    k.size(1100, 1600);
    k.select(&id(1));
    k
}

fn a_card_with_only_a_number_has_no_empty_rows(_: &Jobs) {
    let k = panel_of("rows-number", r#", "IntraserviceId": 702180"#);
    let shown: Vec<&str> = panel_labels(&k).iter().map(|l| l.0).collect();
    assert_eq!(
        shown,
        ["Статус", "Приоритет", "Добавлена", "В колонке", "Интрасервис", "Исполнители"],
        "строки без значений не показываются"
    );
    for b in SERVER_BUTTONS {
        one(&k.app.window, b, Role::Button);
    }
}

fn a_card_without_a_number_has_nothing_from_the_server(_: &Jobs) {
    let k = panel_of("rows-own", "");
    let shown: Vec<&str> = panel_labels(&k).iter().map(|l| l.0).collect();
    assert_eq!(shown, ["Статус", "Приоритет", "Добавлена", "В колонке"], "без номера нет ни «Интрасервиса», ни «Исполнителей»");
    for b in SERVER_BUTTONS {
        assert!(named(&k.app.window, b).is_empty(), "без номера кнопки «{b}» нет");
    }
}

fn a_full_card_shows_every_row_in_order(_: &Jobs) {
    let k = panel_of(
        "rows-full",
        r#", "IntraserviceId": 702180, "ExternalStatus": "Открыта", "Creator": "Петрова А.", "CreatorPosition": "бухгалтер", "CreatorPhone": "123",
           "Executors": "Иванов И.", "ExecutorGroup": "Поддержка", "Service": "Печать", "TaskType": "Инцидент", "Categories": "Оргтехника", "Assets": "Принтер HP""#,
    );
    let shown = panel_labels(&k);
    assert_eq!(shown.iter().map(|l| l.0).collect::<Vec<_>>(), PANEL_LABELS, "есть все строки");
    assert!(shown.windows(2).all(|p| p[0].1 < p[1].1), "и идут сверху вниз в этом порядке: {shown:?}");
}

// ---------- кнопки панели по именам ----------

/// Щелчок по кнопке панели; что вызвано — в список.
fn heard() -> (Rc<RefCell<Vec<String>>>, impl Fn(&str) + Clone + 'static) {
    let list = Rc::new(RefCell::new(Vec::new()));
    let sink = list.clone();
    (list, move |what: &str| sink.borrow_mut().push(what.to_string()))
}

fn the_panel_closes_by_its_button(_: &Jobs) {
    let k = panel_of("panel-close", "");
    click(k.w(), &k.app.window, "Закрыть панель", Role::Button);
    assert!(!k.app.window.get_panel_open(), "«Закрыть панель» закрывает");
    assert_eq!(k.selected(), id(1), "карточка остаётся выбранной");
}

fn the_priority_of_the_panel_is_three_radio_buttons(_: &Jobs) {
    let k = panel_of("panel-prio", r#", "Priority": "Low""#);
    let checked = |name: &str| one(&k.app.window, name, Role::RadioButton).accessible_checked() == Some(true);
    let all = || ["Низкий", "Средний", "Высокий"].map(&checked);
    assert_eq!(all(), [true, false, false]);
    click(k.w(), &k.app.window, "Высокий", Role::RadioButton);
    assert_eq!(k.app.window.get_panel().priority_level, 2, "щелчок по «Высокий» ставит приоритет");
    assert_eq!(all(), [false, false, true]);
}

fn the_server_buttons_call_their_own_actions(_: &Jobs) {
    let k = panel_of("panel-server", r#", "IntraserviceId": 702180"#);
    let (got, hear) = heard();
    let h = hear.clone();
    k.app.window.on_sync(move || h("sync"));
    let h = hear.clone();
    k.app.window.on_export_to_base(move || h("export"));
    k.app.window.on_ask_base(move || hear("ask"));
    k.app.window.set_can_sync(true);
    for b in SERVER_BUTTONS {
        click(k.w(), &k.app.window, b, Role::Button);
    }
    assert_eq!(*got.borrow(), ["sync", "export", "ask"]);
}

fn attachment_and_note_buttons_are_named(_: &Jobs) {
    let k = panel_of("panel-files", "");
    let files = ["а.txt", "б.txt"].map(|n| AttachmentData { name: n.into(), size: "1 КБ".into(), status: "".into(), busy: false });
    k.app.window.set_attachments(ModelRc::new(VecModel::from(files.to_vec())));
    let notes = vec![NoteData { id: "n1".into(), when: "01.01 10:00".into(), text: "позвонить".into() }];
    k.app.window.set_notes(ModelRc::new(VecModel::from(notes)));
    let (got, hear) = heard();
    let h = hear.clone();
    k.app.window.on_open_attachment(move |i| h(&format!("open {i}")));
    let h = hear.clone();
    k.app.window.on_save_attachment(move |i| h(&format!("save {i}")));
    k.app.window.on_delete_note(move |n| hear(&format!("note {n}")));
    slint::platform::update_timers_and_animations();
    for name in ["Открыть: б.txt", "Сохранить: а.txt", "Удалить заметку"] {
        click(k.w(), &k.app.window, name, Role::Button);
    }
    assert_eq!(*got.borrow(), ["open 1", "save 0", "note n1"]);
}

fn conversation_and_delete_buttons_are_named(_: &Jobs) {
    let k = panel_of("panel-talk", r#", "IntraserviceId": 702180"#);
    let (got, hear) = heard();
    let h = hear.clone();
    k.app.window.on_refresh_comments(move || h("refresh"));
    let h = hear.clone();
    k.app.window.on_toggle_all_events(move || h("all"));
    k.app.window.on_delete_card(move || hear("delete"));
    k.app.window.set_can_sync(true);
    k.app.window.set_comments(ModelRc::new(VecModel::<CommentData>::default()));
    k.app.window.set_hidden_events(3);
    slint::platform::update_timers_and_animations();
    click(k.w(), &k.app.window, "Обновить переписку", Role::Button);
    click(k.w(), &k.app.window, "Показать все события (3)", Role::Button);
    k.app.window.set_show_all_events(true);
    slint::platform::update_timers_and_animations();
    one(&k.app.window, "Скрыть записи без комментария", Role::Button);
    click(k.w(), &k.app.window, "Удалить с доски", Role::Button);
    assert_eq!(*got.borrow(), ["refresh", "all", "delete"]);
}

// ---------- 11. стрелки ----------

/// «Входящие» пусты; в работе 1, 2, 3; в «Ждёт ответа» — 4.
fn arrows_board(name: &str) -> Kit {
    let cards = [
        card(1, "Первая", "InProgress", ""),
        card(2, "Вторая", "InProgress", ""),
        card(3, "Третья", "InProgress", ""),
        card(4, "Другая", "Waiting", ""),
    ];
    let k = open(name, &json(&cards), None);
    k.focus_board();
    k
}

fn down_up_home_and_end_walk_the_column(_: &Jobs) {
    let k = arrows_board("walk");
    k.select(&id(1));
    for (name, key, want) in [
        ("вверх у первой — на месте", Key::UpArrow, 1),
        ("вниз — следующая", Key::DownArrow, 2),
        ("вниз ещё", Key::DownArrow, 3),
        ("вниз у последней — на месте", Key::DownArrow, 3),
        ("вверх — предыдущая", Key::UpArrow, 2),
        ("Home — первая", Key::Home, 1),
        ("End — последняя", Key::End, 3),
    ] {
        k.key(key);
        assert_eq!(k.selected(), id(want), "{name}");
    }
}

fn an_arrow_without_a_selection_starts_at_the_first_card_and_opens_the_panel(_: &Jobs) {
    for (name, key) in [("вниз", Key::DownArrow), ("вверх", Key::UpArrow), ("Home", Key::Home), ("End", Key::End)] {
        let k = arrows_board("walk-none");
        assert_eq!(k.selected(), "", "проверка сама: ничего не выбрано");
        assert!(!k.app.window.get_panel_open());
        k.key(key);
        assert_eq!(k.selected(), id(1), "{name}: без выбора — первая карточка первой непустой колонки");
        assert!(k.app.window.get_panel_open(), "{name}: выбор стрелкой открывает панель, как щелчок");
    }
}

fn an_arrow_opens_a_closed_panel(_: &Jobs) {
    let k = arrows_board("walk-panel");
    k.select(&id(1));
    k.app.window.set_panel_open(false);
    k.key(Key::DownArrow);
    assert_eq!(k.selected(), id(2));
    assert!(k.app.window.get_panel_open(), "выбор стрелкой открывает панель");
}

fn arrows_skip_cards_the_search_hides(_: &Jobs) {
    let cards = [card(1, "Альфа", "InProgress", ""), card(2, "Бета", "InProgress", ""), card(3, "Альфа два", "InProgress", "")];
    let k = open("walk-filtered", &json(&cards), None);
    k.focus_board();
    k.app.window.invoke_filter_text("Альфа".into());
    k.select(&id(1));
    k.key(Key::DownArrow);
    assert_eq!(k.selected(), id(3), "спрятанная поиском «Бета» пропущена");
}

fn home_and_end_bring_the_card_into_view(_: &Jobs) {
    let cards: Vec<String> = (1..=30).map(|n| card(n, &format!("Заявка {n}"), "Inbox", "")).collect();
    let k = open("walk-scroll", &json(&cards), None);
    k.focus_board();
    // уехавшую за край карточку поиск по именам не отдаёт совсем
    let inside = |label: &str| {
        let col = k.col("Входящие");
        find(&k.app.window, label, Role::ListItem).iter().map(rect).any(|c| c.y >= col.y + 24.0 && c.bottom() <= col.bottom() + 0.5)
    };
    // колонка прокручивается следующим шагом цикла событий
    let brought = |label: &str| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !inside(label) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        }
        inside(label)
    };
    assert!(!inside("Заявка 30"), "проверка сама: последняя карточка ниже видимого");
    k.select(&id(1));
    k.key(Key::End);
    assert_eq!(k.selected(), id(30));
    assert!(brought("Заявка 30"), "End: последняя карточка подведена под глаза");
    k.key(Key::Home);
    assert_eq!(k.selected(), id(1));
    assert!(brought("Заявка 1"), "Home: первая снова видна");
}

const ARROWS: [Key; 4] = [Key::DownArrow, Key::UpArrow, Key::Home, Key::End];

fn arrows_in_the_search_box_do_not_pick_cards(_: &Jobs) {
    let k = arrows_board("walk-search");
    k.select(&id(2));
    click(k.w(), &k.app.window, "Поиск по доске", Role::TextInput);
    for a in ARROWS {
        k.key(a);
    }
    assert_eq!(k.selected(), id(2), "в поиске стрелки выбор не меняют");
    k.key("щ");
    assert_eq!(k.app.window.get_search_text(), "щ", "проверка сама: фокус был в поиске");
}

fn arrows_in_a_panel_field_do_not_pick_cards(_: &Jobs) {
    let k = arrows_board("walk-title");
    k.select(&id(2));
    let (x, y) = input_with(&k.app.window, "Вторая").centre();
    click_at(k.w(), x, y);
    for a in ARROWS {
        k.key(a);
    }
    assert_eq!(k.selected(), id(2), "в поле названия стрелки выбор не меняют");
    k.key("щ");
    assert!(k.app.window.get_title_text().contains('щ'), "проверка сама: фокус был в названии");
    k.focus_board();
    k.key(Key::Home);
    assert_eq!(k.selected(), id(1), "вне поля стрелки снова выбирают");
}

fn arrows_under_a_question_do_nothing(_: &Jobs) {
    let k = arrows_board("walk-dialog");
    k.select(&id(2));
    key(k.w(), Key::Delete, true);
    assert!(k.app.window.get_dialog_open(), "проверка сама: Ctrl+Del спросил");
    for a in ARROWS {
        k.key(a);
    }
    assert_eq!(k.selected(), id(2), "под вопросом стрелки выбор не меняют");
    assert!(k.app.window.get_dialog_open());
    k.key(Key::Escape);
    k.key(Key::Home);
    assert_eq!(k.selected(), id(1), "вопрос закрыт — стрелки снова выбирают");
}

fn left_and_right_still_move_the_card(_: &Jobs) {
    let k = arrows_board("walk-move");
    k.select(&id(2));
    k.key(Key::RightArrow);
    assert!(k.column(2).contains(&id(2)), "→ переносит карточку вправо: {:?}", k.column(2));
    k.key(Key::LeftArrow);
    assert!(k.column(1).contains(&id(2)), "← обратно: {:?}", k.column(1));
}

// ---------- 12. перенос мышью на место ----------

fn drag_cards() -> String {
    let cards: Vec<String> = ["a", "b", "c", "d", "e", "f"]
        .iter()
        .enumerate()
        .map(|(i, t)| card(i as u32 + 1, t, if i < 3 { "Inbox" } else { "InProgress" }, ""))
        .collect();
    json(&cards)
}

fn ids(n: &[u32]) -> Vec<String> {
    n.iter().map(|&n| id(n)).collect()
}

/// Середина карточки, верхняя или нижняя четверть — `part` от её высоты.
fn at(k: &Kit, label: &str, part: f32) -> (f32, f32) {
    let r = k.card(label);
    (r.x + r.w / 2.0, r.y + r.h * part)
}

#[track_caller]
fn check_order(k: &Kit, column: usize, status: Status, want: &[u32], what: &str) {
    assert_eq!(k.column(column), ids(want), "{what}");
    assert_eq!(k.saved(status), ids(want), "{what}: и в tickets.json");
}

fn a_drop_on_the_upper_half_puts_the_card_before(_: &Jobs) {
    let k = open("drag-before", &drag_cards(), None);
    drag(k.w(), at(&k, "a", 0.5), at(&k, "e", 0.25));
    check_order(&k, 1, Status::InProgress, &[4, 1, 5, 6], "брошенная на верхнюю половину второй — перед ней");
    check_order(&k, 0, Status::Inbox, &[2, 3], "из «Входящих» ушла");
}

fn a_drop_below_the_last_card_puts_it_last(_: &Jobs) {
    let k = open("drag-last", &drag_cards(), None);
    let (x, y) = at(&k, "f", 1.0);
    drag(k.w(), at(&k, "a", 0.5), (x, y + 30.0));
    check_order(&k, 1, Status::InProgress, &[4, 5, 6, 1], "брошенная ниже последней — в конец");
}

fn cards_are_reordered_inside_a_column(_: &Jobs) {
    let k = open("drag-within", &drag_cards(), None);
    drag(k.w(), at(&k, "a", 0.5), at(&k, "c", 0.75));
    check_order(&k, 0, Status::Inbox, &[2, 3, 1], "вниз по своей колонке");
    drag(k.w(), at(&k, "a", 0.5), at(&k, "b", 0.25));
    check_order(&k, 0, Status::Inbox, &[1, 2, 3], "вверх по своей колонке");
}

fn a_drop_on_its_own_place_changes_nothing(_: &Jobs) {
    let k = open("drag-own", &drag_cards(), None);
    let from = at(&k, "b", 0.5);
    drag(k.w(), from, (from.0, from.1 + 8.0));
    drag(k.w(), from, from);
    assert_eq!(k.column(0), ids(&[1, 2, 3]), "на своё место — порядок прежний");
    assert!(!k.app.dirty(), "и писать нечего");
    drag(k.w(), at(&k, "b", 0.5), at(&k, "a", 0.25));
    assert_eq!(k.column(0), ids(&[2, 1, 3]), "проверка сама: перетаскивание тут работает");
}

fn a_read_only_board_does_not_move_cards(_: &Jobs) {
    let dir = folder("drag-ro");
    std::fs::write(dir.join("tickets.json"), drag_cards()).unwrap();
    let k = launch(&dir, false, 1100, 720);
    drag(k.w(), at(&k, "a", 0.5), at(&k, "e", 0.25));
    assert_eq!(k.column(0), ids(&[1, 2, 3]), "только чтение: «Входящие» как были");
    assert_eq!(k.column(1), ids(&[4, 5, 6]), "и «В работе»");
}

// ---------- 13. строка внизу и «Настройки» ----------

fn lines_with(k: &Kit, text: &str) -> usize {
    find(&k.app.window, text, Role::Text).len()
}

fn a_healthy_board_has_no_status_line(_: &Jobs) {
    let k = open("status-ok", &drag_cards(), None);
    let notice = k.app.window.get_notice().to_string();
    assert_eq!(lines_with(&k, &notice), 0, "всё в порядке — строки «{notice}» внизу нет");
    assert!(look::texts_starting(&k.app.window, "Доска — ").is_empty(), "и никакой другой «Доска — …»");
    assert!(look::texts_starting(&k.app.window, "exe ").is_empty(), "цифр на доске нет");
}

fn a_read_only_board_says_why_at_the_bottom(_: &Jobs) {
    let dir = folder("status-ro");
    std::fs::write(dir.join("tickets.json"), drag_cards()).unwrap();
    let k = launch(&dir, false, 1100, 720);
    let notice = k.app.window.get_notice().to_string();
    assert!(notice.contains("только для чтения"), "{notice}");
    assert_eq!(lines_with(&k, &notice), 1, "доска только для чтения — строка видна");
}

fn a_failed_save_shows_the_line_until_it_succeeds(_: &Jobs) {
    let k = open("status-save", &drag_cards(), None);
    std::fs::remove_file(k.dir.join("tickets.json")).unwrap();
    std::fs::create_dir(k.dir.join("tickets.json")).unwrap();
    k.select(&id(1));
    k.app.window.invoke_edit_title("новое".into());
    k.app.save_now();
    let notice = k.app.window.get_notice().to_string();
    assert!(notice.starts_with("tickets.json не записан"), "{notice}");
    assert_eq!(lines_with(&k, &notice), 1, "сбой записи — строка видна");
    std::fs::remove_dir(k.dir.join("tickets.json")).unwrap();
    k.app.window.invoke_edit_title("новее".into());
    k.app.save_now();
    let notice = k.app.window.get_notice().to_string();
    assert_eq!(lines_with(&k, &notice), 0, "записалось — строки «{notice}» снова нет");
}

fn broken_settings_show_the_line(_: &Jobs) {
    let k = open("status-settings", "[]", Some("{ \"WipLimit\": "));
    let notice = k.app.window.get_notice().to_string();
    assert!(notice.starts_with("settings.json испорчен"), "{notice}");
    assert_eq!(lines_with(&k, &notice), 1, "беда с данными — строка видна");
}

fn the_settings_window_shows_the_version_and_the_numbers(_: &Jobs) {
    let k = open("about", "[]", None);
    k.app.mark_shown();
    k.app.window.invoke_open_settings();
    let start = format!("TicketBoard {}", env!("CARGO_PKG_VERSION"));
    let lines = look::texts_starting(&k.app.settings, &start);
    assert!(!lines.is_empty(), "в «Настройках» нет строки «{start} …»");
    let line = &lines[0];
    let exe = ticketboard::metrics::exe_size().map(ticketboard::metrics::megabytes).unwrap();
    assert!(line.contains(&format!("exe {exe}")), "размер exe: {line}");
    if ticketboard::metrics::memory().is_some() {
        assert!(line.contains("память "), "память: {line}");
    }
    assert!(line.contains("окно на экране через"), "запуск: {line}");
}

type Section = (&'static str, fn(&Jobs));

#[test]
fn the_board_looks_and_works_like_csharps() {
    let (windows, jobs) = common::window::install();
    WINDOWS.with(|w| *w.borrow_mut() = Some(windows.clone()));
    let sections: &[Section] = &[
        ("5. название — не больше двух строк", a_title_takes_at_most_two_lines),
        ("6. карточка в колонке ровно", a_card_stands_evenly_in_its_column_with_and_without_a_scrollbar),
        ("7. панель кнопок на всех ширинах", the_toolbar_fits_every_window_width),
        ("7. колонки равны, между ними 12", the_columns_are_equal_and_twelve_apart),
        ("7. шапка колонки внутри колонки", a_column_header_stays_inside_its_column),
        ("7. подсказка «Готово» — кнопка", the_done_hint_is_a_button_that_shows_the_old_ones),
        ("карточка: имя, выбор, кнопка ссылки", a_card_is_named_by_number_and_title_and_says_it_is_selected),
        ("8. значок импорта", the_import_button_imports),
        ("8. значок F5", the_refresh_button_refreshes),
        ("8. «Поиск заявок»", the_search_button_opens_the_search_window),
        ("8. значок настроек", the_settings_button_opens_the_settings_window),
        ("8. «+ Заявка»", the_new_ticket_button_opens_quick_capture),
        ("8. занятые значки недоступны", a_busy_import_or_refresh_disables_its_button),
        ("9. 1099: панель поверх доски", a_narrow_window_puts_the_panel_over_the_board),
        ("9. щелчок по затемнению закрывает панель", a_click_beside_the_overlay_panel_closes_it_and_picks_nothing),
        ("9. 1100: доска сжимается", from_1100_the_board_shrinks_beside_the_panel),
        ("9. ширина панели 380–560", the_panel_is_thirty_percent_of_the_window_between_380_and_560),
        ("10. только номер — без пустых строк", a_card_with_only_a_number_has_no_empty_rows),
        ("10. без номера — ничего с сервера", a_card_without_a_number_has_nothing_from_the_server),
        ("10. все поля по порядку", a_full_card_shows_every_row_in_order),
        ("панель: «Закрыть панель»", the_panel_closes_by_its_button),
        ("панель: приоритет — радиокнопки", the_priority_of_the_panel_is_three_radio_buttons),
        ("панель: кнопки сервера и базы", the_server_buttons_call_their_own_actions),
        ("панель: вложения и заметки", attachment_and_note_buttons_are_named),
        ("панель: переписка и удаление", conversation_and_delete_buttons_are_named),
        ("11. ↑ ↓ Home End по колонке", down_up_home_and_end_walk_the_column),
        ("11. без выбора — первая карточка", an_arrow_without_a_selection_starts_at_the_first_card_and_opens_the_panel),
        ("11. стрелка открывает панель", an_arrow_opens_a_closed_panel),
        ("11. спрятанные пропускаются", arrows_skip_cards_the_search_hides),
        ("11. карточка подводится под глаза", home_and_end_bring_the_card_into_view),
        ("11. в поиске стрелки не выбирают", arrows_in_the_search_box_do_not_pick_cards),
        ("11. в поле панели стрелки не выбирают", arrows_in_a_panel_field_do_not_pick_cards),
        ("11. под вопросом стрелки не выбирают", arrows_under_a_question_do_nothing),
        ("11. ← → переносят", left_and_right_still_move_the_card),
        ("12. на верхнюю половину — перед", a_drop_on_the_upper_half_puts_the_card_before),
        ("12. ниже последней — в конец", a_drop_below_the_last_card_puts_it_last),
        ("12. перестановка в колонке", cards_are_reordered_inside_a_column),
        ("12. на своё место — ничего", a_drop_on_its_own_place_changes_nothing),
        ("12. только чтение — не переносит", a_read_only_board_does_not_move_cards),
        ("13. всё в порядке — строки нет", a_healthy_board_has_no_status_line),
        ("13. только чтение — строка есть", a_read_only_board_says_why_at_the_bottom),
        ("13. сбой записи — строка до удачной записи", a_failed_save_shows_the_line_until_it_succeeds),
        ("13. испорченные настройки — строка есть", broken_settings_show_the_line),
        ("13. версия и цифры в «Настройках»", the_settings_window_shows_the_version_and_the_numbers),
    ];
    let mut failed = Vec::new();
    for (name, run) in sections {
        eprintln!("=== {name}");
        if catch_unwind(AssertUnwindSafe(|| run(&jobs))).is_err() {
            failed.push(*name);
        }
    }
    assert!(failed.is_empty(), "упали разделы ({} из {}; причины — выше): {failed:#?}", failed.len(), sections.len());
}
