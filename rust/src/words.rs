//! Слова текста заявки для сравнения: без регистра, основами, без пустых слов. Ими ищутся похожие решённые (`similar.rs`).
//! Основы — алгоритм Snowball для русского (russian.sbl), записанный таблицами окончаний.

const VOWELS: &str = "аеиоуыэюя";
/// Слова, что есть в любой заявке и ни о чём не говорят.
#[rustfmt::skip]
const STOP: &[&str] = &[
    "и", "в", "во", "не", "на", "с", "со", "по", "к", "ко", "у", "о", "об", "от", "до", "для", "из", "за", "при", "или", "а",
    "но", "что", "как", "это", "нет", "ли", "же", "бы", "то", "мы", "вы", "я", "он", "она", "они", "мне", "нам", "меня", "нас",
    "его", "ее", "их", "есть", "был", "была", "было", "были", "быть", "уже", "еще", "только", "очень", "добрый", "день",
    "здравствуйте", "прошу", "просим", "пожалуйста", "помогите", "спасибо", "уважением",
];

// Окончания по шагам алгоритма; `…_A` снимаются только после «а» или «я».
#[rustfmt::skip]
const GERUND_A: &[&str] = &["в", "вши", "вшись"];
#[rustfmt::skip]
const GERUND: &[&str] = &["ив", "ыв", "ивши", "ывши", "ившись", "ывшись"];
#[rustfmt::skip]
const ADJECTIVE: &[&str] = &[
    "ее", "ие", "ое", "ые", "ими", "ыми", "ей", "ий", "ой", "ый", "ем", "им", "ом", "ым", "его", "ого", "ему", "ому", "их", "ых",
    "ею", "ою", "ую", "юю", "ая", "яя",
];
#[rustfmt::skip]
const PARTICIPLE_A: &[&str] = &["ем", "нн", "вш", "щ", "ющ"];
#[rustfmt::skip]
const PARTICIPLE: &[&str] = &["ивш", "ывш", "ующ"];
#[rustfmt::skip]
const VERB_A: &[&str] = &["ла", "на", "ете", "йте", "ли", "й", "л", "ем", "н", "ло", "но", "нно", "ет", "ют", "ны", "ть", "ешь"];
#[rustfmt::skip]
const VERB: &[&str] = &[
    "ила", "ыла", "ена", "ите", "ейте", "уйте", "или", "ыли", "ей", "уй", "ил", "ыл", "им", "ым", "ен", "ило", "ыло", "ено",
    "ует", "ит", "ыт", "уют", "ят", "ены", "ить", "ыть", "ишь", "ю", "ую",
];
#[rustfmt::skip]
const NOUN: &[&str] = &[
    "а", "ев", "ов", "е", "ие", "ье", "и", "еи", "ии", "ами", "ями", "иями", "й", "ей", "ией", "ий", "ой", "ам", "ем", "ием",
    "ом", "ям", "иям", "о", "у", "ах", "ях", "иях", "ы", "ь", "ю", "ию", "ью", "я", "ия", "ья",
];

/// Снять самое длинное окончание из списков в части слова с байта `from`. Нашлось окончание из `after_a`, а перед ним не «а» и
/// не «я» — не снимается ничего: более короткое не пробуется.
fn cut(word: &mut String, from: usize, after_a: &[&str], any: &[&str]) -> bool {
    let region = &word[from..];
    let longest = |list: &[&str]| list.iter().filter(|e| region.ends_with(**e)).map(|e| e.len()).max();
    let (a, b) = (longest(after_a), longest(any));
    let Some(length) = a.max(b) else { return false };
    let keep = region.len() - length;
    if a > b && !region[..keep].ends_with(['а', 'я']) {
        return false;
    }
    word.truncate(from + keep);
    true
}

/// Основа русского слова (строчные буквы, «ё» — «е») — стеммер Snowball: «принтера», «принтером» → «принтер».
pub fn stem(word: &str) -> String {
    let mut word = word.replace('ё', "е");
    let mut letters = word.char_indices().map(|(i, c)| (i + c.len_utf8(), VOWELS.contains(c)));
    // окончания ищутся только после первой гласной (`from`), «ость» — только в R2 (`r2`)
    let Some((from, _)) = letters.find(|l| l.1) else { return word };
    let r2 = letters.find(|l| !l.1).and_then(|_| letters.find(|l| l.1)).and_then(|_| letters.find(|l| !l.1)).map_or(word.len(), |l| l.0);
    if !cut(&mut word, from, GERUND_A, GERUND) {
        cut(&mut word, from, &[], &["сь", "ся"]);
        if cut(&mut word, from, &[], ADJECTIVE) {
            cut(&mut word, from, PARTICIPLE_A, PARTICIPLE);
        } else if !cut(&mut word, from, VERB_A, VERB) {
            cut(&mut word, from, &[], NOUN);
        }
    }
    cut(&mut word, from, &[], &["и"]);
    let tail = r2.min(word.len());
    cut(&mut word, tail, &[], &["ост", "ость"]);
    let superlative = cut(&mut word, from, &[], &["ейш", "ейше"]);
    if word[from..].ends_with("нн") {
        word.pop();
    } else if !superlative {
        cut(&mut word, from, &[], &["ь"]);
    }
    word
}

/// Латинская буква, неотличимая на глаз от русской.
fn twin(c: char) -> char {
    match "aceopxykmthb".find(c) {
        Some(i) => "асеорхукмтнв".chars().nth(i).unwrap_or(c),
        None => c,
    }
}

fn cyrillic(c: char) -> bool {
    ('\u{400}'..='\u{4FF}').contains(&c)
}

/// Буква или цифра: из них слово и состоит.
fn of_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || cyrillic(c) && c.is_alphabetic()
}

/// Слово в том виде, в каком сравнивается; None — не в счёт.
fn normal(raw: &str) -> Option<String> {
    let mut word = raw.to_lowercase().replace('ё', "е");
    let digit = word.contains(|c: char| c.is_ascii_digit());
    let russian = word.contains(cyrillic);
    if digit || russian {
        word = word.chars().map(twin).collect();
    }
    let short_number = word.len() < 3 && word.bytes().all(|b| b.is_ascii_digit());
    if word.chars().nth(1).is_none() || short_number || STOP.contains(&word.as_str()) {
        return None;
    }
    Some(stem(&word)) // в латинском слове русских окончаний нет
}

/// Знаки внутри адресов, версий и инвентарных номеров; косые делят путь на имена.
const INNER: [char; 5] = ['.', '-', '_', '/', '\\'];
pub const SLASHES: [char; 2] = ['/', '\\'];

/// Код — буквы, цифры и знаки между ними, и есть цифра; сам по себе, без знаков по краям.
fn code(token: &str) -> Option<&str> {
    let token = token.trim_matches(INNER);
    (token.contains(INNER) && token.contains(|c: char| c.is_ascii_digit())).then_some(token)
}

/// Наборы из букв, цифр и знаков между ними, где есть цифра, — целиком: «10.0.0.15», «srv-01», «8.3.25». `words` делит их на куски и
/// короткие числа бросает, а ищут их так, как написано. Регистр, «ё» и латинские двойники — как у слов.
pub fn whole_codes(text: &str) -> Vec<String> {
    text.split(|c: char| !(of_word(c) || INNER.contains(&c)))
        .filter_map(code)
        .map(|token| token.to_lowercase().replace('ё', "е").chars().map(twin).collect())
        .collect()
}

/// Начало длинного кода: дальше — хвост пути или закодированный мусор, ищут не по нему.
pub fn shorten(code: &str) -> String {
    code.chars().take(64).collect()
}

/// Коды текста, как они лежат в указателе: начало каждого и коды внутри путей — «srv-01» из «\\srv-01\Обмен».
pub fn codes(text: &str) -> Vec<String> {
    let mut all = Vec::new();
    for whole in whole_codes(text) {
        if whole.contains(SLASHES) {
            all.extend(whole.split(SLASHES).filter_map(code).map(shorten));
        }
        all.push(shorten(&whole));
    }
    all
}

/// Слова текста по порядку, с повторами: строчными, «ё» — «е», русские — основами. Слово — буквы и цифры подряд; латинские двойники в слове с
/// русской буквой или цифрой — русскими («1C» = «1С»). Не в счёт: пустые слова («не», «прошу», «здравствуйте»), одна буква, число короче трёх цифр.
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !of_word(c)).filter_map(normal).collect()
}
