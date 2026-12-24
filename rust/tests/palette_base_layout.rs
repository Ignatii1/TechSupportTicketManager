//! Группа «База знаний» в быстром поиске (1.8.0): вид на ширинах 1000 и 1280 — длинные названия и статусы, «ещё N в базе», ничего не
//! налезает; перерисовка на месте при масштабе 1.25, как в `repaint_palette.rs`. Пункт 20 (карта 1.8.0-2). Свой процесс: перерисовке
//! нужны три окна и своя платформа.

mod common;
#[path = "common/repaint_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::index_kit::{comment, file_of, rel, ticket, url_of};
use common::window::{Jobs, install, wait_for};
use i_slint_backend_testing::ElementHandle;
use kit::{Run, resize, same_everywhere, three_boards};
use look::{Rect, Role, rect};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use std::fs;
use std::net::TcpListener;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::intraservice::{Client, Extra};

const LONG: &str = "Очень длинное название заявки про картридж в бухгалтерии третьего этажа, который опять не печатает после замены";
const STATUS: &str = "Ожидание ответа пользователя и согласования с поставщиком расходных материалов";

/// База из сорока заявок с длинными названиями, статусами и перепиской.
fn base(dir: &Path) {
    let events: Vec<_> = (1..=12)
        .map(|i| {
            comment("Константинопольская-Преображенская Александра Владимировна, отдел закупок", &format!("реплика {i} {}", "щ".repeat(90)))
        })
        .collect();
    for id in 801..=840 {
        let mut t = ticket(id, LONG, &"Описание без пробелов ".repeat(10));
        t.status = STATUS.into();
        t.extra = Some(Extra { service: Some("Печать".into()), ..Extra::default() });
        let path = dir.join(rel(id));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file_of(&t, &events, &url_of(id))).unwrap();
    }
}

/// Сервер, что принял соединение и молчит: группа остаётся свёрнутой, «ищу…» на месте.
fn silent_server(app: &App) -> TcpListener {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(60))));
    listener
}

fn group_shown(app: &App) -> bool {
    let rows: Vec<_> = app.window.get_palette_rows().iter().collect();
    rows.iter().any(|r| r.title.starts_with("База знаний · ")) && rows.iter().any(|r| r.title.starts_with("ещё "))
}

/// Ctrl+K, «картридж», группа базы на экране.
#[track_caller]
fn search(app: &App, jobs: &Jobs) {
    app.use_palette_pause(Duration::ZERO);
    app.use_preview_delay(Duration::ZERO);
    app.use_index_pause(Duration::ZERO);
    look::key(app.window.window(), "k", true);
    assert!(app.window.get_palette_open(), "проверка сама: Ctrl+K открыл");
    for c in "картридж".chars() {
        look::key(app.window.window(), c.to_string(), false);
    }
    wait_for(jobs, "группа «База знаний» с «ещё N в базе»", Duration::from_secs(20), || group_shown(app));
    // пока сервер молчит, строка базы может и не выбраться сама — тогда стрелкой
    if app.window.get_palette().selected < 0 {
        look::key(app.window.window(), Key::DownArrow, false);
    }
    wait_for(jobs, "просмотр из файла", Duration::from_secs(10), || app.window.get_palette().talk.row_count() > 0);
}

fn nothing_overlaps(jobs: &Jobs, width: u32) {
    let dir = std::env::temp_dir().join(format!("tb-rs-base-layout-{width}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    base(&dir.join("knowledge"));
    let app = App::open(&dir, true).unwrap();
    let _server = silent_server(&app);
    app.window.show().unwrap();
    app.window.window().set_size(PhysicalSize::new(width, 720));
    slint::platform::update_timers_and_animations();
    search(&app, jobs);
    let layer = look::place(&app.window, "Быстрый поиск", Role::Search);
    let list_right = layer.x + layer.w * 0.55 + 1.0;
    let mut items: Vec<Rect> = Vec::new();
    let mut names: Vec<String> = (801..=840).map(|i| format!("#{i} {LONG}")).collect();
    names.push("ещё 37 в базе".into());
    for name in &names {
        items.extend(look::find(&app.window, name, Role::ListItem).iter().map(rect));
    }
    assert!(items.len() >= 4, "{width}: три строки базы и «ещё 37 в базе» на экране: {items:?}");
    for (i, a) in items.iter().enumerate() {
        assert!(a.x >= layer.x && a.right() <= list_right, "{width}: строка {a:?} в списке слоя {layer:?}");
        assert!(items.iter().skip(i + 1).all(|b| !a.overlaps(b)), "{width}: строки не налезают: {items:?}");
    }
    let places: Vec<Rect> = look::find(&app.window, &format!("{STATUS} · 01.10.2026"), Role::Text).iter().map(rect).collect();
    assert_eq!(places.len(), 3, "{width}: справа у трёх строк статус и дата");
    for p in &places {
        let row = items.iter().find(|r| r.holds(p.x + 1.0, p.centre().1)).expect("подпись внутри строки");
        assert!(
            p.right() <= row.right() + 0.5 && p.w <= 181.0 && p.x >= row.x + 150.0,
            "{width}: статус не давит название: {p:?} в {row:?}"
        );
    }
    // переписка с неразрывными «словами» не уходит за край слоя
    let mut talk = look::texts_with(&app.window, "реплика 1 ");
    assert!(!talk.is_empty(), "{width}: переписка на экране");
    let heads = look::texts_with(&app.window, "Константинопольская");
    let tall = heads.iter().flat_map(|t| ElementHandle::find_by_accessible_label(&app.window, t)).any(|h| rect(&h).h > 24.0);
    assert!(tall, "{width}: длинное имя — на две строки, а не обрезано: {heads:?}");
    talk.extend(heads);
    for text in talk {
        for h in ElementHandle::find_by_accessible_label(&app.window, &text) {
            let r = rect(&h);
            assert!(r.w <= 0.0 || r.x >= list_right - 2.0 && r.right() <= layer.right() + 0.5, "{width}: переписка в просмотре: {r:?}");
        }
    }
    let _ = app.window.hide();
    let _ = fs::remove_dir_all(&dir);
}

fn all(runs: &[Run], act: impl Fn(&Run)) {
    runs.iter().for_each(act);
    slint::platform::update_timers_and_animations();
}

/// Полоса прокрутки появляется 150 мс (стиль Fluent) — сравнивается то, что стало.
fn still() {
    for _ in 0..2 {
        std::thread::sleep(Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
    }
}

fn repainted_in_place(windows: &common::window::Windows, jobs: &Jobs) {
    let mut runs = three_boards(windows);
    let mut servers = Vec::new();
    for (n, r) in runs.iter().enumerate() {
        // папка доски образца — та же, что у `repaint_kit::open_board`
        base(&std::env::temp_dir().join(format!("tb-rs-repaint-board-{n}-{}", std::process::id())).join("knowledge"));
        servers.push(silent_server(&r.app));
    }
    let scale = 1.25f32;
    let size = PhysicalSize::new((1000.0 * scale) as u32, (560.0 * scale) as u32);
    resize(&mut runs, scale, size);
    for r in &runs {
        search(&r.app, jobs);
    }
    still();
    same_everywhere(&mut runs, size, "группа базы и просмотр из файла");
    for i in 0..3 {
        all(&runs, |r| look::key(r.app.window.window(), Key::DownArrow, false));
        for r in &runs {
            wait_for(jobs, "просмотр", Duration::from_secs(5), || !r.app.window.get_palette().busy);
        }
        same_everywhere(&mut runs, size, &format!("стрелка {i}"));
    }
    let layer = look::place(&runs[0].app.window, "Быстрый поиск", Role::Search);
    let right = LogicalPosition::new(layer.right() - 100.0, layer.y + 140.0);
    for dy in [-13.0f32, -37.0, -90.0, 29.0] {
        all(&runs, |r| r.search.dispatch_event(WindowEvent::PointerScrolled { position: right, delta_x: 0.0, delta_y: dy }));
        same_everywhere(&mut runs, size, &format!("прокрутка переписки {dy}"));
    }
    // выбрано «ещё N в базе» — раскрыть
    all(&runs, |r| look::key(r.app.window.window(), Key::Return, false));
    for r in &runs {
        wait_for(jobs, "раскрылись", Duration::from_secs(5), || {
            r.app.window.get_palette_rows().iter().filter(|x| x.kind == 1 && x.title == LONG).count() == 30
        });
        // выбор ушёл на первую из открывшихся: её файл ещё читается
        wait_for(jobs, "просмотр", Duration::from_secs(5), || !r.app.window.get_palette().busy);
    }
    still();
    same_everywhere(&mut runs, size, "«ещё» раскрыто");
    all(&runs, |r| look::key(r.app.window.window(), Key::Escape, false));
    same_everywhere(&mut runs, size, "закрыт");
    for r in &runs {
        let _ = r.app.window.hide();
    }
}

#[test]
fn the_base_group_fits_and_is_repainted_in_place() {
    let (windows, jobs) = install();
    let mut failed = Vec::new();
    for width in [1000, 1280] {
        if catch_unwind(AssertUnwindSafe(|| nothing_overlaps(&jobs, width))).is_err() {
            failed.push(format!("20: вид {width}"));
        }
    }
    if catch_unwind(AssertUnwindSafe(|| repainted_in_place(&windows, &jobs))).is_err() {
        failed.push("20: перерисовка 1.25".into());
    }
    assert!(failed.is_empty(), "упали сценарии: {failed:?}");
}
