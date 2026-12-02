//! Что автообновление говорит человеку (`NotifyChanges`, `Lines`, `Titles`, `Handovers`, `WhoNow`, `CommentLines`,
//! `OneLine`, `ShowAutoSyncState`): одно уведомление на заход и строка в заголовке доски.

use super::{Memory, News};
use crate::board::Board;
use crate::intraservice::User;
use crate::rules::ClosedNames;

/// Что сделать по щелчку на уведомлении: спросить, как F5, о закрытых (ключи и закрытые названия того захода) или
/// показать карточку (выбрать, открыть панель).
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    MoveClosed(Vec<String>, ClosedNames),
    Reveal(String),
}

/// Уведомление: заголовок, текст и действие по щелчку.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub title: String,
    pub text: String,
    pub click: Option<Click>,
}

/// Одно уведомление на заход (`NotifyChanges`): разделы по важности щелчка — закрытые, ответы инициаторов, новые
/// комментарии, снова открытые, переданные, новые; один раздел — его заголовок (для одной заявки — свой), несколько —
/// «Заявки — …» из кратких; щелчок — первое действие по порядку разделов. Новостей нет — None. Карточку, которой уже нет
/// на доске, пропускает. `closed` — закрытые названия захода (для щелчка по закрытым); `me` — себя в «кто теперь» не называем.
pub fn note(news: &News, board: &Board, closed: &ClosedNames, me: Option<&User>) -> Option<Note> {
    let _ = (news, board, closed, me);
    todo!("карточка 5-3")
}

/// До трёх строк и «…и ещё N» (`Lines`): у Windows под весь текст уведомления 255 знаков.
pub fn lines<T>(list: &[T], line: impl Fn(&T) -> String) -> String {
    let _ = (list, line);
    todo!("карточка 5-3")
}

/// Кто теперь на заявке (`WhoNow`): исполнители (и группа в скобках), а без них — группа; себя не называем; никого — «—».
pub fn who_now(executors: Option<&str>, group: Option<&str>, me: Option<&User>) -> String {
    let _ = (executors, group, me);
    todo!("карточка 5-3")
}

/// Текст одной строкой, не длиннее `max` (`OneLine`): пробелы и переводы строк подряд — один пробел; длиннее — первые `max`
/// единиц UTF-16 и «…».
pub fn one_line(s: &str, max: usize) -> String {
    let _ = (s, max);
    todo!("карточка 5-3")
}

/// Строка в заголовке доски (`ShowAutoSyncState`): «обновлено ЧЧ:ММ» и, если карточки закрыты в Интрасервисе и не в
/// «Готово» (`refresh::closed_to_move` по закрытым названиям захода), « · закрыты в Интрасервисе: N — F5»; последний заход
/// не удался — «не удалось обновить»; заходов ещё не было — пусто.
pub fn state_line(memory: &Memory, board: &Board) -> String {
    let _ = (memory, board);
    todo!("карточка 5-3")
}
