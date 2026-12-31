//! Окно «Поиск заявок»: строка с условиями-фишками, номер, готовые и свои поиски, порядок списка (1.2.0, правила L1–L11
//! карточки 1.2.0-3; docs/HISTORY.md 2026-12-22). Тексты фишек и разбор проверены в `tests/conditions.rs` — здесь только то,
//! что окно ими пользуется: что ушло на сервер, что в форме и в settings.json.

mod common;
#[path = "common/finder_world.rs"]
mod world;

use chrono::Months;
use common::window::{Jobs, posted, wait_posted};
use serde_json::{Value, json};
use slint::Model;
use std::time::Duration;
use ticketboard::intraservice::Client;
use world::{Env, Opts, run};

fn env(name: &str, jobs: &Jobs) -> Env {
    Env::new(name, jobs, Opts::default())
}

fn typed_executor_goes_into_the_request_and_a_chip(jobs: &Jobs) {
    let e = env("l-exec", jobs);
    let f = &e.app.finder;
    f.set_mine(true);
    e.listed("принтер исп: Петров", 5);
    assert!(e.count("/api/user?") > 0 && e.paths().iter().any(|p| p.contains("search=Петров")), "человек искался: {:?}", e.paths());
    let q = e.last_list();
    assert!(q.contains("ExecutorIds=55&"), "исполнитель — найденный в справочнике: {q}");
    assert!(q.contains("search=принтер&"), "в поиск по словам — только слова: {q}");
    assert_eq!(f.get_words(), "принтер", "в строке остались слова");
    assert_eq!(f.get_executor(), "Петров", "условие — в форме");
    assert!(!f.get_mine(), "набранный исполнитель снимает «я»");
    assert!(e.chips().contains(&"Исполнитель: Петров".to_string()), "фишка: {:?}", e.chips());
}

fn typed_service_goes_to_the_list(jobs: &Jobs) {
    let e = env("l-service", jobs);
    e.listed("принтер сервис: Печать", 5);
    let f = &e.app.finder;
    let index = f.get_service_index();
    assert!(index > 0, "сервис выбран в списке формы");
    assert!(f.get_service_choices().row_data(index as usize).unwrap().contains("Печать"), "именно «Печать»");
    assert!(e.last_list().contains("ServiceIds=900&"), "номер сервиса в запросе: {}", e.last_list());
    assert_eq!(f.get_words(), "принтер");
}

fn typed_status_and_type_go_to_the_lists(jobs: &Jobs) {
    let e = env("l-status", jobs);
    e.listed("статус: ожидание тип: инцидент", 5);
    let f = &e.app.finder;
    assert_eq!(f.get_status_index(), 4, "второй статус сервера — после «любой», «закрытые», «открытые»");
    let q = e.last_list();
    assert!(q.contains("StatusIds=38&") && q.contains("TypeIds=3&"), "статус и тип в запросе: {q}");
    assert!(f.get_type_index() > 0, "тип выбран в списке формы");
    assert_eq!(f.get_words(), "");
}

fn unclear_condition_searches_nothing_and_keeps_the_list(jobs: &Jobs) {
    let e = env("l-unclear", jobs);
    e.listed("принтер", 5);
    let asked = e.lists().len();
    let f = &e.app.finder;
    f.set_words("сервис: такогонет".into());
    f.invoke_search();
    assert!(!f.get_busy(), "ничего не ищется");
    e.fence();
    assert_eq!(e.lists().len(), asked, "запроса списка нет: {:?}", e.lists());
    assert!(f.get_message().contains("такогонет"), "сказано, что не понято: {}", f.get_message());
    assert_eq!(f.get_rows().row_count(), 5, "строки на экране остались");
    assert!(f.get_stale(), "список — не по тому, что в строке");
}

fn unclear_condition_is_not_overwritten_by_a_late_answer(jobs: &Jobs) {
    let e = env("l-late", jobs);
    let f = &e.app.finder;
    e.world.holds.lock().unwrap().push("/api/task?".into());
    f.set_words("принтер".into());
    f.invoke_search();
    e.wait("запрос дошёл до сервера", || e.lists().len() == 1);
    f.set_words("сервис: такогонет".into());
    f.invoke_search();
    let since = posted();
    e.world.holds.lock().unwrap().clear();
    wait_posted("ответ прежнего поиска", since, 1, Duration::from_secs(6));
    e.wait("ответ разобран окном", || e.jobs.lock().unwrap().is_empty());
    assert!(f.get_message().contains("такогонет"), "поздний ответ не затирает сообщение: {}", f.get_message());
    assert_eq!(f.get_rows().row_count(), 0, "и строк прежнего поиска не приносит");
    assert!(!f.get_busy());
}

fn dropping_a_chip_with_a_list_searches_again(jobs: &Jobs) {
    let e = env("l-drop", jobs);
    e.listed("принтер исп: Петров", 5);
    let asked = e.lists().len();
    let key = e.chip_key("Исполнитель");
    e.app.finder.invoke_drop_chip(key.into());
    e.wait("новый поиск", || e.lists().len() == asked + 1);
    e.done();
    let q = e.last_list();
    assert!(!q.contains("ExecutorIds"), "условия нет в запросе: {q}");
    assert!(q.contains("search=принтер&"), "остальное на месте: {q}");
    assert!(!e.chips().iter().any(|c| c.starts_with("Исполнитель")), "фишки нет: {:?}", e.chips());
    assert_eq!(e.app.finder.get_executor(), "");
}

fn dropping_a_chip_without_a_search_only_removes_it(jobs: &Jobs) {
    let e = env("l-drop-idle", jobs);
    let f = &e.app.finder;
    f.set_executor("Петров".into());
    f.invoke_edited();
    let key = e.chip_key("Исполнитель");
    f.invoke_drop_chip(key.into());
    assert!(!f.get_busy(), "искать нечего");
    e.fence();
    assert_eq!(e.lists().len(), 0, "запроса нет");
    assert!(e.chips().is_empty(), "фишки нет: {:?}", e.chips());
    assert_eq!(f.get_executor(), "");
}

/// Что должно быть после открытия заявки по номеру.
fn number_opened(e: &Env, asked_before: usize) {
    let f = &e.app.finder;
    e.done();
    e.previewed();
    assert!(e.count("/api/task/702185") > 0, "заявка прочитана по номеру: {:?}", e.paths());
    assert_eq!(e.lists().len(), asked_before, "поиска по списку нет: {:?}", e.lists());
    assert_eq!(f.get_rows().row_count(), 1, "одна строка");
    assert_eq!(f.get_selected(), 0, "она выбрана");
    assert!(f.get_preview_title().starts_with("#702185"), "и в просмотре: {}", f.get_preview_title());
    assert!(f.get_message().contains("702185"), "сообщение называет номер: {}", f.get_message());
    assert!(f.get_notes().contains("\"702185\""), "сказано, как искать словами: {}", f.get_notes());
    assert!(!f.get_can_export_found(), "«всё найденное» выгружать нечего");
}

fn a_bare_number_opens_the_ticket(jobs: &Jobs) {
    let e = env("l-number", jobs);
    e.world.cards.lock().unwrap().push(world::row(702185));
    e.listed("принтер", 5);
    let last = e.settings()["LastSearch"].clone();
    assert_eq!(last["Words"], "принтер", "обычный поиск запомнен");
    let asked = e.lists().len();
    e.app.finder.set_words("702185".into());
    e.app.finder.invoke_search();
    number_opened(&e, asked);
    assert_eq!(e.settings()["LastSearch"], last, "номер в «последний поиск» не пишется");
}

fn a_number_with_a_hash_opens_the_ticket(jobs: &Jobs) {
    let e = env("l-hash", jobs);
    e.world.cards.lock().unwrap().push(world::row(702185));
    e.app.finder.set_mine(true);
    e.app.finder.set_words("#702185".into());
    e.app.finder.invoke_search();
    number_opened(&e, 0);
}

fn missing_number_becomes_a_word_search(jobs: &Jobs, code: u16) {
    let e = env(&format!("l-{code}"), jobs);
    e.world.errors.lock().unwrap().insert(702185, code);
    let f = &e.app.finder;
    f.set_status_index(1);
    e.find("702185");
    assert_eq!(f.get_rows().row_count(), 5, "показан поиск по словам: {}", f.get_message());
    let q = e.last_list();
    assert!(q.contains("search=702185&"), "число — в словах: {q}");
    assert!(q.contains("StatusIds=28&"), "остальные условия формы действуют: {q}");
    let notes = f.get_notes().to_string();
    assert!(notes.contains("702185") && notes.to_lowercase().contains("нет"), "сказано, что такой заявки нет: {notes}");
}

fn number_404_searches_words(jobs: &Jobs) {
    missing_number_becomes_a_word_search(jobs, 404);
}

fn number_403_searches_words(jobs: &Jobs) {
    missing_number_becomes_a_word_search(jobs, 403);
}

fn number_500_is_an_error_without_a_word_search(jobs: &Jobs) {
    let e = env("l-500", jobs);
    e.world.errors.lock().unwrap().insert(702185, 500);
    e.find("702185");
    let f = &e.app.finder;
    e.fence();
    assert!(f.get_message().contains("500"), "ошибка сервера в сообщении: {}", f.get_message());
    assert_eq!(e.lists().len(), 0, "по словам не искали: {:?}", e.lists());
    assert_eq!(f.get_rows().row_count(), 0);
}

fn a_quoted_number_is_searched_as_words(jobs: &Jobs) {
    let e = env("l-quoted", jobs);
    e.world.cards.lock().unwrap().push(world::row(702185));
    e.listed("\"702185\"", 5);
    let f = &e.app.finder;
    e.fence();
    assert!(e.last_list().contains("search=702185&"), "кавычки на сервер не идут: {}", e.last_list());
    assert_eq!(e.count("/api/task/702185"), 0, "карточку не читали");
    assert_eq!(f.get_words(), "\"702185\"", "в поле — как набрано");
    assert!(!f.get_stale(), "список — по тому, что в строке");
}

const OWN: &str = r#"[{"Name":"Мой","Filter":{"Words":"склад","Mine":false}}]"#;

fn own_env(name: &str, jobs: &Jobs, owner: bool) -> Env {
    let presets: Value = serde_json::from_str(OWN).unwrap();
    Env::new(name, jobs, Opts { owner, settings: json!({"SearchPresets": presets}), ..Opts::default() })
}

fn ready_names(e: &Env) -> Vec<(String, bool)> {
    e.app.finder.get_ready().iter().map(|r| (r.name.to_string(), r.own)).collect()
}

fn ready_list_is_built_in_ones_then_saved(jobs: &Jobs) {
    let e = own_env("l-ready", jobs, true);
    let want = [("Мои открытые", false), ("Мои закрытые за месяц", false), ("Ждут ответа", false), ("Мой", true)];
    assert_eq!(ready_names(&e), want.map(|(n, own)| (n.to_string(), own)).to_vec(), "порядок готовых поисков");
}

fn without_a_waiting_status_there_is_no_waiting_search(jobs: &Jobs) {
    let e = env("l-nowait", jobs);
    assert_eq!(ready_names(&e).len(), 3, "с открытым «Ожидание ответа» — три готовых");
    *e.world.statuses.lock().unwrap() = r#"[{"Id":31,"Name":"Открыта"},{"Id":29,"Name":"Закрыта без ответа","IsFinal":true}]"#.into();
    let url = e.url.clone();
    e.app.use_client(Some(Client::new(&url, "other", "p", Duration::from_secs(10))));
    e.app.window.invoke_open_search();
    e.wait("новые статусы", || e.app.finder.get_status_choices().row_count() == 5);
    let names: Vec<String> = ready_names(&e).into_iter().map(|r| r.0).collect();
    assert_eq!(names, ["Мои открытые", "Мои закрытые за месяц"], "закрытый «…ответа» не считается");
}

fn running_a_ready_search(jobs: &Jobs) {
    let e = env("l-run", jobs);
    let f = &e.app.finder;
    f.set_limit("77".into());
    f.invoke_run_ready(0);
    e.done();
    let q = e.last_list();
    assert!(q.contains("ExecutorIds=7&") && q.contains("StatusIds=31,38&"), "мои открытые: {q}");
    assert!(f.get_mine() && f.get_status_index() == 2, "форма показывает его условия");
    assert_eq!(e.chips(), ["Исполнитель: я", "Статус: открытые"], "и фишки");
    let active: Vec<bool> = f.get_ready().iter().map(|r| r.active).collect();
    assert_eq!(active, [true, false, false], "подсвечен он один");
    assert_eq!(f.get_limit(), "77", "предел не тронут");
    let last = e.settings()["LastSearch"].clone();
    assert!(last["Mine"] == true && last["Status"] == "Open", "стал последним поиском: {last}");
}

fn running_the_month_search_and_a_saved_one(jobs: &Jobs) {
    let e = own_env("l-month", jobs, true);
    let f = &e.app.finder;
    f.invoke_run_ready(1);
    e.done();
    let from = ticketboard::clock::now().date_naive().checked_sub_months(Months::new(1)).unwrap();
    let q = e.last_list();
    assert!(q.contains(&format!("ClosedMoreThan={}", from.format("%Y-%m-%d"))), "закрытые за месяц: {q}");
    assert!(q.contains("StatusIds=28&") && q.contains("ExecutorIds=7&"), "{q}");
    let asked = e.lists().len();
    f.invoke_run_ready(3);
    e.wait("запрос своего поиска", || e.lists().len() == asked + 1);
    e.done();
    let q = e.last_list();
    assert!(q.contains("search=склад&") && !q.contains("ExecutorIds"), "свой — по своим условиям: {q}");
    assert_eq!(f.get_words(), "склад");
    assert!(f.get_ready().row_data(3).unwrap().active);
}

fn saving_is_offered_only_for_a_new_search(jobs: &Jobs) {
    let e = env("l-can", jobs);
    let f = &e.app.finder;
    f.invoke_clear();
    assert!(!f.get_can_save_ready(), "пустую форму запоминать нечего");
    f.set_mine(true);
    f.set_status_index(2);
    f.invoke_edited();
    assert!(!f.get_can_save_ready(), "такой же, как «Мои открытые», уже есть");
    f.set_words("vpn".into());
    f.invoke_edited();
    assert!(f.get_can_save_ready(), "новый — можно");
}

fn presets(e: &Env) -> Vec<Value> {
    e.settings()["SearchPresets"].as_array().cloned().unwrap_or_default()
}

fn saving_a_search(jobs: &Jobs) {
    let e = own_env("l-save", jobs, true);
    let f = &e.app.finder;
    f.set_words("vpn".into());
    f.set_executor("Петров".into());
    f.invoke_edited();
    f.invoke_save_ready(" Мой  поиск ".into());
    let all = presets(&e);
    assert_eq!(all.len(), 2, "добавлен к бывшему: {all:?}");
    assert_eq!(all[1]["Name"], "Мой  поиск", "имя без краёв");
    assert!(all[1]["Filter"]["Words"] == "vpn" && all[1]["Filter"]["Executor"] == "Петров", "условия как в форме: {}", all[1]);
    let last = f.get_ready().iter().last().unwrap();
    assert!(last.name == "Мой  поиск" && last.own && last.active, "в списке последним и подсвечен");
    assert!(!f.get_can_save_ready(), "второй раз запоминать нечего");

    f.set_words("другое".into());
    f.invoke_edited();
    f.invoke_save_ready("МОЙ  ПОИСК".into());
    let all = presets(&e);
    assert_eq!(all.len(), 2, "то же имя в другом регистре заменяет: {all:?}");
    assert_eq!(all[1]["Filter"]["Words"], "другое");

    f.invoke_save_ready("   ".into());
    f.invoke_save_ready("".into());
    assert_eq!(presets(&e).len(), 2, "пустое имя — ничего");

    f.set_words("третье".into());
    f.invoke_edited();
    f.invoke_save_ready("Две\nстроки".into());
    let name = presets(&e)[2]["Name"].as_str().unwrap().to_string();
    assert!(!name.contains('\n'), "имя — одной строкой: {name:?}");
}

fn forgetting_a_search(jobs: &Jobs) {
    let e = own_env("l-forget", jobs, true);
    let f = &e.app.finder;
    f.invoke_run_ready(3);
    e.done();
    f.invoke_forget_ready(0);
    assert_eq!((presets(&e).len(), f.get_ready().row_count()), (1, 4), "готовый забыть нельзя");
    f.invoke_forget_ready(4);
    assert_eq!((presets(&e).len(), f.get_ready().row_count()), (1, 4), "такого нет — забывать нечего");
    f.invoke_forget_ready(3);
    assert!(presets(&e).is_empty(), "свой убран из settings.json: {:?}", presets(&e));
    assert_eq!(ready_names(&e).len(), 3, "и из списка");
    assert_eq!(f.get_words(), "склад", "условия на экране остались");
}

fn a_read_only_board_saves_nothing(jobs: &Jobs) {
    let e = own_env("l-readonly", jobs, false);
    let f = &e.app.finder;
    f.set_words("vpn".into());
    f.invoke_edited();
    assert!(!f.get_can_save_ready(), "доска только для чтения");
    let before = std::fs::read_to_string(e.dir.join("settings.json")).unwrap();
    f.invoke_save_ready("Новый".into());
    f.invoke_forget_ready(3);
    assert_eq!(std::fs::read_to_string(e.dir.join("settings.json")).unwrap(), before, "settings.json не тронут");
}

fn another_account_forgets_ids_in_saved_searches(jobs: &Jobs) {
    let presets_in = json!([{"Name": "С номерами", "Filter": {"Words": "склад", "Status": "One", "StatusId": 38, "ServiceId": 900,
        "TypeId": 3, "SavedFilterId": 4}}]);
    let e = Env::new("l-account", jobs, Opts { settings: json!({"SearchPresets": presets_in}), ..Opts::default() });
    let url = e.url.clone();
    e.app.use_client(Some(Client::new(&url, "other", "p", Duration::from_secs(10))));
    let f = &e.app.finder;
    f.set_words("vpn".into());
    f.invoke_edited();
    f.invoke_save_ready("Новый".into());
    let old = presets(&e)[0]["Filter"].clone();
    for field in ["StatusId", "ServiceId", "TypeId", "SavedFilterId"] {
        assert_eq!(old[field], 0, "номер {field} прежнего сервера забыт: {old}");
    }
    assert_eq!((old["Status"].as_str(), old["Words"].as_str()), (Some("Any"), Some("склад")), "остальное на месте");
}

/// Список на двух страницах: пять строк и ещё одна.
fn paged(name: &str, jobs: &Jobs) -> Env {
    let e = env(name, jobs);
    *e.world.page2.lock().unwrap() = vec![world::row(905)];
    e
}

fn the_order_goes_into_the_request_and_the_next_page(jobs: &Jobs) {
    let e = paged("l-sort", jobs);
    let f = &e.app.finder;
    e.listed("принтер", 5);
    assert!(e.last_list().contains("sort=Changed desc"), "сначала изменённые: {}", e.last_list());
    for (index, sort) in [(2, "sort=Created asc"), (1, "sort=Created desc")] {
        let asked = e.lists().len();
        f.set_sort_index(index);
        f.invoke_sort_changed();
        e.wait("запрос в новом порядке", || e.lists().len() == asked + 1);
        e.done();
        assert!(e.last_list().contains(sort), "порядок {index}: {}", e.last_list());
    }
    f.invoke_more();
    e.wait("вторая страница", || f.get_rows().row_count() == 6);
    let q = e.last_list();
    assert!(q.contains("&page=2") && q.contains("sort=Created desc"), "«ещё» — в том же порядке: {q}");
}

fn the_order_without_a_list_asks_nothing(jobs: &Jobs) {
    let e = env("l-sort-idle", jobs);
    let f = &e.app.finder;
    f.set_sort_index(1);
    f.invoke_sort_changed();
    assert!(!f.get_busy());
    e.fence();
    assert_eq!(e.lists().len(), 0, "без списка запроса нет");
}

/// Порядки в запросах выгрузки всего найденного при таком порядке окна.
fn export_orders(name: &str, jobs: &Jobs, sort_index: i32) -> Vec<String> {
    let e = env(name, jobs);
    let f = &e.app.finder;
    f.set_sort_index(sort_index);
    e.listed("принтер", 5);
    let asked = e.lists().len();
    f.invoke_export_found();
    let said = e.worked();
    assert!(said.starts_with("Готово"), "выгрузка прошла: {said}");
    let of = |q: &String| q.split("sort=").nth(1).unwrap_or("").split('&').next().unwrap_or("").to_string();
    let orders: Vec<String> = e.lists()[asked..].iter().map(of).collect();
    assert!(!orders.is_empty(), "выгрузка читала список");
    orders
}

fn export_of_everything_keeps_its_own_order(jobs: &Jobs) {
    let usual = export_orders("l-export-a", jobs, 0);
    let newest = export_orders("l-export-b", jobs, 1);
    assert_eq!(newest, usual, "порядок окна на выгрузку не влияет");
}

fn enter_on_the_board_parses_the_same_way(jobs: &Jobs) {
    let e = env("l-quick", jobs);
    e.app.window.invoke_server_search("исп: Петров принтер".into());
    e.done();
    let q = e.last_list();
    assert!(q.contains("ExecutorIds=55&") && q.contains("search=принтер&"), "условие и слова: {q}");
    assert_eq!(e.app.finder.get_words(), "принтер");
    assert!(e.chips().contains(&"Исполнитель: Петров".to_string()), "{:?}", e.chips());
}

/// Пробелы вокруг слов — не «условия изменены»: список свежий, «Всё найденное» доступно, в поле — то, что ушло в поиск.
fn spaces_around_the_words_are_not_a_change(jobs: &Jobs) {
    let e = env("l-spaces", jobs);
    e.listed("  принтер ", 5);
    let f = &e.app.finder;
    assert_eq!(f.get_words(), "принтер");
    assert!(!f.get_stale(), "список — по этим условиям");
    assert!(f.get_can_export_found());
}

/// Поиск запомнен, пока условие ещё в строке (без Enter): запоминается разобранным, а запущенный — узнаётся и забывается.
fn saving_with_a_condition_still_in_the_line(jobs: &Jobs) {
    let e = env("l-save-typed", jobs);
    let f = &e.app.finder;
    f.set_words("исп: Петров принтер".into());
    f.invoke_edited();
    assert_eq!(f.get_suggested_name(), "принтер · Петров", "имя — по разобранному");
    f.invoke_save_ready("Петров".into());
    let saved = e.settings()["SearchPresets"][0]["Filter"].clone();
    assert_eq!((saved["Words"].as_str(), saved["Executor"].as_str()), (Some("принтер"), Some("Петров")), "{saved}");
    let own = f.get_ready().iter().position(|r| r.own).expect("свой поиск есть") as i32;
    assert!(f.get_ready().row_data(own as usize).unwrap().active, "он и на экране");
    f.invoke_run_ready(own);
    e.done();
    assert!(f.get_ready().row_data(own as usize).unwrap().active && f.get_can_forget_ready(), "запущенный — подсвечен");
    f.invoke_forget_ready(own);
    assert!(e.settings().get("SearchPresets").is_none(), "и забыт: {}", e.settings());

    f.set_words("сервис: такогонет".into());
    f.invoke_save_ready("Не поиск".into());
    assert!(f.get_message().contains("такогонет"), "непонятное не запоминается, сказано почему: {}", f.get_message());
    assert!(e.settings().get("SearchPresets").is_none());
}

/// Слова — число, найденное вместе с условием: ни порядок, ни × не превращают его в номер заявки.
fn a_number_searched_as_words_stays_words(jobs: &Jobs) {
    let e = env("l-number-words", jobs);
    e.world.cards.lock().unwrap().push(world::row(702185));
    e.listed("702185 исп: Петров", 5);
    let f = &e.app.finder;
    f.set_sort_index(1);
    f.invoke_sort_changed();
    e.done();
    f.invoke_drop_chip(e.chip_key("Исполнитель").into());
    e.done();
    assert_eq!(e.count("/api/task/702185"), 0, "заявку не открывали: {:?}", e.paths());
    assert!(e.last_list().contains("search=702185&") && !e.last_list().contains("ExecutorIds"), "{}", e.last_list());
}

/// Номер, которого нет, набранный с решёткой или ссылкой, ищется словами — числом, а не «#702185» и не всей ссылкой.
fn a_missing_number_is_searched_as_the_number(jobs: &Jobs) {
    let e = env("l-hash-404", jobs);
    for line in ["#702185".to_string(), "№ 702185".to_string(), format!("{}Task/View/702185", e.url)] {
        e.listed(&line, 5);
        assert!(e.last_list().contains("search=702185&"), "«{line}»: {}", e.last_list());
    }
}

/// Номер ещё читается, а человек уже нажал готовый поиск: поздняя заявка в его список не попадает, а он — «последний поиск».
fn a_late_ticket_does_not_get_into_another_search(jobs: &Jobs) {
    let e = env("l-late-number", jobs);
    e.world.cards.lock().unwrap().push(world::row(702185));
    e.world.holds.lock().unwrap().push("/api/task/702185".into());
    let f = &e.app.finder;
    f.set_words("702185".into());
    f.invoke_search();
    e.wait("карточка спрошена", || e.count("/api/task/702185") == 1);
    f.invoke_run_ready(0);
    e.done();
    let before = posted();
    e.world.holds.lock().unwrap().clear();
    wait_posted("поздняя заявка", before, 1, Duration::from_secs(6));
    e.wait("ответ разобран", || e.jobs.lock().unwrap().is_empty());
    assert_eq!(f.get_rows().row_count(), 5, "в списке — готовый поиск");
    assert!(e.rows().iter().all(|r| r.id != 702185));
    assert_eq!(e.settings()["LastSearch"]["Status"], json!("Open"), "и запомнен он");
}

/// Условие по справочнику, пока тот читается (первый Enter на доске): поиск ждёт его и начинается сам.
fn a_condition_waits_for_its_list(jobs: &Jobs) {
    let e = env("l-wait", jobs);
    let f = &e.app.finder;
    e.world.holds.lock().unwrap().push("/api/service".into());
    // другой клиент — справочники читаются заново
    e.app.use_client(Some(Client::new(&e.url, "me", "p", Duration::from_secs(20))));
    let before = e.lists().len();
    e.app.window.invoke_server_search("сервис: Печать принтер".into());
    assert!(f.get_busy(), "ждёт список, а не ошибка: {}", f.get_message());
    assert_eq!(e.lists().len(), before, "и ничего не ищет");
    e.world.holds.lock().unwrap().clear();
    e.wait("поиск начался сам", || e.lists().len() > before && !f.get_busy());
    assert!(e.last_list().contains("ServiceIds=900&") && e.last_list().contains("search=принтер&"), "{}", e.last_list());

    // пока ждали, искали другое — отложенный поиск не вернётся
    e.world.holds.lock().unwrap().push("/api/service".into());
    e.app.use_client(Some(Client::new(&e.url, "me", "p", Duration::from_secs(20))));
    let asked = e.count("/api/service?");
    e.app.window.invoke_server_search("сервис: Печать принтер".into());
    e.wait("сервисы спрошены", || e.count("/api/service?") > asked);
    e.find("сканер");
    let lists = e.lists().len();
    e.world.holds.lock().unwrap().clear();
    e.wait("сервисы пришли", || f.get_service_choices().row_count() > 1);
    assert!(!f.get_busy(), "отложенный поиск отменён новым");
    e.fence();
    assert_eq!((e.lists().len(), f.get_words().as_str()), (lists, "сканер"), "{:?}", e.lists());
}

/// Пока поиск ждал справочник, условия сбросили или правят — отложенный поиск отменён: с пустой формой он спросил бы все заявки.
fn a_waiting_search_is_cancelled_by_a_change(jobs: &Jobs) {
    let e = env("l-wait-off", jobs);
    let f = &e.app.finder;
    for (what, change) in [("сброс", true), ("правка", false)] {
        e.world.holds.lock().unwrap().push("/api/service".into());
        e.app.use_client(Some(Client::new(&e.url, "me", "p", Duration::from_secs(20))));
        let (lists, asked) = (e.lists().len(), e.count("/api/service?"));
        e.app.window.invoke_server_search("сервис: Печать принтер".into());
        e.wait("сервисы спрошены", || e.count("/api/service?") > asked);
        assert!(f.get_busy(), "{what}: проверка сама — поиск ждёт");
        if change {
            f.invoke_clear();
        } else {
            f.set_words("сервис: Печать прин".into());
            f.invoke_edited();
        }
        assert!(!f.get_busy(), "{what}: больше не ждёт");
        e.world.holds.lock().unwrap().clear();
        e.wait("сервисы пришли", || f.get_service_choices().row_count() > 1);
        assert!(!f.get_busy(), "{what}: и не начался, когда список пришёл");
        e.fence();
        assert_eq!(e.lists().len(), lists, "{what}: {:?}", e.lists());
    }
}

/// settings.json не записать — окно говорит, что запомнено (забыто) только до выхода, а не молчит.
fn a_search_that_was_not_written_is_told(jobs: &Jobs) {
    let e = env("l-unsaved", jobs);
    let f = &e.app.finder;
    f.set_words("vpn".into());
    f.invoke_edited();
    f.invoke_save_ready("Первый".into());
    assert_eq!(f.get_work_message(), "", "записалось — сказать нечего");
    // на месте файла — непустая папка: замена файла не выйдет
    let file = e.dir.join("settings.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("x")).unwrap();
    f.set_words("сканер".into());
    f.invoke_edited();
    f.invoke_save_ready("Второй".into());
    let said = f.get_work_message();
    assert!(said.contains("Второй") && said.contains("до выхода"), "запомнить: {said:?}");
    let first = ready_names(&e).iter().position(|(n, _)| n == "Первый").expect("свой поиск на месте");
    f.invoke_forget_ready(first as i32);
    let said = f.get_work_message();
    assert!(said.contains("Первый") && said.contains("до выхода"), "забыть: {said:?}");
}

#[test]
fn finder_line() {
    run(&[
        ("Р пробелы вокруг слов", spaces_around_the_words_are_not_a_change),
        ("Р запомнить с условием в строке", saving_with_a_condition_still_in_the_line),
        ("Р число остаётся словами", a_number_searched_as_words_stays_words),
        ("Р нет такого номера", a_missing_number_is_searched_as_the_number),
        ("Р поздняя заявка по номеру", a_late_ticket_does_not_get_into_another_search),
        ("Р условие ждёт справочник", a_condition_waits_for_its_list),
        ("отложенный поиск и правка", a_waiting_search_is_cancelled_by_a_change),
        ("свой поиск не записался", a_search_that_was_not_written_is_told),
        ("L1 исполнитель из строки", typed_executor_goes_into_the_request_and_a_chip),
        ("L2 сервис из строки", typed_service_goes_to_the_list),
        ("L2 статус и тип из строки", typed_status_and_type_go_to_the_lists),
        ("L3 непонятное условие", unclear_condition_searches_nothing_and_keeps_the_list),
        ("L3 поздний ответ", unclear_condition_is_not_overwritten_by_a_late_answer),
        ("L4 × со списком", dropping_a_chip_with_a_list_searches_again),
        ("L4 × без поиска", dropping_a_chip_without_a_search_only_removes_it),
        ("L5 номер", a_bare_number_opens_the_ticket),
        ("L5 номер с решёткой", a_number_with_a_hash_opens_the_ticket),
        ("L6 404", number_404_searches_words),
        ("L6 403", number_403_searches_words),
        ("L6 500", number_500_is_an_error_without_a_word_search),
        ("L7 номер в кавычках", a_quoted_number_is_searched_as_words),
        ("L8 список готовых", ready_list_is_built_in_ones_then_saved),
        ("L8 нет «Ждут ответа»", without_a_waiting_status_there_is_no_waiting_search),
        ("L8 запуск готового", running_a_ready_search),
        ("L8 за месяц и свой", running_the_month_search_and_a_saved_one),
        ("L9 когда можно запомнить", saving_is_offered_only_for_a_new_search),
        ("L9 запомнить", saving_a_search),
        ("L9 забыть", forgetting_a_search),
        ("L9 только чтение", a_read_only_board_saves_nothing),
        ("L9 другая учётная запись", another_account_forgets_ids_in_saved_searches),
        ("L10 порядок и «ещё»", the_order_goes_into_the_request_and_the_next_page),
        ("L10 порядок без списка", the_order_without_a_list_asks_nothing),
        ("L10 выгрузка со своим порядком", export_of_everything_keeps_its_own_order),
        ("L11 Enter на доске", enter_on_the_board_parses_the_same_way),
    ]);
}
