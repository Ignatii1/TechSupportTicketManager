//! Запомненные поиски окна в `settings.json` (1.2.0, карточка 1.2.0-1, R11): `SearchPresets` — своё поле после C#; запись,
//! чтение, испорченное не роняет настройки.

use serde_json::{Value, json};
use std::fs;
use ticketboard::conditions::Ready;
use ticketboard::search::{SearchFilter, SearchStatus};
use ticketboard::settings::{Settings, load_settings, parse_settings, settings_json};

fn first() -> Ready {
    Ready {
        name: "Мои открытые".into(), filter: SearchFilter { mine: true, status: SearchStatus::Open, ..SearchFilter::default() }
    }
}

fn second() -> Ready {
    Ready {
        name: "Склад \"печать\"".into(),
        filter: SearchFilter { words: "чек".into(), service_id: 870, with_children: false, limit: 20, ..SearchFilter::default() },
    }
}

/// Имена членов верхнего уровня в порядке записи (файл пишется по члену на строку с отступом в два пробела).
fn top_names(text: &str) -> Vec<String> {
    text.lines().filter_map(|l| l.strip_prefix("  \"")).map(|l| l.split('"').next().unwrap().to_string()).collect()
}

fn value(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn load(text: &str) -> Settings {
    parse_settings(text).unwrap_or_else(|e| panic!("настройки не прочитались: {e}\n{text}"))
}

#[test]
fn presets_are_written_as_name_and_filter_in_the_shape_of_the_last_search() {
    let s = Settings { search_presets: vec![first(), second()], last_search: Some(second().filter), ..Settings::default() };
    let text = settings_json(&s);
    let file = value(&text);
    let presets = &file["SearchPresets"];
    assert_eq!(presets.as_array().map(Vec::len), Some(2), "два запомненных поиска — массив из двух: {text}");
    assert_eq!(presets[0]["Name"], "Мои открытые", "имя поиска");
    assert_eq!(presets[1]["Name"], "Склад \"печать\"", "порядок сохранён, кавычки целы");
    assert_eq!(presets[1]["Filter"], file["LastSearch"], "условия — в том же виде, что LastSearch");
    assert_eq!(presets[0]["Filter"]["Status"], "Open", "статус — именем");
}

#[test]
fn presets_stand_after_our_switches_and_before_unknown_members() {
    let mut s = load(r#"{"Alpha": 1, "Future": 2}"#);
    s.search_presets = vec![first()];
    let text = settings_json(&s);
    let names = top_names(&text);
    let at = |n: &str| names.iter().position(|x| x == n);
    assert_eq!(
        at("SearchPresets"),
        at("UseIntraservice").map(|i| i + 1),
        "сразу за UseIntraservice (своих названий колонок нет): {names:?}"
    );
    assert_eq!(&names[names.len() - 2..], ["Alpha", "Future"], "незнакомые поля — после: {names:?}");
}

#[test]
fn presets_are_read_back_as_written() {
    let s = load(
        r#"{"SearchPresets": [
            {"Name": "Мои открытые", "Filter": {"Mine": true, "Status": "Open"}},
            {"Name": "Склад \"печать\"", "Filter": {"Words": "чек", "ServiceId": 870, "WithChildren": false, "Limit": 20}}
        ]}"#,
    );
    assert_eq!(s.search_presets, vec![first(), second()], "прочитаны по порядку, чего в Filter нет — по умолчанию");
    assert!(!s.kept.contains_key("SearchPresets"), "известное поле не лежит среди незнакомых: {:?}", s.kept);
    let again = load(&settings_json(&s));
    assert_eq!(again.search_presets, vec![first(), second()], "записано и прочитано — то же");
}

#[test]
fn an_emptied_list_of_presets_is_not_written() {
    let mut s = load(r#"{"SearchPresets": [{"Name": "Мои открытые", "Filter": {"Mine": true}}]}"#);
    s.search_presets.clear();
    let text = settings_json(&s);
    assert!(value(&text).get("SearchPresets").is_none(), "все забыты — поля в файле нет: {text}");
    assert!(value(&settings_json(&Settings::default())).get("SearchPresets").is_none(), "по умолчанию поля нет");
}

#[test]
fn a_member_that_is_not_an_array_means_no_presets_and_does_not_break_the_settings() {
    let mut wrong = Vec::new();
    for bad in [json!(null), json!(5), json!("поиск"), json!(true), json!({"Name": "а", "Filter": {}})] {
        let text = json!({"WipLimit": 9, "SearchPresets": bad}).to_string();
        match parse_settings(&text) {
            Ok(s) => {
                if !s.search_presets.is_empty() || s.wip_limit != 9 || s.kept.contains_key("SearchPresets") {
                    wrong.push(format!("{bad}: поиски {:?}, WipLimit {}, незнакомые {:?}", s.search_presets, s.wip_limit, s.kept));
                }
                if value(&settings_json(&s)).get("SearchPresets").is_some() {
                    wrong.push(format!("{bad}: негодное записано назад"));
                }
            }
            Err(e) => wrong.push(format!("{bad}: настройки не прочитались: {e}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(load("{}").search_presets.is_empty(), "поля нет — ни одного");
}

#[test]
fn a_broken_preset_is_skipped_and_the_others_stay() {
    let good = |r: Ready| serde_json::to_value(r).unwrap();
    let mut wrong = Vec::new();
    for bad in [
        json!(null),
        json!(5),
        json!("поиск"),
        json!({"Name": 7, "Filter": {}}),
        json!({"Name": "а", "Filter": "всё"}),
        json!({"Name": "а", "Filter": {"Mine": "да"}}),
        json!({"Name": "а", "Filter": {"Status": "Unheard"}}),
    ] {
        let text = json!({"OverdueDays": 8, "SearchPresets": [good(first()), bad, good(second())]}).to_string();
        match parse_settings(&text) {
            Ok(s) => {
                if s.search_presets != vec![first(), second()] || s.overdue_days != 8 {
                    wrong.push(format!("{bad}: остались {:?}", s.search_presets));
                }
            }
            Err(e) => wrong.push(format!("{bad}: настройки не прочитались: {e}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_file_with_a_broken_preset_is_not_put_aside() {
    let dir = std::env::temp_dir().join(format!("tb-rs-presets-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let text = json!({"WipLimit": 9, "SearchPresets": [5, serde_json::to_value(first()).unwrap()]}).to_string();
    fs::write(dir.join("settings.json"), &text).unwrap();
    let (s, problem) = load_settings(&dir);
    let names: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    let _ = fs::remove_dir_all(&dir);
    assert_eq!((problem.as_str(), names.len(), s.wip_limit), ("", 1, 9), "файл не отложен: {names:?}");
    assert_eq!(s.search_presets, vec![first()], "годный поиск прочитан");
}
