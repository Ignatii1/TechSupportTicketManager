//! Запись в Интрасервис (1.14.0): одно изменение заявки — один `PUT`. Не повторяется никогда: повтор чтения безвреден, повтор записи — второй
//! такой же комментарий.

use super::{Client, Task};
use std::time::Duration;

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

impl Client {
    /// Изменить заявку. Ровно один запрос.
    pub fn change_task(&self, _id: i32, _change: &Change) -> Outcome {
        Outcome::Refused { why: "заготовка".into(), conflict: false } // заготовка Р1
    }

    /// Заявка и статусы, в которые её можно перевести; None — сервер прав не дал: решит при записи.
    pub fn get_task_with_rights(&self, _id: i32) -> Result<(Task, Option<Vec<i32>>), String> {
        Err("заготовка".into()) // заготовка Р1
    }

    /// Только проверки сокращают срок ответа на запись.
    pub fn with_write_timeout(self, _timeout: Duration) -> Client {
        self // заготовка Р1
    }
}
