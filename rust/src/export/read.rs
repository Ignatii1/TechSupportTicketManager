//! Файл заявки из базы — обратно в слова человека: описание и комментарии, разметка снята (`export::escape` наоборот).

use super::{SOURCE_NAME, containers, letter, one_line, table};
use crate::rules::{fold, same_name};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Component, Path};

/// Запись переписки из файла заявки.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comment {
    /// Как в файле: «12.10.2026 09:42» или «без даты».
    pub when: String,
    pub author: String,
    pub internal: bool,
    /// Новый статус, если он на этой записи сменился.
    pub status: String,
    pub text: String,
}

impl Comment {
    /// Запись не человека: робота Интрасервиса (эскалация, автоматическое закрытие) или о согласовании.
    pub fn automatic(&self) -> bool {
        fold(&self.author) == fold("IntraService") || approved_by(&self.text).is_some_and(|name| same_name(&name, &self.author))
    }
}

/// Кто согласовал — если это запись о согласовании, «Пользователь … согласовал заявку.»: её пишет сервер от имени согласовавшего.
pub fn approved_by(text: &str) -> Option<String> {
    let text = one_line(text);
    let name = text.strip_prefix("Пользователь ")?.trim_end_matches('.').strip_suffix(" согласовал заявку")?;
    Some(name.to_string())
}

/// Файл больше этого — не файл заявки: читать незачем.
pub(super) const LIMIT: u64 = 4 * 1024 * 1024;

/// Текст файла заявки по пути от корня базы; путь вон из базы, нет файла, не прочитать — None.
pub fn text(dir: &Path, file: &str) -> Option<String> {
    checked_text(dir, file).ok().flatten()
}

/// То же, но «не прочитался» — ошибкой: в другой раз прочтётся. None — это не файл заявки: путь вон из базы, не .md, слишком большой.
pub(crate) fn checked_text(dir: &Path, file: &str) -> io::Result<Option<String>> {
    // путь берётся из таблицы, а она приезжает по git: только вниз от корня и только .md
    let path = Path::new(file);
    if !file.ends_with(".md") || !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    File::open(dir.join(path))?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&bytes);
    Ok(Some(text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string()))
}

/// Без замен, что прячут html и команды плагинов (`inert`): только они есть и в свойствах файла, а значит и в таблице.
pub(super) fn unentity(text: &str) -> String {
    text.replace("&lt;", "<").replace("%&#37;", "%%").replace("&#36;=", "$=")
}

/// Без «\» перед «#слово» и без замен `inert`.
fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let tag = c == '\\' && chars.peek() == Some(&'#') && chars.clone().nth(1).is_some_and(letter);
        if !tag {
            out.push(c);
        }
    }
    unentity(&out)
}

/// Без «\», что `escape` ставит по началу строки: перед «#», оградой кода и чертой «---».
fn unstarted(line: &str) -> String {
    let body = line.trim_start();
    if let Some(rest) = body.strip_prefix('\\')
        && rest.starts_with('#')
        && !rest[1..].starts_with(letter)
    {
        return format!("{}{rest}", &line[..line.len() - body.len()]);
    }
    let inner = &body[containers(body)..];
    if inner.starts_with("\\```") || inner.starts_with("\\~~~") {
        return format!("{}{}", &line[..line.len() - inner.len()], &inner[1..]);
    }
    match line.strip_prefix('\\') {
        Some(rest) if matches!(rest.trim(), "---" | "***" | "___") => rest.to_string(),
        _ => line.to_string(),
    }
}

/// Без разметки, что добавила выгрузка.
pub fn plain(text: &str) -> String {
    let lines: Vec<String> = text.split('\n').map(|l| inline(&unstarted(l))).collect();
    lines.join("\n")
}

/// Строки раздела «## name» — только у нашего файла заявки (`source` в свойствах). Свой «## » в тексте заявки экранирован.
fn section<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let mut lines = text.lines();
    let source = format!("source: {SOURCE_NAME}");
    let mut ours = false;
    if lines.next() != Some("---") {
        return Vec::new();
    }
    for line in lines.by_ref().take_while(|l| *l != "---") {
        ours |= line == source;
    }
    if !ours {
        return Vec::new();
    }
    let heading = format!("## {name}");
    lines.skip_while(|l| *l != heading).skip(1).take_while(|l| !l.starts_with("## ")).collect()
}

/// Свойство файла заявки; нет — пусто.
pub fn prop(text: &str, key: &str) -> String {
    super::files::props_of(text).as_ref().and_then(|p| super::files::prop(p, key)).map(unentity).unwrap_or_default()
}

/// Файл заявки, что написала выгрузка.
pub fn ours(text: &str) -> bool {
    super::files::props_of(text).is_some_and(|p| super::files::ours_props(&p))
}

/// Список в свойстве файла заявки (`["a", "b"]`); нет — пусто.
pub fn list(text: &str, key: &str) -> Vec<String> {
    let props = super::files::props_of(text).unwrap_or_default();
    table::items(super::files::prop(&props, key).unwrap_or_default()).into_iter().map(|name| unentity(&name)).collect()
}

/// Раздел «Описание»; описания нет — пусто.
pub fn description(text: &str) -> String {
    let body = section(text, "Описание").join("\n");
    match body.trim() {
        "_Описания нет._" => String::new(),
        body => plain(body),
    }
}

/// Запись по заголовку («когда — кто (внутренний) · статус «…»») и строкам под ним.
fn comment(head: &str, body: &[&str]) -> Comment {
    let (when, mut author) = head.split_once(" — ").unwrap_or((head, ""));
    let mut status = "";
    if let Some((before, after)) = author.rsplit_once(" · статус «")
        && let Some(name) = after.strip_suffix('»')
    {
        (author, status) = (before, name);
    }
    let internal = author.strip_suffix(" (внутренний)");
    Comment {
        when: when.to_string(),
        author: inline(internal.unwrap_or(author)),
        internal: internal.is_some(),
        status: inline(status),
        text: plain(body.join("\n").trim()),
    }
}

/// Раздел «Переписка» по порядку файла.
pub fn comments(text: &str) -> Vec<Comment> {
    let mut records: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in section(text, "Переписка") {
        if let Some(head) = line.strip_prefix("### ") {
            records.push((head, Vec::new()));
        } else if let Some((_, body)) = records.last_mut() {
            body.push(line);
        }
    }
    records.iter().map(|(head, body)| comment(head, body)).collect()
}
