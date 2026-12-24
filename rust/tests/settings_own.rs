//! `settings.json`, форма настроек и названия колонок (1.7.0, проверки 1 и 2 из docs/HISTORY.md «1.7.0»): свои поля
//! `UseIntraservice` и `ColumnTitles`.

use serde_json::{Value, json};
use ticketboard::board::{Columns, Status};
use ticketboard::settings::form::{Form, apply};
use ticketboard::settings::{Settings, parse_settings, settings_json};

const OWN: [&str; 4] = ["Стол", "Дела", "Жду", "Сдано"];

fn read(fields: Value) -> Settings {
    parse_settings(&fields.to_string()).unwrap()
}

/// Текст файла без пробелов и переводов строк (значения в проверках без пробелов) — для порядка полей.
fn squeezed(s: &Settings) -> String {
    settings_json(s).chars().filter(|c| !c.is_whitespace()).collect()
}

fn names(list: [&str; 4]) -> [String; 4] {
    list.map(String::from)
}

#[test]
fn intraservice_is_on_unless_the_field_says_false() {
    for (fields, on) in [
        (json!({}), true),
        (json!({"UseIntraservice": null}), true),
        (json!({"UseIntraservice": "false"}), true),
        (json!({"UseIntraservice": 0}), true),
        (json!({"UseIntraservice": {}}), true),
        (json!({"UseIntraservice": true}), true),
        (json!({"UseIntraservice": false}), false),
    ] {
        assert_eq!(read(fields.clone()).use_intraservice, on, "{fields}: по умолчанию Интрасервис включён");
    }
}

#[test]
fn the_switch_is_written_always_right_after_the_git_push_field() {
    for on in [true, false] {
        let s = Settings { use_intraservice: on, ..Settings::default() };
        let text = squeezed(&s);
        let want = format!(r#""KnowledgeGitPush":true,"UseIntraservice":{on}"#);
        assert!(text.contains(&want), "пишется всегда, сразу после KnowledgeGitPush: нет {want} в {text}");
    }
}

#[test]
fn the_switch_survives_the_file_and_is_not_written_twice() {
    let s = read(json!({"UseIntraservice": false, "Чужое": 7}));
    assert!(!s.kept.contains_key("UseIntraservice"), "своё поле — не «чужое»");
    let text = squeezed(&s);
    assert_eq!(text.matches("\"UseIntraservice\"").count(), 1, "поле в файле одно: {text}");
    assert!(text.contains(r#""UseIntraservice":false"#), "выключенное остаётся выключенным: {text}");
    let back = parse_settings(&settings_json(&s)).unwrap();
    assert!(!back.use_intraservice, "прочитанное назад — то же");
    assert_eq!(back.kept["Чужое"], json!(7), "чужое поле цело");
}

#[test]
fn column_names_are_read_as_four_strings() {
    let none: [String; 4] = Default::default();
    for (field, want) in [
        (json!(null), none.clone()),
        (json!("Стол"), none.clone()),
        (json!({"0": "Стол"}), none.clone()),
        (json!(7), none.clone()),
        (json!([]), none.clone()),
        (json!(["Стол", "Дела", "Жду", "Сдано"]), names(OWN)),
        (json!(["Стол", "Дела"]), names(["Стол", "Дела", "", ""])),
        (json!(["Стол", "Дела", "Жду", "Сдано", "Лишнее"]), names(OWN)),
        (json!(["Стол", 5, null, ["x"]]), names(["Стол", "", "", ""])),
    ] {
        let got = read(json!({"ColumnTitles": field})).column_titles;
        assert_eq!(got, want, "ColumnTitles = {field}");
    }
    assert_eq!(read(json!({})).column_titles, none, "поля нет — своих названий нет");
}

#[test]
fn column_names_are_written_after_the_switch_only_when_some_name_is_set() {
    let bare = squeezed(&Settings::default());
    assert!(!bare.contains("ColumnTitles"), "своих названий нет — поля в файле нет: {bare}");
    let s = Settings { column_titles: names(["", "Дела", "", ""]), ..Settings::default() };
    let text = squeezed(&s);
    let want = r#""UseIntraservice":true,"ColumnTitles":["","Дела","",""]"#;
    assert!(text.contains(want), "есть хоть одно название — четыре строки сразу после UseIntraservice: нет {want} в {text}");
    let back = parse_settings(&settings_json(&s)).unwrap();
    assert_eq!(back.column_titles, s.column_titles, "прочитанное назад — то же");
    assert!(!back.kept.contains_key("ColumnTitles"), "своё поле — не «чужое»");
}

#[test]
fn a_blank_name_gives_the_usual_one_and_a_name_is_one_line() {
    let s = read(json!({"ColumnTitles": ["  Стол  ", "Де\nла", "   ", ""]}));
    let columns = s.columns();
    let got: Vec<&str> = Status::ALL.iter().map(|&x| columns.title(x)).collect();
    assert_eq!(got, ["Стол", "Де ла", "Ждёт ответа", "Готово"], "пробелы по краям сняты, перевод строки — пробел, пустое — прежнее");
}

#[test]
fn settings_without_names_give_the_usual_ones() {
    let columns = Settings::default().columns();
    for status in Status::ALL {
        assert_eq!(columns.title(status), status.title());
    }
    assert_eq!(columns, Columns::default());
}

#[test]
fn a_long_name_is_kept_whole() {
    let long = "Очень длинное название колонки про задачи на этой неделе ааа";
    let s = read(json!({"ColumnTitles": [long, "", "", ""]}));
    assert_eq!(s.columns().title(Status::Inbox), long, "в настройках название не режется — обрезает вид");
}

#[test]
fn the_form_is_filled_from_the_switch_and_the_names() {
    let s = Settings { use_intraservice: false, column_titles: names(OWN), ..Settings::default() };
    let f = Form::of(&s);
    assert_eq!((f.use_intraservice, f.column_titles), (false, names(OWN)), "окно настроек открывается на сохранённом");
    let f = Form::of(&Settings::default());
    assert_eq!((f.use_intraservice, f.column_titles), (true, Default::default()));
}

#[test]
fn saving_the_form_writes_the_switch_and_trimmed_names() {
    let protect = |_: &str| Ok::<String, String>("x".into());
    let s =
        Settings { base_url: "https://hd.example.ru".into(), login: "me".into(), password_protected: "AQAA".into(), ..Settings::default() };
    let form = Form { use_intraservice: false, column_titles: names(["  Стол ", "   ", "Жду", ""]), ..Form::of(&s) };
    let new = apply(&s, &form, &protect).unwrap();
    assert!(!new.use_intraservice, "выключатель из формы");
    assert_eq!(new.column_titles, names(["Стол", "", "Жду", ""]), "названия без пробелов по краям");
    assert_eq!(
        (new.base_url.as_str(), new.login.as_str(), new.password_protected.as_str()),
        ("https://hd.example.ru", "me", "AQAA"),
        "адрес, логин и пароль целы"
    );
    let off = Settings { use_intraservice: false, ..s };
    let on = apply(&off, &Form { use_intraservice: true, ..Form::of(&off) }, &protect).unwrap();
    assert!(on.use_intraservice, "и обратно");
}
