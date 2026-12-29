//! Правила формы «Ответить…» (1.14.0): что на кнопке, что можно выбрать, изменилась ли заявка, пока писали, дошёл ли комментарий, куда встанет
//! карточка. Без окна и без сети.

use crate::board;
use crate::intraservice::{Change, Event, Said, Status};
use crate::knowledge::short_name;
use crate::pages::Page;
use crate::rules::{ClosedNames, fold, same_name};

const WAITS: &str = "Ожидание ответа пользователя";
const DONE: &str = "Выполнена";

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
        self.text.replace("\r\n", "\n").trim().to_string()
    }

    pub fn button(&self) -> Button {
        let words = !self.words().is_empty();
        let to = if self.internal { "сотрудникам" } else { "заявителю" };
        let text = match &self.status {
            None if words => format!("Отправить {to}"),
            None => "Отправить".to_string(),
            Some(s) if words => format!("Отправить {to} и сменить статус на «{}»", s.name),
            Some(s) => format!("Сменить статус на «{}»", s.name),
        };
        let enabled = words || self.status.as_ref().is_some_and(|s| !s.is_comment_required);
        Button { text, enabled }
    }

    /// Запрос; `changed` — от карточки, прочитанной перед отправкой.
    pub fn change(&self, changed: Option<String>) -> Change {
        let text = self.words();
        // пустой комментарий не уходит: заявитель увидел бы пустую запись
        let comment = (!text.is_empty()).then_some(Said { text, internal: self.internal });
        Change { status_id: self.status.as_ref().map(|s| s.id), comment, changed }
    }
}

/// В какие статусы перевести: частые — первыми, нынешнего нет. `allowed` None — сервер прав не дал.
pub fn choices(directory: &[Status], allowed: Option<&[i32]>, current: Option<i32>) -> Vec<Status> {
    let mut out: Vec<Status> = Vec::new();
    for s in directory {
        if current != Some(s.id) && allowed.is_none_or(|a| a.contains(&s.id)) && !out.iter().any(|o| o.id == s.id) {
            out.push(s.clone());
        }
    }
    // сортировка устойчивая: остальные — как в справочнике
    out.sort_by_key(|s| [WAITS, DONE].iter().position(|n| fold(n) == fold(&s.name)).unwrap_or(2));
    out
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
        match self {
            News::Nothing => "",
            News::Records(_) => "Не отправлено: пока вы писали, в заявке появились новые записи.",
            News::StatusOnly(_) => "Не отправлено: пока вы писали, у заявки сменился статус.",
            News::Edited => "Не отправлено: пока вы писали, переписка изменилась.",
        }
    }
}

/// Та же запись: номеров у записей нет.
fn same(a: &Event, b: &Event) -> bool {
    (a.date, &a.author, a.is_public, &a.status, &a.comment) == (b.date, &b.author, b.is_public, &b.status, &b.comment)
}

fn has(events: &[Event], e: &Event) -> bool {
    events.iter().any(|o| same(o, e))
}

pub fn news(shown: &[Event], fresh: &[Event]) -> News {
    let gone: Vec<&Event> = shown.iter().filter(|e| !has(fresh, e)).collect();
    // время и автор пропавшей — это она же, поправленная, а не новая
    let new: Vec<usize> = (0..fresh.len())
        .filter(|&i| !has(shown, &fresh[i]) && !gone.iter().any(|g| (g.date, &g.author) == (fresh[i].date, &fresh[i].author)))
        .collect();
    let said: Vec<usize> = new.iter().copied().filter(|&i| fresh[i].comment.as_ref().is_some_and(|c| !c.trim().is_empty())).collect();
    if !said.is_empty() {
        News::Records(said)
    } else if !new.is_empty() {
        News::StatusOnly(new)
    } else if !gone.is_empty() {
        News::Edited
    } else {
        News::Nothing
    }
}

/// Есть ли в свежей переписке этот комментарий пользователя, которого до отправки не было. `me` — его имя.
pub fn arrived(before: &[Event], after: &[Event], me: &str, words: &str, internal: bool) -> bool {
    // сервер хранит разметку: пробелы и переводы строк возвращаются не те
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let sent = plain(words);
    !sent.is_empty()
        && after.iter().any(|e| {
            (me.trim().is_empty() || same_name(&e.author, me))
                && (e.is_public == Some(false)) == internal
                && e.comment.as_deref().is_some_and(|c| plain(c) == sent)
                && !has(before, e)
        })
}

/// Куда встанет карточка после смены статуса; None — где была.
pub fn column_after(status: &str, closed: &ClosedNames) -> Option<board::Status> {
    let name = fold(status);
    if closed.contains(status) || name == fold(DONE) {
        Some(board::Status::Done)
    } else if name.starts_with(&fold("Ожидание ответа")) {
        Some(board::Status::Waiting)
    } else {
        (name == fold("В процессе")).then_some(board::Status::InProgress)
    }
}

/// Какой статус предложить, когда карточку перенесли в эту колонку рукой: `on_move` — из настроек C# (`StatusOnMove`: номер и название); None — не
/// предлагать. `Err` — названный в настройках статус не с этого сервера: его имя.
pub fn offered(column: board::Status, on_move: Option<(i32, &str)>, choices: &[Status]) -> Result<Option<Status>, String> {
    if let Some((id, name)) = on_move {
        // номер и название буква в букву, как у C#: иначе это настройка от другого сервера
        return choices.iter().find(|s| s.id == id && s.name == name).map(|s| Some(s.clone())).ok_or_else(|| name.to_string());
    }
    let usual = match column {
        board::Status::Waiting => WAITS,
        board::Status::Done => DONE,
        _ => return Ok(None),
    };
    Ok(choices.iter().find(|s| fold(&s.name) == fold(usual)).cloned())
}

/// «Что сказать заявителю» из разбора агента; нет — пусто.
pub fn hint(answer: &Page) -> String {
    let told = answer.sections.iter().filter(|s| s.head.starts_with("Что сказать") && !s.text.is_empty());
    told.map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n\n").trim().to_string()
}

/// Кого спросить: `named` — кого назвала отметка («Фамилия И.О.» или фамилия; пусто — никого, тогда заявителя), `others` — исполнители и те,
/// кто писал. Подходят двое разных или никто — None: чужим именем не называем. `me` — моё имя: себя по имени не зовут.
pub fn whom<'a>(named: &str, requester: &'a str, others: &[&'a str], me: &str) -> Option<&'a str> {
    let asked = |full: &str| {
        let surname = full.split_whitespace().next().unwrap_or("");
        named.is_empty() || same_name(&short_name(full), named) || same_name(surname, named)
    };
    let others = if named.is_empty() { &[] } else { others };
    let mut found = std::iter::once(requester).chain(others.iter().copied()).filter(|full| !same_name(me, full) && asked(full));
    let first = found.next()?;
    found.all(|next| same_name(first, next)).then_some(first)
}

/// Имя для обращения: только из «Фамилия Имя Отчество»; иначе — None.
pub fn first_name(full: &str) -> Option<String> {
    let words: Vec<&str> = full.split_whitespace().collect();
    let ends = |word: &str, any: &[&str]| any.iter().any(|end| fold(word).ends_with(&fold(end)));
    let name = match words.as_slice() {
        [_, name, last] if ends(last, &["ич", "вна", "чна", "шна", "-оглы", "-кызы"]) => name,
        [_, name, _, last] if ["оглы", "кызы"].iter().any(|w| fold(last) == fold(w)) => name,
        _ => return None,
    };
    (!name.contains('.')).then(|| name.to_string())
}

/// Фраза «Напомнить»: `spoke_today` — пользователь сегодня уже писал в заявке, здороваться второй раз незачем.
pub fn reminder(name: Option<&str>, spoke_today: bool) -> String {
    const ASK: &str = "пожалуйста, есть ли новости по заявке?";
    match (spoke_today, name) {
        (false, Some(name)) => format!("Добрый день, {name}! Подскажите, {ASK}"),
        (false, None) => format!("Добрый день! Подскажите, {ASK}"),
        (true, Some(name)) => format!("{name}, подскажите, {ASK}"),
        (true, None) => format!("Подскажите, {ASK}"),
    }
}

// ---------- свои фразы (1.18.0) ----------

/// Короткая фраза: `name` — на кнопке в форме, `text` — что встанет в ответ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrase {
    pub name: String,
    pub text: String,
}

/// Обычные фразы: пока свои не заданы.
pub fn usual() -> Vec<Phrase> {
    Vec::new()
}

/// Поле настроек — в список.
pub fn phrases(_text: &str) -> Result<Vec<Phrase>, String> {
    Ok(Vec::new())
}

/// Список — обратно в поле: «Название: текст» на строке.
pub fn lines(_phrases: &[Phrase]) -> String {
    String::new()
}

/// Поле ответа после нажатия на фразу.
pub fn put(_field: &str, _phrase: &str, _hello: &str) -> String {
    String::new()
}

/// Приветствие перед фразой в пустом поле.
pub fn hello(_name: Option<&str>, _spoke_today: bool, _internal: bool) -> String {
    String::new()
}
