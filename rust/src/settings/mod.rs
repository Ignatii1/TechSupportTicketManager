//! `settings.json` TicketBoard.exe: адрес, логин, зашифрованный пароль, пороги доски, клавиша, шаблон номера. Читается и
//! пишется как у C# (`AppSettings.Load` / `Save`): все 25 полей в его порядке, то, чего прототип не понимает, хранится как
//! прочитано и пишется назад, пароль — тем же base64. Доска «только чтение» читает через `read_settings` и ничего не пишет.

pub mod form;

use crate::board::{Rules, Status};
use crate::reply::{Phrase, title, usual};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// Поля `AppSettings` в порядке объявления (AppSettings.cs:18-114): так их пишет `Save`.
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

/// Свои поля (с 1.1.0), которых у C# нет: пишутся после его полей; C# читает мимо них, а записав файл, теряет — тогда снова
/// «включено» (нет поля = включено), а названия колонок и запомненные поиски пропадают.
const OURS: [&str; 15] = [
    "KnowledgeOpenTickets",
    "KnowledgeGitPush",
    "UseIntraservice",
    "ColumnTitles",
    "SearchPresets",
    "SilentDays",
    "CheckUpdates",
    "SkippedVersion",
    "KnowledgeImageText",
    "MarkingUrl",
    "MarkingLogin",
    "MarkingPasswordProtected",
    "BoardByTurn",
    "ReplyPhrases",
    "DiagnosticsReport",
];

/// Первые 20 полей CS_ORDER и `LastSearch` — их прототип понимает; остальное лежит в `Settings::kept`.
const UNDERSTOOD: usize = 20;

/// Файл есть, но не прочитан (`_unread` у C#): первая запись отложит его в `.unread-…`. В сравнении не участвует: «те же
/// настройки» — те же значения.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unread(bool);

impl PartialEq for Unread {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Unread {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub base_url: String,
    pub login: String,
    /// Пароль, зашифрованный DPAPI, base64 (`IntraservicePasswordProtected`); расшифровывает `dpapi::unprotect`.
    pub password_protected: String,
    pub hide_done_days: i64,
    pub wip_limit: i64,
    pub overdue_days: i64,
    /// Названия закрытых статусов (`ClosedStatusNames`) — для импорта, F5 и «Проверить подключение».
    pub closed_status_names: Vec<String>,
    /// Глобальная клавиша быстрого добавления (`Hotkey`).
    pub hotkey: String,
    /// Номер заявки в ссылке (`IntraserviceIdPattern`, первая группа).
    pub id_pattern: String,
    /// Папка базы знаний (`KnowledgeDir`): пусто — «knowledge» рядом с данными (`knowledge_path`).
    pub knowledge_dir: String,
    /// Вложения в базу знаний (`KnowledgeAttachments`); по умолчанию — моих заявок.
    pub knowledge_attachments: crate::export::AttachmentScope,
    /// Автовыгрузка закрытых (`AutoExportClosed`).
    pub auto_export_closed: bool,
    /// Охват автовыгрузки (`AutoExportReach`).
    pub auto_export_reach: crate::export::closed::ExportReach,
    /// Период автообновления, минут (`AutoSyncMinutes`).
    pub auto_sync_minutes: i32,
    /// Номера, которые автообновление не добавляет (`AutoSyncSkipIds`); None — TicketBoard.exe автообновление не запускал.
    pub auto_sync_skip_ids: Option<Vec<i32>>,
    /// Учётная запись, к которой относится список (`AutoSyncAccount`); None — ещё не запоминали.
    pub auto_sync_account: Option<String>,
    /// Отметка автовыгрузки (`AutoExportSince`); None — не стояла.
    pub auto_export_since: Option<crate::board::Date>,
    /// Номера, разобранные в минуту отметки (`AutoExportSeen`).
    pub auto_export_seen: Option<Vec<i32>>,
    /// Папка выгрузки на момент отметки (`AutoExportDir`).
    pub auto_export_dir: Option<String>,
    /// Охват на момент отметки (`AutoExportMarkReach`); None — Mine, как писала 0.21.
    pub auto_export_mark_reach: Option<crate::export::closed::ExportReach>,
    /// Условия последнего поиска человека (`LastSearch`); None — не запоминали.
    pub last_search: Option<crate::search::SearchFilter>,
    /// Открытые заявки с доски — в базу знаний каждым заходом автовыгрузки (`KnowledgeOpenTickets`, своё); по умолчанию — да.
    pub knowledge_open_tickets: bool,
    /// После захода — git commit и push папки базы, если она в git-репозитории (`KnowledgeGitPush`, своё); по умолчанию — да.
    pub knowledge_git_push: bool,
    /// Работать с Интрасервисом (`UseIntraservice`, своё); выключено — доска сама по себе, без единого запроса. По умолчанию — да.
    pub use_intraservice: bool,
    /// Сколько дней без ответа нам — заявка «молчит» (`SilentDays`, своё).
    pub silent_days: i64,
    /// Спрашивать GitHub о новой версии (`CheckUpdates`, своё); по умолчанию — да.
    pub check_updates: bool,
    /// Класть в базу отчёт программы о себе (`DiagnosticsReport`, своё); по умолчанию — да.
    pub diagnostics_report: bool,
    /// Читать текст на снимках из базы (`KnowledgeImageText`, своё); по умолчанию — да.
    pub knowledge_image_text: bool,
    /// Версия, о которой просили не напоминать (`SkippedVersion`, своё); пусто — такой нет.
    pub skipped_version: String,
    /// Свои названия колонок (`ColumnTitles`, своё); пустая строка — обычное.
    pub column_titles: [String; 4],
    /// Запомненные поиски окна (`SearchPresets`, своё); по умолчанию — ни одного.
    pub search_presets: Vec<crate::conditions::Ready>,
    /// Система маркировки (`MarkingUrl`, `MarkingLogin`, `MarkingPasswordProtected`, своё): пустой адрес — раздела в карточке нет.
    pub marking_url: String,
    pub marking_login: String,
    /// Зашифрован так же, как пароль Интрасервиса.
    pub marking_password_protected: String,
    /// Доска стоит по ходу, а не по колонкам (`BoardByTurn`, своё); по умолчанию — нет.
    pub board_by_turn: bool,
    /// Свои фразы формы «Ответить…» (`ReplyPhrases`, своё); None — обычные.
    pub reply_phrases: Option<Vec<Phrase>>,
    /// Всё, что прототип не понимает, как прочитано: `ClaudeRelayEnabled`, `AllowIntraserviceWrite`,
    /// `AllowStatusWrite`, `StatusOnMove`, незнакомые поля; и null у `ClosedStatusNames`. Не трогать: пишется назад как есть.
    // ponytail: поля открытые, не приватные — `Settings { .., ..Settings::default() }` снаружи крейта иначе не собрать
    pub kept: BTreeMap<String, Value>,
    pub unread: Unread,
}

impl Default for Settings {
    /// Как у `AppSettings`: скрывать «Готово» старше 7 дней, лимит «В работе» 5, просрочка 3 дня.
    fn default() -> Self {
        Settings {
            base_url: String::new(),
            login: String::new(),
            password_protected: String::new(),
            hide_done_days: 7,
            wip_limit: 5,
            overdue_days: 3,
            closed_status_names: ["Выполнена", "Ожидание ответа с автозакрытием", "Закрыта", "Отменена"].map(String::from).to_vec(),
            hotkey: "Ctrl+Alt+Space".into(),
            id_pattern: crate::link::DEFAULT_ID_PATTERN.into(),
            knowledge_dir: String::new(),
            knowledge_attachments: crate::export::AttachmentScope::Mine,
            auto_export_closed: false,
            auto_export_reach: crate::export::closed::ExportReach::Mine,
            auto_sync_minutes: 5,
            auto_sync_skip_ids: None,
            auto_sync_account: None,
            auto_export_since: None,
            auto_export_seen: None,
            auto_export_dir: None,
            auto_export_mark_reach: None,
            last_search: None,
            knowledge_open_tickets: true,
            knowledge_git_push: true,
            use_intraservice: true,
            silent_days: 5,
            check_updates: true,
            diagnostics_report: true,
            skipped_version: String::new(),
            knowledge_image_text: true,
            column_titles: Default::default(),
            search_presets: Vec::new(),
            marking_url: String::new(),
            marking_login: String::new(),
            marking_password_protected: String::new(),
            board_by_turn: false,
            reply_phrases: None,
            kept: BTreeMap::new(),
            unread: Unread::default(),
        }
    }
}

impl Settings {
    /// Фразы формы «Ответить…», какие сейчас есть: свои или обычные.
    pub fn phrases(&self) -> Vec<Phrase> {
        self.reply_phrases.clone().unwrap_or_else(usual)
    }

    /// Отвечать в заявки из программы (`AllowIntraserviceWrite` C#): нет поля или не «да» — нельзя.
    pub fn allow_reply(&self) -> bool {
        self.kept.get("AllowIntraserviceWrite") == Some(&Value::Bool(true))
    }

    /// Предлагать смену статуса, когда карточку переносят рукой (`AllowStatusWrite`).
    pub fn allow_status_offer(&self) -> bool {
        self.allow_reply() && self.stored_status_offer()
    }

    /// Сама `AllowStatusWrite`, и при выключенных ответах: форма показывает записанное.
    pub fn stored_status_offer(&self) -> bool {
        self.kept.get("AllowStatusWrite") == Some(&Value::Bool(true))
    }

    /// Записать `AllowIntraserviceWrite` (то же поле C#).
    pub fn set_allow_reply(&mut self, on: bool) {
        self.kept.insert("AllowIntraserviceWrite".into(), on.into());
    }

    /// Записать `AllowStatusWrite`.
    pub fn set_allow_status_offer(&mut self, on: bool) {
        self.kept.insert("AllowStatusWrite".into(), on.into());
    }

    /// Статусы, назначенные колонкам в C# (`StatusOnMove`), — номер и название, по `Status::index`; None — не заданы совсем, и действует обычное
    /// правило. Заданы, а колонки среди них нет — ей не предлагают ничего.
    pub fn status_on_move(&self) -> Option<[Option<(i32, String)>; 4]> {
        let map = self.kept.get("StatusOnMove")?.as_object()?;
        Some(Status::ALL.map(|column| {
            let named = map.get(serde_json::to_value(column).ok()?.as_str()?)?;
            let id = i32::try_from(named.get("Id")?.as_i64()?).ok()?;
            Some((id, named.get("Name").and_then(Value::as_str).unwrap_or_default().to_string()))
        }))
    }

    pub fn rules(&self) -> Rules {
        Rules { overdue_days: self.overdue_days, hide_done_days: self.hide_done_days, wip_limit: self.wip_limit }
    }

    /// Названия колонок: свои, а где своего нет — обычные.
    pub fn columns(&self) -> crate::board::Columns {
        crate::board::Columns::new(&self.column_titles)
    }

    /// Закрытые по названию — без пустых и пробелов, без учёта регистра (`AppSettings.ClosedNames`).
    pub fn closed_names(&self) -> crate::rules::ClosedNames {
        crate::rules::ClosedNames::new(&self.closed_status_names)
    }

    /// Куда выгружать (`AppSettings.KnowledgePath`): папка из настроек или «knowledge» рядом с данными.
    pub fn knowledge_path(&self, data_dir: &Path) -> std::path::PathBuf {
        match self.knowledge_dir.trim() {
            "" => data_dir.join("knowledge"),
            dir => dir.into(),
        }
    }

    /// Ссылка на заявку по номеру — из адреса Интрасервиса (`AppSettings.TicketUrl`); адреса нет — пусто.
    pub fn ticket_url(&self, id: i32) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        if base.is_empty() { String::new() } else { format!("{base}/Task/View/{id}") }
    }

    /// Есть чем ходить в Интрасервис: адрес http(s), логин и пароль — как `HttpIntraserviceClient.From`.
    pub fn has_api(&self) -> bool {
        let url = self.base_url.trim().to_ascii_lowercase();
        let host = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
        host.is_some_and(|h| !h.trim_matches('/').is_empty()) && !self.login.trim().is_empty() && !self.password_protected.is_empty()
    }

    /// Записать файл целиком (`AppSettings.Save`): не прочитанный при загрузке сначала уходит в `settings.json.unread-…`,
    /// потом временный файл и подмена. Err — причина, без приставки.
    pub fn save(&mut self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join("settings.json");
        if self.unread.0 && path.exists() {
            std::fs::rename(&path, format!("{}.unread-{}", path.display(), stamp())).map_err(|e| e.to_string())?;
        }
        self.unread.0 = false;
        crate::disk::write_atomic(&path, &settings_json(self)).map_err(|e| e.to_string())
    }
}

/// Нижний регистр по одному символу, как .NET `ToLowerInvariant`: `str::to_lowercase` склеивает конечную сигму (ΑΣ → ας) и
/// раскладывает İ, .NET — нет.
pub fn lower_invariant(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut lower = c.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(l), None) => l,
                _ => c,
            }
        })
        .collect()
}

/// Учётная запись (`AppSettings.AccountKey`): адрес без «/» на конце и логин, без учёта регистра. Одна на всех: её значение
/// пишется на диск (список пропусков, отметка выгрузки).
pub fn account_key(s: &Settings) -> String {
    lower_invariant(&format!("{}|{}", s.base_url.trim().trim_end_matches('/'), s.login.trim()))
}

fn stamp() -> String {
    crate::clock::now().format("%Y%m%d-%H%M%S").to_string()
}

/// Значение поля: прочитанное как есть или условия поиска — у `Value` порядок членов не держится, а у C# он свой.
enum Field<'a> {
    Plain(Value),
    Search(&'a crate::search::SearchFilter),
    Presets(&'a [crate::conditions::Ready]),
}

impl Serialize for Field<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Field::Plain(v) => v.serialize(s),
            Field::Search(f) => f.serialize(s),
            Field::Presets(p) => p.serialize(s),
        }
    }
}

/// Объект с полями в заданном порядке: `serde_json::Map` без `preserve_order` их бы пересортировал.
struct Ordered<'a>(Vec<(&'a str, Field<'a>)>);

impl Serialize for Ordered<'_> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().map(|(k, v)| (k, v)))
    }
}

/// Enum без имени C# пишет числом, с именем — именем.
fn enum_value(name: String, other: Option<i32>) -> Value {
    other.map_or(Value::from(name), Value::from)
}

/// Весь текст файла, как `JsonSerializer.Serialize` у C#: 25 полей в его порядке, null пишется, потом незнакомые.
/// Экранирование другое (кириллица как есть) — для JSON это то же значение.
pub fn settings_json(s: &Settings) -> String {
    use crate::export::{AttachmentScope, closed::ExportReach};
    let date = |d: &Option<crate::board::Date>| d.as_ref().map_or(Value::Null, |d| Value::from(crate::board::date::text(d)));
    let ids = |v: &Option<Vec<i32>>| v.as_ref().map_or(Value::Null, |v| Value::from(v.clone()));
    let text = |v: &Option<String>| v.clone().map_or(Value::Null, Value::from);
    let reach = |r: ExportReach| enum_value(r.to_string(), if let ExportReach::Other(n) = r { Some(n) } else { None });
    let kept = |name: &str, default: Value| s.kept.get(name).cloned().unwrap_or(default);
    // null у списка закрытых C# читает и пишет как null; у прототипа это пустой список — пока он пуст, null остаётся
    let closed = if s.closed_status_names.is_empty() && s.kept.get("ClosedStatusNames") == Some(&Value::Null) {
        Value::Null
    } else {
        Value::from(s.closed_status_names.clone())
    };
    let scope = enum_value(
        s.knowledge_attachments.to_string(),
        if let AttachmentScope::Other(n) = s.knowledge_attachments { Some(n) } else { None },
    );
    let known = [
        Value::from(s.hotkey.clone()),
        Value::from(s.id_pattern.clone()),
        Value::from(s.base_url.clone()),
        Value::from(s.login.clone()),
        Value::from(s.password_protected.clone()),
        Value::from(s.hide_done_days),
        Value::from(s.wip_limit),
        Value::from(s.overdue_days),
        closed,
        Value::from(s.auto_sync_minutes),
        ids(&s.auto_sync_skip_ids),
        text(&s.auto_sync_account),
        Value::from(s.auto_export_closed),
        reach(s.auto_export_reach),
        date(&s.auto_export_since),
        ids(&s.auto_export_seen),
        text(&s.auto_export_dir),
        s.auto_export_mark_reach.map_or(Value::Null, reach),
        scope,
        Value::from(s.knowledge_dir.clone()),
        Value::Null, // `LastSearch`: ниже, из `last_search`
        kept("ClaudeRelayEnabled", Value::Bool(false)),
        kept("AllowIntraserviceWrite", Value::Bool(false)),
        kept("AllowStatusWrite", Value::Bool(false)),
        kept("StatusOnMove", Value::Null),
    ];
    let mut fields: Vec<(&str, Field)> = CS_ORDER
        .into_iter()
        .zip(known)
        .map(|(k, v)| (k, if let ("LastSearch", Some(f)) = (k, &s.last_search) { Field::Search(f) } else { Field::Plain(v) }))
        .collect();
    fields.push((OURS[0], Field::Plain(Value::from(s.knowledge_open_tickets))));
    fields.push((OURS[1], Field::Plain(Value::from(s.knowledge_git_push))));
    fields.push((OURS[2], Field::Plain(Value::from(s.use_intraservice))));
    if s.column_titles.iter().any(|name| !name.is_empty()) {
        fields.push((OURS[3], Field::Plain(Value::from(s.column_titles.to_vec()))));
    }
    if !s.search_presets.is_empty() {
        fields.push((OURS[4], Field::Presets(&s.search_presets)));
    }
    fields.push((OURS[5], Field::Plain(Value::from(s.silent_days))));
    fields.push((OURS[6], Field::Plain(Value::from(s.check_updates))));
    fields.push((OURS[8], Field::Plain(Value::from(s.knowledge_image_text))));
    fields.push((OURS[14], Field::Plain(Value::from(s.diagnostics_report))));
    if !s.skipped_version.is_empty() {
        fields.push((OURS[7], Field::Plain(Value::from(s.skipped_version.clone()))));
    }
    for (name, value) in OURS[9..].iter().zip([&s.marking_url, &s.marking_login, &s.marking_password_protected]) {
        if !value.is_empty() {
            fields.push((name, Field::Plain(Value::from(value.clone()))));
        }
    }
    if s.board_by_turn {
        fields.push((OURS[12], Field::Plain(Value::from(true))));
    }
    // обычные не пишутся: поправят их в новой версии — дойдут и до этой папки
    if let Some(list) = s.reply_phrases.as_ref().filter(|list| **list != usual()) {
        let list: Vec<Value> = list.iter().map(|p| serde_json::json!({"Name": p.name, "Text": p.text})).collect();
        fields.push((OURS[13], Field::Plain(Value::from(list))));
    }
    fields.extend(
        s.kept
            .iter()
            .filter(|(k, _)| !CS_ORDER.contains(&k.as_str()) && !OURS.contains(&k.as_str()))
            .map(|(k, v)| (k.as_str(), Field::Plain(v.clone()))),
    );
    serde_json::to_string_pretty(&Ordered(fields)).expect("Value сериализуется")
}

fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Enum настройки (`JsonStringEnumConverter`): имя, имена через запятую или число; null, дробь, bool и незнакомое имя —
/// ошибка, файл не читается.
fn flags<'de, D: Deserializer<'de>, T>(d: D, field: &str, parse: fn(&str) -> Option<T>, from_number: fn(i32) -> T) -> Result<T, D::Error> {
    use serde::de::Error;
    // по тексту значения, а не по разобранному числу: «-0» .NET читает как 0, а «-0.0» и «1e0» — нет, serde же видит в
    // обоих дробное
    let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
    let text = raw.get();
    let value = if text.starts_with('"') {
        serde_json::from_str::<String>(text).ok().and_then(|s| parse(&s))
    } else if text.strip_prefix('-').unwrap_or(text).bytes().all(|b| b.is_ascii_digit()) {
        text.parse::<i32>().ok().map(from_number)
    } else {
        None
    };
    value.ok_or_else(|| D::Error::custom(format!("{field}: {text} не годится")))
}

/// `AutoExportMarkReach`: null — None, иначе как `AutoExportReach`.
fn mark_reach<'de, D: Deserializer<'de>>(d: D) -> Result<Option<crate::export::closed::ExportReach>, D::Error> {
    use crate::export::closed::ExportReach;
    use serde::de::Error;
    let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
    if raw.get() == "null" {
        return Ok(None);
    }
    let mut again = serde_json::Deserializer::from_str(raw.get());
    flags(&mut again, "AutoExportMarkReach", ExportReach::parse, ExportReach::from_number).map(Some).map_err(D::Error::custom)
}

fn scope<'de, D: Deserializer<'de>>(d: D) -> Result<crate::export::AttachmentScope, D::Error> {
    use crate::export::AttachmentScope;
    flags(d, "KnowledgeAttachments", AttachmentScope::parse, AttachmentScope::from_number)
}

/// `AutoExportReach` — так же, как `KnowledgeAttachments` (числа без имени тоже читаются).
fn reach<'de, D: Deserializer<'de>>(d: D) -> Result<crate::export::closed::ExportReach, D::Error> {
    use crate::export::closed::ExportReach;
    flags(d, "AutoExportReach", ExportReach::parse, ExportReach::from_number)
}

/// Поля файла под их именами в `settings.json`; остальные прототипу не нужны. null в
/// списке закрытых — «ни одного», как у C#; нет поля — по умолчанию.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct File {
    #[serde(deserialize_with = "nullable")]
    intraservice_base_url: String,
    #[serde(deserialize_with = "nullable")]
    intraservice_login: String,
    #[serde(deserialize_with = "nullable")]
    intraservice_password_protected: String,
    hide_done_older_than_days: i64,
    wip_limit: i64,
    overdue_days: i64,
    #[serde(deserialize_with = "nullable")]
    closed_status_names: Vec<String>,
    /// null и нет поля — по умолчанию (у C# null дал бы сбой, у прототипа — то, что работает)
    hotkey: Option<String>,
    intraservice_id_pattern: Option<String>,
    #[serde(deserialize_with = "nullable")]
    knowledge_dir: String,
    #[serde(deserialize_with = "scope")]
    knowledge_attachments: crate::export::AttachmentScope,
    auto_export_closed: bool,
    #[serde(deserialize_with = "reach")]
    auto_export_reach: crate::export::closed::ExportReach,
    auto_sync_minutes: i32,
    /// null и нет поля — автообновление не запускалось; пустой список — список
    auto_sync_skip_ids: Option<Vec<i32>>,
    auto_sync_account: Option<String>,
    #[serde(deserialize_with = "crate::board::date::option::deserialize")]
    auto_export_since: Option<crate::board::Date>,
    auto_export_seen: Option<Vec<i32>>,
    auto_export_dir: Option<String>,
    #[serde(deserialize_with = "mark_reach")]
    auto_export_mark_reach: Option<crate::export::closed::ExportReach>,
    #[serde(deserialize_with = "crate::search::last_search")]
    last_search: Option<crate::search::SearchFilter>,
    /// Свои поля: не bool (null, текст) — как нет поля, включено; файл из-за них не «испорчен» — C# их и не читает
    knowledge_open_tickets: Option<Value>,
    knowledge_git_push: Option<Value>,
    use_intraservice: Option<Value>,
    silent_days: Option<Value>,
    check_updates: Option<Value>,
    diagnostics_report: Option<Value>,
    skipped_version: Option<Value>,
    knowledge_image_text: Option<Value>,
    /// Своё же: не массив — своих названий нет, короче — остальные обычные, не строка — обычное
    column_titles: Option<Value>,
    /// Своё же: не массив — поисков нет, негодный элемент пропускается
    search_presets: Option<Value>,
    /// Своё же: не строка — поля нет
    marking_url: Option<Value>,
    marking_login: Option<Value>,
    marking_password_protected: Option<Value>,
    /// Своё же: не bool — доска по колонкам
    board_by_turn: Option<Value>,
    /// Своё же: не список — обычные фразы
    reply_phrases: Option<Value>,
}

impl Default for File {
    fn default() -> Self {
        let d = Settings::default();
        File {
            intraservice_base_url: d.base_url,
            intraservice_login: d.login,
            intraservice_password_protected: d.password_protected,
            hide_done_older_than_days: d.hide_done_days,
            wip_limit: d.wip_limit,
            overdue_days: d.overdue_days,
            closed_status_names: d.closed_status_names,
            hotkey: None,
            intraservice_id_pattern: None,
            knowledge_dir: String::new(),
            knowledge_attachments: d.knowledge_attachments,
            auto_export_closed: d.auto_export_closed,
            auto_export_reach: d.auto_export_reach,
            auto_sync_minutes: d.auto_sync_minutes,
            auto_sync_skip_ids: None,
            auto_sync_account: None,
            auto_export_since: None,
            auto_export_seen: None,
            auto_export_dir: None,
            auto_export_mark_reach: None,
            last_search: None,
            knowledge_open_tickets: None,
            knowledge_git_push: None,
            use_intraservice: None,
            silent_days: None,
            check_updates: None,
            diagnostics_report: None,
            skipped_version: None,
            knowledge_image_text: None,
            column_titles: None,
            search_presets: None,
            marking_url: None,
            marking_login: None,
            marking_password_protected: None,
            board_by_turn: None,
            reply_phrases: None,
        }
    }
}

/// Комментарии (`//`, `/* */`) и висячие запятые — долой, как их пропускает `AppSettings` (`ReadCommentHandling.Skip`,
/// `AllowTrailingCommas`): файл правят руками. Внутри строк — ничего не трогается. Один проход: запятая вне строки
/// запоминается, и если следующим значимым знаком будет «}» или «]», её убирают.
pub fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let (mut in_string, mut comma) = (false, None::<usize>);
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('/')) => {
                // до конца строки; сам перенос остаётся
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut star = false;
                for n in chars.by_ref() {
                    if star && n == '/' {
                        break;
                    }
                    star = n == '*';
                }
            }
            _ => {
                if !c.is_whitespace() {
                    if let (Some(at), '}' | ']') = (comma, c) {
                        out.remove(at);
                    }
                    comma = (c == ',').then_some(out.len());
                }
                in_string = c == '"';
                out.push(c);
            }
        }
    }
    out
}

/// Строка своего поля; не строка — пусто.
fn words(value: Option<Value>) -> String {
    value.as_ref().and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Свои фразы из файла: без слов — пропущена, без названия — оно из начала слов.
fn read_phrases(list: &[Value]) -> Vec<Phrase> {
    let words = |p: &Value, field: &str| p.get(field).and_then(Value::as_str).filter(|w| !w.trim().is_empty()).map(str::to_string);
    list.iter()
        .filter_map(|p| {
            let text = words(p, "Text")?;
            Some(Phrase { name: words(p, "Name").unwrap_or_else(|| title(&text)), text })
        })
        .collect()
}

pub fn parse_settings(text: &str) -> Result<Settings, String> {
    // `null` — настройки по умолчанию, как `Deserialize(...) ?? new()` у C#: не испорчен, не откладывается
    if strip_jsonc(text).trim() == "null" {
        return Ok(Settings::default());
    }
    // сначала поля как они есть (повтор ключа — побеждает последний, как у System.Text.Json), потом из них — известные
    let fields: BTreeMap<String, Box<serde_json::value::RawValue>> = serde_json::from_str(&strip_jsonc(text)).map_err(|e| e.to_string())?;
    let f: File = serde_json::from_str(&serde_json::to_string(&fields).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut kept: BTreeMap<String, Value> = fields
        .iter()
        .filter(|(k, _)| !CS_ORDER[..UNDERSTOOD].contains(&k.as_str()) && *k != "LastSearch" && !OURS.contains(&k.as_str()))
        .filter_map(|(k, v)| Some((k.clone(), serde_json::from_str(v.get()).ok()?)))
        .collect();
    if fields.get("ClosedStatusNames").is_some_and(|v| v.get() == "null") {
        kept.insert("ClosedStatusNames".into(), Value::Null);
    }
    Ok(Settings {
        base_url: f.intraservice_base_url,
        login: f.intraservice_login,
        password_protected: f.intraservice_password_protected,
        hide_done_days: f.hide_done_older_than_days,
        wip_limit: f.wip_limit,
        overdue_days: f.overdue_days,
        closed_status_names: f.closed_status_names,
        hotkey: f.hotkey.unwrap_or_else(|| Settings::default().hotkey),
        id_pattern: f.intraservice_id_pattern.unwrap_or_else(|| Settings::default().id_pattern),
        knowledge_dir: f.knowledge_dir,
        knowledge_attachments: f.knowledge_attachments,
        auto_export_closed: f.auto_export_closed,
        auto_export_reach: f.auto_export_reach,
        auto_sync_minutes: f.auto_sync_minutes,
        auto_sync_skip_ids: f.auto_sync_skip_ids,
        auto_sync_account: f.auto_sync_account,
        auto_export_since: f.auto_export_since,
        auto_export_seen: f.auto_export_seen,
        auto_export_dir: f.auto_export_dir,
        auto_export_mark_reach: f.auto_export_mark_reach,
        last_search: f.last_search,
        knowledge_open_tickets: f.knowledge_open_tickets.as_ref().and_then(Value::as_bool).unwrap_or(true),
        knowledge_git_push: f.knowledge_git_push.as_ref().and_then(Value::as_bool).unwrap_or(true),
        use_intraservice: f.use_intraservice.as_ref().and_then(Value::as_bool).unwrap_or(true),
        silent_days: f.silent_days.as_ref().and_then(Value::as_i64).filter(|days| *days > 0).unwrap_or(Settings::default().silent_days),
        check_updates: f.check_updates.as_ref().and_then(Value::as_bool).unwrap_or(true),
        diagnostics_report: f.diagnostics_report.as_ref().and_then(Value::as_bool).unwrap_or(true),
        knowledge_image_text: f.knowledge_image_text.as_ref().and_then(Value::as_bool).unwrap_or(true),
        skipped_version: words(f.skipped_version),
        column_titles: std::array::from_fn(|i| f.column_titles.as_ref().and_then(|v| v.get(i)?.as_str()).unwrap_or_default().to_string()),
        search_presets: match f.search_presets {
            Some(Value::Array(list)) => list.into_iter().filter_map(|p| serde_json::from_value(p).ok()).collect(),
            _ => Vec::new(),
        },
        marking_url: words(f.marking_url),
        marking_login: words(f.marking_login),
        marking_password_protected: words(f.marking_password_protected),
        board_by_turn: f.board_by_turn.as_ref().and_then(Value::as_bool).unwrap_or(false),
        reply_phrases: f.reply_phrases.as_ref().and_then(Value::as_array).map(|list| read_phrases(list)).filter(|list| *list != usual()),
        kept,
        unread: Unread::default(),
    })
}

/// Читает файл: три попытки через `pause` (антивирус или синхронизация держат его в момент запуска), кодировка и метка — как
/// у `File.ReadAllText` (UTF-8, UTF-16, UTF-32 по метке). «Нет доступа» не повторяется: у C# это не `IOException`.
fn read_text(path: &Path, read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>, pause: Duration) -> std::io::Result<String> {
    let mut attempt = 1;
    loop {
        match read(path) {
            Ok(bytes) => return Ok(crate::intraservice::charset::decode(&bytes, None)),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied || attempt >= 3 => return Err(e),
            Err(_) => std::thread::sleep(pause),
        }
        attempt += 1;
    }
}

/// Настройки записывающей доски (`AppSettings.Load`): нет файла — по умолчанию и файл с ними; испорчен — в сторону
/// (`.corrupt-…`), по умолчанию и файл с ними; не прочитан — по умолчанию и пометка «не затирать», первая запись отложит
/// старый файл. Второе — почему так, пусто — всё в порядке.
pub fn load_settings(dir: &Path) -> (Settings, String) {
    load_settings_with(dir, &|p| std::fs::read(p), Duration::from_millis(200))
}

/// `load_settings` с заменяемым чтением и паузой (шов проверок, как `Store::load_with`).
pub fn load_settings_with(dir: &Path, read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>, pause: Duration) -> (Settings, String) {
    load(dir, true, read, pause)
}

/// То же чтение для доски «только чтение»: ничего не пишет и не откладывает.
pub fn read_settings(dir: &Path) -> (Settings, String) {
    load(dir, false, &|p| std::fs::read(p), Duration::from_millis(200))
}

fn load(dir: &Path, may_write: bool, read: &dyn Fn(&Path) -> std::io::Result<Vec<u8>>, pause: Duration) -> (Settings, String) {
    let path = dir.join("settings.json");
    let defaults = |problem: String| {
        let mut s = Settings::default();
        if may_write {
            // файла нет или он сломан — о том и `problem`; настройки запишутся с первой правкой
            let _ = s.save(dir);
        }
        (s, problem)
    };
    let unread = |problem: String| (Settings { unread: Unread(true), ..Settings::default() }, problem);
    if !path.exists() {
        return defaults(String::new());
    }
    // в тексте проблемы суть — первой: уведомление режется с конца
    let text = match read_text(&path, read, pause) {
        Ok(text) => text,
        Err(e) => {
            return unread(format!(
                "settings.json не прочитан — перезапустите приложение; пока настройки по умолчанию, файл не затирается. {e}"
            ));
        }
    };
    let e = match parse_settings(&text) {
        Ok(s) => return (s, String::new()),
        Err(e) => e,
    };
    if !may_write {
        return unread(format!("settings.json испорчен — пока настройки по умолчанию, файл не затирается. {e}"));
    }
    // битый — в сторону, как tickets.json: настройки по умолчанию иначе затёрли бы адрес, логин и пароль
    let aside = format!("settings.json.corrupt-{}", stamp());
    match std::fs::rename(&path, dir.join(&aside)) {
        Ok(()) => defaults(format!("settings.json испорчен — настройки сброшены, старый файл: {aside}. {e}")),
        Err(_) => unread(format!("settings.json испорчен — пока настройки по умолчанию, файл не затирается. {e}")),
    }
}
