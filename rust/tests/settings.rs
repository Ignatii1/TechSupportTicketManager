//! `settings.json` TicketBoard.exe — как его читает `AppSettings.Load`.

mod common;

use std::fs;
use ticketboard::settings::*;

#[test]
fn the_fields_the_prototype_needs() {
    let s = parse_settings(
        r#"{"Hotkey": "Ctrl+Alt+Space", "IntraserviceBaseUrl": "https://hd.example.ru/", "IntraserviceLogin": " me ",
            "IntraservicePasswordProtected": "AQAAANCMnd8=", "HideDoneOlderThanDays": 14, "WipLimit": 4, "OverdueDays": 5,
            "StatusOnMove": {"Done": {"Id": 29, "Name": "Выполнена"}}}"#,
    )
    .unwrap();
    assert_eq!(s.base_url, "https://hd.example.ru/");
    assert_eq!(s.login, " me ");
    assert_eq!(s.password_protected, "AQAAANCMnd8=");
    assert_eq!((s.hide_done_days, s.wip_limit, s.overdue_days), (14, 4, 5));
    assert_eq!(s.rules(), ticketboard::board::Rules { overdue_days: 5, hide_done_days: 14, wip_limit: 4 });
    assert!(s.has_api());
}

#[test]
fn defaults_as_in_appsettings() {
    let d = Settings::default();
    assert_eq!((d.hide_done_days, d.wip_limit, d.overdue_days), (7, 5, 3));
    assert!(!d.has_api());
    let s = parse_settings("{}").unwrap();
    assert_eq!(s, d);
    // API — адрес http(s), логин и пароль; без любого — нет
    let api = |url: &str, login: &str, pw: &str| {
        Settings { base_url: url.into(), login: login.into(), password_protected: pw.into(), ..d.clone() }.has_api()
    };
    assert!(api("http://hd", "me", "x"));
    assert!(!api("ftp://hd", "me", "x"));
    assert!(!api("https://hd", " ", "x"));
    assert!(!api("https://hd", "me", ""));
}

#[test]
fn comments_and_trailing_commas_as_appsettings_allows() {
    // тот же образец, что у AppSettings.SelfCheck: комментарий и висячая запятая — не порча
    let s = parse_settings("{\n  // мой сервер\n  \"IntraserviceBaseUrl\": \"https://hd\",\n  \"WipLimit\": 7,\n}").unwrap();
    assert_eq!((s.base_url.as_str(), s.wip_limit), ("https://hd", 7));
    // в строке «//» и «/*» — текст, не комментарий
    let s = parse_settings(r#"{"IntraserviceBaseUrl": "https://hd/a//b/*c*/", /* блок */ "IntraserviceLogin": "a,]b",}"#).unwrap();
    assert_eq!((s.base_url.as_str(), s.login.as_str()), ("https://hd/a//b/*c*/", "a,]b"));
    assert_eq!(strip_jsonc(r#"{"a": "x\"//y", "b": [1, 2,], }"#), r#"{"a": "x\"//y", "b": [1, 2] }"#);
}

#[test]
fn missing_and_corrupt_files() {
    let dir = std::env::temp_dir().join(format!("tb-rs-settings-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let _ = fs::remove_file(dir.join("settings.json"));
    assert_eq!(load_settings(&dir), (Settings::default(), String::new()), "нет файла — по умолчанию, без ошибки");
    fs::write(dir.join("settings.json"), "{\"WipLimit\": ").unwrap();
    let (s, problem) = load_settings(&dir);
    assert_eq!(s, Settings::default());
    assert!(problem.contains("settings.json"), "{problem}");
    // испорченный уходит в сторону, на его месте — файл с настройками по умолчанию (подробно — tests/settings_write.rs)
    assert!(problem.contains(".corrupt-"), "{problem}");
    let on_disk = parse_settings(&fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!((on_disk.wip_limit, on_disk.hotkey), (5, "Ctrl+Alt+Space".to_string()), "на месте — настройки по умолчанию");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unreadable_file_is_a_problem_not_a_default() {
    let dir = std::env::temp_dir().join(format!("tb-rs-settings-dir-{}", std::process::id()));
    fs::create_dir_all(dir.join("settings.json")).unwrap();
    let (s, problem) = load_settings(&dir);
    assert_eq!(s, Settings::default());
    assert!(problem.contains("settings.json"), "папка вместо файла — сказано: {problem:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn jsonc_edges() {
    assert_eq!(strip_jsonc(r#"{"a":/**/1}"#), r#"{"a":1}"#);
    assert_eq!(strip_jsonc(r#"{"a": 1} /* до конца"#), r#"{"a": 1} "#, "незакрытый комментарий — до конца текста");
    assert_eq!(strip_jsonc(r#"{"a": 1} // в конце"#), r#"{"a": 1} "#);
    assert_eq!(strip_jsonc(r#"{"a": "x\\"} // c"#), r#"{"a": "x\\"} "#, "экранированная «\\» не продлевает строку");
    assert_eq!(strip_jsonc(r#"{"a": "b\"#), r#"{"a": "b\"#, "строка оборвана на «\\» — без паники");
    assert_eq!(strip_jsonc("{\"a\": 1, // c\n}"), "{\"a\": 1 \n}", "запятая, комментарий, перенос, «}}»");
    assert_eq!(strip_jsonc("{\"a\": [1 , /* x */ ] }"), "{\"a\": [1   ] }");
    assert_eq!(strip_jsonc(r#"{"a": "/*", "b": "*/"}"#), r#"{"a": "/*", "b": "*/"}"#);
    assert_eq!(strip_jsonc(r#"{"a": 1 /* a/b, c*d **/}"#), r#"{"a": 1 }"#, "«/» и «*» внутри комментария его не закрывают");
    assert_eq!(parse_settings("{\"WipLimit\": 4, // c\n}").map(|s| s.wip_limit), Ok(4));
}

#[test]
fn closed_status_names() {
    // по умолчанию — как у AppSettings; свой список — как есть (пустые и пробелы не в счёт); null — ни одного
    let d = Settings::default();
    assert_eq!(d.closed_status_names, ["Выполнена", "Ожидание ответа с автозакрытием", "Закрыта", "Отменена"]);
    assert!(d.closed_names().contains("закрыта") && d.closed_names().len() == 4);
    let s = parse_settings(r#"{"ClosedStatusNames": ["Решена", " ", "Отклонена "]}"#).unwrap();
    assert!(s.closed_names().contains("решена") && s.closed_names().contains("Отклонена") && !s.closed_names().contains("Закрыта"));
    assert_eq!(s.closed_names().len(), 2);
    assert!(parse_settings(r#"{"ClosedStatusNames": null}"#).unwrap().closed_names().is_empty());
}

#[test]
fn hotkey_pattern_and_ticket_links() {
    // клавиша и шаблон номера — по умолчанию как у AppSettings; свои — как есть; null — по умолчанию
    let d = Settings::default();
    assert_eq!((d.hotkey.as_str(), d.id_pattern.as_str()), ("Ctrl+Alt+Space", ticketboard::link::DEFAULT_ID_PATTERN));
    let s = parse_settings(r#"{"Hotkey": "Ctrl+Shift+F12", "IntraserviceIdPattern": "id=(\\d+)"}"#).unwrap();
    assert_eq!((s.hotkey.as_str(), s.id_pattern.as_str()), ("Ctrl+Shift+F12", r"id=(\d+)"));
    let n = parse_settings(r#"{"Hotkey": null, "IntraserviceIdPattern": null}"#).unwrap();
    assert_eq!((n.hotkey, n.id_pattern), (d.hotkey.clone(), d.id_pattern.clone()));
    // ссылка по номеру — из адреса (`AppSettings.TicketUrl`): «/» в конце и пробелы — долой; адреса нет — пусто
    let with = |base: &str| Settings { base_url: base.into(), ..Settings::default() }.ticket_url(70114);
    assert_eq!(with(" https://hd/ "), "https://hd/Task/View/70114");
    assert_eq!(with("https://hd//"), "https://hd/Task/View/70114");
    assert_eq!(with("  "), "");
}

#[test]
fn the_autosync_list_and_its_account_as_tickets_exe_wrote_them() {
    // `AutoSyncSkipIds` (int[]?) и `AutoSyncAccount` (string?): нет поля и null — «не запоминали»; пустой список — список
    let d = Settings::default();
    assert_eq!((d.auto_sync_skip_ids.clone(), d.auto_sync_account.clone()), (None, None));
    let s = parse_settings("{}").unwrap();
    assert_eq!((s.auto_sync_skip_ids, s.auto_sync_account), (None, None));
    let s = parse_settings(r#"{"AutoSyncSkipIds": null, "AutoSyncAccount": null}"#).unwrap();
    assert_eq!((s.auto_sync_skip_ids, s.auto_sync_account), (None, None));
    let s = parse_settings(r#"{"AutoSyncSkipIds": [105, 3, 106], "AutoSyncAccount": "https://hd|me"}"#).unwrap();
    assert_eq!(s.auto_sync_skip_ids, Some(vec![105, 3, 106]), "как записано, без сортировки");
    assert_eq!(s.auto_sync_account.as_deref(), Some("https://hd|me"));
    let s = parse_settings(r#"{"AutoSyncSkipIds": [], "AutoSyncAccount": ""}"#).unwrap();
    assert_eq!((s.auto_sync_skip_ids, s.auto_sync_account), (Some(vec![]), Some(String::new())));
    // правка руками: комментарий и висячая запятая внутри списка — не порча; остальные поля на месте
    let s = parse_settings("{\n  \"AutoSyncSkipIds\": [\n    7, // удалена\n    9,\n  ],\n  \"WipLimit\": 4,\n}").unwrap();
    assert_eq!((s.auto_sync_skip_ids, s.wip_limit), (Some(vec![7, 9]), 4));
}

#[test]
fn a_wrong_typed_autosync_value_is_a_problem_as_in_net() {
    // System.Text.Json не приводит типы: текст вместо числа, дробь, не влезшее в int, null в списке — ошибка чтения файла
    for text in [
        r#"{"AutoSyncSkipIds": "5"}"#,
        r#"{"AutoSyncSkipIds": 5}"#,
        r#"{"AutoSyncSkipIds": ["5"]}"#,
        r#"{"AutoSyncSkipIds": [1.5]}"#,
        r#"{"AutoSyncSkipIds": [3000000000]}"#,
        r#"{"AutoSyncSkipIds": [1, null]}"#,
        r#"{"AutoSyncSkipIds": {"a": 1}}"#,
        r#"{"AutoSyncAccount": 5}"#,
        r#"{"AutoSyncAccount": ["a"]}"#,
        r#"{"AutoSyncAccount": true}"#,
    ] {
        assert!(parse_settings(text).is_err(), "{text}: файл не читается, а не молча пустой список");
    }
}

#[test]
fn the_autosync_fields_are_read_as_net_reads_them() {
    // ключ и значение → «AutoSyncSkipIds|AutoSyncAccount» (null — «<null>») или ОШИБКА; ответы — C# (`settings-autosync`)
    let wrong = common::parity_mismatches("settings-autosync", |c| match parse_settings(&format!("{{\"{}\": {}}}", c[0], c[1])) {
        Ok(s) => format!(
            "{}|{}",
            s.auto_sync_skip_ids.map_or("<null>".to_string(), |ids| ids.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(",")),
            s.auto_sync_account.unwrap_or_else(|| "<null>".into())
        ),
        Err(_) => "ОШИБКА".to_string(),
    });
    assert!(wrong.is_empty(), "поля автообновления читаются не как у C#:\n{}", wrong.join("\n"));
}

#[test]
fn the_board_stands_by_turn_only_when_the_field_says_true() {
    let read = |value: &str| {
        let s = parse_settings(&format!(r#"{{"IntraserviceLogin": "me", "BoardByTurn": {value}}}"#)).unwrap();
        (s.board_by_turn, s.login, s.kept.contains_key("BoardByTurn"))
    };
    let wrong: Vec<String> =
        [("true", true), ("false", false), ("null", false), (r#""true""#, false), ("1", false), ("[true]", false), ("{}", false)]
            .into_iter()
            .filter(|(value, on)| read(value) != (*on, "me".to_string(), false))
            .map(|(value, _)| format!("BoardByTurn = {value}: {:?}", read(value)))
            .collect();
    assert!(wrong.is_empty(), "по ходу ли доска; файл цел; своё поле — не «чужое»:\n  {}", wrong.join("\n  "));
    assert!(!parse_settings("{}").unwrap().board_by_turn && !Settings::default().board_by_turn, "нет поля — доска по колонкам");
}

#[test]
fn the_view_of_the_board_is_written_after_the_marking_fields_only_when_by_turn() {
    let off = settings_json(&Settings::default());
    assert!(!off.contains("BoardByTurn"), "по колонкам — поля в файле нет: {off}");
    let s = parse_settings(r#"{"BoardByTurn": true, "Appendix": 7, "MarkingPasswordProtected": "AQAA"}"#).unwrap();
    let json = settings_json(&s);
    let text: String = json.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(text.ends_with(r#""MarkingPasswordProtected":"AQAA","BoardByTurn":true,"Appendix":7}"#), "{json}");
    let back = parse_settings(&json).unwrap();
    assert_eq!((back.board_by_turn, back.kept.get("Appendix")), (true, Some(&serde_json::json!(7))), "прочитанное назад — то же");
}
