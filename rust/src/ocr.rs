//! Текст на снимках (1.12.0) — распознаванием Windows: без ключей и без сети, картинка не покидает компьютер. Негодный снимок и
//! неработающее чтение — разные ответы (`Failure`): первый больше не читают, второе пробуют снова. Какими бы ни были байты файла,
//! ответ — строки или `Failure`, но не паника: в выпуске она — конец программы. Файл открыт, только пока читаются его байты.

use std::io;
use std::path::Path;
use std::sync::Arc;

/// Почему не прочиталось: снимок негодный (другой раз будет то же) или само чтение не работает (снимок ни при чём — попробуем снова).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Picture(String),
    Reader(String),
}

/// Строки со снимка или почему он не прочитался.
pub type Lines = Result<Vec<String>, Failure>;

/// Чем читать снимки: в программе — распознавание Windows, в проверках — своё.
#[derive(Clone)]
pub struct Reader {
    pub ready: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    pub read: Arc<dyn Fn(&Path) -> Lines + Send + Sync>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Reader")
    }
}

impl Default for Reader {
    fn default() -> Reader {
        Reader { ready: Arc::new(ready), read: Arc::new(read) }
    }
}

/// Есть ли в Windows русское распознавание; нет — что поставить, словами настроек Windows.
pub fn ready() -> Result<(), String> {
    native::ready()
}

/// Строки со снимка, сверху вниз; пусто — текста на нём нет.
pub fn read(path: &Path) -> Lines {
    read_in(RUSSIAN, path)
}

/// То же на другом языке («en-US»); `read` — это `read_in("ru", …)`.
pub fn read_in(language: &str, path: &Path) -> Lines {
    native::read_in(language, path)
}

const RUSSIAN: &str = "ru";

/// Во сколько раз увеличить снимок перед чтением: мелкий шрифт читается заметно лучше. `limit` — наибольшая сторона, что берёт Windows.
pub fn scale(width: u32, height: u32, limit: u32) -> f64 {
    if width == 0 || height == 0 || limit == 0 {
        return 1.0;
    }
    let (long, limit) = (f64::from(width.max(height)), f64::from(limit));
    if long > limit {
        return limit / long;
    }
    let wanted = match long {
        ..=2000.0 => 3.0,
        ..=3000.0 => 2.0,
        _ => 1.0,
    };
    // до 6000 точек только увеличиваем: снимок, который и так длиннее, остаётся как есть
    f64::min(wanted, (limit.min(6000.0) / long).max(1.0))
}

// Дальше до `native` — то, что не зовёт Windows: открыто, чтобы проверялось и без неё.

/// Точки BGRA — на белый лист: у прозрачного фона цвет обычно чёрный, и чёрный текст на нём пропал бы.
pub fn on_white(pixels: &mut [u8]) {
    for [blue, green, red, alpha] in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(*alpha);
        for color in [blue, green, red] {
            *color = ((u32::from(*color) * a + 255 * (255 - a)) / 255) as u8;
        }
        *alpha = 255;
    }
}

/// Строки (верх на снимке, текст) — сверху вниз, без пробелов по краям и без пустых.
pub fn top_down(mut lines: Vec<(f32, String)>) -> Vec<String> {
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.iter().map(|(_, text)| text.trim().to_string()).filter(|text| !text.is_empty()).collect()
}

/// Нет распознавания на этом языке; о русском — и где его поставить. `code` — « (0x…)» от Windows или пусто.
pub fn no_engine(language: &str, code: &str) -> String {
    if language != RUSSIAN {
        return format!("в Windows нет распознавания текста на языке «{language}»{code}");
    }
    format!(
        "в Windows нет русского распознавания текста{code}. Поставить: Параметры → Время и язык → Язык (в Windows 11 — «Язык и регион») → \
         Русский → Языковые параметры → Оптическое распознавание символов"
    )
}

/// Почему файл не прочитался с диска. Словами программы, а не системы: у той текст на языке Windows.
pub fn unread(e: &io::Error) -> String {
    match (e.raw_os_error(), e.kind()) {
        // нарушение совместного доступа и блокировка
        (Some(32 | 33), _) => "файл занят другой программой".into(),
        (_, io::ErrorKind::NotFound) => "файл не найден".into(),
        (_, io::ErrorKind::PermissionDenied) => "нет доступа к файлу".into(),
        (Some(code), _) => format!("файл не прочитался (ошибка Windows {code})"),
        _ => "файл не прочитался".into(),
    }
}

#[cfg(windows)]
mod native {
    use super::{Failure, Lines, RUSSIAN, no_engine, on_white, scale, top_down, unread};
    use std::path::Path;
    use std::sync::Once;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode, SoftwareBitmap,
    };
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, IBuffer, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::CoIncrementMTAUsage;
    use windows::core::{Error, HSTRING};

    /// Больше точек не распаковываем: 100 млн — это уже 400 МБ на каждую копию.
    const MAX_PIXELS: u64 = 100_000_000;
    /// Файл больше — не снимок: 100 млн точек и без сжатия, по 8 байт, меньше.
    const MAX_BYTES: u64 = 1_000_000_000;

    pub fn ready() -> Result<(), String> {
        engine(RUSSIAN).map(|_| ())
    }

    pub fn read_in(language: &str, path: &Path) -> Lines {
        let engine = engine(language).map_err(Failure::Reader)?;
        let limit = OcrEngine::MaxImageDimension().map_err(broken)?;
        let stream = in_memory(&bytes(path)?).map_err(broken)?;
        let bitmap = bitmap(&stream, limit);
        // свой поток в памяти: закрывается без ошибок
        let _ = stream.Close();
        let bitmap = bitmap?;
        let lines = recognize(&engine, &bitmap);
        // своя картинка в памяти
        let _ = bitmap.Close();
        lines.map_err(|e| Failure::Picture(format!("распознавание Windows не справилось со скриншотом{}", code(&e))))
    }

    fn engine(language: &str) -> Result<OcrEngine, String> {
        // COM — на всю жизнь процесса, а не на поток: с последним потоком COM Windows выгрузила бы свои библиотеки, а `windows` помнит
        // указатели в них. Сам крейт включает его, только если первый вызов был из потока без COM, — а он может быть и из потока окна
        static COM: Once = Once::new();
        COM.call_once(|| {
            // SAFETY: указателей не передаём; не вышло — о том же скажет следующий вызов
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        let engine = Language::CreateLanguage(&HSTRING::from(language)).and_then(|l| OcrEngine::TryCreateFromLanguage(&l));
        engine.map_err(|e| no_engine(language, &code(&e)))
    }

    /// Байты файла. Огромный не читаем: на 4 ГБ `WriteBytes` паникует.
    fn bytes(path: &Path) -> Result<Vec<u8>, Failure> {
        if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
            return Err(Failure::Picture("файл больше 1 ГБ — для скриншота это слишком много".into()));
        }
        match std::fs::read(path) {
            Ok(bytes) if bytes.is_empty() => Err(Failure::Picture("файл пуст".into())),
            Ok(bytes) => Ok(bytes),
            Err(e) => Err(Failure::Reader(unread(&e))),
        }
    }

    fn in_memory(bytes: &[u8]) -> windows::core::Result<InMemoryRandomAccessStream> {
        let stream = InMemoryRandomAccessStream::new()?;
        stream.WriteAsync(&buffer(bytes)?)?.join()?;
        stream.Seek(0)?;
        Ok(stream)
    }

    fn buffer(bytes: &[u8]) -> windows::core::Result<IBuffer> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(bytes)?;
        writer.DetachBuffer()
    }

    /// Картинка нужного размера на белом. Размер проверяется по заголовку, до распаковки.
    fn bitmap(stream: &InMemoryRandomAccessStream, limit: u32) -> Result<SoftwareBitmap, Failure> {
        let bad = |e: Error| Failure::Picture(format!("Windows не открыла файл как картинку{}", code(&e)));
        let decoder = BitmapDecoder::CreateAsync(stream).and_then(|opening| opening.join()).map_err(bad)?;
        let (width, height) = (decoder.PixelWidth().map_err(bad)?, decoder.PixelHeight().map_err(bad)?);
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(Failure::Picture(format!("скриншот слишком большой: {width}×{height}, а читаются до 100 млн точек")));
        }
        scaled(&decoder, width, height, scale(width, height, limit)).map_err(bad)
    }

    fn scaled(decoder: &BitmapDecoder, width: u32, height: u32, times: f64) -> windows::core::Result<SoftwareBitmap> {
        let side = |n: u32| (f64::from(n) * times).round().max(1.0) as u32;
        let transform = BitmapTransform::new()?;
        transform.SetScaledWidth(side(width))?;
        transform.SetScaledHeight(side(height))?;
        // увеличивать — плавно, уменьшать — с усреднением, чтобы не пропали тонкие линии
        transform.SetInterpolationMode(if times > 1.0 { BitmapInterpolationMode::Cubic } else { BitmapInterpolationMode::Fant })?;
        let picture = decoder.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?;
        let mut pixels = picture.join()?.DetachPixelData()?;
        on_white(&mut pixels);
        // у самого большого снимка это 400 МБ: лишнюю копию не держим
        let copy = buffer(&pixels)?;
        drop(pixels);
        // масштаб — до поворота: у снимка, лежащего на боку (EXIF), точки пришли уже с переставленными сторонами
        let (width, height) = if decoder.OrientedPixelWidth()? == width { (width, height) } else { (height, width) };
        SoftwareBitmap::CreateCopyFromBuffer(&copy, BitmapPixelFormat::Bgra8, side(width) as i32, side(height) as i32)
    }

    fn recognize(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> windows::core::Result<Vec<String>> {
        let mut lines = Vec::new();
        // First(), а не `for … in Lines()?`: в том `windows` прячет unwrap
        for line in engine.RecognizeAsync(bitmap)?.join()?.Lines()?.First()? {
            let mut top = f32::INFINITY;
            for word in line.Words()?.First()? {
                top = top.min(word.BoundingRect()?.Y);
            }
            lines.push((top, line.Text()?.to_string_lossy()));
        }
        Ok(top_down(lines))
    }

    /// Сломалось то, что от снимка не зависит.
    fn broken(e: Error) -> Failure {
        Failure::Reader(format!("распознавание Windows не работает{}", code(&e)))
    }

    /// « (0x88982F50)» — по коду причину найдут; пусто, если Windows кода не дала (вернула «ничего» вместо ошибки).
    fn code(e: &Error) -> String {
        if e.code().is_ok() { String::new() } else { format!(" ({})", e.code()) }
    }
}

#[cfg(not(windows))]
mod native {
    use super::{Failure, Lines};
    use std::path::Path;

    pub fn ready() -> Result<(), String> {
        Err("текст на скриншотах читается только в Windows".into())
    }

    pub fn read_in(_language: &str, _path: &Path) -> Lines {
        ready().map(|()| Vec::new()).map_err(Failure::Reader)
    }
}
