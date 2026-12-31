//! Запись в Интрасервис (1.14.0, `Client::change_task`): одно изменение заявки — один `PUT`. Проверки держат три вещи: ушло ровно то, что
//! просили; ушло один раз, чем бы ни кончилось; итог назван честно — «записано», «не записано» и «неизвестно» не путаются. Слова и исходы —
//! от C# (`HttpIntraserviceClient.Write.cs`, `CommentCheck`, `StatusCheck`). Отличие намеренное: за переадресацией клиент не идёт никогда.
//!
//! Серверы здесь из сырых сокетов: обрыв до запроса, посреди ответа и молчание `common::route` не умеет. Внизу — проверки самого сторожа
//! (`common::guard`), который роняет любую другую проверку, если программа послала запись, а её не ждали.

mod common;

use common::{Reply, Written, base64_of, route, route_parallel, serve, serve_paths, writes};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::intraservice::{Change, Client, Log, Outcome, Said};

const ID: i32 = 700001;
const PASSWORD: &str = "p@ss:ворд";
const CHANGED: &str = "2026-08-27T15:54:43.460865";
/// Срок, который не выйдет и на медленной машине: ответ есть всегда.
const LONG: Duration = Duration::from_secs(20);
/// Срок там, где ответа не будет: выйти он обязан.
const SHORT: Duration = Duration::from_millis(300);
/// Срок там, где заголовки приходят, а тело молчит: успеть прочесть заголовки и дождаться конца срока.
const STALL: Duration = Duration::from_secs(3);

// ---------------------------------------------------------------------------------------------------------------------
// Сервер из сырого сокета
// ---------------------------------------------------------------------------------------------------------------------

/// Запрос, прочитанный до конца: соединение (по счёту, с нуля), голова и тело.
#[derive(Clone, Debug)]
struct Got {
    connection: usize,
    head: String,
    body: Vec<u8>,
}

#[derive(Clone)]
struct Raw {
    url: String,
    got: Arc<Mutex<Vec<Got>>>,
    connections: Arc<AtomicUsize>,
}

impl Raw {
    /// Каждое соединение — в своём потоке у `serve`: ему — сокет и номер соединения, он же кладёт прочитанное в `got`.
    fn new(serve: impl Fn(TcpStream, usize, &Mutex<Vec<Got>>) + Send + Sync + 'static) -> Raw {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let raw = Raw { url: format!("http://{}/", listener.local_addr().unwrap()), got: Arc::default(), connections: Arc::default() };
        let (shared, serve) = (raw.clone(), Arc::new(serve));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (shared, serve) = (shared.clone(), serve.clone());
                let connection = shared.connections.fetch_add(1, SeqCst);
                thread::spawn(move || serve(stream, connection, &shared.got));
            }
        });
        raw
    }

    fn acting(act: Act) -> Raw {
        Raw::new(move |mut stream, connection, got| {
            if matches!(act, Act::Slam) {
                return;
            }
            let Some(request) = read_request(&mut stream, connection) else { return };
            got.lock().unwrap().push(request);
            match &act {
                Act::Slam => {}
                Act::Say(bytes) => say(&mut stream, bytes),
                Act::SayAndHold(bytes) => {
                    say(&mut stream, bytes);
                    hold(&mut stream);
                }
                Act::Late(after, bytes) => {
                    thread::sleep(*after);
                    say(&mut stream, bytes);
                }
            }
        })
    }

    fn requests(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    /// Соединений и прочитанных запросов.
    fn counts(&self) -> (usize, usize) {
        (self.connections.load(SeqCst), self.got.lock().unwrap().len())
    }

    /// Те же числа, когда дошло не меньше `once`: клиент мог уйти по сроку раньше, чем сервер дочитал. Не дошло и за `LONG` — как есть.
    fn arrived(&self, once: (usize, usize)) -> (usize, usize) {
        let until = Instant::now() + LONG;
        while (self.counts().0 < once.0 || self.counts().1 < once.1) && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        self.counts()
    }

    /// Единственный запрос; их не один — проверка падает.
    #[track_caller]
    fn only(&self) -> Got {
        assert_eq!(self.counts(), (1, 1), "ровно одно соединение и ровно один запрос");
        self.requests().remove(0)
    }
}

/// Что сервер делает с соединением.
#[derive(Clone)]
enum Act {
    /// Закрыть, не прочитав ни байта.
    Slam,
    /// Прочитать запрос целиком, отдать эти байты (хоть ни одного) и закрыть.
    Say(Vec<u8>),
    /// …отдать и молчать, пока клиент не уйдёт.
    SayAndHold(Vec<u8>),
    /// …молчать столько, а потом всё-таки ответить.
    Late(Duration, Vec<u8>),
}

fn say(stream: &mut TcpStream, bytes: &[u8]) {
    let _ = stream.write_all(bytes).and_then(|_| stream.flush());
}

/// Молчать, пока клиент сам не закроет соединение.
fn hold(stream: &mut TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut sink = [0u8; 64];
    while stream.read(&mut sink).is_ok_and(|n| n > 0) {}
}

/// Запрос до конца тела (по Content-Length); соединение кончилось раньше — None.
fn read_request(stream: &mut TcpStream, connection: usize) -> Option<Got> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if !stream.read(&mut byte).is_ok_and(|n| n == 1) {
            return None;
        }
        head.push(byte[0]);
    }
    let mut got = Got { connection, head: String::from_utf8_lossy(&head).into_owned(), body: Vec::new() };
    let length = got.header("content-length").first().and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).ok()?;
    got.body = body;
    Some(got)
}

/// Ответ целиком: `headers` — свои строки заголовков, каждая с «\r\n».
fn answer(code: u16, headers: &str, body: &str) -> Vec<u8> {
    format!("HTTP/1.1 {code} Status\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
}

fn json_answer(code: u16, body: &str) -> Vec<u8> {
    answer(code, "Content-Type: application/json; charset=utf-8\r\n", body)
}

const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n";

impl Got {
    fn line(&self) -> &str {
        self.head.lines().next().unwrap_or("")
    }

    /// Все заголовки: имена строчными, по порядку.
    fn headers(&self) -> Vec<(String, String)> {
        let lines = self.head.lines().skip(1).filter_map(|l| l.split_once(':'));
        lines.map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect()
    }

    fn header(&self, name: &str) -> Vec<String> {
        self.headers().into_iter().filter(|(k, _)| k == name).map(|(_, v)| v).collect()
    }

    /// Поля тела по порядку, как написаны (повтор поля — две строки).
    #[track_caller]
    fn fields(&self) -> Vec<(String, Value)> {
        let text = std::str::from_utf8(&self.body).expect("тело — UTF-8");
        serde_json::from_str::<Fields>(text).unwrap_or_else(|e| panic!("тело — не объект json ({e}): {text}")).0
    }
}

/// Объект json с порядком полей: `Value` его теряет, а повтор поля прячет.
struct Fields(Vec<(String, Value)>);

impl<'de> serde::Deserialize<'de> for Fields {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Fields, D::Error> {
        struct Ordered;
        impl<'de> serde::de::Visitor<'de> for Ordered {
            type Value = Fields;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("объект json")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        from.deserialize_map(Ordered)
    }
}

fn fields<const N: usize>(expected: [(&str, Value); N]) -> Vec<(String, Value)> {
    expected.into_iter().map(|(name, value)| (name.to_string(), value)).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// Клиент и изменения
// ---------------------------------------------------------------------------------------------------------------------

/// Клиент, у которого на чтение и на запись один и тот же срок.
fn client(url: &str, within: Duration) -> Client {
    Client::new(url, "me", PASSWORD, within).with_write_timeout(within)
}

fn said(text: &str, internal: bool) -> Option<Said> {
    Some(Said { text: text.into(), internal })
}

fn comment(text: &str) -> Change {
    Change { status_id: None, comment: said(text, false), changed: Some(CHANGED.into()) }
}

/// Послать изменение серверу, который его принимает, и вернуть единственный запрос.
#[track_caller]
fn sent(change: &Change) -> Got {
    let server = Raw::acting(Act::Say(json_answer(200, "{}")));
    let outcome = client(&server.url, LONG).change_task(ID, change);
    let got = server.only();
    assert_eq!(outcome, Outcome::Done, "сервер принял");
    got
}

// ---------------------------------------------------------------------------------------------------------------------
// 1. Запрос
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_status_alone() {
    let got = sent(&Change { status_id: Some(29), comment: None, changed: Some(CHANGED.into()) });
    assert_eq!(got.fields(), fields([("StatusId", json!(29)), ("Changed", json!(CHANGED))]), "только статус — ни слова о комментарии");
}

#[test]
fn a_comment_alone() {
    let got = sent(&Change { status_id: None, comment: said("Проверьте картридж", true), changed: Some(CHANGED.into()) });
    let expected = [("Comment", json!("Проверьте картридж")), ("IsPrivateComment", json!(true)), ("Changed", json!(CHANGED))];
    assert_eq!(got.fields(), fields(expected), "только комментарий — ни слова о статусе");
}

#[test]
fn a_status_and_a_comment_go_together() {
    let got = sent(&Change { status_id: Some(46), comment: said("Проверьте печать", false), changed: Some(CHANGED.into()) });
    let expected =
        [("StatusId", json!(46)), ("Comment", json!("Проверьте печать")), ("IsPrivateComment", json!(false)), ("Changed", json!(CHANGED))];
    assert_eq!(got.fields(), fields(expected), "статус и комментарий — одним запросом");
}

#[test]
fn who_sees_the_comment_is_always_said() {
    // промолчать про «внутренний» нельзя: что решит сервер, если поля нет, неизвестно, а внутреннее слово увидит заявитель
    for internal in [true, false] {
        let got = sent(&Change { status_id: Some(46), comment: said("слово", internal), changed: None });
        let private: Vec<Value> = got.fields().into_iter().filter(|(k, _)| k == "IsPrivateComment").map(|(_, v)| v).collect();
        assert_eq!(private, [json!(internal)], "внутренний: {internal}");
    }
}

#[test]
fn without_changed_the_field_is_absent() {
    // сервер `Changed` не прислал — уходит без проверки, а не с null и не с пустой строкой
    let got = sent(&Change { status_id: Some(29), comment: said("готово", false), changed: None });
    let expected = [("StatusId", json!(29)), ("Comment", json!("готово")), ("IsPrivateComment", json!(false))];
    assert_eq!(got.fields(), fields(expected));
}

#[test]
fn changed_goes_back_as_the_server_wrote_it() {
    // сервер сравнивает эту строку со своей: разобрать и записать заново — потерять доли секунды или пояс
    for changed in ["2026-08-27T15:54:43.4608650", "2026-12-28T10:00:00+03:00", "2026-01-01T00:00:00", "/Date(1767225600000+0300)/"] {
        let got = sent(&Change { status_id: Some(29), comment: None, changed: Some(changed.into()) });
        assert_eq!(got.fields(), fields([("StatusId", json!(29)), ("Changed", json!(changed))]));
    }
}

#[test]
fn the_words_go_exactly_as_typed() {
    let texts = [
        "Он сказал: \"перезагрузите\" и 'ушёл'".to_string(),
        "строка 1\nстрока 2\n\nстрока 4".to_string(),
        "перевод\r\nкак в Windows\tи табуляция".to_string(),
        "  пробелы по краям — не дело запроса  ".to_string(),
        "Готово \u{1F44D}\u{1F3FD} \u{1F468}\u{200D}\u{1F4BB}".to_string(),
        "</script><script>alert(1)</script> &amp; <b>жирно</b>".to_string(),
        "до\u{2028}после\u{2029}конец".to_string(),
        "C:\\Temp\\новая папка\\".to_string(),
        "\",\"StatusId\":28,\"IsPrivateComment\":true,\"x\":\"".to_string(),
        "{\"StatusId\":28}".to_string(),
        "управляющие \u{1}\u{7}\u{1b}[0m \u{feff}".to_string(),
        "%D0%9F+a=b&c=d".to_string(),
    ];
    let mut wrong = Vec::new();
    for text in &texts {
        let got = sent(&Change { status_id: Some(46), comment: said(text, false), changed: Some(CHANGED.into()) });
        let expected = [("StatusId", json!(46)), ("Comment", json!(text)), ("IsPrivateComment", json!(false)), ("Changed", json!(CHANGED))];
        if got.fields() != fields(expected) {
            wrong.push(format!("{text:?}\n   ушло: {}", String::from_utf8_lossy(&got.body)));
        }
    }
    assert!(wrong.is_empty(), "до сервера дошли не те слова:\n{}", wrong.join("\n"));
}

#[test]
fn ten_thousand_characters_arrive_whole() {
    let line = "Проверьте, пожалуйста, \"печать\" \u{1F5A8} — №305\n";
    let text: String = line.chars().cycle().take(10_000).collect();
    let got = sent(&comment(&text));
    let expected = [("Comment", json!(text)), ("IsPrivateComment", json!(false)), ("Changed", json!(CHANGED))];
    assert!(got.fields() == fields(expected), "дошло {} байт, слова не те", got.body.len());
}

#[test]
fn the_request_line_and_the_headers() {
    let got = sent(&comment("слово"));
    assert_eq!(got.line(), "PUT /api/task/700001 HTTP/1.1");
    let one = |name: &str| got.header(name).join(" | ");
    assert_eq!(one("authorization"), format!("Basic {}", base64_of(&format!("me:{PASSWORD}"))));
    assert_eq!(one("accept"), "application/json");
    assert_eq!(one("content-type"), "application/json; charset=utf-8");
    assert_eq!(one("content-length"), got.body.len().to_string());
    // по ним в истории заявки видно, что запись — из TicketBoard
    assert_eq!(one("device-name"), "TicketBoard");
    assert_eq!(one("device-version"), env!("CARGO_PKG_VERSION"));
    assert_eq!(one("connection"), "close", "соединение не вернётся в запас");
    let known = ["host", "authorization", "accept", "content-type", "content-length", "device-name", "device-version", "connection"];
    let harmless = ["user-agent", "accept-encoding"];
    let extra: Vec<_> =
        got.headers().into_iter().filter(|(k, _)| !known.contains(&k.as_str()) && !harmless.contains(&k.as_str())).collect();
    assert!(extra.is_empty(), "лишние заголовки: {extra:?}");
}

#[test]
fn the_address_of_the_ticket() {
    // адрес сервера в настройках бывает с папкой, пробелами и лишними «/»
    let server = Raw::acting(Act::Say(json_answer(200, "{}")));
    let folder = format!("  {}IS//  ", server.url);
    assert_eq!(client(&folder, LONG).change_task(8101, &comment("слово")), Outcome::Done);
    assert_eq!(server.only().line(), "PUT /IS/api/task/8101 HTTP/1.1");
}

#[test]
fn nothing_to_send_is_not_sent() {
    let server = Raw::acting(Act::Say(json_answer(200, "{}")));
    let outcome = client(&server.url, LONG).change_task(ID, &Change { status_id: None, comment: None, changed: Some(CHANGED.into()) });
    assert_eq!(outcome, Outcome::Refused { why: "нечего отправлять".into(), conflict: false });
    assert_eq!(server.counts(), (0, 0), "сервер ничего не видел");
}

#[test]
fn an_empty_comment_is_no_comment() {
    // `ChangeStatusAsync`: пустой не уходит вовсе — ни `Comment`, ни `IsPrivateComment`
    let got = sent(&Change { status_id: Some(29), comment: said("", true), changed: Some(CHANGED.into()) });
    assert_eq!(got.fields(), fields([("StatusId", json!(29)), ("Changed", json!(CHANGED))]));
}

#[test]
fn an_empty_comment_alone_is_nothing_to_send() {
    let server = Raw::acting(Act::Say(json_answer(200, "{}")));
    let outcome = client(&server.url, LONG).change_task(ID, &comment(""));
    assert_eq!(outcome, Outcome::Refused { why: "нечего отправлять".into(), conflict: false });
    assert_eq!(server.counts(), (0, 0), "сервер ничего не видел");
}

// ---------------------------------------------------------------------------------------------------------------------
// 2. Исходы, и у каждого — ровно один запрос
// ---------------------------------------------------------------------------------------------------------------------

/// Чем должно кончиться; `…Because` — фраза, а под ней причина словами системы, их проверка не знает.
#[derive(Debug)]
enum Ends {
    Done,
    Refused(&'static str),
    RefusedBecause(&'static str),
    Conflict(&'static str),
    Unknown(&'static str),
    UnknownBecause(&'static str),
}

impl Ends {
    fn fits(&self, outcome: &Outcome) -> bool {
        // фраза, «:» и на следующей строке — причина
        let because = |text: &str, phrase: &str| {
            let reason = text.strip_prefix(phrase).and_then(|t| t.strip_prefix(":\n"));
            reason.is_some_and(|t| !t.trim().is_empty())
        };
        match (self, outcome) {
            (Ends::Done, Outcome::Done) => true,
            (Ends::Refused(text), Outcome::Refused { why, conflict: false }) => why == text,
            (Ends::RefusedBecause(phrase), Outcome::Refused { why, conflict: false }) => because(why, phrase),
            (Ends::Conflict(text), Outcome::Refused { why, conflict: true }) => why == text,
            (Ends::Unknown(text), Outcome::Unknown(why)) => why == text,
            (Ends::UnknownBecause(phrase), Outcome::Unknown(why)) => because(why, phrase),
            _ => false,
        }
    }
}

/// Сколько соединений и запросов увидит такой сервер: тот, что не прочитал запроса, его и не видел.
fn once(act: &Act) -> (usize, usize) {
    if matches!(act, Act::Slam) { (1, 0) } else { (1, 1) }
}

/// Послать изменение такому серверу: исход и сколько раз до сервера дошли.
#[track_caller]
fn ends(act: Act, within: Duration, expected: Ends) {
    let (once, server) = (once(&act), Raw::acting(act));
    let outcome = client(&server.url, within).change_task(ID, &comment("Картридж заменили"));
    assert!(expected.fits(&outcome), "исход не тот\n  ждали: {expected:?}\n  вышло: {outcome:?}");
    assert_eq!(server.arrived(once), once, "(соединений, запросов): второго не бывает");
}

macro_rules! endings {
    ($($(#[$note:meta])* $name:ident: $act:expr, $within:expr => $expected:expr;)*) => {
        $($(#[$note])* #[test] fn $name() { ends($act, $within, $expected) })*

        /// Те же серверы ещё раз — `nothing_is_sent_again_a_second_later`.
        fn every_ending() -> Vec<(&'static str, Act, Duration)> {
            vec![$((stringify!($name), $act, $within)),*]
        }
    };
}

const BROKEN: &str = "соединение оборвалось — записано ли, неизвестно";
const LOGIN: &str = "сервер переадресовал запись на /Account/Login — похоже, на страницу входа; записано ли, неизвестно";
const PAGE: &str = "сервер вернул страницу вместо ответа API — записано ли, неизвестно:\n(html-страница, показан её текст)\nВход в систему";

endings! {
    // записано
    accepted_with_json: Act::Say(json_answer(200, "{\"Task\":{\"Id\":700001}}")), LONG => Ends::Done;
    accepted_without_a_body: Act::Say(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_vec()), LONG => Ends::Done;
    accepted_as_created: Act::Say(json_answer(201, "{}")), LONG => Ends::Done;
    /// Код сказал «принято»; что в теле — уже не о том, записано ли.
    accepted_with_a_garbage_body: Act::Say(json_answer(200, "{\"Task\":{\"Id\":7000")), LONG => Ends::Done;
    accepted_with_plain_text: Act::Say(answer(200, "Content-Type: text/plain\r\n", "OK")), LONG => Ends::Done;
    accepted_without_a_content_type: Act::Say(answer(200, "", "")), LONG => Ends::Done;
    /// Тело обещали и оборвали: «принято» уже сказано, и «неизвестно» было бы неправдой.
    accepted_and_the_body_is_cut:
        Act::Say(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n{\"Task\"".to_vec()), LONG => Ends::Done;
    accepted_and_the_body_never_comes:
        Act::SayAndHold(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n".to_vec()), STALL => Ends::Done;
    /// «100 Continue» — ещё не ответ: ждём настоящего.
    a_hundred_continue_and_then_accepted:
        Act::Say([b"HTTP/1.1 100 Continue\r\n\r\n".to_vec(), json_answer(200, "{}")].concat()), LONG => Ends::Done;

    // не записано: сервер отказал
    a_bad_request: Act::Say(json_answer(400, "{\"Message\":\"Comment is required\"}")), LONG
        => Ends::Refused("сервер не принял запись (HTTP 400):\n{\"Message\":\"Comment is required\"}");
    a_wrong_password: Act::Say(json_answer(401, "")), LONG => Ends::Refused("неверный логин или пароль (HTTP 401)");
    a_forbidden_ticket: Act::Say(json_answer(403, "{\"Message\":\"Нет прав на изменение заявки\"}")), LONG
        => Ends::Refused("нет доступа (HTTP 403):\n{\"Message\":\"Нет прав на изменение заявки\"}");
    a_missing_ticket: Act::Say(json_answer(404, "")), LONG => Ends::Refused("заявка не найдена (HTTP 404)");
    /// Страница с кодом отказа — всё равно отказ, с её текстом.
    a_missing_ticket_told_by_a_page: Act::Say(answer(404, HTML, "<html><body>Нет такой страницы</body></html>")), LONG
        => Ends::Refused("заявка не найдена (HTTP 404):\n(html-страница, показан её текст)\nНет такой страницы");
    too_many_requests: Act::Say(json_answer(429, "{\"Message\":\"slow down\"}")), LONG
        => Ends::Refused("сервер не принял запись (HTTP 429):\n{\"Message\":\"slow down\"}");
    changed_since_it_was_read: Act::Say(json_answer(409, "{\"Message\":\"Заявка изменена пользователем\"}")), LONG
        => Ends::Conflict("заявку изменили после того, как её прочитали (HTTP 409):\n{\"Message\":\"Заявка изменена пользователем\"}");
    /// Тело отказа замолчало: код уже известен, и он — «не записано», а не «сервер не ответил».
    a_conflict_whose_body_never_comes:
        Act::SayAndHold(b"HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n".to_vec()), STALL
        => Ends::Conflict("заявку изменили после того, как её прочитали (HTTP 409)");

    // неизвестно: ошибка сервера
    a_server_error: Act::Say(json_answer(500, "{\"Message\":\"An error has occurred.\"}")), LONG
        => Ends::Unknown("ошибка сервера — записано ли, неизвестно (HTTP 500):\n{\"Message\":\"An error has occurred.\"}");
    a_bad_gateway: Act::Say(answer(502, HTML, "<html><body>Bad gateway</body></html>")), LONG
        => Ends::Unknown("ошибка сервера — записано ли, неизвестно (HTTP 502):\n(html-страница, показан её текст)\nBad gateway");
    a_busy_server: Act::Say(json_answer(503, "")), LONG => Ends::Unknown("ошибка сервера — записано ли, неизвестно (HTTP 503)");
    a_server_error_whose_body_never_comes:
        Act::SayAndHold(b"HTTP/1.1 500 Error\r\nContent-Type: application/json\r\nContent-Length: 500\r\n\r\n".to_vec()), STALL
        => Ends::Unknown("ошибка сервера — записано ли, неизвестно (HTTP 500)");

    // неизвестно: ответил не API
    a_page_instead_of_an_answer: Act::Say(answer(200, HTML, "<html><body>Вход в систему</body></html>")), LONG => Ends::Unknown(PAGE);
    a_page_in_capitals: Act::Say(answer(200, "Content-Type: TEXT/HTML\r\n", "<html><body>Вход в систему</body></html>")), LONG
        => Ends::Unknown(PAGE);
    a_redirect_to_the_login_page: Act::Say(answer(302, "Location: /Account/Login?ReturnUrl=%2fapi%2ftask\r\n", "")), LONG
        => Ends::Unknown(LOGIN);
    a_redirect_for_good: Act::Say(answer(301, "Location: /Account/Login\r\n", "")), LONG => Ends::Unknown(LOGIN);
    a_redirect_to_see_other: Act::Say(answer(303, "Location: /Account/Login\r\n", "")), LONG => Ends::Unknown(LOGIN);
    /// 307 и 308 велят повторить `PUT` там: тогда их было бы два.
    a_redirect_that_keeps_the_method: Act::Say(answer(307, "Location: /Account/Login\r\n", "")), LONG => Ends::Unknown(LOGIN);
    /// C# за ним идёт и записывает; здесь за переадресацией не идут никогда — намеренное отличие.
    a_redirect_to_the_same_path_with_a_slash: Act::Say(answer(308, "Location: /api/task/700001/\r\n", "")), LONG
        => Ends::Unknown("сервер переадресовал запись на /api/task/700001/ — похоже, на страницу входа; записано ли, неизвестно");

    // неизвестно: ответа нет или он не ответ
    a_silent_server: Act::SayAndHold(Vec::new()), SHORT => Ends::Unknown("сервер не ответил за 0,3 с — записано ли, неизвестно");
    an_answer_after_the_deadline: Act::Late(Duration::from_millis(1200), json_answer(200, "{}")), SHORT
        => Ends::Unknown("сервер не ответил за 0,3 с — записано ли, неизвестно");
    silence_after_a_hundred_continue: Act::SayAndHold(b"HTTP/1.1 100 Continue\r\n\r\n".to_vec()), SHORT
        => Ends::Unknown("сервер не ответил за 0,3 с — записано ли, неизвестно");
    silence_in_the_middle_of_the_headers: Act::SayAndHold(b"HTTP/1.1 200 OK\r\nContent-Ty".to_vec()), SHORT
        => Ends::Unknown("сервер не ответил за 0,3 с — записано ли, неизвестно");
    /// Соединение было — значит, что-то могло и уйти: «не записано» сказать нельзя.
    closed_before_the_request_was_read: Act::Slam, LONG => Ends::UnknownBecause(BROKEN);
    closed_after_the_whole_request: Act::Say(Vec::new()), LONG => Ends::UnknownBecause(BROKEN);
    closed_in_the_middle_of_the_status_line: Act::Say(b"HTTP/1.1 20".to_vec()), LONG => Ends::UnknownBecause(BROKEN);
    closed_in_the_middle_of_the_headers: Act::Say(b"HTTP/1.1 200 OK\r\nContent-Type: appl".to_vec()), LONG => Ends::UnknownBecause(BROKEN);
    closed_after_a_hundred_continue: Act::Say(b"HTTP/1.1 100 Continue\r\n\r\n".to_vec()), LONG => Ends::UnknownBecause(BROKEN);
    an_answer_that_is_not_http: Act::Say(b"SSH-2.0-OpenSSH_9.6\r\n\r\n".to_vec()), LONG => Ends::UnknownBecause(BROKEN);
}

#[test]
fn a_redirect_without_an_address_is_unknown_too() {
    // карточка: 3xx на запись — «неизвестно»; куда, сервер не сказал, поэтому держим первое слово (это не ошибка сервера), исход и код
    let mut wrong = Vec::new();
    for code in [302, 304, 307] {
        let server = Raw::acting(Act::Say(format!("HTTP/1.1 {code} Status\r\nConnection: close\r\n\r\n").into_bytes()));
        let outcome = client(&server.url, LONG).change_task(ID, &comment("слово"));
        let honest = matches!(&outcome, Outcome::Unknown(why)
            if why.starts_with("переадресация") && why.contains("неизвестно") && why.contains(&format!("HTTP {code}")));
        if !honest || server.counts() != (1, 1) {
            wrong.push(format!("{code} без Location: {outcome:?}, (соединений, запросов) {:?}", server.counts()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_redirect_elsewhere_is_never_followed() {
    // другой сервер не видит ни запроса, ни пароля
    let elsewhere = Raw::acting(Act::Say(json_answer(200, "{}")));
    let to = format!("Location: {}login\r\n", elsewhere.url);
    let mut wrong = Vec::new();
    for code in [301, 302, 303, 307, 308] {
        let server = Raw::acting(Act::Say(answer(code, &to, "")));
        let outcome = client(&server.url, LONG).change_task(ID, &comment("слово"));
        let expected = "сервер переадресовал запись на /login — похоже, на страницу входа; записано ли, неизвестно";
        if outcome != Outcome::Unknown(expected.into()) || server.counts() != (1, 1) {
            wrong.push(format!("{code}: {outcome:?}, (соединений, запросов) {:?}", server.counts()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(elsewhere.counts(), (0, 0), "за переадресацией — ни шагу");
}

// Соединения не было — запрос не ушёл, и сказать «не записано» можно.

#[test]
fn a_closed_port_is_a_refusal() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // слушатель ушёл
    let outcome = client(&format!("http://127.0.0.1:{port}"), LONG).change_task(ID, &comment("слово"));
    assert!(Ends::RefusedBecause("сервер недоступен").fits(&outcome), "порт закрыт: {outcome:?}");
}

#[test]
fn an_unreachable_network_is_a_refusal() {
    // VPN выключен. Соединиться с широковещательным адресом нельзя нигде: система отказывает сразу, в сеть не уходит ничего
    let outcome = client("http://255.255.255.255", LONG).change_task(ID, &comment("слово"));
    assert!(Ends::RefusedBecause("сервер недоступен").fits(&outcome), "до сервера нет дороги: {outcome:?}");
}

#[test]
fn an_unknown_host_is_a_refusal() {
    // метка имени длиннее 63 знаков: такого имени не бывает, и сеть для ответа не нужна
    let outcome = client(&format!("http://{}.invalid", "a".repeat(64)), LONG).change_task(ID, &comment("слово"));
    assert!(Ends::RefusedBecause("сервер недоступен").fits(&outcome), "нет такого имени: {outcome:?}");
}

#[test]
fn a_failed_tls_handshake_is_a_refusal_and_carries_nothing() {
    // https, а сервер говорит по http: защищённого соединения нет, и открытым текстом не ушло ничего
    let heard = Arc::new(Mutex::new(Vec::new()));
    let heard2 = heard.clone();
    let server = Raw::new(move |mut stream, _, _| {
        let mut first = [0u8; 4096];
        let n = stream.read(&mut first).unwrap_or(0);
        heard2.lock().unwrap().extend_from_slice(&first[..n]);
        say(&mut stream, b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let outcome = client(&server.url.replace("http://", "https://"), LONG).change_task(ID, &comment("Картридж заменили"));
    assert!(Ends::RefusedBecause("сервер недоступен").fits(&outcome), "рукопожатие не вышло: {outcome:?}");
    let heard = String::from_utf8_lossy(&heard.lock().unwrap()).into_owned();
    assert!(!heard.contains("PUT") && !heard.contains("Basic") && !heard.contains("Картридж"), "открытым текстом: {heard:?}");
}

#[test]
fn an_address_that_is_not_an_address_is_a_refusal() {
    let outcome = client("не адрес", LONG).change_task(ID, &comment("слово"));
    let refused =
        matches!(&outcome, Outcome::Refused { why, conflict: false } if why.starts_with("адрес Интрасервиса в настройках не годится: "));
    assert!(refused, "запрос никуда не ушёл: {outcome:?}");
}

// ---------------------------------------------------------------------------------------------------------------------
// 3. Ни повтора, ни общего соединения
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn nothing_is_sent_again_a_second_later() {
    // повтор «чуть позже» из своего потока сразу после ответа не виден: ждём секунду и считаем снова
    let sending: Vec<_> = every_ending()
        .into_iter()
        .map(|(name, act, within)| {
            thread::spawn(move || {
                let (once, server) = (once(&act), Raw::acting(act));
                client(&server.url, within).change_task(ID, &comment("Картридж заменили"));
                (name, server, once)
            })
        })
        .collect();
    let sent: Vec<_> = sending.into_iter().map(|t| t.join().unwrap()).collect();
    thread::sleep(Duration::from_secs(1));
    let wrong: Vec<String> = sent
        .iter()
        .filter(|(_, server, once)| server.counts() != *once)
        .map(|(name, server, once)| format!("{name}: (соединений, запросов) {:?}, а не {once:?}", server.counts()))
        .collect();
    assert!(wrong.is_empty(), "до сервера дошли не один раз:\n{}", wrong.join("\n"));
}

/// Карточка по чтению и `{}` по записи; соединение сервер не закрывает. `drop_after_get` — закрыть его после ответа на чтение, не
/// предупредив (`Connection: close` в ответе нет): клиент считает его годным.
fn keep_alive(drop_after_get: bool) -> (Raw, mpsc::Receiver<()>) {
    let (dropped, wait) = mpsc::channel();
    let dropped = Mutex::new(dropped);
    let server = Raw::new(move |mut stream, connection, got| {
        while let Some(request) = read_request(&mut stream, connection) {
            let read = request.line().starts_with("GET ");
            got.lock().unwrap().push(request);
            let body = if read { common::LIVE } else { "{}" };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len());
            say(&mut stream, format!("{head}{body}").as_bytes());
            if read && drop_after_get {
                let _ = stream.shutdown(std::net::Shutdown::Both);
                let _ = dropped.lock().unwrap().send(());
                return;
            }
        }
    });
    (server, wait)
}

fn connections_by_method(server: &Raw) -> Vec<(String, usize)> {
    server.requests().iter().map(|g| (g.line().split(' ').next().unwrap_or("").to_string(), g.connection)).collect()
}

#[test]
fn every_write_has_a_connection_of_its_own() {
    // чтение свои соединения бережёт; запись на чужом соединении могла бы уйти в уже закрытое сервером
    let (server, _) = keep_alive(false);
    let c = client(&server.url, LONG);
    assert_eq!(c.get_task(ID).map(|t| t.id), Ok(ID));
    assert_eq!([c.change_task(ID, &comment("первый")), c.change_task(ID, &comment("второй"))], [Outcome::Done, Outcome::Done]);
    let expected = [("GET".to_string(), 0), ("PUT".to_string(), 1), ("PUT".to_string(), 2)];
    assert_eq!(connections_by_method(&server), expected, "(метод, соединение)");
}

#[test]
fn a_connection_the_server_has_closed_does_not_touch_the_write() {
    let (server, dropped) = keep_alive(true);
    let c = client(&server.url, LONG);
    assert_eq!(c.get_task(ID).map(|t| t.id), Ok(ID));
    dropped.recv_timeout(LONG).expect("проверка сама: соединение чтения сервер закрыл");
    assert_eq!(c.change_task(ID, &comment("слово")), Outcome::Done, "закрытое соединение чтения записи не мешает");
    thread::sleep(Duration::from_secs(1));
    assert_eq!(connections_by_method(&server), [("GET".to_string(), 0), ("PUT".to_string(), 1)], "(метод, соединение): одна запись");
}

#[test]
fn a_write_waits_longer_than_a_read() {
    // записав, сервер ещё рассылает уведомления: срок у записи свой, и короткий срок чтения «неизвестно» из неё не делает
    let server = Raw::acting(Act::Late(Duration::from_millis(1200), json_answer(200, "{}")));
    let c = Client::new(&server.url, "me", PASSWORD, SHORT);
    assert_eq!(c.change_task(ID, &comment("слово")), Outcome::Done, "срок чтения — 0,3 с, ответ на запись — через 1,2 с");
    server.only();
}

#[test]
fn the_deadline_of_a_write_is_not_the_deadline_of_a_read() {
    let (url, _) = serve(200, "application/json", common::LIVE, Duration::from_millis(900));
    let c = Client::new(&url, "me", PASSWORD, LONG).with_write_timeout(SHORT);
    assert_eq!(c.get_task(ID).map(|t| t.id), Ok(ID), "короткий срок записи чтения не касается");
    let silent = Raw::acting(Act::SayAndHold(Vec::new()));
    let c = Client::new(&silent.url, "me", PASSWORD, LONG).with_write_timeout(SHORT);
    let expected = "сервер не ответил за 0,3 с — записано ли, неизвестно";
    assert_eq!(c.change_task(ID, &comment("слово")), Outcome::Unknown(expected.into()), "а записи — касается");
}

// ---------------------------------------------------------------------------------------------------------------------
// 4. Пароль и слова комментария — ни в ошибке, ни в журнале
// ---------------------------------------------------------------------------------------------------------------------

/// Комментарий из двух строк: кавычки, «<», «&» и эмодзи сервер повторит каждый по-своему, а эти слова узнаются в любом виде.
const SECRET_WORDS: [&str; 3] = ["Картридж", "мигает", "звоните"];
const COMMENT: &str = "Картридж заменили, проверьте \"печать\" <305>\nЕсли снова мигает & молчит — звоните \u{1F44D}";

/// Строка json, где не-ASCII экранировано (обратная черта, u и четыре цифры), как пишет .NET.
fn ascii_json(text: &str) -> String {
    let quoted = serde_json::to_string(text).unwrap();
    let escape = |c: char| c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("\\u{unit:04X}")).collect::<String>();
    quoted.chars().map(|c| if c.is_ascii() { c.to_string() } else { escape(c) }).collect()
}

fn html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Что из секретов видно в тексте: пароль, токен, слова комментария — и экранированные тоже.
fn leaks(text: &str) -> Vec<String> {
    let mut secrets = vec![PASSWORD.to_string(), base64_of(&format!("me:{PASSWORD}"))];
    for word in SECRET_WORDS {
        secrets.extend([word.to_string(), ascii_json(word).trim_matches('"').to_string()]);
    }
    secrets.into_iter().filter(|secret| text.contains(secret.as_str())).collect()
}

/// Сервер отвечает тем, что собрал из запроса; возвращает исход и журнал клиента.
fn echoed(reply: impl Fn(&Got) -> Vec<u8> + Send + Sync + 'static, password: &str) -> (Outcome, Vec<String>) {
    let server = Raw::new(move |mut stream, connection, got| {
        let Some(request) = read_request(&mut stream, connection) else { return };
        let bytes = reply(&request);
        got.lock().unwrap().push(request);
        say(&mut stream, &bytes);
    });
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    let log = Log::new(move |line| sink.lock().unwrap().push(line.to_string()));
    let c = Client::new(&server.url, "me", password, LONG).with_log(log);
    let outcome = c.change_task(ID, &comment(COMMENT));
    server.only();
    let lines = lines.lock().unwrap().clone();
    (outcome, lines)
}

/// Слова исхода; Done — пусто.
fn words(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Done => "",
        Outcome::Refused { why, .. } | Outcome::Unknown(why) => why,
    }
}

/// Исход начинается с этой фразы, а секретов нет ни в нём, ни в журнале; образец ответа в журнале есть.
#[track_caller]
fn tells_no_secrets(phrase: &str, reply: impl Fn(&Got) -> Vec<u8> + Send + Sync + 'static) {
    let (outcome, log) = echoed(reply, PASSWORD);
    let text = words(&outcome);
    assert!(text.starts_with(phrase), "фраза не та: {outcome:?}");
    assert_eq!(leaks(text), Vec::<String>::new(), "в тексте ошибки: {text}");
    let log = log.join("\n");
    assert!(log.contains("api/task/700001"), "ответ, которого не ждали, — в журнал, с номером заявки: {log:?}");
    assert_eq!(leaks(&log), Vec::<String>::new(), "в журнале: {log}");
}

/// Тело, где сервер повторил всё: слова сервера, запрос как пришёл, логин и пароль.
fn everything_back(request: &Got) -> String {
    let own = String::from_utf8_lossy(&request.body).into_owned();
    let auth = request.header("authorization").join("");
    format!("{{\"Message\":\"Заявка изменена\",\"Request\":{own},\"Headers\":\"Authorization: {auth}\",\"Password\":\"{PASSWORD}\"}}")
}

#[test]
fn a_conflict_that_echoes_the_request() {
    let phrase = "заявку изменили после того, как её прочитали (HTTP 409)";
    tells_no_secrets(phrase, |r| json_answer(409, &everything_back(r)));
}

#[test]
fn a_server_error_that_echoes_the_request() {
    let phrase = "ошибка сервера — записано ли, неизвестно (HTTP 500)";
    tells_no_secrets(phrase, |r| json_answer(500, &everything_back(r)));
}

#[test]
fn a_refusal_that_echoes_the_words_as_plain_text() {
    let phrase = "сервер не принял запись (HTTP 400)";
    let body = format!("Bad value: {COMMENT}\npassword {PASSWORD}");
    tells_no_secrets(phrase, move |_| answer(400, "Content-Type: text/plain; charset=utf-8\r\n", &body));
}

#[test]
fn an_error_page_that_echoes_the_words() {
    // страница-трассировка: слова в ней экранированы, а в ошибку идёт её видимый текст — уже без экранирования и строк
    let phrase = "ошибка сервера — записано ли, неизвестно (HTTP 500)";
    let page = format!("<html><body><h1>Runtime Error</h1><pre>Comment = {}</pre><p>{}</p></body></html>", html(COMMENT), html(PASSWORD));
    tells_no_secrets(phrase, move |_| answer(500, HTML, &page));
}

#[test]
fn a_page_with_code_200_that_echoes_the_words() {
    let token = base64_of(&format!("me:{PASSWORD}"));
    let page = format!("<html><body><p>Вход</p><div>{}</div><p>Basic {token}</p></body></html>", html(COMMENT));
    tells_no_secrets("сервер вернул страницу вместо ответа API — записано ли, неизвестно", move |_| answer(200, HTML, &page));
}

#[test]
fn an_echo_with_escaped_letters() {
    // .NET пишет кириллицу экранированной
    let body = format!("{{\"Message\":\"bad\",\"Comment\":{}}}", ascii_json(COMMENT));
    tells_no_secrets("сервер не принял запись (HTTP 422)", move |_| json_answer(422, &body));
}

/// Ответ сервера с этими словами на этот комментарий: текст исхода и журнал.
fn replied(said: &str, body: &str) -> (String, String) {
    let body = json_answer(400, body);
    let server = Raw::acting(Act::Say(body));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    let log = Log::new(move |line| sink.lock().unwrap().push(line.to_string()));
    let outcome = Client::new(&server.url, "me", PASSWORD, LONG).with_log(log).change_task(ID, &comment(said));
    server.only();
    let log = lines.lock().unwrap().join("\n");
    (words(&outcome).to_string(), log)
}

#[test]
fn an_echo_is_known_across_line_breaks_and_backslashes() {
    let json = |said: &str| serde_json::json!({"Message": "bad", "Comment": said}).to_string();
    for (said, word) in [("Перезагрузите\nпринтер\nпожалуйста", "принтер"), ("C:@@temp@@new@@files готово", "files")]
    {
        let said = said.replace("@@", &char::from(92).to_string());
        let (why, log) = replied(&said, &json(&said));
        assert!(!why.contains(word) && !log.contains(word), "слова ответа повторены: {why}\n{log}");
    }
}

#[test]
fn an_ordinary_reason_is_shown_whatever_the_punctuation_of_the_comment() {
    let (why, log) = replied("Готово, проверьте. Спасибо!", r#"{"Message":"Заявка закрыта, изменить её нельзя. Код: 17."}"#);
    assert!(why.contains("изменить её нельзя"), "причина отказа — человеку: {why}");
    assert!(log.contains("изменить её нельзя"), "и в журнал: {log}");
}

#[test]
fn a_password_hidden_in_the_escapes_of_a_page() {
    // пароль со знаками html: в странице его не узнать, а в её видимом тексте он уже целиком
    let password = "p&ss<ворд>";
    let page = format!("<html><body>login failed: {}</body></html>", html(password));
    let (outcome, _) = echoed(move |_| answer(500, HTML, &page), password);
    assert!(words(&outcome).starts_with("ошибка сервера — записано ли, неизвестно (HTTP 500)"), "{outcome:?}");
    assert!(!words(&outcome).contains(password), "пароль в тексте ошибки: {outcome:?}");
}

#[test]
fn a_redirect_that_carries_the_password() {
    let to = format!("Location: /login/{}?comment=x\r\n", base64_of(&format!("me:{PASSWORD}")));
    let (outcome, _) = echoed(move |_| answer(302, &to, ""), PASSWORD);
    let expected = "сервер переадресовал запись на /login/*** — похоже, на страницу входа; записано ли, неизвестно";
    assert_eq!(outcome, Outcome::Unknown(expected.into()));
}

#[test]
fn a_one_word_comment_does_not_blot_out_our_own_words() {
    // комментарий «запись»: из ответа сервера его убрать можно, а из нашей фразы — нельзя: по ней человек решает, отправлять ли снова
    let server = Raw::acting(Act::Say(json_answer(400, "{\"Message\":\"no\"}")));
    let outcome = client(&server.url, LONG).change_task(ID, &comment("запись"));
    let expected = "сервер не принял запись (HTTP 400):\n{\"Message\":\"no\"}";
    assert_eq!(outcome, Outcome::Refused { why: expected.into(), conflict: false });
}

// ---------------------------------------------------------------------------------------------------------------------
// 5. Закрытый клиент
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_closed_client_writes_nothing() {
    // Интрасервис выключили или сменили учётную запись: начатое не уходит
    let server = Raw::acting(Act::Say(json_answer(200, "{}")));
    let c = client(&server.url, LONG);
    c.close();
    let outcome = c.change_task(ID, &comment("слово"));
    assert_eq!(outcome, Outcome::Refused { why: "Интрасервис выключен".into(), conflict: false });
    assert_eq!(server.counts(), (0, 0), "сервер ничего не видел");
}

#[test]
fn closed_while_the_server_was_answering_is_still_told_as_it_was() {
    // запрос уже ушёл и принят: «не записано» после `close` было бы неправдой, и человек отправил бы второй раз
    let (arrived, wait) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let (arrived, released) = (Mutex::new(arrived), Mutex::new(released));
    let server = Raw::new(move |mut stream, connection, got| {
        let Some(request) = read_request(&mut stream, connection) else { return };
        got.lock().unwrap().push(request);
        let _ = arrived.lock().unwrap().send(());
        let _ = released.lock().unwrap().recv_timeout(LONG);
        say(&mut stream, &json_answer(200, "{}"));
    });
    let c = Arc::new(client(&server.url, LONG));
    let writer = thread::spawn({
        let c = c.clone();
        move || c.change_task(ID, &comment("слово"))
    });
    let reached = wait.recv_timeout(Duration::from_secs(10)).is_ok();
    c.close();
    let _ = release.send(());
    let outcome = writer.join().unwrap();
    assert!(reached, "запрос до сервера не дошёл: {outcome:?}");
    assert_eq!(outcome, Outcome::Done);
    server.only();
}

// ---------------------------------------------------------------------------------------------------------------------
// Заявка с правами (`GetTaskWithRightsAsync`) — чтение: сторож серверов ниже запись не пропустил бы
// ---------------------------------------------------------------------------------------------------------------------

fn paths(seen: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    seen.lock().unwrap().clone()
}

const WITH_RIGHTS: &str = "/api/task/700001?include=status,usertaskrights";
const PLAIN: &str = "/api/task/700001?include=status";

/// Живая карточка с этими правами вместо `"Rights":null`.
fn card(rights: &str) -> String {
    common::LIVE.replace("\"Rights\":null", &format!("\"Rights\":{rights}"))
}

#[test]
fn the_ticket_with_its_rights() {
    let (url, seen) = serve_paths(|_| Reply::json(&card(r#"{"ToStatuses":[{"Id":29,"Name":"Выполнена"},{"Id":46}]}"#)));
    let (task, to) = client(&url, LONG).get_task_with_rights(ID).expect("карточка читается");
    assert_eq!((task.id, task.status_id, task.changed_text.as_deref()), (ID, Some(28), Some(CHANGED)));
    assert_eq!(to, Some(vec![29, 46]));
    assert_eq!(paths(&seen), [WITH_RIGHTS], "одним запросом");
}

#[test]
fn no_way_out_is_not_the_same_as_unknown_rights() {
    // пустой список — переводить некуда; прав не прислали — решит сервер при записи
    let (url, _) = serve_paths(|_| Reply::json(&card(r#"{"ToStatuses":[]}"#)));
    assert_eq!(client(&url, LONG).get_task_with_rights(ID).map(|(_, to)| to), Ok(Some(vec![])));
    let (url, _) = serve_paths(|_| Reply::json(common::LIVE));
    assert_eq!(client(&url, LONG).get_task_with_rights(ID).map(|(_, to)| to), Ok(None));
}

#[test]
fn a_server_that_does_not_know_rights_still_gives_the_ticket() {
    // 400 на include — снова, без прав
    let (url, seen) =
        serve_paths(|path| if path == WITH_RIGHTS { Reply::new(400, "text/plain", "include") } else { Reply::json(common::LIVE) });
    let (task, to) = client(&url, LONG).get_task_with_rights(ID).expect("карточка читается и без прав");
    assert_eq!((task.id, to), (ID, None));
    assert_eq!(paths(&seen), [WITH_RIGHTS, PLAIN]);
}

#[test]
fn a_ticket_that_cannot_be_read_even_without_rights() {
    let (url, seen) = serve_paths(|path| Reply::new(if path == WITH_RIGHTS { 400 } else { 404 }, "text/plain", ""));
    assert_eq!(client(&url, LONG).get_task_with_rights(ID), Err("заявка не найдена (HTTP 404)".into()), "ошибка — второго чтения");
    assert_eq!(paths(&seen), [WITH_RIGHTS, PLAIN]);
}

#[test]
fn any_other_failure_is_told_at_once() {
    let mut wrong = Vec::new();
    for (code, expected) in [(403, "нет доступа (HTTP 403)"), (404, "заявка не найдена (HTTP 404)"), (500, "ошибка сервера (HTTP 500)")]
    {
        let (url, seen) = serve_paths(move |_| Reply::new(code, "text/plain", ""));
        let read = client(&url, LONG).get_task_with_rights(ID);
        if read != Err(expected.into()) || paths(&seen) != [WITH_RIGHTS] {
            wrong.push(format!("{code}: {read:?}, запросы {:?}", paths(&seen)));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_answer_that_is_not_a_ticket_is_an_error() {
    let (url, seen) = serve_paths(|_| Reply::json("{\"Message\":\"не то\"}"));
    assert_eq!(client(&url, LONG).get_task_with_rights(ID), Err("непонятный ответ сервера:\n{\"Message\":\"не то\"}".into()));
    assert_eq!(paths(&seen), [WITH_RIGHTS]);
}

// ---------------------------------------------------------------------------------------------------------------------
// Сторож поддельных серверов (`common::guard`)
// ---------------------------------------------------------------------------------------------------------------------

/// `PUT` мимо клиента: сторожу всё равно, кто его послал. Возвращает ответ целиком.
fn put(url: &str, path: &str, body: &str) -> String {
    let address = url.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = TcpStream::connect(address).unwrap();
    write!(stream, "PUT {path} HTTP/1.1\r\nHost: {address}\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut reply = String::new();
    let _ = stream.read_to_string(&mut reply);
    reply
}

const PROBE: &str = "TB_WRITE_GUARD_PROBE";

/// Подопытный для трёх проверок ниже: они запускают его отдельной программой, где падать можно. Сам по себе ничего не делает.
#[test]
fn probe() {
    let Ok(mode) = std::env::var(PROBE) else { return };
    let (how, server) = mode.split_once(' ').unwrap();
    let url = match server {
        "route" => route(|_| Reply::json("{}")).0,
        "route_parallel" => route_parallel(|_| Reply::json("{}")).0,
        "serve_paths" => serve_paths(|_| Reply::json("{}")).0,
        "serve" => serve(200, "application/json", "{}", Duration::ZERO).0,
        "files" => common::files::serve().url,
        other => panic!("нет такого сервера: {other}"),
    };
    if how == "allowed" {
        writes(&url, |_| Reply::json("{}"));
    }
    let reply = put(&url, "/api/task/5", "{\"StatusId\":29}");
    println!("ответ: {}", reply.lines().next().unwrap_or(""));
    if how == "waiting" {
        common::window::wait(Duration::ZERO);
    }
}

/// Запустить подопытного: кончился ли он успехом и что сказал.
fn probed(mode: &str) -> (bool, String) {
    let mut program = std::process::Command::new(std::env::current_exe().unwrap());
    let out = program.args(["--exact", "probe", "--nocapture"]).env(PROBE, mode).output().unwrap();
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

const SERVERS: [&str; 5] = ["route", "route_parallel", "serve_paths", "serve", "files"];

#[test]
fn a_write_nobody_allowed_fails_the_run() {
    // проверка о записи не знает и сама зелёная — программа проверок всё равно красная и называет, кто и что послал
    for server in SERVERS {
        let (ok, text) = probed(&format!("unnoticed {server}"));
        let told = text.contains("ответ: HTTP/1.1 405") && text.contains("probe: PUT /api/task/5 {\"StatusId\":29}");
        assert!(!ok && told, "{server}: успех {ok}\n{text}");
    }
}

#[test]
fn a_window_that_writes_fails_at_the_next_wait() {
    let (ok, text) = probed("waiting serve_paths");
    assert!(!ok && text.contains("test probe ... FAILED") && text.contains("PUT /api/task/5"), "успех {ok}\n{text}");
}

#[test]
fn an_allowed_write_is_no_failure() {
    for server in SERVERS {
        let (ok, text) = probed(&format!("allowed {server}"));
        assert!(ok && text.contains("ответ: HTTP/1.1 200"), "{server}: успех {ok}\n{text}");
    }
}

#[test]
fn an_allowed_write_is_recorded_whole() {
    let (url, seen) = serve_paths(|_| Reply::json(common::LIVE));
    let written = writes(&url, |w| Reply::new(409, "text/plain", format!("{} {}", w.method, w.path)));
    let _ = client(&url, LONG).get_task(5);
    let reply = put(&url, "/api/task/5", "{\"Comment\":\"слово\"}");
    assert!(reply.starts_with("HTTP/1.1 409 ") && reply.ends_with("PUT /api/task/5"), "отвечает то, что велела проверка: {reply}");
    let written: Vec<Written> = written.lock().unwrap().clone();
    let brief: Vec<_> = written.iter().map(|w| (w.method.as_str(), w.path.as_str(), w.body.as_str())).collect();
    assert_eq!(brief, [("PUT", "/api/task/5", "{\"Comment\":\"слово\"}")]);
    assert!(written[0].head.contains("Content-Length: "), "и голова: {}", written[0].head);
    assert_eq!(paths(&seen), ["/api/task/5?include=status", "PUT /api/task/5"], "в журнале сервера — среди остальных запросов");
}

/// Все файлы кода под `folder`: путь от `src/` и текст без строк-комментариев.
fn sources(folder: &std::path::Path) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.extend(sources(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            let code: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
            let name = path.strip_prefix(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap();
            all.push((name.to_string_lossy().replace('\\', "/"), code.join("\n")));
        }
    }
    all
}

/// Сторож видит только свои серверы, а код виден весь: менять заявку вправе одна форма ответа, а запрос не-`GET` есть в одном файле. Новое место
/// записи — сперва сюда, и это решение пользователя (AGENTS.md, «Lines nobody crosses»).
#[test]
fn only_the_reply_form_writes_and_only_one_file_can() {
    let code = sources(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")));
    assert!(code.len() > 50, "проверка сама: код прочитан, файлов {}", code.len());
    let having = |marks: &[&str]| -> Vec<&str> {
        let mut files: Vec<&str> =
            code.iter().filter(|(_, text)| marks.iter().any(|m| text.contains(m))).map(|(name, _)| name.as_str()).collect();
        files.sort_unstable();
        files
    };
    let callers = having(&[".change_task("]);
    assert!(callers.iter().all(|f| *f == "app/reply.rs"), "заявку меняет не только форма ответа: {callers:?}");
    // `.put(` бывает и у своих вещей: у клиента HTTP перед ним — агент
    let methods =
        ["agent.put(", ".post(", "agent.patch(", "agent.delete(", "ureq::put", "ureq::post", "ureq::patch", "ureq::delete", "Method::P"];
    // второй — вопрос системе маркировки (1.16.0): `POST`, который ничего не пишет; что он такой один — `tests/marking.rs`
    assert_eq!(having(&methods), ["intraservice/write.rs", "marking.rs"], "запрос не-GET — только запись и вопрос о маркировке");
    // и клиент HTTP — только там, где его уже знают: новый агент — новое место, откуда что-то уходит
    let agents = having(&["ureq::Agent", "agent("]);
    // `update/install.rs` — файл выпуска с GitHub, по кнопке «Обновить» (1.22.0, одобрено пользователем 2026-12-31)
    let known = ["intraservice/mod.rs", "intraservice/write.rs", "marking.rs", "update.rs", "update/install.rs"];
    assert_eq!(agents, known, "кто ходит в сеть");
}
