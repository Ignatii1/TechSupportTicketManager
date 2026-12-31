//! Буфер обмена: текст — для быстрого добавления (скопировал ссылку в браузере → клавиша → Enter), файлы и картинка — для заметки (1.15.0).
//! Через уже подключённый `windows`, без своей библиотеки.

use std::path::PathBuf;

/// Что лежит в буфере для заметки с файлом (1.15.0). Слова — без самих слов: их вставляет поле, где стоит курсор.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pasted {
    /// Файлы из Проводника.
    Files(Vec<PathBuf>),
    Text,
    /// Картинка — байты PNG.
    Picture(Vec<u8>),
    Nothing,
    /// Картинка есть, а прочесть её не вышло.
    Unread,
    /// Буфер держит другая программа.
    Busy,
}

/// В каком виде буфер что-то предлагает: `CF_HDROP`, слова, «PNG», `CF_DIB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Files,
    Text,
    Png,
    Dib,
}

/// Что лежит в буфере обмена.
#[cfg(windows)]
pub fn pasted() -> Pasted {
    native::pasted()
}

/// Не Windows — слова: их вставляет само поле.
#[cfg(not(windows))]
pub fn pasted() -> Pasted {
    Pasted::Text
}

/// Что взять, когда предложено несколько видов сразу. Слова — раньше картинки: Excel кладёт ячейки и так, и так.
pub fn first(offered: &[Kind]) -> Option<Kind> {
    [Kind::Files, Kind::Text, Kind::Png, Kind::Dib].into_iter().find(|kind| offered.contains(kind))
}

/// Начинаются ли байты как PNG.
pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// Файл BMP из `CF_DIB` (картинка без заголовка файла); заголовок обещает больше, чем есть байтов, — None.
// ponytail: сжатые точки (RLE, JPEG, PNG внутри DIB) не берём: в буфер их не кладут, а длину их знает только `biSizeImage`
pub fn bmp_of_dib(dib: &[u8]) -> Option<Vec<u8>> {
    const FILE_HEAD: u64 = 14;
    const BITFIELDS: u32 = 3;
    let two = |at: usize| Some(u16::from_le_bytes(dib.get(at..at + 2)?.try_into().ok()?));
    let four = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let head = four(0)?;
    // у самого старого заголовка размеры — по два байта, цвет палитры — три
    let (width, height, bits, compression, used, color) = match head {
        12 => (two(4)?.into(), two(6)?.into(), two(10)?, 0, 0, 3),
        40 | 108 | 124 => {
            let (width, height) = (four(4)? as i32, four(8)? as i32);
            // высота меньше нуля — строки сверху вниз
            (u32::try_from(width).ok()?, height.unsigned_abs(), two(14)?, four(16)?, four(32)?, 4)
        }
        _ => return None,
    };
    if width == 0 || height == 0 || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
        return None;
    }
    let masks = match compression {
        0 => 0,
        // у заголовков длиннее маски — внутри
        BITFIELDS if matches!(bits, 16 | 32) => {
            if head == 40 {
                12
            } else {
                0
            }
        }
        _ => return None,
    };
    let colors = if used == 0 && bits <= 8 { 1 << bits } else { u64::from(used) };
    let start = FILE_HEAD + u64::from(head) + masks + colors * color;
    let row = (u64::from(width) * u64::from(bits)).div_ceil(32) * 4;
    let whole = FILE_HEAD + dib.len() as u64;
    if row.checked_mul(height.into())?.checked_add(start)? > whole {
        return None;
    }
    let (whole, start) = (u32::try_from(whole).ok()?, u32::try_from(start).ok()?);
    Some([b"BM", &whole.to_le_bytes()[..], &[0; 4], &start.to_le_bytes(), dib].concat())
}

#[cfg(windows)]
mod native {
    use super::{Kind, Pasted, bmp_of_dib, first, is_png};
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::sync::Once;
    use std::time::Duration;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
    };
    use windows::Storage::Streams::{Buffer, DataReader, DataWriter, InMemoryRandomAccessStream, InputStreamOptions};
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::core::w;

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    /// Больше точек не распаковываем: 100 млн — это уже 400 МБ на каждую копию.
    const MAX_PIXELS: u64 = 100_000_000;

    pub fn pasted() -> Pasted {
        let Some(open) = Open::new() else { return Pasted::Busy };
        // SAFETY: строка живёт всю программу
        let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
        let kinds = [(CF_HDROP, Kind::Files), (CF_UNICODETEXT, Kind::Text), (png, Kind::Png), (CF_DIB, Kind::Dib)];
        // SAFETY: вызов без указателей
        let offered = |format: u32| unsafe { IsClipboardFormatAvailable(format) }.is_ok();
        let offered: Vec<Kind> = kinds.into_iter().filter(|(format, _)| offered(*format)).map(|(_, kind)| kind).collect();
        match first(&offered) {
            None => Pasted::Nothing,
            Some(Kind::Text) => Pasted::Text,
            Some(Kind::Files) => match open.bytes(CF_HDROP).map(|bytes| names(&bytes)) {
                Some(files) if !files.is_empty() => Pasted::Files(files),
                _ => Pasted::Nothing,
            },
            Some(Kind::Png | Kind::Dib) => {
                // под именем «PNG» бывает и не PNG
                if let Some(ready) = open.bytes(png).filter(|bytes| is_png(bytes)) {
                    return Pasted::Picture(ready);
                }
                let dib = open.bytes(CF_DIB);
                drop(open); // дальше буфер не нужен, а другим программам — нужен
                dib.and_then(|dib| bmp_of_dib(&dib)).and_then(png_of).map_or(Pasted::Unread, Pasted::Picture)
            }
        }
    }

    /// Открытый буфер обмена: закрывается, чем бы чтение ни кончилось.
    struct Open;

    impl Open {
        /// До пяти попыток через 40 мс, как у `set_text`.
        fn new() -> Option<Open> {
            (0..5).find_map(|attempt| {
                if attempt > 0 {
                    std::thread::sleep(Duration::from_millis(40));
                }
                // SAFETY: указателей не передаём; открытый закроет `Drop`
                unsafe { OpenClipboard(None) }.is_ok().then_some(Open)
            })
        }

        /// Копия данных этого вида.
        fn bytes(&self, format: u32) -> Option<Vec<u8>> {
            // SAFETY: буфер открыт (`self`), и память данных — его, пока не закрыт; на время копии она заперта, а копируется ровно столько,
            // сколько в ней есть (`GlobalSize`)
            unsafe {
                let global = HGLOBAL(GetClipboardData(format).ok()?.0);
                let from = GlobalLock(global) as *const u8;
                if from.is_null() {
                    return None;
                }
                let copy = std::slice::from_raw_parts(from, GlobalSize(global)).to_vec();
                // ноль здесь — «больше не заперт», а не ошибка
                let _ = GlobalUnlock(global);
                Some(copy)
            }
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: буфер открыт этим же потоком (`Open::new`)
            let _ = unsafe { CloseClipboard() };
        }
    }

    /// Имена из `CF_HDROP` (`DROPFILES`): где они начинаются, точка, «не в рамке», «в UTF-16»; каждое кончается нулём, список — пустым именем.
    // ponytail: имена не в UTF-16 (программы девяностых) не берём
    fn names(bytes: &[u8]) -> Vec<PathBuf> {
        let four = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        let Some(list) = four(0).filter(|_| four(16).is_some_and(|wide| wide != 0)).and_then(|start| bytes.get(start as usize..)) else {
            return Vec::new();
        };
        let units: Vec<u16> = list.as_chunks::<2>().0.iter().map(|two| u16::from_le_bytes(*two)).collect();
        units.split(|unit| *unit == 0).take_while(|name| !name.is_empty()).map(|name| OsString::from_wide(name).into()).collect()
    }

    /// BMP → PNG. В своём потоке: поток окна — STA, и ждать на нём ответа WinRT нельзя.
    fn png_of(bmp: Vec<u8>) -> Option<Vec<u8>> {
        // COM — на всю жизнь процесса: почему, сказано в `ocr.rs`
        static COM: Once = Once::new();
        COM.call_once(|| {
            // SAFETY: указателей не передаём; не вышло — о том же скажет следующий вызов
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        std::thread::spawn(move || encoded(&bmp).ok().flatten()).join().ok().flatten()
    }

    /// None — точек больше, чем распаковываем.
    fn encoded(bmp: &[u8]) -> windows::core::Result<Option<Vec<u8>>> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(bmp)?;
        let source = InMemoryRandomAccessStream::new()?;
        source.WriteAsync(&writer.DetachBuffer()?)?.join()?;
        source.Seek(0)?;
        let decoder = BitmapDecoder::CreateAsync(&source)?.join()?;
        let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Ok(None);
        }
        let picture = decoder.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?;
        let mut pixels = picture.join()?.DetachPixelData()?;
        // четвёртый байт точки в `CF_DIB` ничего не значит: у снимка экрана он ноль, а не «прозрачно»
        for point in pixels.as_chunks_mut::<4>().0 {
            point[3] = 255;
        }
        let target = InMemoryRandomAccessStream::new()?;
        let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, &target)?.join()?;
        encoder.SetPixelData(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Straight, width, height, 96.0, 96.0, &pixels)?;
        encoder.FlushAsync()?.join()?;
        let size = target.Size()? as u32; // точек не больше 400 МБ
        target.Seek(0)?;
        let read = target.ReadAsync(&Buffer::Create(size)?, size, InputStreamOptions::None)?.join()?;
        let mut png = vec![0; read.Length()? as usize];
        DataReader::FromBuffer(&read)?.ReadBytes(&mut png)?;
        Ok(Some(png))
    }
}

/// Буфер занят или в нём не текст — None.
#[cfg(windows)]
pub fn text() -> Option<String> {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    // SAFETY: буфер открыт и закрыт здесь же; данные читаются не дальше их размера и до первого нуля
    unsafe {
        OpenClipboard(None).ok()?;
        let text = (|| {
            let data: HANDLE = GetClipboardData(CF_UNICODETEXT).ok()?;
            let global = HGLOBAL(data.0);
            let ptr = GlobalLock(global) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let units = GlobalSize(global) / 2;
            let slice = std::slice::from_raw_parts(ptr, units);
            let len = slice.iter().position(|&c| c == 0).unwrap_or(units);
            let s = String::from_utf16_lossy(&slice[..len]);
            // ноль здесь — «больше не заперт», а не ошибка
            let _ = GlobalUnlock(global);
            Some(s)
        })();
        // открыли сами — закроется
        let _ = CloseClipboard();
        text
    }
}

#[cfg(not(windows))]
pub fn text() -> Option<String> {
    None
}

/// Текст — в буфер обмена (`ClipboardWatcher.TrySetText`): «Копировать» в окне поиска. Буфер держит другая программа (менеджер
/// буфера, перенаправление RDP) — до пяти попыток через 40 мс, как у C#; не вышло — false (пусть нажмут ещё раз).
#[cfg(windows)]
pub fn set_text(text: &str) -> bool {
    (0..5).any(|attempt| {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        set_once(text)
    })
}

#[cfg(windows)]
fn set_once(text: &str) -> bool {
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: память выделена под units целиком и заполнена до разблокировки; отдана буферу — ею владеет он, не отдана —
    // освобождается здесь; буфер открыт и закрыт здесь же
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let done = (|| {
            EmptyClipboard().ok()?;
            let global = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).ok()?;
            let ptr = GlobalLock(global) as *mut u16;
            if ptr.is_null() {
                // своя память: не отдалась — освободится с программой
                let _ = GlobalFree(Some(global));
                return None;
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
            // ноль здесь — «больше не заперт», а не ошибка
            let _ = GlobalUnlock(global);
            if SetClipboardData(CF_UNICODETEXT, Some(HANDLE(global.0))).is_err() {
                // своя память: не отдалась — освободится с программой
                let _ = GlobalFree(Some(global));
                return None;
            }
            Some(())
        })();
        // открыли сами — закроется
        let _ = CloseClipboard();
        done.is_some()
    }
}

#[cfg(not(windows))]
pub fn set_text(_text: &str) -> bool {
    false
}

/// Счётчик буфера обмена (`ClipboardWatcher.SequenceNumber`): растёт при каждой смене содержимого; не Windows — 0.
#[cfg(windows)]
pub fn sequence() -> u32 {
    // SAFETY: вызов без аргументов и без указателей
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
pub fn sequence() -> u32 {
    0
}
