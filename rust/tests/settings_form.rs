//! Правила формы настроек (карточка А2-1): значения из `Settings`, ошибки под полями, предупреждение про http, проверка перед
//! «Проверить подключение», запись формы в `Settings` и «сменилась ли учётная запись» — как `SettingsViewModel` у C#. Образцы —
//! таблицы `parity/settings-form-*.tsv` (ответы пишет C#); что в таблицу не ложится (типы, состояние, порядок вызовов) —
//! проверки ниже. Хоткей в таблицу не попал: разбор у C# на типах WPF (`Key`), на Linux его не спросить — см. отчёт карточки.

mod common;

use std::cell::{Cell, RefCell};
use ticketboard::export::AttachmentScope;
use ticketboard::export::closed::ExportReach;
use ticketboard::settings::form::*;
use ticketboard::settings::*;

/// Как у C#: хоткей, который окно считает непонятым.
const HOTKEY_ERROR: &str = "Не понял хоткей. Пример: Ctrl+Alt+Space, Ctrl+Alt+T";
const NO_GROUP: &str = r"Нужна группа 1 с номером, например (\d{4,8})";
const BAD_URL: &str = "Нужен полный адрес: https://helpdesk.company.ru";
const HTTP_WARNING: &str = "По http пароль уходит открытым текстом — лучше https";

fn default_form() -> Form {
    Form::of(&Settings::default())
}

/// «Шифрование» проверок: тот же текст с меткой — видно, что `apply` его вызвал и что записал.
fn protect(plain: &str) -> Result<String, String> {
    Ok(format!("protected({plain})"))
}

fn no_protect(_: &str) -> Result<String, String> {
    panic!("пароль не введён — шифровать нечего")
}

fn lines(items: &[String]) -> String {
    items.join("\n")
}

fn reach(name: &str) -> ExportReach {
    match name {
        "Mine" => ExportReach::Mine,
        "Closed" => ExportReach::Closed,
        "All" => ExportReach::All,
        other => panic!("охват {other}"),
    }
}

fn scope(name: &str) -> AttachmentScope {
    match name {
        "Mine" => AttachmentScope::Mine,
        "All" => AttachmentScope::All,
        "None" => AttachmentScope::None,
        other => panic!("вложения {other}"),
    }
}

fn assert_no_mismatches(found: Vec<String>) {
    assert!(found.is_empty(), "расхождения с C#:\n{}", found.join("\n"));
}

// ---------- «Form::of» ----------

#[test]
fn form_of_defaults_fills_what_the_window_shows() {
    let f = default_form();
    assert_eq!(f.hotkey, "Ctrl+Alt+Space", "хоткей по умолчанию");
    assert_eq!(f.id_pattern, r"(?:Task/View/|[#№]\s?)(\d{4,8})", "регулярка по умолчанию");
    assert_eq!((f.hide_done_days.as_str(), f.wip_limit.as_str(), f.overdue_days.as_str()), ("7", "5", "3"), "пороги доски — текстом");
    assert_eq!(f.auto_sync_minutes, "5", "автообновление — минуты текстом");
    assert_eq!((f.base_url.as_str(), f.login.as_str(), f.password.as_str()), ("", "", ""), "адрес, логин и пароль пустые");
    assert!(!f.auto_export_closed, "выгрузка выключена");
    assert_eq!(f.auto_export_reach, ExportReach::Mine);
    assert_eq!(f.knowledge_attachments, AttachmentScope::Mine, "вложения — «Моих заявок», не «Не скачивать»");
}

#[test]
fn form_of_a_stored_password_leaves_the_field_empty() {
    // окно пароль не показывает: пусто — «не менять»
    let s = Settings { password_protected: "AQAAANCMnd8=".into(), ..Settings::default() };
    let f = Form::of(&s);
    assert_eq!(f.password, "", "сохранённый пароль в поле не попадает");
    assert_eq!(f.wip_limit, "5", "остальное окно заполняет как всегда");
}

#[test]
fn form_of_a_value_with_no_row_shows_the_first_row() {
    // у C# `FirstOrDefault(...) ?? Choices[0]`: Other(n) — «Мои закрытые» и «Моих заявок»; записав форму, он молча запишет Mine
    for r in [ExportReach::Other(3), ExportReach::Other(7), ExportReach::Other(-1)] {
        let s = Settings { auto_export_reach: r, ..Settings::default() };
        let f = Form::of(&s);
        assert_eq!((f.auto_export_reach, f.wip_limit.as_str()), (ExportReach::Mine, "5"), "охват {r:?}");
    }
    for a in [AttachmentScope::Other(9), AttachmentScope::Other(-1)] {
        let s = Settings { knowledge_attachments: a, ..Settings::default() };
        assert_eq!(Form::of(&s).knowledge_attachments, AttachmentScope::Mine, "вложения {a:?}");
    }
}

#[test]
fn form_of_keeps_the_values_that_have_a_row() {
    let s = Settings {
        auto_export_closed: true,
        auto_export_reach: ExportReach::All,
        knowledge_attachments: AttachmentScope::None,
        ..Settings::default()
    };
    let f = Form::of(&s);
    assert!(f.auto_export_closed);
    assert_eq!((f.auto_export_reach, f.knowledge_attachments), (ExportReach::All, AttachmentScope::None));
    let s = Settings { auto_export_reach: ExportReach::Closed, knowledge_attachments: AttachmentScope::All, ..Settings::default() };
    let f = Form::of(&s);
    assert_eq!((f.auto_export_reach, f.knowledge_attachments), (ExportReach::Closed, AttachmentScope::All));
}

#[test]
fn form_of_numbers_are_the_text_as_stored_even_out_of_range() {
    // вписанное руками в settings.json окно показывает как есть и тут же красит ошибкой
    let s = Settings { hide_done_days: 400, wip_limit: -5, overdue_days: 0, auto_sync_minutes: 9999, ..Settings::default() };
    let f = Form::of(&s);
    assert_eq!(
        (f.hide_done_days.as_str(), f.wip_limit.as_str(), f.overdue_days.as_str(), f.auto_sync_minutes.as_str()),
        ("400", "-5", "0", "9999")
    );
    let e = check(&f);
    assert_eq!(
        (e.hide_done_days.as_str(), e.wip_limit.as_str(), e.overdue_days.as_str(), e.auto_sync_minutes.as_str()),
        ("Целое число от 0 до 365", "Целое число от 1 до 50", "Целое число от 1 до 90", "Целое число от 0 до 120")
    );
    assert!(e.any());
}

#[test]
fn form_of_text_fields_are_not_trimmed() {
    let s = Settings { base_url: " https://hd/ ".into(), login: " me ".into(), hotkey: " Ctrl+Alt+T ".into(), ..Settings::default() };
    let f = Form::of(&s);
    assert_eq!((f.base_url.as_str(), f.login.as_str(), f.hotkey.as_str()), (" https://hd/ ", " me ", " Ctrl+Alt+T "));
}

#[test]
fn form_of_matches_csharp_on_settings_files() {
    // settings.json → поля формы; ответ пишет C# (SettingsViewModel над AppSettings.Load)
    assert_no_mismatches(common::parity_mismatches("settings-form-of", |c| {
        let Ok(s) = parse_settings(&c[0]) else { return "ОШИБКА".into() };
        let f = Form::of(&s);
        lines(&[
            format!("hotkey={}", f.hotkey),
            format!("pattern={}", f.id_pattern),
            format!("hide={}", f.hide_done_days),
            format!("wip={}", f.wip_limit),
            format!("overdue={}", f.overdue_days),
            format!("sync={}", f.auto_sync_minutes),
            format!("url={}", f.base_url),
            format!("login={}", f.login),
            format!("export={}", if f.auto_export_closed { "да" } else { "нет" }),
            format!("reach={}", f.auto_export_reach),
            format!("attachments={}", f.knowledge_attachments),
        ])
    }));
}

// ---------- ошибки под полями ----------

#[test]
fn a_default_form_has_no_errors_and_no_warning() {
    let f = default_form();
    let e = check(&f);
    assert!(!e.any(), "форма из настроек по умолчанию верна");
    for (name, text) in [
        ("hotkey", &e.hotkey),
        ("id_pattern", &e.id_pattern),
        ("hide_done_days", &e.hide_done_days),
        ("wip_limit", &e.wip_limit),
        ("overdue_days", &e.overdue_days),
        ("base_url", &e.base_url),
        ("auto_sync_minutes", &e.auto_sync_minutes),
    ] {
        assert_eq!(text, "", "ошибки у поля {name} нет");
    }
    assert_eq!(http_warning(&f), "");
    let bad = Form { wip_limit: "0".into(), ..f };
    assert!(check(&bad).any(), "а с одним неверным полем — есть");
}

#[test]
fn each_field_has_its_own_error_and_it_alone_blocks_saving() {
    // одно поле неверно — ошибка только под ним, и `any()` её видит
    type Break = (&'static str, fn(&mut Form), fn(&Errors) -> &str, &'static str);
    let cases: [Break; 7] = [
        ("hotkey", |f| f.hotkey = "Ctrl+Alt+".into(), |e| &e.hotkey, HOTKEY_ERROR),
        ("id_pattern", |f| f.id_pattern = r"\d+".into(), |e| &e.id_pattern, NO_GROUP),
        ("hide_done_days", |f| f.hide_done_days = "366".into(), |e| &e.hide_done_days, "Целое число от 0 до 365"),
        ("wip_limit", |f| f.wip_limit = "0".into(), |e| &e.wip_limit, "Целое число от 1 до 50"),
        ("overdue_days", |f| f.overdue_days = "91".into(), |e| &e.overdue_days, "Целое число от 1 до 90"),
        ("base_url", |f| f.base_url = "helpdesk".into(), |e| &e.base_url, BAD_URL),
        ("auto_sync_minutes", |f| f.auto_sync_minutes = "121".into(), |e| &e.auto_sync_minutes, "Целое число от 0 до 120"),
    ];
    for (name, spoil, field, text) in cases {
        let mut f = default_form();
        spoil(&mut f);
        let e = check(&f);
        assert_eq!(field(&e), text, "поле {name}: текст ошибки");
        assert!(e.any(), "поле {name}: any() видит ошибку");
        let others: Vec<&str> =
            [&e.hotkey, &e.id_pattern, &e.hide_done_days, &e.wip_limit, &e.overdue_days, &e.base_url, &e.auto_sync_minutes]
                .into_iter()
                .map(String::as_str)
                .filter(|t| !t.is_empty())
                .collect();
        assert_eq!(others, [text], "поле {name}: чужих ошибок нет");
    }
}

#[test]
fn hotkey_errors_use_the_csharp_text() {
    // что понимают оба разбора: имена, которые есть и у `HotkeyService.TryParse`, и у `hotkey::parse`
    for good in ["Ctrl+Alt+Space", "Ctrl+Alt+T", " ctrl + shift + f5 ", "Win+D1", "Ctrl+A+B", "Alt+Return"] {
        let f = Form { hotkey: good.into(), ..default_form() };
        assert_eq!(check(&f).hotkey, "", "«{good}» понят");
    }
    // без клавиши и с неизвестным именем — как у C# (`vk != 0`, `Enum.TryParse`)
    for bad in ["", "   ", "Ctrl+Alt", "Ctrl+Alt+", "+", "Ctrl+Alt+Пробел", "Ctrl+Alt+Nonsense", "Ctrl Alt Space", "Ctrl+Alt+Space2"]
    {
        let f = Form { hotkey: bad.into(), ..default_form() };
        assert_eq!(check(&f).hotkey, HOTKEY_ERROR, "«{bad}» не понят");
    }
}

#[test]
fn a_pattern_that_does_not_parse_says_so_in_russian_with_the_engine_message() {
    // у C# тут `ex.Message` .NET; у Rust — свой движок: «Не понял регулярку: <сообщение regex-lite>» (решение лида)
    for bad in ["(", "[a-z", "*a", r"(\d{4,8}"] {
        let f = Form { id_pattern: bad.into(), ..default_form() };
        let e = check(&f).id_pattern;
        let tail = e.strip_prefix("Не понял регулярку: ").unwrap_or_else(|| panic!("«{bad}»: ошибка «{e}» без «Не понял регулярку: »"));
        assert!(!tail.trim().is_empty(), "«{bad}»: после двоеточия — сообщение движка");
    }
}

#[test]
fn a_pattern_regex_lite_cannot_take_is_an_error_not_a_panic() {
    // .NET принимает заглядывание вперёд и обратную ссылку, regex-lite — нет (ponytail link.rs): окно скажет «не понял», не упадёт
    for odd in [r"(?=#)(\d+)", r"(\d)\1"] {
        let f = Form { id_pattern: odd.into(), ..default_form() };
        let e = check(&f).id_pattern;
        assert!(e.starts_with("Не понял регулярку: "), "«{odd}»: «{e}»");
        assert!(check(&f).any());
    }
}

#[test]
fn a_named_group_counts_as_group_one() {
    let f = Form { id_pattern: r"(?<id>\d+)".into(), ..default_form() };
    assert_eq!(check(&f).id_pattern, "", "именованная группа — группа 1 (GetGroupNumbers)");
    let f = Form { id_pattern: r"(?:\d+)".into(), ..default_form() };
    assert_eq!(check(&f).id_pattern, NO_GROUP, "а группа без захвата — нет");
}

#[test]
fn numbers_and_errors_match_csharp() {
    // `int.TryParse(text.Trim())` и границы: поле, текст → «ошибка|что записано»
    assert_no_mismatches(common::parity_mismatches("settings-form-int", |c| {
        let mut f = default_form();
        let e = match c[0].as_str() {
            "hide" => {
                f.hide_done_days = c[1].clone();
                check(&f).hide_done_days
            }
            "wip" => {
                f.wip_limit = c[1].clone();
                check(&f).wip_limit
            }
            "overdue" => {
                f.overdue_days = c[1].clone();
                check(&f).overdue_days
            }
            "sync" => {
                f.auto_sync_minutes = c[1].clone();
                check(&f).auto_sync_minutes
            }
            other => panic!("поле {other}"),
        };
        if !e.is_empty() {
            return format!("{e}|-");
        }
        match apply(&Settings::default(), &f, &protect) {
            Ok(s) => format!(
                "|{}",
                match c[0].as_str() {
                    "hide" => s.hide_done_days,
                    "wip" => s.wip_limit,
                    "overdue" => s.overdue_days,
                    _ => s.auto_sync_minutes as i64,
                }
            ),
            Err(e) => format!("apply не записал верную форму: {e}"),
        }
    }));
}

#[test]
fn the_url_error_the_warning_and_the_saved_value_match_csharp() {
    // `IsValidUrl` (= .NET `Uri.TryCreate`, http/https), `IsHttp`, `.Trim()` при записи; ответ — «ошибка|предупреждение|записано»
    assert_no_mismatches(common::parity_mismatches("settings-form-url", |c| {
        let f = Form { base_url: c[0].clone(), ..default_form() };
        let saved = match apply(&Settings::default(), &f, &protect) {
            Ok(s) => s.base_url,
            Err(e) => format!("apply не записал: {e}"),
        };
        format!("{}|{}|{}", check(&f).base_url, http_warning(&f), saved)
    }));
}

#[test]
fn whole_forms_give_csharps_seven_errors_and_the_warning() {
    // форма целиком: регулярка, числа, адрес → строки ошибок, предупреждение, «можно ли сохранить». Хоткей — верный (""), текст
    // ошибки самой регулярки заменён на «НЕ РАЗОБРАНА»: у .NET он свой
    assert_no_mismatches(common::parity_mismatches("settings-form-errors", |c| {
        let f = Form {
            id_pattern: c[0].clone(),
            hide_done_days: c[1].clone(),
            wip_limit: c[2].clone(),
            overdue_days: c[3].clone(),
            auto_sync_minutes: c[4].clone(),
            base_url: c[5].clone(),
            ..default_form()
        };
        let e = check(&f);
        let pattern = if e.id_pattern.starts_with("Не понял регулярку: ") {
            "НЕ РАЗОБРАНА".to_string()
        } else {
            e.id_pattern.clone()
        };
        lines(&[
            e.hotkey.clone(),
            pattern,
            e.hide_done_days.clone(),
            e.wip_limit.clone(),
            e.overdue_days.clone(),
            e.auto_sync_minutes.clone(),
            e.base_url.clone(),
            http_warning(&f),
            (if e.any() { "нельзя" } else { "можно" }).into(),
        ])
    }));
}

#[test]
fn the_http_warning_does_not_block_saving() {
    let f = Form { base_url: "http://hd.example.ru".into(), ..default_form() };
    assert_eq!(http_warning(&f), HTTP_WARNING);
    assert!(!check(&f).any(), "предупреждение — не ошибка: сохранить можно");
    let f = Form { base_url: "https://hd.example.ru".into(), ..default_form() };
    assert_eq!(http_warning(&f), "", "https — без предупреждения");
    let f = Form { base_url: "http://".into(), ..default_form() };
    assert_eq!(http_warning(&f), "", "адрес неверен — одна ошибка, предупреждения нет");
}

// ---------- «Проверить подключение» ----------

#[test]
fn the_connection_pre_check_matches_csharp() {
    // адрес, логин, введённый пароль, есть ли сохранённый → тексты до запроса («запрос» — до сервера дошло бы)
    assert_no_mismatches(common::parity_mismatches("settings-form-check", |c| {
        let f = Form { base_url: c[0].clone(), login: c[1].clone(), password: c[2].clone(), ..default_form() };
        match connection_input(&f, c[3] == "да") {
            Ok(()) => "запрос".into(),
            Err(e) => e,
        }
    }));
}

#[test]
fn the_connection_pre_check_texts_and_order() {
    let ok = Form { base_url: "https://hd.example.ru".into(), login: "me".into(), password: "pw".into(), ..default_form() };
    assert_eq!(connection_input(&ok, false), Ok(()), "введённый пароль — достаточно");
    assert_eq!(connection_input(&Form { password: "".into(), ..ok.clone() }, true), Ok(()), "сохранённый — достаточно");
    assert_eq!(connection_input(&Form { password: "".into(), ..ok.clone() }, false), Err("Нужны логин и пароль".into()));
    assert_eq!(
        connection_input(&Form { login: " ".into(), ..ok.clone() }, true),
        Err("Нужны логин и пароль".into()),
        "логин из одних пробелов — пуст"
    );
    assert_eq!(connection_input(&Form { base_url: "".into(), ..ok.clone() }, true), Err("Укажите адрес Интрасервиса".into()));
    assert_eq!(
        connection_input(&Form { base_url: "hd".into(), ..ok.clone() }, true),
        Err("Укажите адрес Интрасервиса".into()),
        "неверный адрес — то же"
    );
    // адрес проверяется первым: нет ни адреса, ни логина
    assert_eq!(
        connection_input(&Form { base_url: "".into(), login: "".into(), password: "".into(), ..ok }, false),
        Err("Укажите адрес Интрасервиса".into())
    );
}

// ---------- запись формы ----------

#[test]
fn apply_writes_the_form_fields_as_csharp_save_does() {
    // C# `Save`: хоткей, адрес, логин — Trim; регулярка — как есть; числа — разобранные; выгрузка, охват, вложения
    assert_no_mismatches(common::parity_mismatches("settings-form-save", |c| {
        let f = Form {
            hotkey: c[0].clone(),
            id_pattern: c[1].clone(),
            base_url: c[2].clone(),
            login: c[3].clone(),
            hide_done_days: c[4].clone(),
            wip_limit: c[5].clone(),
            overdue_days: c[6].clone(),
            auto_sync_minutes: c[7].clone(),
            auto_export_closed: c[8] == "да",
            auto_export_reach: reach(&c[9]),
            knowledge_attachments: scope(&c[10]),
            ..default_form()
        };
        let Ok(s) = apply(&Settings::default(), &f, &no_protect) else { return "ОШИБКА".into() };
        lines(&[
            format!("hotkey={}", s.hotkey),
            format!("pattern={}", s.id_pattern),
            format!("url={}", s.base_url),
            format!("login={}", s.login),
            format!("hide={}", s.hide_done_days),
            format!("wip={}", s.wip_limit),
            format!("overdue={}", s.overdue_days),
            format!("sync={}", s.auto_sync_minutes),
            format!("export={}", if s.auto_export_closed { "да" } else { "нет" }),
            format!("reach={}", s.auto_export_reach),
            format!("attachments={}", s.knowledge_attachments),
        ])
    }));
}

#[test]
fn apply_with_an_empty_password_keeps_the_stored_one() {
    let old = Settings { password_protected: "AQAAANCMnd8=".into(), ..Settings::default() };
    let f = Form { password: "".into(), ..Form::of(&old) };
    let f = Form { wip_limit: "9".into(), ..f };
    let s = apply(&old, &f, &no_protect).unwrap();
    assert_eq!(s.wip_limit, 9, "форма записана");
    assert_eq!(s.password_protected, "AQAAANCMnd8=", "пусто — не менять, и шифровать нечего");
}

#[test]
fn apply_with_a_typed_password_stores_what_protect_returned() {
    let old = Settings { password_protected: "OLD".into(), ..Settings::default() };
    let s = apply(&old, &Form { password: "s3cret".into(), ..Form::of(&old) }, &protect).unwrap();
    assert_eq!(s.password_protected, "protected(s3cret)", "введённый — через protect, открытым текстом в Settings его нет");
    let s = apply(&Settings::default(), &Form { password: "s3cret".into(), ..default_form() }, &protect).unwrap();
    assert_eq!(s.password_protected, "protected(s3cret)", "и когда сохранённого не было");
}

#[test]
fn a_typed_password_is_not_trimmed() {
    // C# `newPassword.Length > 0` — пробелы тоже пароль
    let seen = RefCell::new(Vec::new());
    let spy = |p: &str| {
        seen.borrow_mut().push(p.to_string());
        Ok(format!("p:{p}"))
    };
    let s = apply(&Settings::default(), &Form { password: " pw ".into(), ..default_form() }, &spy).unwrap();
    assert_eq!(*seen.borrow(), [" pw "], "protect получил пароль как набран");
    assert_eq!(s.password_protected, "p: pw ");
}

#[test]
fn a_failed_protect_fails_the_whole_apply_with_its_reason() {
    let calls = Cell::new(0);
    let failing = |_: &str| {
        calls.set(calls.get() + 1);
        Err("не удалось зашифровать: код 5".to_string())
    };
    let old = Settings::default();
    let f = Form { hotkey: "Ctrl+Alt+T".into(), wip_limit: "9".into(), password: "pw".into(), ..default_form() };
    assert_eq!(apply(&old, &f, &failing), Err("не удалось зашифровать: код 5".to_string()));
    assert_eq!(calls.get(), 1, "protect вызван один раз");
    // и без пароля protect не нужен — не вызывается и ошибки не бывает
    assert!(apply(&old, &Form { password: "".into(), ..f }, &failing).is_ok());
    assert_eq!(calls.get(), 1, "пароль не введён — protect не вызывался");
}

#[test]
fn apply_leaves_every_other_field_as_it_was() {
    // поля, которых в окне нет: закрытые статусы, папка базы знаний, память автообновления и автовыгрузки, всё «как прочитано»
    let old = parse_settings(
        r#"{"Hotkey":"Win+Q","IntraserviceBaseUrl":"https://old.example.ru","IntraserviceLogin":"old","IntraservicePasswordProtected":"AQAA",
            "ClosedStatusNames":["Готово","Сделано"],"KnowledgeDir":"D:\\kb","AutoSyncSkipIds":[105,3],"AutoSyncAccount":"https://old.example.ru|old",
            "AutoExportSince":"2026-11-01T10:00:00","AutoExportSeen":[7,8],"AutoExportDir":"D:\\kb","AutoExportMarkReach":"Closed",
            "LastSearch":{"Text":"x"},"ClaudeRelayEnabled":true,"AllowIntraserviceWrite":true,"AllowStatusWrite":true,
            "StatusOnMove":{"Done":{"Id":29,"Name":"Выполнена"}},"SomethingNew":[1,2]}"#,
    )
    .unwrap();
    let f = Form {
        hotkey: "Ctrl+Alt+T".into(),
        id_pattern: r"(\d+)".into(),
        base_url: "https://new.example.ru".into(),
        login: "new".into(),
        hide_done_days: "30".into(),
        wip_limit: "8".into(),
        overdue_days: "4".into(),
        auto_sync_minutes: "15".into(),
        auto_export_closed: true,
        auto_export_reach: ExportReach::All,
        knowledge_attachments: AttachmentScope::None,
        ..Form::of(&old)
    };
    let s = apply(&old, &f, &no_protect).unwrap();
    let expected = Settings {
        hotkey: "Ctrl+Alt+T".into(),
        id_pattern: r"(\d+)".into(),
        base_url: "https://new.example.ru".into(),
        login: "new".into(),
        hide_done_days: 30,
        wip_limit: 8,
        overdue_days: 4,
        auto_sync_minutes: 15,
        auto_export_closed: true,
        auto_export_reach: ExportReach::All,
        knowledge_attachments: AttachmentScope::None,
        ..old.clone()
    };
    assert_eq!(s, expected, "изменены поля формы и только они (пароль, статусы, отметки, kept — как были)");
    assert_eq!(s.kept, old.kept, "то, чего прототип не понимает, не тронуто");
}

#[test]
fn apply_does_not_change_the_settings_it_was_given() {
    let old = Settings::default();
    let f = Form { wip_limit: "9".into(), ..default_form() };
    let s = apply(&old, &f, &no_protect).unwrap();
    assert_eq!(old, Settings::default(), "apply возвращает копию");
    assert_eq!(s.wip_limit, 9);
}

#[test]
fn the_form_of_a_settings_applied_back_changes_nothing_except_what_has_no_row() {
    // открыть окно и сразу «Сохранить»: всё то же; кроме значений без строки в списке — они молча становятся первой строкой
    let old =
        Settings { auto_export_reach: ExportReach::Other(3), knowledge_attachments: AttachmentScope::Other(9), ..Settings::default() };
    let s = apply(&old, &Form::of(&old), &no_protect).unwrap();
    assert_eq!((s.auto_export_reach, s.knowledge_attachments), (ExportReach::Mine, AttachmentScope::Mine));
    let plain = Settings { hotkey: "Ctrl+Shift+Q".into(), base_url: " https://hd/ ".into(), login: " me ".into(), ..Settings::default() };
    let s = apply(&plain, &Form::of(&plain), &no_protect).unwrap();
    assert_eq!((s.hotkey.as_str(), s.base_url.as_str(), s.login.as_str()), ("Ctrl+Shift+Q", "https://hd/", "me"), "Trim при записи");
}

#[test]
fn apply_refuses_a_number_that_is_not_a_number() {
    // у C# `int.Parse` бросает — окно не пустило бы к «Сохранить» раньше. Без паники и без записи полуформы: Err с причиной
    for (field, spoil) in [
        ("hide", Form { hide_done_days: "x".into(), ..default_form() }),
        ("wip", Form { wip_limit: "".into(), ..default_form() }),
        ("overdue", Form { overdue_days: "3.5".into(), ..default_form() }),
        ("sync", Form { auto_sync_minutes: "99999999999".into(), ..default_form() }),
    ] {
        let r = apply(&Settings::default(), &spoil, &protect);
        assert!(matches!(&r, Err(e) if !e.is_empty()), "{field}: {r:?}");
    }
}

// ---------- учётная запись ----------

#[test]
fn account_changed_matches_csharp() {
    assert_no_mismatches(common::parity_mismatches("settings-form-account", |c| {
        let old = Settings { base_url: c[0].clone(), login: c[1].clone(), ..Settings::default() };
        let new = Settings { base_url: c[2].clone(), login: c[3].clone(), ..Settings::default() };
        (if account_changed(&old, &new) { "да" } else { "нет" }).into()
    }));
}

#[test]
fn the_stamp_account_key_matches_csharp_on_the_same_rows() {
    // «учётная запись» в штампе `AutoSyncAccount` и в заходах — `autoexport::account_key`: нижний регистр по одному знаку, как
    // `ToLowerInvariant` (ΑΣ ≠ ας, İ не раскладывается), а не `str::to_lowercase` по всей строке
    assert_no_mismatches(common::parity_mismatches("settings-form-account", |c| {
        let key = |url: &str, login: &str| {
            ticketboard::autoexport::account_key(&Settings { base_url: url.into(), login: login.into(), ..Settings::default() })
        };
        (if key(&c[0], &c[1]) != key(&c[2], &c[3]) { "да" } else { "нет" }).into()
    }));
}

#[test]
fn account_changed_looks_only_at_address_and_login() {
    let a = Settings { base_url: "https://hd.example.ru".into(), login: "me".into(), ..Settings::default() };
    let b = Settings { wip_limit: 9, hotkey: "Win+Q".into(), password_protected: "AAA".into(), auto_sync_minutes: 0, ..a.clone() };
    assert!(!account_changed(&a, &b), "другие поля учётную запись не меняют");
    assert!(!account_changed(&a, &a));
    let c = Settings { login: "you".into(), ..a.clone() };
    assert!(account_changed(&a, &c) && account_changed(&c, &a), "сменился логин — в обе стороны");
}

// ---------- «Молчат, дней» (своё поле: у C# его нет) ----------

const SILENT_RANGE: &str = "Целое число от 1 до 90";

fn silent_form(text: &str) -> Form {
    Form { silent_days: text.into(), ..default_form() }
}

#[test]
fn form_of_shows_the_silence_threshold() {
    assert_eq!(default_form().silent_days, "5", "по умолчанию — пять дней");
    assert_eq!(Form::of(&Settings { silent_days: 14, ..Settings::default() }).silent_days, "14", "сохранённое");
}

#[test]
fn a_silence_threshold_outside_one_to_ninety_is_an_error_of_that_field_alone() {
    for bad in ["0", "91", "-1", "пять", "5.5", "", "  "] {
        let e = check(&silent_form(bad));
        assert_eq!(e.silent_days, SILENT_RANGE, "«{bad}»");
        assert!(e.any(), "«{bad}»: сохранить нельзя");
        assert_eq!(e, Errors { silent_days: SILENT_RANGE.into(), ..Errors::default() }, "«{bad}»: чужих ошибок нет");
    }
}

#[test]
fn a_silence_threshold_from_one_to_ninety_is_written() {
    for (text, days) in [("1", 1), ("90", 90), (" 14 ", 14)] {
        let f = silent_form(text);
        assert_eq!(check(&f), Errors::default(), "«{text}» верно");
        let s = apply(&Settings::default(), &f, &no_protect).unwrap();
        assert_eq!(s.silent_days, days, "«{text}»");
        assert_eq!(s.overdue_days, 3, "«{text}»: соседнее поле не тронуто");
    }
}

#[test]
fn apply_refuses_a_silence_threshold_that_is_not_a_number() {
    let r = apply(&Settings::default(), &silent_form("x"), &no_protect);
    assert!(matches!(&r, Err(e) if !e.is_empty()), "{r:?}");
}

// ---------- «Сообщать о новых версиях» (1.11.0, своё поле) ----------

#[test]
fn form_of_shows_whether_new_versions_are_reported() {
    assert!(default_form().check_updates, "по умолчанию — сообщать");
    assert!(!Form::of(&Settings { check_updates: false, ..Settings::default() }).check_updates, "выключено — выключено");
}

#[test]
fn apply_writes_the_new_versions_switch_both_ways() {
    let f = Form { check_updates: false, ..default_form() };
    let s = apply(&Settings::default(), &f, &no_protect).unwrap();
    assert!(!s.check_updates, "выключили — записано выключенным");
    let off = Settings { check_updates: false, skipped_version: "1.12.0".into(), ..Settings::default() };
    let s = apply(&off, &Form { check_updates: true, ..Form::of(&off) }, &no_protect).unwrap();
    assert!(s.check_updates, "включили — записано включённым");
    assert_eq!(s.skipped_version, "1.12.0", "пропущенную версию форма не трогает");
}

// ---------- 1.23.0: отчёт о работе программы ----------

#[test]
fn the_report_switch_goes_through_the_form_both_ways() {
    for on in [true, false] {
        let old = Settings { diagnostics_report: !on, ..Settings::default() };
        assert_eq!(Form::of(&old).diagnostics_report, !on);
        let s = apply(&old, &Form { diagnostics_report: on, ..Form::of(&old) }, &no_protect).unwrap();
        assert_eq!(s.diagnostics_report, on);
    }
}

// ---------- 1.12.0: «Читать текст на снимках» (карточка O5) ----------

#[test]
fn form_of_shows_the_picture_switch_as_saved() {
    for on in [true, false] {
        let s = Settings { knowledge_image_text: on, ..Settings::default() };
        assert_eq!(Form::of(&s).knowledge_image_text, on, "галочка «Читать текст на скриншотах» — как сохранено ({on})");
    }
    assert!(default_form().knowledge_image_text, "по умолчанию — читать");
}

#[test]
fn apply_writes_the_picture_switch_of_the_form() {
    for on in [true, false] {
        let old = Settings { knowledge_image_text: !on, ..Settings::default() };
        let s = apply(&old, &Form { knowledge_image_text: on, ..Form::of(&old) }, &no_protect).unwrap();
        assert_eq!(s.knowledge_image_text, on, "записано то, что в форме ({on})");
    }
}

// ---------- «Запись в Интрасервис» (1.14.0): поля C# `AllowIntraserviceWrite` и `AllowStatusWrite` ----------

/// Настройки из файла с этими значениями двух выключателей (JSON как есть).
fn switches(reply: &str, offer: &str) -> Settings {
    let text = format!(r#"{{"AllowIntraserviceWrite": {reply}, "AllowStatusWrite": {offer}, "StatusOnMove": {{"Done": {{"Id": 29}}}}}}"#);
    parse_settings(&text).unwrap()
}

/// Два поля, как они уйдут в settings.json.
fn raw_switches(s: &Settings) -> (serde_json::Value, serde_json::Value) {
    let v: serde_json::Value = serde_json::from_str(&settings_json(s)).unwrap();
    (v["AllowIntraserviceWrite"].clone(), v["AllowStatusWrite"].clone())
}

#[test]
fn form_of_shows_both_write_switches_off_by_default() {
    let f = default_form();
    assert_eq!((f.allow_reply, f.allow_status_offer), (false, false), "из коробки в Интрасервис ничего не пишется");
}

#[test]
fn form_of_shows_the_stored_value_of_each_write_switch() {
    // вторая галочка показывает сохранённое, даже когда первая выключена (она тогда серая, но не сброшена)
    for (reply, offer) in [(true, false), (false, true), (true, true), (false, false)] {
        let f = Form::of(&switches(&reply.to_string(), &offer.to_string()));
        assert_eq!((f.allow_reply, f.allow_status_offer), (reply, offer), "в файле {reply} и {offer}");
    }
}

#[test]
fn form_of_shows_an_odd_write_switch_as_off() {
    // включено только настоящее true; рядом — настоящее, чтобы видеть, что читается каждое поле само
    for odd in [r#""true""#, "1", "null", "{}"] {
        let f = Form::of(&switches(odd, "true"));
        assert_eq!((f.allow_reply, f.allow_status_offer), (false, true), "первое поле {odd}");
        let f = Form::of(&switches("true", odd));
        assert_eq!((f.allow_reply, f.allow_status_offer), (true, false), "второе поле {odd}");
    }
}

#[test]
fn apply_writes_the_write_switches_both_ways() {
    for (from, to) in
        [((false, false), (true, false)), ((false, false), (false, true)), ((false, false), (true, true)), ((true, true), (false, false))]
    {
        let s = switches(&from.0.to_string(), &from.1.to_string());
        let f = Form { allow_reply: to.0, allow_status_offer: to.1, ..Form::of(&s) };
        let n = apply(&s, &f, &no_protect).unwrap();
        assert_eq!(raw_switches(&n), (to.0.into(), to.1.into()), "было {from:?}, в форме {to:?}");
        assert_eq!(n.kept.get("StatusOnMove"), s.kept.get("StatusOnMove"), "статусы по колонкам из C# не тронуты");
    }
}

#[test]
fn switching_replies_off_and_on_keeps_the_stored_status_offer() {
    let s = switches("true", "true");
    let off = apply(&s, &Form { allow_reply: false, ..Form::of(&s) }, &no_protect).unwrap();
    assert!(!off.allow_reply(), "ответы выключены");
    assert!(!off.allow_status_offer(), "без ответов статус не предлагается");
    assert_eq!(raw_switches(&off), (false.into(), true.into()), "сама вторая галочка в файле осталась");
    assert!(Form::of(&off).allow_status_offer, "и в форме она отмечена");
    let on = apply(&off, &Form { allow_reply: true, ..Form::of(&off) }, &no_protect).unwrap();
    assert!(on.allow_status_offer(), "включили ответы — предложение статуса вернулось само");
}

/// Против заглушки проходит (она поля не пишет вовсе): держит реализацию, которая пишет обе галочки при каждом «Сохранить».
#[test]
fn saving_other_fields_leaves_odd_write_switches_as_the_file_has_them() {
    for odd in [r#""true""#, "1", "null", r#""false""#, "{}"] {
        let s = switches(odd, odd);
        let n = apply(&s, &Form { wip_limit: "9".into(), ..Form::of(&s) }, &no_protect).unwrap();
        let was: serde_json::Value = serde_json::from_str(odd).unwrap();
        assert_eq!(raw_switches(&n), (was.clone(), was), "правили только лимит: {odd} в обоих полях остаётся как было");
        assert_eq!(n.wip_limit, 9, "сам лимит записан");
    }
}

#[test]
fn ticking_over_an_odd_value_writes_a_real_true() {
    let s = switches(r#""true""#, "1");
    let n = apply(&s, &Form { allow_reply: true, allow_status_offer: true, ..Form::of(&s) }, &no_protect).unwrap();
    assert_eq!(raw_switches(&n), (true.into(), true.into()), "отметили — в файле настоящее true");
    assert!(n.allow_status_offer(), "и обе включены");
}

// ---------- «Фразы для ответа» (1.18.0) ----------

const USUAL_LINES: &str = "Напомнить: Подскажите, пожалуйста, есть ли новости по заявке?\n\
Закрываем?: Ещё нужна какая-то помощь или могу закрывать заявку?\n\
Проверьте: Готово, проверьте, пожалуйста.\n\
Смотрю: Сейчас проверю.\n\
Пришлите: Пришлите, пожалуйста, отчёт с ошибкой или скриншот.\n\
Жду: Спасибо! Жду вашего ответа.";

fn phrase(name: &str, text: &str) -> ticketboard::reply::Phrase {
    ticketboard::reply::Phrase { name: name.into(), text: text.into() }
}

fn answering(phrases: Option<Vec<ticketboard::reply::Phrase>>) -> Settings {
    let mut s = Settings { reply_phrases: phrases, ..Settings::default() };
    s.set_allow_reply(true);
    s
}

/// Форма настроек с этим текстом в поле фраз.
fn typed(s: &Settings, field: &str) -> Form {
    Form { reply_phrases: field.into(), ..Form::of(s) }
}

fn too_many() -> String {
    (1..=13).map(|i| format!("Ф{i}: слова\n")).collect()
}

#[test]
fn the_field_shows_the_phrases_in_use() {
    let shown = |p| Form::of(&answering(p)).reply_phrases.trim_end().replace("\r\n", "\n");
    assert_eq!(shown(None), USUAL_LINES, "свои не заданы — в поле обычные");
    assert_eq!(shown(Some(vec![])), "", "убрали все — поле пустое");
    assert_eq!(shown(Some(vec![phrase("Жду", "Спасибо"), phrase("Ок", "Да")])), "Жду: Спасибо\nОк: Да");
}

#[test]
fn saving_the_field_stores_the_list() {
    let own = vec![phrase("Жду", "Спасибо")];
    let saved = |was, field: &str| {
        let s = answering(was);
        apply(&s, &typed(&s, field), &no_protect).unwrap().reply_phrases
    };
    assert_eq!(saved(None, "Жду: Спасибо"), Some(own.clone()), "набрали свои");
    assert_eq!(saved(Some(own.clone()), "Смотрю: Сейчас"), Some(vec![phrase("Смотрю", "Сейчас")]), "поправили свои");
    assert_eq!(saved(Some(own.clone()), USUAL_LINES), None, "вернули обычные — в файле их нет");
    assert_eq!(
        saved(Some(own.clone()), &format!("\n  {}\n\n", USUAL_LINES.replace('\n', "  \r\n"))),
        None,
        "пробелы и пустые строки — те же обычные"
    );
    assert_eq!(saved(None, ""), Some(vec![]), "стёрли всё — кнопок нет, и это запоминается");
    assert_eq!(saved(None, "  \n \n"), Some(vec![]));
}

/// Сохраняют другое — список из файла остаётся как был, и с тем, чего поле набрать не даёт: длинное название, двоеточие в нём.
#[test]
fn an_untouched_field_keeps_the_list_from_the_file() {
    let odd = vec![phrase("Очень длинное название фразы для кнопки", "Да"), phrase("Акт: сверка", "Нет")];
    for was in [None, Some(vec![]), Some(odd)] {
        let s = answering(was.clone());
        let form = Form { wip_limit: "7".into(), ..Form::of(&s) };
        assert!(!check(&form).any(), "{was:?}");
        assert_eq!(apply(&s, &form, &no_protect).unwrap().reply_phrases, was, "поле не трогали");
    }
}

#[test]
fn more_than_twelve_phrases_stop_the_saving() {
    let s = answering(None);
    let form = typed(&s, &too_many());
    let errors = check(&form);
    assert_eq!(errors.reply_phrases, "Не больше 12 фраз");
    assert!(errors.any(), "с такой ошибкой окно не сохраняют");
    let twelve: String = (1..=12).map(|i| format!("Ф{i}: слова\n")).collect();
    assert_eq!(check(&typed(&s, &twelve)), Errors::default(), "двенадцать — можно");
}

/// Раздела на экране нет — ошибку в нём не увидеть: она не держит окно, а список остаётся прежним.
#[test]
fn a_hidden_field_blocks_nothing_and_writes_no_garbage() {
    let own = vec![phrase("Жду", "Спасибо")];
    let s = answering(Some(own.clone()));
    // проверка сама: на виду такая ошибка есть
    assert!(check(&typed(&s, &too_many())).any(), "с разделом на виду тринадцать фраз не сохранить");
    for (what, form) in [
        ("«Отвечать» сняли", Form { allow_reply: false, ..typed(&s, &too_many()) }),
        ("свой режим", Form { use_intraservice: false, ..typed(&s, &too_many()) }),
    ] {
        assert_eq!(check(&form), Errors::default(), "{what}: невидимое поле не мешает");
        assert_eq!(apply(&s, &form, &no_protect).unwrap().reply_phrases, Some(own.clone()), "{what}: список прежний");
    }
}
