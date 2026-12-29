//! Запись в Интрасервис (1.14.0): одно изменение заявки — один `PUT`. Не повторяется никогда: повтор чтения безвреден, повтор записи — второй
//! такой же комментарий.

use super::html::{decode_entities, page_text};
use super::{Client, Task, agent, charset_of, head_text, http_code, is_page, no_answer, parse, redact, redirected, timed_out};
use serde::Serialize;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{ConnectionDetails, Connector, DefaultConnector, Transport};

/// Сколько ждём ответ на запись — дольше чтения: записав комментарий, сервер ещё и рассылает уведомления.
pub(super) const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Комментарий: слова и кто их увидит.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    /// Внутренний — только сотрудники.
    pub internal: bool,
}

/// Что изменить в заявке: статус, комментарий или оба.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub status_id: Option<i32>,
    pub comment: Option<Said>,
    /// `Changed` прочитанной карточки, как его прислал сервер: изменили заявку после — 409 и ничего не записано.
    pub changed: Option<String>,
}

/// Чем кончилась запись.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// Ничего не записано: сервер отказал или до него не дошли; `conflict` — заявку изменили после чтения (409).
    Refused {
        why: String,
        conflict: bool,
    },
    /// Записано ли, неизвестно: ответа нет, соединение оборвалось, ошибка сервера.
    Unknown(String),
}

/// Тело запроса: чего не меняем, того в нём нет.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Body<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    status_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    comment: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_private_comment: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    changed: Option<&'a str>,
}

/// Последнее звено соединения: дошло до него — соединение (и TLS) есть, и запрос мог уйти. По виду ошибки ureq этого не узнать:
/// ненайденное имя у него — такая же `Io`, как обрыв посреди ответа.
// ponytail: `ureq::unversioned` вправе измениться и в малой версии — тогда не соберётся, молча не сломается
#[derive(Debug)]
struct Connected(Arc<AtomicBool>);

impl<In: Transport> Connector<In> for Connected {
    type Out = In;

    fn connect(&self, _: &ConnectionDetails, chained: Option<In>) -> Result<Option<In>, ureq::Error> {
        self.0.store(true, Ordering::SeqCst);
        Ok(chained)
    }
}

impl Client {
    /// Изменить заявку (`PUT api/task/{id}`). Ровно один запрос. Пустой комментарий — как никакого.
    pub fn change_task(&self, id: i32, change: &Change) -> Outcome {
        const CALL: &str = "change_task";
        let refused = |why: String| Outcome::Refused { why, conflict: false };
        let comment = change.comment.as_ref().filter(|c| !c.text.trim().is_empty());
        if change.status_id.is_none() && comment.is_none() {
            return refused("нечего отправлять".into());
        }
        if self.is_closed() {
            return refused("Интрасервис выключен".into());
        }
        let body = Body {
            status_id: change.status_id,
            comment: comment.map(|c| c.text.as_str()),
            is_private_comment: comment.map(|c| c.internal),
            changed: change.changed.as_deref(),
        };
        let body = match serde_json::to_string(&body) {
            Ok(body) => body,
            Err(e) => return refused(format!("запрос не собран: {e}")),
        };

        let (path, limit) = (format!("api/task/{id}"), self.write_timeout);
        let url = format!("{}/{path}", self.base);
        // агент — на один запрос: соединение только своё, и отметка о нём — тоже
        let connected = Arc::new(AtomicBool::new(false));
        let connector = DefaultConnector::default().chain(Connected(connected.clone()));
        let agent = ureq::Agent::with_parts(agent(limit, false).config().clone(), connector, DefaultResolver::default());
        let request = agent.put(&url).header("Authorization", &self.auth).header("Accept", "application/json");
        let request = request.header("Content-Type", "application/json; charset=utf-8").header("Connection", "close");
        // по ним в истории заявки видно, что запись — из TicketBoard
        let request = request.header("Device-Name", "TicketBoard").header("Device-Version", env!("CARGO_PKG_VERSION"));
        let mut resp = match request.send(&body) {
            Ok(resp) => resp,
            Err(e) if !connected.load(Ordering::SeqCst) => {
                let late = timed_out(&e);
                return refused(if late {
                    format!("сервер недоступен:\n{}", no_answer(limit))
                } else {
                    self.failure(e, limit)
                });
            }
            Err(e) if timed_out(&e) => return Outcome::Unknown(format!("{} — записано ли, неизвестно", no_answer(limit))),
            Err(e) => {
                let why = self.mask(&e.to_string());
                return Outcome::Unknown(format!("соединение оборвалось — записано ли, неизвестно:\n{why}"));
            }
        };

        let code = resp.status().as_u16();
        let accepted = (200..300).contains(&code);
        if let Some(at) = redirected(code, resp.headers().get("location").map(|v| v.as_bytes()), &url) {
            let at = self.mask(&at);
            return Outcome::Unknown(format!("сервер переадресовал запись на {at} — похоже, на страницу входа; записано ли, неизвестно"));
        }
        let content_type = resp.headers().get("content-type").map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
        if accepted && !is_page(content_type.as_deref()) {
            return Outcome::Done;
        }
        let (mut text, mut cut) = head_text(resp.body_mut(), charset_of(content_type.as_deref()).as_deref());
        if self.echoes(&text, comment) {
            (text, cut) = ("(сервер повторил запрос — его ответ не показан)".into(), false);
        }
        if accepted {
            let page = self.page(CALL, &path, "ответа", &text, cut);
            return Outcome::Unknown(format!("сервер вернул страницу вместо ответа API — записано ли, неизвестно:\n{page}"));
        }
        let what = match code {
            401 | 403 | 404 => None, // как у чтения
            409 => Some("заявку изменили после того, как её прочитали"),
            400..=499 => Some("сервер не принял запись"),
            300..=399 => Some("переадресация без адреса — записано ли, неизвестно"),
            _ => Some("ошибка сервера — записано ли, неизвестно"),
        };
        let why = self.refusal(code, what, "заявка не найдена", &path, CALL, &text, cut);
        if (400..500).contains(&code) { Outcome::Refused { why, conflict: code == 409 } } else { Outcome::Unknown(why) }
    }

    /// Повторил ли сервер то, чему не место ни в ошибке, ни в журнале: слова комментария или пароль, экранированный так, что `mask` его
    /// не узнаёт.
    fn echoes(&self, answer: &str, comment: Option<&Said>) -> bool {
        let bare = plain(&self.mask(answer));
        let secrets: Vec<String> = self.secrets.iter().map(|s| plain(s)).collect();
        comment.is_some_and(|c| repeats(answer, &c.text)) || redact(&bare, &secrets.iter().map(String::as_str).collect::<Vec<_>>()) != bare
    }

    /// Заявка и статусы, в которые её можно перевести; None — сервер прав не дал: решит при записи. Не принял сам include (400) —
    /// карточка без прав.
    pub fn get_task_with_rights(&self, id: i32) -> Result<(Task, Option<Vec<i32>>), String> {
        let path = format!("api/task/{id}?include=status,usertaskrights");
        let card = |json: &str| Some((parse::task(json, id)?, parse::rights(json)));
        match self.read(&path, "заявка не найдена", "get_task_with_rights", self.timeout, card) {
            Err(e) if http_code(&e) == Some(400) => self.get_task(id).map(|task| (task, None)),
            read => read,
        }
    }

    /// Только проверки сокращают срок ответа на запись.
    pub fn with_write_timeout(mut self, timeout: Duration) -> Client {
        self.write_timeout = timeout;
        self
    }
}

/// Повторил ли ответ слова комментария: хватает трёх подряд (весь комментарий короче — всех) — сервер цитирует и не до конца.
/// Сравниваем словами и без экранирования: цитата бывает в json, в странице и в json внутри страницы.
fn repeats(answer: &str, comment: &str) -> bool {
    let words =
        |text: &str| -> Vec<String> { text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect() };
    let said = words(&plain(comment));
    let run = said.len().min(3);
    if run == 0 {
        return false;
    }
    let said: HashSet<&[String]> = said.windows(run).collect();
    // и видимым текстом: между словами цитаты в странице бывают теги
    [plain(answer), plain(&page_text(answer))].iter().any(|text| words(text).windows(run).any(|at| said.contains(at)))
}

/// Без экранирования json и html. Дважды: одно бывает внутри другого.
pub(crate) fn plain(text: &str) -> String {
    let once = |text: &str| decode_entities(&unescaped(text));
    once(&once(text))
}

/// `\uXXXX` — знаком (эмодзи — двумя подряд), `\n`, `\r`, `\t` — пробелом, `\\` — одной чертой; у прочих черта снята.
fn unescaped(text: &str) -> String {
    let (mut units, mut rest) = (Vec::with_capacity(text.len()), text);
    while let Some(at) = rest.find('\\') {
        units.extend(rest[..at].encode_utf16());
        let escape = &rest[at..];
        let hex = escape.get(2..6).and_then(|h| u16::from_str_radix(h, 16).ok());
        let (unit, len) = match (escape.as_bytes().get(1), hex) {
            (Some(b'u'), Some(unit)) => (Some(unit), 6),
            (Some(b'n' | b'r' | b't'), _) => (Some(u16::from(b' ')), 2),
            (Some(b'\\'), _) => (Some(u16::from(b'\\')), 2),
            _ => (None, 1),
        };
        units.extend(unit);
        rest = &escape[len..];
    }
    units.extend(rest.encode_utf16());
    String::from_utf16_lossy(&units)
}
