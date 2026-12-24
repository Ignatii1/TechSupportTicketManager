//! Окно «Поиск заявок»: колонка «База знаний», строка о заходе, выбор папки, «Спросить базу знаний» (1.2.0, правила B1–B5
//! карточки 1.2.0-3; docs/HISTORY.md 2026-12-22, решения 6, 9, 11). Файлы базы кладёт выгрузка самой программы.

mod common;
#[path = "common/finder_world.rs"]
mod world;

use common::window::{Jobs, posted, wait_posted};
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;
use world::{Env, Opts, run};

fn env(name: &str, jobs: &Jobs) -> Env {
    Env::new(name, jobs, Opts { rows: vec![900, 901, 902], ..Opts::default() })
}

fn bases(e: &Env) -> Vec<i32> {
    e.rows().iter().map(|r| r.base).collect()
}

#[track_caller]
fn bases_are(e: &Env, what: &str, want: &[i32]) {
    let until = std::time::Instant::now() + Duration::from_secs(6);
    while bases(e) != want && std::time::Instant::now() < until {
        for job in std::mem::take(&mut *e.jobs.lock().unwrap()) {
            job();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(bases(e), want, "{what}");
}

/// Выгрузить строки `rows` в папку базы.
#[track_caller]
fn export(e: &Env, rows: &[i32]) {
    let f = &e.app.finder;
    f.invoke_untick();
    for &i in rows {
        f.invoke_toggle(i, false);
    }
    f.invoke_export_selected();
    let said = e.worked();
    assert!(said.starts_with("Готово"), "выгрузка: {said}");
    f.invoke_untick();
}

fn the_column_says_fresh_stale_or_missing(jobs: &Jobs) {
    let e = env("b1", jobs);
    e.listed("принтер", 3);
    bases_are(&e, "пустая база", &[3, 3, 3]);
    export(&e, &[0, 1]);
    e.world.rows.lock().unwrap()[1].changed = "2026-10-15T09:00:00+03:00".into();
    let other = |e: &Env| e.paths().into_iter().filter(|p| !p.starts_with("/api/task?")).count();
    let before = other(&e);
    e.listed("принтер", 3);
    bases_are(&e, "свежий, устаревший, нет", &[1, 2, 3]);
    e.fence();
    assert_eq!(other(&e), before, "колонка заполнена без запросов к серверу: {:?}", e.paths());
}

fn after_export_the_row_is_fresh(jobs: &Jobs) {
    let e = env("b2-export", jobs);
    e.listed("принтер", 3);
    bases_are(&e, "пустая база", &[3, 3, 3]);
    export(&e, &[2]);
    bases_are(&e, "выгруженная стала свежей", &[3, 3, 1]);
}

/// Заход кончился, пока окно спрятано: открыли снова — колонка верна без нового поиска.
fn a_pass_while_hidden_is_seen_on_reopening(jobs: &Jobs) {
    let e = Env::new(
        "b2-hidden",
        jobs,
        Opts {
            rows: vec![900, 901, 902],
            board: vec![(901, "InProgress")],
            settings: json!({"KnowledgeOpenTickets": true}),
            ..Opts::default()
        },
    );
    e.listed("принтер", 3);
    bases_are(&e, "до захода", &[3, 3, 3]);
    e.app.finder.invoke_cancel();
    let before = e.app.finder.get_base_line();
    assert!(e.app.auto_export_now(), "заход начат");
    e.wait("заход кончился", || e.app.tray_tip().contains("открыт"));
    e.app.window.invoke_open_search();
    bases_are(&e, "окно открыто снова", &[3, 1, 3]);
    assert_ne!(e.app.finder.get_base_line(), before, "и строка захода — новая");
}

/// «В базу знаний» в панели доски — колонка окна поиска узнаёт и об этом.
fn an_export_from_the_panel_is_seen(jobs: &Jobs) {
    let e = Env::new("b2-panel", jobs, Opts { rows: vec![900, 901], board: vec![(901, "InProgress")], ..Opts::default() });
    e.listed("принтер", 2);
    bases_are(&e, "до выгрузки", &[3, 3]);
    e.app.window.invoke_select(world::card_key(901).as_str().into());
    e.app.window.invoke_export_to_base();
    bases_are(&e, "выгружено из панели", &[3, 1]);
}

/// Папка базы не читается — «не проверить», а не «нет»; номер открыт — колонка есть и у него.
fn a_number_has_its_base_too(jobs: &Jobs) {
    let e = env("b1-number", jobs);
    e.world.cards.lock().unwrap().push(world::row(702185));
    e.listed("702185", 1);
    bases_are(&e, "заявка по номеру", &[3]);
}

fn pass_env(name: &str, jobs: &Jobs, fails: bool) -> Env {
    let e = Env::new(
        name,
        jobs,
        Opts {
            rows: vec![900, 901, 902],
            board: vec![(901, "InProgress")],
            settings: json!({"KnowledgeOpenTickets": true}),
            ..Opts::default()
        },
    );
    if fails {
        e.world.errors.lock().unwrap().insert(901, 500);
    }
    e.listed("принтер", 3);
    bases_are(&e, "до захода", &[3, 3, 3]);
    assert!(e.app.auto_export_now(), "заход начат");
    e
}

fn the_auto_pass_rereads_the_base_and_shows_its_line(jobs: &Jobs) {
    let e = pass_env("b2-pass", jobs, false);
    bases_are(&e, "заход положил открытую карточку — колонка перечитана", &[3, 1, 3]);
    let f = &e.app.finder;
    let line = f.get_base_line().to_string();
    assert!(line.starts_with("База знаний: ") && line.contains("открыт"), "строка захода с большой буквы: {line}");
    assert_eq!(f.get_base_state(), 1);
}

fn a_troubled_pass_is_marked(jobs: &Jobs) {
    let e = pass_env("b2-trouble", jobs, true);
    let f = &e.app.finder;
    e.wait("строка захода в шапке", || f.get_base_line().contains("errors.log"));
    assert!(f.get_base_line().starts_with("База знаний: "), "{}", f.get_base_line());
    assert_eq!(f.get_base_state(), 2, "беда — другая точка: {}", f.get_base_line());
}

fn before_any_pass_the_state_says_whether_it_runs(jobs: &Jobs) {
    let e = Env::new("b3-on", jobs, Opts { settings: json!({"KnowledgeOpenTickets": true}), ..Opts::default() });
    let f = &e.app.finder;
    assert_eq!(f.get_base_state(), 1, "обновляется сама: {}", f.get_base_line());
    assert!(!f.get_base_line().is_empty());
    drop(e);
    let e = Env::new("b3-off", jobs, Opts { settings: json!({"KnowledgeOpenTickets": true, "AutoSyncMinutes": 0}), ..Opts::default() });
    let f = &e.app.finder;
    assert_eq!(f.get_base_state(), 0, "автообновление выключено: {}", f.get_base_line());
    assert!(!f.get_base_line().is_empty());
}

/// Окно открыто, а в настройках выключили автообновление: шапка говорит об этом сразу, а не после следующего захода.
fn the_header_follows_the_settings(jobs: &Jobs) {
    let e = Env::new("b3-live", jobs, Opts { settings: json!({"KnowledgeOpenTickets": true}), ..Opts::default() });
    let f = &e.app.finder;
    let was = f.get_base_line();
    assert_eq!(f.get_base_state(), 1, "проверка сама: обновляется сама: {was}");
    // пароля в файле настроек проверки нет: без своего клиента «не обновляется» вышло бы из-за него
    let url = e.url.clone();
    e.app.use_client_maker(move |_| Some(ticketboard::intraservice::Client::new(&url, "me", "p", Duration::from_secs(20))));
    for (minutes, state) in [(5, 1), (0, 0), (5, 1)] {
        let mut s = ticketboard::settings::read_settings(&e.dir).0;
        s.auto_sync_minutes = minutes;
        s.clone().save(&e.dir).unwrap();
        e.app.apply_settings(s);
        assert_eq!(f.get_base_state(), state, "автообновление раз в {minutes} мин: {}", f.get_base_line());
        assert_eq!(f.get_base_line() == was, state == 1, "{}", f.get_base_line());
    }
}

fn pick_folder(e: &Env, dir: Option<PathBuf>) {
    let dir = dir.map(|d| d.display().to_string());
    e.app.use_folder_picker(move |_| dir.clone());
    e.app.finder.invoke_choose_folder();
}

fn saved_dir(e: &Env) -> String {
    e.settings()["KnowledgeDir"].as_str().unwrap_or("").to_string()
}

fn a_chosen_folder_is_saved_and_read(jobs: &Jobs) {
    let e = env("b4-pick", jobs);
    e.listed("принтер", 3);
    export(&e, &[0]);
    bases_are(&e, "в прежней папке", &[1, 3, 3]);
    let other = e.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    pick_folder(&e, Some(other.clone()));
    let shown = other.display().to_string();
    assert_eq!(e.app.finder.get_folder(), shown.as_str(), "в окне — выбранная");
    assert_eq!(saved_dir(&e), shown, "и сразу в settings.json");
    bases_are(&e, "колонка перечитана для новой папки", &[3, 3, 3]);
    pick_folder(&e, Some(e.base.clone()));
    bases_are(&e, "и обратно", &[1, 3, 3]);
}

fn a_cancelled_pick_changes_nothing(jobs: &Jobs) {
    let e = env("b4-cancel", jobs);
    let (field, saved) = (e.app.finder.get_folder(), saved_dir(&e));
    pick_folder(&e, None);
    assert_eq!((e.app.finder.get_folder(), saved_dir(&e)), (field, saved));
}

fn a_read_only_board_keeps_the_folder_to_itself(jobs: &Jobs) {
    let e = Env::new("b4-ro", jobs, Opts { owner: false, ..Opts::default() });
    let saved = saved_dir(&e);
    let other = e.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    pick_folder(&e, Some(other.clone()));
    assert_eq!(e.app.finder.get_folder(), other.display().to_string().as_str(), "в поле — выбранная");
    assert_eq!(saved_dir(&e), saved, "settings.json не тронут");
}

fn a_bad_folder_name_is_told_and_not_saved(jobs: &Jobs) {
    let e = env("b4-bad", jobs);
    let (saved, field) = (saved_dir(&e), e.app.finder.get_folder());
    pick_folder(&e, Some(e.dir.join("плохая ")));
    assert_eq!(e.app.finder.get_folder(), field, "база на экране — прежняя, как и в настройках");
    assert!(!e.app.finder.get_work_message().is_empty(), "сказано, что не так с именем");
    assert_eq!(saved_dir(&e), saved, "не сохранена");
}

/// После негодной папки выбрали годную — о негодной больше не говорится.
fn a_good_folder_takes_the_message_away(jobs: &Jobs) {
    let e = env("b4-good", jobs);
    pick_folder(&e, Some(e.dir.join("плохая ")));
    assert!(!e.app.finder.get_work_message().is_empty(), "сказано, что не так с именем");
    let other = e.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    pick_folder(&e, Some(other));
    assert_eq!(e.app.finder.get_work_message(), "", "папка выбрана — сказать нечего");
}

/// Папка выбрана, а настройки не записались: об этом сказано, иначе после перезапуска база молча окажется в прежней.
fn a_folder_that_was_not_saved_is_told(jobs: &Jobs) {
    let e = env("b4-unsaved", jobs);
    // на месте файла — непустая папка: замена файла не выйдет
    let file = e.dir.join("settings.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    let other = e.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    pick_folder(&e, Some(other));
    let said = e.app.finder.get_work_message();
    assert!(said.contains("не сохран"), "сказано: {said:?}");
}

fn a_folder_chosen_during_an_export_wins(jobs: &Jobs) {
    let e = env("b4-race", jobs);
    e.listed("принтер", 3);
    let other = e.dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let f = &e.app.finder;
    e.world.holds.lock().unwrap().extend(["/api/task/".to_string(), "/api/tasklifetime?".to_string()]);
    f.invoke_toggle(0, false);
    f.invoke_export_selected();
    e.wait("выгрузка читает заявку", || e.count("/api/task/") + e.count("/api/tasklifetime?") > 0);
    pick_folder(&e, Some(other.clone()));
    e.world.holds.lock().unwrap().clear();
    let said = e.worked();
    assert!(said.starts_with("Готово"), "{said}");
    assert_eq!(saved_dir(&e), other.display().to_string(), "выбранная во время выгрузки не затёрта её папкой");
}

fn asking_puts_the_request_on_the_clipboard(jobs: &Jobs) {
    let e = env("b5", jobs);
    e.listed("принтер", 3);
    let f = &e.app.finder;
    e.world.holds.lock().unwrap().push("/api/task/900".into());
    f.invoke_pick(0, false, false);
    assert!(!f.get_can_ask(), "пока заявка читается — нельзя");
    f.invoke_ask_base();
    e.world.holds.lock().unwrap().clear();
    e.previewed();
    assert!(f.get_can_ask() && e.clip.borrow().is_empty(), "прочитана — можно, а спрошенное раньше времени запроса не дало");
    let asked = e.paths().len();
    let since = posted();
    f.invoke_ask_base();
    assert!(!f.get_can_ask(), "пока готовится запрос — нельзя");
    wait_posted("запрос агенту готов", since, 1, Duration::from_secs(6));
    e.wait("запрос в буфере", || !e.clip.borrow().is_empty() && f.get_can_ask());
    let text = e.clip.borrow()[0].clone();
    assert!(text.contains("#900") && text.contains("Описание заявки 900."), "номер и текст заявки: {text}");
    assert!(text.contains("ещё нет"), "сказано, что в базе её нет: {text}");
    e.fence();
    assert_eq!(e.paths().len(), asked, "запросов к серверу нет: {:?}", e.paths());
}

fn asking_says_the_ticket_is_in_the_base(jobs: &Jobs) {
    let e = env("b5-there", jobs);
    e.listed("принтер", 3);
    let f = &e.app.finder;
    f.invoke_pick(1, false, false);
    e.previewed();
    export(&e, &[1]);
    f.invoke_ask_base();
    e.wait("запрос в буфере", || !e.clip.borrow().is_empty());
    let text = e.clip.borrow()[0].clone();
    assert!(text.contains("В базе знаний: tickets/") && !text.contains("ещё нет"), "в базе есть: {text}");
}

fn something_copied_meanwhile_is_kept(jobs: &Jobs) {
    let e = env("b5-meanwhile", jobs);
    e.listed("принтер", 3);
    let f = &e.app.finder;
    f.invoke_pick(0, false, false);
    e.previewed();
    f.invoke_ask_base();
    e.seq.set(e.seq.get() + 1);
    e.wait("запрос готов", || f.get_can_ask() && !f.get_work_message().is_empty());
    assert!(e.clip.borrow().is_empty(), "чужое в буфере не затёрто");
    assert!(f.get_work_message().contains("скопировали"), "и сказано: {}", f.get_work_message());
}

#[test]
fn finder_base() {
    run(&[
        ("Р заход при спрятанном окне", a_pass_while_hidden_is_seen_on_reopening),
        ("Р выгрузка из панели", an_export_from_the_panel_is_seen),
        ("Р база у заявки по номеру", a_number_has_its_base_too),
        ("B1 свежая, устарела, нет", the_column_says_fresh_stale_or_missing),
        ("B2 после выгрузки", after_export_the_row_is_fresh),
        ("B2 после захода", the_auto_pass_rereads_the_base_and_shows_its_line),
        ("B2 беда в заходе", a_troubled_pass_is_marked),
        ("B3 захода не было", before_any_pass_the_state_says_whether_it_runs),
        ("B3 настройки сменились", the_header_follows_the_settings),
        ("B4 выбор папки", a_chosen_folder_is_saved_and_read),
        ("B4 отмена", a_cancelled_pick_changes_nothing),
        ("B4 только чтение", a_read_only_board_keeps_the_folder_to_itself),
        ("B4 плохое имя", a_bad_folder_name_is_told_and_not_saved),
        ("B4 годная после негодной", a_good_folder_takes_the_message_away),
        ("B4 папка не сохранилась", a_folder_that_was_not_saved_is_told),
        ("B4 выбор во время выгрузки", a_folder_chosen_during_an_export_wins),
        ("B5 запрос в буфер", asking_puts_the_request_on_the_clipboard),
        ("B5 заявка есть в базе", asking_says_the_ticket_is_in_the_base),
        ("B5 скопировали другое", something_copied_meanwhile_is_kept),
    ]);
}
