//! Страницы базы знаний, написанные не выгрузкой (1.9.0): разбор заявки агентом — `answers/<номер>.md` — и статьи, подходящие к карточке по словам.
//! Здесь — что показать и текст без разметки; показывает панель (`app/pages.rs`). Пишет их агент со своей стороны, программа только читает.

use crate::export::table::Row;
use crate::export::{one_line, read};
use crate::rules::fold;
use crate::similar::{Question, distinct};
use crate::words::words;
use chrono::NaiveDate;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::SystemTime;
use std::{fs, io};

/// Разборы заявок: по файлу на номер.
pub const ANSWERS_FOLDER: &str = "answers";
/// Где искать статьи.
// ponytail: папка — имя из базы пользователя, без настройки: база одна; появится вторая с другим именем — сюда просится поле окна «База знаний»
pub const ARTICLES_FOLDER: &str = "Knowledge Base";
/// Свойство, по которому страница — статья, а не заметка или исходник.
const KEYWORDS: &str = "ключевые_слова:";
const STAGE: &str = "этап:";

/// Раздел страницы: заголовок (у вступления — пусто) и текст без разметки.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub head: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// Путь от корня базы через «/».
    pub file: String,
    pub title: String,
    pub sections: Vec<Section>,
}

impl Page {
    /// Начало текста одной строкой — для закрытой строки.
    pub fn beginning(&self) -> String {
        const ENOUGH: usize = 400;
        let first = self.sections.iter().find(|s| !s.text.is_empty()).map_or("", |s| s.text.as_str());
        one_line(first).chars().take(ENOUGH).collect()
    }
}

/// Статья и слова, по которым она подбирается.
#[derive(Clone, Debug, Default)]
pub struct Article {
    pub page: Page,
    /// Слова имени файла, названия, ключевых слов, этапа, вступления и заголовков.
    strong: HashSet<String>,
    /// Слова всего текста.
    body: HashSet<String>,
    /// Числа, похожие на номера заявок: на них статья ссылается.
    numbers: HashSet<i32>,
}

// ---------- текст без разметки ----------

/// Свойства (строки между «---» в начале файла) и остальное. Не закрыты — свойств нет.
fn split(text: &str) -> (Vec<&str>, Vec<&str>) {
    let border = |line: &&str| line.trim_end() == "---";
    let mut lines = text.lines();
    let props = match lines.clone().next().filter(border).and_then(|_| lines.clone().skip(1).find(border)) {
        Some(_) => lines.by_ref().skip(1).take_while(|l| !border(l)).collect(),
        None => Vec::new(),
    };
    (props, lines.collect())
}

/// Строка свойства и его список под ним («  - слово»).
fn value(props: &[&str], key: &str) -> Option<String> {
    let at = props.iter().position(|l| l.starts_with(key))?;
    let list = props[at + 1..].iter().take_while(|l| l.starts_with([' ', '-']));
    Some(std::iter::once(&props[at][key.len()..]).chain(list.copied()).collect::<Vec<_>>().join(" "))
}

/// Без того, что рисует Obsidian: выделения, ссылок, картинок. Код между «`» — как есть.
fn inline(text: &str) -> String {
    let mut out = String::new();
    for (i, part) in text.split('`').enumerate() {
        // нечётный кусок — код, если «`» закрыта
        match i % 2 == 1 && text.matches('`').count() > i {
            true => out.push_str(part),
            false => out.push_str(&links(part)),
        }
    }
    out
}

fn links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some((_, after)) = rest.strip_prefix("![[").and_then(|r| r.split_once("]]")) {
            out.push_str("(картинка)");
            rest = after;
        } else if let Some((inside, after)) = rest.strip_prefix("[[").and_then(|r| r.split_once("]]")) {
            // «страница#раздел|как написать»: в таблице «|» экранирована
            let (page, name) = inside.split_once('|').unwrap_or((inside, inside));
            let name = if name == page { page.split('#').find(|s| !s.is_empty()).unwrap_or("") } else { name };
            out.push_str(&marks(name));
            rest = after;
        } else if let Some((name, after)) = named_link(rest.strip_prefix('!').unwrap_or(rest)) {
            out.push_str(&if c == '!' { "(картинка)".to_string() } else { marks(name) });
            rest = after;
        } else {
            let next = rest[c.len_utf8()..].find(['[', '!']).map_or(rest.len(), |i| i + c.len_utf8());
            out.push_str(&rest[..next]);
            rest = &rest[next..];
        }
    }
    marks(&out)
}

/// «[название](адрес)» в начале: название и что за ссылкой.
fn named_link(text: &str) -> Option<(&str, &str)> {
    let (name, after) = text.strip_prefix('[')?.split_once("](")?;
    let (_, after) = after.split_once(')')?;
    (!name.contains(['[', ']'])).then_some((name, after))
}

/// Без «**», «~~», одиночных «*» вокруг слов и «\» перед знаком; `<br>` — перевод строки.
fn marks(text: &str) -> String {
    let text = text.replace("**", "").replace("~~", "").replace("<br>", "\n").replace("<br/>", "\n");
    let chars: Vec<char> = text.chars().collect();
    let at = |i: Option<usize>| i.and_then(|i| chars.get(i)).copied().unwrap_or(' ');
    let star = |i: usize| chars[i] == '*' && at(i.checked_sub(1)) != '\\';
    let opens = |i: usize| star(i) && !at(i.checked_sub(1)).is_alphanumeric() && !at(Some(i + 1)).is_whitespace();
    let closes = |i: usize| star(i) && !at(i.checked_sub(1)).is_whitespace() && !at(Some(i + 1)).is_alphanumeric();
    let mut dropped = HashSet::new();
    let mut open = None;
    for i in 0..chars.len() {
        match open {
            Some(from) if closes(i) => {
                dropped.extend([from, i]);
                open = None;
            }
            None if opens(i) => open = Some(i),
            _ => {}
        }
    }
    // «\\srv\папка» — путь: обе черты на месте
    let escape =
        |i: usize| chars[i] == '\\' && at(Some(i + 1)).is_ascii_punctuation() && at(Some(i + 1)) != '\\' && at(i.checked_sub(1)) != '\\';
    (0..chars.len()).filter(|i| !dropped.contains(i) && !escape(*i)).map(|i| chars[i]).collect()
}

/// Ячейки строки таблицы: «|» после «\» — не граница.
fn cells(row: &str) -> Vec<String> {
    let row = row.trim().trim_start_matches('|').replace("\\|", "\u{1}");
    row.split('|').map(|c| inline(&c.trim().replace('\u{1}', "|")).replace('\n', " ")).collect()
}

/// Строка текста без разметки; None — строки не остаётся. `in_table` — до неё уже шла таблица.
fn line(raw: &str, in_table: bool) -> Option<String> {
    let body = raw.trim_start();
    let indent = &raw[..raw.len() - body.len()];
    if body.starts_with('|') {
        if body.contains('-') && body.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
            return None;
        }
        let cells: Vec<String> = cells(body).into_iter().filter(|c| !c.is_empty()).collect();
        return Some(format!("{}{}", if in_table { "• " } else { "" }, cells.join(" — ")));
    }
    if matches!(body.trim_end(), "---" | "***" | "___") {
        return Some(String::new());
    }
    if let Some(quoted) = body.strip_prefix('>') {
        // выноска «[!note]- Заголовок»
        let quoted = quoted.trim_start();
        let named =
            quoted.strip_prefix("[!").and_then(|r| r.split_once(']')).map(|(_, name)| name.trim_start_matches(['-', '+']).trim_start());
        return line(named.unwrap_or(quoted), false);
    }
    if body.starts_with('#') && body.trim_start_matches('#').starts_with(' ') {
        return Some(inline(body.trim_start_matches('#').trim()));
    }
    if let Some(item) = ["- ", "* ", "+ "].iter().find_map(|mark| body.strip_prefix(mark)) {
        return Some(format!("{indent}• {}", inline(item)));
    }
    Some(format!("{indent}{}", inline(body)))
}

/// Ограда кода; «```команда```» одной строкой — не она, а код в строке.
pub(crate) fn fence(raw: &str) -> bool {
    raw.trim_start().strip_prefix("```").is_some_and(|rest| !rest.contains('`'))
}

/// Страница: название — первый заголовок, нет — имя файла; разделы — по заголовкам «##», перед ними вступление.
pub fn page(file: &str, text: &str) -> Page {
    let mut title = None;
    let mut sections = vec![(String::new(), Vec::<String>::new())];
    let (mut code, mut in_table) = (false, false);
    for raw in split(text).1 {
        if fence(raw) {
            code = !code;
            continue;
        }
        let of_page = raw.strip_prefix("# ").filter(|_| !code);
        let head = of_page.or(raw.strip_prefix("## ").filter(|_| !code)).map(|h| inline(h.trim()));
        let lines = &mut sections.last_mut().expect("вступление есть всегда").1;
        match head {
            Some(head) if of_page.is_some() && title.is_none() => title = Some(head),
            Some(head) => sections.push((head, Vec::new())),
            None if code => lines.push(raw.to_string()),
            None => lines.extend(line(raw, in_table)),
        }
        in_table = !code && raw.trim_start().starts_with('|');
    }
    let sections = sections.into_iter().map(|(head, mut lines)| {
        // две пустые подряд — одна
        lines.dedup_by(|b, a| a.trim().is_empty() && b.trim().is_empty());
        Section { head, text: lines.join("\n").trim_matches('\n').trim_end().to_string() }
    });
    Page {
        file: file.to_string(),
        title: title.filter(|t| !t.is_empty()).unwrap_or_else(|| stem(file).to_string()),
        sections: sections.filter(|s| !s.head.is_empty() || !s.text.is_empty()).collect(),
    }
}

pub(crate) fn stem(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.strip_suffix(".md").unwrap_or(name)
}

// ---------- какие статьи подходят ----------

/// Статья из текста файла; нет ключевых слов — не статья.
pub fn article(file: &str, text: &str) -> Option<Article> {
    let (props, body) = split(text);
    let keywords = value(&props, KEYWORDS)?;
    let page = page(file, text);
    let lead = page.sections.iter().find(|s| s.head.is_empty()).map_or("", |s| s.text.as_str());
    let heads = page.sections.iter().map(|s| s.head.as_str());
    let named = [stem(file), &page.title, &keywords, &value(&props, STAGE).unwrap_or_default(), lead].join(" ");
    let strong = words(&heads.fold(named, |all, head| all + " " + head));
    let whole: String = page.sections.iter().flat_map(|s| [s.text.as_str(), "\n"]).collect();
    // номер заявки — отдельное число хотя бы из четырёх цифр: «ХИ147212» и «2607-1» — не номера
    let numbers = props.iter().chain(&body).flat_map(|l| l.split(|c: char| !c.is_alphanumeric()));
    let numbers = numbers.filter(|n| n.len() >= 4 && n.bytes().all(|b| b.is_ascii_digit())).filter_map(|n| n.parse().ok());
    Some(Article { strong: strong.into_iter().collect(), body: words(&whole).into_iter().collect(), numbers: numbers.collect(), page })
}

/// Вес слова из описания вопроса.
const DESCRIPTION: f64 = 0.35;
/// Сколько разных слов описания в счёт — и вопроса, и заявок, по которым видно, часто ли слово.
const DESCRIPTION_WORDS: usize = 60;
/// Слово только в тексте статьи.
const IN_TEXT: f64 = 0.5;
/// По скольким заявкам вразброс видно, насколько часто слово. Редкость считается из стольких же, сколько бы их ни нашлось: порог от размера базы не зависит.
const SPREAD: usize = 60;
/// Среди заявок, на которые статья ссылается, ни одной того же сервиса.
const OTHER_SERVICE: f64 = 0.7;
/// Порог: счёт и его доля от веса всех слов вопроса, что есть в статьях. Замер — docs/HISTORY.md, 1.9.0.
const SCORE: f64 = 10.0;
const SHARE: f64 = 0.4;
const SHOWN: usize = 3;

/// Статьи к карточке, лучшая первой; та, где назван номер заявки, — раньше всех и без порога. `text_of` — текст файла заявки.
pub fn fitting(question: &Question, articles: &[Article], table: &[Row], text_of: &dyn Fn(&str) -> Option<String>) -> Vec<Page> {
    let known = |word: &String| articles.iter().any(|a| a.strong.contains(word) || a.body.contains(word));
    // по алфавиту — суммы складываются одинаково: равные статьи не меняются местами от чтения к чтению
    let mut weights: BTreeMap<String, f64> = BTreeMap::new();
    for (text, limit, weight) in [(&question.title, usize::MAX, 1.0), (&question.description, DESCRIPTION_WORDS, DESCRIPTION)] {
        for word in distinct(text, limit).into_iter().filter(|w| !w.bytes().all(|b| b.is_ascii_digit()) && known(w)) {
            weights.entry(word).or_insert(weight);
        }
    }
    if !weights.is_empty() {
        let step = (table.len() as f64 / SPREAD as f64).max(1.0);
        let spread: Vec<HashSet<String>> = (0..SPREAD)
            .filter_map(|k| table.get((k as f64 * step) as usize))
            .map(|row| {
                let description = text_of(&row.file).map(|t| read::description(&t)).unwrap_or_default();
                words(&row.title).into_iter().chain(distinct(&description, DESCRIPTION_WORDS)).collect()
            })
            .collect();
        for (word, weight) in &mut weights {
            let share = spread.iter().filter(|t| t.contains(word)).count() as f64 / spread.len().max(1) as f64;
            let (all, with) = (SPREAD as f64, share * SPREAD as f64);
            *weight *= (1.0 + (all - with + 0.5) / (with + 0.5)).ln();
        }
    }
    let whole: f64 = weights.values().sum();
    let service = fold(question.service.trim());
    // сама карточка не в счёт: статья о ней и так первая
    let of_service = |row: &&Row| !service.is_empty() && question.id != Some(row.id) && fold(row.service.trim()) == service;
    let kin: HashSet<i32> = table.iter().filter(of_service).map(|r| r.id).collect();
    let score = |a: &Article| {
        let hit = |(word, weight): (&String, &f64)| {
            if a.strong.contains(word) {
                *weight
            } else if a.body.contains(word) {
                weight * IN_TEXT
            } else {
                0.0
            }
        };
        weights.iter().map(hit).sum::<f64>() * if a.numbers.is_disjoint(&kin) { OTHER_SERVICE } else { 1.0 }
    };
    let ranked = articles.iter().map(|a| (question.id.is_some_and(|id| a.numbers.contains(&id)), score(a), &a.page));
    let mut ranked: Vec<_> = ranked.filter(|(named, score, _)| *named || *score >= SCORE && *score >= SHARE * whole).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)).then(a.2.file.cmp(&b.2.file)));
    ranked.into_iter().take(SHOWN).map(|r| r.2.clone()).collect()
}

// ---------- папка базы ----------

/// Статьи базы: папки и файлы на «_» и «.» — служебные.
pub fn articles(dir: &Path) -> Vec<Article> {
    let mut found = Vec::new();
    let mut folders = vec![ARTICLES_FOLDER.to_string()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(dir.join(&folder)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with(['_', '.']) {
                continue;
            }
            let path = format!("{folder}/{name}");
            if kind.is_dir() {
                folders.push(path);
            } else if let Some(text) = read::text(dir, &path) {
                found.extend(article(&path, &text));
            }
        }
    }
    found
}

pub fn answer_file(id: i32) -> String {
    format!("{ANSWERS_FOLDER}/{id}.md")
}

/// Отметка файла разбора — время и размер; файла нет — None.
pub fn stamp(dir: &Path, id: Option<i32>) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(dir.join(answer_file(id?))).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Чей ход, как его назвал разбор: последняя строка «**Ход:** …» (1.13.0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    /// Имя для карточки: «Иванов И.И.».
    pub who: String,
    /// Вся строка без разметки, с датой.
    pub words: String,
    /// Ход наш: «мы», «я», «владелец» или своя фамилия.
    pub ours: bool,
    /// Дата в скобках; нет — None.
    pub date: Option<NaiveDate>,
}

/// Отметка строки хода: агент ставит двоеточие и внутри выделения, и после.
const TURN: [&str; 2] = ["**Ход:**", "**Ход**:"];
/// Так разбор называет владельца базы, когда не по фамилии.
const OURS: [&str; 7] = ["мы", "я", "мой", "наш", "за мной", "за нами", "владелец"];
/// А так пишет, что ждать некого.
const NOBODY: [&str; 3] = ["нет", "никто", "никого"];

/// Чей ход по тексту разбора; `me` — имя пользователя, не известно — пусто. Строки нет или в последней пусто — None.
pub fn turn(text: &str, me: &str) -> Option<Turn> {
    let (mut code, mut last) = (false, None);
    for raw in split(text).1 {
        if fence(raw) {
            code = !code;
        } else if !code {
            // две в одной строке — в счёт последняя; пример в «`» — не отметка
            let written = |(before, _): &(&str, &str)| before.matches('`').count() % 2 == 0;
            let marked = TURN.iter().filter_map(|mark| raw.rsplit_once(mark)).filter(written).map(|(_, rest)| rest);
            last = marked.min_by_key(|rest| rest.len()).or(last);
        }
    }
    let plain = inline(last?);
    let words = one_line(&plain);
    let who = name(&one_line(plain.trim().lines().next()?));
    let called = fold(who.trim_end_matches('.'));
    // ни буквы или «никто» — так ход снимают
    let first = called.split_whitespace().next();
    if !who.contains(char::is_alphanumeric) || NOBODY.iter().any(|word| Some(fold(word).as_str()) == first) {
        return None;
    }
    let surname = |name: &str| name.split_whitespace().next().map(fold);
    let ours = OURS.iter().any(|word| fold(word) == called) || surname(me) == surname(&called);
    Some(Turn { date: last_date(&words), who, words, ours })
}

/// Имя в начале строки: до знака, тире или конца предложения. Точка инициала — часть имени.
fn name(line: &str) -> String {
    let end = [",", ":", ";", "/", "(", " — ", " - "].iter().filter_map(|mark| line.find(mark)).min();
    let chars: Vec<char> = line[..end.unwrap_or(line.len())].trim().chars().collect();
    let in_word = |i: Option<usize>| i.and_then(|i| chars.get(i)).is_some_and(|c| c.is_alphanumeric());
    let initial = |i: usize| i > 0 && chars[i - 1].is_alphabetic() && !in_word(i.checked_sub(2));
    let stop = (0..chars.len()).find(|&i| chars[i] == '.' && !in_word(Some(i + 1)) && !initial(i));
    chars[..stop.unwrap_or(chars.len())].iter().collect::<String>().trim_end().to_string()
}

/// Последняя «(ДД.ММ.ГГГГ)» строки; такого дня не бывает — None.
fn last_date(words: &str) -> Option<NaiveDate> {
    let like = |s: &&str| s.bytes().zip(*b"(00.00.0000)").all(|(b, sample)| if sample == b'0' { b.is_ascii_digit() } else { b == sample });
    let last = words.rmatch_indices('(').filter_map(|(at, _)| words.get(at..at + 12)).find(like)?;
    NaiveDate::parse_from_str(last, "(%d.%m.%Y)").ok()
}

/// Разбор заявки; None — его нет или он пуст. Ошибка — есть, да не прочёлся: в другой раз прочтётся.
pub fn answer(dir: &Path, id: Option<i32>) -> io::Result<Option<Page>> {
    Ok(answer_and_text(dir, id)?.map(|(page, _)| page))
}

/// То же и текст файла: в нём строка хода.
pub(crate) fn answer_and_text(dir: &Path, id: Option<i32>) -> io::Result<Option<(Page, String)>> {
    let Some(file) = id.map(answer_file) else { return Ok(None) };
    let text = match read::checked_text(dir, &file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        read => read?,
    };
    Ok(text.map(|text| (page(&file, &text), text)).filter(|(page, _)| !page.sections.is_empty()))
}

/// Статьи к карточке из базы в папке.
pub fn look(dir: &Path, question: &Question, table: &[Row]) -> Vec<Page> {
    fitting(question, &articles(dir), table, &|file| read::text(dir, file))
}
