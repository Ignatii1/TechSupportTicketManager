//! Вышла ли новая версия (карточка U1): что уходит на GitHub, что принимается из его ответа и какой адрес программа вправе
//! потом открыть в браузере. Сервер — поддельный, на loopback; интернет не нужен ни одной проверке.
//!
//! Отказ проверяется рядом с годным ответом того же вида: «ничего» от функции, которая всегда молчит, — не ответ.

mod common;

use common::{Reply, route};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::intraservice::Date;
use ticketboard::update::{ANSWER_TIME, Release, check, check_within, due, newer};

/// Всё, что программа вправе открыть, начинается так.
const PAGES: &str = "https://github.com/Ignatii1/TechSupportTicketManager/releases/";
const PAGE: &str = "https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0";
/// Слова из тела ответа: в тексте ошибки (он идёт в errors.log) их быть не должно.
const SECRET: &str = "СЛОВА-ИЗ-ОТВЕТА";
const BODY_LIMIT: usize = 256 * 1024;

/// Ответ GitHub о последнем выпуске, сокращённый: чужие `html_url` и `url` — у автора и файлов, в описании — кавычки,
/// эмодзи, переводы строк и подделка под поле ответа.
const GITHUB: &str = r###"{
  "url": "https://api.github.com/repos/Ignatii1/TechSupportTicketManager/releases/271828182",
  "assets_url": "https://api.github.com/repos/Ignatii1/TechSupportTicketManager/releases/271828182/assets",
  "upload_url": "https://uploads.github.com/repos/Ignatii1/TechSupportTicketManager/releases/271828182/assets{?name,label}",
  "author": {
    "login": "github-actions[bot]",
    "id": 41898282,
    "html_url": "https://github.com/apps/github-actions",
    "type": "Bot",
    "site_admin": false
  },
  "html_url": "https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0",
  "id": 271828182,
  "node_id": "RE_kwDOPabcdc4QM9zW",
  "tag_name": "v1.12.0",
  "target_commitish": "main",
  "name": "v1.12.0 — «слова на картинках»",
  "draft": false,
  "immutable": false,
  "prerelease": false,
  "created_at": "2027-01-14T09:12:44Z",
  "published_at": "2027-01-14T09:31:02Z",
  "assets": [
    {
      "url": "https://api.github.com/repos/Ignatii1/TechSupportTicketManager/releases/assets/314159265",
      "id": 314159265,
      "name": "TicketBoard.exe",
      "label": "",
      "content_type": "application/octet-stream",
      "state": "uploaded",
      "size": 9437184,
      "download_count": 1,
      "browser_download_url": "https://github.com/Ignatii1/TechSupportTicketManager/releases/download/v1.12.0/TicketBoard.exe"
    }
  ],
  "tarball_url": "https://api.github.com/repos/Ignatii1/TechSupportTicketManager/tarball/v1.12.0",
  "zipball_url": "https://api.github.com/repos/Ignatii1/TechSupportTicketManager/zipball/v1.12.0",
  "body": "## Что нового 🎉\r\n\r\n- «Ctrl+K» находит слова с картинок 🖼\r\n- исправлено: \"C:\\Заявки\\\" открывалась дважды\r\n\r\n\"tag_name\": \"v9.9.9\", \"html_url\": \"https://evil.example/\""
}"###;

// ---------------------------------------------------------------------------------------------------------------------
// Общее
// ---------------------------------------------------------------------------------------------------------------------

/// Ответ о выпуске с этой меткой и этим адресом страницы.
fn answer(tag: impl Into<Value>, url: impl Into<Value>) -> String {
    json!({"tag_name": tag.into(), "html_url": url.into(), "draft": false, "prerelease": false, "body": SECRET}).to_string()
}

/// Ответ о выпуске с этой меткой и его собственной страницей.
fn of(tag: &str) -> String {
    answer(tag, format!("{PAGES}tag/{tag}"))
}

fn good() -> String {
    of("v1.12.0")
}

fn release() -> Release {
    Release { version: "1.12.0".into(), url: PAGE.into(), exe: None }
}

/// Адреса страницы, с которыми вышло не то: `true` — выпуск с этим самым адресом, `false` — ничего.
fn wrong_pages(rows: &[(&str, bool)]) -> String {
    let mut wrong = Vec::new();
    for (url, open) in rows {
        let got = newer(&answer("v1.12.0", *url), "1.11.0").map(|r| r.url);
        if got.as_deref() != open.then_some(*url) {
            let shown: String = url.chars().take(160).collect();
            let what = if *open {
                "годный адрес не принят"
            } else {
                "адрес принят, а открывать его нельзя"
            };
            wrong.push(format!("{what}: {shown:?}"));
        }
    }
    wrong.join("\n")
}

/// Поддельный сервер (`common::route`): его адрес — без «/» на конце, как у боевого.
fn server(reply: impl Fn(&str) -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let (url, seen) = route(reply);
    (url.trim_end_matches('/').to_string(), seen)
}

/// Сервер из сырого сокета: прочёл запрос, записал его — дальше `script` пишет что и когда хочет; вернулся — соединение
/// закрыто. Каждое соединение — в своём потоке.
fn raw(script: impl Fn(&mut TcpStream) + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (seen2, script) = (seen.clone(), Arc::new(script));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let (seen, script) = (seen2.clone(), script.clone());
            thread::spawn(move || {
                let _ = stream.set_nodelay(true);
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                    head.push(byte[0]);
                }
                seen.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
                script(&mut stream);
                let _ = stream.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    (api, seen)
}

/// Молчать, пока клиент сам не закроет соединение.
fn hold(stream: &mut TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut sink = [0u8; 64];
    while stream.read(&mut sink).is_ok_and(|n| n > 0) {}
}

/// Слать `piece` раз в 30 мс, пока клиент не уйдёт.
fn trickle(stream: &mut TcpStream, piece: &[u8]) {
    while stream.write_all(piece).and_then(|_| stream.flush()).is_ok() {
        thread::sleep(Duration::from_millis(30));
    }
}

fn head(length: usize) -> String {
    format!("HTTP/1.1 200 OK\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
}

/// Вопрос со сроком `limit`: ответ и сколько ждали. Не вернулся и через 5 с после срока — срок не соблюдается.
fn ask_within(api: &str, limit: Duration) -> (Result<Option<Release>, String>, Duration) {
    let (tx, rx) = mpsc::channel();
    let (api, start) = (api.to_string(), Instant::now());
    thread::spawn(move || tx.send(check_within(&api, "1.11.0", limit)));
    let got =
        rx.recv_timeout(limit + Duration::from_secs(5)).unwrap_or_else(|_| panic!("срок {limit:?} вышел 5 с назад, а вопрос не кончился"));
    (got, start.elapsed())
}

/// Что не так с ответом-отказом: нужен `Err` — одна короткая русская строка, где есть `reason` и нет слов сервера.
fn not_a_refusal(got: &Result<Option<Release>, String>, reason: &str) -> Option<String> {
    let text = match got {
        Ok(r) => return Some(format!("ждали отказ, вышло {r:?}")),
        Err(text) => text,
    };
    let russian = text.chars().any(|c| ('а'..='я').contains(&c.to_lowercase().next().unwrap_or(c)));
    let mut wrong = Vec::new();
    if !russian {
        wrong.push("не по-русски".to_string());
    }
    if !text.contains(reason) {
        wrong.push(format!("нет причины «{reason}»"));
    }
    if text.contains(SECRET) || text.contains("203.0.113.7") || text.contains("evil.example") {
        wrong.push("в тексте слова сервера".to_string());
    }
    if text.contains(['\r', '\n']) || text.chars().count() > 200 {
        wrong.push("не одна короткая строка".to_string());
    }
    (!wrong.is_empty()).then(|| format!("{}: «{}»", wrong.join(", "), text.chars().take(300).collect::<String>()))
}

/// Отказ после пришедшего ответа: журнал не должен говорить, будто ответа не было.
fn not_a_bad_answer(got: &Result<Option<Release>, String>, reason: &str) -> Option<String> {
    not_a_refusal(got, reason)
        .or_else(|| got.as_ref().err().filter(|t| t.contains("нет ответа")).map(|t| format!("ответ был, а в тексте — что нет: «{t}»")))
}

// ---------------------------------------------------------------------------------------------------------------------
// Версии
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_real_answer_of_github_gives_the_release() {
    assert_eq!(newer(GITHUB, "1.11.0"), Some(release()), "выпуск из ответа GitHub");
}

#[test]
fn versions_are_compared_as_numbers() {
    let rows = [
        // метка последнего выпуска, наша версия, новее ли
        ("v1.12.0", "1.11.0", true),
        ("v1.11.1", "1.11.0", true),
        ("v2.0.0", "1.11.0", true),
        ("v1.10.0", "1.9.0", true),
        ("v1.11.10", "1.11.9", true),
        ("v10.0.0", "9.0.0", true),
        ("v2.0.0", "1.99.99", true),
        ("v1.12.0", "1.11.9", true),
        ("v1.11.0", "1.11.0", false),
        ("v1.10.0", "1.11.0", false),
        ("v1.11.0", "1.11.1", false),
        ("v1.9.0", "1.10.0", false),
        ("v1.11.9", "1.11.10", false),
        ("v9.0.0", "10.0.0", false),
        ("v1.99.99", "2.0.0", false),
        ("v1.11.9", "1.12.0", false),
        ("v0.26.1", "1.11.0", false),
    ];
    let mut wrong = Vec::new();
    for (tag, current, is_newer) in rows {
        let got = newer(&of(tag), current).map(|r| r.version);
        let want = is_newer.then(|| tag[1..].to_string());
        if got != want {
            wrong.push(format!("{tag} против {current}: ждали {want:?}, вышло {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "новее ли выпуск:\n{}", wrong.join("\n"));
}

#[test]
fn only_a_tag_of_three_numbers_is_a_version() {
    assert_eq!(newer(&good(), "1.11.0"), Some(release()), "метка «v» и три числа — версия");
    let odd = [
        "rust-1.12.0",
        "rust-v1.12.0",
        "v1.12",
        "v1",
        "v",
        "",
        "v1.12.0-beta",
        "v1.12.0+build",
        "v1.12.0rc1",
        "v1.12.0.1",
        "v1.12.0.",
        "v1..0",
        "v.1.12.0",
        "1.12.0",
        "V1.12.0",
        "vv1.12.0",
        " v1.12.0",
        "v1.12.0 ",
        "v1.12.0\n",
        "v1. 12.0",
        "v1,12,0",
        // разбор числа в Rust знак берёт, а версия — нет
        "v+1.12.0",
        "v1.+12.0",
        "v1.-12.0",
        "v2.0.0x",
        "v0x2.0.0",
        "v1.１２.0",
        "v1.99999999999999999999.0",
        "v99999999999999999999.0.0",
        "v1.12.99999999999999999999",
        "последняя",
    ];
    let wrong: Vec<String> = odd
        .iter()
        // страница — и годная, и своя: отказ должен быть из-за метки, а не из-за адреса
        .filter_map(|tag| {
            newer(&answer(*tag, PAGE), "1.11.0")
                .or_else(|| newer(&of(tag), "1.11.0"))
                .map(|r| format!("{tag:?} — это не версия, а вышло {:?}", r.version))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_draft_and_a_prerelease_are_not_news() {
    let mut wrong = Vec::new();
    for (extra, news) in [
        (json!({"draft": false, "prerelease": false}), true),
        (json!({"draft": true, "prerelease": false}), false),
        (json!({"draft": false, "prerelease": true}), false),
        (json!({"draft": true, "prerelease": true}), false),
        // полей нет — значит, не черновик и не предварительный: таким выпуск делает только `true`
        (json!({}), true),
    ] {
        let mut body = extra.clone();
        body["tag_name"] = "v1.12.0".into();
        body["html_url"] = PAGE.into();
        let got = newer(&body.to_string(), "1.11.0");
        if got != news.then(release) {
            wrong.push(format!("{extra}: вышло {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "черновик и предварительный выпуск — не новость:\n{}", wrong.join("\n"));
}

// ---------------------------------------------------------------------------------------------------------------------
// Адрес страницы: его программа отдаст Windows (ShellExecute). Не тот — выпуска как будто нет
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_page_of_another_place_is_not_taken() {
    let wrong = wrong_pages(&[
        (PAGE, true),
        // не https и не адрес страницы
        ("http://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("//github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("file:///C:/Windows/System32/calc.exe", false),
        (r"C:\Windows\System32\calc.exe", false),
        (r"\\evil.example\share\TicketBoard.exe", false),
        ("calc.exe", false),
        ("javascript:alert(1)", false),
        // другой сервер
        ("https://evil.example/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://github.com.evil.example/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://evil.example/https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://evil.example/?to=https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://api.github.com/repos/Ignatii1/TechSupportTicketManager/releases/271828182", false),
        // «і» — кириллицей
        ("https://gіthub.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        // имя, пароль и порт перед «/»: настоящий сервер — после «@»
        ("https://github.com@evil.example/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://github.com:443@evil.example/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://me:p@github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://github.com:8443/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        // GitHub, да не наши выпуски
        ("https://github.com/evil/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://github.com/Ignatii1/Other/releases/tag/v1.12.0", false),
        ("https://github.com/Ignatii1/TechSupportTicketManager/issues/1", false),
        ("https://github.com/Ignatii1/TechSupportTicketManager/releases", false),
        ("https://github.com/Ignatii1/TechSupportTicketManager/releases-evil/tag/v1.12.0", false),
        ("https://github.com/", false),
    ]);
    assert!(wrong.is_empty(), "адрес не страницы наших выпусков:\n{wrong}");
}

#[test]
fn a_page_in_other_letters_is_not_taken() {
    // GitHub отвечает ровно таким написанием, другое — не его ответ
    let wrong = wrong_pages(&[
        (PAGE, true),
        ("HTTPS://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://GitHub.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0", false),
        ("https://github.com/ignatii1/techsupportticketmanager/releases/tag/v1.12.0", false),
        ("https://github.com/Ignatii1/TechSupportTicketManager/Releases/tag/v1.12.0", false),
    ]);
    assert!(wrong.is_empty(), "другие буквы — другой адрес:\n{wrong}");
}

#[test]
fn a_page_that_climbs_out_of_the_releases_is_not_taken() {
    // начало верное, а браузер по «..» уйдёт выше; «%2e» для него — та же точка, обратная черта — та же «/»
    let out: Vec<String> = [
        "../../../other",
        "..",
        "tag/../../../../evil/repo/releases/tag/v1.12.0",
        "tag/v1.12.0/../../../../../evil/repo",
        "%2e%2e/%2e%2e/%2e%2e/evil/repo",
        "%2E%2E/%2E%2E/%2E%2E/evil/repo",
        ".%2e/%2e./../evil/repo",
        "..%2f..%2f..%2fevil/repo",
        r"..\..\..\evil\repo",
        r"tag\..\..\..\..\evil\repo",
    ]
    .iter()
    .map(|tail| format!("{PAGES}{tail}"))
    .collect();
    let mut rows = vec![(PAGE, true)];
    rows.extend(out.iter().map(|url| (url.as_str(), false)));
    let wrong = wrong_pages(&rows);
    assert!(wrong.is_empty(), "адрес уводит из выпусков:\n{wrong}");
}

#[test]
fn a_page_with_a_foreign_character_is_not_taken() {
    // пробел и кавычка делят командную строку браузера, на NUL строка Windows кончается, перевод строки и табуляцию браузер
    // выбрасывает («.<tab>.» — снова «..»), невидимые знаки и чужие буквы показывают не то, что откроется
    let mut rows = vec![(PAGE.to_string(), true)];
    for c in [' ', '\n', '\r', '\t', '\0', '\u{1b}', '\u{7f}', '"', '\'', '<', '>', '\\', '\u{a0}', '\u{2028}', '\u{200b}', '\u{202e}', 'я']
    {
        rows.push((format!("{PAGE}{c}"), false));
        rows.push((format!("{PAGES}tag/{c}v1.12.0"), false));
        rows.push((format!("{c}{PAGE}"), false));
    }
    rows.push((format!("{PAGE}\" --renderer-cmd-prefix=calc.exe \""), false));
    rows.push((format!("{PAGE}\r\nhttps://evil.example/"), false));
    rows.push((format!("{PAGES}.\t./.\t./.\t./evil/repo"), false));
    let rows: Vec<(&str, bool)> = rows.iter().map(|(url, open)| (url.as_str(), *open)).collect();
    let wrong = wrong_pages(&rows);
    assert!(wrong.is_empty(), "посторонний знак в адресе:\n{wrong}");
}

#[test]
fn a_very_long_page_is_not_taken() {
    // Windows и браузеры держат около 2 000 знаков; настоящий адрес — 73
    let (long, huge) = (format!("{PAGES}tag/{}", "a".repeat(3_000)), format!("{PAGES}tag/{}", "a".repeat(100_000)));
    let wrong = wrong_pages(&[(PAGE, true), (&long, false), (&huge, false)]);
    assert!(wrong.is_empty(), "очень длинный адрес:\n{wrong}");
}

#[test]
fn a_file_of_the_release_is_not_its_page() {
    // адрес под тем же началом, но по нему браузер скачает exe, а программа обещает ничего не скачивать
    let exe = format!("{PAGES}download/v1.12.0/TicketBoard.exe");
    let wrong = wrong_pages(&[(PAGE, true), (&exe, false)]);
    assert!(wrong.is_empty(), "файл вместо страницы:\n{wrong}");
}

#[test]
fn no_page_means_no_release() {
    let mut wrong = Vec::new();
    for (body, news) in [
        (json!({"tag_name": "v1.12.0", "html_url": PAGE}), true),
        (json!({"tag_name": "v1.12.0", "html_url": ""}), false),
        (json!({"tag_name": "v1.12.0"}), false),
        (json!({"tag_name": "v1.12.0", "html_url": null}), false),
        (json!({"tag_name": "v1.12.0", "html_url": 5}), false),
        (json!({"tag_name": "v1.12.0", "html_url": [PAGE]}), false),
        // адрес есть, но не у выпуска, а у его автора и файла
        (json!({"tag_name": "v1.12.0", "author": {"html_url": PAGE}, "assets": [{"html_url": PAGE}]}), false),
    ] {
        let got = newer(&body.to_string(), "1.11.0");
        if got != news.then(release) {
            wrong.push(format!("{body}: вышло {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "без адреса страницы открывать нечего:\n{}", wrong.join("\n"));
}

// ---------------------------------------------------------------------------------------------------------------------
// Запрос: всё, что уходит с компьютера
// ---------------------------------------------------------------------------------------------------------------------

/// Что в запросе лишнее, пропущено или не то. Своих заголовков два; `Host`, `Accept-Encoding` и `Connection` дописывает
/// библиотека; любого другого быть не должно, как бы он ни назывался.
fn wrong_request(request: &str, api: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut lines = request.trim_end_matches("\r\n").split("\r\n");
    let first = lines.next().unwrap_or_default();
    if first != "GET /repos/Ignatii1/TechSupportTicketManager/releases/latest HTTP/1.1" {
        wrong.push(format!("первая строка: {first:?}"));
    }
    let headers: Vec<(String, &str)> =
        lines.map(|l| l.split_once(':').unwrap_or((l, ""))).map(|(name, value)| (name.to_ascii_lowercase(), value.trim())).collect();
    let host = api.trim_start_matches("http://");
    for (name, want) in [("accept", "application/vnd.github+json"), ("user-agent", "TicketBoard"), ("host", host)] {
        let got: Vec<&str> = headers.iter().filter(|(n, _)| n == name).map(|(_, v)| *v).collect();
        if got != [want] {
            wrong.push(format!("{name}: ждали один «{want}», ушло {got:?}"));
        }
    }
    for (name, value) in &headers {
        if !["accept", "user-agent", "host", "accept-encoding", "connection"].contains(&name.as_str()) {
            wrong.push(format!("лишний заголовок {name}: {value}"));
        }
    }
    wrong
}

#[test]
fn the_request_says_nothing_about_the_user() {
    let (api, seen) = server(|_| Reply::json(&good()));
    // своя версия — приметная: в запросе её быть не должно
    let got = check(&api, "1.7.65");
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "один вопрос — один запрос; ответ: {got:?}");
    let wrong = wrong_request(&seen[0], &api);
    assert!(wrong.is_empty(), "{}\nзапрос целиком:\n{}", wrong.join("\n"), seen[0]);
    assert!(!seen[0].contains("1.7.65"), "в запросе — версия программы:\n{}", seen[0]);
}

#[test]
fn the_second_question_is_the_same_bytes() {
    // сервер метит спросившего (cookie, ETag) — во второй раз метка к нему не возвращается
    let (api, seen) = raw(|s| {
        let body = good();
        let marks = "Set-Cookie: sid=12345; Path=/\r\nETag: \"abc\"\r\nLast-Modified: Thu, 14 Jan 2027 09:31:02 GMT\r\n";
        let _ = write!(s, "{}{body}", head(body.len()).replace("Connection:", &format!("{marks}Connection:")));
    });
    let got = [check(&api, "1.11.0"), check(&api, "1.11.0")];
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "два вопроса — два запроса; ответы: {got:?}");
    assert_eq!(seen[1], seen[0], "второй запрос отличается от первого");
}

// ---------------------------------------------------------------------------------------------------------------------
// Ответ сервера
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_newer_release_comes_from_the_server() {
    let (api, _) = server(|_| Reply::json(GITHUB));
    assert_eq!(check(&api, "1.11.0"), Ok(Some(release())), "выпуск новее нашего");
}

#[test]
fn an_answer_without_news_is_not_an_error() {
    let mut wrong = Vec::new();
    for (what, body) in [
        ("та же версия", of("v1.11.0")),
        ("старее нашей", of("v1.10.0")),
        ("не версия", of("rust-1.12.0")),
        ("черновик", json!({"tag_name": "v1.12.0", "html_url": PAGE, "draft": true, "prerelease": false}).to_string()),
        ("предварительный", json!({"tag_name": "v1.12.0", "html_url": PAGE, "draft": false, "prerelease": true}).to_string()),
        ("чужой адрес", answer("v1.12.0", "https://evil.example/")),
        ("без адреса", json!({"tag_name": "v1.12.0"}).to_string()),
        ("без полей", "{}".to_string()),
    ] {
        let (api, seen) = server(move |_| Reply::json(&body));
        let got = check(&api, "1.11.0");
        let requests = seen.lock().unwrap().len();
        if got != Ok(None) || requests != 1 {
            wrong.push(format!("{what}: {got:?}, запросов {requests}"));
        }
    }
    assert!(wrong.is_empty(), "ответ понятен, нового нет — это не ошибка:\n{}", wrong.join("\n"));
}

#[test]
fn a_refusal_names_the_code_and_nothing_of_the_answer() {
    // тело — как у GitHub при исчерпанных 60 запросах в час (в нём адрес пользователя), да ещё с годным выпуском
    let mut wrong = Vec::new();
    for code in [400, 401, 403, 404, 429, 500, 502, 503] {
        let mut body: Value = serde_json::from_str(&good()).unwrap();
        body["message"] = format!("API rate limit exceeded for 203.0.113.7. {SECRET}").into();
        let (api, seen) = server(move |_| Reply::new(code, "application/json; charset=utf-8", body.to_string()));
        let got = check(&api, "1.11.0");
        let requests = seen.lock().unwrap().len();
        wrong.extend(not_a_bad_answer(&got, &format!("HTTP {code}")).map(|w| format!("{code}: {w}")));
        if requests != 1 {
            wrong.push(format!("{code}: запросов {requests}, а не один: отказ не повторяют"));
        }
    }
    assert!(wrong.is_empty(), "отказ сервера:\n{}", wrong.join("\n"));
}

#[test]
fn a_redirect_is_not_followed() {
    let mut wrong = Vec::new();
    for code in [301, 302, 303, 307, 308] {
        let (other, others) = server(|_| Reply::json(&good()));
        let (api, seen) = server(move |_| {
            let mut r = Reply::new(code, "application/json", good());
            r.location = Some(format!("{other}/repos/Ignatii1/TechSupportTicketManager/releases/latest"));
            r
        });
        let got = check(&api, "1.11.0");
        let (here, there) = (seen.lock().unwrap().len(), others.lock().unwrap().len());
        wrong.extend(not_a_bad_answer(&got, &format!("HTTP {code}")).map(|w| format!("{code}: {w}")));
        if (here, there) != (1, 0) {
            wrong.push(format!("{code}: запросов {here}, на другой сервер — {there}"));
        }
    }
    assert!(wrong.is_empty(), "переадресация — отказ, другой сервер о нас не узнаёт:\n{}", wrong.join("\n"));
}

#[test]
fn a_redirect_on_the_same_server_is_not_followed_either() {
    // так GitHub отвечает, когда репозиторий переименован; и ответ 3xx без адреса
    let mut wrong = Vec::new();
    for location in [Some("/repositories/271828/releases/latest"), None] {
        let (api, seen) = server(move |path| {
            if path.starts_with("/repositories/") {
                return Reply::json(&good());
            }
            let mut r = Reply::new(301, "application/json", good());
            r.location = location.map(String::from);
            r
        });
        let got = check(&api, "1.11.0");
        let requests = seen.lock().unwrap().len();
        wrong.extend(not_a_bad_answer(&got, "HTTP 301").map(|w| format!("{location:?}: {w}")));
        if requests != 1 {
            wrong.push(format!("{location:?}: запросов {requests}, а не один"));
        }
    }
    assert!(wrong.is_empty(), "переадресация на тот же сервер:\n{}", wrong.join("\n"));
}

#[test]
fn a_broken_answer_is_an_error_without_its_words() {
    let whole = good();
    let mut wrong = Vec::new();
    for (what, body) in [
        ("пусто", String::new()),
        ("одни пробелы", " \r\n ".to_string()),
        ("страница входа в сеть", format!("<!DOCTYPE html><html><body>{SECRET}</body></html>")),
        ("просто слова", SECRET.to_string()),
        ("оборван", whole[..whole.len() - 1].to_string()),
        ("хвост после ответа", format!("{whole} {SECRET}")),
        ("два ответа подряд", format!("{whole}{whole}")),
        ("одни скобки", "[".repeat(100_000)),
    ] {
        if let Some(r) = newer(&body, "1.11.0") {
            wrong.push(format!("{what}: из негодного ответа вышел выпуск {r:?}"));
        }
        let (api, seen) = server(move |_| Reply::json(&body));
        let got = check(&api, "1.11.0");
        let requests = seen.lock().unwrap().len();
        wrong.extend(not_a_bad_answer(&got, "").map(|w| format!("{what}: {w}")));
        if requests != 1 {
            wrong.push(format!("{what}: запросов {requests}, а не один"));
        }
    }
    assert!(wrong.is_empty(), "негодный ответ:\n{}", wrong.join("\n"));
}

#[test]
fn a_field_of_another_kind_gives_nothing_and_leaks_nothing() {
    // разборщик JSON любит назвать в ошибке само значение; ошибка это или «нового нет» — не важно, важно, что не выпуск
    let mut wrong = Vec::new();
    for (body, news) in [
        (json!({"tag_name": "v1.12.0", "html_url": PAGE, "draft": false, "prerelease": false}), true),
        (json!({"tag_name": {"слова": SECRET}, "html_url": PAGE}), false),
        (json!({"tag_name": 1.12, "html_url": PAGE, "body": SECRET}), false),
        (json!({"tag_name": null, "html_url": PAGE, "body": SECRET}), false),
        (json!({"tag_name": "v1.12.0", "html_url": {"слова": SECRET}}), false),
        (json!([SECRET]), false),
        (json!(SECRET), false),
        (json!(null), false),
        (json!([{"tag_name": "v1.12.0", "html_url": PAGE}]), false),
    ] {
        let text = body.to_string();
        let (api, _) = server(move |_| Reply::json(&text));
        let ok = match check(&api, "1.11.0") {
            Ok(got) => got == news.then(release),
            Err(text) => !news && !text.is_empty() && !text.contains(SECRET),
        };
        if !ok {
            wrong.push(format!("{body}: вышло {:?}", check(&api, "1.11.0")));
        }
    }
    assert!(wrong.is_empty(), "поле другого вида:\n{}", wrong.join("\n"));
}

/// Годный ответ, добитый пробелами до `size` байт: прочитай его кто наполовину — выпуск всё равно выйдет.
fn padded(size: usize) -> String {
    let body = good();
    let spaces = " ".repeat(size - body.len());
    body + &spaces
}

#[test]
fn an_answer_of_exactly_the_limit_is_read() {
    let (api, _) = server(|_| Reply::json(&padded(BODY_LIMIT)));
    assert_eq!(check(&api, "1.11.0"), Ok(Some(release())), "ровно 256 КБ — ещё можно");
}

#[test]
fn a_byte_over_the_limit_is_an_error() {
    let (api, _) = server(|_| Reply::json(&padded(BODY_LIMIT + 1)));
    assert_eq!(not_a_bad_answer(&check(&api, "1.11.0"), "256 КБ"), None, "на байт больше 256 КБ — отказ, а не начало ответа");
}

#[test]
fn an_endless_answer_is_dropped_at_the_limit() {
    // длина не названа, пробелам нет конца: 8 МБ сразу, дальше сервер ждёт. Кто читает всё — упрётся в срок, а не в предел
    let (api, _) = raw(|s| {
        let start = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}", good());
        let spaces = vec![b' '; 64 * 1024];
        let mut open = s.write_all(start.as_bytes()).is_ok();
        for _ in 0..128 {
            open = open && s.write_all(&spaces).is_ok();
        }
        if open {
            hold(s);
        }
    });
    let (got, _) = ask_within(&api, Duration::from_secs(2));
    assert_eq!(not_a_bad_answer(&got, "256 КБ"), None, "ответ без конца");
}

// ---------------------------------------------------------------------------------------------------------------------
// Срок и сеть
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_whole_answer_is_waited_for_ten_seconds() {
    assert_eq!(ANSWER_TIME, Duration::from_secs(10));
}

#[test]
fn a_slow_answer_in_time_is_read() {
    let (api, _) = raw(|s| {
        let body = good();
        for piece in [head(body.len()).as_bytes(), &body.as_bytes()[..40], &body.as_bytes()[40..]] {
            thread::sleep(Duration::from_millis(60));
            let _ = s.write_all(piece).and_then(|_| s.flush());
        }
    });
    let (got, _) = ask_within(&api, Duration::from_secs(8));
    assert_eq!(got, Ok(Some(release())), "ответ по кускам, но в срок");
}

#[test]
fn a_silent_server_is_left_when_the_time_is_out() {
    let limit = Duration::from_millis(300);
    let (api, seen) = raw(hold);
    let (got, took) = ask_within(&api, limit);
    assert_eq!(not_a_refusal(&got, "нет ответа"), None, "сервер принял запрос и молчит");
    assert!(took >= limit * 9 / 10, "ждали {took:?} вместо {limit:?}");
    assert_eq!(seen.lock().unwrap().len(), 1, "после срока запрос не повторяется");
}

#[test]
fn headers_that_never_end_are_left_when_the_time_is_out() {
    let (api, _) = raw(|s| {
        // один заголовок по букве: по строчке — ureq ушёл бы и без срока, у него предел на число заголовков
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nX-More: ");
        trickle(s, b"a");
    });
    let (got, _) = ask_within(&api, Duration::from_millis(300));
    assert_eq!(not_a_refusal(&got, "нет ответа"), None, "заголовки по букве без конца");
}

#[test]
fn a_body_that_never_ends_is_left_when_the_time_is_out() {
    // между байтами — 30 мс: срок на одно чтение тут не поможет, нужен на весь ответ
    let (api, _) = raw(|s| {
        let _ = write!(s, "{}{}", head(BODY_LIMIT - 1), good());
        trickle(s, b" ");
    });
    let (got, _) = ask_within(&api, Duration::from_millis(300));
    assert_eq!(not_a_refusal(&got, "нет ответа"), None, "тело по байту без конца");
}

#[test]
fn the_time_is_one_for_the_whole_answer() {
    // заголовки и тело порознь в срок укладываются, вместе — нет
    let (api, _) = raw(|s| {
        let body = good();
        for piece in [head(body.len()).as_bytes(), body.as_bytes()] {
            thread::sleep(Duration::from_millis(400));
            let _ = s.write_all(piece).and_then(|_| s.flush());
        }
        hold(s);
    });
    let (got, _) = ask_within(&api, Duration::from_millis(600));
    assert_eq!(not_a_refusal(&got, "нет ответа"), None, "срок — на весь ответ, а не на каждую его часть");
}

#[test]
fn no_network_is_said_so() {
    // порт 1 на своём же компьютере никто не слушает: соединение не состоится
    let got = check("http://127.0.0.1:1", "1.11.0");
    assert_eq!(not_a_refusal(&got, "нет ответа"), None, "сервера нет");
}

#[test]
fn a_connection_cut_short_is_an_error() {
    let mut wrong = Vec::new();
    let whole = good();
    let cut = format!("{}{}", head(whole.len()), &whole[..whole.find("https").unwrap()]);
    for (what, sent) in [
        ("закрыл, не ответив", String::new()),
        ("посреди заголовков", "HTTP/1.1 200 OK\r\nContent-Type: appli".to_string()),
        ("посреди тела", cut),
        ("ответил не по HTTP", format!("SSH-2.0-OpenSSH_9.6 {SECRET}\r\n\r\n")),
    ] {
        let (api, seen) = raw(move |s| {
            let _ = s.write_all(sent.as_bytes());
        });
        let (got, _) = ask_within(&api, Duration::from_secs(5));
        let requests = seen.lock().unwrap().len();
        wrong.extend(not_a_refusal(&got, "").map(|w| format!("{what}: {w}")));
        if requests != 1 {
            wrong.push(format!("{what}: запросов {requests}, а не один"));
        }
    }
    assert!(wrong.is_empty(), "соединение оборвалось:\n{}", wrong.join("\n"));
}

// ---------------------------------------------------------------------------------------------------------------------
// Раз в сутки
// ---------------------------------------------------------------------------------------------------------------------

fn at(text: &str) -> Date {
    Date::parse_from_rfc3339(text).unwrap()
}

#[test]
fn never_asked_means_it_is_time() {
    assert!(due(None, at("2026-12-24T10:00:00+03:00")), "ещё ни разу не спрашивали");
}

#[test]
fn it_is_time_again_after_a_day() {
    let last = at("2026-12-24T10:00:00+03:00");
    let mut wrong = Vec::new();
    for (now, want) in [
        ("2026-12-24T10:00:00+03:00", false),
        ("2026-12-24T23:59:59+03:00", false),
        // наступил другой день, но сутки не прошли
        ("2026-12-25T00:00:00+03:00", false),
        ("2026-12-25T09:00:00+03:00", false),
        ("2026-12-25T09:59:59.999+03:00", false),
        ("2026-12-25T10:00:00+03:00", true),
        ("2026-12-25T10:00:01+03:00", true),
        ("2027-02-01T08:00:00+03:00", true),
    ] {
        if due(Some(last), at(now)) != want {
            wrong.push(format!("спрашивали {last}, сейчас {now}: ждали {want}"));
        }
    }
    assert!(wrong.is_empty(), "раз в сутки:\n{}", wrong.join("\n"));
}

#[test]
fn a_day_is_counted_across_time_zones() {
    // ноутбук увезли в другой пояс: сутки — по прошедшему времени, а не по часам на стене
    let last = at("2026-12-24T10:00:00+03:00");
    assert!(due(Some(last), at("2026-12-25T09:00:00+02:00")), "прошли ровно сутки, хотя на часах 9");
    assert!(!due(Some(last), at("2026-12-25T10:00:00+05:00")), "на часах те же 10, а прошло 22 часа");
}

#[test]
fn a_clock_set_back_doesnt_silence_the_question() {
    // последний вопрос «в будущем»: иначе молчали бы, пока часы его не догонят
    let now = at("2026-12-24T10:00:00+03:00");
    let wrong: Vec<&str> =
        ["2026-12-24T10:00:01+03:00", "2026-12-24T12:00:00+03:00", "2031-01-01T00:00:00+03:00", "9999-12-31T23:59:59+00:00"]
            .into_iter()
            .filter(|last| !due(Some(at(last)), now))
            .collect();
    assert!(wrong.is_empty(), "часы перевели назад, а вопроса нет: прошлый {wrong:?}");
}
