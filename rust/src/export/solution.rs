//! Чем заявку решили (1.9.0): последний ответ часто — «заявка актуальна?» или «закрыта в связи с отсутствием обратной связи», а дело сказано раньше.

use super::{begin, inert, mask, one_line, read};
use crate::rules::{fold, same_name};
use crate::words::words;
use std::collections::HashSet;
use std::sync::LazyLock;

/// Дежурные слова: из них одних ответ ничего не говорит. Приветствий и «пожалуйста» здесь нет — их уже не считает `words`.
#[rustfmt::skip]
const STOCK: &str = "заявка заявку обращение задача вопрос проблема помощь актуально закрыть закрываю закрываем закрою закрывать закрыл закрыта закрыто \
    завершить связь отсутствие обратной ответ решена решен решить решение решилась можно можем могу может можете остались остался создать создайте \
    новую хорошей хорошего смены вечера дня утро ночи доброго привет приветствую коллега коллеги всегда большое благодарю готово проверьте проверить \
    проверь проверяйте пробуйте пробуй попробуйте попробовать сейчас теперь просьба да так ок хорошо понял принято работа работает взял взяла взята \
    взять выполнено выполнена выполнить сделано сделал исправлено жду ждем ожидаю ожидаем информация если что еще нужно необходимо вас вам вы все \
    всего такой наблюдается требуется";
/// Просьбы: предложение с такой ничего о решении не говорит, что бы в нём ни стояло («напишите номер кабинета»).
#[rustfmt::skip]
const ASKING: &str = "напишите напиши пришлите пришли уточните уточни уточнить сообщите сообщи подскажите подскажи приложите приложи скажите скажи \
    позовите созвонитесь";
/// Робот Интрасервиса, как он подписан в истории.
const ROBOT: &str = "IntraService";
/// Столько слов по делу должно быть в прежнем ответе: у него, в отличие от последнего, нет разговора вокруг.
const ENOUGH: usize = 2;

static STOCK_WORDS: LazyLock<HashSet<String>> = LazyLock::new(|| words(STOCK).into_iter().collect());
static ASKING_WORDS: LazyLock<HashSet<String>> = LazyLock::new(|| words(ASKING).into_iter().collect());

/// Сколько в ответе разных слов по делу: без вопросов, просьб и дежурных слов.
fn substance(text: &str) -> usize {
    let whole = one_line(text);
    if whole.starts_with("Пользователь ") && whole.trim_end_matches('.').ends_with(" согласовал заявку") {
        return 0; // запись о согласовании: её пишет сервер от имени согласовавшего
    }
    let said = text.split_inclusive(['.', '!', '?', '\n']).filter(|sentence| !sentence.ends_with('?')).map(words);
    said.filter(|s| !s.iter().any(|w| ASKING_WORDS.contains(w)))
        .flatten()
        .filter(|w| !STOCK_WORDS.contains(w))
        .collect::<HashSet<_>>()
        .len()
}

/// Ответ по существу — для таблицы (`tickets.csv`): `closing` — чем закрыли, как в свойствах файла. Он и есть ответ, если в нём есть дело; нет —
/// последний до него публичный ответ с делом, не инициатора и не робота. Не нашлось — пусто. `file` — текст файла заявки: спрашивается, только если нужен.
pub fn solution(closing: &str, file: impl FnOnce() -> Option<String>) -> String {
    if closing.is_empty() || substance(closing) > 0 {
        return closing.to_string();
    }
    let Some(file) = file() else { return String::new() };
    let creator = read::prop(&file, "creator");
    let comments = read::comments(&file);
    let is_closing = |c: &read::Comment| !c.internal && inert(&begin(&mask(&one_line(&c.text)))) == closing;
    let end = comments.iter().rposition(is_closing).unwrap_or(comments.len());
    // в свойствах строки склеены, и «Обновил драйвер⏎Всё работает?» там — один вопрос; в файле она как написана
    if comments.get(end).is_some_and(|c| substance(&c.text) > 0) {
        return closing.to_string();
    }
    let earlier = comments[..end].iter().rev().find(|c| {
        let robot = fold(&c.author) == fold(ROBOT);
        !c.internal && !robot && !same_name(&c.author, &creator) && substance(&c.text) >= ENOUGH
    });
    // как и ответ, которым закрыли: одна строка из нескольких может сложить «пароль: x» — скрывается ещё раз
    earlier.map_or(String::new(), |c| inert(&begin(&mask(&one_line(&c.text)))))
}
