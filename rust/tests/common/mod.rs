//! Общее для проверок: поддельный сервер Интрасервиса на loopback.

#![allow(dead_code)]

pub mod base;
pub mod files;
pub mod index_kit;
pub mod window;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, Once};
use std::thread;
use std::time::Duration;

/// Живая карточка (2026-10-12, обезличена) — тот же образец, что в `HttpIntraserviceClient.SelfCheck`.
pub const LIVE: &str = r#"{"Priorities":null,"Rights":null,"TaskTypeSettings":null,"Services":null,"Statuses":null,"Task":{"Categories":null,"CategoryIds":null,"Changed":"2026-08-27T15:54:43.460865","Created":"2026-08-07T10:15:08.408534","Creator":"Петрова Анна","Description":"строка 1\r\nстрока 2","ExecutorGroup":null,"ExecutorGroupId":null,"ExecutorIds":"11, 12","Executors":"Иванов И. И., Сидоров С. С.","Id":700001,"Name":"Склад: удалить задания","ResolutionDateFact":"2026-08-24T17:07:00","ServiceCode":"005","ServiceId":844,"ServiceName":"Приложение на ТСД","ServicePath":"840|844|","StatusId":28,"StatusIsFinal":true,"StatusName":"Закрыта","Type":"Запрос на обслуживание","TypeId":1009},"TaskType":null,"Users":null}"#;

/// Живая история (2026-10-02, обезличена): две смены статуса и два комментария, свежие сверху.
pub const LIVE_LIFE: &str = r#"{"TaskLifetimes":[{"Comments":"Добрый день! \r\nда, свяжусь.","IsPublic":true,"Date":"2026-10-02T14:07:07.241319","EditorId":26512,"Editor":"Сидорова Мария Ивановна"},{"Comments":"<p>Не могли бы вы связаться с поставщиком?</p>","IsPublic":false,"Date":"2026-10-02T14:02:22.482802","EditorId":40800,"Editor":"Иванов Иван Иванович","StatusId":46},{"Date":"2026-10-02T14:02:02.137104","EditorId":33736,"Editor":"Кузнецова Ольга Петровна","StatusId":38},{"Date":"2026-10-02T14:00:48.041767","EditorId":40800,"Editor":"Иванов Иван Иванович","StatusId":31}],"Statuses":[{"Id":31,"Name":"Открыта"},{"Id":38,"Name":"Передана исполнителю"},{"Id":46,"Name":"Ожидание ответа пользователя"}],"Paginator":{"Count":4,"Page":1,"PageCount":1,"PageSize":50,"CountOnPage":4,"HasNextPage":null}}"#;

/// Разметка окон текстом — для того, чего в живом окне не увидеть (меню значка, имя элемента): все файлы `ui/`, доска последней.
pub fn markup() -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).collect();
    files.retain(|f| f.extension().is_some_and(|e| e == "slint"));
    files.sort_by_key(|f| (f.ends_with("board.slint"), f.clone()));
    files.iter().map(|f| std::fs::read_to_string(f).unwrap()).collect::<Vec<_>>().join("\n")
}

/// Компонент разметки целиком: от `component <имя>` до его закрывающей скобки в начале строки.
#[track_caller]
pub fn component(name: &str) -> String {
    let all = markup();
    let at = all.find(&format!("component {name} inherits ")).unwrap_or_else(|| panic!("в ui/ нет компонента {name}"));
    let end = all[at..].find("\n}").unwrap_or_else(|| panic!("у {name} нет конца"));
    all[at..at + end + 2].to_string()
}

pub fn base64_of(s: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(s.as_bytes())
}

/// Ответ поддельного сервера. `sent` — сколько байт тела отдать и замолчать (соединение висит открытым), None — всё тело.
pub struct Reply {
    pub code: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub delay: Duration,
    pub sent: Option<usize>,
    /// Отдав `sent` байт, закрыть соединение (обрыв), а не молчать.
    pub hang_up: bool,
    pub location: Option<String>,
}

impl Reply {
    pub fn new(code: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Reply {
        Reply {
            code,
            content_type: content_type.into(),
            body: body.into(),
            delay: Duration::ZERO,
            sent: None,
            hang_up: false,
            location: None,
        }
    }

    pub fn json(body: &str) -> Reply {
        Reply::new(200, "application/json; charset=utf-8", body)
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Сторож: программа пишет в Интрасервис только там, где проверка это разрешила
// ---------------------------------------------------------------------------------------------------------------------

/// Запись, дошедшая до поддельного сервера: любой запрос, кроме `GET`, — голова и тело, как пришли.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub method: String,
    pub path: String,
    pub head: String,
    pub body: String,
}

type Accept = Arc<dyn Fn(&Written) -> Reply + Send + Sync>;

/// Сторож одного поддельного сервера (`guard`). Пока проверка не разрешила запись (`writes`), любой не-`GET` — 405, строка в `REFUSED`
/// и красная проверка: окна падают на ближайшем ожидании (`no_writes` в `window`), остальные — в конце программы проверок (`at_exit`).
pub struct Guard {
    /// Проверка, что подняла сервер (libtest называет её поток её именем).
    test: String,
    accept: Mutex<Option<Accept>>,
    written: Arc<Mutex<Vec<Written>>>,
}

/// Сторожа всех серверов программы по адресу «127.0.0.1:порт»: по нему `writes` находит свой.
static GUARDS: Mutex<Vec<(String, Arc<Guard>)>> = Mutex::new(Vec::new());
/// Записи, которых никто не разрешал: чья проверка и что послали.
static REFUSED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

unsafe extern "C" {
    fn atexit(call: extern "C" fn()) -> i32;
}

/// Последнее слово программы проверок: была запись, которую никто не разрешал, — она кончается аварией, даже если libtest уже сказал «ok»
/// (своего «в конце проверки» у него нет, а паника из деструктора потока оборвала бы и соседние проверки).
/// ponytail: запись, посланная самым последним действием программы, может не успеть дойти — ждём её 50 мс и не дольше.
extern "C" fn at_exit() {
    thread::sleep(Duration::from_millis(50));
    let refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    if !refused.is_empty() {
        eprintln!("\nЗАПИСЬ В ИНТРАСЕРВИС, КОТОРУЮ НИКТО НЕ РАЗРЕШАЛ:");
        refused.iter().for_each(|(test, what)| eprintln!("  проверка {test}: {what}"));
        std::process::abort();
    }
}

/// Поставить сторожа серверу `listener`. Своему серверу проверки — так же: сторож при создании, `turned_away` — прочитав голову запроса.
pub fn guard(listener: &TcpListener) -> Arc<Guard> {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| assert_eq!(unsafe { atexit(at_exit) }, 0, "сторож записи не встал"));
    let test = thread::current().name().unwrap_or("?").to_string();
    let guard = Arc::new(Guard { test, accept: Mutex::default(), written: Arc::default() });
    GUARDS.lock().unwrap().push((listener.local_addr().unwrap().to_string(), guard.clone()));
    guard
}

/// Разрешить запись серверу `url` (любому из этого модуля): на каждую `answer` решает, что ответить. Возвращает сами записи по порядку; в
/// журнале сервера (`seen`) запись стоит среди остальных запросов — у серверов с одними путями строкой «PUT /api/task/5».
pub fn writes(url: &str, answer: impl Fn(&Written) -> Reply + Send + Sync + 'static) -> Arc<Mutex<Vec<Written>>> {
    let at = url.trim_start_matches("http://").split('/').next().unwrap_or_default();
    let guard = GUARDS.lock().unwrap().iter().find(|(address, _)| address == at).map(|(_, guard)| guard.clone());
    let guard = guard.unwrap_or_else(|| panic!("у сервера {url} нет сторожа"));
    *guard.accept.lock().unwrap() = Some(Arc::new(answer));
    guard.written.clone()
}

/// Упасть, если эта проверка послала запись серверу, который её не разрешал.
#[track_caller]
pub fn no_writes() {
    let test = thread::current().name().unwrap_or("?").to_string();
    let mine: Vec<String> = REFUSED.lock().unwrap().iter().filter(|(owner, _)| *owner == test).map(|(_, what)| what.clone()).collect();
    assert!(mine.is_empty(), "запись в Интрасервис, которую никто не разрешал: {mine:?}");
}

impl Guard {
    /// Что ответить на запись: чего решила проверка, а не разрешала — 405.
    fn answer(&self, written: Written) -> Reply {
        let accept = self.accept.lock().unwrap().clone();
        match accept {
            Some(accept) => {
                self.written.lock().unwrap().push(written.clone());
                accept(&written)
            }
            None => {
                let what = format!("{} {} {}", written.method, written.path, written.body);
                REFUSED.lock().unwrap().push((self.test.clone(), what));
                Reply::new(405, "text/plain; charset=utf-8", "этому серверу запись не разрешали")
            }
        }
    }

    /// Для сервера, который разбирает запросы сам: голова прочитана; если это запись — ответить за него (true) и больше ничего не делать.
    pub fn turned_away(&self, stream: &mut TcpStream, head: &str) -> bool {
        let Some(written) = written(stream, head) else { return false };
        send(stream, self.answer(written));
        true
    }
}

/// Запись, если в голове запроса не `GET` (пустая голова — соединение без запроса); тело дочитывается по Content-Length.
fn written(stream: &mut TcpStream, head: &str) -> Option<Written> {
    let mut words = head.split(' ');
    let method = words.next().filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("GET"))?.to_string();
    Some(Written { method, path: words.next().unwrap_or("").to_string(), head: head.to_string(), body: body_of(stream, head) })
}

/// Тело запроса — по Content-Length; не дошло целиком — пусто.
fn body_of(stream: &mut TcpStream, head: &str) -> String {
    let length = head
        .lines()
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    let got = stream.read_exact(&mut body).map_or(0, |_| length);
    String::from_utf8_lossy(&body[..got]).into_owned()
}

/// Поддельный сервер с маршрутами: `answer` получает путь запроса (с параметрами) и решает, что ответить. Заголовки
/// каждого запроса записываются по порядку. Запросы — по одному: следующий ждёт, пока не ответят на прошлый. Как и все серверы этого
/// модуля, запись (не `GET`) он принимает, только если её разрешили (`writes`), — `answer` её не видит.
pub fn route(answer: impl Fn(&str) -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (seen2, guard) = (seen.clone(), guard(&listener));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            reply_to(stream, &answer, &seen2, false, &guard);
        }
    });
    (url, seen)
}

/// То же, но каждый запрос — в своём потоке: ответ, который `answer` придержал, не задерживает остальные.
pub fn route_parallel(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    parallel(answer, false)
}

/// Сервер окон: потоки на соединение, как `route_parallel`, но в `seen` — только пути запросов, в порядке прихода.
pub fn serve_paths(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    parallel(answer, true)
}

fn parallel(answer: impl Fn(&str) -> Reply + Send + Sync + 'static, paths_only: bool) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (seen2, answer, guard) = (seen.clone(), Arc::new(answer), guard(&listener));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let (answer, seen, guard) = (answer.clone(), seen2.clone(), guard.clone());
            thread::spawn(move || reply_to(stream, &*answer, &seen, paths_only, &guard));
        }
    });
    (url, seen)
}

/// Один запрос: заголовки и тело (как пришли: голова, пустая строка, тело) — в `seen`, ответ — какой решил `answer`, а на запись — сторож.
/// `paths_only` — записать только путь запроса (окна проверяют по нему, что и когда читалось); у записи — с методом.
fn reply_to(mut stream: TcpStream, answer: &dyn Fn(&str) -> Reply, seen: &Mutex<Vec<String>>, paths_only: bool, guard: &Guard) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or("").to_string();
    let written = written(&mut stream, &head);
    seen.lock().unwrap().push(match &written {
        Some(w) if paths_only => format!("{} {}", w.method, w.path),
        Some(w) => format!("{head}{}", w.body),
        None if paths_only => path.clone(),
        None => head,
    });
    let reply = match written {
        Some(written) => guard.answer(written),
        None => answer(&path),
    };
    send(&mut stream, reply);
}

/// Отдать ответ: с задержкой, целиком, частью и обрывом или частью и молчанием — как велит `reply`.
fn send(stream: &mut TcpStream, reply: Reply) {
    thread::sleep(reply.delay);
    let reason = match reply.code {
        200 => "OK",
        302 => "Found",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let location = reply.location.as_deref().map(|l| format!("Location: {l}\r\n")).unwrap_or_default();
    let _ = write!(
        stream,
        "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n",
        reply.code,
        reply.content_type,
        reply.body.len()
    );
    match reply.sent {
        None => {
            let _ = stream.write_all(&reply.body);
        }
        Some(n) if reply.hang_up => {
            let _ = stream.write_all(&reply.body[..n]);
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        Some(n) => {
            let _ = stream.write_all(&reply.body[..n]);
            let _ = stream.flush();
            // замолчало, не закрыв соединение: срок клиента истечёт раньше
            let stream = stream.try_clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(10));
                drop(stream);
            });
        }
    }
}

/// Поддельный сервер: на каждый запрос — один и тот же ответ. `delay` — молчать перед ответом.
pub fn serve(code: u16, content_type: &str, body: &str, delay: Duration) -> (String, Arc<Mutex<Vec<String>>>) {
    let (ct, body) = (content_type.to_string(), body.to_string());
    route(move |_| {
        let mut r = Reply::new(code, &ct, body.clone());
        r.delay = delay;
        if code == 302 {
            r.location = Some("/Account/Login".into());
        }
        r
    })
}

/// Образец `StoreCheck` (TicketBoard.SelfCheck/StoreCheck.cs): `tickets.json` в нынешних именах, все поля заполнены.
pub const STORE_SAMPLE: &str = r#"
[
  {
    "Id": "9b2f6c1e-0000-4000-8000-000000000001",
    "CreatedAt": "2026-09-01T10:00:00+03:00",
    "Title": "Принтер не печатает",
    "Url": "https://hd/Task/View/702180",
    "Description": "с утра",
    "Priority": "High",
    "Status": "Waiting",
    "StatusChangedAt": "2026-09-02T11:00:00+03:00",
    "CompletedAt": "2026-09-03T12:00:00+03:00",
    "IntraserviceId": 702180,
    "ExternalStatus": "Закрыта",
    "LastSyncAt": "2026-09-04T13:00:00+03:00",
    "KeptOpenStatus": "Закрыта",
    "Creator": "Петрова А.",
    "CreatorPhone": "+7 900 000-00-00",
    "CreatorEmail": "petrova@example.ru",
    "Executors": "Я Сам, Сидоров С.",
    "ExecutorGroup": "Вторая линия",
    "CreatorPosition": "Бухгалтер",
    "CreatorCompany": "ООО Ромашка",
    "Service": "Почта",
    "TaskType": "Инцидент",
    "Categories": "Печать, Картриджи",
    "Assets": "Принтер HP",
    "Files": [ { "Id": 900101, "Name": "экран.png" }, { "Id": 900102, "Name": null } ],
    "CommentsCheckedFor": "2026-09-05T14:00:00+03:00",
    "CommentsSeenAt": "2026-09-05T14:00:01+03:00",
    "UnreadComments": 3,
    "AssignedToMe": false,
    "Notes": [ { "Id": "9b2f6c1e-0000-4000-8000-000000000002", "CreatedAt": "2026-09-06T15:00:00+03:00", "Text": "позвонить" } ]
  }
]
"#;

/// Таблица сверки `tests/parity/<name>.tsv`: входы и ответ кода C# на них (последняя ячейка). Ответы пишет и сверяет с
/// самим кодом C# `TicketBoard.SelfCheck` (область `parity`), так что образец не расходится с приложением. Возвращает
/// строки таблицы — номер строки файла и ячейки уже без экранирования.
pub fn parity(name: &str) -> Vec<(usize, Vec<String>)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/parity").join(format!("{name}.tsv"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let rows: Vec<_> = text
        .split('\n')
        .enumerate()
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(i, line)| (i + 1, line.split('\t').map(|cell| parity_cell(cell, name, i + 1)).collect()))
        .collect();
    assert!(!rows.is_empty(), "{name}.tsv: строк нет");
    rows
}

/// Ячейка таблицы сверки без экранирования: обратная черта и за ней `\\`, `t`, `n`, `r` или `u` с четырьмя цифрами.
fn parity_cell(cell: &str, name: &str, line: usize) -> String {
    let bad = || -> ! { panic!("{name}.tsv, строка {line}: ячейка не читается: «{cell}»") };
    let mut units: Vec<u16> = Vec::new();
    let mut chars = cell.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            units.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        }
        match chars.next() {
            Some('\\') => units.push('\\' as u16),
            Some('t') => units.push('\t' as u16),
            Some('n') => units.push('\n' as u16),
            Some('r') => units.push('\r' as u16),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u16::from_str_radix(&hex, 16) {
                    Ok(unit) if hex.len() == 4 => units.push(unit),
                    _ => bad(),
                }
            }
            _ => bad(),
        }
    }
    String::from_utf16(&units).unwrap_or_else(|_| bad())
}

/// Строки таблицы сверки, на которых ответ `answer(входы)` не совпал с ответом кода C#, — все сразу, чтобы первая не
/// прятала остальные. Пусто — перенос отвечает как C# на каждой строке.
pub fn parity_mismatches(name: &str, answer: impl Fn(&[String]) -> String) -> Vec<String> {
    parity(name)
        .into_iter()
        .filter_map(|(line, cells)| {
            let (expected, inputs) = cells.split_last().expect("в строке есть ячейки");
            let got = answer(inputs);
            (got != *expected).then(|| format!("{name}.tsv, строка {line}: входы {inputs:?}\n   здесь: {got}\n   C#:    {expected}"))
        })
        .collect()
}
