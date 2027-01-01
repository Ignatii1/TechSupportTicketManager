//! Слова ошибки для отчёта: отчёт уходит в базу и в GitHub, а ошибки приводят пути и адреса. В имени файла заявки — её название, в имени вложения —
//! что угодно, в папке профиля — имя человека. Секреты прячет `redact`, остальное — здесь.

use crate::intraservice::redact;

/// До скольких знаков.
const LONGEST: usize = 300;
/// Чем кончается путь, имя или адрес.
const ENDS: [char; 8] = ['"', '\'', '«', '»', '<', '>', '|', ':'];
/// Файлы самой программы и базы: их имена ничего не выдают.
const OWN: [&str; 14] = [
    "settings.json",
    "tickets.json",
    "errors.log",
    "diagnostics.json",
    "base-index.tsv",
    "index.lock",
    "TicketBoard.exe",
    "OPEN.md",
    "TICKETBOARD.md",
    "SCHEMA.md",
    "CLAUDE.md",
    "_index.md",
    "tickets.csv",
    ".git",
];

/// Первая строка, не длиннее `LONGEST`; без секретов, адресов, имён файлов и имени пользователя Windows.
pub fn public(text: &str) -> String {
    let line = redact(text.trim().lines().next().unwrap_or_default().trim(), &[]);
    let mut line = without_files(&without_profile(&without_questions(&without_addresses(&line))));
    if let Some((end, _)) = line.char_indices().nth(LONGEST) {
        line.truncate(end);
        line.push('…');
    }
    line
}

/// «https://сервер/…» → «https://…»: адрес говорит, где сервер, а беде всё равно.
fn without_addresses(line: &str) -> String {
    let mut parts = line.split("://");
    let mut said = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let end = part.find(|c: char| c.is_whitespace() || c != ':' && ENDS.contains(&c)).unwrap_or(part.len());
        said.push_str("://…");
        said.push_str(&part[end..]);
    }
    said
}

/// «api/task?search=…» → «api/task?…»: в вопросе серверу — слова, что искал человек.
fn without_questions(line: &str) -> String {
    let words = line.split_inclusive(char::is_whitespace);
    words
        .map(|word| match word.find('?') {
            Some(at) if !word[at + 1..].trim_end().is_empty() => format!("{}…{}", &word[..=at], &word[word.trim_end().len()..]),
            _ => word.to_string(),
        })
        .collect()
}

/// «C:\Users\ivanov\…» → «%USERPROFILE%\…», и на сетевой папке, и с косыми git («/c/Users/…»).
fn without_profile(line: &str) -> String {
    const USERS: &str = "\\users\\";
    // ASCII меняет регистр и косую, не меняя длины: место в этой копии — то же, что в строке
    let plain = line.to_ascii_lowercase().replace('/', "\\");
    let (mut said, mut from) = (String::new(), 0);
    while let Some(at) = plain[from..].find(USERS).map(|at| from + at) {
        let name = at + USERS.len();
        let end = plain[name..].find(|c| c == '\\' || ENDS.contains(&c)).map_or(plain.len(), |end| name + end);
        let drive = plain[from..at].strip_suffix(':').is_some_and(|before| before.ends_with(|c: char| c.is_ascii_lowercase()));
        if drive {
            said.push_str(&line[from..at - 2]);
            said.push_str("%USERPROFILE%");
        } else {
            said.push_str(&line[from..name]);
            said.push('…');
        }
        from = end;
    }
    said + &line[from..]
}

/// Имя файла — в конце пути или в кавычках — без него самого: «…\702180 — Название.md» → «…\….md».
fn without_files(line: &str) -> String {
    let (mut said, mut before) = (String::new(), ' ');
    for part in line.split_inclusive(ENDS) {
        let body = part.trim_end_matches(ENDS);
        let quoted = matches!(before, '«' | '"' | '\'');
        let name = body.rfind(['\\', '/']).map_or(if quoted { 0 } else { body.len() }, |slash| slash + 1);
        // и место в коде, где программа упала
        let ours = |name: &str| name.ends_with(".rs") || OWN.iter().any(|own| name.starts_with(own));
        let hidden = extension(&body[name..]).filter(|_| !ours(&body[name..]));
        match hidden {
            Some(dot) => {
                said.push_str(&body[..name]);
                said.push('…');
                said.push_str(&part[name + dot..]);
            }
            None => said.push_str(part),
        }
        before = part.chars().next_back().unwrap_or(before);
    }
    said
}

/// Где в имени начинается последнее расширение: точка и до пяти букв или цифр, за ними — не буква.
fn extension(name: &str) -> Option<usize> {
    let of = |(dot, _): (usize, &str)| {
        let tail = &name[dot + 1..];
        let long = tail.chars().take_while(|c| c.is_alphanumeric()).count();
        (1..=5).contains(&long).then_some(dot)
    };
    name.rmatch_indices('.').find_map(of)
}
