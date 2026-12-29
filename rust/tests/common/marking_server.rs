//! Поддельная система маркировки (1.16.0) — своя, не Интрасервис: `settings_marking`, `marking_app`, `marking_look`. Считает каждое соединение и
//! каждый запрос, отвечает, что велит проверка, и умеет придержать ответ. Адреса, номера и люди придуманы: репозиторий открыт.

#![allow(dead_code)]

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use ticketboard::marking::Client;
use ticketboard::settings::Settings;

pub const LOGIN: &str = "склад-чтение";
/// Кавычка, «&» и кириллица: каждый способ записи пароль бы исказил, а слово из него видно в любом.
pub const PASSWORD: &str = "p@ss\"ворд\"&<7>";
pub const PASSWORD_WORD: &str = "ворд";
pub const PATH: &str = "/base/hs/exchange/orders";
/// Дольше придержанный ответ не ждёт: проверка, которая заставила программу его дождаться, упадёт, а не повиснет.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// Так сервер говорит, что номера нет.
pub const NO_SUCH: &str = "Документ не найден на складе-образце";
/// Так он отвечает на запрос без номеров.
pub const NOT_FILLED: &str = "Номер в запросе не указан";

// ---------- номера ----------

pub const ORDER: &str = "АБ000123-ПРИХОД-26";
pub const OTHER: &str = "ВГ000456-ВОЗВРАТ-26";
pub const THIRD: &str = "WMS0000123456";

/// Номер упаковки: 00, 20 цифр и хвост.
pub fn pack(n: usize) -> String {
    format!("0024{n:018}Me1")
}

/// Код маркировки: 01, GTIN из учебного диапазона GS1 с верной контрольной цифрой, 21 и двадцать знаков; последние четыре — `1000 + n`.
pub fn code(n: usize) -> String {
    let code = format!("01{}21{n:06}xYz+b%EfG_{}", gtin(n), 1000 + n);
    assert_eq!(code.len(), 38, "проверка сама: в серийной части двадцать знаков");
    code
}

pub fn gtin(n: usize) -> String {
    let digits = format!("{:013}", 952_000_000_000 + n);
    let sum: u32 = digits.bytes().enumerate().map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 3 } else { 1 }).sum();
    format!("{digits}{}", (10 - sum % 10) % 10)
}

/// Слова, что есть только в самом ответе: видно их — ответ куда-то попал целиком.
pub const RAW: [&str; 3] = ["ОБРАЗЕЦ-КЛАДОВЩИК", "АРТ-0777", "Parts"];

/// Ответ о заказе: по товару на упаковку, в упаковке — её коды, в base64 и с криптохвостом.
pub fn data(order: &str, packed: &[(String, Vec<String>)]) -> String {
    let goods = packed.iter().map(|(number, codes)| {
        let codes: Vec<String> = codes.iter().map(|c| sent(c)).collect();
        json!({"Article": RAW[1], "Count": codes.len(), RAW[2]: [{"PckgNo": number, "markingCodes": codes}]})
    });
    json!({"OrderNo": order, "Keeper": RAW[0], "Date": "2026-12-01T10:20:30", "goods": goods.collect::<Vec<Value>>()}).to_string()
}

/// Код, как его пишет сервер.
pub fn sent(code: &str) -> String {
    STANDARD.encode(format!("{code}\x1d91EE11\x1d92q1w2e3r4"))
}

pub fn basic(login: &str, password: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{login}:{password}")))
}

// ---------- пароль в настройках: вместо DPAPI ----------

/// «Зашифрованный» пароль: ни сам он, ни его base64 в нём не видны.
pub fn locked(password: &str) -> String {
    STANDARD.encode(password.chars().rev().collect::<String>())
}

/// Чужой пароль: настройки перенесли с другого компьютера.
pub const FOREIGN: &str = "0J3QtSDQvNC+0LkA";
pub const CANNOT_OPEN: &str = "пароль сохранён другой учётной записью";

pub fn unlocked(stored: &str) -> Result<String, String> {
    if stored == FOREIGN {
        return Err(CANNOT_OPEN.into());
    }
    let bytes = STANDARD.decode(stored).map_err(|e| e.to_string())?;
    Ok(String::from_utf8(bytes).map_err(|e| e.to_string())?.chars().rev().collect())
}

/// Клиент из настроек — для `App::use_marking`.
pub fn maker(s: &Settings) -> Result<Client, String> {
    Ok(Client::new(&s.marking_url, &s.marking_login, &unlocked(&s.marking_password_protected)?))
}

// ---------- сервер ----------

/// Запрос, прочитанный до конца.
#[derive(Clone, Debug)]
pub struct Got {
    pub head: String,
    pub body: String,
}

impl Got {
    pub fn line(&self) -> &str {
        self.head.lines().next().unwrap_or("")
    }

    pub fn header(&self, name: &str) -> String {
        let found = self.head.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(name));
        found.map(|(_, v)| v.trim().to_string()).unwrap_or_default()
    }
}

/// Тело запроса об этом заказе и этой упаковке.
pub fn question(pallet: &str, order: &str) -> String {
    format!(r#"{{"PalletNumber":"{pallet}","OrderNo":"{order}","Quantity":0,"test":true}}"#)
}

#[derive(Clone)]
pub struct Marks {
    /// «127.0.0.1:порт».
    pub at: String,
    pub url: String,
    got: Arc<Mutex<Vec<Got>>>,
    connections: Arc<AtomicUsize>,
    /// Код и тело; None — закрыть соединение, не ответив.
    say: Arc<Mutex<Option<(u16, String)>>>,
    held: Arc<AtomicBool>,
    gave_up: Arc<AtomicBool>,
}

impl Marks {
    /// Отвечает словами «документ не найден», пока не велят другого.
    pub fn new() -> Marks {
        Marks::on("127.0.0.1")
    }

    /// На другом адресе этого же компьютера: для программы — другой сервер (127.0.0.2).
    pub fn on(host: &str) -> Marks {
        let listener = TcpListener::bind(format!("{host}:0")).unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let marks = Marks {
            url: format!("http://{at}{PATH}"),
            at,
            got: Arc::default(),
            connections: Arc::default(),
            say: Arc::new(Mutex::new(Some((400, NO_SUCH.into())))),
            held: Arc::default(),
            gave_up: Arc::default(),
        };
        let shared = marks.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                shared.connections.fetch_add(1, SeqCst);
                let shared = shared.clone();
                thread::spawn(move || shared.serve(stream));
            }
        });
        marks
    }

    fn serve(&self, mut stream: TcpStream) {
        let Some(got) = read_request(&mut stream) else { return };
        if got.line().starts_with("GET /fence") {
            self.connections.fetch_sub(1, SeqCst);
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            return;
        }
        self.got.lock().unwrap().push(got);
        let asked = Instant::now();
        while self.held.load(SeqCst) {
            if asked.elapsed() > PATIENCE {
                self.gave_up.store(true, SeqCst);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let Some((code, body)) = self.say.lock().unwrap().clone() else { return };
        let kind = if body.starts_with('{') { "application/json" } else { "text/plain" };
        let head = format!(
            "HTTP/1.1 {code} Status\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(&[head.as_bytes(), body.as_bytes()].concat());
    }

    /// Что отвечать теперь; придержанному запросу — тоже это.
    pub fn say(&self, code: u16, body: impl Into<String>) {
        *self.say.lock().unwrap() = Some((code, body.into()));
    }

    /// Обрывать соединение вместо ответа.
    pub fn hang_up(&self) {
        *self.say.lock().unwrap() = None;
    }

    /// Не отвечать, пока не `release`.
    pub fn hold(&self) {
        self.held.store(true, SeqCst);
    }

    pub fn release(&self) {
        self.held.store(false, SeqCst);
    }

    /// Придержанного ответа не дождались: он ушёл сам, по сроку.
    pub fn gave_up(&self) -> bool {
        self.gave_up.load(SeqCst)
    }

    /// Соединений и запросов. Кто послал запрос раньше этого вызова, тот уже посчитан: сперва круг до сервера по новому соединению.
    pub fn counts(&self) -> (usize, usize) {
        let mut stream = TcpStream::connect(&self.at).unwrap();
        stream.write_all(b"GET /fence HTTP/1.1\r\nContent-Length: 0\r\n\r\n").unwrap();
        let _ = stream.read_to_end(&mut Vec::new());
        let now = || (self.connections.load(SeqCst), self.got.lock().unwrap().len());
        // соединение принято, а запрос в нём ещё читается
        let until = Instant::now() + Duration::from_secs(2);
        while now().1 < now().0 && Instant::now() < until {
            thread::sleep(Duration::from_millis(2));
        }
        now()
    }

    /// Запрос дошёл (их стало `n`): до шести секунд.
    pub fn reached(&self, n: usize) -> bool {
        let until = Instant::now() + Duration::from_secs(6);
        while self.got.lock().unwrap().len() < n && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        self.got.lock().unwrap().len() >= n
    }

    pub fn requests(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }

    pub fn bodies(&self) -> Vec<String> {
        self.requests().into_iter().map(|got| got.body).collect()
    }
}

/// Запрос до конца тела; соединение кончилось раньше — None.
fn read_request(stream: &mut TcpStream) -> Option<Got> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if !stream.read(&mut byte).is_ok_and(|n| n == 1) {
            return None;
        }
        head.push(byte[0]);
    }
    let mut got = Got { head: String::from_utf8_lossy(&head).into_owned(), body: String::new() };
    let mut body = vec![0u8; got.header("content-length").parse().unwrap_or(0)];
    stream.read_exact(&mut body).ok()?;
    got.body = String::from_utf8_lossy(&body).into_owned();
    Some(got)
}
