//! Скриншот, файл, письмо — заметкой (1.15.0, карточка С2): правила без окна. Что взять из буфера, когда в нём несколько видов сразу; `CF_DIB` —
//! файлом BMP; как файл заметки назван человеку; месяц заявки в базе; файлы одного броска из Проводника — вместе; у окна один фильтр событий winit. Настоящий
//! буфер обмена и PNG из Windows — `native`, только на Windows. Само окно — `paste_app.rs`, как выглядит — `paste_look.rs`.

mod common;

use common::index_kit::{self, Tmp};
use std::path::{Path, PathBuf};
use ticketboard::app::attach_note::{Drag, shown_name};
use ticketboard::clipboard::{Kind, bmp_of_dib, first, is_png};
use ticketboard::export::notes::month_of;
use ticketboard::intraservice::Found;

#[track_caller]
fn none_of(wrong: Vec<String>) {
    let shown = &wrong[..wrong.len().min(12)];
    assert!(wrong.is_empty(), "неверно {}:\n  {}", wrong.len(), shown.join("\n  "));
}

// ---------- что взять из буфера ----------

/// Файлы, потом слова, потом картинка: Excel кладёт слова вместе с картинкой, а Проводник — файлы вместе с их именами.
#[test]
fn files_go_before_text_and_text_before_a_picture() {
    use Kind::{Dib, Files, Png, Text};
    let rows: [(&[Kind], Option<Kind>); 12] = [
        (&[], None),
        (&[Files], Some(Files)),
        (&[Text], Some(Text)),
        (&[Png], Some(Png)),
        (&[Dib], Some(Dib)),
        (&[Text, Files], Some(Files)),
        (&[Png, Dib, Files], Some(Files)),
        (&[Dib, Text], Some(Text)),
        (&[Png, Text], Some(Text)),
        (&[Dib, Png], Some(Png)),
        (&[Dib, Png, Text], Some(Text)),
        (&[Dib, Png, Text, Files], Some(Files)),
    ];
    let mut wrong = Vec::new();
    for (offered, want) in rows {
        let turned: Vec<Kind> = offered.iter().rev().copied().collect();
        for offered in [offered, turned.as_slice()] {
            let got = first(offered);
            if got != want {
                wrong.push(format!("{offered:?}: взято {got:?}, а надо {want:?}"));
            }
        }
    }
    none_of(wrong);
}

/// Под именем «PNG» программы кладут и не PNG: такое в базу не пойдёт, картинку возьмут из `CF_DIB`.
#[test]
fn a_png_is_known_by_its_signature() {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let whole = [&SIGNATURE[..], b"\0\0\0\rIHDR"].concat();
    assert!(is_png(&whole), "подпись на месте");
    let mut wrong = Vec::new();
    for cut in 0..SIGNATURE.len() {
        if is_png(&SIGNATURE[..cut]) {
            wrong.push(format!("первые {cut} байт — ещё не подпись"));
        }
        let mut broken = whole.clone();
        broken[cut] ^= 1;
        if is_png(&broken) {
            wrong.push(format!("испорчен байт {cut}"));
        }
    }
    for other in [&b"\xff\xd8\xff\xe0 jpeg"[..], b"BM...........", b"PNG, but text", &[&[0u8][..], &whole].concat()] {
        if is_png(other) {
            wrong.push(format!("{other:?} — не PNG"));
        }
    }
    none_of(wrong);
}

// ---------- CF_DIB ----------

/// Картинка, как её кладут в буфер: заголовок, маски, палитра, точки.
#[derive(Clone)]
struct Dib {
    header: Vec<u8>,
    /// Маски и палитра между заголовком и точками.
    between: Vec<u8>,
    pixels: Vec<u8>,
}

const RGB: u32 = 0;
const BITFIELDS: u32 = 3;

/// Длина строки: до четырёх байт.
fn stride(width: usize, bits: usize) -> usize {
    (width * bits).div_ceil(32) * 4
}

/// `bytes` разных байтов, ни одного нуля: точки не спутать с тем, что перед ними.
fn marked(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|i| (i % 250) as u8 + 1).collect()
}

/// `size` — 40, 108 или 124; маски `BITFIELDS` у первого — за заголовком, у остальных — внутри. `used` — сколько цветов названо, `colors` —
/// сколько их лежит.
fn dib(size: usize, width: i32, height: i32, bits: u16, compression: u32, used: u32, colors: usize) -> Dib {
    let mut header = vec![0u8; size];
    header[..4].copy_from_slice(&(size as u32).to_le_bytes());
    header[4..8].copy_from_slice(&width.to_le_bytes());
    header[8..12].copy_from_slice(&height.to_le_bytes());
    header[12..14].copy_from_slice(&1u16.to_le_bytes());
    header[14..16].copy_from_slice(&bits.to_le_bytes());
    header[16..20].copy_from_slice(&compression.to_le_bytes());
    header[32..36].copy_from_slice(&used.to_le_bytes());
    let masks: Vec<u8> = match bits {
        16 => [0xf800u32, 0x07e0, 0x001f],
        _ => [0x00ff_0000, 0x0000_ff00, 0x0000_00ff],
    }
    .iter()
    .flat_map(|m| m.to_le_bytes())
    .collect();
    let mut between = Vec::new();
    if compression == BITFIELDS {
        if size == 40 {
            between.extend(&masks);
        } else {
            header[40..52].copy_from_slice(&masks);
        }
    }
    between.extend(vec![0u8; colors * 4]);
    let pixels = marked(stride(width as usize, bits.into()) * height.unsigned_abs() as usize);
    Dib { header, between, pixels }
}

/// Заголовок в 12 байт: размеры — по два байта, цвет палитры — три.
fn core(width: u16, height: u16, bits: u16, colors: usize) -> Dib {
    let header = [&12u32.to_le_bytes()[..], &width.to_le_bytes(), &height.to_le_bytes(), &1u16.to_le_bytes(), &bits.to_le_bytes()].concat();
    Dib { header, between: vec![0; colors * 3], pixels: marked(stride(width.into(), bits.into()) * usize::from(height)) }
}

impl Dib {
    fn bytes(&self) -> Vec<u8> {
        [&self.header[..], &self.between, &self.pixels].concat()
    }

    fn with(mut self, at: usize, value: u32) -> Dib {
        self.header[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self
    }
}

fn whole() -> Vec<(&'static str, Dib)> {
    let sized = dib(40, 2, 2, 24, RGB, 0, 0);
    let length = sized.pixels.len() as u32;
    vec![
        ("24 бита", dib(40, 2, 2, 24, RGB, 0, 0)),
        ("24 бита, строка дополнена до четырёх байт", dib(40, 3, 5, 24, RGB, 0, 0)),
        ("24 бита, длина точек названа", sized.with(20, length)),
        ("24 бита и советуемая палитра", dib(40, 2, 2, 24, RGB, 2, 2)),
        ("32 бита", dib(40, 3, 2, 32, RGB, 0, 0)),
        ("32 бита сверху вниз", dib(40, 3, -2, 32, RGB, 0, 0)),
        ("32 бита, маски за заголовком", dib(40, 3, 2, 32, BITFIELDS, 0, 0)),
        ("16 бит", dib(40, 3, 2, 16, RGB, 0, 0)),
        ("16 бит, маски за заголовком", dib(40, 3, 2, 16, BITFIELDS, 0, 0)),
        ("8 бит, вся палитра", dib(40, 3, 2, 8, RGB, 0, 256)),
        ("8 бит, три цвета", dib(40, 3, 2, 8, RGB, 3, 3)),
        ("4 бита", dib(40, 5, 3, 4, RGB, 0, 16)),
        ("1 бит", dib(40, 33, 2, 1, RGB, 0, 2)),
        ("заголовок 12, 24 бита", core(3, 2, 24, 0)),
        ("заголовок 12, 8 бит", core(3, 2, 8, 256)),
        ("заголовок 12, 1 бит", core(33, 2, 1, 2)),
        ("заголовок 108, 24 бита", dib(108, 3, 2, 24, RGB, 0, 0)),
        ("заголовок 108, маски внутри", dib(108, 3, 2, 32, BITFIELDS, 0, 0)),
        ("заголовок 124, 32 бита", dib(124, 3, 2, 32, RGB, 0, 0)),
        ("заголовок 124, маски внутри", dib(124, 3, 2, 32, BITFIELDS, 0, 0)),
        ("заголовок 124, 8 бит", dib(124, 3, 2, 8, RGB, 0, 256)),
    ]
}

fn four(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// Файл BMP — четырнадцать байт перед той же картинкой: «BM», длина, где начинаются точки. Ошибка в последнем сдвинула бы цвета.
#[test]
fn a_picture_from_the_clipboard_gets_the_head_of_a_bmp_file() {
    let mut wrong = Vec::new();
    for (what, dib) in whole() {
        // буфер Windows бывает длиннее картинки: память отдаётся кусками
        for tail in [0, 13] {
            let given = [dib.bytes(), vec![0; tail]].concat();
            let Some(bmp) = bmp_of_dib(&given) else {
                wrong.push(format!("{what}, лишних байт {tail}: не принята"));
                continue;
            };
            let start = 14 + dib.header.len() + dib.between.len();
            if !bmp.starts_with(b"BM") || bmp.len() < start + dib.pixels.len() {
                wrong.push(format!("{what}: не BMP или короче картинки: {} байт", bmp.len()));
                continue;
            }
            if (four(&bmp, 2), four(&bmp, 6), four(&bmp, 10)) != (bmp.len(), 0, start) {
                let got = (four(&bmp, 2), four(&bmp, 6), four(&bmp, 10));
                wrong.push(format!("{what}: длина, пустое поле и начало точек — {got:?}, а надо {:?}", (bmp.len(), 0, start)));
            }
            if bmp[14..start + dib.pixels.len()] != dib.bytes() {
                wrong.push(format!("{what}: за заголовком файла не та же картинка"));
            }
        }
    }
    none_of(wrong);
}

/// Заголовок обещает больше, чем есть, или бессмыслицу: не картинка, а не чтение чужой памяти и не паника.
#[test]
fn a_picture_that_lies_about_its_size_is_refused() {
    let mut wrong = Vec::new();
    for (what, dib) in whole() {
        let bytes = dib.bytes();
        if bmp_of_dib(&bytes).is_none() {
            wrong.push(format!("проверка сама: целая картинка принята — {what}"));
        }
        // все обрывы: и посреди заголовка, и посреди палитры, и без последнего байта точек
        let cuts: Vec<usize> = (0..bytes.len()).filter(|&cut| bmp_of_dib(&bytes[..cut]).is_some()).collect();
        if !cuts.is_empty() {
            wrong.push(format!("{what}: из {} байт принята и картинка длиной {cuts:?}", bytes.len()));
        }
    }
    let good = || dib(40, 3, 2, 32, RGB, 0, 0);
    let big = |n: i32| n as u32;
    let lies = [
        ("заголовок в 0 байт", good().with(0, 0)),
        ("заголовок в 13 байт", good().with(0, 13)),
        ("заголовок в 39 байт", good().with(0, 39)),
        ("заголовок в 41 байт", good().with(0, 41)),
        ("заголовок в 1000 байт", good().with(0, 1000)),
        ("заголовок в 4 ГБ", good().with(0, u32::MAX)),
        ("ширина 0", good().with(4, 0)),
        ("ширина −3", good().with(4, big(-3))),
        ("ширина больше некуда", good().with(4, big(i32::MAX))),
        ("ширина меньше некуда", good().with(4, big(i32::MIN))),
        ("высота 0", good().with(8, 0)),
        ("высота на строку больше", good().with(8, 3)),
        ("высота сверху вниз на строку больше", good().with(8, big(-3))),
        ("высота больше некуда", good().with(8, big(i32::MAX))),
        ("высота меньше некуда", good().with(8, big(i32::MIN))),
        ("бит на точку 0", good().with(12, 1)),
        ("бит на точку 3", good().with(12, 1 | 3 << 16)),
        ("бит на точку 65535", good().with(12, 1 | 0xffff << 16)),
        ("цветов 4 миллиарда", good().with(32, u32::MAX)),
        ("цветов миллиард: в 32 битах их длина — ноль", good().with(32, 0x4000_0000)),
        ("цветов на один больше", dib(40, 3, 2, 8, RGB, 4, 3)),
        ("маски обещаны, а их нет", good().with(16, BITFIELDS)),
    ];
    wrong.extend(lies.iter().filter(|(_, dib)| bmp_of_dib(&dib.bytes()).is_some()).map(|(what, _)| format!("принята: {what}")));
    // всё больше некуда сразу: произведение не влезает ни в какое число
    let all = dib(40, 1, 1, 32, RGB, 0, 0).with(4, big(i32::MAX)).with(8, big(i32::MIN)).with(12, 0xffff_ffff).with(32, u32::MAX);
    if bmp_of_dib(&all.bytes()).is_some() {
        wrong.push("принята: всё больше некуда".into());
    }
    none_of(wrong);
}

// ---------- имя файла заметки ----------

const STAMP: &str = "заметка 2026-12-29 14-05-12";

#[test]
fn a_pasted_picture_is_called_by_its_time_and_a_file_by_its_own_name() {
    let rlo = char::from_u32(0x202E).unwrap(); // в тексте проверки его не видно
    let rows = [
        (format!("{STAMP}.png"), "скриншот 14:05"),
        ("заметка 2026-12-29 00-00-59.png".into(), "скриншот 00:00"),
        // второй в ту же секунду
        (format!("{STAMP} (2).png"), "скриншот 14:05"),
        (format!("{STAMP} — письмо.msg"), "письмо.msg"),
        // картинка файлом — своё имя, а не «скриншот»
        (format!("{STAMP} — снимок.png"), "снимок.png"),
        (format!("{STAMP} — Акт — копия (2).pdf"), "Акт — копия (2).pdf"),
        (format!("{STAMP} — договор"), "договор"),
        // свой снимок, взятый из базы и приложенный файлом
        (format!("{STAMP} — заметка 2026-12-01 10-00-00.png"), "заметка 2026-12-01 10-00-00.png"),
        // имена, каких программа не давала: `tickets.json` правят и руками
        ("98765 — снимок.png".into(), "98765 — снимок.png"),
        ("заметка.png".into(), "заметка.png"),
        ("заметка о принтере.png".into(), "заметка о принтере.png"),
        ("заметка 2026-12-29 14-05.png".into(), "заметка 2026-12-29 14-05.png"),
        ("заметка 2026-12-29 14-05-123.png".into(), "заметка 2026-12-29 14-05-123.png"),
        ("моя заметка 2026-12-29 14-05-12.png".into(), "моя заметка 2026-12-29 14-05-12.png"),
        // как во «Вложениях»: программа не выдаёт себя за документ
        (format!("{STAMP} — счёт{rlo}fdp.exe"), "счётfdp.exe"),
    ];
    let wrong = rows.iter().filter_map(|(name, want)| {
        let got = shown_name(name);
        (got != *want).then(|| format!("{name:?}: «{got}» вместо «{want}»"))
    });
    none_of(wrong.collect());
}

/// От имени файла после чистки ничего не осталось: строка не пустая, и скриншотом он не назван.
#[test]
fn a_file_that_lost_its_name_is_still_called_somehow() {
    let named = [STAMP.to_string(), format!("{STAMP} (2)"), format!("{STAMP}.pdf")].map(|name| (shown_name(&name), name));
    let wrong = named.iter().filter(|(got, _)| got.trim().is_empty() || got.contains("скриншот"));
    none_of(wrong.map(|(got, name)| format!("{name:?}: «{got}»")).collect());
}

// ---------- бросок из Проводника ----------

fn paths(names: &[&str]) -> Vec<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn files_over_the_window_are_counted_until_they_leave_or_are_dropped() {
    let mut drag = Drag::default();
    assert_eq!(drag.over(), 0, "никто ничего не тащит");
    let counts: Vec<usize> = ["a.txt", "b.txt", "c.txt"]
        .iter()
        .map(|name| {
            drag.hover(Path::new(name));
            drag.over()
        })
        .collect();
    assert_eq!(counts, [1, 2, 3], "winit говорит о каждом файле отдельно");
    drag.leave();
    assert_eq!((drag.over(), drag.take()), (0, Vec::new()), "унесли — и класть нечего");
    drag.hover(Path::new("d.txt"));
    assert_eq!(drag.over(), 1, "новый заход считается заново");
}

#[test]
fn files_of_one_drop_are_taken_together_and_once() {
    let mut drag = Drag::default();
    for name in ["б.txt", "а.txt"] {
        drag.hover(Path::new(name));
    }
    drag.drop("б.txt".into());
    assert_eq!(drag.over(), 0, "отпустили — над окном ничего: «унесли» после броска winit не говорит");
    drag.drop("а.txt".into());
    drag.leave();
    assert_eq!(drag.take(), paths(&["б.txt", "а.txt"]), "оба, в том порядке, как пришли");
    assert_eq!(drag.take(), Vec::<PathBuf>::new(), "второй раз — ничего");
}

/// Второй бросок начался, пока первый ещё не разобран: ни один файл не пропал и не посчитан дважды.
#[test]
fn a_new_drag_does_not_lose_what_was_dropped_before_it() {
    let mut drag = Drag::default();
    drag.drop("первый.txt".into());
    drag.hover(Path::new("второй.txt"));
    assert_eq!(drag.over(), 1, "над окном — только новый");
    assert_eq!(drag.take(), paths(&["первый.txt"]));
    assert_eq!(drag.over(), 1, "взяли первый — второй всё ещё над окном");
    drag.drop("второй.txt".into());
    assert_eq!(drag.take(), paths(&["второй.txt"]));
}

// ---------- месяц заявки ----------

/// Файл заявки 902, каким его пишет выгрузка.
fn ticket(created: Option<&str>) -> String {
    let found = Found { created: created.map(index_kit::date), ..index_kit::ticket(902, "Сканер", "Не сканирует") };
    index_kit::file_of(&found, &[], "https://hd.example/Task/View/902")
}

/// Куда ведут ссылки «Моих заметок» (`put_into`): по дате создания из файла заявки, где бы он ни лежал. Чужой файл с этим номером — не она.
#[test]
fn the_month_of_a_ticket_is_the_one_it_was_created_in() {
    let july = ticket(Some("2026-07-03T10:00:00+03:00"));
    let windows = july.replace('\n', "\r\n"); // так файл мог вернуть git
    let border = ticket(Some("2026-07-01T00:30:00+03:00")); // по Гринвичу — ещё июнь
    let undated = ticket(None);
    /// Что это, файлы базы и ответ.
    type Row<'a> = (&'a str, &'a [(&'a str, &'a str)], Option<&'a str>);
    let rows: [Row; 12] = [
        ("в папке своего месяца", &[("tickets/2026-07/902 — Сканер.md", &july)], Some("2026-07")),
        ("имя без названия", &[("tickets/2026-07/902.md", &july)], Some("2026-07")),
        ("в папке другого месяца", &[("tickets/2026-05/902 — Сканер.md", &july)], Some("2026-07")),
        ("прямо в tickets", &[("tickets/902 — Сканер.md", &july)], Some("2026-07")),
        ("строки кончаются «\\r\\n»", &[("tickets/2026-07/902 — Сканер.md", &windows)], Some("2026-07")),
        ("первая ночь месяца", &[("tickets/2026-07/902 — Сканер.md", &border)], Some("2026-07")),
        ("без даты создания", &[("tickets/без даты/902 — Сканер.md", &undated)], Some("без даты")),
        (
            "рядом — файл человека",
            &[("tickets/2026-05/902 — мысли.md", "Мысли"), ("tickets/2026-07/902 — Сканер.md", &july)],
            Some("2026-07"),
        ),
        ("только файл человека", &[("tickets/2026-05/902 — мысли.md", "Мысли")], None),
        ("номер длиннее", &[("tickets/2026-07/9020 — Сканер.md", &july), ("tickets/2026-07/1902 — Сканер.md", &july)], None),
        ("файла нет, а вложения есть", &[("files/2026-07/902/98765 — снимок.png", "x")], None),
        ("пустая база", &[], None),
    ];
    let mut wrong = Vec::new();
    for (what, files, want) in rows {
        let base = Tmp::new();
        files.iter().for_each(|(name, text)| drop(base.put(name, text.as_bytes())));
        let got = month_of(&base.0, 902);
        if got.as_deref() != want {
            wrong.push(format!("{what}: {got:?} вместо {want:?}"));
        }
    }
    let gone = Tmp::new().path("нет такой папки");
    if let Some(got) = month_of(&gone, 902) {
        wrong.push(format!("базы нет: {got}"));
    }
    none_of(wrong);
}

// ---------- фильтр событий окна ----------

/// Код без строк-пояснений, файл за файлом.
fn sources(folder: &Path) -> Vec<String> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.extend(sources(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            all.push(text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n"));
        }
    }
    all
}

/// Фильтр winit у окна один — второй заменил бы первый: либо файлы не слышны, либо после панели задач снова пустое окно (1.0.2). В окне без экрана
/// фильтра нет вовсе, поэтому проверяется код: ставит его одно место, `repaint::redraw_after_restore`, а файлы, как и `Resized`, слышит
/// `repaint::on_event` — тот самый, которому события отдаёт `paste_app.rs`. На заготовке проходит: сторож, а не требование.
#[test]
fn every_window_has_one_filter() {
    let code = sources(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))).join("\n");
    let count = |what: &str| code.matches(what).count();
    assert_eq!(count("on_winit_window_event("), 1, "фильтр ставит одно место — `redraw_after_restore`");
    assert_eq!(count("redraw_after_restore(&window"), 1, "у окна доски он есть, и один");
}

// ---------- Windows ----------

/// Настоящий буфер обмена: идёт только на Windows (`rust.yml`). Буфер — один на весь компьютер, и его в любой миг держит или меняет кто-то ещё:
/// каждый раз — положить, прочесть и поверить, только если между ними его никто не трогал (`sequence`).
#[cfg(windows)]
mod native {
    use super::{BITFIELDS, RGB, core, dib};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use ticketboard::clipboard::{Pasted, pasted, sequence};
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::core::w;

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;

    /// Проверки одного процесса идут потоками, а буфер один.
    static ONE: Mutex<()> = Mutex::new(());

    fn png() -> u32 {
        // SAFETY: строка живёт всю программу
        unsafe { RegisterClipboardFormatW(w!("PNG")) }
    }

    /// Положить всё сразу; false — буфер занят.
    fn put(formats: &[(u32, Vec<u8>)]) -> bool {
        // SAFETY: память выделена под все байты и заполнена до разблокировки; отдана буферу — ею владеет он, нет — освобождена здесь
        unsafe {
            if OpenClipboard(None).is_err() {
                return false;
            }
            let mut done = EmptyClipboard().is_ok();
            for (format, bytes) in formats {
                let Ok(global) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
                    done = false;
                    break;
                };
                let to = GlobalLock(global) as *mut u8;
                if !to.is_null() {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
                    let _ = GlobalUnlock(global);
                }
                if to.is_null() || SetClipboardData(*format, Some(HANDLE(global.0))).is_err() {
                    let _ = GlobalFree(Some(global));
                    done = false;
                }
            }
            let _ = CloseClipboard();
            done
        }
    }

    /// Прочесть, как программа, — на потоке окна, а он — STA: без этого Windows файлов на окно не бросит. Ждать картинку там нельзя вечно.
    fn pasted_by_a_window() -> Pasted {
        let (tell, told) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // SAFETY: указателей не передаём; поток свой и на этом кончается
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let _ = tell.send(pasted());
        });
        told.recv_timeout(Duration::from_secs(60)).expect("буфер читается дольше минуты: окно застыло бы")
    }

    /// Что программа прочла из буфера, где лежит ровно это.
    #[track_caller]
    fn read_back(formats: &[(u32, Vec<u8>)]) -> Pasted {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            if put(formats) {
                let before = sequence();
                let got = pasted_by_a_window();
                if got != Pasted::Busy && sequence() == before {
                    put(&[]); // буфер — общий с человеком и с другими проверками
                    return got;
                }
            }
            assert!(Instant::now() < until, "буфер обмена 30 секунд держит другая программа — проверка не состоялась");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn words(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    /// `DROPFILES`: где имена, точка, «не в рамке», «имена в UTF-16»; за ним имена, каждое с нулём, и ещё ноль.
    fn hdrop(files: &[PathBuf]) -> Vec<u8> {
        let mut bytes: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
        for file in files {
            bytes.extend(words(&file.to_string_lossy()));
        }
        bytes.extend([0, 0]);
        bytes
    }

    /// Точки картинки 3×2, как их видит человек, строками сверху; `reserved` — четвёртый байт точки.
    const SEEN: [[[u8; 3]; 3]; 2] = [[[255, 0, 0], [0, 255, 0], [0, 0, 255]], [[10, 20, 30], [200, 100, 50], [255, 255, 255]]];

    fn picture(size: usize, bits: u16, compression: u32, top_down: bool, reserved: u8) -> Vec<u8> {
        let mut made = if size == 12 { core(3, 2, bits, 0) } else { dib(size, 3, if top_down { -2 } else { 2 }, bits, compression, 0, 0) };
        let mut rows: Vec<Vec<u8>> = SEEN
            .iter()
            .map(|row| {
                let mut line: Vec<u8> = row.iter().flat_map(|&[r, g, b]| [b, g, r, reserved][..usize::from(bits / 8)].to_vec()).collect();
                line.resize(line.len().next_multiple_of(4), 0);
                line
            })
            .collect();
        if !top_down {
            rows.reverse();
        }
        made.pixels = rows.concat();
        made.bytes()
    }

    /// Точки PNG строками сверху; непрозрачность — у всех полная.
    fn seen(png: &[u8]) -> Result<Vec<Vec<[u8; 3]>>, String> {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
        if let Some(clear) = image.pixels().find(|p| p.0[3] != 255) {
            return Err(format!("на снимке есть прозрачное: {clear:?}"));
        }
        Ok(image.rows().map(|row| row.map(|p| [p.0[0], p.0[1], p.0[2]]).collect()).collect())
    }

    #[test]
    fn a_picture_put_into_the_clipboard_is_read_back_as_a_png() {
        let want: Vec<Vec<[u8; 3]>> = SEEN.iter().map(|row| row.to_vec()).collect();
        let rows = [
            ("24 бита", picture(40, 24, RGB, false, 0)),
            ("24 бита, заголовок 12", picture(12, 24, RGB, false, 0)),
            // PrintScreen: четвёртый байт — ноль, а не «прозрачно»
            ("32 бита", picture(40, 32, RGB, false, 0)),
            ("32 бита сверху вниз", picture(40, 32, RGB, true, 0)),
            ("32 бита, маски за заголовком", picture(40, 32, BITFIELDS, false, 0)),
            ("32 бита, заголовок 124", picture(124, 32, BITFIELDS, false, 0)),
        ];
        let mut wrong = Vec::new();
        for (what, bytes) in rows {
            match read_back(&[(CF_DIB, bytes)]) {
                Pasted::Picture(png) => match seen(&png) {
                    Ok(got) if got == want => {}
                    got => wrong.push(format!("{what}: {got:?}")),
                },
                other => wrong.push(format!("{what}: прочитано {other:?}")),
            }
        }
        super::none_of(wrong);
    }

    #[test]
    fn a_ready_png_is_taken_as_it_is_and_a_false_one_is_not() {
        let mut ready = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([1, 2, 3, 128])).write_to(&mut ready, image::ImageFormat::Png).unwrap();
        let ready = ready.into_inner();
        let dib = picture(40, 24, RGB, false, 0);
        // память Windows отдаёт кусками: за PNG бывают лишние байты
        let got = read_back(&[(png(), ready.clone()), (CF_DIB, dib.clone())]);
        assert!(matches!(&got, Pasted::Picture(bytes) if bytes.starts_with(&ready)), "готовый PNG — как есть, с прозрачностью: {got:?}");
        let got = read_back(&[(png(), b"not a picture at all".to_vec()), (CF_DIB, dib)]);
        let Pasted::Picture(bytes) = &got else { panic!("«PNG» не PNG — картинка из CF_DIB, а не {got:?}") };
        assert_eq!(seen(bytes).map(|rows| rows[0][0]), Ok(SEEN[0][0]), "картинка — из CF_DIB");
        assert_eq!(
            read_back(&[(png(), b"not a picture at all".to_vec())]),
            Pasted::Unread,
            "другой картинки нет — сказать, что эту не прочесть"
        );
    }

    #[test]
    fn files_and_text_go_before_a_picture() {
        let files = vec![PathBuf::from(r"C:\Почта\письмо от Анны.msg"), PathBuf::from(r"C:\Почта\a.xlsx")];
        let dib = picture(40, 24, RGB, false, 0);
        let all = [(CF_DIB, dib.clone()), (CF_UNICODETEXT, words("слова")), (CF_HDROP, hdrop(&files))];
        assert_eq!(read_back(&all), Pasted::Files(files), "файлы — первыми, по порядку, с русскими именами");
        assert_eq!(read_back(&all[..2]), Pasted::Text, "Excel кладёт слова вместе с картинкой");
        assert_eq!(read_back(&[]), Pasted::Nothing, "пустой буфер");
        // память буфера бывает длиннее положенного — оборвано с запасом
        assert_eq!(read_back(&[(CF_DIB, dib[..44].to_vec())]), Pasted::Unread, "оборванная картинка — не картинка, и об этом сказано");
    }
}
