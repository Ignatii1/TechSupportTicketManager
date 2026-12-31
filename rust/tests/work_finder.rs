//! Сбой фоновой работы окна поиска (1.19.0): сказано то же, что при отказе сервера, окно не занято, то же действие ещё раз работает.
//! Окно и сервер — `common/finder_world.rs`; один `#[test]` на файл (платформа окна — раз на процесс).

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/work_kit.rs"]
mod work_kit;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::put_ticket;
use slint::{ComponentHandle, Model};
use work_kit::{At, CRASHED, Job, Scenario, Suite, crash, fell, fell_unheard, only, says, scenarios, turn};
use world::{Env, Opts, row, run};

fn open(name: &str, jobs: &Jobs) -> Env {
    Env::new(name, jobs, Opts::default())
}

/// Всё, что окно поиска говорит строками.
fn told(e: &Env) -> String {
    let f = &e.app.finder;
    [f.get_message(), f.get_notes(), f.get_warning(), f.get_work_message()].join("\n")
}

fn message(e: &Env) -> String {
    e.app.finder.get_message().to_string()
}

fn work_message(e: &Env) -> String {
    e.app.finder.get_work_message().to_string()
}

// ---------- справочники ----------

fn the_reference_lists(jobs: &Jobs) {
    let mut e = open("wf-refs", jobs);
    kit::reopen(&mut e, true); // в новом окне справочников ещё нет
    let crashed = crash(Job::FindReferences, At::Start);
    e.app.window.invoke_open_search();
    let f = &e.app.finder;
    let notes = || format!("{}\n{}", f.get_reference_notes(), f.get_service_note());
    says(jobs, "под списками — что они не загрузились и почему", CRASHED, notes);
    fell(jobs, crashed);
    let said = notes();
    assert!(said.contains("Не загрузились: статусы") && said.contains("Список сервисов не загрузился"), "как при отказе сервера: {said}");
    let _ = f.hide();
    e.app.window.invoke_open_search();
    e.wait("окно открыли снова — справочники спрошены и загрузились", || {
        f.get_status_choices().row_count() > 3 && f.get_service_choices().row_count() > 1 && !notes().contains(CRASHED)
    });
}

// ---------- поиск ----------

fn the_first_page(jobs: &Jobs) {
    let e = open("wf-find", jobs);
    let f = &e.app.finder;
    let crashed = crash(Job::Find, At::Start);
    f.set_words("".into());
    f.invoke_search();
    says(jobs, "поиск упал", CRASHED, || message(&e));
    fell(jobs, crashed);
    assert!(!f.get_busy(), "не занято");
    e.listed("", 5);
}

/// Упавший поиск, о котором окно ещё не слышало, не трогает следующий.
fn a_crash_of_a_former_search_is_dropped(jobs: &Jobs) {
    let e = open("wf-former", jobs);
    let f = &e.app.finder;
    let crashed = crash(Job::Find, At::Start);
    f.set_words("".into());
    f.invoke_search();
    fell_unheard(crashed);
    e.world.holds.lock().unwrap().push("/api/task?".into());
    f.invoke_search();
    turn(jobs);
    assert!(f.get_busy() && !message(&e).contains(CRASHED), "новый поиск идёт, прежний сбой не про него: «{}»", message(&e));
    e.world.holds.lock().unwrap().clear();
    e.wait("новый поиск кончился", || !f.get_busy() && f.get_rows().row_count() == 5);
}

fn the_next_page(jobs: &Jobs) {
    let e = open("wf-more", jobs);
    *e.world.page2.lock().unwrap() = vec![row(905), row(906)];
    let f = &e.app.finder;
    e.listed("", 5);
    let crashed = crash(Job::FindMore, At::Start);
    f.invoke_more();
    says(jobs, "«Показать ещё» упало", CRASHED, || message(&e));
    fell(jobs, crashed);
    assert!(!f.get_busy() && f.get_has_more() && f.get_rows().row_count() == 5, "не занято, список цел, «ещё» на месте");
    f.invoke_more();
    e.wait("повтор: вторая страница", || f.get_rows().row_count() == 7);
}

// ---------- просмотр ----------

fn the_preview(jobs: &Jobs) {
    let e = open("wf-view", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    let crashed = crash(Job::FindPreview, At::Start);
    f.invoke_select(0);
    says(jobs, "просмотр упал", CRASHED, || f.get_preview_text().to_string());
    fell(jobs, crashed);
    assert!(f.get_preview_text().contains("Не удалось прочитать заявку"), "как при отказе: {}", f.get_preview_text());
    assert!(f.get_preview_failed() && !f.get_preview_busy(), "не прочитана и не «читаю»");
    f.invoke_select(0);
    e.wait("та же строка ещё раз — читается", || {
        !f.get_preview_failed() && f.get_preview_text().contains("Описание заявки 900")
    });
}

fn a_crash_of_a_former_preview_is_dropped(jobs: &Jobs) {
    let e = open("wf-view-former", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    let crashed = crash(Job::FindPreview, At::Start);
    f.invoke_select(0);
    fell_unheard(crashed);
    e.world.holds.lock().unwrap().push("/api/task/901".into());
    f.invoke_select(1);
    turn(jobs);
    assert!(!f.get_preview_failed() && f.get_preview_busy(), "читается вторая строка: {}", f.get_preview_text());
    e.world.holds.lock().unwrap().clear();
    e.wait("вторая прочитана", || f.get_preview_text().contains("Описание заявки 901"));
}

// ---------- база знаний ----------

fn the_column_of_the_base(jobs: &Jobs) {
    let e = open("wf-places", jobs);
    put_ticket(&e.base, 900);
    let f = &e.app.finder;
    let crashed = crash(Job::FindPlaces, At::Start);
    f.set_words("".into());
    f.invoke_search();
    says(jobs, "колонка «в базе» упала — сказано", CRASHED, || told(&e));
    fell(jobs, crashed);
    let base = f.get_rows().row_data(0).unwrap().base;
    assert!(base == 0 || base == 4, "что в базе — неизвестно, а не «есть» и не «нет»: {base}");
    e.listed("", 5);
    e.wait("новый поиск — колонка прочитана", || f.get_rows().row_data(0).is_some_and(|r| r.base != 0));
}

fn copying(jobs: &Jobs) {
    let e = open("wf-copy", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    f.invoke_toggle_all();
    let crashed = crash(Job::FindCopy, At::Start);
    f.invoke_copy();
    says(jobs, "копирование упало", CRASHED, || work_message(&e));
    fell(jobs, crashed);
    assert!(!f.get_working() && f.get_can_copy(), "не занято");
    assert!(e.clip.borrow().is_empty(), "в буфере ничего: {:?}", e.clip.borrow());
    f.invoke_copy();
    e.wait("повтор: тексты в буфере", || e.clip.borrow().len() == 1);
    assert!(e.clip.borrow()[0].contains("900") && e.clip.borrow()[0].contains("904"), "все отмеченные");
}

fn a_crash_after_copying_changes_nothing(jobs: &Jobs) {
    let e = open("wf-copy-end", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    f.invoke_toggle_all();
    let crashed = crash(Job::FindCopy, At::End);
    f.invoke_copy();
    fell(jobs, crashed);
    e.wait("тексты в буфере", || !e.clip.borrow().is_empty() && !f.get_working());
    turn(jobs);
    assert_eq!(e.clip.borrow().len(), 1, "буфер положен раз и не затёрт");
    assert!(e.clip.borrow()[0].contains("900") && !work_message(&e).contains(CRASHED), "итог прежний: {}", work_message(&e));
}

fn exporting(jobs: &Jobs) {
    let e = open("wf-export", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    f.invoke_toggle(0, false);
    let crashed = crash(Job::FindExport, At::Start);
    f.invoke_export_selected();
    says(jobs, "выгрузка упала", CRASHED, || work_message(&e));
    fell(jobs, crashed);
    assert!(!f.get_working() && f.get_can_export() && e.base_files().is_empty(), "не занято, файлов нет: {:?}", e.base_files());
    f.invoke_export_selected();
    e.wait("повтор: файл в базе", || !f.get_working() && !e.base_files().is_empty());
}

fn a_crash_after_exporting_keeps_the_summary(jobs: &Jobs) {
    let e = open("wf-export-end", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    f.invoke_toggle(0, false);
    let crashed = crash(Job::FindExport, At::End);
    f.invoke_export_selected();
    fell(jobs, crashed);
    turn(jobs);
    assert!(!f.get_working() && !e.base_files().is_empty(), "выгружено и не занято");
    assert!(work_message(&e).contains("Выбрано"), "итог выгрузки не заменён сбоем: «{}»", work_message(&e));
}

fn asking_the_base(jobs: &Jobs) {
    let e = open("wf-ask", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    f.invoke_select(0);
    e.previewed();
    let crashed = crash(Job::FindAsk, At::Start);
    f.invoke_ask_base();
    says(jobs, "«Спросить базу знаний» упало", CRASHED, || work_message(&e));
    fell(jobs, crashed);
    assert!(f.get_can_ask() && e.clip.borrow().is_empty(), "кнопка свободна, в буфере ничего");
    f.invoke_ask_base();
    e.wait("повтор: запрос в буфере", || e.clip.borrow().len() == 1);
}

// ---------- упало после ответа: сказанное и сделанное остаются, второго ответа нет ----------

fn the_lists_loaded(jobs: &Jobs) {
    let mut e = open("zf-refs", jobs);
    kit::reopen(&mut e, true);
    let c = crash(Job::FindReferences, At::End);
    e.app.window.invoke_open_search();
    fell(jobs, c);
    let f = &e.app.finder;
    assert!(f.get_status_choices().row_count() > 3 && f.get_service_choices().row_count() > 1);
    let notes = format!("{}\n{}", f.get_reference_notes(), f.get_service_note());
    assert!(!notes.contains(CRASHED), "{notes}");
}

fn the_pages_found(jobs: &Jobs) {
    let e = open("zf-find", jobs);
    *e.world.page2.lock().unwrap() = vec![row(905), row(906)];
    let f = &e.app.finder;
    put_ticket(&e.base, 900);
    let c = crash(Job::Find, At::End);
    f.set_words("".into());
    f.invoke_search();
    fell(jobs, c);
    assert!(f.get_rows().row_count() == 5 && !f.get_busy() && !told(&e).contains(CRASHED), "{}", told(&e));
    let c = crash(Job::FindMore, At::End);
    f.invoke_more();
    fell(jobs, c);
    assert!(f.get_rows().row_count() == 7 && !f.get_busy() && !told(&e).contains(CRASHED), "{}", told(&e));
    let c = crash(Job::FindPlaces, At::End);
    f.invoke_search();
    work_kit::until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(f.get_rows().row_data(0).unwrap().base != 0 && !told(&e).contains(CRASHED), "{}", told(&e));
}

fn the_ticket_viewed(jobs: &Jobs) {
    let e = open("zf-view", jobs);
    let f = &e.app.finder;
    e.listed("", 5);
    let c = crash(Job::FindPreview, At::End);
    f.invoke_select(0);
    work_kit::until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(!f.get_preview_failed() && f.get_preview_text().contains("Описание заявки 900"), "{}", f.get_preview_text());
    let c = crash(Job::FindAsk, At::End);
    f.invoke_ask_base();
    fell(jobs, c);
    assert!(e.clip.borrow().len() == 1 && !work_message(&e).contains(CRASHED), "{}", work_message(&e));
}

fn after_the_answer() -> Vec<Scenario> {
    vec![
        ("после ответа: справочники", the_lists_loaded),
        ("после ответа: страницы и колонка «в базе»", the_pages_found),
        ("после ответа: просмотр и «Спросить базу»", the_ticket_viewed),
    ]
}

fn of(job: Job) -> Vec<Scenario> {
    match job {
        Job::FindReferences => vec![("поиск: справочники", the_reference_lists)],
        Job::Find => {
            vec![("поиск: первая страница", the_first_page), ("поиск: сбой прежнего поиска", a_crash_of_a_former_search_is_dropped)]
        }
        Job::FindMore => vec![("поиск: «Показать ещё»", the_next_page)],
        Job::FindPreview => {
            vec![("поиск: просмотр", the_preview), ("поиск: сбой прежнего просмотра", a_crash_of_a_former_preview_is_dropped)]
        }
        Job::FindPlaces => vec![("поиск: колонка «в базе»", the_column_of_the_base)],
        Job::FindCopy => vec![("поиск: копирование", copying), ("поиск: копирование, упало после", a_crash_after_copying_changes_nothing)],
        Job::FindExport => {
            vec![("поиск: выгрузка", exporting), ("поиск: выгрузка, упало после", a_crash_after_exporting_keeps_the_summary)]
        }
        Job::FindAsk => vec![("поиск: «Спросить базу знаний»", asking_the_base)],
        _ => Vec::new(),
    }
}

#[test]
fn work_finder() {
    run(&[scenarios(Suite::Finder, of), only(after_the_answer())].concat());
}
