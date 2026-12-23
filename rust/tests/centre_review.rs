//! Окно «База знаний» (1.5.0): находки двух рецензентов — каждая сначала красной проверкой. Переключили галочку посреди захода — сделанное не
//! пропадает; ручная выгрузка новее, чем знает автообновление; папку сменили посреди выгрузки; выбранная строка — заявка, а не место;
//! отказ git, папка базы, устаревшие и пропавшие файлы — в самом окне, а не только в правилах.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::*;
use look::Role;
use serde_json::json;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use std::fs;
use std::time::Duration;
use ticketboard::{JournalData, TileData};
use world::{Env, card_key, run};

const PUSH: &str = "Отправить в GitHub сейчас";
const NEWER: &str = "2026-10-14T15:30:00+03:00";

fn hold(e: &Env, path: &str) {
    e.world.holds.lock().unwrap().push(path.into());
}

fn release(e: &Env) {
    e.world.holds.lock().unwrap().clear();
}

/// На сервере заявку изменили.
fn changed(e: &Env, id: i32) {
    e.world.cards.lock().unwrap().iter_mut().find(|r| r.id == id).expect("заявка есть на сервере").changed = NEWER.into();
}

fn base_of(e: &Env, id: i32) -> i32 {
    rows(e).iter().find(|r| r.id == id).unwrap_or_else(|| panic!("#{id} нет в таблице")).base
}

/// Заход кнопкой, до конца; файл заявки 901 лёг и свежий.
fn exported(e: &Env) {
    press(e, Key::F5);
    pass_over(e);
    e.wait("файл заявки в базе и свежий", || base_of(e, 901) == 1);
}

/// Автообновление без захода: строки сервера — новые, базу никто не трогал.
fn synced(e: &Env) {
    assert!(e.app.auto_sync_now(), "проверка сама: автообновление началось");
    e.wait("автообновление кончилось", || !e.app.auto_sync_running());
}

// ---------- переключили посреди захода ----------

#[cfg(unix)]
fn a_switch_while_a_pass_pushes_keeps_what_was_done(jobs: &Jobs) {
    let e = boot("cr-switch-push", jobs, Setup { settings: json!({"KnowledgeGitPush": true}), ..Setup::default() });
    let rig = Rig::new(&e);
    let hold = Hold::new(&e, &rig);
    opened(&e);
    press(&e, Key::F5);
    hold.reached(&e);
    tick_box(&e, "Мои закрытые");
    hold.release();
    pass_over(&e);
    assert_eq!(hold.pushes(), 1, "проверка сама: заход отправлял");
    e.wait("GitHub перечитан", || tiles(&e)[2].1 == "всё отправлено");
    let said = said(&e);
    assert_eq!(said.first().map(String::as_str), Some("Отправлено в GitHub"), "отправка — в журнале: {said:?}");
    assert!(said.iter().any(|l| l == "#901 Заявка 901 — добавлена"), "и записанная заявка: {said:?}");
}

fn a_switch_while_a_pass_writes_keeps_what_was_written(jobs: &Jobs) {
    let e = boot("cr-switch-write", jobs, Setup { cards: vec![card(901, "InProgress"), card(902, "InProgress")], ..Setup::default() });
    opened(&e);
    synced(&e); // строки известны: заход не читает карточки по одной заранее
    hold(&e, "/api/tasklifetime?taskid=902");
    assert!(e.app.auto_export_now(), "проверка сама: заход начался");
    e.wait("файл первой заявки лёг, вторая ждёт сервера", || !e.base_files().is_empty());
    tick_box(&e, "Мои закрытые");
    release(&e);
    pass_over(&e);
    e.wait("в журнале — записанное", || said(&e).iter().any(|l| l == "#901 Заявка 901 — добавлена"));
    assert!(!said(&e).iter().any(|l| l.contains("Всё свежее")), "остановленный заход не говорит «всё свежее»: {:?}", said(&e));
}

/// Посреди захода сменили одно из двух: учётную запись или папку. Записанное прежним заходом — не о том, что теперь в окне.
fn a_pass_of_another_account_or_folder_is_not_told(jobs: &Jobs) {
    type Change = fn(&mut ticketboard::settings::Settings);
    let changes: [(&str, Change); 2] =
        [("учётная запись", |s| s.login = "другой".into()), ("папка", |s| s.knowledge_dir = "другая база".into())];
    for (n, (what, change)) in changes.into_iter().enumerate() {
        let cards = vec![card(901, "InProgress"), card(902, "InProgress")];
        let e = boot(&format!("cr-other-{n}"), jobs, Setup { cards, ..Setup::default() });
        opened(&e);
        synced(&e);
        hold(&e, "/api/tasklifetime?taskid=902");
        assert!(e.app.auto_export_now(), "проверка сама: заход начался");
        e.wait("файл первой заявки лёг, вторая ждёт сервера", || !e.base_files().is_empty());
        apply(&e, change);
        release(&e);
        pass_over(&e);
        settle(&e.jobs, Duration::ZERO, || true);
        assert_eq!(said(&e), Vec::<String>::new(), "{what} другая — итог прежнего захода не о ней");
    }
}

fn a_stopped_pass_that_did_nothing_says_nothing(jobs: &Jobs) {
    let e = boot("cr-stop-idle", jobs, Setup::default());
    opened(&e);
    synced(&e);
    hold(&e, "/api/tasklifetime?taskid=901");
    assert!(e.app.auto_export_now());
    e.wait("заход ждёт сервера", || e.count("/api/tasklifetime?taskid=901") > 0);
    tick_box(&e, "Мои закрытые");
    release(&e);
    pass_over(&e);
    settle(&e.jobs, Duration::ZERO, || true);
    assert_eq!(said(&e), Vec::<String>::new());
}

/// Закрытые уже проверены (новых нет), открытые ждут сервера — и тут щелчок по галочке.
fn a_pass_stopped_between_its_parts_does_not_say_all_is_fresh(jobs: &Jobs) {
    let e = boot("cr-cut", jobs, Setup { settings: json!({"AutoExportClosed": true}), ..Setup::default() });
    opened(&e);
    synced(&e);
    hold(&e, "/api/tasklifetime?taskid=901");
    assert!(e.app.auto_export_now());
    e.wait("открытая часть ждёт сервера", || e.count("/api/tasklifetime?taskid=901") > 0);
    tick_box(&e, "В GitHub — сами");
    release(&e);
    pass_over(&e);
    settle(&e.jobs, Duration::ZERO, || true);
    assert!(!said(&e).iter().any(|l| l.contains("свежее")), "открытых заход не проверил: {:?}", said(&e));
}

/// Галочку закрытых сняли и вернули: выгрузка продолжает с того места, где была, а не с недели назад.
fn off_and_on_again_goes_on_from_the_same_mark(jobs: &Jobs) {
    let mark = "2026-09-01T10:00:00+03:00";
    let settings = json!({"AutoExportClosed": true, "AutoExportSince": mark, "AutoExportSeen": [5], "AutoExportDir": "", "AutoExportMarkReach": "Mine"});
    let e = boot("cr-mark", jobs, Setup { settings, ..Setup::default() });
    apply(&e, |s| s.auto_export_dir = Some(s.knowledge_dir.clone()));
    opened(&e);
    let since = || e.settings()["AutoExportSince"].as_str().map(|d| chrono::DateTime::parse_from_rfc3339(d).unwrap());
    let was = chrono::DateTime::parse_from_rfc3339(mark).unwrap();
    assert_eq!(since(), Some(was), "проверка сама: отметка на месте");
    tick_box(&e, "Мои закрытые");
    assert_eq!(since(), None, "выключили — в настройках отметки нет");
    tick_box(&e, "Мои закрытые");
    assert_eq!(since(), Some(was), "вернули — с того же места");
    assert_eq!(e.settings()["AutoExportSeen"], json!([5]));
    // охват за это время другой (зеркало шире) — прежняя отметка ему не служит
    tick_box(&e, "Мои закрытые");
    apply(&e, |s| s.auto_export_reach = ticketboard::export::closed::ExportReach::All);
    tick_box(&e, "Все заявки");
    assert_eq!(since(), None, "другой охват начинает сам");
}

// ---------- свежий ли файл ----------

fn the_table_tells_stale_missing_and_fresh_apart(jobs: &Jobs) {
    let e = boot("cr-stale", jobs, Setup { cards: vec![card(901, "InProgress"), card(902, "InProgress")], ..Setup::default() });
    opened(&e);
    exported(&e);
    e.wait("и вторая", || base_of(&e, 902) == 1);
    // автообновление узнало новую дату, а заход её не выгружал: строка захода (прежняя) не должна победить
    changed(&e, 901);
    synced(&e);
    let file = e.base_files().into_iter().find(|n| n.starts_with("902")).expect("файл второй заявки");
    let month = e.base.join("tickets").join("2026-10");
    fs::remove_file(month.join(file)).unwrap();
    open(&e);
    e.wait("устарела и пропала — разные", || base_of(&e, 901) == 2 && base_of(&e, 902) == 3);
    assert_eq!((tiles(&e)[1].1.as_str(), tiles(&e)[1].2), ("устарело 1 · нет в базе 1", 3));
}

/// Состояния строки — словами на экране, а не только числами в модели; и действие программы чтения с экрана — той же строки.
fn a_row_tells_its_state_in_words(jobs: &Jobs) {
    let e = boot("cr-words", jobs, Setup { cards: vec![card(901, "InProgress"), card(902, "InProgress")], ..Setup::default() });
    opened(&e);
    let centre = &e.app.centre;
    let say = |base: i32, sent: i32| {
        let mut row = rows(&e)[0].clone();
        (row.base, row.sent) = (base, sent);
        centre.get_rows().set_row_data(0, row.clone());
        slint::platform::update_timers_and_animations();
        look::texts_in(centre, look::place(centre, &row_name(&row), Role::ListItem)).split_off(3)
    };
    let words = [say(0, 0), say(1, 1), say(2, 2), say(3, 0), say(4, 0)];
    assert_eq!(words, [["—", "—"], ["● свежая", "✓"], ["◐ устарела", "ждёт"], ["— нет", "—"], ["? не проверить", "—"]]);
    let second = rows(&e)[1].clone();
    look::one(centre, &row_name(&second), Role::ListItem).invoke_accessible_default_action();
    assert_eq!(e.app.window.get_selected_key().as_str(), card_key(second.id));
}

/// Что окно получило — плитка, журнал, папка, адрес, — то на экране и написано.
fn what_the_window_is_given_is_written_on_it(jobs: &Jobs) {
    let e = boot("cr-given", jobs, Setup::default());
    opened(&e);
    let centre = &e.app.centre;
    let written = |text: &str| !look::find(centre, text, Role::Text).is_empty();
    assert!(written("С запуска заходов ещё не было"), "пустой журнал говорит, что пуст");
    let tile = TileData {
        title: "Плитка".into(),
        value: "42".into(),
        note: "заметка".into(),
        note_tone: 1,
        detail: "подробность".into(),
        detail_tone: 0,
    };
    centre.get_tiles().set_row_data(0, tile);
    centre.set_journal(slint::ModelRc::new(slint::VecModel::from(vec![JournalData {
        time: "11:42".into(),
        text: "строка журнала".into(),
        tone: 1,
    }])));
    centre.set_folder("Папка базы".into());
    centre.set_server("origin/main".into());
    centre.set_address("https://git.example/kb".into());
    slint::platform::update_timers_and_animations();
    let missing: Vec<&str> = [
        "Плитка",
        "42",
        "заметка",
        "подробность",
        "11:42",
        "строка журнала",
        "Папка базы",
        "GitHub: origin/main",
        "https://git.example/kb",
    ]
    .into_iter()
    .filter(|text| !written(text))
    .collect();
    assert_eq!(missing, Vec::<&str>::new());
    assert!(!written("С запуска заходов ещё не было") && !written("Открытых заявок на доске нет"));
    centre.set_rows(slint::ModelRc::default());
    slint::platform::update_timers_and_animations();
    assert!(written("Открытых заявок на доске нет"), "пустая таблица говорит, что пуста");
}

fn a_manual_export_newer_than_the_last_sync_is_fresh(jobs: &Jobs) {
    let e = boot("cr-manual", jobs, Setup::default());
    opened(&e);
    synced(&e);
    changed(&e, 901); // комментарий пришёл после автообновления — затем и жмут «В базу знаний»
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.set_panel_open(true);
    e.app.window.invoke_export_to_base();
    e.wait("выгрузка из панели кончилась", || !e.app.window.get_exporting_to_base());
    e.wait("папка прочитана заново", || value(&e, 0) == "1");
    assert_eq!(base_of(&e, 901), 1, "файл новее, чем знает автообновление, — он свежий, а не «устарела»");
}

fn a_pass_with_nothing_to_say_still_reads_the_folder_again(jobs: &Jobs) {
    let e = boot("cr-silent", jobs, Setup::default());
    opened(&e);
    exported(&e);
    // включена одна отправка, а папка — не репозиторий: заходу сказать нечего
    apply(&e, |s| (s.knowledge_open_tickets, s.knowledge_git_push) = (false, true));
    e.wait("окно прочитало папку", || base_of(&e, 901) == 1);
    let before = said(&e);
    changed(&e, 901);
    press(&e, Key::F5);
    pass_over(&e);
    assert_eq!(said(&e), before, "проверка сама: сказать было нечего");
    e.wait("обновили — и видно, что файл устарел", || base_of(&e, 901) == 2);
}

// ---------- папку сменили посреди выгрузки ----------

fn choose(e: &Env, name: &str) -> String {
    let other = e.dir.join(name);
    fs::create_dir_all(&other).unwrap();
    let folder = other.display().to_string();
    let chosen = folder.clone();
    e.app.use_folder_picker(move |_| Some(chosen.clone()));
    e.app.finder.invoke_choose_folder();
    folder
}

fn a_window_export_into_the_old_folder_is_not_told_in_the_new_one(jobs: &Jobs) {
    let e = boot("cr-old-export", jobs, Setup::default());
    for what in ["папка настройками", "папка кнопкой", "учётная запись"] {
        *e.world.rows.lock().unwrap() = vec![world::row(905)];
        opened(&e);
        e.app.window.invoke_open_search();
        e.find("");
        hold(&e, "/api/task/905");
        e.app.finder.invoke_toggle_all();
        let asked = e.count("/api/task/905");
        e.app.finder.invoke_export_selected();
        e.wait("выгрузка ждёт сервера", || e.count("/api/task/905") > asked);
        match what {
            "папка настройками" => {
                let other = e.dir.join("new-base").display().to_string();
                apply(&e, |s| s.knowledge_dir = other);
            }
            "папка кнопкой" => drop(choose(&e, "picked")),
            _ => apply(&e, |s| s.login = "другой".into()),
        }
        let chosen = e.settings()["KnowledgeDir"].clone();
        release(&e);
        e.wait("выгрузка кончилась", || !e.app.finder.get_working());
        settle(&e.jobs, Duration::ZERO, || true);
        assert_eq!(said(&e), Vec::<String>::new(), "другая — {what}: журнал не о прежней");
        assert_eq!(e.settings()["KnowledgeDir"], chosen, "выбор человека, сделанный позже, начатая выгрузка не отменяет");
    }
}

fn the_search_window_follows_the_folder_of_the_settings(jobs: &Jobs) {
    let e = boot("cr-search-dir", jobs, Setup::default());
    *e.world.rows.lock().unwrap() = vec![world::row(905)];
    e.app.window.invoke_open_search(); // окно уже показали — папка в нём уже есть
    assert_eq!(e.app.finder.get_folder().as_str(), e.base.display().to_string(), "проверка сама: прежняя папка");
    let other = e.dir.join("new-base");
    apply(&e, |s| s.knowledge_dir = other.display().to_string());
    assert_eq!(e.app.finder.get_folder().as_str(), other.display().to_string(), "папку сменили в «Настройках» — окно поиска о ней знает");
    e.find("");
    e.app.finder.invoke_toggle_all();
    e.app.finder.invoke_export_selected();
    e.wait("выгрузка кончилась", || !e.app.finder.get_working());
    assert!(other.join("tickets").is_dir() && !e.base.join("tickets").exists(), "и выгружает в неё, а не в прежнюю");
    assert_eq!(e.settings()["KnowledgeDir"], json!(other.display().to_string()), "настройку прежней папкой не затирает");
}

fn a_panel_export_into_the_old_folder_is_not_told_in_the_new_one(jobs: &Jobs) {
    let e = boot("cr-old-panel", jobs, Setup::default());
    opened(&e);
    e.app.window.invoke_open_search();
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.set_panel_open(true);
    hold(&e, "/api/task/901");
    e.app.window.invoke_export_to_base();
    choose(&e, "picked");
    release(&e);
    e.wait("выгрузка из панели кончилась", || !e.app.window.get_exporting_to_base());
    assert_eq!(said(&e), Vec::<String>::new());
}

fn a_switch_during_a_panel_export_keeps_its_line(jobs: &Jobs) {
    let e = boot("cr-switch-panel", jobs, Setup::default());
    opened(&e);
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.set_panel_open(true);
    hold(&e, "/api/task/901");
    e.app.window.invoke_export_to_base();
    tick_box(&e, "Мои закрытые");
    release(&e);
    e.wait("выгрузка из панели кончилась", || !e.app.window.get_exporting_to_base());
    assert_eq!(said(&e).len(), 1, "папка та же — и запись на месте: {:?}", said(&e));
}

fn an_export_that_failed_is_told_as_a_trouble(jobs: &Jobs) {
    let e = boot("cr-failed", jobs, Setup::default());
    opened(&e);
    e.world.errors.lock().unwrap().insert(901, 403);
    e.app.window.invoke_select(card_key(901).into());
    e.app.window.set_panel_open(true);
    e.app.window.invoke_export_to_base();
    e.wait("выгрузка из панели кончилась", || !e.app.window.get_exporting_to_base());
    let told = journal(&e);
    assert!(told[0].0.starts_with("#901: ") && told[0].1 == 3, "неудача панели — тоном беды: {told:?}");
    // из окна поиска: одна заявка не далась; потом — всё вышло
    *e.world.rows.lock().unwrap() = vec![world::row(905), world::row(906)];
    e.world.errors.lock().unwrap().insert(905, 403);
    e.app.window.invoke_open_search();
    e.find("");
    e.app.finder.invoke_toggle_all();
    for (tone, what) in [(3, "не далась одна"), (1, "всё вышло")] {
        e.app.finder.invoke_export_selected();
        e.wait("выгрузка из окна поиска кончилась", || !e.app.finder.get_working());
        let told = journal(&e);
        assert!(told[0].0.starts_with("Из окна поиска: ") && told[0].1 == tone, "{what}: {told:?}");
        e.world.errors.lock().unwrap().clear();
    }
}

// ---------- выбранная строка ----------

fn selected(e: &Env) -> Vec<i32> {
    rows(e)
        .iter()
        .filter(|r| look::find(&e.app.centre, &row_name(r), Role::ListItem).iter().any(|x| x.accessible_item_selected().unwrap_or(false)))
        .map(|r| r.id)
        .collect()
}

fn done(e: &Env, id: i32) {
    e.app.window.invoke_select(card_key(id).into());
    e.app.window.invoke_move_to(3);
    e.app.window.invoke_select("".into());
}

fn the_chosen_row_is_the_ticket_not_the_place(jobs: &Jobs) {
    let cards = [901, 902, 903].map(|n| card(n, "Inbox")).to_vec();
    let e = boot("cr-row", jobs, Setup { cards, ..Setup::default() });
    opened(&e);
    let order = ids(&e);
    press(&e, Key::DownArrow);
    press(&e, Key::DownArrow);
    assert_eq!(selected(&e), [order[1]], "проверка сама: выбрана вторая");
    done(&e, order[0]);
    assert_eq!(selected(&e), [order[1]], "строка выше ушла — выбрана та же заявка");
    press(&e, Key::Return);
    assert_eq!(e.app.window.get_selected_key().as_str(), card_key(order[1]), "Enter показывает её, а не ту, что стала на её место");
    done(&e, order[1]);
    assert_eq!(selected(&e), Vec::<i32>::new(), "самой заявки в таблице нет — не выбрано ничего");
    press(&e, Key::Return);
    assert_eq!(e.app.window.get_selected_key().as_str(), "", "и Enter ничего не открывает");
    press(&e, Key::DownArrow);
    assert_eq!(selected(&e), [order[2]], "стрелка начинает сначала");
}

fn a_row_chosen_by_mouse_is_the_ticket_too(jobs: &Jobs) {
    let cards = [901, 902, 903].map(|n| card(n, "Inbox")).to_vec();
    let e = boot("cr-row-mouse", jobs, Setup { cards, ..Setup::default() });
    opened(&e);
    let order = ids(&e);
    look::click(e.app.centre.window(), &e.app.centre, &row_name(&rows(&e)[1]), Role::ListItem);
    assert_eq!(selected(&e), [order[1]], "проверка сама: щелчок выбрал вторую");
    done(&e, order[0]);
    assert_eq!(selected(&e), [order[1]], "строка выше ушла — выбрана та же заявка");
}

// ---------- кнопки ----------

fn the_push_button_waits_for_the_auto_sync_stage(jobs: &Jobs) {
    let e = boot("cr-push-sync", jobs, Setup::default());
    let rig = Rig::new(&e);
    rig.change("правка");
    opened(&e);
    assert!(e.app.centre.get_can_push(), "проверка сама: отправить можно");
    hold(&e, "/api/task?");
    press(&e, Key::F5);
    assert!(!e.app.centre.get_can_push(), "идёт автообновление захода — отправка заняла бы его место");
    click(&e, PUSH);
    e.app.centre.invoke_push();
    assert!(!e.app.auto_export_running(), "и не началась");
    release(&e);
    pass_over(&e);
    assert!(said(&e).iter().any(|l| l == "#901 Заявка 901 — добавлена"), "заход прошёл целиком: {:?}", said(&e));
}

fn the_folder_button_makes_the_folder_only_on_an_own_board(jobs: &Jobs) {
    let e = boot("cr-folder", jobs, Setup::default());
    let _ = fs::remove_dir_all(&e.base);
    opened(&e);
    click(&e, "Открыть папку");
    assert!(e.base.is_dir(), "своя доска: папки ещё нет — создана");
    assert_eq!(e.app.centre.get_trouble(), "");
    let e = boot("cr-folder-ro", jobs, Setup { owner: false, ..Setup::default() });
    let _ = fs::remove_dir_all(&e.base);
    opened(&e);
    click(&e, "Открыть папку");
    assert!(!e.base.exists(), "только чтение: программа не пишет ничего и нигде");
    let trouble = e.app.centre.get_trouble().to_string();
    assert!(trouble.contains("Не открыть папку: папки нет"), "и говорит почему: {trouble}");
    fs::create_dir_all(&e.base).unwrap();
    click(&e, "Открыть папку");
    assert!(!e.app.centre.get_trouble().contains("Не открыть"), "папка появилась — жаловаться не на что");
}

fn a_git_refusal_is_told_in_the_strip_and_the_button_still_answers(jobs: &Jobs) {
    let e = boot("cr-refused", jobs, Setup { settings: json!({"KnowledgeGitPush": true}), ..Setup::default() });
    let rig = Rig::new(&e);
    git(&rig.work, &["branch", "--unset-upstream"]);
    opened(&e);
    let trouble = e.app.centre.get_trouble().to_string();
    assert!(trouble.starts_with("GitHub: ") && trouble.contains("upstream"), "почему — полосой: {trouble:?}");
    assert_eq!(tiles(&e)[2].1, "отправка не выйдет");
    assert_eq!(e.app.centre.get_server(), "", "сервера у ветки нет");
    // починили сами — кнопка не серая и отправляет, окно перечитывает git
    git(&rig.work, &["branch", "-u", "origin/main"]);
    rig.change("правка");
    assert!(e.app.centre.get_can_push(), "отказ — не повод запирать кнопку: нажать — самый короткий способ проверить");
    click(&e, PUSH);
    e.wait("отправлено, и полосы нет", || e.app.centre.get_trouble().is_empty() && tiles(&e)[2].1 == "всё отправлено");
    assert_eq!(rig.remote_seed(), "правка");
}

#[test]
fn centre_review() {
    run(&[
        #[cfg(unix)]
        ("галочка, пока заход отправляет", a_switch_while_a_pass_pushes_keeps_what_was_done),
        ("галочка, пока заход пишет", a_switch_while_a_pass_writes_keeps_what_was_written),
        ("посреди захода — другая учётная запись или папка", a_pass_of_another_account_or_folder_is_not_told),
        ("остановлен, не успев ничего", a_stopped_pass_that_did_nothing_says_nothing),
        ("остановлен между частями", a_pass_stopped_between_its_parts_does_not_say_all_is_fresh),
        ("сняли и вернули галочку", off_and_on_again_goes_on_from_the_same_mark),
        ("устарела, нет, свежая", the_table_tells_stale_missing_and_fresh_apart),
        ("состояния строки словами", a_row_tells_its_state_in_words),
        ("что дали окну, то написано", what_the_window_is_given_is_written_on_it),
        ("ручная выгрузка новее автообновления", a_manual_export_newer_than_the_last_sync_is_fresh),
        ("заходу сказать нечего", a_pass_with_nothing_to_say_still_reads_the_folder_again),
        ("выгрузка окна поиска в прежнюю папку", a_window_export_into_the_old_folder_is_not_told_in_the_new_one),
        ("окно поиска знает о папке настроек", the_search_window_follows_the_folder_of_the_settings),
        ("выгрузка панели в прежнюю папку", a_panel_export_into_the_old_folder_is_not_told_in_the_new_one),
        ("галочка посреди выгрузки панели", a_switch_during_a_panel_export_keeps_its_line),
        ("неудачная выгрузка", an_export_that_failed_is_told_as_a_trouble),
        ("выбрана заявка, а не место", the_chosen_row_is_the_ticket_not_the_place),
        ("выбрана мышью — тоже заявка", a_row_chosen_by_mouse_is_the_ticket_too),
        ("отправка во время автообновления", the_push_button_waits_for_the_auto_sync_stage),
        ("открыть папку", the_folder_button_makes_the_folder_only_on_an_own_board),
        ("отказ git", a_git_refusal_is_told_in_the_strip_and_the_button_still_answers),
    ]);
}
