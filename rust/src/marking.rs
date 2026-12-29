//! Маркировка (1.16.0): номера заказов, упаковок и кодов в тексте заявки, один вопрос системе маркировки и сводка её ответа.
//! Пока — заготовка: подписи есть, поведения нет.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Сколько ждём ответ целиком: от соединения до последнего байта.
pub const TIMEOUT: Duration = Duration::ZERO;

/// Номер из заявки, уже приведённый к виду, в котором его знает сервер.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Number {
    Order(String),
    Package(String),
    Code(String),
}

/// Номера в тексте — по порядку, без повторов.
pub fn numbers(_text: &str) -> Vec<Number> {
    Vec::new()
}

/// Сколько упаковок и кодов внутри упаковки, на любой глубине.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    pub packages: usize,
    pub codes: usize,
}

/// Ответ системы маркировки, посчитанный.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// Слова сервера, если он ответил ими, а не данными: одна строка, не больше 500 знаков.
    pub said: String,
    pub order: Option<String>,
    pub date: Option<String>,
    pub goods: usize,
    pub packages: HashMap<String, Inside>,
    pub codes: HashSet<String>,
    /// Коды, которые не прочитались: в счёт идут, искать в них нечего.
    pub unread: usize,
}

/// Разобрать ответ.
pub fn answer(_bytes: &[u8]) -> Result<Answer, String> {
    Err(String::new())
}

/// Сводка: что в ответе и есть ли в нём упаковки и коды заявки.
pub fn summary(_asked: &Number, _answer: &Answer, _ticket: &[Number]) -> String {
    String::new()
}

/// Кто спрашивает систему маркировки.
pub struct Client;

impl Client {
    pub fn new(_url: &str, _login: &str, _password: &str) -> Client {
        Client
    }

    /// Только проверки сокращают срок.
    pub fn with_timeout(self, _timeout: Duration) -> Client {
        self
    }

    /// Спросить о заказе или упаковке: байты ответа.
    pub fn ask(&self, _number: &Number) -> Result<Vec<u8>, String> {
        Err(String::new())
    }

    /// Тот же запрос без номеров: верны ли адрес и пароль; возвращает слова сервера.
    pub fn check(&self) -> Result<String, String> {
        Err(String::new())
    }
}
