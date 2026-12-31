//! Сбой фоновой работы быстрого поиска (Ctrl+K, 1.19.0): как при отказе сервера или непрочитанной базе, и следующая буква (клавиша) работает.
//! Доска — `common/palette_kit.rs`; один `#[test]` на файл.

mod common;
#[path = "common/look.rs"]
mod look;
#[path = "common/palette_kit.rs"]
mod pal;
#[path = "common/work_kit.rs"]
mod work_kit;
#[path = "common/finder_world.rs"]
mod world;

use common::index_kit::{day, file_of, rel, ticket, url_of};
use common::window::Jobs;
use pal::*;
use slint::platform::Key;
use std::fs;
use std::path::Path;
use std::time::Duration;
use work_kit::{At, CRASHED, Job, Scenario, Suite, crash, fell, only, retire_earlier, says, scenarios, settles, turn, until};
use world::{Env, run};

/// Две заявки «Картридж N» в базе знаний.
fn cartridges(base: &Path) {
    for id in [501, 502] {
        let mut found = ticket(id, &format!("Картридж {id}"), &format!("Описание картриджа {id}."));
        found.created = Some(day("2026-10-01"));
        let path = base.join(rel(id));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file_of(&found, &[], &url_of(id))).unwrap();
    }
}

/// Доска без карточек; `rows` — что отдаёт сервер.
fn start(name: &str, jobs: &Jobs, rows: Vec<i32>, base: bool) -> Env {
    let e = boot(name, jobs, Setup { rows, ..Setup::default() });
    retire_earlier(&e.app.window);
    e.app.use_index_pause(Duration::ZERO);
    if base {
        cartridges(&e.base);
    }
    e
}

fn list(e: &Env) -> String {
    shape(e).join("\n")
}

fn has_group(e: &Env) -> bool {
    shape(e).iter().any(|s| s.starts_with("0 База знаний · "))
}

fn view(e: &Env) -> ticketboard::PaletteData {
    e.app.window.get_palette()
}

fn said(e: &Env) -> String {
    view(e).said.to_string()
}

fn the_search_on_the_server(jobs: &Jobs) {
    let e = start("wp-search", jobs, vec![900, 901], false);
    let crashed = crash(Job::PaletteSearch, At::Start);
    open(&e);
    paste(&e, "принтер");
    says(jobs, "поиск на сервере упал — сказано в списке", CRASHED, || list(&e));
    fell(jobs, crashed);
    assert!(!list(&e).contains("ищу"), "не «ищу…»: {}", list(&e));
    type_in(&e, "ы");
    answered(&e);
}

fn the_marks_of_the_base(jobs: &Jobs) {
    let e = start("wp-places", jobs, vec![900], false);
    let mark = || rows(&e).iter().find(|r| r.number == "#900").map(|r| r.place.to_string()).unwrap_or_default();
    open(&e);
    // сначала без сбоя: пока приходят справочники и указатель, пометки спрашиваются ещё раз сами
    paste(&e, "принтер");
    answered(&e);
    until(jobs, "пометка на строке", || !mark().is_empty());
    let crashed = crash(Job::PalettePlaces, At::Start);
    paste(&e, "сканер");
    until(jobs, "сбой пометок или ответ с пометкой", || {
        crashed.over() || (is_answered(&e) && !mark().is_empty())
    });
    fell(jobs, crashed);
    until(jobs, "ответ сервера в списке", || is_answered(&e));
    assert_eq!(mark(), "", "что в базе — неизвестно");
    paste(&e, "картридж");
    until(jobs, "следующая строка — пометка на месте", || is_answered(&e) && !mark().is_empty());
}

fn the_preview_of_a_server_ticket(jobs: &Jobs) {
    let e = start("wp-view", jobs, vec![900, 901], false);
    let crashed = crash(Job::PalettePreview, At::Start);
    open(&e);
    paste(&e, "принтер");
    says(jobs, "просмотр упал", CRASHED, || view(&e).failed.to_string());
    fell(jobs, crashed);
    assert!(!view(&e).busy, "не «читаю»");
    press(&e, Key::DownArrow);
    until(jobs, "вторая строка прочитана", || view(&e).description.contains("901"));
    press(&e, Key::UpArrow);
    until(jobs, "первая — ещё раз и прочитана", || {
        view(&e).description.contains("900") && view(&e).failed.is_empty()
    });
}

fn the_index_of_the_base(jobs: &Jobs) {
    let e = start("wp-index", jobs, Vec::new(), true);
    // справочники, что открытый слой просит у сервера, придут и попросят указатель ещё раз; раньше сбоя — и он перечитан сразу, а слов о сбое не видно
    e.world.holds.lock().unwrap().push("/api/".into());
    let crashed = crash(Job::PaletteIndex, At::Start);
    open(&e);
    paste(&e, "картридж");
    says(jobs, "указатель базы упал — как непрочитанная база", &format!("База знаний не прочиталась: {CRASHED}"), || list(&e));
    fell(jobs, crashed);
    e.world.holds.lock().unwrap().clear();
    press(&e, Key::Escape);
    until(jobs, "слой закрыт", || !is_open(&e));
    open(&e);
    paste(&e, "картридж");
    until(jobs, "открыли снова — база прочитана и найдена", || has_group(&e));
}

fn a_crash_after_the_index_changes_nothing(jobs: &Jobs) {
    let e = start("wp-index-end", jobs, Vec::new(), true);
    let crashed = crash(Job::PaletteIndex, At::End);
    open(&e);
    paste(&e, "картридж");
    fell(jobs, crashed);
    until(jobs, "найденное в базе на месте", || has_group(&e));
    turn(jobs);
    assert!(has_group(&e) && !list(&e).contains(CRASHED), "{}", list(&e));
}

fn the_look_into_the_base(jobs: &Jobs) {
    let e = start("wp-base", jobs, Vec::new(), true);
    let found = |n: u32| shape(&e).iter().any(|s| s.starts_with(&format!("1 #{n} ")));
    open(&e);
    // сначала указатель: пока он читается, строку ищут ещё раз сами
    paste(&e, "картридж");
    until(jobs, "база прочитана, обе заявки найдены", || found(501) && found(502));
    let crashed = crash(Job::PaletteBase, At::Start);
    paste(&e, "картридж 501");
    until(jobs, "сбой поиска по базе или его ответ", || crashed.over() || (found(501) && !found(502)));
    fell(jobs, crashed);
    assert!(!(found(501) && !found(502)), "по этой строке в базе не искали: {}", list(&e));
    paste(&e, "картридж 502");
    until(jobs, "следующая строка — ищет снова", || found(502) && !found(501));
}

fn the_file_of_the_base(jobs: &Jobs) {
    let e = start("wp-file", jobs, Vec::new(), true);
    let crashed = crash(Job::PaletteFile, At::Start);
    open(&e);
    paste(&e, "картридж");
    says(jobs, "файл не прочитан — сказано в просмотре", CRASHED, || view(&e).failed.to_string());
    fell(jobs, crashed);
    assert!(!view(&e).busy, "не «читаю»");
    press(&e, Key::DownArrow);
    until(jobs, "соседняя прочитана", || view(&e).description.contains("501"));
    press(&e, Key::UpArrow);
    until(jobs, "та же — ещё раз и прочитана", || view(&e).description.contains("502") && view(&e).failed.is_empty());
}

fn the_commands(jobs: &Jobs) {
    let e = start("wp-ask", jobs, vec![900], false);
    open(&e);
    paste(&e, "принтер");
    until(jobs, "заявка выбрана и прочитана", || view(&e).description.contains("900"));
    let crashed = crash(Job::PaletteCommand, At::Start);
    ctrl(&e, Key::Return);
    says(jobs, "«спросить базу» упало", CRASHED, || said(&e));
    fell(jobs, crashed);
    assert!(e.clip.borrow().is_empty(), "в буфере ничего");
    ctrl(&e, Key::Return);
    until(jobs, "повтор: запрос в буфере", || e.clip.borrow().len() == 1);
    let crashed = crash(Job::PaletteCommand, At::Start);
    ctrl(&e, "e");
    says(jobs, "«в базу знаний» упало", CRASHED, || said(&e));
    fell(jobs, crashed);
    assert!(e.base_files().is_empty(), "файла нет: {:?}", e.base_files());
    ctrl(&e, "e");
    assert!(settles(jobs, || !e.base_files().is_empty()), "повтор: файл в базе; в слое «{}»", said(&e));
}

// ---------- упало после ответа: сказанное и сделанное остаются, второго ответа нет ----------

fn the_server_searched(jobs: &Jobs) {
    let e = start("zp-search", jobs, vec![900, 901], false);
    let c = crash(Job::PaletteSearch, At::End);
    open(&e);
    paste(&e, "принтер");
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(list(&e).contains("#900") && !list(&e).contains(CRASHED), "{}", list(&e));
    let c = crash(Job::PalettePreview, At::End);
    press(&e, Key::DownArrow);
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(view(&e).description.contains("901") && view(&e).failed.is_empty(), "{}", view(&e).failed);
    let c = crash(Job::PaletteCommand, At::End);
    ctrl(&e, Key::Return);
    fell(jobs, c);
    assert!(e.clip.borrow().len() == 1 && !said(&e).contains(CRASHED), "{}", said(&e));
}

fn the_places_known(jobs: &Jobs) {
    let e = start("zp-places", jobs, vec![900], false);
    let mark = || rows(&e).iter().find(|r| r.number == "#900").map(|r| r.place.to_string()).unwrap_or_default();
    open(&e);
    paste(&e, "принтер");
    answered(&e);
    until(jobs, "пометка", || !mark().is_empty());
    let c = crash(Job::PalettePlaces, At::End);
    paste(&e, "сканер");
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    until(jobs, "пометка", || !mark().is_empty());
}

fn the_base_searched(jobs: &Jobs) {
    let e = start("zp-base", jobs, Vec::new(), true);
    let found = |n: u32| shape(&e).iter().any(|s| s.starts_with(&format!("1 #{n} ")));
    open(&e);
    paste(&e, "картридж");
    until(jobs, "обе", || found(501) && found(502));
    let c = crash(Job::PaletteBase, At::End);
    paste(&e, "картридж 501");
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(found(501) && !found(502) && !list(&e).contains(CRASHED), "{}", list(&e));
    until(jobs, "прочитана", || view(&e).description.contains("501"));
    paste(&e, "картридж");
    until(jobs, "обе", || found(501) && found(502));
    let c = crash(Job::PaletteFile, At::End);
    press(&e, Key::DownArrow);
    until(jobs, "сбой", || c.over());
    fell(jobs, c);
    assert!(view(&e).failed.is_empty() && !view(&e).description.is_empty(), "{}", view(&e).failed);
}

fn after_the_answer() -> Vec<Scenario> {
    vec![
        ("после ответа: поиск, просмотр и команда", the_server_searched),
        ("после ответа: что есть в базе", the_places_known),
        ("после ответа: база и её файл", the_base_searched),
    ]
}

fn of(job: Job) -> Vec<Scenario> {
    match job {
        Job::PaletteSearch => vec![("Ctrl+K: поиск на сервере", the_search_on_the_server)],
        Job::PalettePlaces => vec![("Ctrl+K: пометки «в базе»", the_marks_of_the_base)],
        Job::PalettePreview => vec![("Ctrl+K: просмотр", the_preview_of_a_server_ticket)],
        Job::PaletteIndex => vec![
            ("Ctrl+K: указатель базы", the_index_of_the_base),
            ("Ctrl+K: указатель, упало после", a_crash_after_the_index_changes_nothing),
        ],
        Job::PaletteBase => vec![("Ctrl+K: поиск по базе", the_look_into_the_base)],
        Job::PaletteFile => vec![("Ctrl+K: файл из базы", the_file_of_the_base)],
        Job::PaletteCommand => vec![("Ctrl+K: команды", the_commands)],
        _ => Vec::new(),
    }
}

#[test]
fn work_palette() {
    run(&[scenarios(Suite::Palette, of), only(after_the_answer())].concat());
}
