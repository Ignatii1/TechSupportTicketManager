//! Слова письма (1.15.0, карточка S3): `.msg` Outlook (составной файл — MS-CFB, что в нём где — MS-OXMSG) и `.eml` (RFC 5322, 2045, 2047)
//! — «Тема», «От», «Кому», «Дата», «Вложения», пустая строка, текст. Образцы собирает сама проверка: `compound` пишет составной файл, как
//! Outlook, но с цепочками вперемежку; люди и адреса выдуманы. Битое письмо — прежние слова или отказ по-русски: без паники, зависания
//! и гигабайтов памяти.

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use ticketboard::intraservice::html::html_to_text;
use ticketboard::mail::words;

type Words = Result<Vec<String>, String>;

const RTF_ONLY: &str = "тело письма — в формате RTF, не прочитано";
/// Больше этого текста из письма не выходит.
const MEGABYTE: usize = 1 << 20;

// ---------- память: сколько поток занял разом ----------

struct Counted;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn count(by: isize) {
    let _ = LIVE.try_with(|live| {
        live.set(live.get() + by);
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(live.get())));
    });
}

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size as isize - layout.size() as isize);
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static MEMORY: Counted = Counted;

/// Ответ и сколько памяти чтение заняло на пике.
fn measured(name: &str, bytes: &[u8]) -> (Words, usize) {
    let before = LIVE.get();
    PEAK.set(before);
    let got = words(name, bytes);
    (got, (PEAK.get() - before).max(0) as usize)
}

// ---------- составной файл ----------

const END: u32 = 0xFFFF_FFFE;
/// Свободный сектор; в каталоге — «соседа нет».
const NONE: u32 = 0xFFFF_FFFF;
/// Поток короче лежит кусочками по 64 байта в общем потоке.
const CUTOFF: usize = 4096;

#[derive(Clone)]
enum Node {
    Stream(String, Vec<u8>),
    Storage(String, Vec<Node>),
}

/// Как в папке связаны соседи.
#[derive(Clone, Copy, Debug)]
enum Tree {
    /// Красно-чёрное дерево, как у Outlook.
    Balanced,
    /// Цепочкой влево или вправо — так пишут программы попроще.
    Left,
    Right,
    /// Дерево, где порядок имён перепутан: поиск по нему ничего не найдёт.
    Jumbled,
}

struct Entry<'a> {
    path: String,
    kind: u8,
    black: bool,
    /// Сосед слева, сосед справа, первый внутри.
    links: [u32; 3],
    start: u32,
    data: &'a [u8],
}

struct Compound {
    bytes: Vec<u8>,
    sector: usize,
    /// Сектора таблицы, таблицы кусочков и продолжения списка таблиц.
    fat: Vec<u32>,
    mini_fat: Vec<u32>,
    difat: Vec<u32>,
    /// Путь и место записи каталога.
    entries: Vec<(String, usize)>,
}

impl Compound {
    /// Место записи каталога; корень — "".
    #[track_caller]
    fn entry(&self, path: &str) -> usize {
        self.entries.iter().find(|(p, _)| p == path).unwrap_or_else(|| panic!("в образце нет «{path}»")).1
    }

    fn sectors(&self) -> u32 {
        (self.bytes.len() / self.sector - 1) as u32
    }

    fn cell(&self, table: &[u32], number: u32) -> usize {
        let per = self.sector / 4;
        (table[number as usize / per] as usize + 1) * self.sector + number as usize % per * 4
    }

    fn long_cell(&self, sector: u32) -> usize {
        self.cell(&self.fat, sector)
    }

    fn short_cell(&self, piece: u32) -> usize {
        self.cell(&self.mini_fat, piece)
    }

    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap())
    }

    /// Тот же файл, где с места `at` — другие байты.
    fn with(&self, at: usize, bytes: &[u8]) -> Vec<u8> {
        let mut out = self.bytes.clone();
        out[at..at + bytes.len()].copy_from_slice(bytes);
        out
    }
}

/// Номера секторов каждой цепочки: вперёд, но вперемежку; короткие — в конце файла, за длинными.
fn places(counts: &[usize]) -> Vec<Vec<u32>> {
    let mut all: Vec<(usize, usize)> = counts.iter().enumerate().flat_map(|(i, &n)| (0..n).map(move |k| (n - k, i))).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut places = vec![Vec::new(); counts.len()];
    for (number, (_, i)) in all.into_iter().enumerate() {
        places[i].push(number as u32);
    }
    places
}

fn link(table: &mut [u32], chain: &[u32]) {
    for (k, &sector) in chain.iter().enumerate() {
        table[sector as usize] = chain.get(k + 1).copied().unwrap_or(END);
    }
}

fn lay(out: &mut [u8], unit: usize, chain: &[u32], data: &[u8]) {
    for (piece, &number) in data.chunks(unit).zip(chain) {
        out[number as usize * unit..][..piece.len()].copy_from_slice(piece);
    }
}

/// То же, а остаток последнего куска — чужие буквы: место в файле Outlook берёт вторично, и за концом потока лежит что угодно.
fn lay_over_old(out: &mut [u8], unit: usize, chain: &[u32], data: &[u8]) {
    lay(out, unit, chain, data);
    if let (Some(&last), used @ 1..) = (chain.last(), data.len() % unit) {
        out[last as usize * unit..][used..unit].fill(b'Z');
    }
}

fn numbers(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|n| n.to_le_bytes()).collect()
}

/// Записи папки — в каталог, в порядке создания; ответ — с которой начинать обход.
fn add<'a>(entries: &mut Vec<Entry<'a>>, folder: &str, nodes: &'a [Node], tree: Tree) -> u32 {
    let mut ids = Vec::new();
    for node in nodes {
        let id = entries.len();
        ids.push(id);
        let (name, kind, data) = match node {
            Node::Stream(name, data) => (name, 2, data.as_slice()),
            Node::Storage(name, _) => (name, 1, [].as_slice()),
        };
        let path = format!("{folder}/{name}");
        entries.push(Entry { path: path.clone(), kind, black: true, links: [NONE; 3], start: if kind == 2 { END } else { 0 }, data });
        if let Node::Storage(_, inside) = node {
            entries[id].links[2] = add(entries, &path, inside, tree);
        }
    }
    // порядок MS-CFB: короткое имя раньше, равные — по буквам
    ids.sort_by_cached_key(|&id| (entries[id].path.len(), entries[id].path.to_uppercase()));
    match tree {
        Tree::Left => ids.iter().fold(NONE, |below, &id| {
            entries[id].links[0] = below;
            id as u32
        }),
        Tree::Right => ids.iter().rev().fold(NONE, |below, &id| {
            entries[id].links[1] = below;
            id as u32
        }),
        Tree::Balanced => balance(entries, &ids, ids.len(), 0),
        Tree::Jumbled => {
            ids.reverse();
            balance(entries, &ids, ids.len(), 0)
        }
    }
}

/// Середина — корень; красные — только на последнем, неполном этаже.
fn balance(entries: &mut [Entry], ids: &[usize], all: usize, floor: u32) -> u32 {
    let Some(&id) = ids.get(ids.len() / 2) else { return NONE };
    entries[id].black = floor < all.ilog2() || (all + 1).is_power_of_two();
    entries[id].links[0] = balance(entries, &ids[..ids.len() / 2], all, floor + 1);
    entries[id].links[1] = balance(entries, &ids[ids.len() / 2 + 1..], all, floor + 1);
    id as u32
}

/// Составной файл: версия 3 с секторами по 512 байт или 4 — по 4096.
fn compound(nodes: &[Node], sector: usize, tree: Tree) -> Compound {
    let per = sector / 4;
    let mut entries = vec![Entry { path: String::new(), kind: 5, black: true, links: [NONE; 3], start: END, data: &[] }];
    entries[0].links[2] = add(&mut entries, "", nodes, tree);

    let short: Vec<usize> = (0..entries.len()).filter(|&i| (1..CUTOFF).contains(&entries[i].data.len())).collect();
    let long: Vec<usize> = (0..entries.len()).filter(|&i| entries[i].data.len() >= CUTOFF).collect();
    let pieces = places(&short.iter().map(|&i| entries[i].data.len().div_ceil(64)).collect::<Vec<_>>());
    let count: usize = pieces.iter().map(Vec::len).sum();
    let mut pool = vec![0; count * 64];
    let mut mini = vec![NONE; count.next_multiple_of(per)];
    for (&i, chain) in short.iter().zip(&pieces) {
        lay_over_old(&mut pool, 64, chain, entries[i].data);
        link(&mut mini, chain);
        entries[i].start = chain[0];
    }

    let slots = entries.len().next_multiple_of(sector / 128);
    let mut sizes = vec![pool.len(), slots * 128, mini.len() * 4];
    sizes.extend(long.iter().map(|&i| entries[i].data.len()));
    let chains = places(&sizes.iter().map(|n| n.div_ceil(sector)).collect::<Vec<_>>());
    for (&i, chain) in long.iter().zip(&chains[3..]) {
        entries[i].start = chain[0];
    }
    entries[0].start = chains[0].first().copied().unwrap_or(END);

    let used: usize = chains.iter().map(Vec::len).sum();
    let (mut tables, mut more) = (0, 0);
    while tables * per < used + tables + more || more * (per - 1) + 109 < tables {
        tables = (used + tables + more).div_ceil(per);
        more = tables.saturating_sub(109).div_ceil(per - 1);
    }
    let table: Vec<u32> = (used..used + tables).map(|n| n as u32).collect();
    let list: Vec<u32> = (used + tables..used + tables + more).map(|n| n as u32).collect();
    let mut fat = vec![NONE; tables * per];
    chains.iter().for_each(|chain| link(&mut fat, chain));
    table.iter().for_each(|&n| fat[n as usize] = 0xFFFF_FFFD);
    list.iter().for_each(|&n| fat[n as usize] = 0xFFFF_FFFC);

    let mut directory = Vec::with_capacity(slots * 128);
    for entry in &entries {
        let name = entry.path.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("Root Entry");
        let mut units: Vec<u16> = name.encode_utf16().collect();
        assert!(units.len() < 32, "имя в составном файле длиннее 31 знака: {name}");
        let length = (units.len() as u16 + 1) * 2;
        units.resize(32, 0);
        directory.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        directory.extend(length.to_le_bytes());
        directory.extend([entry.kind, u8::from(entry.black)]);
        directory.extend(numbers(&entry.links));
        directory.extend([0; 36]); // код, состояние, время создания и правки
        directory.extend(entry.start.to_le_bytes());
        directory.extend((if entry.kind == 5 { pool.len() } else { entry.data.len() } as u64).to_le_bytes());
    }
    for _ in entries.len()..slots {
        directory.extend([0; 68]);
        directory.extend([0xFF; 12]);
        directory.extend([0; 48]);
    }

    let four = sector == 4096;
    let mut head = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    head.extend([0; 16]);
    head.extend([0x3E, 0, if four { 4 } else { 3 }, 0, 0xFE, 0xFF, if four { 12 } else { 9 }, 0, 6, 0]);
    head.extend([0; 6]);
    let first = |chain: &[u32]| chain.first().copied().unwrap_or(END);
    let directories = if four { chains[1].len() as u32 } else { 0 };
    head.extend(numbers(&[directories, tables as u32, chains[1][0], 0, CUTOFF as u32]));
    head.extend(numbers(&[first(&chains[2]), chains[2].len() as u32, first(&list), more as u32]));
    head.extend(numbers(&(0..109).map(|k| table.get(k).copied().unwrap_or(NONE)).collect::<Vec<_>>()));

    let mut bytes = vec![0; sector * (1 + used + tables + more)];
    bytes[..512].copy_from_slice(&head);
    let body = &mut bytes[sector..];
    lay_over_old(body, sector, &chains[0], &pool);
    lay(body, sector, &chains[1], &directory);
    lay(body, sector, &chains[2], &numbers(&mini));
    for (&i, chain) in long.iter().zip(&chains[3..]) {
        lay_over_old(body, sector, chain, entries[i].data);
    }
    lay(body, sector, &table, &numbers(&fat));
    for (k, &at) in list.iter().enumerate() {
        let mut part: Vec<u32> = (0..per - 1).map(|n| table.get(109 + k * (per - 1) + n).copied().unwrap_or(NONE)).collect();
        part.push(list.get(k + 1).copied().unwrap_or(END));
        lay(body, sector, &[at], &numbers(&part));
    }

    let place = |id: usize| (chains[1][id * 128 / sector] as usize + 1) * sector + id * 128 % sector;
    let entries = entries.iter().enumerate().map(|(id, e)| (e.path.clone(), place(id))).collect();
    Compound { bytes, sector, fat: table, mini_fat: chains[2].clone(), difat: list, entries }
}

// ---------- письмо Outlook ----------

const TEXT: &str = "Добрый день!\r\n\r\nПринтер на складе не печатает с утра 👍, остаток < 5.\r\n\r\nС уважением,\r\nАнна";
const HTML: &str = "<html><head><style>p {margin: 0}</style></head><body>\r\n<p>Добрый день!</p>\r\n<p>Принтер <b>на складе</b> не печатает, \
                    остаток&nbsp;&lt; 5</p>\r\n</body></html>";

fn text(id: &str, value: &str) -> Node {
    Node::Stream(format!("__substg1.0_{id}001F"), value.encode_utf16().flat_map(u16::to_le_bytes).collect())
}

fn narrow(id: &str, value: Vec<u8>) -> Node {
    Node::Stream(format!("__substg1.0_{id}001E"), value)
}

fn binary(id: &str, value: &[u8]) -> Node {
    Node::Stream(format!("__substg1.0_{id}0102"), value.to_vec())
}

/// Сжатый RTF: читать его не обещали.
fn rtf() -> Node {
    binary(
        "1009",
        b"\x40\0\0\0\x2D\0\0\0LZFu\xF1\xC5\xC7\xA7\x03\0\x0A\0rcpg125\x42\x32\x0A\xF3\x20hel\x09\0\x20bw\x05\xB0ld}\x0A\x80\x0F\xA0",
    )
}

/// Начало списка свойств: у письма, у вложенного письма, у получателя и вложения — разной длины.
const LETTER: usize = 32;
const INNER: usize = 24;
const PART: usize = 8;

/// Папка MS-OXMSG: её потоки и список свойств — числа и даты лежат прямо в нём.
fn sealed(head: usize, fixed: &[(u32, u64)], mut nodes: Vec<Node>) -> Vec<Node> {
    let mut list = vec![0; head];
    let mut property = |tag: u32, value: u64| {
        list.extend(tag.to_le_bytes());
        list.extend(6u32.to_le_bytes());
        list.extend(value.to_le_bytes());
    };
    for node in &nodes {
        if let Node::Stream(name, data) = node {
            let tag = u32::from_str_radix(&name["__substg1.0_".len()..], 16).unwrap();
            // длина строки в списке — вместе с нулём, которого в потоке нет
            property(tag, data.len() as u64 + [(0x1F, 2), (0x1E, 1)].iter().find(|(kind, _)| tag & 0xFFFF == *kind).map_or(0, |(_, n)| *n));
        }
    }
    fixed.iter().for_each(|&(tag, value)| property(tag, value));
    nodes.push(Node::Stream("__properties_version1.0".into(), list));
    nodes
}

/// Кодовая страница письма (0x3FFD) и его html (0x3FDE).
fn pages(letter: u64, html: u64) -> [(u32, u64); 2] {
    [(0x3FFD_0003, letter), (0x3FDE_0003, html)]
}

/// Письмо из этих потоков, и только.
fn bare(fixed: &[(u32, u64)], nodes: Vec<Node>) -> Vec<u8> {
    compound(&sealed(LETTER, fixed, nodes), 512, Tree::Balanced).bytes
}

/// 100-наносекундные отрезки с 1601 года: 29.12.2026 12:05 UTC и на столько дней раньше.
fn filetime(days_before: u64) -> u64 {
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 29).unwrap().and_hms_opt(12, 5, 0).unwrap().and_utc().timestamp() as u64;
    (day - days_before * 86_400 + 11_644_473_600) * 10_000_000
}

fn attachment(number: u32, names: &[(&str, &str)], data: &[u8]) -> Node {
    let mut nodes: Vec<Node> = names.iter().map(|(id, name)| text(id, name)).collect();
    nodes.push(binary("3701", data));
    Node::Storage(format!("__attach_version1.0_#{number:08X}"), sealed(PART, &[(0x3705_0003, 1), (0x0E21_0003, u64::from(number))], nodes))
}

/// Письмо, вложенное в письмо: у него только имя для показа, а внутри — весь набор потоков.
fn forwarded(number: u32, name: &str, letter: Vec<Node>) -> Node {
    let mut nodes = sealed(PART, &[(0x3705_0003, 5), (0x0E21_0003, u64::from(number))], vec![text("3001", name)]);
    nodes.push(Node::Storage("__substg1.0_3701000D".into(), letter));
    Node::Storage(format!("__attach_version1.0_#{number:08X}"), nodes)
}

fn recipient(number: u32, name: &str) -> Node {
    let nodes = vec![text("3001", name), text("3003", "someone@example.ru"), text("39FE", "someone@example.ru")];
    Node::Storage(format!("__recip_version1.0_#{number:08X}"), sealed(PART, &[(0x0C15_0003, 1)], nodes))
}

/// Письмо, как его сохраняет Outlook: рядом с нужными потоками — похожие (общий ящик, копия, тема без «RE:»), получатели, вложения и
/// таблица имён, где бывают потоки с номерами html и RTF.
fn outlook(body: &str) -> Vec<Node> {
    let names = [("0002", 16), ("0003", 0), ("0004", 0), ("1013", 8), ("1009", 8)].map(|(id, size)| binary(id, &vec![7; size]));
    let mut fixed = pages(1251, 65001).to_vec();
    fixed.extend([(0x3007_0040, filetime(3)), (0x0039_0040, filetime(0)), (0x0E06_0040, filetime(0)), (0x340D_0003, 0x0004_0E79)]);
    sealed(
        LETTER,
        &fixed,
        vec![
            text("001A", "IPM.Note"),
            text("0070", "Не печатает принтер"),
            text("0E1D", "Не печатает принтер"),
            text("003D", "RE: "),
            text("0037", "RE: Не печатает принтер на втором складе"),
            text("0042", "Общий ящик"),
            text("0C1E", "EX"),
            text("0C1F", "/O=EXAMPLE/OU=EXCHANGE/CN=RECIPIENTS/CN=ANNA"),
            text("0C1A", "Анна Иванова"),
            text("0E02", ""),
            text("0E03", "Мария Кузнецова"),
            text("0E04", "Пётр Сидоров; Склад"),
            text("1000", body),
            rtf(),
        ],
    )
    .into_iter()
    .chain([
        attachment(1, &[("3704", "B8EC~1.PNG"), ("3707", "b.png"), ("3001", "Рисунок")], b"\x89PNG\r\n"),
        attachment(0, &[("3001", "Таблица"), ("3704", "A~1.XLS"), ("3707", "a.xlsx")], &[0x50; 700]),
        recipient(0, "Пётр Сидоров"),
        recipient(1, "Склад"),
        Node::Storage("__nameid_version1.0".into(), names.to_vec()),
    ])
    .collect()
}

/// Что должно выйти из `outlook`.
fn outlook_words(body: &str) -> Vec<String> {
    let head = [
        "Тема: RE: Не печатает принтер на втором складе",
        "От: Анна Иванова",
        "Кому: Пётр Сидоров; Склад",
        "Дата: …",
        "Вложения: a.xlsx, b.png",
        "",
    ];
    head.into_iter().chain(body.lines()).map(String::from).collect()
}

// ---------- `.eml` ----------

/// Переводы строк — как в почте.
fn crlf(text: &str) -> Vec<u8> {
    text.replace('\n', "\r\n").into_bytes()
}

/// Заголовки, пустая строка, тело.
fn eml(head: &str, body: &[u8]) -> Vec<u8> {
    [crlf(head), b"\r\n\r\n".to_vec(), body.to_vec()].concat()
}

fn cp1251(text: &str) -> Vec<u8> {
    let byte = |c: char| match c {
        '\0'..='\x7F' => c as u8,
        'А'..='я' => (c as u32 - 'А' as u32 + 0xC0) as u8,
        'Ё' => 0xA8,
        'ё' => 0xB8,
        '№' => 0xB9,
        '—' => 0x97,
        _ => panic!("в образце для windows-1251 знак «{c}»"),
    };
    text.chars().map(byte).collect()
}

fn koi8(text: &str) -> Vec<u8> {
    const FROM_C0: &str = "юабцдефгхийклмнопярстужвьызшэщчъЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЫЗШЭЩЧЪ";
    let byte = |c: char| match c {
        '\0'..='\x7F' => c as u8,
        'ё' => 0xA3,
        'Ё' => 0xB3,
        _ => FROM_C0.chars().position(|l| l == c).unwrap_or_else(|| panic!("в образце для KOI8-R знак «{c}»")) as u8 + 0xC0,
    };
    text.chars().map(byte).collect()
}

/// Quoted-printable строками не длиннее 76: перенос попадает и внутрь буквы из двух байтов.
fn quoted(bytes: &[u8]) -> Vec<u8> {
    let (mut out, mut width) = (Vec::new(), 0);
    for &b in bytes {
        let piece =
            if b.is_ascii_graphic() && b != b'=' || matches!(b, b' ' | b'\r' | b'\n') { vec![b] } else { format!("={b:02X}").into_bytes() };
        if width + piece.len() > 75 && !matches!(b, b'\r' | b'\n') {
            out.extend(b"=\r\n");
            width = 0;
        }
        width = if b == b'\n' { 0 } else { width + piece.len() };
        out.extend(piece);
    }
    out
}

/// Base64 строками по 76.
fn base64(bytes: &[u8]) -> Vec<u8> {
    BASE64_STANDARD.encode(bytes).as_bytes().chunks(76).flat_map(|line| [line, b"\r\n"].concat()).collect()
}

fn word_b(charset: &str, bytes: &[u8]) -> String {
    format!("=?{charset}?B?{}?=", BASE64_STANDARD.encode(bytes))
}

fn word_q(charset: &str, bytes: &[u8]) -> String {
    let code = |&b: &u8| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("={b:02X}") };
    format!("=?{charset}?Q?{}?=", bytes.iter().map(code).collect::<String>())
}

/// Письмо с картинкой в подписи и вложением: так его отправляют Outlook и веб-почта. Слова в заголовках закодированы модулем `email` Python.
fn nested() -> Vec<u8> {
    let head = "\
Received: from mail.example.ru (mail.example.ru [192.0.2.1])
	by mx.example.ru; Tue, 29 Dec 2026 12:06:10 +0000
From: =?utf-8?B?0JDQvdC90LAg0JjQstCw0L3QvtCy0LA=?= <anna@example.ru>
To: =?utf-8?Q?=D0=9F=D1=91=D1=82=D1=80_=D0=A1=D0=B8=D0=B4=D0=BE=D1=80=D0=BE=D0=B2?=
 <petr@example.ru>, sklad@example.ru
Cc: maria@example.ru
Subject: =?utf-8?B?0J3QtSDQv9C10YfQsNGC0LDQtdGCINC/0YDQuNC90YLQtdGA?=
Date: Tue, 29 Dec 2026 12:05:00 +0000
Message-ID: <1@example.ru>
MIME-Version: 1.0
Content-Type: multipart/mixed;
	boundary=\"----=_NextPart_000_0001;01DD\"";
    let plain = String::from_utf8(quoted(TEXT.as_bytes())).unwrap().replace("\r\n", "\n");
    let html = String::from_utf8(base64(HTML.as_bytes())).unwrap().replace("\r\n", "\n");
    let body = format!(
        "This is a multi-part message in MIME format.

------=_NextPart_000_0001;01DD
Content-Type: multipart/related; boundary=\"----=_NextPart_001\"

------=_NextPart_001
Content-Type: multipart/alternative; boundary=\"----=_NextPart_002\"

------=_NextPart_002
Content-Type: text/plain; charset=\"utf-8\"
Content-Transfer-Encoding: quoted-printable

{plain}
------=_NextPart_002
Content-Type: text/html; charset=\"utf-8\"
Content-Transfer-Encoding: base64

{html}
------=_NextPart_002--

------=_NextPart_001
Content-Type: image/png; name=\"image001.png\"
Content-Transfer-Encoding: base64
Content-ID: <image001.png@example.ru>

iVBORw0KGgo=

------=_NextPart_001--

------=_NextPart_000_0001;01DD
Content-Type: application/octet-stream; name=\"a.xlsx\"
Content-Transfer-Encoding: base64
Content-Disposition: attachment; filename=\"a.xlsx\"

UEsDBAoAAAAAAA==

------=_NextPart_000_0001;01DD--

Хвост за последней границей — не текст.
"
    );
    eml(head, &crlf(&body))
}

fn nested_words() -> Vec<String> {
    let head = [
        "Тема: Не печатает принтер",
        "От: Анна Иванова <anna@example.ru>",
        "Кому: Пётр Сидоров <petr@example.ru>, sklad@example.ru",
        "Дата: …",
        "Вложения: image001.png, a.xlsx",
        "",
    ];
    head.into_iter().chain(TEXT.lines()).map(String::from).collect()
}

// ---------- сравнение ----------

/// Вместо самой даты — «…»: в каком виде её писать, карточка не говорит; что в ней есть — смотрит `holds_the_date`.
fn undated(got: Words) -> Words {
    got.map(|lines| lines.into_iter().map(|l| if l.starts_with("Дата: ") { "Дата: …".into() } else { l }).collect())
}

fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(ToString::to_string).collect()
}

#[track_caller]
fn reads(what: &str, name: &str, bytes: &[u8], expected: &[&str]) {
    assert_eq!(undated(words(name, bytes)), Ok(owned(expected)), "{what}");
}

/// Образцы одного правила: каждый, что прочитан не так, — строкой.
#[track_caller]
fn all_read(what: &str, name: &str, rows: &[(&str, Vec<u8>, Vec<String>)]) {
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|(which, bytes, expected)| {
            let got = undated(words(name, bytes));
            (got.as_ref() != Ok(expected)).then(|| format!("{which}:\n   ждали {:?}\n   вышло {got:?}", Ok::<_, String>(expected)))
        })
        .collect();
    assert!(wrong.is_empty(), "{what}:\n{}", wrong.join("\n"));
}

/// Дата письма — 29.12.2026 12:05 UTC: день, год и минуты одни и те же в любом поясе от −12 до +11.
#[track_caller]
fn holds_the_date(what: &str, got: Words) {
    let lines: Vec<String> = got.clone().unwrap_or_default().into_iter().filter(|l| l.starts_with("Дата: ")).collect();
    let right = matches!(lines.as_slice(), [line] if ["2026", "29", ":05"].iter().all(|part| line.contains(part)));
    assert!(right, "{what}: ждали одну строку «Дата: …» с 29 числом, 2026 годом и минутами :05, вышло {got:?}");
}

/// Html — тем же текстом, каким его показывает карточка заявки.
fn html_lines(html: &str) -> Vec<String> {
    html_to_text(html).unwrap().lines().map(String::from).collect()
}

// ---------- `.msg`: что откуда ----------

#[test]
fn an_outlook_mail_is_its_subject_people_date_attachments_and_text() {
    let expected = outlook_words(TEXT);
    let letter = compound(&outlook(TEXT), 512, Tree::Balanced).bytes;
    assert_eq!(undated(words("письмо.msg", &letter)), Ok(expected), "письмо Outlook — строками сверху вниз, без соседних потоков");
}

#[test]
fn the_date_of_an_outlook_mail_is_when_it_was_sent() {
    let sent = |tag| bare(&[(0x3007_0040, filetime(3)), (tag, filetime(0))], vec![text("0037", "Счёт")]);
    holds_the_date("отправлено (0x0039)", words("письмо.msg", &sent(0x0039_0040)));
    holds_the_date("нет отправки — получено (0x0E06)", words("письмо.msg", &sent(0x0E06_0040)));
}

#[test]
fn eight_bit_strings_are_read_in_the_code_page_of_the_mail() {
    let subject = "Ёлка: счёт из бухгалтерии";
    let letter = |fixed: &[(u32, u64)], code: fn(&str) -> Vec<u8>| {
        bare(
            fixed,
            vec![
                narrow("0037", code(subject)),
                narrow("0C1A", code("Анна")),
                narrow("0E04", code("Пётр")),
                narrow("1000", code("Уже съели\r\nвсё")),
            ],
        )
    };
    let expected = || owned(&["Тема: Ёлка: счёт из бухгалтерии", "От: Анна", "Кому: Пётр", "", "Уже съели", "всё"]);
    all_read(
        "строки 001E — в кодовой странице 0x3FFD",
        "письмо.msg",
        &[
            ("1251", letter(&pages(1251, 65001), cp1251), expected()),
            ("20866 — KOI8-R", letter(&pages(20866, 65001), koi8), expected()),
            ("65001 — UTF-8", letter(&pages(65001, 1251), |s| s.as_bytes().to_vec()), expected()),
            ("страница не названа — 1251", letter(&[], cp1251), expected()),
        ],
    );
}

/// Старая программа кодировку не назвала: UTF-8, если это он, а нет — windows-1251.
#[test]
fn a_letter_that_does_not_name_its_encoding_is_read_anyway() {
    let head = "From: anna@example.ru\nContent-Type: text/plain";
    let utf = eml(&format!("Subject: a\n{head}"), "Счёт за октябрь".as_bytes());
    reads("UTF-8 без названия", "письмо.eml", &utf, &["Тема: a", "От: anna@example.ru", "", "Счёт за октябрь"]);
    let old = eml(&format!("Subject: a\n{head}"), &cp1251("Счёт за октябрь"));
    reads("windows-1251 без названия", "письмо.eml", &old, &["Тема: a", "От: anna@example.ru", "", "Счёт за октябрь"]);
}

/// Длинное имя вложения режут на части и без кодировки (RFC 2231): `name*0`, `name*1`.
#[test]
fn a_long_plain_name_in_pieces_is_one_name() {
    let part = "Content-Type: application/pdf\nContent-Disposition: attachment; filename*0=\"act of reconciliation \"; filename*1=\"for the year.pdf\"";
    let raw = crlf(&format!("Subject: a\nContent-Type: multipart/mixed; boundary=x\n\n--x\n{part}\n\nx\n--x--\n"));
    reads("имя по частям", "письмо.eml", &raw, &["Тема: a", "Вложения: act of reconciliation for the year.pdf"]);
}

/// Письмо начинается с заголовка. Текст, где «Subject:» есть только дальше, и файл из неизвестных полей — не письма.
#[test]
fn what_does_not_begin_like_a_mail_is_not_one() {
    for text in [
        "просто заметка\nSubject: a\n\nтекст",
        "два слова: да\nSubject: a\n\nтекст",
        ": пусто\nSubject: a\n\nтекст",
        "X-Key: 1\nY-Key: 2\n\nтекст",
    ] {
        assert!(words("письмо.eml", text.as_bytes()).is_err(), "{text:?} — не письмо");
    }
    assert!(words("письмо.eml", b"Received: from a\r\nSubject: a\r\n\r\nb").is_ok(), "а с «Received:» оно и начинается");
    assert!(words("письмо.eml", b"X-Key: 1\r\nSubject: a\r\n\r\nb").is_ok(), "неизвестное поле первым — не беда");
}

/// Западные письма: умляуты — не русские буквы.
#[test]
fn western_code_pages_are_not_read_as_russian() {
    let bytes = || vec![narrow("0037", b"Pr\xFCfung".to_vec()), narrow("0C1A", b"Andr\xE9".to_vec())];
    for page in [1252, 28591] {
        reads(&format!("кодовая страница {page}"), "письмо.msg", &bare(&pages(page, 65001), bytes()), &["Тема: Prüfung", "От: André"]);
    }
}

/// Вложенное письмо имени файла не имеет: названо по своей теме, а без темы — просто письмом.
#[test]
fn an_attached_mail_without_a_file_name_is_called_by_its_subject() {
    let inner = |subject: &[Node]| -> Vec<u8> {
        let nodes = subject.iter().map(|_| text("0037", "Акт сверки")).collect();
        let mut all = sealed(LETTER, &[], vec![text("0037", "Пересылаю")]);
        all.push(Node::Storage(
            "__attach_version1.0_#00000000".into(),
            sealed(PART, &[], vec![Node::Storage("__substg1.0_3701000D".into(), sealed(INNER, &[], nodes))]),
        ));
        compound(&all, 512, Tree::Balanced).bytes
    };
    reads("с темой", "письмо.msg", &inner(&[text("0037", "")]), &["Тема: Пересылаю", "Вложения: письмо «Акт сверки»"]);
    reads("без темы", "письмо.msg", &inner(&[]), &["Тема: Пересылаю", "Вложения: письмо"]);
    let eml = |head: &str| {
        crlf(&format!(
            "Subject: a\nContent-Type: multipart/mixed; boundary=x\n\n--x\nContent-Type: message/rfc822\n\n{head}From: anna@example.ru\n\nтекст\n--x--\n"
        ))
    };
    reads("eml с темой", "письмо.eml", &eml("Subject: Act 5\n"), &["Тема: a", "Вложения: письмо «Act 5»"]);
    reads("eml без темы", "письмо.eml", &eml(""), &["Тема: a", "Вложения: письмо"]);
}

#[test]
fn a_mail_with_a_subject_only_is_one_line() {
    let empty = vec![text("0037", "Перезвоните"), text("0C1A", ""), text("0E04", ""), text("1000", "")];
    all_read(
        "нет поля или оно пустое — нет и строки, пустых в конце нет",
        "письмо.msg",
        &[
            ("полей нет", bare(&[], vec![text("0037", "Перезвоните")]), owned(&["Тема: Перезвоните"])),
            ("поля пустые", bare(&[], empty), owned(&["Тема: Перезвоните"])),
        ],
    );
}

#[test]
fn without_a_plain_body_html_is_read_as_the_card_shows_it() {
    let meta = HTML.replace("<head>", "<head><meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1251\">");
    let expected = [owned(&["Тема: Счёт", ""]), html_lines(HTML)].concat();
    let letter = |fixed: &[(u32, u64)], html: &[u8]| bare(fixed, vec![text("0037", "Счёт"), binary("1013", html), rtf()]);
    all_read(
        "html из 0x1013 — текстом, в кодировке 0x3FDE; RTF рядом не мешает",
        "письмо.msg",
        &[
            ("UTF-8", letter(&pages(1251, 65001), HTML.as_bytes()), expected.clone()),
            ("windows-1251", letter(&pages(65001, 1251), &cp1251(&meta)), expected.clone()),
            ("KOI8-R", letter(&pages(1251, 20866), &koi8(HTML)), expected),
        ],
    );
}

#[test]
fn an_empty_plain_body_does_not_hide_the_html() {
    let letter = bare(&pages(1251, 65001), vec![text("0037", "Счёт"), text("1000", ""), binary("1013", HTML.as_bytes())]);
    let expected = [owned(&["Тема: Счёт", ""]), html_lines(HTML)].concat();
    assert_eq!(words("письмо.msg", &letter), Ok(expected), "пустое тело — не тело, читается html");
}

#[test]
fn a_plain_body_wins_over_html() {
    let nodes = vec![text("0037", "Счёт"), binary("1013", HTML.as_bytes()), rtf(), text("1000", "Простой текст")];
    let letter = bare(&pages(1251, 65001), nodes);
    reads("есть простой текст — html не нужен", "письмо.msg", &letter, &["Тема: Счёт", "", "Простой текст"]);
}

#[test]
fn a_mail_with_rtf_only_says_that_its_text_was_not_read() {
    let letter = bare(&[], vec![text("0037", "Счёт"), rtf()]);
    reads("тело только в RTF", "письмо.msg", &letter, &["Тема: Счёт", "", RTF_ONLY]);
}

#[test]
fn a_body_is_read_whole_on_both_sides_of_the_short_stream_limit() {
    let mut rows = Vec::new();
    for sector in [512, 4096] {
        // в UTF-16 знак — два байта: 4094, 4096 и 4098 байт, дальше — много секторов
        for signs in [31, 32, 33, 2047, 2048, 2049, 30_000] {
            let body: String = "Строка письма, ещё одна. ".chars().cycle().take(signs - 1).chain(['.']).collect();
            let nodes = sealed(LETTER, &[], vec![text("0037", "Длинное"), text("1000", &body)]);
            let which = format!("{signs} знаков, сектор {sector}");
            rows.push((which, compound(&nodes, sector, Tree::Balanced).bytes, vec!["Тема: Длинное".to_string(), String::new(), body]));
        }
    }
    let rows: Vec<_> = rows.iter().map(|(which, bytes, expected)| (which.as_str(), bytes.clone(), expected.clone())).collect();
    all_read("тело целиком, без хвоста сектора", "письмо.msg", &rows);
}

#[test]
fn an_embedded_mail_does_not_speak_for_the_outer_one() {
    let inner = || {
        sealed(
            INNER,
            &pages(20866, 20866),
            outlook(TEXT).into_iter().filter(|n| matches!(n, Node::Stream(name, _) if name != "__properties_version1.0")).collect(),
        )
    };
    let whole = vec![text("0037", "Наружная"), text("1000", "Смотрите ниже")];
    let letter = |nodes: Vec<Node>| {
        let mut nodes = sealed(LETTER, &[], nodes);
        nodes.insert(0, forwarded(0, "Вложенное письмо", inner()));
        compound(&nodes, 512, Tree::Balanced).bytes
    };
    all_read(
        "у вложенного письма свои тема, люди и текст — в словах наружного только его имя",
        "письмо.msg",
        &[
            ("у наружного всё своё", letter(whole), owned(&["Тема: Наружная", "Вложения: Вложенное письмо", "", "Смотрите ниже"])),
            ("у наружного одна тема", letter(vec![text("0037", "Наружная")]), owned(&["Тема: Наружная", "Вложения: Вложенное письмо"])),
        ],
    );
}

#[test]
fn streams_of_other_folders_are_not_the_mails_own() {
    // у таблицы имён, получателя и вложения бывают потоки с теми же номерами; в файле они записаны раньше письма
    let alien = || vec![text("0C1A", "Чужой"), text("1000", "Чужой текст"), binary("1013", b"<p>html</p>"), rtf()];
    let mut nodes = vec![Node::Storage("__nameid_version1.0".into(), alien())];
    nodes.push(Node::Storage("__recip_version1.0_#00000000".into(), sealed(PART, &[], alien())));
    nodes.push(Node::Storage("__attach_version1.0_#00000000".into(), sealed(PART, &[], [alien(), vec![text("3707", "a.xlsx")]].concat())));
    nodes.extend(sealed(LETTER, &[], vec![text("0037", "Файл")]));
    let letter = compound(&nodes, 512, Tree::Balanced).bytes;
    reads("у письма только тема и вложение", "письмо.msg", &letter, &["Тема: Файл", "Вложения: a.xlsx"]);
}

#[test]
fn attachments_are_named_in_their_order_by_the_longest_name() {
    let names = ["отчёт за декабрь.xlsx", "scan.pdf", "log.txt"];
    let mut nodes = sealed(LETTER, &[], vec![text("0037", "Файлы")]);
    // записаны не по порядку, а номер — шестнадцатеричный: 0x0A после 2
    nodes.push(attachment(10, &[("3704", "LOG.TXT"), ("3707", names[2])], b"3"));
    nodes.push(attachment(2, &[("3704", names[1])], b"2"));
    nodes.push(attachment(0, &[("3001", "Отчёт"), ("3704", "5D2C~1.XLS"), ("3707", names[0])], b"1"));
    let letter = compound(&nodes, 512, Tree::Balanced).bytes;
    reads(
        "длинное имя (0x3707), нет его — короткое (0x3704)",
        "письмо.msg",
        &letter,
        &["Тема: Файлы", "Вложения: отчёт за декабрь.xlsx, scan.pdf, log.txt"],
    );
}

#[test]
fn a_zero_at_the_end_of_a_string_is_not_shown() {
    // MS-OXMSG нуля в потоке не велит, но сам Outlook кончает им «Кому», а другие программы — любые строки
    let nodes = vec![text("0037", "Счёт\0"), narrow("0C1A", b"Anna\0".to_vec()), text("0E04", "Пётр\0"), text("1000", "Оплатите\0")];
    reads("нуль в конце строки — не знак", "письмо.msg", &bare(&[], nodes), &["Тема: Счёт", "От: Anna", "Кому: Пётр", "", "Оплатите"]);
}

// ---------- `.msg`: составной файл ----------

#[test]
fn words_do_not_depend_on_how_the_file_is_laid_out() {
    let mut rows = Vec::new();
    for sector in [512, 4096] {
        for tree in [Tree::Balanced, Tree::Left, Tree::Right, Tree::Jumbled] {
            rows.push((format!("сектор {sector}, соседи {tree:?}"), compound(&outlook(TEXT), sector, tree).bytes));
        }
    }
    let rows: Vec<_> = rows.iter().map(|(which, bytes)| (which.as_str(), bytes.clone(), outlook_words(TEXT))).collect();
    all_read("те же слова в версиях 3 и 4 и при любом порядке соседей", "письмо.msg", &rows);
}

/// Письмо с вложением такого размера: каталог и слова — за ним, в конце файла.
fn heavy(size: usize, sector: usize) -> Compound {
    let mut nodes = sealed(LETTER, &[], vec![text("0037", "Тяжёлое"), text("1000", TEXT)]);
    nodes.push(attachment(0, &[("3707", "архив.zip")], &vec![0x5A; size]));
    compound(&nodes, sector, Tree::Balanced)
}

fn heavy_words() -> Vec<String> {
    owned(&["Тема: Тяжёлое", "Вложения: архив.zip", ""]).into_iter().chain(TEXT.lines().map(String::from)).collect()
}

#[test]
fn a_mail_with_an_attachment_over_seven_megabytes_is_read() {
    // в заголовке файла — адреса только 109 таблиц (7 МБ), остальные — в отдельных секторах; 24 МБ — таких секторов несколько
    let rows = [8, 24].map(|mb| (mb, heavy(mb << 20, 512)));
    assert!(rows[0].1.difat.len() == 1 && rows[1].1.difat.len() > 1, "образец не тот: список таблиц должен продолжаться");
    let rows = rows.map(|(mb, file)| (if mb == 8 { "8 МБ" } else { "24 МБ" }, file.bytes, heavy_words()));
    all_read("список таблиц длиннее, чем влезает в заголовок", "письмо.msg", &rows);
}

#[test]
fn attachments_are_not_read_into_memory() {
    let (got, memory) = measured("письмо.msg", &heavy(47 << 20, 4096).bytes);
    assert_eq!(got, Ok(heavy_words()), "письмо в 47 МБ меньше предела — читается");
    assert!(memory < 8 << 20, "вложение в 47 МБ только названо, а памяти занято {memory} байт");
}

#[test]
fn garbage_in_the_upper_half_of_a_size_is_ignored_in_version_3() {
    // MS-CFB, 2.6.1: старые программы её не обнуляли, в версии 3 она не значит ничего
    let mut file = compound(&outlook(TEXT), 512, Tree::Balanced);
    for (_, at) in file.entries.clone() {
        file.bytes = file.with(at + 124, &[0xCD; 4]);
    }
    assert_eq!(undated(words("письмо.msg", &file.bytes)), Ok(outlook_words(TEXT)), "письмо старой программы читается");
}

#[test]
fn the_case_of_the_extension_does_not_matter() {
    let msg = bare(&[], vec![text("0037", "Счёт")]);
    let wrong: Vec<String> = [("ПИСЬМО.MSG", msg), ("ПИСЬМО.Eml", crlf("Subject: =?utf-8?B?0KHRh9GR0YI=?=\n\n"))]
        .into_iter()
        .map(|(name, bytes)| (name, words(name, &bytes)))
        .filter(|(_, got)| *got != Ok(owned(&["Тема: Счёт"])))
        .map(|(name, got)| format!("{name}: {got:?}"))
        .collect();
    assert!(wrong.is_empty(), "для Windows «.MSG» и «.msg» — одно: {}", wrong.join("; "));
}

// ---------- `.eml`: заголовки ----------

#[test]
fn a_mail_from_a_mail_program_is_read_through_all_its_parts() {
    assert_eq!(undated(words("письмо.eml", &nested())), Ok(nested_words()), "письмо с картинкой в подписи и вложением");
}

#[test]
fn line_feeds_alone_are_as_good_as_crlf() {
    let unix: Vec<u8> = nested().into_iter().filter(|&b| b != b'\r').collect();
    assert_eq!(undated(words("письмо.eml", &unix)), Ok(nested_words()), "то же письмо с переводами строк Unix");
}

#[test]
fn the_date_of_an_eml_is_its_date_header() {
    let head = "Received: by mx.example.ru; Thu, 31 Dec 2026 10:44:00 +0000\nSubject: x\nDate: Tue, 29 Dec 2026 12:05:00 +0000";
    holds_the_date("Date, а не Received", words("письмо.eml", &eml(head, b"x")));
}

#[test]
fn folded_headers_are_one_line() {
    let head = "Subject: Printer on the\n second floor\n is out of paper\nFrom: anna@example.ru\nTo: petr@example.ru,\n sklad@example.ru";
    reads(
        "заголовок с продолжениями",
        "письмо.eml",
        &eml(head, b"x"),
        &["Тема: Printer on the second floor is out of paper", "От: anna@example.ru", "Кому: petr@example.ru, sklad@example.ru", "", "x"],
    );
}

#[test]
fn header_names_and_charsets_are_read_in_any_case() {
    let head = "SUBJECT: =?UTF-8?b?0KHRh9GR0YI=?=\nfrom: anna@example.ru\ncontent-type: TEXT/PLAIN; CHARSET=\"KOI8-R\"\nCONTENT-TRANSFER-ENCODING: Quoted-Printable";
    let letter = eml(head, &quoted(&koi8("Оплатите")));
    reads(
        "имена заголовков, кодировок и типов — в любом регистре",
        "письмо.eml",
        &letter,
        &["Тема: Счёт", "От: anna@example.ru", "", "Оплатите"],
    );
}

/// Письмо из одной темы: что из неё вышло.
fn subjects(what: &str, rows: &[(&str, String, &str)]) {
    let rows: Vec<_> = rows
        .iter()
        .map(|(which, raw, expected)| (*which, crlf(&format!("Subject: {raw}\n\n")), vec![format!("Тема: {expected}")]))
        .collect();
    all_read(what, "письмо.eml", &rows);
}

#[test]
fn encoded_words_are_decoded_in_both_encodings_and_all_charsets() {
    let счёт = "Счёт за ёлку";
    subjects(
        "закодированные слова (RFC 2047)",
        &[
            ("B, utf-8", word_b("utf-8", счёт.as_bytes()), счёт),
            ("Q, utf-8", word_q("utf-8", счёт.as_bytes()), счёт),
            ("B, windows-1251", word_b("windows-1251", &cp1251(счёт)), счёт),
            ("Q, windows-1251", word_q("Windows-1251", &cp1251(счёт)), счёт),
            ("B, koi8-r", word_b("koi8-r", &koi8(счёт)), счёт),
            ("Q, koi8-r", word_q("KOI8-R", &koi8(счёт)), счёт),
            ("в Q «_» — пробел, «=5F» — подчёркивание", "=?utf-8?Q?a_b=5Fc=3F?=".into(), "a b_c?"),
        ],
    );
}

#[test]
fn neighbouring_encoded_words_are_glued_and_plain_ones_keep_their_spaces() {
    let word = |s: &str| word_b("utf-8", s.as_bytes());
    let q = |s: &str| word_q("koi8-r", &koi8(s));
    subjects(
        "пробел между закодированными словами — только перенос, рядом с простым словом — пробел",
        &[
            ("два подряд", format!("{} {}", word("Не печа"), word("тает")), "Не печатает"),
            ("два через перенос", format!("{}\n {}", word("Не печа"), word("тает")), "Не печатает"),
            ("три, B и Q вперемежку", format!("{}\n {}\n {}", word("Не "), q("печа"), word("тает")), "Не печатает"),
            ("между простыми", format!("RE: {} (2)", word("Счёт")), "RE: Счёт (2)"),
            ("закодированное, простое, закодированное", format!("{} and {}", word("Счёт"), q("акт")), "Счёт and акт"),
        ],
    );
}

#[test]
fn a_letter_split_between_two_encoded_words_is_whole() {
    // RFC 2047 это запрещает, но почтовые программы режут по байтам
    let bytes = "Принтер".as_bytes();
    subjects(
        "буква, разрезанная между словами",
        &[
            ("B", format!("{}\n {}", word_b("utf-8", &bytes[..5]), word_b("utf-8", &bytes[5..])), "Принтер"),
            ("Q", format!("{}\n {}", word_q("utf-8", &bytes[..5]), word_q("utf-8", &bytes[5..])), "Принтер"),
        ],
    );
}

#[test]
fn a_from_line_before_the_headers_is_skipped() {
    let letter =
        [b"From anna@example.ru Tue Dec 29 12:05:00 2026\r\n".to_vec(), eml("Subject: x\nFrom: anna@example.ru", b"From here on")].concat();
    reads("строка почтового ящика «From …» — не заголовок", "письмо.eml", &letter, &["Тема: x", "От: anna@example.ru", "", "From here on"]);
}

#[test]
fn an_eml_without_a_body_is_its_headers() {
    all_read(
        "нет тела — нет и пустой строки",
        "письмо.eml",
        &[
            ("пустая строка есть", crlf("Subject: x\n\n"), owned(&["Тема: x"])),
            ("кончается заголовком", crlf("Subject: x\n"), owned(&["Тема: x"])),
        ],
    );
}

// ---------- `.eml`: тело ----------

#[test]
fn a_body_is_decoded_by_its_encoding_and_charset() {
    let body = "Ёлка съедена = 100 %.\r\n\r\nSubject: это уже текст, и строка длиннее семидесяти шести знаков, так что её переносят\r\nВсё";
    let expected: Vec<String> = ["Тема: x", ""].into_iter().chain(body.split("\r\n")).map(String::from).collect();
    type Code = fn(&str) -> Vec<u8>;
    type Wrap = fn(&[u8]) -> Vec<u8>;
    let charsets: [(&str, Code); 3] = [("utf-8", |s| s.as_bytes().to_vec()), ("windows-1251", cp1251), ("koi8-r", koi8)];
    let wraps: [(&str, Wrap); 3] = [("quoted-printable", quoted), ("base64", base64), ("8bit", |b| b.to_vec())];
    let mut rows = Vec::new();
    for (charset, code) in charsets {
        for (encoding, wrap) in wraps {
            let head = format!("Subject: x\nContent-Type: text/plain; charset={charset}\nContent-Transfer-Encoding: {encoding}");
            rows.push((format!("{charset}, {encoding}"), eml(&head, &wrap(&code(body)))));
        }
    }
    let rows: Vec<_> = rows.iter().map(|(which, bytes)| (which.as_str(), bytes.clone(), expected.clone())).collect();
    all_read("тело письма", "письмо.eml", &rows);
}

#[test]
fn a_body_without_a_charset_is_read_as_utf_8() {
    let body = "Ёлка съедена".as_bytes();
    let expected = || owned(&["Тема: x", "", "Ёлка съедена"]);
    all_read(
        "кодировка не названа",
        "письмо.eml",
        &[
            ("тип без кодировки", eml("Subject: x\nContent-Type: text/plain", body), expected()),
            ("типа нет вовсе", eml("Subject: x", body), expected()),
        ],
    );
}

#[test]
fn flowed_text_stays_as_it_was_sent() {
    let head = "Subject: x\nContent-Type: text/plain; charset=utf-8; format=flowed; delsp=no";
    let letter = eml(head, "Длинная строка, \r\nкоторую перенесли.\r\n Отступ\r\n> цитата".as_bytes());
    reads(
        "format=flowed: строки не склеены, пробелы на месте",
        "письмо.eml",
        &letter,
        &["Тема: x", "", "Длинная строка, ", "которую перенесли.", " Отступ", "> цитата"],
    );
}

/// Части с границей «b» — письмо с темой «x».
fn parts(kind: &str, parts: &[&str]) -> Vec<u8> {
    let body: String = parts.iter().map(|part| format!("--b\n{part}\n")).collect();
    eml(&format!("Subject: x\nMIME-Version: 1.0\nContent-Type: multipart/{kind}; boundary=b"), &crlf(&format!("{body}--b--\n")))
}

const PLAIN: &str = "Content-Type: text/plain; charset=utf-8\n\nПростой текст";

fn html_part() -> String {
    format!("Content-Type: text/html; charset=utf-8\n\n{}", HTML.replace("\r\n", "\n"))
}

#[test]
fn plain_text_wins_in_any_order_and_html_is_read_without_it() {
    let html = html_part();
    let as_html = [owned(&["Тема: x", ""]), html_lines(HTML)].concat();
    let alone = eml("Subject: x\nContent-Type: text/html; charset=koi8-r\nContent-Transfer-Encoding: base64", &base64(&koi8(HTML)));
    all_read(
        "простой текст, а нет его — html",
        "письмо.eml",
        &[
            ("текст, html", parts("alternative", &[PLAIN, &html]), owned(&["Тема: x", "", "Простой текст"])),
            ("html, текст", parts("alternative", &[&html, PLAIN]), owned(&["Тема: x", "", "Простой текст"])),
            ("только html частью", parts("alternative", &[&html]), as_html.clone()),
            ("всё письмо — html", alone, as_html),
        ],
    );
}

#[test]
fn an_attached_text_file_is_not_the_body() {
    let log = "Content-Type: text/plain; name=\"log.txt\"\nContent-Disposition: attachment; filename=\"log.txt\"\n\nERROR 42";
    let expected = [owned(&["Тема: x", "Вложения: log.txt", ""]), html_lines(HTML)].concat();
    all_read(
        "текстовый файл назван, а тело — html",
        "письмо.eml",
        &[
            ("файл после тела", parts("mixed", &[&html_part(), log]), expected.clone()),
            ("файл до тела", parts("mixed", &[log, &html_part()]), expected),
        ],
    );
}

#[test]
fn a_forwarded_mail_inside_an_eml_is_only_named() {
    let inner = "Content-Type: message/rfc822\nContent-Disposition: attachment; filename=\"forward.eml\"\n\nSubject: Чужая тема\n\
                 From: other@example.ru\nContent-Type: text/plain; charset=utf-8\n\nЧужой текст";
    all_read(
        "у вложенного письма свои тема и текст",
        "письмо.eml",
        &[
            ("с текстом", parts("mixed", &[PLAIN, inner]), owned(&["Тема: x", "Вложения: forward.eml", "", "Простой текст"])),
            ("без своего текста", parts("mixed", &[inner]), owned(&["Тема: x", "Вложения: forward.eml"])),
        ],
    );
}

#[test]
fn a_forwarded_mail_without_a_name_is_not_read_either() {
    // так пересылает Exchange; как назвать такое вложение, карточка не говорит — строка «Вложения» здесь любая
    let inner = "Content-Type: message/rfc822\n\nSubject: Чужая тема\nContent-Type: text/plain; charset=utf-8\n\nЧужой текст";
    let wrong: Vec<String> = [
        ("после текста", parts("mixed", &[PLAIN, inner]), owned(&["Тема: x", "", "Простой текст"])),
        ("до текста", parts("mixed", &[inner, PLAIN]), owned(&["Тема: x", "", "Простой текст"])),
        ("без текста", parts("mixed", &[inner]), owned(&["Тема: x"])),
    ]
    .into_iter()
    .filter_map(|(what, bytes, expected)| {
        let got = words("письмо.eml", &bytes).map(|lines| lines.into_iter().filter(|l| !l.starts_with("Вложения: ")).collect());
        (got.as_ref() != Ok(&expected)).then(|| format!("{what}: ждали {expected:?}, вышло {got:?}"))
    })
    .collect();
    assert!(wrong.is_empty(), "чужое письмо выдано за своё:\n{}", wrong.join("\n"));
}

#[test]
fn a_boundary_that_begins_like_another_does_not_close_it() {
    let inner = "Content-Type: multipart/alternative; boundary=b2\n\n--b2\nContent-Type: text/plain; charset=utf-8\n\nПервая\n--bb\n--b2x\nпоследняя\n--b2--";
    let file = "Content-Type: image/png; name=b.png\n\n0";
    reads(
        "граница — вся строка: «--b2» — не «--b», а «--bb» — текст",
        "письмо.eml",
        &parts("mixed", &[inner, file]),
        &["Тема: x", "Вложения: b.png", "", "Первая", "--bb", "--b2x", "последняя"],
    );
}

#[test]
fn spaces_after_a_boundary_are_not_part_of_it() {
    let letter = "Subject: x\nContent-Type: multipart/mixed; boundary=\"b\"\n\n--b  \nContent-Type: text/plain\n\nfirst\n--b\t\n\
                  Content-Disposition: attachment; filename=a.txt\n\nsecond\n--b-- \nend";
    reads("пробелы за границей (RFC 2046)", "письмо.eml", &crlf(letter), &["Тема: x", "Вложения: a.txt", "", "first"]);
}

#[test]
fn names_of_eml_attachments_are_decoded() {
    let named = |line: String| parts("mixed", &[&format!("Content-Type: application/pdf\n{line}\n\n0")]);
    let percent = |s: &str| s.bytes().map(|b| format!("%{b:02X}")).collect::<String>();
    let expected = || owned(&["Тема: x", "Вложения: акт.pdf"]);
    all_read(
        "имя вложения — буквами",
        "письмо.eml",
        &[
            (
                "закодированное слово",
                named(format!("Content-Disposition: attachment; filename=\"{}\"", word_b("utf-8", "акт.pdf".as_bytes()))),
                expected(),
            ),
            (
                "filename* (RFC 2231)",
                named(format!("Content-Disposition: attachment; filename*=UTF-8''{}", percent("акт.pdf"))),
                expected(),
            ),
            (
                "filename*0*, *1* — кусками",
                named(format!(
                    "Content-Disposition: attachment;\n filename*0*=utf-8''{};\n filename*1*={}.pdf",
                    percent("ак"),
                    percent("т")
                )),
                expected(),
            ),
            (
                "имя только в Content-Type",
                parts("mixed", &[&format!("Content-Type: application/pdf;\n name=\"{}\"\n\n0", word_q("utf-8", "акт.pdf".as_bytes()))]),
                expected(),
            ),
        ],
    );
}

// ---------- битое и чужое ----------

/// Дольше одно маленькое письмо не читается.
const SOON: Duration = Duration::from_millis(100);
/// Дольше — зависло: на этом проверка и кончается.
const HANG: Duration = Duration::from_secs(20);

struct Sample {
    name: &'static str,
    bytes: Vec<u8>,
    words: Vec<String>,
}

/// Письмо, которое портят: тело — в обычных секторах, остальное — в кусочках по 64 байта.
fn letter() -> (Sample, Compound) {
    let body: String = (1..=60).map(|n| format!("Строка {n}: принтер на складе не печатает с утра.\r\n")).collect();
    let mut nodes = outlook(&body);
    nodes.push(forwarded(
        2,
        "Вложенное",
        sealed(INNER, &[], vec![text("001A", "IPM.Note"), text("0037", "Чужая тема"), text("1000", "Чужой текст")]),
    ));
    let file = compound(&nodes, 512, Tree::Balanced);
    let mut words = outlook_words(&body);
    words[4] = "Вложения: a.xlsx, b.png, Вложенное".into();
    (Sample { name: "письмо.msg", bytes: file.bytes.clone(), words }, file)
}

fn eml_letter() -> Sample {
    Sample { name: "письмо.eml", bytes: nested(), words: nested_words() }
}

/// Отказ — по-русски, одной строкой.
fn russian(why: &str) -> bool {
    why.chars().any(|c| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')) && !why.contains('\n')
}

/// Чем плох ответ на испорченное письмо; хорош — None.
fn faulty(got: &Words) -> Option<String> {
    match got {
        Err(why) => (!russian(why)).then(|| format!("отказ не по-русски: {why:?}")),
        Ok(lines) if lines.iter().any(|l| l.contains('\n')) => Some("в одной строке — две".into()),
        Ok(lines) => {
            let size: usize = lines.iter().map(|l| l.len() + 1).sum();
            (size > MEGABYTE + 1).then(|| format!("текста {size} байт — больше мегабайта"))
        }
    }
}

enum Step {
    Began(String),
    Ended(String, Option<Words>, Duration),
}

/// Сначала — целое письмо: оно читается. Потом испорченные, в своём потоке: паника, долгое чтение, отказ не по-русски — строки отчёта, а
/// зависшее чтение проверку не вешает. Дольше `limit` — читается ещё дважды: на занятой машине поток могли и придержать.
#[track_caller]
fn survived(
    sample: &Sample,
    limit: Duration,
    cases: impl IntoIterator<Item = (String, Vec<u8>), IntoIter: Send + 'static>,
) -> Vec<(String, Words)> {
    assert_eq!(undated(words(sample.name, &sample.bytes)).as_ref(), Ok(&sample.words), "целое письмо, которое дальше портят");
    let (name, cases) = (sample.name, cases.into_iter());
    let (tell, told) = channel();
    std::thread::spawn(move || {
        for (what, bytes) in cases {
            let _ = tell.send(Step::Began(what.clone()));
            let (mut got, mut took) = (None, Duration::MAX);
            for _ in 0..3 {
                let start = Instant::now();
                got = catch_unwind(AssertUnwindSafe(|| words(name, &bytes))).ok();
                took = took.min(start.elapsed());
                if took <= limit {
                    break;
                }
            }
            let _ = tell.send(Step::Ended(what, got, took));
        }
    });
    let (mut answers, mut wrong, mut now) = (Vec::new(), Vec::new(), String::new());
    loop {
        match told.recv_timeout(HANG) {
            Ok(Step::Began(what)) => now = what,
            Ok(Step::Ended(what, None, _)) => wrong.push(format!("{what}: паника")),
            Ok(Step::Ended(what, Some(got), took)) => {
                wrong.extend((took > limit).then(|| format!("{what}: читалось {took:?}, а можно {limit:?}")));
                wrong.extend(faulty(&got).map(|why| format!("{what}: {why}")));
                answers.push((what, got));
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("{now}: чтение не кончилось за {HANG:?}"),
        }
    }
    assert!(wrong.is_empty(), "не так ({}), первые:\n{}", wrong.len(), wrong[..wrong.len().min(15)].join("\n"));
    assert!(!answers.is_empty(), "ни одного испорченного письма не прочитано");
    answers
}

/// Битый составной файл — отказ или те же слова: половина письма, выданная за целое, хуже отказа.
#[track_caller]
fn whole_or_refused(sample: &Sample, limit: Duration, cases: impl IntoIterator<Item = (String, Vec<u8>), IntoIter: Send + 'static>) {
    let wrong: Vec<String> = survived(sample, limit, cases)
        .into_iter()
        .filter_map(|(what, got)| {
            let lines = undated(got).ok().filter(|lines| *lines != sample.words)?;
            let (at, line) =
                lines.iter().enumerate().find(|(k, l)| sample.words.get(*k) != Some(l)).unwrap_or((lines.len(), &lines[lines.len() - 1]));
            Some(format!(
                "{what}: строк {} из {}, не та — {at}: {:?}",
                lines.len(),
                sample.words.len(),
                line.chars().take(60).collect::<String>()
            ))
        })
        .collect();
    assert!(wrong.is_empty(), "битое письмо выдано за целое ({}):\n{}", wrong.len(), wrong[..wrong.len().min(15)].join("\n"));
}

fn cut(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    (0..bytes.len()).step_by(64).map(|n| (format!("первые {n} байт"), bytes[..n].to_vec())).collect()
}

#[test]
fn a_cut_outlook_mail_is_whole_or_refused() {
    let (sample, _) = letter();
    whole_or_refused(&sample, SOON, cut(&sample.bytes));
}

#[test]
fn a_cut_eml_neither_panics_nor_hangs() {
    let sample = eml_letter();
    survived(&sample, SOON, cut(&sample.bytes));
}

/// 2000 писем, где от одного до трёх байтов — другие; каждый раз одни и те же.
fn spoiled(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut seed = 20_261_229_u64;
    let mut dice = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % below
    };
    (0..2000)
        .map(|_| {
            let mut out = bytes.to_vec();
            let changes: Vec<(usize, u8)> = (0..=dice(3)).map(|_| (dice(bytes.len()), dice(256) as u8)).collect();
            changes.iter().for_each(|&(at, b)| out[at] = b);
            (format!("байты {changes:?}"), out)
        })
        .collect()
}

#[test]
fn random_bytes_in_an_outlook_mail_neither_panic_nor_hang() {
    let (sample, _) = letter();
    survived(&sample, SOON, spoiled(&sample.bytes));
}

#[test]
fn random_bytes_in_an_eml_neither_panic_nor_hang() {
    let sample = eml_letter();
    survived(&sample, SOON, spoiled(&sample.bytes));
}

#[test]
fn any_number_in_the_service_records_neither_panics_nor_hangs() {
    let (sample, file) = letter();
    let mut cases = Vec::new();
    // заголовок файла; у записи каталога — длина имени, вид, соседи, начало и размер
    let fields = (24..80)
        .map(|at| ("заголовок", at))
        .chain(file.entries.iter().flat_map(|(_, e)| (64..80).chain(116..128).map(move |k| ("каталог", e + k))));
    for (what, at) in fields {
        for b in [0, 1, 0x7F, 0x80, 0xFF] {
            cases.push((format!("{what}, байт {at} = {b}"), file.with(at, &[b])));
        }
    }
    survived(&sample, SOON, cases);
}

const SUBJECT: &str = "/__substg1.0_0037001F";
const BODY: &str = "/__substg1.0_1000001F";

#[test]
fn a_chain_that_loops_is_refused() {
    let (sample, file) = letter();
    let start = |path| file.number(file.entry(path) + 116);
    let (body, subject, directory, pool) = (start(BODY), start(SUBJECT), file.number(48), start(""));
    let next = |sector| file.number(file.long_cell(sector));
    let long = |from: u32, to: u32| file.with(file.long_cell(from), &to.to_le_bytes());
    let cases = [
        ("тело: сектор ведёт на себя", long(body, body)),
        ("тело: третий сектор ведёт на первый", long(next(next(body)), body)),
        ("тема: кусочек ведёт на себя", file.with(file.short_cell(subject), &subject.to_le_bytes())),
        ("каталог: сектор ведёт на себя", long(directory, directory)),
        ("каталог: второй ведёт на первый", long(next(directory), directory)),
        ("кусочки: сектор ведёт на себя", long(pool, pool)),
        ("таблица кусочков: сектор ведёт на себя", long(file.number(60), file.number(60))),
    ];
    whole_or_refused(&sample, SOON, cases.map(|(what, bytes)| (what.to_string(), bytes)));
}

#[test]
fn a_chain_that_ends_too_early_is_refused() {
    let (sample, file) = letter();
    let start = |path| file.number(file.entry(path) + 116);
    let second = file.number(file.long_cell(start(BODY)));
    let cases = [
        ("тело обрывается на втором секторе", file.with(file.long_cell(second), &END.to_le_bytes())),
        ("тело ведёт в свободный сектор", file.with(file.long_cell(second), &NONE.to_le_bytes())),
        ("тема обрывается на первом кусочке", file.with(file.short_cell(start(SUBJECT)), &END.to_le_bytes())),
    ];
    whole_or_refused(&sample, SOON, cases.map(|(what, bytes)| (what.to_string(), bytes)));
}

#[test]
fn a_directory_that_points_to_itself_does_not_hang() {
    let (sample, file) = letter();
    let id = |path: &str| (file.entries.iter().position(|(p, _)| p == path).unwrap() as u32).to_le_bytes();
    let attach = "/__attach_version1.0_#00000000";
    let mut cases = vec![
        ("корень внутри себя".to_string(), file.with(file.entry("") + 76, &0u32.to_le_bytes())),
        ("вложение внутри себя".to_string(), file.with(file.entry(attach) + 76, &id(attach))),
        ("корень внутри вложения".to_string(), file.with(file.entry(attach) + 76, &0u32.to_le_bytes())),
    ];
    for (path, at) in file.entries.iter().skip(1) {
        cases.push((format!("{path} — сам себе сосед слева"), file.with(at + 68, &id(path))));
        cases.push((format!("{path} — сам себе сосед справа"), file.with(at + 72, &id(path))));
        cases.push((
            format!("{path}: сосед справа — первая запись каталога папки"),
            file.with(at + 72, &file.bytes[file.entry("") + 76..][..4]),
        ));
    }
    whole_or_refused(&sample, SOON, cases);
}

#[test]
fn a_stream_whose_size_lies_is_refused() {
    let mut cases = Vec::new();
    let (sample, file) = letter();
    for path in [SUBJECT, BODY] {
        for size in [0x7FFF_FFFF, 0xFFFF_FFFF, u64::MAX, file.bytes.len() as u64 + 1] {
            cases.push((format!("{path}: {size}"), file.with(file.entry(path) + 120, &size.to_le_bytes())));
        }
    }
    whole_or_refused(&sample, SOON, cases);
    // в версии 4 размер — все 8 байт
    let file = heavy(5000, 4096);
    let sample = Sample { name: "письмо.msg", bytes: file.bytes.clone(), words: heavy_words() };
    let sizes = [1 << 40, u64::MAX, u64::MAX - 511, i64::MAX as u64];
    let cases = sizes.map(|size: u64| (format!("версия 4: {size}"), file.with(file.entry(BODY) + 120, &size.to_le_bytes())));
    whole_or_refused(&sample, SOON, cases);
}

#[test]
fn a_stream_of_a_false_zero_size_neither_panics_nor_hangs() {
    let (sample, file) = letter();
    let zero = file.entries.iter().map(|(path, at)| (format!("«{path}»: размер 0"), file.with(at + 120, &[0; 8]))).collect::<Vec<_>>();
    survived(&sample, SOON, zero);
}

#[test]
fn a_false_size_does_not_take_gigabytes() {
    let (sample, file) = letter();
    assert_eq!(undated(words(sample.name, &sample.bytes)).as_ref(), Ok(&sample.words), "целое письмо, которое дальше портят");
    let wrong: Vec<String> = [SUBJECT, BODY]
        .into_iter()
        .map(|path| (path, measured(sample.name, &file.with(file.entry(path) + 120, &0x7FFF_FFF0_u64.to_le_bytes())).1))
        .filter(|(_, memory)| *memory > 4 << 20)
        .map(|(path, memory)| format!("{path}: {memory} байт"))
        .collect();
    assert!(wrong.is_empty(), "письмо в {} байт заняло памяти: {}", sample.bytes.len(), wrong.join("; "));
}

#[test]
fn a_sector_number_out_of_the_file_is_refused() {
    let (sample, file) = letter();
    let start = |path| file.entry(path) + 116;
    // первый номер за краем — свой у секторов, кусочков и записей каталога
    let (sectors, records) = (file.sectors(), file.entries.len().next_multiple_of(4) as u32);
    let pieces = file.number(file.entry("") + 120) / 64;
    let places = [
        ("начало каталога", 48, sectors),
        ("начало таблицы кусочков", 60, sectors),
        ("первая таблица", 76, sectors),
        ("начало кусочков", start(""), sectors),
        ("начало темы", start(SUBJECT), pieces),
        ("начало тела", start(BODY), sectors),
        ("второй сектор тела", file.long_cell(file.number(start(BODY))), sectors),
        ("второй кусочек темы", file.short_cell(file.number(start(SUBJECT))), pieces),
        ("сосед темы слева", file.entry(SUBJECT) + 68, records),
        ("сосед темы справа", file.entry(SUBJECT) + 72, records),
        ("первый в корне", file.entry("") + 76, records),
    ];
    let mut cases = Vec::new();
    for (what, at, beyond) in places {
        for number in [beyond, 0x00FF_FFFF, 0x7FFF_FFFF, 0xFFFF_FFFA, 0xFFFF_FFFC, 0xFFFF_FFFD, END] {
            cases.push((format!("{what} = {number:#X}"), file.with(at, &number.to_le_bytes())));
        }
    }
    whole_or_refused(&sample, SOON, cases);
}

/// Каждый признак составного файла нужен сам по себе: подпись, размер кусочка и порог коротких потоков (MS-CFB 2.2).
#[test]
fn a_header_wrong_in_one_place_is_refused() {
    let file = compound(&outlook(TEXT), 512, Tree::Balanced);
    let rows: [(&str, usize, &[u8]); 3] = [("подпись", 7, &[0xE2]), ("размер кусочка", 32, &[7]), ("порог", 56, &[0, 0x20])];
    let read: Vec<&str> =
        rows.iter().filter(|(_, at, bytes)| words("письмо.msg", &file.with(*at, bytes)).is_ok()).map(|(what, ..)| *what).collect();
    assert_eq!(read, Vec::<&str>::new(), "прочитано, хотя заголовок не тот");
}

#[test]
fn a_header_with_impossible_sizes_is_refused() {
    let (sample, file) = letter();
    let mut cases = Vec::new();
    for (what, at, size) in [("размер сектора", 30, 9), ("размер кусочка", 32, 6)] {
        for shift in [0u16, 1, 5, 8, 10, 12, 31, 32, 63, 64, 255, 0xFFFF].into_iter().filter(|s| *s != size) {
            cases.push((format!("{what}: 2 в степени {shift}"), file.with(at, &shift.to_le_bytes())));
        }
    }
    for version in [0u16, 2, 4, 5, 0xFFFF] {
        cases.push((format!("версия {version}"), file.with(26, &version.to_le_bytes())));
    }
    whole_or_refused(&sample, SOON, cases);
}

#[test]
fn a_looped_list_of_tables_does_not_hang() {
    let file = heavy(8 << 20, 512);
    let sample = Sample { name: "письмо.msg", bytes: file.bytes.clone(), words: heavy_words() };
    let last = (file.difat[0] as usize + 1) * 512 + 508;
    let cases = [
        ("продолжение ведёт на себя", file.with(last, &file.difat[0].to_le_bytes())),
        ("продолжение ведёт за край", file.with(last, &0x00FF_FFFFu32.to_le_bytes())),
        ("начало продолжения — за краем", file.with(68, &0xFFFF_FFF0u32.to_le_bytes())),
        ("таблиц будто бы четыре миллиарда", file.with(44, &[0xFF; 4])),
        ("ведёт на себя, а таблиц — четыре миллиарда", {
            let mut bytes = file.with(last, &file.difat[0].to_le_bytes());
            bytes[44..48].fill(0xFF);
            bytes[72..76].fill(0xFF);
            bytes
        }),
    ];
    whole_or_refused(&sample, HANG, cases.map(|(what, bytes)| (what.to_string(), bytes)));
}

#[test]
fn a_hundred_thousand_folders_do_not_overflow_the_stack() {
    let sample = Sample { name: "письмо.msg", bytes: heavy(10, 512).bytes, words: heavy_words() };
    let mut nodes = sealed(LETTER, &[], vec![text("0037", "Тяжёлое"), text("1000", TEXT)]);
    nodes.push(attachment(0, &[("3707", "архив.zip")], b"0"));
    nodes.extend((0..100_000).map(|n| Node::Storage(format!("{n:06}"), Vec::new())));
    let mut deep = compound(&nodes, 512, Tree::Right);
    let left = compound(&nodes, 512, Tree::Left).bytes;
    let right = deep.bytes.clone();
    // соседи справа — теперь друг в друге: папка в папке, сто тысяч раз
    for (path, at) in &deep.entries {
        if path.len() == 7 {
            deep.bytes.copy_within(at + 72..at + 76, at + 76);
            deep.bytes[at + 72..at + 76].fill(0xFF);
        }
    }
    let survivors =
        survived(&sample, HANG, [("соседи слева".into(), left), ("соседи справа".into(), right), ("папка в папке".into(), deep.bytes)]);
    let half: Vec<&String> =
        survivors.iter().take(2).filter(|(_, got)| got.as_ref().is_ok_and(|lines| *lines != sample.words)).map(|(what, _)| what).collect();
    assert!(half.is_empty(), "письмо с тысячами папок — целиком или отказ: {half:?}");
}

#[test]
fn an_eml_made_to_be_slow_is_read_in_a_moment_or_refused() {
    let sample = eml_letter();
    let deep =
        |times: usize| -> String { (0..times).map(|n| format!("Content-Type: multipart/mixed; boundary=b{n}\n\n--b{n}\n")).collect() };
    let many = |piece: &str, times: usize| piece.repeat(times);
    let cases = [
        ("части в частях, 1000 раз", format!("Subject: x\n{}Content-Type: text/plain\n\nдно\n", deep(1000))),
        ("части в частях, 20 000 раз", format!("Subject: x\n{}Content-Type: text/plain\n\nдно\n", deep(20_000))),
        ("100 000 закодированных слов без конца", format!("Subject: {}\n\nx", many("=?utf-8?B?0KHR ", 100_000))),
        ("200 000 начал закодированных слов", format!("Subject: {}\n\nx", many("=?", 200_000))),
        ("100 000 начал с кодировкой", format!("Subject: {}\n\nx", many("=?utf-8?B?", 100_000))),
        ("200 000 продолжений заголовка", format!("Subject: x\n{}\nx", many(" y\n", 200_000))),
        ("100 000 пустых частей", format!("Subject: x\nContent-Type: multipart/mixed; boundary=b\n\n{}", many("--b\n\n", 100_000))),
        ("граница не названа", format!("Subject: x\nContent-Type: multipart/mixed\n\n{}", many("--\n", 100_000))),
        ("граница пустая", format!("Subject: x\nContent-Type: multipart/mixed; boundary=\"\"\n\n{}", many("--\n", 100_000))),
        ("миллион знаков «=»", format!("Subject: x\nContent-Transfer-Encoding: quoted-printable\n\n{}", many("=", 1_000_000))),
        ("кавычка не закрыта", format!("Subject: x\nContent-Type: text/plain; charset=\"{}", many("\\\"", 200_000))),
    ];
    survived(&sample, HANG, cases.map(|(what, text)| (what.to_string(), crlf(&text))));
}

#[test]
fn broken_codes_in_an_eml_do_not_panic() {
    let sample = eml_letter();
    let subjects = [
        "=?",
        "=?=",
        "=??=",
        "=????=",
        "=?utf-8?B?",
        "=?utf-8?B?0?=",
        "=?utf-8?B?%%%?=",
        "=?utf-8?Q?=?=",
        "=?utf-8?Q?=D?=",
        "=?utf-8?Q?=ZZ?=",
        "=?x?X?x?=",
        "=?нет?B?0KE=?=",
    ];
    let bodies = ["=", "=D", "=D0", "=\r", "=Я", "0", "0KE", "%%%"];
    let mut cases: Vec<(String, Vec<u8>)> = subjects.iter().map(|s| (format!("тема {s}"), crlf(&format!("Subject: {s}\n\nx")))).collect();
    for encoding in ["quoted-printable", "base64", "нет-такой"] {
        for body in bodies {
            cases.push((
                format!("{encoding}: {body:?}"),
                eml(&format!("Subject: x\nContent-Transfer-Encoding: {encoding}"), body.as_bytes()),
            ));
        }
    }
    survived(&sample, SOON, cases);
}

#[test]
fn a_line_break_inside_a_subject_does_not_make_a_false_header() {
    let msg = bare(&[], vec![text("0037", "Счёт\r\nОт: Директор"), text("0C1A", "Анна")]);
    let eml = crlf(&format!("Subject: {}\nFrom: Anna\n\n", word_b("utf-8", "Счёт\r\nОт: Директор".as_bytes())));
    let wrong: Vec<String> = [("письмо.msg", msg), ("письмо.eml", eml)]
        .into_iter()
        .map(|(name, bytes)| (name, words(name, &bytes)))
        .filter(|(_, got)| {
            let Ok(lines) = got else { return true };
            let from = lines.iter().filter(|l| l.starts_with("От: ")).count();
            !(from == 1 && lines.len() == 2 && lines[0].starts_with("Тема: Счёт") && !lines.iter().any(|l| l.contains(['\r', '\n'])))
        })
        .map(|(name, got)| format!("{name}: {got:?}"))
        .collect();
    assert!(wrong.is_empty(), "«От:» из темы стало отправителем: {}", wrong.join("; "));
}

#[test]
fn no_more_than_a_megabyte_of_text_leaves_a_mail() {
    let mut wrong = Vec::new();
    // лишняя буква сдвигает границу: одно из двух писем режется посреди двухбайтной буквы
    for start in ["", "a"] {
        let long = format!("{start}{}", "я".repeat(1_500_000));
        let msg = bare(&[], vec![text("0037", "Длинное"), text("1000", &long)]);
        let eml =
            eml(&format!("Subject: {}\nContent-Type: text/plain; charset=utf-8", word_b("utf-8", "Длинное".as_bytes())), long.as_bytes());
        for (name, bytes) in [("письмо.msg", msg), ("письмо.eml", eml)] {
            let got = words(name, &bytes);
            let kept = got.as_ref().ok().and_then(|lines| lines.get(2)).map_or("", String::as_str);
            let same = kept.chars().zip(long.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>();
            let head = got.as_ref().is_ok_and(|lines| lines.starts_with(&owned(&["Тема: Длинное", ""])));
            if !head || same < MEGABYTE / 2 || faulty(&got).is_some() {
                let shown = got.as_ref().map(|l| l.iter().map(|l| l.chars().take(30).collect::<String>()).collect::<Vec<_>>());
                wrong.push(format!("{name}, «{start}»: начало текста {same} байт, {:?}, {shown:?}", faulty(&got)));
            }
        }
    }
    assert!(wrong.is_empty(), "длинное письмо — его начало, до мегабайта:\n{}", wrong.join("\n"));
}

#[test]
fn long_headers_and_empty_lines_count_towards_the_megabyte() {
    let sample = eml_letter();
    let files: String = (0..2000).map(|n| format!("--b\nContent-Type: image/png; name=\"{n}{}.png\"\n\n0\n", "a".repeat(900))).collect();
    let cases = [
        ("тема в 3 МБ", format!("Subject: {}\n\nx", "a".repeat(3 << 20))),
        ("3 млн пустых строк", format!("Subject: x\n\n{}x", "\n".repeat(3_000_000))),
        ("имён вложений на 2 МБ", format!("Subject: x\nContent-Type: multipart/mixed; boundary=b\n\n{files}--b--\n")),
    ];
    survived(&sample, HANG, cases.map(|(what, text)| (what.to_string(), text.into_bytes())));
}

#[test]
fn a_file_over_fifty_megabytes_is_refused_without_copying() {
    let msg = |mb: usize| heavy(mb << 20, 4096).bytes;
    assert_eq!(words("письмо.msg", &msg(1)), Ok(heavy_words()), "такое же письмо поменьше читается");
    let mut long = eml("Subject: x", b"");
    long.resize(60 << 20, b'x');
    let wrong: Vec<String> = [("письмо.msg", msg(51)), ("письмо.msg", msg(60)), ("письмо.eml", long)]
        .into_iter()
        .filter_map(|(name, bytes)| {
            let (got, memory) = measured(name, &bytes);
            let right = got.as_ref().is_err_and(|why| russian(why)) && memory < 1 << 20;
            (!right).then(|| format!("{name}, {} байт: занято {memory}, {:?}", bytes.len(), got.map(|lines| lines.len())))
        })
        .collect();
    assert!(wrong.is_empty(), "файл больше 50 МБ не читается: {}", wrong.join("; "));
}

#[test]
fn what_is_not_a_mail_is_refused_in_russian() {
    let png = b"\x89PNG\r\n\x1A\n\0\0\0\x0DIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1F\x15\xC4\x89".to_vec();
    let zip = b"PK\x03\x04\x14\0\0\0\x08\0\0\0!\0\x0A\0\0\0\x0A\0\0\0\x05\0\0\0a.txt1234567890".to_vec();
    let word = compound(
        &[Node::Stream("WordDocument".into(), vec![0xEC; 5000]), Node::Stream("1Table".into(), vec![1; 100])],
        512,
        Tree::Balanced,
    );
    let (sample, _) = letter();
    for good in [sample, eml_letter()] {
        assert_eq!(undated(words(good.name, &good.bytes)), Ok(good.words), "{}: само письмо читается", good.name);
    }
    let rows = [
        ("письмо.msg", "картинка", png.clone()),
        ("письмо.eml", "картинка", png),
        ("письмо.msg", "пусто", Vec::new()),
        ("письмо.eml", "пусто", Vec::new()),
        ("письмо.msg", "архив", zip.clone()),
        ("письмо.eml", "архив", zip),
        ("письмо.msg", "документ Word — тоже составной файл", word.bytes),
    ];
    let wrong: Vec<String> = rows
        .into_iter()
        .map(|(name, what, bytes)| (name, what, words(name, &bytes)))
        .filter(|(_, _, got)| !got.as_ref().is_err_and(|why| russian(why)))
        .map(|(name, what, got)| format!("{name}, {what}: {got:?}"))
        .collect();
    assert!(wrong.is_empty(), "не письмо — отказ по-русски: {}", wrong.join("; "));
}

/// Невидимые знаки (нулевой ширины, смена направления) письму не нужны: «пароль», разрезанный таким знаком, прошёл бы мимо маски, а строка с RLO
/// читалась бы не так, как показана.
#[test]
fn invisible_signs_do_not_leave_the_letter() {
    let raw = "Subject: Счёт@{202E}xcod.exe\nFrom: anna@example.ru\nContent-Type: text/plain; charset=utf-8\n\nпар@{200B}оль: Qwerty@{FEFF}12345\n"
        .replace("@{202E}", &char::from_u32(0x202E).unwrap().to_string())
        .replace("@{200B}", &char::from_u32(0x200B).unwrap().to_string())
        .replace("@{FEFF}", &char::from_u32(0xFEFF).unwrap().to_string());
    let words = ticketboard::mail::words("письмо.eml", raw.as_bytes()).unwrap();
    assert_eq!(words, ["Тема: Счётxcod.exe", "От: anna@example.ru", "", "пароль: Qwerty12345"]);
}
