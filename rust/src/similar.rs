//! Похожие решённые заявки из базы знаний: по словам названия, описания и ответа, которым заявку закрыли. Без сервера и без ИИ.

use crate::export::read;
use crate::export::table::{self, Row};
use crate::rules::{ClosedNames, fold};
use crate::words::words;
use chrono::{DateTime, FixedOffset};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// О какой карточке спрашивают.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Question {
    /// Номер в Интрасервисе; своя задача — без номера.
    pub id: Option<i32>,
    pub title: String,
    pub description: String,
    pub service: String,
    /// Что сейчас открыто на доске: в базе такая заявка могла остаться закрытой.
    pub open: HashSet<i32>,
}

/// Похожая решённая.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Similar {
    pub id: i32,
    pub title: String,
    /// Когда закрыта, «дд.мм.гггг»; не известно — пусто.
    pub closed: String,
    /// Чем закрыли: последний публичный ответ; не было — пусто.
    pub solution: String,
    pub url: String,
    /// Файл заявки — путь от корня базы.
    pub file: String,
    /// Сколько ещё решённых с таким же по словам названием.
    pub repeats: usize,
}

const SOLUTION: f64 = 0.4;
/// Вес слова из описания — и вопроса, и решённой.
const DESCRIPTION: f64 = 0.35;
/// Сколько разных слов описания в счёт.
const DESCRIPTION_WORDS: usize = 60;
/// У скольких лучших по таблице читается файл.
const READ: usize = 60;
/// По скольким заявкам вразброс видно, насколько часто слово в описаниях.
const SPREAD: usize = 30;
const SHOWN: usize = 5;
/// Одинаковые названия — одна строка; показать в ней можно ту, чей счёт не ниже этой доли от лучшего среди них.
const AS_GOOD: f64 = 0.9;

/// Решённая под вопросом.
struct Candidate<'a> {
    row: &'a Row,
    /// Слова названия без повторов по алфавиту: одинаковые — одна строка.
    title: String,
    /// Слова вопроса, что есть у неё: номер слова → вес здесь. По порядку номеров — суммы складываются одинаково.
    hits: BTreeMap<usize, f64>,
    /// Тот же сервис, нет ответа.
    factor: f64,
    closed: Option<DateTime<FixedOffset>>,
}

/// Слова без повторов, по порядку, не больше `limit`.
pub fn distinct(text: &str, limit: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    words(text).into_iter().filter(|w| seen.insert(w.clone())).take(limit).collect()
}

fn hit(hits: &mut BTreeMap<usize, f64>, asked: &HashMap<String, usize>, words: &[String], weight: f64) {
    for i in words.iter().filter_map(|w| asked.get(w)) {
        let best = hits.entry(*i).or_insert(weight);
        *best = best.max(weight);
    }
}

/// Не больше пяти похожих, лучшая первой. `text_of` — текст файла заявки по пути от корня базы: спрашивается только у лучших по таблице.
pub fn similar(question: &Question, table: &[Row], closed: &ClosedNames, text_of: &dyn Fn(&str) -> Option<String>) -> Vec<Similar> {
    // слова вопроса с весами: сначала название (вес 1), потом то из описания, чего в нём нет
    let mut asked: HashMap<String, usize> = HashMap::new();
    let mut weights = Vec::new();
    for word in distinct(&question.title, usize::MAX) {
        asked.insert(word, weights.len());
        weights.push(1.0);
    }
    let in_title = weights.len();
    if in_title == 0 {
        return Vec::new();
    }
    for word in distinct(&question.description, DESCRIPTION_WORDS) {
        asked.entry(word).or_insert_with(|| {
            weights.push(DESCRIPTION);
            weights.len() - 1
        });
    }

    let service = fold(question.service.trim());
    let mut found_in = vec![0usize; weights.len()];
    let candidates: Vec<Candidate> = table
        .iter()
        .filter(|r| (r.ended || closed.contains(&r.status)) && question.id != Some(r.id) && !question.open.contains(&r.id))
        .map(|row| {
            let mut title = words(&row.title);
            let mut hits = BTreeMap::new();
            hit(&mut hits, &asked, &title, 1.0);
            hit(&mut hits, &asked, &words(&row.solution), SOLUTION);
            for i in hits.keys() {
                found_in[*i] += 1;
            }
            title.sort_unstable();
            title.dedup();
            let same_service = !service.is_empty() && fold(row.service.trim()) == service;
            let answered = !row.solution.trim().is_empty();
            let factor = if same_service { 1.25 } else { 1.0 } * if answered { 1.0 } else { 0.8 };
            Candidate { row, title: title.join(" "), hits, factor, closed: DateTime::parse_from_rfc3339(&row.closed).ok() }
        })
        .collect();

    let n = candidates.len() as f64;
    let rarity = |df: f64| (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
    let mut idf: Vec<f64> = found_in.iter().map(|&df| rarity(df as f64)).collect();
    // описаний в таблице нет: они в файлах, каждый читается раз
    let read = RefCell::new(HashMap::new());
    let described = |row: &Row| -> Option<Vec<String>> {
        let mut read = read.borrow_mut();
        let words = read.entry(row.id).or_insert_with(|| Some(distinct(&read::description(&text_of(&row.file)?), DESCRIPTION_WORDS)));
        words.clone()
    };
    // слово из описания вопроса в названиях могло и не встретиться, а в описаниях быть в каждом втором («кабинет», «сообщение»): редким его
    // считать нельзя. Как часто оно там — по заявкам вразброс: лучшие похожи на вопрос, и по ним частыми вышли бы слова по делу
    if weights.len() > in_title {
        let step = (candidates.len() as f64 / SPREAD as f64).max(1.0);
        let spread: Vec<Vec<String>> =
            (0..SPREAD).filter_map(|k| candidates.get((k as f64 * step) as usize)).filter_map(|c| described(c.row)).collect();
        for (word, &i) in asked.iter().filter(|(_, i)| **i >= in_title) {
            let share = spread.iter().filter(|d| d.contains(word)).count() as f64 / spread.len().max(1) as f64;
            idf[i] = idf[i].min(rarity(share * n));
        }
    }
    let score = |hits: &BTreeMap<usize, f64>, factor: f64| hits.iter().map(|(&i, &c)| idf[i] * weights[i] * c).sum::<f64>() * factor;
    let best_first = |a: &(f64, &Candidate), b: &(f64, &Candidate)| {
        b.0.total_cmp(&a.0).then_with(|| (b.1.closed, b.1.row.id).cmp(&(a.1.closed, a.1.row.id)))
    };
    let mut ranked: Vec<(f64, &Candidate)> = candidates.iter().map(|c| (score(&c.hits, c.factor), c)).filter(|r| r.0 > 0.0).collect();
    ranked.sort_by(best_first);
    // у лучших — ещё и по описанию, счёт заново
    for (points, candidate) in ranked.iter_mut().take(READ) {
        if let Some(description) = described(candidate.row) {
            let mut hits = candidate.hits.clone();
            hit(&mut hits, &asked, &description, DESCRIPTION);
            *points = score(&hits, candidate.factor);
        }
    }
    ranked.sort_by(best_first);

    let Some(&(best, _)) = ranked.first() else { return Vec::new() };
    // слово названия, которого в базе нет, — фамилия, кабинет, инвентарный номер: число не в счёт, прочее — не больше обычного слова
    let known: Vec<f64> = (0..in_title).filter(|&i| found_in[i] > 0).map(|i| idf[i]).collect();
    let usual = if known.is_empty() { f64::MAX } else { known.iter().sum::<f64>() / known.len() as f64 };
    let strange = asked.iter().filter(|(word, i)| **i < in_title && found_in[**i] == 0 && !word.contains(|c: char| c.is_ascii_digit()));
    let whole = known.iter().sum::<f64>() + strange.map(|(_, &i)| idf[i].min(usual)).sum::<f64>();
    if whole <= 0.0 {
        return Vec::new();
    }
    let mut taken = HashSet::new();
    ranked
        .iter()
        .take_while(|(points, _)| points / whole >= 0.3 && *points >= 0.4 * best)
        // название без единого слова ни с чем не складывается
        .filter(|(_, c)| c.title.is_empty() || taken.insert(c.title.as_str()))
        .take(SHOWN)
        .map(|&(points, first)| line(first, points, &ranked, &candidates))
        .collect()
}

/// Строка списка за все решённые с тем же названием. Показана подошедшая: из тех, чей счёт почти как у лучшей (`points` у `first`), — последняя с
/// ответом, нет таких — последняя.
fn line(first: &Candidate, points: f64, ranked: &[(f64, &Candidate)], all: &[Candidate]) -> Similar {
    let same = |c: &Candidate| std::ptr::eq(c.row, first.row) || !first.title.is_empty() && c.title == first.title;
    let fit = ranked.iter().filter(|(p, c)| *p >= AS_GOOD * points && same(c)).map(|(_, c)| *c);
    let shown = fit.max_by_key(|c| (!c.row.solution.trim().is_empty(), c.closed, c.row.id)).unwrap_or(first);
    Similar {
        id: shown.row.id,
        title: shown.row.title.clone(),
        closed: shown.closed.map_or_else(String::new, |d| d.format("%d.%m.%Y").to_string()),
        solution: shown.row.solution.clone(),
        url: shown.row.url.clone(),
        file: shown.row.file.clone(),
        repeats: all.iter().filter(|c| same(c)).count() - 1,
    }
}

/// Похожие из базы в папке; None — базы там нет (нет таблицы, она чужая или испорчена).
pub fn look(dir: &Path, question: &Question, closed: &ClosedNames) -> Option<Vec<Similar>> {
    let rows = table::read(dir)?;
    Some(similar(question, &rows, closed, &|file| read::text(dir, file)))
}
