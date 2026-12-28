//! Правила формы «Ответить…» (1.14.0): что на кнопке, что можно выбрать, изменилась ли заявка, пока писали, дошёл ли комментарий, куда встанет
//! карточка. Без окна и без сети.

use crate::board;
use crate::intraservice::{Change, Event, Status};
use crate::pages::Page;
use crate::rules::ClosedNames;

/// То, что человек набрал.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub text: String,
    /// Внутренний — увидят только сотрудники.
    pub internal: bool,
    /// Новый статус; None — не менять.
    pub status: Option<Status>,
}

/// Кнопка отправки: она и говорит, что будет.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub text: String,
    pub enabled: bool,
}

impl Form {
    /// Слова, как уйдут: без пробелов по краям, переводы строк — «\n».
    pub fn words(&self) -> String {
        String::new() // заготовка Р2
    }

    pub fn button(&self) -> Button {
        Button { text: String::new(), enabled: false } // заготовка Р2
    }

    /// Запрос; `changed` — от карточки, прочитанной перед отправкой.
    pub fn change(&self, _changed: Option<String>) -> Change {
        Change::default() // заготовка Р2
    }
}

/// В какие статусы перевести: частые — первыми, нынешнего нет. `allowed` None — сервер прав не дал.
pub fn choices(_directory: &[Status], _allowed: Option<&[i32]>, _current: Option<i32>) -> Vec<Status> {
    Vec::new() // заготовка Р2
}

/// Что стало другим в переписке, пока писали.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Nothing,
    /// Новые записи со словами — их места в свежей переписке.
    Records(Vec<usize>),
    /// Новые — только смены статуса без слов.
    StatusOnly(Vec<usize>),
    /// Новых нет, а прежние убраны или поправлены.
    Edited,
}

impl News {
    /// Почему не отправлено; пусто — новостей нет.
    pub fn words(&self) -> &'static str {
        "" // заготовка Р2
    }
}

pub fn news(_shown: &[Event], _fresh: &[Event]) -> News {
    News::Nothing // заготовка Р2
}

/// Есть ли в свежей переписке этот комментарий пользователя, которого до отправки не было. `me` — его имя.
pub fn arrived(_before: &[Event], _after: &[Event], _me: &str, _words: &str, _internal: bool) -> bool {
    false // заготовка Р2
}

/// Куда встанет карточка после смены статуса; None — где была.
pub fn column_after(_status: &str, _closed: &ClosedNames) -> Option<board::Status> {
    None // заготовка Р2
}

/// Какой статус предложить, когда карточку перенесли в эту колонку рукой: `on_move` — из настроек C# (`StatusOnMove`: номер и название); None — не
/// предлагать. `Err` — названный в настройках статус не с этого сервера: его имя.
pub fn offered(_column: board::Status, _on_move: Option<(i32, &str)>, _choices: &[Status]) -> Result<Option<Status>, String> {
    Ok(None) // заготовка Р2
}

/// «Что сказать заявителю» из разбора агента; нет — пусто.
pub fn hint(_answer: &Page) -> String {
    String::new() // заготовка Р2
}
