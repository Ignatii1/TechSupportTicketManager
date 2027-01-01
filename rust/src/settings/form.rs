//! Правила формы настроек — как `SettingsViewModel` у C#: значения из `Settings`, ошибки под полями, предупреждение про
//! http, проверка перед «Проверить подключение», запись формы в копию `Settings` и «сменилась ли учётная запись». Окна
//! здесь нет: оно только показывает `Errors` и зовёт `apply`.

use super::{Settings, account_key};
use crate::export::AttachmentScope;
use crate::export::closed::ExportReach;
use crate::reply::{lines, phrases, usual};

const BAD_URL: &str = "Нужен полный адрес: https://helpdesk.company.ru";
const NO_GROUP: &str = r"Нужна группа 1 с номером, например (\d{4,8})";

/// Поля окна как текст в них. Числа — текстом, как набраны; пароль — что набрано (пусто — не менять сохранённый).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub hotkey: String,
    pub id_pattern: String,
    pub hide_done_days: String,
    pub wip_limit: String,
    pub overdue_days: String,
    pub silent_days: String,
    pub base_url: String,
    pub login: String,
    pub password: String,
    pub auto_sync_minutes: String,
    pub auto_export_closed: bool,
    pub auto_export_reach: ExportReach,
    pub knowledge_attachments: AttachmentScope,
    pub knowledge_open_tickets: bool,
    pub knowledge_git_push: bool,
    pub knowledge_image_text: bool,
    pub use_intraservice: bool,
    pub check_updates: bool,
    pub diagnostics_report: bool,
    pub column_titles: [String; 4],
    /// «Отвечать в заявки из программы».
    pub allow_reply: bool,
    /// «Предлагать смену статуса…» — сохранённое, даже когда первая выключена.
    pub allow_status_offer: bool,
    /// «Маркировка»: адрес запроса, логин и набранный пароль (пусто — не менять сохранённый).
    pub marking_url: String,
    pub marking_login: String,
    pub marking_password: String,
    /// «Фразы для ответа», как набраны: «Название: текст» на строке.
    pub reply_phrases: String,
}

impl Form {
    /// Как окно заполняет поля из настроек. Значение без строки в списке (`Other`) окно показывает первой строкой.
    pub fn of(s: &Settings) -> Form {
        Form {
            hotkey: s.hotkey.clone(),
            id_pattern: s.id_pattern.clone(),
            hide_done_days: s.hide_done_days.to_string(),
            wip_limit: s.wip_limit.to_string(),
            overdue_days: s.overdue_days.to_string(),
            silent_days: s.silent_days.to_string(),
            base_url: s.base_url.clone(),
            login: s.login.clone(),
            password: String::new(),
            auto_sync_minutes: s.auto_sync_minutes.to_string(),
            auto_export_closed: s.auto_export_closed,
            auto_export_reach: match s.auto_export_reach {
                ExportReach::Other(_) => ExportReach::Mine,
                r => r,
            },
            knowledge_attachments: match s.knowledge_attachments {
                AttachmentScope::Other(_) => AttachmentScope::Mine,
                a => a,
            },
            knowledge_open_tickets: s.knowledge_open_tickets,
            knowledge_git_push: s.knowledge_git_push,
            knowledge_image_text: s.knowledge_image_text,
            use_intraservice: s.use_intraservice,
            check_updates: s.check_updates,
            diagnostics_report: s.diagnostics_report,
            column_titles: s.column_titles.clone(),
            allow_reply: s.allow_reply(),
            allow_status_offer: s.stored_status_offer(),
            marking_url: s.marking_url.clone(),
            marking_login: s.marking_login.clone(),
            marking_password: String::new(),
            reply_phrases: lines(&s.phrases()),
        }
    }
}

/// Ошибки под полями; пустая строка — поле верно.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Errors {
    pub hotkey: String,
    pub id_pattern: String,
    pub hide_done_days: String,
    pub wip_limit: String,
    pub overdue_days: String,
    pub silent_days: String,
    pub base_url: String,
    pub auto_sync_minutes: String,
    pub marking_url: String,
    pub reply_phrases: String,
}

impl Errors {
    pub fn any(&self) -> bool {
        [
            &self.hotkey,
            &self.id_pattern,
            &self.hide_done_days,
            &self.wip_limit,
            &self.overdue_days,
            &self.silent_days,
            &self.base_url,
            &self.auto_sync_minutes,
            &self.marking_url,
            &self.reply_phrases,
        ]
        .iter()
        .any(|e| !e.is_empty())
    }
}

/// `int.TryParse(text.Trim())` у .NET: знак, ASCII-цифры, int32; хвостовые нули-символы он тоже съедает.
fn parse_int(text: &str) -> Option<i32> {
    text.trim().trim_end_matches('\0').parse().ok()
}

fn range_error(text: &str, min: i32, max: i32) -> String {
    match parse_int(text) {
        Some(n) if (min..=max).contains(&n) => String::new(),
        _ => format!("Целое число от {min} до {max}"),
    }
}

fn pattern_error(pattern: &str) -> String {
    match regex_lite::Regex::new(pattern) {
        // у .NET группа 1 — любая захватывающая, в том числе именованная; в regex-lite `captures_len` считает и целое совпадение
        Ok(re) if re.captures_len() > 1 => String::new(),
        Ok(_) => NO_GROUP.into(),
        // ponytail: текст .NET не воспроизвести, у regex-lite свой; ceiling — окно показывает его сообщение
        Err(e) => format!("Не понял регулярку: {e}"),
    }
}

/// Порт `HttpIntraserviceClient.IsValidUrl` (`Uri.TryCreate` absolute + http/https) для того, что люди вписывают.
// ponytail: не весь RFC 3986 — схема, `//` (или `\\`), хозяин из букв, цифр, `-`, `_`, `.` и не-ASCII, порт ≤ 65535; путь и
// запрос не разбираются; таблица settings-form-url сверена с .NET. Ceiling — экзотика вроде IPv6 с зоной.
fn is_valid_url(url: &str) -> bool {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once(':') else { return false };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let Some(rest) = rest.strip_prefix(['/', '\\']).and_then(|r| r.strip_prefix(['/', '\\'])) else { return false };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host_port = authority.split_once('@').map_or(authority, |(_, h)| h);
    let port_ok = |p: &str| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().map_or(p.is_empty(), |n| n <= 65535);
    if let Some(v6) = host_port.strip_prefix('[') {
        // ponytail: .NET принимает и мусор после «]» без порта — как он
        let Some((inside, tail)) = v6.split_once(']') else { return false };
        let inside_ok = !inside.is_empty() && inside.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
        return inside_ok && tail.strip_prefix(':').is_none_or(port_ok);
    }
    let (host, port) = host_port.rsplit_once(':').unwrap_or((host_port, ""));
    let host = host.strip_suffix('.').unwrap_or(host);
    let char_ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') || (!c.is_ascii() && !c.is_control());
    !host.is_empty() && host.split('.').all(|l| !l.is_empty()) && host.chars().all(char_ok) && port_ok(port)
}

/// Ошибки по полям — те же семь проверок и тексты, что у окна C#, и свои — «Молчат» и адрес «Маркировки».
pub fn check(form: &Form) -> Errors {
    let url = form.base_url.trim();
    Errors {
        hotkey: if crate::hotkey::parse(&form.hotkey).is_some() {
            String::new()
        } else {
            "Не понял хоткей. Пример: Ctrl+Alt+Space, Ctrl+Alt+T".into()
        },
        id_pattern: pattern_error(&form.id_pattern),
        hide_done_days: range_error(&form.hide_done_days, 0, 365),
        wip_limit: range_error(&form.wip_limit, 1, 50),
        overdue_days: range_error(&form.overdue_days, 1, 90),
        silent_days: range_error(&form.silent_days, 1, 90),
        base_url: if url.is_empty() || is_valid_url(url) { String::new() } else { BAD_URL.into() },
        auto_sync_minutes: range_error(&form.auto_sync_minutes, 0, 120),
        // раздел спрятан — ошибки в нём не увидеть; `apply` его тогда и не пишет
        marking_url: match form.marking_url.trim() {
            url if !form.use_intraservice || url.is_empty() || is_valid_url(url) => String::new(),
            _ => "Нужен полный адрес запроса: http://…".into(),
        },
        reply_phrases: if shows_phrases(form) { phrases(&form.reply_phrases).err().unwrap_or_default() } else { String::new() },
    }
}

/// Поле фраз на экране: раздел «Запись в Интрасервис» есть, и отвечать разрешено.
fn shows_phrases(form: &Form) -> bool {
    form.use_intraservice && form.allow_reply
}

/// Предупреждение под адресом (не ошибка, сохранить можно); пусто — нет.
pub fn http_warning(form: &Form) -> String {
    plain_http(&form.base_url)
}

/// То же под адресом «Маркировки».
pub fn marking_http_warning(form: &Form) -> String {
    plain_http(&form.marking_url)
}

fn plain_http(url: &str) -> String {
    let url = url.trim();
    let http = url.as_bytes().get(..7).is_some_and(|b| b.eq_ignore_ascii_case(b"http://"));
    if http && is_valid_url(url) {
        "По http пароль уходит открытым текстом — лучше https".into()
    } else {
        String::new()
    }
}

/// Что скажет «Проверить подключение» до запроса.
pub fn connection_input(form: &Form, stored_password_set: bool) -> Result<(), String> {
    if !is_valid_url(&form.base_url) {
        return Err("Укажите адрес Интрасервиса".into());
    }
    if form.login.trim().is_empty() || (form.password.is_empty() && !stored_password_set) {
        return Err("Нужны логин и пароль".into());
    }
    Ok(())
}

/// Что скажет «Проверить» у «Маркировки» до запроса.
pub fn marking_input(form: &Form, saved: &Settings) -> Result<(), String> {
    if !is_valid_url(&form.marking_url) {
        return Err("Укажите полный адрес запроса".into());
    }
    if form.marking_login.trim().is_empty() || (form.marking_password.is_empty() && saved.marking_password_protected.is_empty()) {
        return Err("Нужны логин и пароль".into());
    }
    Some(marking_password_error(form, saved)).filter(|e| !e.is_empty()).map_or(Ok(()), Err)
}

/// Сохранённый пароль уходит только туда, для чего его набирали: другой сервер (порт, протокол) — набрать ещё раз.
pub fn marking_password_error(form: &Form, saved: &Settings) -> String {
    let server = |url: &str| {
        let url = url.trim().to_lowercase();
        let end = url.match_indices(['/', '?', '#']).map(|(i, _)| i).nth(2).unwrap_or(url.len());
        url[..end].to_string()
    };
    let moved = !form.marking_url.trim().is_empty() && server(&form.marking_url) != server(&saved.marking_url);
    if form.use_intraservice && moved && form.marking_password.is_empty() && !saved.marking_password_protected.is_empty() {
        "Адрес другой — введите пароль ещё раз".into()
    } else {
        String::new()
    }
}

/// Поля «Маркировки» — из формы. Адрес стёрли — и пароль забыт: иначе через пустой адрес он ушёл бы на другой сервер.
pub fn put_marking(s: &mut Settings, form: &Form, protect: &dyn Fn(&str) -> Result<String, String>) -> Result<(), String> {
    s.marking_url = form.marking_url.trim().into();
    s.marking_login = form.marking_login.trim().into();
    if !form.marking_password.is_empty() {
        s.marking_password_protected = protect(&form.marking_password)?;
    } else if s.marking_url.is_empty() {
        s.marking_password_protected.clear();
    }
    Ok(())
}

fn number(name: &str, text: &str) -> Result<i32, String> {
    parse_int(text).ok_or_else(|| format!("{name}: «{}» — не целое число", text.trim()))
}

/// Копия `s` с полями формы, как пишет `Save` у C#: хоткей, адрес и логин — без пробелов по краям, регулярка как есть.
/// Пароль: пусто — прежний, набран — через `protect` (его отказ — отказ всей записи).
pub fn apply(s: &Settings, form: &Form, protect: &dyn Fn(&str) -> Result<String, String>) -> Result<Settings, String> {
    let mut n = s.clone();
    n.hide_done_days = number("Скрыть «Готово» старше", &form.hide_done_days)?.into();
    n.wip_limit = number("Лимит «В работе»", &form.wip_limit)?.into();
    n.overdue_days = number("Просрочена через", &form.overdue_days)?.into();
    n.silent_days = number("Молчат", &form.silent_days)?.into();
    n.auto_sync_minutes = number("Автообновление", &form.auto_sync_minutes)?;
    n.hotkey = form.hotkey.trim().into();
    n.id_pattern = form.id_pattern.clone();
    n.base_url = form.base_url.trim().into();
    n.login = form.login.trim().into();
    n.auto_export_closed = form.auto_export_closed;
    n.auto_export_reach = form.auto_export_reach;
    n.knowledge_attachments = form.knowledge_attachments;
    n.knowledge_open_tickets = form.knowledge_open_tickets;
    n.knowledge_git_push = form.knowledge_git_push;
    n.knowledge_image_text = form.knowledge_image_text;
    n.use_intraservice = form.use_intraservice;
    n.check_updates = form.check_updates;
    n.diagnostics_report = form.diagnostics_report;
    n.column_titles = form.column_titles.each_ref().map(|name| name.trim().to_string());
    // пишется только переключённая: чужое значение в файле («"true"», null) переживает сохранение другого
    if form.allow_reply != s.allow_reply() {
        n.set_allow_reply(form.allow_reply);
    }
    if form.allow_status_offer != s.stored_status_offer() {
        n.set_allow_status_offer(form.allow_status_offer);
    }
    if !form.password.is_empty() {
        n.password_protected = protect(&form.password)?;
    }
    if form.use_intraservice {
        put_marking(&mut n, form, protect)?;
    }
    // нетронутое поле список не переписывает: в файле он бывает таким, какого из поля не набрать
    if shows_phrases(form) && form.reply_phrases != lines(&s.phrases()) {
        n.reply_phrases = Some(phrases(&form.reply_phrases)?).filter(|list| *list != usual());
    }
    Ok(n)
}

/// Сменилась ли учётная запись: всё, что автообновление помнило о «моих» заявках, относится к прежней.
pub fn account_changed(old: &Settings, new: &Settings) -> bool {
    account_key(old) != account_key(new)
}
