//! Разборщики на испорченном тексте (1.19.0): что бы ни пришло с сервера, из файла базы или с клавиатуры, программа не падает и не зависает. Образцы —
//! выдуманные ответы, письма, страницы и таблицы сверки; каждый портится случайно, но зерно постоянное: упало — упадёт и завтра, на том же вводе.
//! Дольше и с другим зерном: `BROKEN_SECS=60 BROKEN_SEED=7 cargo test --test broken_input -- --nocapture`. Двоичные письма `.msg` портит `mail.rs`.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use ticketboard::{conditions, export, intraservice, knowledge, link, mail, marking, pages, reply, rules, search, similar, tables, turns};

/// Где упало: место и слова паники.
static AT: Mutex<(String, String)> = Mutex::new((String::new(), String::new()));

/// Случайные числа (xorshift): одни и те же от запуска к запуску.
struct Random(u64);
impl Random {
    fn below(&mut self, m: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % m.max(1) as u64) as usize
    }
}
/// Чем портим: многобайтовые буквы, разметка, кодировки, числа и даты на краю.
const BITS: &[&str] = &[
    "ё",
    "İ",
    "ß",
    "😀",
    "\u{0}",
    "\u{301}",
    "<",
    ">",
    "&",
    "&#",
    ";",
    "&#x1F600;",
    "\"",
    "«",
    "»",
    "\\",
    "\\u",
    "\\uD83D",
    "{",
    "}",
    "[",
    "]",
    ":",
    ",",
    "|",
    "\t",
    "\r\n",
    "\n",
    "---",
    "```",
    "<!--",
    "-->",
    "<br",
    "</",
    "=?utf-8?B?",
    "=?UTF-8?Q?=D0",
    "?=",
    "=",
    "=D0",
    "%D0",
    "%",
    "99999999999999999999",
    "-1",
    "2147483647",
    "0",
    "9",
    ".",
    "#",
    " ",
    "\u{a0}",
    "\u{202f}",
    "/Date(",
    ")",
    "+99:99",
    "T",
    "24:60:61",
    "31.02",
    "null",
    "true",
    "ОВ",
    "Ход:",
    "**",
];
/// Образец, испорченный один — шесть раз: выброшен знак, обрезан хвост, повторён или вырезан кусок, вставлено что-то из `BITS`.
fn mutate(r: &mut Random, seeds: &[String]) -> String {
    let mut c: Vec<char> = seeds[r.below(seeds.len())].chars().collect();
    if c.len() > 600 {
        let a = r.below(c.len() - 600);
        c = c[a..a + 600].to_vec();
    }
    for _ in 0..1 + r.below(6) {
        let at = r.below(c.len() + 1);
        match r.below(6) {
            0 if at < c.len() => {
                c.remove(at);
            }
            1 => {
                c.truncate(at);
            }
            2 if at < c.len() => {
                let e = (at + 1 + r.below(20)).min(c.len());
                let p: Vec<char> = c[at..e].to_vec();
                c.splice(at..at, p);
            }
            3 if at < c.len() => {
                let e = (at + r.below(30)).min(c.len());
                c.drain(at..e);
            }
            _ => {
                let b: Vec<char> = BITS[r.below(BITS.len())].chars().collect();
                c.splice(at..at, b);
            }
        }
    }
    c.into_iter().collect()
}
/// Дольше этого на один ввод в тысячу знаков — уже похоже на зависание (обычно — меньше 15 мс без оптимизации).
const LONG: Duration = Duration::from_secs(2);

#[test]
fn no_parser_falls_or_hangs_on_broken_text() {
    std::panic::set_hook(Box::new(|i| {
        let at = i.location().map(|l| l.to_string()).unwrap_or_default();
        *AT.lock().unwrap() = (at, i.payload_as_str().unwrap_or("?").chars().take(110).collect());
    }));
    let mut seeds: Vec<String> = vec![
        r#"{"Task":{"Id":702180,"Name":"Не печатает","StatusId":31,"StatusName":"В работе","Created":"2026-12-29T10:05:00.123+03:00","Creator":"Заявкина Анна Ильинична","Description":"<p>Привет&nbsp;мир</p>"},"Statuses":[{"Id":31,"Name":"В работе"}]}"#.into(),
        r#"{"TaskLifetimes":[{"Id":1,"Date":"2026-12-29T10:05:00","Editor":"Петрова Анна","Comments":"<b>Да</b><br/>нет","IsPublic":true,"StatusId":31}],"Paginator":{"Count":1,"Page":1,"PageCount":1}}"#.into(),
        "<html><body><p style=\"a:b\">Текст &amp; &#1087;&#x43F; <a href='https://hd.example/1'>ссылка</a><!-- c --><table><tr><td>1</td></tr></table></p></body></html>".into(),
        "Subject: =?utf-8?B?0J/RgNC40LLQtdGC?=\r\nFrom: =?utf-8?Q?=D0=90?= <a@hd.example>\r\nDate: Tue, 29 Dec 2026 10:05:00 +0300\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=windows-1251\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n=CF=F0\r\n--b1\r\nContent-Disposition: attachment; filename*=UTF-8''%D0%90.txt\r\n\r\nx\r\n--b1--\r\n".into(),
        "---\nid: 702180\ntitle: \"Не печатает: «принтер»\"\nstatus: В работе\n---\n# #702180 Не печатает\n\n## Переписка\n\n### 29.12.2026 10:05 — Петрова Анна Сергеевна\n\nТекст\n\n**Ход:** ждём Петрову, с 28.12.2026, до 12.01.2027\n".into(),
        "id\ttitle\tpath\n702180\tНе печатает\\tпринтер\ttickets/2026-12/702180.md\n\"a\"\"b\"\tс\tд\n".into(),
        "статус:\"в работе\" исполнитель:петров создана:01.12.2026-31.12.2026 #702180 принтер".into(),
        "Заказ 4600000000017 и код 010460000000001721abcDEF123456 91EE06 92aaaa 046000000000000017".into(),
        r#"{"result":true,"data":[{"article":"A-1","count":12,"codes":["010460000000001721abc"]}],"errors":null}"#.into(),
        "Напомнить: Подскажите\nПроверьте: Готово\nДлинная строка без двоеточия совсем".into(),
        "HTTP 500: Ошибка https://hd.example/api/task?login=ivan&password=secret Authorization: Basic aXZhbjpzZWNyZXQ=".into(),
    ];
    for f in std::fs::read_dir("tests/golden").unwrap().chain(std::fs::read_dir("tests/parity").unwrap()).flatten() {
        if let Ok(t) = std::fs::read_to_string(f.path()) {
            seeds.push(t);
        }
    }
    let (closed, lists, form) = (rules::ClosedNames::default(), conditions::Lists::default(), search::SearchFilter::default());
    let links = link::LinkParser::new("");
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    type F<'a> = (&'static str, Box<dyn Fn(&str) + 'a>);
    let all: Vec<F> = vec![
        ("html_to_text", Box::new(|s| drop(intraservice::html::html_to_text(s)))),
        ("legacy_text", Box::new(|s| drop(intraservice::html::legacy_text(s)))),
        ("page_text", Box::new(|s| drop(intraservice::html::page_text(s)))),
        ("decode_entities", Box::new(|s| drop(intraservice::html::decode_entities(s)))),
        ("parse::task", Box::new(|s| drop(intraservice::parse::task(s, 702180)))),
        ("parse::lifetime", Box::new(|s| drop(intraservice::parse::lifetime(s)))),
        ("parse::search", Box::new(|s| drop(intraservice::parse::search_with_cut(s)))),
        ("parse::statuses", Box::new(|s| drop(intraservice::parse::statuses(s)))),
        ("parse::refs", Box::new(|s| drop(intraservice::parse::refs(s, "Name", "Services")))),
        (
            "parse::date",
            Box::new(|s| {
                intraservice::parse::date(s);
            }),
        ),
        (
            "errors",
            Box::new(|s| {
                intraservice::errors::evidence(s);
                intraservice::errors::head(s, 40);
                intraservice::redact(s, &["secret", "ivan"]);
                intraservice::headline(s);
                intraservice::brief(s);
                intraservice::http_code(s);
                intraservice::is_transient(s);
            }),
        ),
        (
            "redirect",
            Box::new(|s| {
                intraservice::redirect_path("/api/task", s.as_bytes());
            }),
        ),
        ("mail eml", Box::new(|s| drop(mail::words("a.eml", s.as_bytes())))),
        ("mail msg", Box::new(|s| drop(mail::words("a.msg", s.as_bytes())))),
        ("tables csv", Box::new(|s| drop(tables::words("a.csv", s.as_bytes())))),
        ("marking numbers", Box::new(|s| drop(marking::numbers(s)))),
        ("marking answer", Box::new(|s| drop(marking::answer(s.as_bytes())))),
        (
            "pages",
            Box::new(|s| {
                pages::page("a.md", s);
                pages::article("a.md", s);
                pages::turn(s, "Петрова Анна Сергеевна");
            }),
        ),
        (
            "knowledge",
            Box::new(|s| {
                knowledge::in_text(s, "Петрова Анна Сергеевна", &closed);
                knowledge::last_word(s, "Петрова Анна Сергеевна");
                knowledge::short_name(s);
            }),
        ),
        ("similar", Box::new(|s| drop(similar::distinct(s, 50)))),
        (
            "table",
            Box::new(|s| {
                drop(export::table::records(s));
                export::table::cell(s);
                export::table::read_date(s);
            }),
        ),
        (
            "files",
            Box::new(|s| {
                export::files::file_name(702180, s, 40);
                export::files::unquote(s);
                export::files::disk_name(1, Some(s), 60);
                export::files::cut(s, 17);
                export::ask::cut(s, 100, "https://hd.example/1");
            }),
        ),
        (
            "conditions",
            Box::new(|s| {
                conditions::words(s);
                conditions::plain_words(s);
                drop(conditions::typed(s, &form, &lists));
                conditions::complete(s, &lists);
                conditions::number_of(s, &links);
                conditions::unquoted_number(s);
            }),
        ),
        (
            "reply phrases",
            Box::new(|s| {
                drop(reply::phrases(s));
                reply::first_name(s);
                reply::title(s);
            }),
        ),
        ("turns day", Box::new(|s| drop(turns::typed_day(s, today)))),
        (
            "search",
            Box::new(|s| {
                drop(search::parse_span(s, s, "Создана"));
                search::name_matches(s, "Петрова Анна Сергеевна");
                search::limit_of(s);
            }),
        ),
        (
            "link",
            Box::new(|s| {
                links.parse_link(s);
                links.parse(s);
            }),
        ),
    ];
    let secs: u64 = std::env::var("BROKEN_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(8);
    let mut r = Random(std::env::var("BROKEN_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(0x9E3779B97F4A7C15));
    let (start, mut n, mut slow) = (Instant::now(), 0u64, BTreeMap::<&str, (Duration, usize)>::new());
    // место → сколько раз, кто, самый короткий ввод и слова паники на нём
    let mut found: BTreeMap<String, (u64, &str, String, String)> = BTreeMap::new();
    while start.elapsed() < Duration::from_secs(secs) {
        let s = mutate(&mut r, &seeds);
        for (name, f) in &all {
            let t = Instant::now();
            if catch_unwind(AssertUnwindSafe(|| f(&s))).is_err() {
                let (at, words) = AT.lock().unwrap().clone();
                let e = found.entry(at).or_insert((0, name, s.clone(), words.clone()));
                e.0 += 1;
                if s.len() < e.2.len() {
                    (e.2, e.3) = (s.clone(), words);
                }
            }
            let d = t.elapsed();
            let w = slow.entry(name).or_default();
            if d > w.0 {
                *w = (d, s.len());
            }
            n += 1;
        }
    }
    // дальше паникует сама проверка: её слова — на экран
    drop(std::panic::take_hook());
    let tell = |(at, (k, name, s, words)): (&String, &(u64, &str, String, String))| format!("{name} ×{k}: {at} — {words}\n    ввод: {s:?}");
    println!("вызовов {n}, дольше всех {:?}", slow.iter().max_by_key(|(_, (d, _))| *d));
    assert!(n > 5_000, "проверка сама: вызовов всего {n}");
    assert!(found.is_empty(), "падения:\n  {}", found.iter().map(tell).collect::<Vec<_>>().join("\n  "));
    let hung: Vec<_> = slow.iter().filter(|(_, (d, _))| *d > LONG).collect();
    assert!(hung.is_empty(), "дольше {LONG:?}: {hung:?}");
}
