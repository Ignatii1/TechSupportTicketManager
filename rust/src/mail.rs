//! Слова письма (1.15.0): `.msg` Outlook и `.eml` — тема, от кого, кому, текст. Своё чтение, без новых пакетов: письмо приходит от чужих
//! людей, поэтому каждая граница проверена, а битый файл — ошибка словами, не паника.

use crate::export::visible;
use crate::intraservice::charset;
use crate::intraservice::html::html_to_text;
use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use chrono::{DateTime, Local, TimeZone};

/// Файл больше не читается.
const LIMIT: usize = 50 << 20;
/// Больше этого текста из письма не выходит.
const TEXT_LIMIT: usize = 1 << 20;
/// Столько байт тела разбирается: на мегабайт текста хватает и UTF-16, и разметки html.
const BODY_LIMIT: usize = 4 << 20;
/// Части письма в частях — не глубже: каждый уровень просматривает всё тело заново.
const DEPTH: usize = 16;
/// Столько вложений называется: тысячи папок могут ссылаться на один большой поток.
const ATTACHMENTS: usize = 500;
const BROKEN: &str = "файл письма повреждён";
const NOT_A_MAIL: &str = "это не письмо";
const RTF_ONLY: &str = "тело письма — в формате RTF, не прочитано";

/// Что прочитано из письма; пустого поля в словах нет.
#[derive(Default)]
struct Letter {
    subject: String,
    from: String,
    to: String,
    date: String,
    attachments: Vec<String>,
    body: String,
}

/// Строки письма сверху вниз: «Тема: …», «От: …», «Кому: …», «Дата: …», «Вложения: …», пустая, текст. `name` — имя файла: по окончанию видно,
/// какое это письмо.
pub fn words(name: &str, bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() > LIMIT {
        return Err("письмо больше 50 МБ — не читается".into());
    }
    let letter = match name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "msg" => msg(bytes)?,
        "eml" => eml(bytes)?,
        _ => return Err(NOT_A_MAIL.into()),
    };
    Ok(lines(letter))
}

fn lines(letter: Letter) -> Vec<String> {
    let files = letter.attachments.iter().map(|n| one_line(n)).collect::<Vec<_>>().join(", ");
    let head: Vec<String> = [
        ("Тема", one_line(&letter.subject)),
        ("От", one_line(&letter.from)),
        ("Кому", one_line(&letter.to)),
        ("Дата", one_line(&letter.date)),
        ("Вложения", files),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(label, value)| format!("{label}: {value}"))
    .collect();

    let body = visible(&letter.body).replace("\r\n", "\n");
    let gap = (!head.is_empty()).then_some("");
    let all = head.iter().map(String::as_str).chain(gap).chain(body.split(['\n', '\r']));
    let (mut out, mut left) = (Vec::new(), TEXT_LIMIT);
    for line in all {
        if left == 0 {
            break;
        }
        let mut end = line.len().min(left - 1);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        out.push(line[..end].to_string());
        left -= end + 1;
    }
    while out.last().is_some_and(|line| line.trim().is_empty()) {
        out.pop();
    }
    out
}

/// Значение заголовка — одной строкой: перенос внутри темы не должен притвориться строкой «От: …».
fn one_line(value: &str) -> String {
    visible(value).trim_end_matches('\0').replace(char::is_control, " ").trim().to_string()
}

fn date<Tz: TimeZone>(at: DateTime<Tz>) -> String {
    at.with_timezone(&Local).format("%d.%m.%Y %H:%M").to_string()
}

// ---------- составной файл (MS-CFB) ----------

/// Конец цепочки секторов.
const END: u32 = 0xFFFF_FFFE;
/// Соседа или вложенной записи в каталоге нет.
const NONE: u32 = 0xFFFF_FFFF;
/// Поток короче лежит кусочками по 64 байта в общем потоке.
const CUTOFF: u64 = 4096;
const PIECE: usize = 64;

/// Записи одной папки: имя и номер в каталоге.
type Folder = Vec<(String, u32)>;

struct Compound<'a> {
    bytes: &'a [u8],
    sector: usize,
    /// Номера секторов таблицы цепочек.
    fat: Vec<u32>,
    directory: Vec<u8>,
    /// Таблица цепочек кусочков и поток, в котором они лежат.
    mini_fat: Vec<u8>,
    mini: Vec<u8>,
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at.checked_add(4)?)?.try_into().ok().map(u32::from_le_bytes)
}

/// Цепочка от `start` до конца. Зациклившаяся до конца не доходит — её обрывает `limit`, число кусков в файле.
fn chain(start: u32, limit: usize, next: impl Fn(u32) -> Option<u32>) -> Option<Vec<u32>> {
    let (mut found, mut at) = (Vec::new(), start);
    while at != END {
        if found.len() >= limit {
            return None;
        }
        found.push(at);
        at = next(at)?;
    }
    Some(found)
}

/// Первые `size` байт цепочки; короче обещанного — отказ, а память берётся только под то, что в файле есть.
fn join<'b>(chain: &[u32], unit: usize, size: u64, piece: impl Fn(u32) -> Option<&'b [u8]>) -> Option<Vec<u8>> {
    if size > chain.len() as u64 * unit as u64 {
        return None;
    }
    let (mut out, mut left) = (Vec::new(), size as usize);
    for &n in chain {
        if left == 0 {
            break;
        }
        let take = left.min(unit);
        out.extend_from_slice(piece(n)?.get(..take)?);
        left -= take;
    }
    Some(out)
}

impl<'a> Compound<'a> {
    fn open(bytes: &'a [u8]) -> Option<Self> {
        let head = bytes.get(..512)?;
        let sector = match (number(head, 24)? >> 16, number(head, 28)?) {
            (3, 0x0009_FFFE) => 512,
            (4, 0x000C_FFFE) => 4096,
            _ => return None,
        };
        let tables = number(head, 44)? as usize;
        let sound = head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
            && number(head, 32)? & 0xFFFF == 6
            && u64::from(number(head, 56)?) == CUTOFF;
        if !sound || tables > bytes.len() / sector {
            return None;
        }
        let mut file = Compound { bytes, sector, fat: Vec::new(), directory: Vec::new(), mini_fat: Vec::new(), mini: Vec::new() };
        // номера первых 109 таблиц — в заголовке, остальные — в своей цепочке секторов
        let mut fat: Vec<u32> = (0..tables.min(109)).map(|k| number(head, 76 + k * 4)).collect::<Option<_>>()?;
        let mut more = number(head, 68)?;
        while fat.len() < tables {
            let list = file.sector(more)?;
            for k in 0..(sector / 4 - 1).min(tables - fat.len()) {
                fat.push(number(list, k * 4)?);
            }
            more = number(list, sector - 4)?;
        }
        file.fat = fat;
        file.directory = file.whole(number(head, 48)?)?;
        file.mini_fat = file.whole(number(head, 60)?)?;
        let (start, size) = file.place(0)?;
        file.mini = file.long(start, size)?;
        Some(file)
    }

    fn sector(&self, n: u32) -> Option<&'a [u8]> {
        let from = (n as usize).checked_add(1)?.checked_mul(self.sector)?;
        let rest = self.bytes.get(from..)?;
        rest.get(..rest.len().min(self.sector))
    }

    fn chain(&self, start: u32) -> Option<Vec<u32>> {
        let per = self.sector / 4;
        chain(start, self.bytes.len() / self.sector, |n| number(self.sector(*self.fat.get(n as usize / per)?)?, n as usize % per * 4))
    }

    fn long(&self, start: u32, size: u64) -> Option<Vec<u8>> {
        join(&self.chain(start)?, self.sector, size, |n| self.sector(n))
    }

    /// Служебная цепочка без объявленной длины — все её сектора.
    fn whole(&self, start: u32) -> Option<Vec<u8>> {
        let chain = self.chain(start)?;
        join(&chain, self.sector, (chain.len() * self.sector) as u64, |n| self.sector(n))
    }

    fn entry(&self, id: u32) -> Option<&[u8]> {
        let from = (id as usize).checked_mul(128)?;
        self.directory.get(from..from.checked_add(128)?)
    }

    /// Начало и размер потока записи; в версии 3 старшая половина размера — мусор (MS-CFB 2.6.1).
    fn place(&self, id: u32) -> Option<(u32, u64)> {
        let entry = self.entry(id)?;
        let high = if self.sector == 512 { 0 } else { u64::from(number(entry, 124)?) << 32 };
        Some((number(entry, 116)?, high | u64::from(number(entry, 120)?)))
    }

    fn stream(&self, id: u32) -> Option<Vec<u8>> {
        let (start, size) = self.place(id)?;
        if size >= CUTOFF {
            return self.long(start, size);
        }
        // пустой поток цепочки не имеет
        if size == 0 {
            return Some(Vec::new());
        }
        let chain = chain(start, self.mini.len() / PIECE, |n| number(&self.mini_fat, (n as usize).checked_mul(4)?))?;
        join(&chain, PIECE, size, |n| self.mini.get((n as usize).checked_mul(PIECE)?..))
    }

    /// Записи папки. Соседи связаны деревом; порядку имён не верим — обходим всё. `seen` общий на файл: запись, встреченная дважды, —
    /// цикл или чужая ветка.
    fn folder(&self, id: u32, seen: &mut [bool]) -> Option<Folder> {
        let (mut found, mut queue) = (Vec::new(), vec![number(self.entry(id)?, 76)?]);
        while let Some(id) = queue.pop() {
            if id == NONE {
                continue;
            }
            let entry = self.entry(id)?;
            if std::mem::replace(seen.get_mut(id as usize)?, true) {
                return None;
            }
            let length = usize::from(u16::from_le_bytes([entry[64], entry[65]])).min(64).saturating_sub(2);
            found.push((utf16(&entry[..length]), id));
            queue.push(number(entry, 68)?);
            queue.push(number(entry, 72)?);
        }
        Some(found)
    }
}

fn utf16(bytes: &[u8]) -> String {
    charset::decode(bytes, Some("utf-16le"))
}

// ---------- письмо Outlook (MS-OXMSG) ----------

struct Msg<'a> {
    file: Compound<'a>,
    seen: Vec<bool>,
}

fn find(folder: &Folder, name: &str) -> Option<u32> {
    folder.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|&(_, id)| id)
}

/// Число или дата из списка свойств: записи по 16 байт после заголовка длины `head`.
fn property(list: &[u8], head: usize, tag: u32) -> Option<u64> {
    let entry = list.get(head..)?.chunks_exact(16).find(|entry| number(entry, 0) == Some(tag))?;
    entry[8..].try_into().ok().map(u64::from_le_bytes)
}

/// Имя кодировки по номеру кодовой страницы. ponytail: незнакомая — 1251, письма здесь русские.
fn code_page(page: Option<u64>) -> &'static str {
    match page.map(|p| p & 0xFFFF_FFFF) {
        Some(65001) => "utf-8",
        Some(20866) => "koi8-r",
        Some(28591 | 1252) => "latin1",
        _ => "windows-1251",
    }
}

impl Msg<'_> {
    fn folder(&mut self, id: u32) -> Result<Folder, String> {
        self.file.folder(id, &mut self.seen).ok_or_else(|| BROKEN.into())
    }

    fn bytes(&self, folder: &Folder, name: &str) -> Result<Option<Vec<u8>>, String> {
        find(folder, name).map(|id| self.file.stream(id).ok_or_else(|| BROKEN.to_string())).transpose()
    }

    /// Строка свойства: UTF-16 (001F) или 8 бит в кодовой странице письма (001E).
    fn string(&self, folder: &Folder, id: &str, page: &str) -> Result<String, String> {
        let text = match self.bytes(folder, &format!("__substg1.0_{id}001F"))? {
            Some(wide) => utf16(&wide[..wide.len().min(BODY_LIMIT)]),
            None => match self.bytes(folder, &format!("__substg1.0_{id}001E"))? {
                Some(narrow) => charset::decode(&narrow[..narrow.len().min(BODY_LIMIT)], Some(page)),
                None => String::new(),
            },
        };
        Ok(text.trim_end_matches('\0').to_string())
    }

    /// Имя вложения; у вложенного письма без имени — по его теме.
    fn attachment(&mut self, id: u32, page: &str) -> Result<String, String> {
        let folder = self.folder(id)?;
        for tag in ["3707", "3704", "3001"] {
            let name = self.string(&folder, tag, page)?;
            if !name.is_empty() {
                return Ok(name);
            }
        }
        let Some(inner) = find(&folder, "__substg1.0_3701000D") else { return Ok("без имени".into()) };
        let inner = self.folder(inner)?;
        let subject = self.string(&inner, "0037", page)?;
        Ok(mail_name(&subject))
    }
}

fn mail_name(subject: &str) -> String {
    if subject.is_empty() { "письмо".into() } else { format!("письмо «{subject}»") }
}

fn msg(bytes: &[u8]) -> Result<Letter, String> {
    let file = Compound::open(bytes).ok_or(BROKEN)?;
    let mut seen = vec![false; file.directory.len() / 128];
    *seen.first_mut().ok_or(BROKEN)? = true;
    let mut msg = Msg { file, seen };
    let root = msg.folder(0)?;
    // без списка свойств это другой составной файл: документ Word, таблица
    let list = msg.bytes(&root, "__properties_version1.0")?.ok_or(NOT_A_MAIL)?;
    let page = code_page(property(&list, 32, 0x3FFD_0003));

    let mut body = msg.string(&root, "1000", page)?;
    if body.is_empty() {
        let html = msg.bytes(&root, "__substg1.0_10130102")?.unwrap_or_default();
        if !html.is_empty() {
            let html_page = property(&list, 32, 0x3FDE_0003).map_or(page, |p| code_page(Some(p)));
            let html = charset::decode(&html[..html.len().min(BODY_LIMIT)], Some(html_page));
            body = html_to_text(html.trim_end_matches('\0')).unwrap_or_default();
        } else if find(&root, "__substg1.0_10090102").is_some() {
            body = RTF_ONLY.into();
        }
    }

    // FILETIME: 100 нс с 1601 года, UTC
    let sent = [0x0039_0040, 0x0E06_0040].into_iter().find_map(|tag| property(&list, 32, tag).filter(|&t| t != 0));
    let sent = sent.and_then(|t| DateTime::from_timestamp((t / 10_000_000) as i64 - 11_644_473_600, 0));

    // номер вложения в имени папки — шестнадцатеричный постоянной ширины, так что по алфавиту — по порядку
    let mut folders: Vec<(String, u32)> =
        root.iter().filter(|(n, _)| n.starts_with("__attach_version1.0_#")).map(|(n, id)| (n.to_ascii_uppercase(), *id)).collect();
    folders.sort();
    let attachments = folders.into_iter().take(ATTACHMENTS).map(|(_, id)| msg.attachment(id, page)).collect::<Result<_, _>>()?;

    Ok(Letter {
        subject: msg.string(&root, "0037", page)?,
        from: msg.string(&root, "0C1A", page)?,
        to: msg.string(&root, "0E04", page)?,
        date: sent.map(date).unwrap_or_default(),
        attachments,
        body,
    })
}

// ---------- `.eml` (RFC 5322, 2045, 2047, 2231) ----------

/// Заголовки, которые читаются; первый из повторов.
#[derive(Default)]
struct Headers {
    subject: Option<Vec<u8>>,
    from: Option<Vec<u8>>,
    to: Option<Vec<u8>>,
    date: Option<Vec<u8>>,
    kind: Option<Vec<u8>>,
    encoding: Option<Vec<u8>>,
    disposition: Option<Vec<u8>>,
}

impl Headers {
    fn slot(&mut self, name: &[u8]) -> Option<&mut Option<Vec<u8>>> {
        Some(match name.to_ascii_lowercase().as_slice() {
            b"subject" => &mut self.subject,
            b"from" => &mut self.from,
            b"to" => &mut self.to,
            b"date" => &mut self.date,
            b"content-type" => &mut self.kind,
            b"content-transfer-encoding" => &mut self.encoding,
            b"content-disposition" => &mut self.disposition,
            _ => return None,
        })
    }
}

fn without_newline(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// Заголовки и то, что после пустой строки.
fn split(bytes: &[u8]) -> (Headers, &[u8]) {
    let (mut headers, mut rest) = (Headers::default(), bytes);
    let mut current: Option<(Vec<u8>, Vec<u8>)> = None;
    let keep = |headers: &mut Headers, header: Option<(Vec<u8>, Vec<u8>)>| {
        if let Some((name, value)) = header
            && let Some(slot) = headers.slot(&name)
        {
            slot.get_or_insert_with(|| value.trim_ascii().to_vec());
        }
    };
    while !rest.is_empty() {
        let end = rest.iter().position(|&b| b == b'\n').map_or(rest.len(), |at| at + 1);
        let (line, after) = rest.split_at(end);
        rest = after;
        let line = without_newline(line);
        if line.is_empty() {
            break;
        }
        if matches!(line[0], b' ' | b'\t') {
            if let Some((_, value)) = &mut current {
                value.extend_from_slice(line);
            }
        } else {
            keep(&mut headers, current.take());
            if let Some(colon) = line.iter().position(|&b| b == b':') {
                current = Some((line[..colon].trim_ascii_end().to_vec(), line[colon + 1..].to_vec()));
            }
        }
    }
    keep(&mut headers, current);
    (headers, rest)
}

/// Байты без названной (или незнакомой) кодировки: UTF-8, если это он, иначе windows-1251. Буква, отрезанная пределом в конце, — не в счёт.
fn text(bytes: &[u8], name: Option<&str>) -> String {
    let name = name.filter(|n| charset::known(Some(n))).unwrap_or_else(|| match std::str::from_utf8(bytes) {
        Err(e) if e.error_len().is_some() => "windows-1251",
        _ => "utf-8",
    });
    charset::decode(bytes, Some(name))
}

/// Ошибки выравнивания и лишние знаки прощаются, как в почтовых программах.
fn base64(bytes: &[u8]) -> Vec<u8> {
    const LENIENT: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true).with_decode_padding_mode(DecodePaddingMode::Indifferent),
    );
    let mut clean: Vec<u8> = bytes.iter().copied().filter(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/')).collect();
    if clean.len() % 4 == 1 {
        clean.pop();
    }
    LENIENT.decode(clean).unwrap_or_default()
}

/// Quoted-printable и его родня: `mark` и две шестнадцатеричные цифры — байт, «=» в конце строки — перенос.
fn unescape(bytes: &[u8], mark: u8) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|&b| char::from(b).to_digit(16));
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0);
    while let Some(&b) = bytes.get(at) {
        at += 1;
        if b != mark {
            out.push(b);
        } else if let (Some(high), Some(low)) = (hex(bytes.get(at)), hex(bytes.get(at + 1))) {
            out.push((high * 16 + low) as u8);
            at += 2;
        } else {
            let space = bytes[at..].iter().take_while(|b| matches!(b, b' ' | b'\t' | b'\r')).count();
            match bytes.get(at + space) {
                Some(b'\n') if mark == b'=' => at += space + 1,
                _ => out.push(b),
            }
        }
    }
    out
}

/// Слово «=?кодировка?B|Q?текст?=» в начале `raw`: кодировка, байты и длина слова. Ищется только до ближайшего «?» — тысячи начал без конца
/// не делают чтение квадратичным.
fn encoded_word(raw: &[u8]) -> Option<(String, Vec<u8>, usize)> {
    let question = |from: usize| Some(from + raw.get(from..)?.iter().position(|&b| b == b'?')?);
    let name = question(2)?;
    let kind = raw.get(name + 1)?.to_ascii_uppercase();
    if raw.get(name + 2) != Some(&b'?') {
        return None;
    }
    let end = question(name + 3)?;
    if raw.get(end + 1) != Some(&b'=') {
        return None;
    }
    let coded = &raw[name + 3..end];
    let bytes = match kind {
        b'B' => base64(coded),
        b'Q' => unescape(&coded.iter().map(|&b| if b == b'_' { b' ' } else { b }).collect::<Vec<_>>(), b'='),
        _ => return None,
    };
    // «utf-8*ru» — язык после звёздочки (RFC 2231)
    let charset = String::from_utf8_lossy(&raw[2..name]).split('*').next().unwrap_or_default().to_ascii_lowercase();
    Some((charset, bytes, end + 2))
}

/// Значение заголовка с закодированными словами. Соседние слова одной кодировки декодируются вместе: программы режут букву пополам.
fn decode_words(raw: &[u8]) -> String {
    let mut out = String::new();
    let mut pending: Option<(String, Vec<u8>)> = None;
    let flush = |out: &mut String, pending: &mut Option<(String, Vec<u8>)>| {
        if let Some((name, bytes)) = pending.take() {
            out.push_str(&text(&bytes, Some(&name)));
        }
    };
    let (mut plain, mut at) = (0, 0);
    while let Some(found) = raw.get(at..).and_then(|rest| rest.windows(2).position(|w| w == b"=?")) {
        let start = at + found;
        let Some((name, bytes, length)) = encoded_word(&raw[start..]) else {
            at = start + 2;
            continue;
        };
        let between = &raw[plain..start];
        if pending.is_none() || !between.trim_ascii().is_empty() {
            flush(&mut out, &mut pending);
            out.push_str(&text(between, None));
        }
        match &mut pending {
            Some((same, collected)) if *same == name => collected.extend(bytes),
            _ => {
                flush(&mut out, &mut pending);
                pending = Some((name, bytes));
            }
        }
        at = start + length;
        plain = at;
    }
    flush(&mut out, &mut pending);
    out.push_str(&text(&raw[plain..], None));
    out
}

/// «значение; имя=…; имя="…"»: значение строчными и параметры с именами строчными.
fn parameters(raw: &[u8]) -> (String, Vec<(String, Vec<u8>)>) {
    let mut pieces = vec![Vec::new()];
    let (mut quoted, mut escaped) = (false, false);
    // пробелы по краям — не часть значения, а внутри кавычек — часть: имя режут и по ним. До `kept` кусок уже не короче
    let mut kept = 0;
    for &b in raw {
        if std::mem::take(&mut escaped) {
        } else if quoted && b == b'\\' {
            escaped = true;
            continue;
        } else if b == b'"' {
            quoted = !quoted;
            continue;
        } else if b == b';' && !quoted {
            pieces.last_mut().into_iter().for_each(|piece| piece.truncate(kept));
            pieces.push(Vec::new());
            kept = 0;
            continue;
        }
        let Some(piece) = pieces.last_mut() else { break };
        let outside = !quoted && b.is_ascii_whitespace();
        if !(outside && piece.last().is_none_or(|&last| last == b'=')) {
            piece.push(b);
            kept = if outside { kept } else { piece.len() };
        }
    }
    pieces.last_mut().into_iter().for_each(|piece| piece.truncate(kept));
    let mut pieces = pieces.into_iter();
    let value = String::from_utf8_lossy(&pieces.next().unwrap_or_default()).trim().to_ascii_lowercase();
    let named = pieces.filter_map(|piece| {
        let equals = piece.iter().position(|&b| b == b'=')?;
        let name = String::from_utf8_lossy(&piece[..equals]).trim().to_ascii_lowercase();
        Some((name, piece[equals + 1..].to_vec()))
    });
    (value, named.collect())
}

/// Параметр словами: обычный, `имя*=кодировка''%XX` или кусками `имя*0*`, `имя*1` (RFC 2231).
fn parameter(all: &[(String, Vec<u8>)], name: &str) -> Option<String> {
    let get = |key: String| all.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_slice());
    if let Some(plain) = get(name.into()) {
        return Some(decode_words(plain));
    }
    let (mut bytes, mut charset) = (Vec::new(), None);
    let mut add = |mut value: &[u8], coded: bool, first: bool| {
        if !coded {
            bytes.extend_from_slice(value);
            return;
        }
        let mut quotes = value.splitn(3, |&b| b == b'\'');
        if let (true, Some(set), Some(_), Some(rest)) = (first, quotes.next(), quotes.next(), quotes.next()) {
            charset = Some(String::from_utf8_lossy(set).to_ascii_lowercase());
            value = rest;
        }
        bytes.extend(unescape(value, b'%'));
    };
    if let Some(whole) = get(format!("{name}*")) {
        add(whole, true, true);
    } else {
        // ponytail: не больше 100 кусков — это уже имя в несколько килобайт
        for n in 0..100 {
            match (get(format!("{name}*{n}*")), get(format!("{name}*{n}"))) {
                (Some(coded), _) => add(coded, true, n == 0),
                (None, Some(plain)) => add(plain, false, n == 0),
                _ => break,
            }
        }
    }
    (!bytes.is_empty()).then(|| text(&bytes, charset.as_deref()))
}

/// Что собрано из частей: первый простой текст и первый html, имена вложений.
#[derive(Default)]
struct Parts {
    plain: String,
    html: String,
    attachments: Vec<String>,
}

impl Parts {
    fn read(&mut self, headers: &Headers, body: &[u8], depth: usize) {
        let (kind, params) = parameters(headers.kind.as_deref().unwrap_or(b"text/plain"));
        if kind.starts_with("multipart/") {
            let boundary = parameter(&params, "boundary").filter(|b| !b.is_empty());
            if let Some(boundary) = boundary.filter(|_| depth < DEPTH) {
                for part in between(body, boundary.as_bytes()) {
                    let (headers, body) = split(part);
                    self.read(&headers, body, depth + 1);
                }
            }
            return;
        }
        let (disposition, disposed) = parameters(headers.disposition.as_deref().unwrap_or_default());
        let name = parameter(&disposed, "filename").or_else(|| parameter(&params, "name")).filter(|n| !n.is_empty());
        let mail = kind == "message/rfc822";
        if mail || disposition == "attachment" || name.is_some() {
            self.attachments.push(name.unwrap_or_else(|| {
                if mail { mail_name(&decode_words(&split(body).0.subject.unwrap_or_default())) } else { "без имени".into() }
            }));
            return;
        }
        let into = match kind.as_str() {
            "text/plain" | "" => &mut self.plain,
            "text/html" => &mut self.html,
            _ => return,
        };
        if !into.is_empty() {
            return;
        }
        let encoding = headers.encoding.as_deref().unwrap_or_default().to_ascii_lowercase();
        let mut bytes = match encoding.as_slice() {
            b"base64" => base64(body),
            b"quoted-printable" => unescape(body, b'='),
            _ => body.to_vec(),
        };
        bytes.truncate(BODY_LIMIT);
        let decoded = text(&bytes, parameter(&params, "charset").as_deref());
        if !decoded.trim().is_empty() {
            *into = decoded;
        }
    }
}

/// Части между строками «--граница»; последняя «--граница--» кончает, а без неё часть идёт до конца.
fn between<'a>(body: &'a [u8], boundary: &[u8]) -> Vec<&'a [u8]> {
    let (mut parts, mut start, mut at) = (Vec::new(), None, 0);
    for line in body.split_inclusive(|&b| b == b'\n') {
        let tail = without_newline(line).trim_ascii_end().strip_prefix(b"--").and_then(|l| l.strip_prefix(boundary));
        if let Some(tail @ (b"" | b"--")) = tail {
            // перевод строки перед границей принадлежит ей
            if let Some(from) = start {
                parts.push(without_newline(&body[from..at]));
            }
            start = (tail != b"--").then_some(at + line.len());
            if start.is_none() {
                break;
            }
        }
        at += line.len();
    }
    parts.extend(start.map(|from| &body[from..]));
    parts
}

fn eml(mut bytes: &[u8]) -> Result<Letter, String> {
    // строка почтового ящика «From …» — не заголовок
    if bytes.starts_with(b"From ") {
        bytes = bytes.iter().position(|&b| b == b'\n').map_or(&[], |at| &bytes[at + 1..]);
    }
    let first = bytes.split(|&b| b == b'\n').next().unwrap_or_default();
    let header = first.iter().position(|&b| b == b':').is_some_and(|colon| colon > 0 && first[..colon].iter().all(u8::is_ascii_graphic));
    let (headers, body) = split(bytes);
    let known = [&headers.subject, &headers.from, &headers.to, &headers.date, &headers.kind];
    if !header || known.iter().all(|h| h.is_none()) && !first.to_ascii_lowercase().starts_with(b"received:") {
        return Err(NOT_A_MAIL.into());
    }
    let mut parts = Parts::default();
    parts.read(&headers, body, 0);
    let value = |raw: &Option<Vec<u8>>| raw.as_deref().map(decode_words).unwrap_or_default();
    let sent = value(&headers.date);
    Ok(Letter {
        subject: value(&headers.subject),
        from: value(&headers.from),
        to: value(&headers.to),
        // непонятная дата остаётся как написана
        date: DateTime::parse_from_rfc2822(&sent).map_or(sent, date),
        attachments: parts.attachments,
        body: if parts.plain.is_empty() { html_to_text(&parts.html).unwrap_or_default() } else { parts.plain },
    })
}
