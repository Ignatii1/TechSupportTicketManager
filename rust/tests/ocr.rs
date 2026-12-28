//! Текст на снимках: одну картинку читает сама Windows (`Windows.Media.Ocr`). Во сколько раз увеличить и ответ не на Windows проверяются
//! везде; само распознавание — только на Windows (`on_windows`; на Linux этот раздел лишь собирается под Windows). Там нет русского
//! распознавания (CI), поэтому читаются английские слова, `read_in("en-US", …)`.

#[cfg(not(windows))]
use std::path::Path;
#[cfg(not(windows))]
use ticketboard::ocr::{Failure, Lines, Reader, read, read_in, ready};
use ticketboard::ocr::{no_engine, on_white, scale, top_down, unread};

// ---------- во сколько раз увеличить ----------

/// Строки (длинная сторона, короткая, предел Windows, во сколько раз), где вышло не то: каждая — лёжа и стоя.
fn wrong_scales(rows: &[(u32, u32, u32, f64)]) -> Vec<String> {
    let mut wrong = Vec::new();
    for &(long, short, limit, expected) in rows {
        for (width, height) in [(long, short), (short, long)] {
            let got = scale(width, height, limit);
            // NaN — тоже не то: с ним сравнение ложно
            let same = (got - expected).abs() < 1e-9;
            if !same {
                wrong.push(format!("{width}×{height}, предел {limit}: ждали ×{expected}, вышло ×{got}"));
            }
        }
    }
    wrong
}

#[track_caller]
fn scales(what: &str, rows: &[(u32, u32, u32, f64)]) {
    let wrong = wrong_scales(rows);
    assert!(wrong.is_empty(), "{what}:\n{}", wrong.join("\n"));
}

#[test]
fn small_pictures_are_enlarged_by_the_longer_side() {
    let limit = 10_000; // столько ответила Windows Server 2025
    scales(
        "до 2000 точек — втрое, до 3000 — вдвое, длиннее — как есть",
        &[
            (1, 1, limit, 3.0),
            (640, 480, limit, 3.0),
            (1999, 1080, limit, 3.0),
            (2000, 1, limit, 3.0),
            (2000, 2000, limit, 3.0),
            (2001, 1, limit, 2.0),
            (2001, 2000, limit, 2.0),
            (2560, 1440, limit, 2.0),
            (2999, 1999, limit, 2.0),
            (3000, 3000, limit, 2.0),
            (3001, 1, limit, 1.0),
            // короткая сторона просит увеличить, длинная — нет: решает длинная
            (3001, 300, limit, 1.0),
            (3840, 2160, limit, 1.0),
            // 6000 — предел увеличенного снимка: большой снимок до него не уменьшают
            (6000, 4000, limit, 1.0),
            (6001, 4000, limit, 1.0),
            (9999, 50, limit, 1.0),
            (10_000, 10_000, limit, 1.0),
        ],
    );
}

#[test]
fn enlarged_picture_stays_within_the_limit_of_windows() {
    scales(
        "Windows берёт меньше 6000 точек — увеличиваем, насколько влезает",
        &[
            (866, 600, 2600, 3.0), // 2598
            (867, 600, 2600, 2600.0 / 867.0),
            (1300, 700, 2600, 2.0),
            (2000, 700, 2600, 1.3),
            (2001, 700, 2600, 2600.0 / 2001.0),
            (2599, 700, 2600, 2600.0 / 2599.0),
            (2600, 700, 2600, 1.0),
            (333, 200, 1000, 3.0), // 999
            (334, 200, 1000, 1000.0 / 334.0),
            (500, 500, 1000, 2.0),
            (999, 20, 1000, 1000.0 / 999.0),
            (1000, 1000, 1000, 1.0),
            (2000, 1500, 6000, 3.0),
            (2000, 1500, 5999, 5999.0 / 2000.0),
            (3000, 1500, 5999, 5999.0 / 3000.0),
        ],
    );
}

#[test]
fn picture_larger_than_the_limit_is_reduced_to_it() {
    scales(
        "снимок больше предела Windows уменьшается ровно до него",
        &[
            (10_001, 700, 10_000, 10_000.0 / 10_001.0),
            (20_000, 5000, 10_000, 0.5),
            (2601, 2601, 2600, 2600.0 / 2601.0),
            // без предела было бы ×2 и ×1
            (3000, 1000, 2600, 2600.0 / 3000.0),
            (5200, 1000, 2600, 0.5),
            (1001, 10, 1000, 1000.0 / 1001.0),
            (4000, 3000, 1000, 0.25),
            (u32::MAX, 1, 10_000, 10_000.0 / u32::MAX as f64),
        ],
    );
}

/// Пустых картинок и нулевого предела не бывает у хорошего файла, но у битого — сколько угодно: масштаб — 1, а не бесконечность и не 0.
/// Прозрачное — на белый лист: чёрный текст на прозрачном фоне (его цвет обычно тоже чёрный) остаётся чёрным на белом.
#[test]
fn a_transparent_picture_is_put_on_white() {
    let mut pixels = vec![
        0, 0, 0, 0, // прозрачная точка
        0, 0, 0, 255, // чёрный текст
        10, 20, 30, 255, // непрозрачный цвет — как был
        0, 0, 0, 128, // край буквы
        200, 100, 0, 51, // едва видный цвет
    ];
    on_white(&mut pixels);
    assert_eq!(pixels, [255, 255, 255, 255, 0, 0, 0, 255, 10, 20, 30, 255, 127, 127, 127, 255, 244, 224, 204, 255]);
}

#[test]
fn lines_go_by_height_trimmed_and_without_empty_ones() {
    let line = |top: f32, text: &str| (top, text.to_string());
    let got =
        top_down(vec![line(70.5, " вторая "), line(140.0, "третья"), line(100.0, "  "), line(16.0, "первая"), line(f32::INFINITY, "")]);
    assert_eq!(got, ["первая", "вторая", "третья"]);
}

/// Почему файл не прочёлся — словами программы: текст системы был бы на языке Windows. Номера — ошибки Windows.
#[test]
fn a_file_that_was_not_read_says_why() {
    let os = |code: i32| unread(&std::io::Error::from_raw_os_error(code));
    assert_eq!((os(32), os(33)), ("файл занят другой программой".to_string(), "файл занят другой программой".to_string()));
    assert_eq!(unread(&std::io::ErrorKind::NotFound.into()), "файл не найден");
    assert_eq!(unread(&std::io::ErrorKind::PermissionDenied.into()), "нет доступа к файлу");
    assert_eq!(unread(&std::io::ErrorKind::UnexpectedEof.into()), "файл не прочитался");
}

#[test]
fn without_an_engine_the_words_lead_to_the_settings_of_windows() {
    let russian = no_engine("ru", " (0x80004005)");
    for words in ["русского распознавания", "(0x80004005)", "Параметры", "Время и язык", "Русский", "Оптическое распознавание символов"]
    {
        assert!(russian.contains(words), "нет «{words}»: {russian}");
    }
    let other = no_engine("de-DE", "");
    assert!(other.contains("«de-DE»") && !other.contains("Параметры"), "{other}");
}

#[test]
fn zero_sizes_leave_the_picture_as_it_is() {
    scales("ноль не делит", &[(0, 0, 10_000, 1.0), (100, 0, 10_000, 1.0), (20_000, 0, 10_000, 1.0), (100, 100, 0, 1.0), (0, 0, 0, 1.0)]);
}

#[test]
fn any_size_fits_and_is_never_reduced_without_need() {
    let mut wrong = Vec::new();
    for limit in [1, 7, 1000, 2600, 4096, 5999, 6000, 6001, 10_000, 16_384, u32::MAX] {
        for long in (1..=12_100).step_by(11) {
            let got = scale(long, long.div_ceil(3), limit);
            let side = (long as f64 * got).round();
            let fits = got > 0.0 && side <= limit as f64 && (got <= 1.0 || side <= 6000.0);
            let not_reduced = long > limit || got >= 1.0;
            if !(fits && not_reduced && got <= 3.0) {
                wrong.push(format!("{long} при пределе {limit}: ×{got}, сторона {side}"));
            }
        }
    }
    assert!(wrong.is_empty(), "снимок не влез или уменьшен зря — {}, первые:\n{}", wrong.len(), wrong[..wrong.len().min(10)].join("\n"));
}

// ---------- не на Windows ----------

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_recognition() {
    let answer = ready();
    assert!(matches!(&answer, Err(text) if text.contains("на скриншотах читается только в Windows")), "ready() не на Windows: {answer:?}");
}

/// Что за файл, не важно: пустой и пропавший отвечают то же, что хороший, — снимок не объявлен негодным навсегда (папку потом откроют на Windows).
#[cfg(not(windows))]
#[test]
fn elsewhere_no_picture_is_blamed() {
    let dir = std::env::temp_dir().join(format!("tb-rs-ocr-elsewhere-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("снимок.png");
    image::save_buffer(&good, &[255; 30 * 20], 30, 20, image::ColorType::L8).unwrap();
    std::fs::write(dir.join("пустой.png"), "").unwrap();
    std::fs::write(dir.join("битый.png"), "не картинка").unwrap();
    let mut wrong = Vec::new();
    for name in ["снимок.png", "пустой.png", "битый.png", "нет такого.png", ""] {
        let path = dir.join(name);
        for (what, got) in [("read", read(&path)), ("read_in", read_in("en-US", &path))] {
            if !matches!(&got, Err(Failure::Reader(text)) if text.contains("только в Windows")) {
                wrong.push(format!("{what}(«{name}»): {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "ждали «чтение не работает: только в Windows»:\n{}", wrong.join("\n"));
}

/// В программе `Reader::default()` — это `ready` и `read`, а не своя заглушка.
#[cfg(not(windows))]
#[test]
fn default_reader_is_the_real_one() {
    let reader = Reader::default();
    let (answer, lines): (_, Lines) = ((reader.ready)(), (reader.read)(Path::new("снимок.png")));
    assert!(matches!(&answer, Err(text) if text.contains("только в Windows")), "ready: {answer:?}");
    assert_eq!(lines, Err(Failure::Reader(answer.unwrap_err())), "read отвечает теми же словами");
}

// ---------- само распознавание ----------

/// Первый раз эти проверки идут на CI (windows-latest). Образцы рисуются здесь же, слова выдуманы; прочитанное сравнивается нестрого:
/// распознавание вправе ошибиться в знаке препинания или поделить строку, но слова и порядок строк должны быть.
#[cfg(windows)]
mod on_windows {
    use image::ImageEncoder;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};
    use slint::{ComponentHandle, ModelRc, PhysicalSize, VecModel};
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::{Arc, Barrier, mpsc};
    use std::time::{Duration, Instant};
    use ticketboard::ocr::{Failure, Lines, Reader, read, read_in, ready};
    use windows::Globalization::Language;
    use windows::Media::Ocr::OcrEngine;

    // ---------- рисунки ----------

    slint::slint! {
        export struct Line { text: string, x: length, y: length, size: length }
        export component Paper inherits Window {
            in property <[Line]> lines;
            background: white;
            default-font-family: "Segoe UI";
            for line in lines: Text { x: line.x; y: line.y; text: line.text; font-size: line.size; color: black; }
        }
    }

    struct Headless(Rc<MinimalSoftwareWindow>);

    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }

    /// Картинка из памяти: `rgb` — по три байта на точку, строки сверху вниз.
    struct Picture {
        width: u32,
        height: u32,
        rgb: Vec<u8>,
    }

    /// Чёрный текст на белом: (слева, сверху, кегль в точках, строка). Slint ставится один раз на поток, поэтому рисует каждый раз новый.
    fn draw(width: u32, height: u32, lines: &[(f32, f32, f32, &str)]) -> Picture {
        let lines: Vec<Line> = lines.iter().map(|&(x, y, size, text)| Line { text: text.into(), x, y, size }).collect();
        let empty = lines.is_empty();
        let rgb = std::thread::spawn(move || {
            let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            slint::platform::set_platform(Box::new(Headless(window.clone()))).unwrap();
            let paper = Paper::new().unwrap();
            paper.set_lines(ModelRc::new(VecModel::from(lines)));
            window.set_size(PhysicalSize::new(width, height));
            paper.show().unwrap();
            let mut pixels = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
            window.request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, width as usize);
            });
            pixels.iter().flat_map(|p| [p.red, p.green, p.blue]).collect::<Vec<u8>>()
        })
        .join()
        .unwrap();
        let dark = rgb.iter().filter(|&&v| v < 160).count();
        assert_eq!(dark < 100, empty, "образец нарисован не тот (шрифт не нашёлся?): тёмных точек {dark}");
        Picture { width, height, rgb }
    }

    /// Окно с сообщением об ошибке: кегль 12–14, строки одна под другой.
    const MESSAGE: [&str; 3] = ["Document cannot be posted", "Warehouse balance is negative", "Contact the administrator"];

    fn message() -> Picture {
        draw(360, 130, &[(20.0, 16.0, 14.0, MESSAGE[0]), (20.0, 50.0, 13.0, MESSAGE[1]), (20.0, 84.0, 12.0, MESSAGE[2])])
    }

    fn one_line(text: &str) -> Picture {
        draw(360, 50, &[(20.0, 14.0, 14.0, text)])
    }

    fn png(p: &Picture) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes).write_image(&p.rgb, p.width, p.height, image::ExtendedColorType::Rgb8).unwrap();
        bytes
    }

    /// BMP, 24 бита: строки снизу вверх, синий первым, каждая дополнена до 4 байт.
    fn bmp(p: &Picture) -> Vec<u8> {
        let row = (p.width * 3).next_multiple_of(4);
        let mut out = b"BM".to_vec();
        for n in [54 + row * p.height, 0, 54, 40, p.width, p.height, 1 | (24 << 16), 0, row * p.height, 2835, 2835, 0, 0] {
            out.extend(n.to_le_bytes());
        }
        for line in p.rgb.chunks((p.width * 3) as usize).rev() {
            out.extend(line.chunks(3).flat_map(|c| [c[2], c[1], c[0]]));
            out.extend(std::iter::repeat_n(0, (row - p.width * 3) as usize));
        }
        out
    }

    /// GIF из кадров одного размера, 128 оттенков серого. Без сжатия: таблица сбрасывается каждые 100 точек, и код всегда ровно байт.
    fn gif(frames: &[&Picture]) -> Vec<u8> {
        let (w, h) = (frames[0].width as u16, frames[0].height as u16);
        let size = [w.to_le_bytes(), h.to_le_bytes()].concat();
        let mut out = b"GIF89a".to_vec();
        out.extend(&size);
        out.extend([0xF6, 0, 0]);
        out.extend((0..128u8).flat_map(|v| [v * 2; 3]));
        for frame in frames {
            out.extend([0x21, 0xF9, 4, 4, 50, 0, 0, 0, 0x2C, 0, 0, 0, 0]);
            out.extend(&size);
            out.extend([0, 7]);
            let gray: Vec<u8> = frame.rgb.chunks(3).map(|c| c[1] / 2).collect();
            let mut codes: Vec<u8> = gray.chunks(100).flat_map(|c| [&[128], c].concat()).collect();
            codes.push(129);
            for block in codes.chunks(255) {
                out.push(block.len() as u8);
                out.extend(block);
            }
            out.push(0);
        }
        out.push(0x3B);
        out
    }

    /// PNG, чёрно-белый (бит на точку), весь чёрный: сто миллионов точек — 80 КБ. `rows` — сколько строк в файле на самом деле.
    fn black_png(width: u32, height: u32, rows: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            let body = [kind, data].concat();
            let crc = !body
                .iter()
                .fold(!0u32, |crc, &b| (0..8).fold(crc ^ b as u32, |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }));
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(body);
            out.extend(crc.to_be_bytes());
        };
        chunk(b"IHDR", &[&width.to_be_bytes()[..], &height.to_be_bytes(), &[1, 0, 0, 0, 0]].concat());
        chunk(b"IDAT", &zeros((width.div_ceil(8) as usize + 1) * rows as usize));
        chunk(b"IEND", b"");
        out
    }

    /// Нули, сжатые zlib: один нуль и повторы по 258 (готовые коды Хаффмана из RFC 1951).
    fn zeros(n: usize) -> Vec<u8> {
        let (mut out, mut free) = (vec![0x78, 0x01], 0);
        let mut bits = |code: u32, len: u32| {
            for i in (0..len).rev() {
                if free == 0 {
                    out.push(0);
                    free = 8;
                }
                *out.last_mut().unwrap() |= (((code >> i) & 1) as u8) << (8 - free);
                free -= 1;
            }
        };
        bits(0b110, 3);
        bits(0x30, 8);
        for _ in 0..(n - 1) / 258 {
            bits(0b1100_0101, 8);
            bits(0, 5);
        }
        for _ in 0..(n - 1) % 258 {
            bits(0x30, 8);
        }
        bits(0, 7);
        out.extend(((((n % 65521) as u32) << 16) | 1).to_be_bytes());
        out
    }

    /// «Document cannot be posted», JPEG и WebP (без потерь): кодировщиков у проверок нет, сделано один раз Pillow.
    const JPEG: &str = "\
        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";
    /// Та же строка, снятая телефоном на боку: точки лежат повёрнутыми, как показывать — сказано в EXIF (Orientation 6).
    const SIDEWAYS: &str = "\
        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";
    const WEBP: &str = "\
        UklGRlwCAABXRUJQVlA4TFACAAAvH8ELAIWs2HYjSXpgBEZgBEZgBEZg/NWWnpxLd88+Ef2H4EaSIimWObKmoe6esH54Tv/95+cFxRuB3EegnNR/YBAzUwHiZcHjBe\
        IvAfECrP9Mvol4nngL8SJWVFcDoNkrAjFWGWhRMECyfo6KFiUXiFfhcpgn/ZXbQBd15AosRBfvpGEUo8fszMlly3T9QSkE0GdYshMAHt5KApgrdMBg6gYpn0OVK6JF\
        SdwFvlYavAyYQT93qG1LHbkCS93EO6rugPOUh05OKqDuCqv6VLdlV3kGQywt8yAh1aN8Lie0lEOakjVR3UhXWI564fpNxuHUkSuw1FWc0WxYSkKTlkG6zUCt+oOu1m\
        H8AK1gQBvCfG0YaEG9Fp+JVqWiO3AwhRJGHbkCCzESNTwVu+qE5lWZlKRkfxCtY61McT0k60DoiO+TlCGchyjLWNahSjKyQVNPZLOhKQ+cJmmoM4gus3vsQRJi5UWy\
        kminCyTDIR7hF+Cp/eBjRlNSjkrWBoBmg+rmowBruLoHGvCOKxT9ePKKlvPiVYlnkHbFdZ/EoWt6GhN5CG4A0wi2E259unF5TRwOL9V99GkHFt+Y2BYQzUDPMHiphp\
        0y6Lc97hyaev5YE2MpqdOJdEpwqG4f6Hr/3zUmpdc66bvK7AjAXc9oLY0gKDWN58fNoK+wMAQkD6GpmzjtrUo0lpIh1WmQFpi7QZo+143SBd5MOYmvNTfGSRpuF8AW\
        5IAuGmtiKfabR/0tEFv0EJa6i8+9OU95sac36TIKWhzet//4/M/lNwr/0T0t";

    fn from_base64(text: &str) -> Vec<u8> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode(text).unwrap()
    }

    // ---------- чтение и сравнение ----------

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tb-rs-ocr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    const SAID: &str = "ocr: ";

    /// Строка в журнал CI: мимо перехвата вывода, иначе у прошедшей проверки её не видно, а что ответила Windows, узнать больше негде.
    fn say(text: &str) {
        let _ = writeln!(std::io::stderr(), "{SAID}{text}");
    }

    /// Чтение в обычном потоке, как в программе. Паника потока и зависание — ответ «почему», а не конец всех проверок.
    fn on_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
        let (send, answer) = mpsc::channel();
        std::thread::spawn(move || send.send(work()));
        answer.recv_timeout(Duration::from_secs(120)).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => "чтение не закончилось за две минуты".to_string(),
            mpsc::RecvTimeoutError::Disconnected => "чтение упало (паника): в выпуске это конец программы".to_string(),
        })
    }

    /// Открыть файл единолично — можно, только если его никто больше не держит. Новый файл недолго держит антивирус, поэтому не с первого раза.
    fn alone_with(path: &Path) -> std::io::Result<File> {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let open = OpenOptions::new().read(true).write(true).share_mode(0).open(path);
            if open.is_ok() || Instant::now() > until {
                return open;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn english(path: &Path) -> Result<Lines, String> {
        let path = path.to_path_buf();
        on_thread(move || read_in("en-US", &path))
    }

    /// Что не так с прочитанным; None — всё хорошо. Слова ищутся без учёта регистра, первые слова строк — в разных строках ответа и по порядку.
    fn unlike(got: &Result<Lines, String>, expected: &[&str]) -> Option<String> {
        let Ok(Ok(lines)) = got else { return Some(format!("не прочитано: {got:?}")) };
        if lines.iter().any(|l| l.is_empty() || l.trim() != l) {
            return Some(format!("пустая строка или пробелы по краям: {lines:?}"));
        }
        let lower: Vec<String> = lines.iter().map(|l| l.to_lowercase()).collect();
        let text = lower.join(" ");
        if let Some(word) = expected.iter().flat_map(|l| l.split(' ')).find(|w| !text.contains(&w.to_lowercase())) {
            return Some(format!("нет слова «{word}»: {lines:?}"));
        }
        let first = |l: &&str| l.split(' ').next().unwrap().to_lowercase();
        let at: Vec<Option<usize>> = expected.iter().map(first).map(|w| lower.iter().position(|l| l.contains(&w))).collect();
        (!at.is_sorted_by(|a, b| a < b)).then(|| format!("строки не сверху вниз или слиты: {lines:?}"))
    }

    #[track_caller]
    fn all_good(what: &str, wrong: Vec<String>) {
        assert!(wrong.is_empty(), "{what}:\n{}", wrong.join("\n"));
    }

    /// Текст для человека: коротко, одной строкой, по-русски (слова самой Windows на CI английские), без кода «успешно».
    fn unclear(text: &str, at_most: usize) -> Option<String> {
        let count = |f: fn(&char) -> bool| text.chars().filter(f).count();
        let russian = count(|c| ('а'..='я').contains(&c.to_lowercase().next().unwrap()));
        let latin = count(|c| c.is_ascii_alphabetic());
        let good = russian > latin
            && text.trim() == text
            && !text.contains('\n')
            && text.chars().count() <= at_most
            && !text.contains("0x00000000");
        (!good).then(|| format!("текст не для человека: «{text}»"))
    }

    /// Не «снимок негодный» с понятным текстом без пути; None — всё хорошо.
    fn not_blamed(got: &Result<Lines, String>, path: &Path) -> Option<String> {
        let Ok(Err(Failure::Picture(text))) = got else {
            return Some(format!("ждали «снимок негодный», вышло {got:?}"));
        };
        let (name, dir) = (path.file_name().unwrap().to_str().unwrap(), path.parent().unwrap().to_str().unwrap());
        if text.contains(name) || text.contains(dir) {
            return Some(format!("в тексте путь: «{text}»"));
        }
        unclear(text, 160)
    }

    /// Не «чтение не работает» с понятным текстом; None — всё хорошо.
    fn not_postponed(got: &Result<Lines, String>) -> Option<String> {
        let Ok(Err(Failure::Reader(text))) = got else {
            return Some(format!("ждали «чтение не работает», вышло {got:?}"));
        };
        unclear(text, 300)
    }

    /// Проверка в своём процессе: COM там никто не трогал, и память — только её. В прежнем процессе — готовит папку, запускает ту же
    /// проверку заново и отвечает None; в новом — папка.
    fn alone(name: &str, prepare: impl FnOnce(&Path)) -> Option<PathBuf> {
        const DIR: &str = "TB_OCR_ALONE";
        if let Some(dir) = std::env::var_os(DIR) {
            return Some(dir.into());
        }
        let dir = folder(name);
        prepare(&dir);
        let test = format!("on_windows::{name}");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&test, "--exact", "--nocapture"])
            .env(DIR, &dir)
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && text.contains("1 passed"), "{name} в своём процессе:\n{text}");
        text.lines().filter_map(|l| l.split_once(SAID)).for_each(|(_, l)| say(l));
        None
    }

    // ---------- что читается ----------

    #[test]
    fn lines_of_a_message_are_read_from_top_to_bottom() {
        let path = file(&folder("message"), "снимок экрана (1).png", &png(&message()));
        assert_eq!(unlike(&english(&path), &MESSAGE), None);
    }

    /// Строки вразбивку, слева и справа: порядок — по высоте, а не по столбцам.
    #[test]
    fn lines_in_two_columns_go_from_top_to_bottom_too() {
        let lines = [(20.0, 16.0, 16.0, MESSAGE[0]), (420.0, 70.0, 16.0, MESSAGE[1]), (20.0, 124.0, 16.0, MESSAGE[2])];
        let path = file(&folder("columns"), "окно.png", &png(&draw(720, 170, &lines)));
        assert_eq!(unlike(&english(&path), &MESSAGE), None);
    }

    /// Что это за картинка, решают её байты: расширение у вложений бывает любым.
    #[test]
    fn kind_is_told_by_the_content_not_by_the_name() {
        let dir = folder("kinds");
        let line = one_line(MESSAGE[0]);
        let second = one_line(MESSAGE[1]);
        let jpeg = from_base64(JPEG);
        let rows = [
            ("снимок.png", png(&line)),
            ("снимок.jpg", jpeg.clone()),
            ("снимок.jpeg", jpeg.clone()),
            ("снимок.jfif", jpeg.clone()),
            ("снимок.bmp", bmp(&line)),
            ("снимок.gif", gif(&[&line])),
            ("png с чужим именем.jpg", png(&line)),
            ("jpg с чужим именем.png", jpeg),
            ("bmp с чужим именем.gif", bmp(&line)),
            ("png с чужим именем.txt", png(&line)),
            ("без расширения", png(&line)),
        ];
        let mut wrong: Vec<String> = rows
            .iter()
            .filter_map(|(name, bytes)| unlike(&english(&file(&dir, name, bytes)), &MESSAGE[..1]).map(|why| format!("{name}: {why}")))
            .collect();
        // из движущейся картинки — первый кадр, и только он
        let moving = english(&file(&dir, "движется.gif", &gif(&[&line, &second])));
        wrong.extend(unlike(&moving, &MESSAGE[..1]).map(|why| format!("первый кадр: {why}")));
        if format!("{moving:?}").to_lowercase().contains("warehouse") {
            wrong.push(format!("прочитан и второй кадр: {moving:?}"));
        }
        all_good("картинка читается, как бы ни называлась", wrong);
    }

    /// Снимок телефона на боку читается так, как его показывают.
    #[test]
    fn photo_lying_on_its_side_is_read_as_it_is_shown() {
        let path = file(&folder("sideways"), "фото.jpg", &from_base64(SIDEWAYS));
        assert_eq!(unlike(&english(&path), &MESSAGE[..1]), None);
    }

    /// WebP читается, если в Windows есть его кодек; нет — это негодный снимок с понятным текстом, а не поломка чтения.
    #[test]
    fn webp_is_read_when_windows_can() {
        let path = file(&folder("webp"), "снимок.webp", &from_base64(WEBP));
        let got = english(&path);
        say(&format!("webp: {got:?}"));
        let wrong = if matches!(got, Ok(Ok(_))) { unlike(&got, &MESSAGE[..1]) } else { not_blamed(&got, &path) };
        assert_eq!(wrong, None);
    }

    #[test]
    fn picture_without_text_is_not_an_error() {
        let dir = folder("blank");
        let mut wrong = Vec::new();
        for (name, bytes) in [("белый.png", png(&draw(400, 300, &[]))), ("чёрный.png", black_png(400, 300, 300))] {
            let got = english(&file(&dir, name, &bytes));
            if got != Ok(Ok(Vec::new())) {
                wrong.push(format!("{name}: {got:?}"));
            }
        }
        all_good("текста нет — пустой ответ", wrong);
    }

    /// Снимок длиннее, чем берёт Windows (у неё 10 000 точек), — уменьшается и читается.
    #[test]
    fn picture_larger_than_windows_takes_is_read() {
        let width = OcrEngine::MaxImageDimension().unwrap() + 200;
        let path = file(&folder("long"), "длинный.png", &png(&draw(width, 90, &[(20.0, 20.0, 30.0, MESSAGE[0])])));
        assert_eq!(unlike(&english(&path), &MESSAGE[..1]), None, "ширина {width}");
    }

    // ---------- снимок негодный ----------

    #[test]
    fn empty_file_is_a_bad_picture() {
        let path = file(&folder("empty"), "пустой.png", b"");
        let got = english(&path);
        assert_eq!(not_blamed(&got, &path), None);
        assert!(matches!(&got, Ok(Err(Failure::Picture(text))) if text.to_lowercase().contains("файл пуст")), "{got:?}");
    }

    #[test]
    fn broken_and_cut_files_are_bad_pictures() {
        let dir = folder("broken");
        let good = png(&message());
        let part = |n: usize| good[..n].to_vec();
        let rows = [
            ("один байт", vec![0]),
            ("слова", "это не картинка".as_bytes().to_vec()),
            ("страница входа", b"<!DOCTYPE html><html><body>Sign in</body></html>".to_vec()),
            ("архив", b"PK\x03\x04\x14\x00\x00\x00\x08\x00".to_vec()),
            ("нули", vec![0; 5000]),
            ("только подпись png", part(8)),
            ("обрезан в заголовке", part(20)),
            ("обрезан сразу за заголовком", part(33)),
        ];
        let wrong = rows.iter().filter_map(|(name, bytes)| {
            let path = file(&dir, &format!("{name}.png"), bytes);
            let got = english(&path);
            say(&format!("{name}: {got:?}"));
            not_blamed(&got, &path).map(|why| format!("{name}: {why}"))
        });
        all_good("битый файл — негодный снимок", wrong.collect());
    }

    /// Недокачанный снимок Windows показывает до места обрыва — и читается то, что показано. Лишнего в прочитанном нет, и «чтение не
    /// работает» — тоже: очередь на нём не встанет.
    #[test]
    fn what_is_left_of_a_cut_picture_is_read() {
        let dir = folder("cut");
        let good = png(&message());
        let mut wrong = Vec::new();
        for (name, n) in [("четверть", good.len() / 4), ("половина", good.len() / 2), ("три четверти", good.len() * 3 / 4)]
        {
            let got = english(&file(&dir, &format!("{name}.png"), &good[..n]));
            say(&format!("осталась {name}: {got:?}"));
            match &got {
                Ok(Ok(lines)) if lines.len() < MESSAGE.len() && lines.iter().zip(MESSAGE).all(|(got, whole)| got == whole) => {}
                Ok(Err(Failure::Picture(_))) => {}
                other => wrong.push(format!("{name}: {other:?}")),
            }
        }
        all_good("обрезанный снимок", wrong);
    }

    /// Граница — сто миллионов точек: ровно столько ещё читается (текста там нет), больше — отказ со словами о размере.
    #[test]
    fn more_than_a_hundred_million_pixels_is_refused() {
        let dir = folder("huge");
        let exactly = english(&file(&dir, "ровно.png", &black_png(20_000, 5000, 5000)));
        let path = file(&dir, "больше.png", &black_png(20_000, 5001, 5001));
        let more = english(&path);
        let mut wrong = Vec::new();
        if exactly != Ok(Ok(Vec::new())) {
            wrong.push(format!("ровно 100 млн: {exactly:?}"));
        }
        wrong.extend(not_blamed(&more, &path));
        if !format!("{more:?}").contains("100 млн") {
            wrong.push(format!("в отказе нет «100 млн»: {more:?}"));
        }
        all_good("предел размера", wrong);
    }

    /// Точек обещано слишком много, а строк в файле всего одна: отказ — о размере, значит, распаковывать и не начинали.
    #[test]
    fn huge_picture_is_refused_before_it_is_decoded() {
        let path = file(&folder("promised"), "обещано много.png", &black_png(20_000, 5001, 1));
        let got = english(&path);
        assert!(matches!(&got, Ok(Err(Failure::Picture(text))) if text.contains("100 млн")), "{got:?}");
    }

    /// Какие бы ни были байты — строки или «снимок негодный»: ни паники, ни «чтение не работает» (из-за него очередь остановилась бы).
    #[test]
    fn no_bytes_break_the_reading() {
        let dir = folder("bytes");
        let picture = message();
        let (png_, bmp_, gif_, jpeg) = (png(&picture), bmp(&picture), gif(&[&picture]), from_base64(JPEG));
        let mut rows: Vec<(String, Vec<u8>)> = vec![
            ("1×1".into(), black_png(1, 1, 1)),
            ("16×16".into(), black_png(16, 16, 16)),
            ("20000×1".into(), black_png(20_000, 1, 1)),
            ("1×20000".into(), black_png(1, 20_000, 20_000)),
            // 65536 × 65536 — ноль, если считать в 32 битах
            ("65536×65536".into(), black_png(65_536, 65_536, 1)),
            ("0×0".into(), black_png(0, 0, 1)),
            ("png без последних 12 байт".into(), png_[..png_.len() - 12].to_vec()),
            ("png с хвостом".into(), [&png_[..], b"tail"].concat()),
        ];
        for (kind, bytes) in [("bmp", &bmp_), ("gif", &gif_), ("jpeg", &jpeg)] {
            rows.extend([2, 6, 20, bytes.len() / 2, bytes.len() - 2].map(|n| (format!("{kind}, первые {n}"), bytes[..n].to_vec())));
        }
        // размеры в заголовке bmp: ноль, минус один, не те
        for (at, value) in [(18, 0), (22, 0), (18, u32::MAX), (22, u32::MAX), (18, 30_000), (22, 30_000)] {
            let mut bytes = bmp_.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            rows.push((format!("bmp, {value} на месте {at}"), bytes));
        }
        // испорченный байт в разных местах png
        for i in 0..16 {
            let mut bytes = png_.clone();
            let at = 8 + (bytes.len() - 8) * i / 16;
            bytes[at] ^= 0x55;
            rows.push((format!("png, байт {at}"), bytes));
        }
        let mut wrong = Vec::new();
        for (name, bytes) in &rows {
            let got = english(&file(&dir, "образец", bytes));
            if !matches!(got, Ok(Ok(_) | Err(Failure::Picture(_)))) {
                wrong.push(format!("{name}: {got:?}"));
            }
        }
        all_good("любые байты", wrong);
    }

    // ---------- само чтение не работает ----------

    #[test]
    fn missing_file_is_not_a_bad_picture() {
        let dir = folder("missing");
        let mut wrong = Vec::new();
        for path in [dir.join("нет такого.png"), dir.join("нет папки").join("снимок.png")] {
            let got = english(&path);
            wrong.extend(not_postponed(&got));
            if !format!("{got:?}").to_lowercase().contains("не найден") {
                wrong.push(format!("в тексте нет «не найден»: {got:?}"));
            }
        }
        // папка вместо файла: с диска не читается
        wrong.extend(not_postponed(&english(&dir)).map(|why| format!("папка: {why}")));
        all_good("файла нет — попробуем в другой раз", wrong);
    }

    /// Файл держит другая программа: снимок ни при чём, отпустит — прочитается.
    #[test]
    fn locked_file_is_read_later() {
        let path = file(&folder("locked"), "занят.png", &png(&message()));
        let held = alone_with(&path).unwrap();
        let got = english(&path);
        assert_eq!(not_postponed(&got), None);
        let Ok(Err(Failure::Reader(text))) = &got else { unreachable!() };
        // имя файла тоже «занят» — потому и без него
        assert!(text.replace("занят.png", "").to_lowercase().contains("занят"), "почему не прочитан: «{text}»");
        drop(held);
        assert_eq!(unlike(&english(&path), &MESSAGE), None, "файл отпустили");
    }

    /// Прочитанный файл отпущен: обновление базы заменяет и удаляет вложения. И хороший, и негодный.
    #[test]
    fn file_is_let_go_after_reading() {
        let dir = folder("let-go");
        let good = file(&dir, "снимок.png", &png(&message()));
        assert_eq!(unlike(&english(&good), &MESSAGE), None);
        let broken = file(&dir, "битый.png", b"\x89PNG\r\n\x1a\n");
        assert_eq!(not_blamed(&english(&broken), &broken), None);
        for path in [good, broken] {
            let free = alone_with(&path);
            assert!(free.is_ok(), "{}: файл ещё открыт: {free:?}", path.display());
        }
    }

    #[test]
    fn language_windows_does_not_know_is_not_a_bad_picture() {
        let path = file(&folder("language"), "снимок.png", &png(&message()));
        let mut wrong = Vec::new();
        for language in ["xx", "", "не язык"] {
            let path = path.clone();
            let got = on_thread(move || read_in(language, &path));
            wrong.extend(not_postponed(&got).map(|why| format!("«{language}»: {why}")));
        }
        all_good("нет такого распознавания", wrong);
    }

    // ---------- русский ----------

    /// Что отвечает сама Windows: есть ли среди установленных русское распознавание.
    fn russian_installed() -> bool {
        let languages = OcrEngine::AvailableRecognizerLanguages().unwrap();
        languages.into_iter().any(|l: Language| l.LanguageTag().unwrap().to_string_lossy().to_lowercase().starts_with("ru"))
    }

    /// Русского нет — человек по тексту должен дойти до нужного места в «Параметрах»; есть — ответ «готово».
    #[test]
    fn ready_says_what_to_install() {
        let answer = on_thread(ready).unwrap();
        say(&format!("ready(): {answer:?}"));
        assert_eq!(answer.is_ok(), russian_installed(), "ответ не тот, что у самой Windows: {answer:?}");
        let Err(text) = answer else { return };
        assert_eq!(unclear(&text, 300), None);
        for step in ["Параметры", "Время и язык", "Русский", "Оптическое распознавание символов"]
        {
            assert!(text.contains(step), "в подсказке нет «{step}»: «{text}»");
        }
    }

    /// `read` — это русский: нет его в Windows — чтение не работает (а снимок ни при чём), есть — читаются русские слова.
    #[test]
    fn read_is_russian() {
        let lines = ["Документ не может быть проведён", "Остаток на складе отрицательный", "Обратитесь к администратору"];
        let picture = draw(400, 130, &[(20.0, 16.0, 14.0, lines[0]), (20.0, 50.0, 14.0, lines[1]), (20.0, 84.0, 14.0, lines[2])]);
        let path = file(&folder("russian"), "снимок.png", &png(&picture));
        let (p1, p2, p3) = (path.clone(), path.clone(), path.clone());
        let got = on_thread(move || read(&p1));
        assert_eq!(got, on_thread(move || read_in("ru", &p2)), "read и read_in(«ru»)");
        assert_eq!(got, on_thread(move || (Reader::default().read)(&p3)), "read и Reader::default()");
        if !russian_installed() {
            assert_eq!(not_postponed(&got), None);
            return;
        }
        let Ok(Ok(read)) = &got else { panic!("русский есть, а не прочитано: {got:?}") };
        let text = read.join(" ").to_lowercase();
        let words: Vec<&str> = lines.iter().flat_map(|l| l.split(' ')).filter(|w| w.chars().count() > 5).collect();
        let found = words.iter().filter(|w| text.contains(&w.to_lowercase())).count();
        assert!(found * 2 >= words.len(), "нашлось {found} слов из {}: {read:?}", words.len());
    }

    // ---------- потоки и память ----------

    /// Первое, что делает процесс, — чтение в обычном потоке: COM никто не готовил, цикла сообщений нет. И второй поток после первого.
    #[test]
    fn reads_from_a_plain_thread() {
        let Some(dir) = alone("reads_from_a_plain_thread", |dir| {
            file(dir, "снимок.png", &png(&message()));
        }) else {
            return;
        };
        for n in 1..=2 {
            assert_eq!(unlike(&english(&dir.join("снимок.png")), &MESSAGE), None, "поток {n}");
        }
    }

    const APART: [&str; 4] =
        ["Document cannot be posted", "Warehouse balance is negative", "Printer does not respond", "Password has expired today"];

    /// Четыре потока разом, с первого же чтения в процессе: каждый получает слова своего снимка.
    #[test]
    fn reads_from_several_threads_at_once() {
        let Some(dir) = alone("reads_from_several_threads_at_once", |dir| {
            for (i, text) in APART.iter().enumerate() {
                file(dir, &format!("{i}.png"), &png(&one_line(text)));
            }
        }) else {
            return;
        };
        let start = Arc::new(Barrier::new(APART.len()));
        let (send, answers) = mpsc::channel();
        for i in 0..APART.len() {
            let (start, send, path) = (start.clone(), send.clone(), dir.join(format!("{i}.png")));
            std::thread::spawn(move || {
                start.wait();
                for _ in 0..5 {
                    let _ = send.send((i, read_in("en-US", &path)));
                }
            });
        }
        drop(send);
        let mut wrong = Vec::new();
        for n in 0..APART.len() * 5 {
            let (i, got) = match answers.recv_timeout(Duration::from_secs(120)) {
                Ok(answer) => answer,
                Err(e) => panic!("ответов {n} из {}, дальше поток упал или завис: {e}; до того: {wrong:?}", APART.len() * 5),
            };
            let got = Ok(got);
            wrong.extend(unlike(&got, &APART[i..=i]).map(|why| format!("поток {i}: {why}")));
            let text = format!("{got:?}").to_lowercase();
            let others = APART.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, l)| l.split(' ').next().unwrap().to_lowercase());
            wrong.extend(others.filter(|w| text.contains(w)).map(|w| format!("поток {i}: чужое слово «{w}»")));
        }
        all_good("каждому потоку — свой снимок", wrong);
    }

    /// Сто снимков подряд: память не растёт. Снимок 400×300 увеличивается до 1200×900 — это 4 МБ, забытые сто раз — 400. Первые
    /// десять не в счёт: Windows загружает распознавание.
    #[test]
    fn hundred_readings_do_not_eat_memory() {
        let Some(dir) = alone("hundred_readings_do_not_eat_memory", |dir| {
            let lines = [(20.0, 30.0, 14.0, MESSAGE[0]), (20.0, 120.0, 14.0, MESSAGE[1]), (20.0, 210.0, 14.0, MESSAGE[2])];
            file(dir, "снимок.png", &png(&draw(400, 300, &lines)));
        }) else {
            return;
        };
        let path = dir.join("снимок.png");
        let private = || ticketboard::metrics::memory().unwrap().private;
        for _ in 0..10 {
            assert_eq!(unlike(&english(&path), &MESSAGE), None);
        }
        let before = private();
        for n in 1..=100 {
            assert_eq!(unlike(&english(&path), &MESSAGE), None, "чтение {n}");
        }
        let grown = private().saturating_sub(before);
        let (was, more) = (ticketboard::metrics::megabytes(before), ticketboard::metrics::megabytes(grown));
        say(&format!("память: было {was}, за сто снимков прибавилось {more}"));
        assert!(grown < 40_000_000, "было {was}, за сто снимков прибавилось {more}");
    }
}
