//! `settings.json`, который пишет Rust-версия, как `AppSettings.Save` (карточка А1-1): все 25 полей C# в его порядке, значения
//! — по образцам C# (`parity/settings-write.tsv`: ответ — то, что C# записал бы), незнакомое и непонятное Rust-версии
//! сохраняется как прочитано, пароль — тот же base64; чтение — по правилам `AppSettings.Load`. Сравнение — по значениям JSON и
//! порядку полей верхнего уровня, не по байтам (C# пишет кириллицу как `\uXXXX`, serde — как есть).

mod common;

use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ticketboard::settings::*;

/// Поля `AppSettings.Save` в порядке объявления (AppSettings.cs:18-114).
const CS_ORDER: [&str; 25] = [
    "Hotkey",
    "IntraserviceIdPattern",
    "IntraserviceBaseUrl",
    "IntraserviceLogin",
    "IntraservicePasswordProtected",
    "HideDoneOlderThanDays",
    "WipLimit",
    "OverdueDays",
    "ClosedStatusNames",
    "AutoSyncMinutes",
    "AutoSyncSkipIds",
    "AutoSyncAccount",
    "AutoExportClosed",
    "AutoExportReach",
    "AutoExportSince",
    "AutoExportSeen",
    "AutoExportDir",
    "AutoExportMarkReach",
    "KnowledgeAttachments",
    "KnowledgeDir",
    "LastSearch",
    "ClaudeRelayEnabled",
    "AllowIntraserviceWrite",
    "AllowStatusWrite",
    "StatusOnMove",
];

/// То, чего Rust-версия не понимает и хранит, как прочитала (их значения сверяются в круге «образец → чтение → запись»).
const KEPT: [&str; 5] = ["LastSearch", "ClaudeRelayEnabled", "AllowIntraserviceWrite", "AllowStatusWrite", "StatusOnMove"];

/// Поля верхнего уровня в том порядке, в каком они стоят в тексте.
struct Ordered(Vec<(String, Value)>);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("объект")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut m: A) -> Result<Ordered, A::Error> {
                let mut fields = Vec::new();
                while let Some(entry) = m.next_entry::<String, Value>()? {
                    fields.push(entry);
                }
                Ok(Ordered(fields))
            }
        }
        d.deserialize_map(V)
    }
}

fn fields(text: &str) -> Vec<(String, Value)> {
    serde_json::from_str::<Ordered>(text).unwrap_or_else(|e| panic!("не JSON-объект ({e}):\n{text}")).0
}

/// Разбор без паники: то, что написал `settings_json`, может оказаться не JSON-ом — это тоже расхождение, а не обрыв проверки.
fn try_fields(text: &str) -> Result<Vec<(String, Value)>, String> {
    serde_json::from_str::<Ordered>(text).map(|o| o.0).map_err(|e| format!("не JSON-объект ({e}): {text:?}"))
}

/// Свои поля 1.1.0 (`KnowledgeOpenTickets`, `KnowledgeGitPush`), 1.7.0 (`UseIntraservice`) , 1.11.0 (`SilentDays`, `CheckUpdates`), 1.12.0 (`KnowledgeImageText`) и 1.23.0 (`DiagnosticsReport`): C# их не знает,
/// Rust пишет сразу после 25 полей C#. Сверка с C# — по остальному: эта функция требует их ровно там и убирает.
fn csharp_part(mut fields: Vec<(String, Value)>) -> Vec<(String, Value)> {
    let ours: Vec<&str> = fields.iter().skip(25).take(7).map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        ours,
        [
            "KnowledgeOpenTickets",
            "KnowledgeGitPush",
            "UseIntraservice",
            "SilentDays",
            "CheckUpdates",
            "KnowledgeImageText",
            "DiagnosticsReport"
        ],
        "свои поля — сразу после полей C#: {:?}",
        names(&fields)
    );
    fields.drain(25..32);
    fields
}

fn names(fields: &[(String, Value)]) -> Vec<&str> {
    fields.iter().map(|(k, _)| k.as_str()).collect()
}

fn get<'a>(fields: &'a [(String, Value)], name: &str) -> &'a Value {
    &fields.iter().find(|(k, _)| k == name).unwrap_or_else(|| panic!("поля {name} нет")).1
}

/// Каталог проверки: свой на проверку и процесс, пустой.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tb-rs-settings-write-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Образцы C#: (вход-поля, пароль, весь файл, строка таблицы).
fn golden() -> Vec<(String, String, String, usize)> {
    common::parity("settings-write").into_iter().map(|(line, c)| (c[0].clone(), c[1].clone(), c[2].clone(), line)).collect()
}

/// Значения, которые Rust-версия понимает, одной строкой — чтобы сравнить два `Settings` без знания о том, что хранится «как есть».
fn known(s: &Settings) -> String {
    format!(
        "{:?}",
        (
            (&s.base_url, &s.login, &s.password_protected, s.hide_done_days, s.wip_limit, s.overdue_days),
            (&s.closed_status_names, &s.hotkey, &s.id_pattern, &s.knowledge_dir, s.knowledge_attachments),
            (s.auto_export_closed, s.auto_export_reach, s.auto_sync_minutes, &s.auto_sync_skip_ids, &s.auto_sync_account),
            (&s.auto_export_since, &s.auto_export_seen, &s.auto_export_dir, s.auto_export_mark_reach),
        )
    )
}

/// Значения из входа таблицы: поля — как их читает Rust, пароль — base64 от UTF-8 (так C# с тождеством вместо DPAPI).
fn from_input(input: &str, password: &str) -> Settings {
    let mut s = parse_settings(input).unwrap_or_else(|e| panic!("вход не читается: {e}\n{input}"));
    s.password_protected = if password.is_empty() { String::new() } else { common::base64_of(password) };
    s
}

#[test]
fn rust_writes_the_same_json_values_and_field_order_as_csharp() {
    // Значения образца C# → `settings_json` → те же значения по каждому полю и тот же порядок полей. LastSearch, StatusOnMove и
    // выключатели Rust-версия по входу не знает — их круг проверяет следующая проверка; здесь они сверяются, лишь если вход их не задаёт.
    let mut bad = Vec::new();
    for (input, password, expected, line) in golden() {
        let written = settings_json(&from_input(&input, &password));
        let got = match try_fields(&written) {
            Ok(got) => csharp_part(got),
            Err(e) => {
                bad.push(format!("строка {line}: {e}"));
                continue;
            }
        };
        let want = fields(&expected);
        if names(&got) != CS_ORDER {
            bad.push(format!("строка {line}: поля и порядок: {:?}", names(&got)));
            continue;
        }
        let given: Vec<String> = fields(&input).into_iter().map(|(k, _)| k).collect();
        for name in CS_ORDER {
            if KEPT.contains(&name) && given.iter().any(|g| g == name) {
                continue;
            }
            if get(&got, name) != get(&want, name) {
                bad.push(format!("строка {line}, {name}: здесь {} — C# {}", get(&got, name), get(&want, name)));
            }
        }
    }
    assert!(bad.is_empty(), "Rust пишет не то, что C#:\n{}", bad.join("\n"));
}

#[test]
fn the_written_file_looks_like_csharp_pretty_json() {
    // отступ — по 2 пробела, поле на строку, массив — по элементу на строку, null пишется, конец без перевода строки (File.WriteAllText)
    let text = settings_json(&Settings::default());
    assert!(text.starts_with("{\n  \"Hotkey\": \"Ctrl+Alt+Space\",\n  \"IntraserviceIdPattern\": "), "{text}");
    for line in [
        "  \"AutoSyncSkipIds\": null,",
        "  \"AutoExportSince\": null,",
        "  \"LastSearch\": null,",
        "  \"StatusOnMove\": null,",
        "  \"KnowledgeOpenTickets\": true,",
        "  \"KnowledgeGitPush\": true,",
        "  \"UseIntraservice\": true,",
        "  \"SilentDays\": 5,",
        "  \"CheckUpdates\": true,",
        "  \"KnowledgeImageText\": true,",
        "  \"DiagnosticsReport\": true",
        "    \"Закрыта\",",
    ] {
        assert!(text.lines().any(|l| l == line), "нет строки «{line}»:\n{text}");
    }
    assert!(text.ends_with("\n}"), "{text:?}");
    let with = Settings { auto_export_seen: Some(vec![5, 2]), ..Settings::default() };
    assert!(settings_json(&with).contains("  \"AutoExportSeen\": [\n    5,\n    2\n  ],"), "{}", settings_json(&with));
}

/// Свои поля 1.11.0: нет поля, null или не того вида — по умолчанию; записанное читается тем же; пустая «пропущенная версия» не пишется.
#[test]
fn silence_and_updates_are_read_leniently_and_written_after_the_others() {
    let read = |text: &str| {
        let s = parse_settings(text).unwrap();
        (s.silent_days, s.check_updates, s.skipped_version)
    };
    let usual = || (5, true, String::new());
    assert_eq!(read("{}"), usual());
    assert_eq!(read(r#"{"SilentDays": null, "CheckUpdates": null, "SkippedVersion": null}"#), usual());
    assert_eq!(read(r#"{"SilentDays": "семь", "CheckUpdates": 1, "SkippedVersion": 7}"#), usual());
    assert_eq!(read(r#"{"SilentDays": 0}"#), usual(), "ноль и меньше — не порог: молчали бы все");
    assert_eq!(read(r#"{"SilentDays": 1.5}"#), usual());
    assert_eq!(read(r#"{"SilentDays": 14, "CheckUpdates": false, "SkippedVersion": "1.12.0"}"#), (14, false, "1.12.0".into()));
    let own = Settings { silent_days: 14, check_updates: false, skipped_version: "1.12.0".into(), ..Settings::default() };
    let json = settings_json(&own);
    let at = |k: &str| json.find(&format!("\"{k}\":")).unwrap_or_else(|| panic!("нет поля {k}: {json}"));
    assert!(
        at("UseIntraservice") < at("SilentDays") && at("SilentDays") < at("CheckUpdates") && at("CheckUpdates") < at("SkippedVersion"),
        "{json}"
    );
    assert_eq!(read(&json), (14, false, "1.12.0".into()), "записанное читается тем же");
    assert!(!settings_json(&Settings::default()).contains("SkippedVersion"));
}

/// Своё поле 1.12.0: нет его или не «да/нет» — включено; выключенное записано и читается выключенным.
#[test]
fn image_text_is_on_unless_switched_off() {
    let read = |text: &str| parse_settings(text).unwrap().knowledge_image_text;
    for usual in ["{}", r#"{"KnowledgeImageText": null}"#, r#"{"KnowledgeImageText": "нет"}"#, r#"{"KnowledgeImageText": true}"#] {
        assert!(read(usual), "{usual}");
    }
    assert!(!read(r#"{"KnowledgeImageText": false}"#));
    let off = settings_json(&Settings { knowledge_image_text: false, ..Settings::default() });
    assert!(off.contains("\"KnowledgeImageText\": false") && !read(&off), "{off}");
}

/// То же — у своего поля 1.23.0.
#[test]
fn the_report_is_on_unless_switched_off() {
    let read = |text: &str| parse_settings(text).unwrap().diagnostics_report;
    for usual in ["{}", r#"{"DiagnosticsReport": null}"#, r#"{"DiagnosticsReport": 0}"#, r#"{"DiagnosticsReport": true}"#] {
        assert!(read(usual), "{usual}");
    }
    let off = settings_json(&Settings { diagnostics_report: false, ..Settings::default() });
    assert!(off.contains("\"DiagnosticsReport\": false") && !read(&off), "{off}");
}

#[test]
fn reading_each_csharp_file_gives_the_same_values_and_nothing_is_lost_on_writing_it_back() {
    // чтение образца C# → те же значения, что у входа; запись прочитанного обратно → тот же файл по значениям всех 25 полей и порядку
    let mut bad = Vec::new();
    for (input, password, expected, line) in golden() {
        let read = match parse_settings(&expected) {
            Ok(s) => s,
            Err(e) => {
                bad.push(format!("строка {line}: образец не читается: {e}"));
                continue;
            }
        };
        let want = from_input(&input, &password);
        if known(&read) != known(&want) {
            bad.push(format!("строка {line}: прочитано\n   {}\n   ожидалось\n   {}", known(&read), known(&want)));
        }
        let (back, orig) = (try_fields(&settings_json(&read)).map(csharp_part), fields(&expected));
        if back.as_ref().map(|b| names(b) != CS_ORDER || *b != orig) != Ok(false) {
            bad.push(format!("строка {line}: после чтения и записи файл другой:\n   {back:?}\n   {orig:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Образец с полным набором: последняя строка таблицы (все 25 полей заданы, пароль — «токен»).
fn full_golden() -> String {
    let (_, password, text, _) = golden().pop().unwrap();
    assert_eq!(password, "токен");
    text
}

/// Файл на месте, загрузка и запись без правок → все поля прежние.
fn load_and_save(dir: &Path, file: &str) -> String {
    fs::write(dir.join("settings.json"), file).unwrap();
    let (mut s, problem) = load_settings(dir);
    assert_eq!(problem, "", "файл читается");
    s.save(dir).unwrap();
    fs::read_to_string(dir.join("settings.json")).unwrap()
}

#[test]
fn a_csharp_file_loaded_and_saved_keeps_every_field_and_the_unknown_ones() {
    let dir = temp("roundtrip");
    let golden = full_golden();
    // два незнакомых поля: одно в начале, одно (со вложенным) в конце
    let file = golden.replacen("{\n", "{\n  \"Early\": 1.5,\n", 1).replacen(
        "\n}",
        ",\n  \"FutureThing\": {\"a\": [1, 2, {\"b\": null}], \"я\": \"№\"}\n}",
        1,
    );
    let saved = csharp_part(fields(&load_and_save(&dir, &file)));
    let orig = fields(&golden);
    // известные — на своих местах и в порядке C#, значения те же; незнакомые — после последнего поля C#
    assert_eq!(names(&saved)[..25], CS_ORDER, "порядок известных полей: {:?}", names(&saved));
    for (name, value) in &orig {
        assert_eq!(get(&saved, name), value, "{name} изменилось при записи без правок");
    }
    assert_eq!(saved.len(), 27, "лишних и потерянных полей нет: {:?}", names(&saved));
    assert_eq!(get(&saved, "Early"), &serde_json::json!(1.5), "незнакомое поле из начала файла потеряно");
    assert_eq!(get(&saved, "FutureThing"), &serde_json::json!({"a": [1, 2, {"b": null}], "я": "№"}), "незнакомое со вложенным потеряно");
    assert!(names(&saved)[25..].iter().all(|n| ["Early", "FutureThing"].contains(n)), "незнакомые — после полей C#: {:?}", names(&saved));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_password_blob_is_written_back_exactly_as_read() {
    // C# перешифровывает при каждой записи и пишет «» вместо нерасшифрованного; Rust — тот же base64 (решение раунда А1)
    let golden = full_golden();
    let original = format!("\"IntraservicePasswordProtected\": \"{}\"", common::base64_of("токен"));
    assert!(golden.contains(&original), "образец: пароль в файле");
    for (name, blob) in [
        ("dpapi", "AQAAANCMnd8BFdERjHoAwE/Cl+sBAAAAFFpm3p0+Ok2oqYX1g8sn1gAAAAACAAAAAAAQZgAAAAEAACAAAAA="),
        ("not-base64", "это не base64 !!"),
        ("empty", ""),
    ] {
        let dir = temp(&format!("password-{name}"));
        let file = golden.replace(&original, &format!("\"IntraservicePasswordProtected\": {}", serde_json::to_string(blob).unwrap()));
        let saved = fields(&load_and_save(&dir, &file));
        assert_eq!(get(&saved, "IntraservicePasswordProtected"), &Value::String(blob.into()), "{name}: пароль изменился при записи");
        fs::remove_dir_all(&dir).unwrap();
    }
    // и после правки другого поля — тот же
    let dir = temp("password-edit");
    fs::write(dir.join("settings.json"), &golden).unwrap();
    let (mut s, _) = load_settings(&dir);
    s.wip_limit = 9;
    s.save(&dir).unwrap();
    let saved = fields(&fs::read_to_string(dir.join("settings.json")).unwrap());
    assert_eq!(get(&saved, "WipLimit"), &serde_json::json!(9));
    assert_eq!(get(&saved, "IntraservicePasswordProtected"), &Value::String(common::base64_of("токен")));
    assert_eq!(get(&saved, "LastSearch"), get(&fields(&golden), "LastSearch"), "непонятное Rust-версии при правке своего поля не тронуто");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_file_gives_defaults_and_a_defaults_file() {
    let dir = temp("missing");
    assert_eq!(load_settings(&dir), (Settings::default(), String::new()), "нет файла — настройки по умолчанию, без сообщения");
    let written =
        fields(&fs::read_to_string(dir.join("settings.json")).expect("C# при отсутствии файла пишет файл с настройками по умолчанию"));
    let defaults = fields(&golden().into_iter().find(|(i, p, _, _)| i == "{}" && p.is_empty()).unwrap().2);
    assert_eq!(csharp_part(written), defaults, "файл по умолчанию — как у C#, и свои поля после его полей");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_of_json_null_is_defaults_without_a_problem_and_stays() {
    // C# `AppSettings.Load`: `Deserialize(...) ?? new()` — `null` даёт настройки по умолчанию, без сообщения и без `.corrupt-…`
    let dir = temp("null");
    fs::write(dir.join("settings.json"), "null").unwrap();
    assert_eq!(load_settings(&dir), (Settings::default(), String::new()), "null — настройки по умолчанию, без сообщения");
    let mut names: Vec<String> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["settings.json"], "файл на месте, `.corrupt-…` нет");
    assert_eq!(fs::read_to_string(dir.join("settings.json")).unwrap(), "null", "файл не переписан при чтении");
}

#[test]
fn a_corrupt_file_is_moved_aside_and_defaults_are_written() {
    let dir = temp("corrupt");
    let text = "{ \"IntraserviceBaseUrl\": \"https://hd\", ";
    fs::write(dir.join("settings.json"), text).unwrap();
    let (s, problem) = load_settings(&dir);
    assert_eq!(s, Settings::default(), "испорчен — настройки по умолчанию");
    let aside: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("settings.json.corrupt-"))
        .collect();
    assert_eq!(aside.len(), 1, "старый файл отложен в settings.json.corrupt-…: {aside:?}");
    let stamp = &aside[0]["settings.json.corrupt-".len()..];
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    assert!(stamp.split_once('-').is_some_and(|(d, t)| digits(d, 8) && digits(t, 6)), "время — yyyyMMdd-HHmmss: {stamp}");
    assert_eq!(fs::read_to_string(dir.join(&aside[0])).unwrap(), text, "отложенный файл — как был");
    let prefix = format!("settings.json испорчен — настройки сброшены, старый файл: {}. ", aside[0]);
    assert!(
        problem.starts_with(&prefix) && problem.len() > prefix.len(),
        "текст как у C#, и за ним причина разбора:\n{problem}\nждали начало: {prefix}"
    );
    assert_eq!(
        fields(&fs::read_to_string(dir.join("settings.json")).unwrap()),
        fields(&settings_json(&Settings::default())),
        "на месте — файл с настройками по умолчанию"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_that_cannot_be_read_is_retried_then_kept_until_the_first_save() {
    // Файл «занят» на Linux не устроить: вместо него — папка с таким именем (чтение даёт ошибку ввода-вывода, не «нет файла»)
    let dir = temp("unread");
    let blocker = dir.join("settings.json");
    fs::create_dir(&blocker).unwrap();
    fs::write(blocker.join("inner.txt"), "моё").unwrap();
    let start = Instant::now();
    let (s, problem) = load_settings(&dir);
    // три попытки с двумя паузами по 200 мс: быстрее нельзя (нижняя граница не флакает на медленной машине). Только на
    // Linux: на Windows чтение папки — «нет доступа», а его, как C# (`UnauthorizedAccess` не `IOException`), не повторяют;
    // счёт попыток через шов — в settings_denied.rs
    if cfg!(unix) {
        assert!(start.elapsed() >= Duration::from_millis(400), "чтение повторяется 3 раза через 200 мс, ушло {:?}", start.elapsed());
    }
    assert_eq!(s, Settings::default());
    let prefix = "settings.json не прочитан — перезапустите приложение; пока настройки по умолчанию, файл не затирается. ";
    assert!(problem.starts_with(prefix) && problem.len() > prefix.len(), "текст как у C#, и за ним причина:\n{problem}");
    assert!(blocker.is_dir() && blocker.join("inner.txt").exists(), "не прочитан — файл не затирается и не уходит в сторону");
    // первая запись: старое — в settings.json.unread-…, на его месте — новый файл
    let mut s = s;
    s.wip_limit = 8;
    s.save(&dir).unwrap();
    let moved: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("settings.json.unread-"))
        .collect();
    assert_eq!(moved.len(), 1, "settings.json.unread-…: {moved:?}");
    assert!(dir.join(&moved[0]).join("inner.txt").exists(), "в сторону ушло то, что было");
    assert_eq!(get(&fields(&fs::read_to_string(&blocker).unwrap()), "WipLimit"), &serde_json::json!(8), "на месте — новый файл");
    // вторая запись уже не откладывает
    s.wip_limit = 9;
    s.save(&dir).unwrap();
    assert_eq!(get(&fields(&fs::read_to_string(&blocker).unwrap()), "WipLimit"), &serde_json::json!(9));
    assert!(dir.join(&moved[0]).join("inner.txt").exists(), "отложенное осталось как было, вторая запись его не трогает");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_read_file_is_saved_without_the_unread_move_and_leaves_no_temp_files() {
    let dir = temp("plain-save");
    let mut s = Settings { wip_limit: 7, ..Settings::default() };
    s.save(&dir).unwrap();
    s.wip_limit = 6;
    s.save(&dir).unwrap();
    let left: Vec<String> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(left, ["settings.json"], "только файл настроек: ни .unread, ни временных");
    assert_eq!(get(&fields(&fs::read_to_string(dir.join("settings.json")).unwrap()), "WipLimit"), &serde_json::json!(6));
    // нечем записать (на месте файла непустая папка) — причина в Err, а не паника
    let blocked = temp("blocked");
    fs::create_dir_all(blocked.join("settings.json").join("x")).unwrap();
    let err = Settings::default().save(&blocked).expect_err("записать не на что — ошибка");
    assert!(!err.is_empty(), "причина названа");
    fs::remove_dir_all(&dir).unwrap();
    fs::remove_dir_all(&blocked).unwrap();
}

#[test]
fn a_duplicate_key_takes_the_last_value_and_is_written_once() {
    // как System.Text.Json: последний побеждает, ошибки нет
    let dir = temp("duplicate");
    let saved = load_and_save(
        &dir,
        r#"{"WipLimit": 1, "Hotkey": "A", "WipLimit": 9, "Hotkey": "B", "Future": 1, "Future": 2, "LastSearch": null, "LastSearch": {"Words": "x"}}"#,
    );
    let f = fields(&saved);
    assert_eq!(
        f.iter().filter(|(k, _)| k == "WipLimit" || k == "Hotkey" || k == "Future" || k == "LastSearch").count(),
        4,
        "каждое — один раз:\n{saved}"
    );
    assert_eq!(get(&f, "WipLimit"), &serde_json::json!(9));
    assert_eq!(get(&f, "Hotkey"), &serde_json::json!("B"));
    assert_eq!(get(&f, "Future"), &serde_json::json!(2));
    assert_eq!(
        get(&f, "LastSearch"),
        &serde_json::json!({"Words": "x", "Mine": false, "Executor": "", "Creator": "", "Status": "Any", "StatusId": 0, "ServiceId": 0, "WithChildren": true, "TypeId": 0, "CreatedFrom": "", "CreatedTo": "", "ChangedFrom": "", "ChangedTo": "", "ClosedFrom": "", "ClosedTo": "", "SavedFilterId": 0, "IncludeArchived": true, "Limit": 500, "ObserverMine": false, "Observer": ""})
    );
    assert_eq!(parse_settings(r#"{"WipLimit": 1, "WipLimit": 9}"#).map(|s| s.wip_limit), Ok(9), "и при разборе без файла");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_hand_edited_file_with_comments_and_trailing_commas_is_read_and_written_as_plain_json() {
    let dir = temp("jsonc");
    let saved = load_and_save(
        &dir,
        "{\n  // мой сервер\n  \"IntraserviceBaseUrl\": \"https://hd\", /* блок */\n  \"LastSearch\": {\"Words\": \"x\", // c\n  },\n  \"Future\": [1, 2,],\n}",
    );
    let f = fields(&saved);
    assert_eq!(get(&f, "IntraserviceBaseUrl"), &serde_json::json!("https://hd"));
    assert_eq!(
        get(&f, "LastSearch"),
        &serde_json::json!({"Words": "x", "Mine": false, "Executor": "", "Creator": "", "Status": "Any", "StatusId": 0, "ServiceId": 0, "WithChildren": true, "TypeId": 0, "CreatedFrom": "", "CreatedTo": "", "ChangedFrom": "", "ChangedTo": "", "ClosedFrom": "", "ClosedTo": "", "SavedFilterId": 0, "IncludeArchived": true, "Limit": 500, "ObserverMine": false, "Observer": ""})
    );
    assert_eq!(get(&f, "Future"), &serde_json::json!([1, 2]));
    assert!(
        !saved.contains("// мой сервер") && !saved.contains("/* блок */") && !saved.contains("// c"),
        "комментариев в записанном нет:\n{saved}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

/// Текст настроек в UTF-16 с меткой порядка байтов (так сохраняет «Блокнот» Windows): кириллица и ASCII.
fn utf16(text: &str, big: bool) -> Vec<u8> {
    let mut bytes = if big { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
    for unit in text.encode_utf16() {
        bytes.extend(if big { unit.to_be_bytes() } else { unit.to_le_bytes() });
    }
    bytes
}

fn corrupt_asides(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.contains(".corrupt-") || n.contains(".unread-"))
        .collect()
}

#[test]
fn a_utf16_file_with_a_bom_is_read_with_its_values_and_stays_in_place() {
    // C# `File.ReadAllText` сам определяет UTF-16 по метке; Rust читал только UTF-8 — файл «Блокнота» считался испорченным,
    // уходил в `.corrupt-…`, а адрес, логин и пароль сбрасывались
    let text = "{\"IntraserviceBaseUrl\": \"https://hd.example.ru\", \"IntraserviceLogin\": \"Иван\", \"WipLimit\": 7}";
    for (what, big) in [("UTF-16 LE", false), ("UTF-16 BE", true)] {
        let dir = temp(if big { "utf16-be" } else { "utf16-le" });
        let bytes = utf16(text, big);
        fs::write(dir.join("settings.json"), &bytes).unwrap();
        let (s, problem) = load_settings(&dir);
        assert_eq!(problem, "", "{what}: читается без сообщения");
        assert_eq!(
            (s.base_url.as_str(), s.login.as_str(), s.wip_limit),
            ("https://hd.example.ru", "Иван", 7),
            "{what}: значения из файла, не по умолчанию"
        );
        assert_eq!(fs::read(dir.join("settings.json")).unwrap(), bytes, "{what}: файл на месте и не переписан");
        assert!(corrupt_asides(&dir).is_empty(), "{what}: ничего не отложено: {:?}", corrupt_asides(&dir));
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_utf8_file_with_a_bom_is_read_with_its_values_and_stays_in_place() {
    // «Блокнот» пишет UTF-8 с меткой EF BB BF: C# её снимает, значения читаются, файл не «испорчен»
    let text = "{\"IntraserviceBaseUrl\": \"https://hd.example.ru\", \"IntraserviceLogin\": \"Иван\", \"WipLimit\": 7}";
    let dir = temp("utf8-bom");
    let bytes = [b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat();
    fs::write(dir.join("settings.json"), &bytes).unwrap();
    for (what, (s, problem)) in [("запись", load_settings(&dir)), ("чтение", read_settings(&dir))] {
        assert_eq!(problem, "", "{what}: читается без сообщения");
        assert_eq!(
            (s.base_url.as_str(), s.login.as_str(), s.wip_limit),
            ("https://hd.example.ru", "Иван", 7),
            "{what}: значения из файла, не по умолчанию"
        );
    }
    assert_eq!(fs::read(dir.join("settings.json")).unwrap(), bytes, "файл на месте и не переписан");
    assert!(corrupt_asides(&dir).is_empty(), "ничего не отложено: {:?}", corrupt_asides(&dir));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_save_after_a_utf16_read_writes_utf8_without_a_bom() {
    // C# `File.WriteAllText` — UTF-8 без метки: после первой записи файл уже в нём, и в нём те же значения
    let dir = temp("utf16-save");
    let text = "{\"IntraserviceLogin\": \"Иван\", \"WipLimit\": 7}";
    fs::write(dir.join("settings.json"), utf16(text, false)).unwrap();
    let (mut s, _) = load_settings(&dir);
    s.wip_limit = 8;
    s.save(&dir).unwrap();
    let bytes = fs::read(dir.join("settings.json")).unwrap();
    assert!(!bytes.starts_with(&[0xFF, 0xFE]) && !bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "без метки порядка байтов: {:?}", &bytes[..4]);
    let saved = fields(&String::from_utf8(bytes).expect("записано как UTF-8"));
    assert_eq!(get(&saved, "IntraserviceLogin"), &serde_json::json!("Иван"));
    assert_eq!(get(&saved, "WipLimit"), &serde_json::json!(8));
    fs::remove_dir_all(&dir).unwrap();
}

// ---------- выключатели записи (1.14.0): пишутся в поля C#, остальное как прочитано ----------

#[test]
fn the_write_switches_are_set_in_the_csharp_fields_and_nothing_else_changes() {
    let text = r#"{"LastSearch": {"Words": "x"}, "ClaudeRelayEnabled": true, "StatusOnMove": {"Done": {"Id": 29, "Name": "Выполнена"}}, "Future": 1}"#;
    let mut s = parse_settings(text).unwrap();
    let before = fields(&settings_json(&s));
    for (reply, offer) in [(true, false), (false, true), (true, true), (false, false)] {
        s.set_allow_reply(reply);
        s.set_allow_status_offer(offer);
        let after = fields(&settings_json(&s));
        assert_eq!(names(&after), names(&before), "{reply}/{offer}: порядок и набор полей прежние");
        assert_eq!(
            (get(&after, "AllowIntraserviceWrite"), get(&after, "AllowStatusWrite")),
            (&Value::Bool(reply), &Value::Bool(offer)),
            "{reply}/{offer}: записано в поля C#"
        );
        for (name, value) in &before {
            if name != "AllowIntraserviceWrite" && name != "AllowStatusWrite" {
                assert_eq!(get(&after, name), value, "{reply}/{offer}: поле {name} не тронуто");
            }
        }
        assert_eq!((s.allow_reply(), s.allow_status_offer()), (reply, reply && offer), "{reply}/{offer}: читается");
    }
}

#[test]
fn switching_replies_off_and_on_through_the_file_keeps_the_status_offer() {
    let dir = temp("switches");
    let mut s = Settings::default();
    s.set_allow_reply(true);
    s.set_allow_status_offer(true);
    s.save(&dir).unwrap();
    let mut s = load_settings(&dir).0;
    assert!(s.allow_status_offer(), "обе включены и пережили запись");
    s.set_allow_reply(false);
    s.save(&dir).unwrap();
    let mut s = load_settings(&dir).0;
    assert_eq!((s.allow_reply(), s.allow_status_offer()), (false, false), "ответы выключены — статус не предлагается");
    s.set_allow_reply(true);
    assert!(s.allow_status_offer(), "вторая галочка в файле не сброшена");
    fs::remove_dir_all(&dir).unwrap();
}

/// Против заглушки проходит: чтение уже есть. Держит «файл C# с true — включено, выключатель Rust пишет поверх него».
#[test]
fn a_file_written_by_csharp_with_true_is_on() {
    let on: Vec<String> =
        golden().into_iter().map(|(_, _, file, _)| file).filter(|f| f.contains("\"AllowIntraserviceWrite\": true")).collect();
    assert!(!on.is_empty(), "в таблице есть файл C# с включённой записью");
    for file in on {
        let s = parse_settings(&file).unwrap();
        assert!(s.allow_reply(), "ответы включены в C# — включены и здесь");
        assert_eq!(s.allow_status_offer(), get(&fields(&file), "AllowStatusWrite") == &Value::Bool(true));
    }
}
