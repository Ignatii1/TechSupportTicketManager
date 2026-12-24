//! Правила поиска одной строкой: фишки условий, разбор набранной строки, «только номер», готовые поиски, вид статуса
//! (1.2.0). У C# этого нет — правила в `docs/HISTORY.md` 2026-12-22.

use chrono::{Months, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::intraservice::{Ref, Status};
use crate::link::LinkParser;
use crate::rules::{ClosedNames, fold};
use crate::search::{SearchFilter, SearchStatus, filter_services, parse_span};

/// Сколько названий перечисляет ошибка «подходит к нескольким».
const MAX_NAMED: usize = 5;
/// Самое длинное имя запомненного поиска, в знаках.
const MAX_NAME: usize = 60;
/// Части названия статуса, который чего-то ждёт, — от самой надёжной.
const WAITING: [&str; 3] = ["ответ", "уточн", "ожид"];

/// Справочники окна; None — ещё не загружен.
#[derive(Clone, Copy, Default)]
pub struct Lists<'a> {
    pub statuses: Option<&'a [Status]>,
    pub services: Option<&'a [Ref]>,
    pub types: Option<&'a [Ref]>,
    pub filters: Option<&'a [Ref]>,
}

/// Условие формы. Порядок — порядок фишек.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Executor,
    Creator,
    Observer,
    Status,
    Service,
    Type,
    Created,
    Changed,
    Closed,
    SavedFilter,
    Archived,
}

const KEYS: [Key; 11] = [
    Key::Executor,
    Key::Creator,
    Key::Observer,
    Key::Status,
    Key::Service,
    Key::Type,
    Key::Created,
    Key::Changed,
    Key::Closed,
    Key::SavedFilter,
    Key::Archived,
];

impl Key {
    /// Имя для окна: фишка уходит туда и возвращается строкой.
    pub fn name(self) -> &'static str {
        match self {
            Key::Executor => "executor",
            Key::Creator => "creator",
            Key::Observer => "observer",
            Key::Status => "status",
            Key::Service => "service",
            Key::Type => "type",
            Key::Created => "created",
            Key::Changed => "changed",
            Key::Closed => "closed",
            Key::SavedFilter => "filter",
            Key::Archived => "archived",
        }
    }

    pub fn parse(name: &str) -> Option<Key> {
        KEYS.into_iter().find(|k| k.name() == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub key: Key,
    pub text: String,
}

/// По фишке на каждое заданное условие; слова и предел — не условия.
pub fn chips(f: &SearchFilter, lists: &Lists) -> Vec<Chip> {
    KEYS.into_iter().filter_map(|key| chip_text(f, key, lists).map(|text| Chip { key, text })).collect()
}

fn chip_text(f: &SearchFilter, key: Key, lists: &Lists) -> Option<String> {
    match key {
        Key::Executor => people("Исполнитель", f.mine, &f.executor),
        Key::Creator => people("Заявитель", false, &f.creator),
        Key::Observer => people("Наблюдатель", f.observer_mine, &f.observer),
        Key::Status => {
            let name = match f.status {
                SearchStatus::Any => return None,
                SearchStatus::Open => "открытые".to_string(),
                SearchStatus::Closed => "закрытые".to_string(),
                SearchStatus::One => lists
                    .statuses
                    .and_then(|l| l.iter().find(|s| s.id == f.status_id))
                    .map_or_else(|| format!("№{}", f.status_id), |s| s.name.clone()),
            };
            Some(format!("Статус: {name}"))
        }
        Key::Service => (f.service_id > 0).then(|| {
            let tail = if f.with_children { "" } else { " (без вложенных)" };
            format!("Сервис: {}{tail}", named(lists.services, f.service_id))
        }),
        Key::Type => (f.type_id > 0).then(|| format!("Тип: {}", named(lists.types, f.type_id))),
        Key::Created => period("Создана", &f.created_from, &f.created_to),
        Key::Changed => period("Изменена", &f.changed_from, &f.changed_to),
        Key::Closed => period("Закрыта", &f.closed_from, &f.closed_to),
        Key::SavedFilter => (f.saved_filter_id > 0).then(|| format!("Фильтр: {}", named(lists.filters, f.saved_filter_id))),
        Key::Archived => (!f.include_archived).then(|| "Без архивных сервисов".to_string()),
    }
}

fn people(label: &str, me: bool, name: &str) -> Option<String> {
    let name = name.trim();
    let who: Vec<&str> = me.then_some("я").into_iter().chain((!name.is_empty()).then_some(name)).collect();
    (!who.is_empty()).then(|| format!("{label}: {}", who.join(", ")))
}

/// Название из справочника; нет его там или справочник не загружен — номер.
fn named(list: Option<&[Ref]>, id: i32) -> String {
    list.and_then(|l| l.iter().find(|r| r.id == id)).map_or_else(|| format!("№{id}"), |r| r.name.clone())
}

/// Даты — текстом, как в форме.
fn period(label: &str, from: &str, to: &str) -> Option<String> {
    let text = match (from.trim(), to.trim()) {
        ("", "") => return None,
        (from, "") => format!("с {from}"),
        ("", to) => format!("по {to}"),
        (from, to) if from == to => from.to_string(),
        (from, to) => format!("{from} – {to}"),
    };
    Some(format!("{label}: {text}"))
}

/// × на фишке: члены этого условия — по умолчанию, остальное как было.
pub fn without(f: &SearchFilter, key: Key) -> SearchFilter {
    let d = SearchFilter::default();
    let mut f = f.clone();
    match key {
        Key::Executor => (f.mine, f.executor) = (d.mine, d.executor),
        Key::Creator => f.creator = d.creator,
        Key::Observer => (f.observer_mine, f.observer) = (d.observer_mine, d.observer),
        Key::Status => (f.status, f.status_id) = (d.status, d.status_id),
        Key::Service => (f.service_id, f.with_children) = (d.service_id, d.with_children),
        Key::Type => f.type_id = d.type_id,
        Key::Created => (f.created_from, f.created_to) = (d.created_from, d.created_to),
        Key::Changed => (f.changed_from, f.changed_to) = (d.changed_from, d.changed_to),
        Key::Closed => (f.closed_from, f.closed_to) = (d.closed_from, d.closed_to),
        Key::SavedFilter => f.saved_filter_id = d.saved_filter_id,
        Key::Archived => f.include_archived = d.include_archived,
    }
    f
}

/// Условие, которое можно набрать в строке.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Typed {
    Executor,
    Observer,
    Creator,
    Status,
    Service,
    Type,
    Since,
    Till,
}

impl Typed {
    fn of(name: &str) -> Option<Typed> {
        Some(match norm(name).as_str() {
            "ИСП" | "ИСПОЛНИТЕЛЬ" => Typed::Executor,
            "НАБЛ" | "НАБЛЮДАТЕЛЬ" => Typed::Observer,
            "ЗАЯВ" | "ЗАЯВИТЕЛЬ" | "АВТОР" => Typed::Creator,
            "СТАТУС" => Typed::Status,
            "СЕРВИС" => Typed::Service,
            "ТИП" => Typed::Type,
            "С" => Typed::Since,
            "ПО" => Typed::Till,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Typed::Executor => "Исполнитель",
            Typed::Observer => "Наблюдатель",
            Typed::Creator => "Заявитель",
            Typed::Status => "Статус",
            Typed::Service => "Сервис",
            Typed::Type => "Тип",
            Typed::Since => "С",
            Typed::Till => "По",
        }
    }

    /// «с:» и «по:» — условия только перед датой: «диск с: полный» — это слова.
    fn wants_date(self) -> bool {
        matches!(self, Typed::Since | Typed::Till)
    }
}

/// «ключ:» в начале s и то, что за ним без пробелов впереди.
fn key_at(s: &str) -> Option<(Typed, &str)> {
    let (name, after) = s.split_once(':')?;
    Some((Typed::of(name)?, after.trim_start()))
}

/// Значение в начале s — в кавычках (незакрытые — до конца строки) или до пробела — и остаток.
fn value_at(s: &str) -> (&str, &str) {
    for (open, close) in [('"', '"'), ('«', '»')] {
        if let Some(inner) = s.strip_prefix(open) {
            let (value, rest) = inner.split_once(close).unwrap_or((inner, ""));
            return (value.trim(), rest);
        }
    }
    s.split_at(s.find(char::is_whitespace).unwrap_or(s.len()))
}

fn is_date(value: &str) -> bool {
    !value.is_empty() && parse_span(value, "", "").is_ok()
}

/// Начинается ли с s другое условие — тогда у предыдущего нет значения.
fn starts_condition(s: &str) -> bool {
    key_at(s).is_some_and(|(key, after)| !key.wants_date() || is_date(value_at(after).0))
}

/// Часть набранной строки.
enum Part<'a> {
    Word(&'a str),
    Given(Typed, &'a str),
    /// Условие без значения: его ещё набирают (или забыли).
    Empty(Typed, &'a str),
}

/// Строка по частям, у каждой — где в ней начинается и последняя ли она, без пробела за ней (её ещё набирают). «с:» и «по:» без даты —
/// условие, только пока они последние: дату ещё набирают.
fn parts(line: &str) -> Vec<(usize, bool, Part<'_>)> {
    let mut all = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        let start = line.len() - rest.len();
        let word = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
        let (part, left) = match key_at(rest) {
            Some((key, "")) => (Part::Empty(key, word.0), ""),
            Some((key, after)) => {
                let (value, left) = if starts_condition(after) { ("", after) } else { value_at(after) };
                match (value, key.wants_date()) {
                    (v, true) if !is_date(v) => (Part::Word(word.0), word.1),
                    ("", _) => (Part::Empty(key, word.0), left),
                    (v, _) => (Part::Given(key, v), left),
                }
            }
            None => (Part::Word(word.0), word.1),
        };
        all.push((start, left.is_empty(), part));
        rest = left.trim_start();
    }
    all
}

/// Слова строки и её условия со значениями.
type Scanned<'a> = (Vec<&'a str>, Vec<(Typed, &'a str)>);

/// Условия «ключ: значение» строки (один ключ дважды — действует последний) и её слова. Err — у условия нет значения.
fn scan(line: &str) -> Result<Scanned<'_>, String> {
    let mut words = Vec::new();
    let mut given: Vec<(Typed, &str)> = Vec::new();
    for (_, _, part) in parts(line) {
        match part {
            Part::Word(word) => words.push(word),
            Part::Empty(key, word) if key.wants_date() => words.push(word),
            Part::Empty(key, _) => return Err(format!("{}: не задано значение", key.label())),
            Part::Given(key, value) => {
                given.retain(|(k, _)| *k != key);
                given.push((key, value));
            }
        }
    }
    Ok((words, given))
}

/// Слова строки без условий — по ним ищутся карточки доски; условие, что ещё набирают, — не слово, кавычки снимаются.
pub fn words(line: &str) -> Vec<&str> {
    unquoted(parts(line).into_iter().filter_map(|(_, _, part)| if let Part::Word(w) = part { Some(w) } else { None }))
}

/// Все слова строки: условия понимает сервер, без него «тип: дом» — просто слова.
pub fn plain_words(line: &str) -> Vec<&str> {
    unquoted(line.split_whitespace())
}

fn unquoted<'a>(words: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    words.map(|w| w.trim_matches(['"', '«', '»'])).filter(|w| !w.is_empty()).collect()
}

/// Условия по порядку: их предлагает `Tab`.
const ORDER: [(Typed, &str); 8] = [
    (Typed::Executor, "исп"),
    (Typed::Creator, "заяв"),
    (Typed::Observer, "набл"),
    (Typed::Status, "статус"),
    (Typed::Service, "сервис"),
    (Typed::Type, "тип"),
    (Typed::Since, "с"),
    (Typed::Till, "по"),
];

/// `Tab` в строке — её новый вид: начало имени условия дописано («ис» → «исп: »), условие без значения сменилось следующим по кругу,
/// начало значения статуса, сервиса или типа — названием из справочника; иначе в конец добавлено условие, которого ещё нет. None —
/// дописать нечего (все заданы, такого значения или самого справочника нет).
pub fn complete(line: &str, lists: &Lists) -> Option<String> {
    let all = parts(line);
    let given: Vec<Typed> = all.iter().filter_map(|(_, _, p)| if let Part::Given(key, _) = p { Some(*key) } else { None }).collect();
    let free = |from: usize| (0..ORDER.len()).map(|i| ORDER[(from + i) % ORDER.len()]).find(|(key, _)| !given.contains(key));
    if let Some((start, true, part)) = all.last() {
        let head = &line[..*start];
        match part {
            Part::Empty(key, _) => {
                let at = ORDER.iter().position(|(k, _)| k == key)?;
                return free(at + 1).map(|(_, name)| format!("{head}{name}: "));
            }
            Part::Word(word) => {
                let begun = norm(word);
                if let Some((_, name)) = ORDER.iter().find(|(key, name)| !given.contains(key) && norm(name).starts_with(&begun)) {
                    return Some(format!("{head}{name}: "));
                }
            }
            Part::Given(key @ (Typed::Status | Typed::Service | Typed::Type), value) => {
                let names = names_for(*key, lists)?;
                let wanted = norm(value);
                if !names.iter().any(|n| norm(n) == wanted) {
                    let fits = |rule: &dyn Fn(&str) -> bool| names.iter().find(|n| rule(&norm(n)));
                    let name = fits(&|n| n.starts_with(&wanted)).or_else(|| fits(&|n| n.contains(&wanted)))?;
                    let label = ORDER.iter().find(|(k, _)| k == key)?.1;
                    return Some(format!("{head}{label}: {} ", quoted(name)));
                }
            }
            Part::Given(..) => {}
        }
    }
    let gap = if line.is_empty() || line.ends_with(char::is_whitespace) { "" } else { " " };
    free(0).map(|(_, name)| format!("{line}{gap}{name}: "))
}

/// Что можно назвать в условии; None — справочник не загружен (у статуса слова «открытые» и «закрытые» есть и без него).
fn names_for<'a>(key: Typed, lists: &Lists<'a>) -> Option<Vec<&'a str>> {
    let of = |list: Option<&'a [Ref]>| list.map(|l| l.iter().map(|r| r.name.as_str()).collect());
    match key {
        Typed::Service => of(lists.services),
        Typed::Type => of(lists.types),
        _ => Some(
            ["открытые", "закрытые", "любой"]
                .into_iter()
                .chain(lists.statuses.unwrap_or_default().iter().map(|s| s.name.as_str()))
                .collect(),
        ),
    }
}

/// Значение условия, каким его набрать: с пробелами — в кавычках, а с кавычками внутри — в «ёлочках».
fn quoted(name: &str) -> String {
    if name.contains('"') {
        format!("«{name}»")
    } else if name.contains(char::is_whitespace) {
        format!("\"{name}\"")
    } else {
        name.to_string()
    }
}

/// Есть в строке условие по справочнику, который ещё не загружен: разобрать её получится, когда он придёт.
pub fn waits_for_lists(line: &str, lists: &Lists) -> bool {
    scan(line).is_ok_and(|(_, given)| {
        given.iter().any(|&(key, value)| match key {
            Typed::Status => status_of(value, lists.statuses).is_err() && lists.statuses.is_none(),
            Typed::Service => lists.services.is_none(),
            Typed::Type => lists.types.is_none(),
            _ => false,
        })
    })
}

/// Набранная строка поверх формы f: условия «ключ: значение» — в её члены, остальное — в слова. Err — что не понято.
pub fn typed(line: &str, f: &SearchFilter, lists: &Lists) -> Result<SearchFilter, String> {
    let (words, given) = scan(line)?;
    let mut words = words.join(" ");
    // рядом с условиями было число — это слово: одно в строке, без кавычек, оно при следующем «Найти» стало бы номером заявки
    if let Some(digits) = bare_number(&words).filter(|_| !given.is_empty()) {
        words = format!("\"{digits}\"");
    }
    let own_executor = given.iter().any(|(k, _)| *k == Typed::Executor);
    let mut f = SearchFilter { words, ..f.clone() };
    for (key, value) in given {
        let me = norm(value) == "Я";
        let name = || if me { String::new() } else { value.to_string() };
        match key {
            Typed::Executor => (f.mine, f.executor) = (me, name()),
            Typed::Observer => {
                (f.observer_mine, f.observer) = (me, name());
                // как щелчок «я» у наблюдателя в форме: «я» исполнителя, стоящее по умолчанию, снимается
                if me && !own_executor {
                    f.mine = false;
                }
            }
            Typed::Creator if me => return Err("Заявитель: условия «я» нет — наберите фамилию".into()),
            Typed::Creator => f.creator = value.to_string(),
            Typed::Status => (f.status, f.status_id) = status_of(value, lists.statuses)?,
            Typed::Service => (f.service_id, f.with_children) = (service_of(value, lists.services)?, true),
            Typed::Type => f.type_id = type_of(value, lists.types)?,
            Typed::Since => f.changed_from = value.to_string(),
            Typed::Till => f.changed_to = value.to_string(),
        }
    }
    Ok(f)
}

/// Строка для сравнения названий: без учёта регистра, «ё» — это «е».
fn norm(s: &str) -> String {
    fold(s).replace('Ё', "Е")
}

/// Единственная найденная строка справочника; никого или несколько — ошибка с названиями.
fn only(found: &[(i32, &str)], label: &str, value: &str) -> Result<i32, String> {
    match found {
        [(id, _)] => Ok(*id),
        [] => Err(format!("{label}: «{value}» не найден")),
        _ => {
            let names: Vec<&str> = found.iter().take(MAX_NAMED).map(|(_, name)| *name).collect();
            let more = if found.len() > MAX_NAMED { ", …" } else { "" };
            Err(format!("{label}: «{value}» подходит к нескольким: {}{more}", names.join(", ")))
        }
    }
}

fn status_of(value: &str, statuses: Option<&[Status]>) -> Result<(SearchStatus, i32), String> {
    let wanted = norm(value);
    // точное название сервера сильнее слов «открытые» и «закрытые»
    if let Some(s) = statuses.and_then(|l| l.iter().find(|s| norm(&s.name) == wanted)) {
        return Ok((SearchStatus::One, s.id));
    }
    let kind = match wanted.as_str() {
        "ЛЮБОЙ" | "ЛЮБЫЕ" | "ВСЕ" => Some(SearchStatus::Any),
        "ОТКРЫТЫЕ" | "ОТКРЫТАЯ" | "ОТКРЫТА" => Some(SearchStatus::Open),
        "ЗАКРЫТЫЕ" | "ЗАКРЫТАЯ" | "ЗАКРЫТА" => Some(SearchStatus::Closed),
        _ => None,
    };
    if let Some(kind) = kind {
        return Ok((kind, 0));
    }
    let list = statuses.ok_or("Статус: список статусов ещё не загрузился")?;
    let found: Vec<(i32, &str)> = list.iter().filter(|s| norm(&s.name).contains(&wanted)).map(|s| (s.id, s.name.as_str())).collect();
    Ok((SearchStatus::One, only(&found, "Статус", value)?))
}

fn service_of(value: &str, services: Option<&[Ref]>) -> Result<i32, String> {
    let list = services.ok_or("Сервис: список сервисов ещё не загрузился")?;
    let wanted = norm(value);
    let mut found: Vec<&Ref> = list.iter().filter(|s| norm(&s.name) == wanted).collect();
    if found.is_empty() {
        let matched = filter_services(list, value, false).1;
        // вложенный в другой подошедший не в счёт: поиск по родителю берёт и его
        let under = |s: &Ref| {
            s.path.as_deref().unwrap_or("").split('|').filter_map(|p| p.trim().parse().ok()).any(|id| id != s.id && matched.contains(&id))
        };
        found = list.iter().filter(|s| matched.contains(&s.id) && !under(s)).collect();
    }
    only(&found.iter().map(|s| (s.id, s.name.as_str())).collect::<Vec<_>>(), "Сервис", value)
}

fn type_of(value: &str, types: Option<&[Ref]>) -> Result<i32, String> {
    let list = types.ok_or("Тип: список типов ещё не загрузился")?;
    let wanted = norm(value);
    let matching = |fits: &dyn Fn(&str) -> bool| -> Vec<(i32, &str)> {
        list.iter().filter(|t| fits(&norm(&t.name))).map(|t| (t.id, t.name.as_str())).collect()
    };
    let mut found = matching(&|name| name == wanted);
    if found.is_empty() {
        found = matching(&|name| name.contains(&wanted));
    }
    only(&found, "Тип", value)
}

/// Цифры строки, если в ней только номер: «702185», «#702185», «№ 702185» (4–8 цифр).
fn bare_number(line: &str) -> Option<&str> {
    let line = line.trim();
    let digits = line.strip_prefix(['#', '№']).map_or(line, str::trim_start);
    ((4..=8).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

/// Номер заявки, если в строке только он («702185», «#702185», «№ 702185») или только ссылка на заявку.
pub fn number_of(line: &str, links: &LinkParser) -> Option<i32> {
    let line = line.trim();
    if let Some(digits) = bare_number(line) {
        return digits.parse().ok();
    }
    let lower = line.to_ascii_lowercase();
    let link = (lower.starts_with("http://") || lower.starts_with("https://")) && !line.contains(char::is_whitespace);
    if link { links.parse(line).id } else { None }
}

/// «"702185"» — искать это число словами, а не открыть заявку: кавычки на сервер не идут.
pub fn unquoted_number(words: &str) -> &str {
    let text = words.trim();
    let inner =
        text.strip_prefix('"').and_then(|t| t.strip_suffix('"')).or_else(|| text.strip_prefix('«').and_then(|t| t.strip_suffix('»')));
    inner.filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).unwrap_or(words)
}

/// Поиск с именем: готовый или запомненный.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Ready {
    pub name: String,
    pub filter: SearchFilter,
}

/// Готовые поиски; «Ждут ответа» — только когда у сервера есть открытый статус с таким смыслом.
pub fn ready(statuses: Option<&[Status]>, closed: &ClosedNames, today: NaiveDate) -> Vec<Ready> {
    let mine = |name: &str, status| Ready { name: name.into(), filter: SearchFilter { mine: true, status, ..SearchFilter::default() } };
    let mut month = mine("Мои закрытые за месяц", SearchStatus::Closed);
    // короче месяц — берётся его конец
    month.filter.closed_from = today.checked_sub_months(Months::new(1)).unwrap_or(today).format("%d.%m.%Y").to_string();
    let mut list = vec![mine("Мои открытые", SearchStatus::Open), month];
    let waiting = WAITING
        .iter()
        .find_map(|part| statuses.unwrap_or_default().iter().find(|s| !s.closed_by(closed) && norm(&s.name).contains(&norm(part))));
    if let Some(s) = waiting {
        let mut answer = mine("Ждут ответа", SearchStatus::One);
        answer.filter.status_id = s.id;
        list.push(answer);
    }
    list
}

/// Тот же поиск: предел и пробелы вокруг текстов не в счёт.
pub fn same_search(a: &SearchFilter, b: &SearchFilter) -> bool {
    let bare = |f: &SearchFilter| {
        let mut f = SearchFilter { limit: 0, ..f.clone() };
        for text in [
            &mut f.words,
            &mut f.executor,
            &mut f.creator,
            &mut f.observer,
            &mut f.created_from,
            &mut f.created_to,
            &mut f.changed_from,
            &mut f.changed_to,
            &mut f.closed_from,
            &mut f.closed_to,
        ] {
            *text = text.trim().to_string();
        }
        f
    };
    bare(a) == bare(b)
}

/// Имя для «Запомнить этот поиск»: слова и значения фишек.
pub fn suggested_name(f: &SearchFilter, lists: &Lists) -> String {
    let mut parts: Vec<String> = Some(f.words.trim()).filter(|w| !w.is_empty()).map(String::from).into_iter().collect();
    for chip in chips(f, lists) {
        let value = chip.text.split_once(": ").map_or(chip.text.as_str(), |(_, v)| v);
        match value.strip_prefix('я') {
            Some(rest) if chip.key == Key::Executor && f.mine => parts.push(format!("мои{rest}")),
            _ => parts.push(value.to_string()),
        }
    }
    if parts.is_empty() {
        return "Все заявки".into();
    }
    let name = parts.join(" · ");
    if name.chars().count() <= MAX_NAME {
        return name;
    }
    name.chars().take(MAX_NAME - 1).chain(['…']).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Open,
    Waiting,
    Closed,
}

/// Вид статуса по названию — для цвета в списке; закрытый важнее ждущего.
pub fn kind_of(status: &str, closed: &ClosedNames) -> Kind {
    let name = norm(status);
    if closed.contains(status) {
        Kind::Closed
    } else if WAITING.iter().any(|part| name.contains(&norm(part))) {
        Kind::Waiting
    } else {
        Kind::Open
    }
}
