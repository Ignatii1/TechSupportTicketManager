//! Составной файл Microsoft (MS-CFB): в нём лежат письма Outlook (`mail.rs`) и старые таблицы Excel (`tables/xls.rs`). Файл приходит от чужих людей,
//! поэтому каждая граница проверена; None — повреждён.

use crate::intraservice::charset;

/// Конец цепочки секторов.
const END: u32 = 0xFFFF_FFFE;
/// Соседа или вложенной записи в каталоге нет.
const NONE: u32 = 0xFFFF_FFFF;
/// Поток короче лежит кусочками по 64 байта в общем потоке.
const CUTOFF: u64 = 4096;
const PIECE: usize = 64;

/// Записи одной папки: имя и номер в каталоге.
pub(crate) type Folder = Vec<(String, u32)>;

pub(crate) struct Compound<'a> {
    bytes: &'a [u8],
    sector: usize,
    /// Номера секторов таблицы цепочек.
    fat: Vec<u32>,
    directory: Vec<u8>,
    /// Таблица цепочек кусочков и поток, в котором они лежат.
    mini_fat: Vec<u8>,
    mini: Vec<u8>,
}

pub(crate) fn number(bytes: &[u8], at: usize) -> Option<u32> {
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
    pub(crate) fn open(bytes: &'a [u8]) -> Option<Self> {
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

    /// Список «виденных» записей для обхода папок: корень уже виден.
    pub(crate) fn unseen(&self) -> Option<Vec<bool>> {
        let mut seen = vec![false; self.directory.len() / 128];
        *seen.first_mut()? = true;
        Some(seen)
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

    pub(crate) fn stream(&self, id: u32) -> Option<Vec<u8>> {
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
    pub(crate) fn folder(&self, id: u32, seen: &mut [bool]) -> Option<Folder> {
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

pub(crate) fn utf16(bytes: &[u8]) -> String {
    charset::decode(bytes, Some("utf-16le"))
}
