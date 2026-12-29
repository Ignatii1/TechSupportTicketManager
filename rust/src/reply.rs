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

// ---------- фразы: «Напомнить» (1.17.0) и свои (1.18.0) ----------

/// Название фразы, что пишут кнопка «Напомнить» панели и её тёзка в списке.
const REMIND: &str = "Напомнить";
const ASK: &str = "Подскажите, пожалуйста, есть ли новости по заявке?";
/// Фраз в списке — не больше.
const MOST: usize = 12;
/// Столько знаков в названии на кнопке.
const NAME: usize = 24;

/// Короткая фраза: `name` — на кнопке в форме, `text` — что встанет в ответ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Phrase {
    pub name: String,
    pub text: String,
}

/// Обычные фразы: пока свои не заданы.
pub fn usual() -> Vec<Phrase> {
    [
        (REMIND, ASK),
        ("Закрываем?", "Ещё нужна какая-то помощь или могу закрывать заявку?"),
        ("Проверьте", "Готово, проверьте, пожалуйста."),
        ("Смотрю", "Сейчас проверю."),
        ("Пришлите", "Пришлите, пожалуйста, отчёт с ошибкой или скриншот."),
        ("Жду", "Спасибо! Жду вашего ответа."),
    ]
    .map(|(name, text)| Phrase { name: name.into(), text: text.into() })
    .into()
}

/// Название, как оно встанет на кнопку: длинное обрезано по слову, с «…».
pub fn title(name: &str) -> String {
    if name.chars().count() <= NAME {
        return name.to_string();
    }
    // место под «…»
    let cut = name.char_indices().nth(NAME - 1).map_or(name.len(), |(at, _)| at);
    let mut head = &name[..cut];
    if !name[cut..].starts_with(char::is_whitespace) {
        head = head.rsplit_once(char::is_whitespace).map_or(head, |(words, _)| words);
    }
    format!("{}…", head.trim_end())
}

/// Строка поля: «Название: текст», когда двоеточие близко и по обе его стороны что-то есть; иначе вся она — слова, а название — их начало.
fn phrase_of(line: &str) -> Phrase {
    let colon = line.char_indices().take(NAME).find(|&(_, c)| c == ':');
    let parts = colon.map(|(at, _)| (line[..at].trim(), line[at + 1..].trim()));
    let (name, text) = match parts {
        Some((name, text)) if !name.is_empty() && !text.is_empty() => (name.to_string(), text),
        _ => (title(line), line),
    };
    Phrase { name, text: text.to_string() }
}

/// Поле настроек — в список.
pub fn phrases(text: &str) -> Result<Vec<Phrase>, String> {
    let list: Vec<Phrase> = text.lines().map(str::trim).filter(|line| !line.is_empty()).map(phrase_of).collect();
    if list.len() > MOST {
        return Err(format!("Не больше {MOST} фраз"));
    }
    Ok(list)
}

/// Список — обратно в поле: «Название: текст» на строке. Название из самих слов не пишется: иначе оно не прочиталось бы тем же.
pub fn lines(phrases: &[Phrase]) -> String {
    let line = |p: &Phrase| if phrase_of(&p.text) == *p { p.text.clone() } else { format!("{}: {}", p.name, p.text) };
    phrases.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Поле ответа после нажатия на фразу: в пустое — с приветствием `hello`, иначе — в конец; той же фразой дважды оно не кончается.
pub fn put(field: &str, phrase: &str, hello: &str) -> String {
    if field.trim().is_empty() {
        format!("{hello}{phrase}")
    } else if field.trim_end().to_lowercase().ends_with(&phrase.to_lowercase()) {
        // буквы не в счёт: после имени «Напомнить» пишет её с маленькой
        field.to_string()
    } else if field.ends_with(char::is_whitespace) {
        format!("{field}{phrase}")
    } else {
        format!("{field} {phrase}")
    }
}

/// Приветствие перед фразой. `spoke_today` — пользователь сегодня уже писал в заявке, здороваться второй раз незачем; сотрудникам — тоже.
pub fn hello(name: Option<&str>, spoke_today: bool, internal: bool) -> String {
    match name {
        _ if spoke_today || internal => String::new(),
        Some(name) => format!("Добрый день, {name}! "),
        None => "Добрый день! ".to_string(),
    }
}

/// Что вписывает «Напомнить»: фраза списка с этим названием, а убрали её — обычная.
pub fn reminder(phrases: &[Phrase], name: Option<&str>, spoke_today: bool) -> String {
    let ask = phrases.iter().find(|p| fold(&p.name) == fold(REMIND)).map_or(ASK, |p| p.text.as_str());
    match name {
        // без приветствия фраза идёт после имени — с маленькой буквы, а сокращение («VPN») — как есть
        Some(name) if spoke_today => {
            let mut rest = ask.chars();
            let first = rest.next().unwrap_or_default();
            let short = first.is_uppercase() && rest.clone().next().is_some_and(char::is_uppercase);
            let first: String = if short { first.into() } else { first.to_lowercase().collect() };
            format!("{name}, {first}{}", rest.as_str())
        }
        _ => format!("{}{ask}", hello(name, spoke_today, false)),
    }
}
