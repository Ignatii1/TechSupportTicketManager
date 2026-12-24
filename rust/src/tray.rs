//! Меню трея и тексты уведомлений у значка — как `SetupTray` и `ShowTrayNotification` у C# (`App.xaml.cs`). Чистые части:
//! какие пункты, в каком порядке, какие серые; само меню рисует `Tray` из `ui/board.slint`, `main.rs` его наполняет.

use crate::board::{Columns, Status};
use crate::export::files;

/// Что делает пункт меню.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Capture,
    Import,
    Refresh,
    Search,
    /// Окно «База знаний».
    Centre,
    DataFolder,
    Autostart,
    Settings,
    Quit,
}

/// Строка меню: `action: None` — разделитель; `checked` — только у «Запускать вместе с Windows».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayItem {
    pub action: Option<TrayAction>,
    pub text: String,
    pub enabled: bool,
    pub checked: Option<bool>,
}

fn item(action: TrayAction, text: &str, enabled: bool) -> TrayItem {
    TrayItem { action: Some(action), text: text.to_string(), enabled, checked: None }
}

fn separator() -> TrayItem {
    TrayItem { action: None, text: String::new(), enabled: true, checked: None }
}

/// Меню как у C#: импорт и «Обновить статусы» серые, пока идёт своё; `autostart` — запись в реестре есть. Интрасервис выключен —
/// без пунктов, которым он нужен.
pub fn menu(hotkey: &str, intraservice: bool, importing: bool, refreshing: bool, autostart: bool) -> Vec<TrayItem> {
    let mut items = vec![
        item(TrayAction::Open, "Открыть", true),
        item(TrayAction::Capture, &format!("Быстрое добавление\t{hotkey}"), true),
        item(TrayAction::Import, "Импорт моих заявок", !importing),
        item(TrayAction::Refresh, "Обновить статусы\tF5", !refreshing),
        item(TrayAction::Search, "Поиск заявок и выгрузка…", true),
        item(TrayAction::Centre, "База знаний…", true),
        separator(),
        TrayItem { checked: Some(autostart), ..item(TrayAction::Autostart, "Запускать вместе с Windows", true) },
        item(TrayAction::DataFolder, "Открыть папку с данными", true),
        item(TrayAction::Settings, "Настройки…", true),
        separator(),
        item(TrayAction::Quit, "Выход", true),
    ];
    if !intraservice {
        items.retain(|i| !matches!(i.action, Some(TrayAction::Import | TrayAction::Refresh | TrayAction::Search)));
    }
    items
}

/// Настройки не прочитались — уведомление с текстом проблемы; всё хорошо — его нет.
pub fn settings_problem_note(problem: &str) -> Option<(String, String)> {
    (!problem.is_empty()).then(|| ("Настройки не прочитаны".to_string(), problem.to_string()))
}

/// Глобальная клавиша не встала: ошибка и совет второй строкой.
pub fn hotkey_failure_note(error: &str) -> (String, String) {
    ("Хоткей не работает".to_string(), format!("{error}\nПоменяй хоткей в настройках"))
}

/// По http пароль уходит открытым текстом: предупреждение, только когда клиент есть (`IsHttp` у C#: пробелы и регистр не важны).
pub fn http_note(has_client: bool, base_url: &str) -> Option<(String, String)> {
    (has_client && base_url.trim().to_lowercase().starts_with("http://"))
        .then(|| ("Интрасервис по http".to_string(), "Пароль передаётся открытым текстом. Лучше адрес https://".to_string()))
}

/// Что нарисовано на значке: число во «Входящих» (всех карточек) и перегружена ли «В работе» (всех карточек).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Badge {
    pub inbox: usize,
    pub overloaded: bool,
}

/// Подсказка значка — как у C# (`UpdateTrayIcon`): сколько во «Входящих», перегруз, итог автовыгрузки; не длиннее 127 единиц
/// UTF-16, иначе первые 126 и «…».
pub fn tip(badge: Badge, export: &str, columns: &Columns) -> String {
    let mut tip = if badge.inbox > 0 {
        format!("Заявки — входящих: {}", badge.inbox)
    } else {
        "Заявки — входящих нет".to_string()
    };
    if badge.overloaded {
        tip.push_str(&format!("\n«{}» больше лимита", columns.title(Status::InProgress)));
    }
    if !export.is_empty() {
        tip.push('\n');
        tip.push_str(export);
    }
    if files::u16len(&tip) <= 127 {
        return tip;
    }
    // знак, что не влезает в 126 единиц целиком, не режем пополам
    format!("{}…", files::cut(&tip, 126))
}

// Кадры значка C# (`TicketBoard/Assets/tray-{dark,light}.ico`: PNG-кадры 16 и 32 px) как сырые RGBA8 с прямой альфой:
//   python3 -c "import io,struct,sys;from PIL import Image;d=open(sys.argv[1],'rb').read();[open(f'{sys.argv[2]}-{e[0]}.rgba','wb').write(Image.open(io.BytesIO(d[struct.unpack('<I',e[12:16])[0]:][:struct.unpack('<I',e[8:12])[0]])).convert('RGBA').tobytes()) for e in (d[6+16*n:22+16*n] for n in range(2))]" tray-dark.ico dark
// Тёмный значок — белый глиф для тёмной панели задач, светлый — тёмный глиф для светлой.
const DARK_16: &[u8] = include_bytes!("../ui/tray/dark-16.rgba");
const DARK_32: &[u8] = include_bytes!("../ui/tray/dark-32.rgba");
const LIGHT_16: &[u8] = include_bytes!("../ui/tray/light-16.rgba");
const LIGHT_32: &[u8] = include_bytes!("../ui/tray/light-32.rgba");

// Цвета окна — Theme в `ui/board.slint` (те же, что Tokens.*.xaml у C#): [светлое, тёмное].
const ACCENT: [[u8; 3]; 2] = [[0x00, 0x67, 0xc0], [0x4c, 0xc2, 0xff]];
const ON_ACCENT: [[u8; 3]; 2] = [[0xff, 0xff, 0xff], [0x00, 0x00, 0x00]];
const CAUTION: [[u8; 3]; 2] = [[0x9d, 0x5d, 0x00], [0xfc, 0xe1, 0x00]];

/// Цифры 5×7 и «+» — свой растровый шрифт (у C# Segoe UI, которого в Rust-приложении нет); бит 4 — левый столбец.
const FONT: [[u8; 7]; 11] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
    [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
];
const PLUS: usize = 10;

/// Кадр глифа `size`×`size`.
fn frame(taskbar_dark: bool, size: u32) -> &'static [u8] {
    match (taskbar_dark, size) {
        (true, 16) => DARK_16,
        (true, _) => DARK_32,
        (false, 16) => LIGHT_16,
        (false, _) => LIGHT_32,
    }
}

/// Глиф как у C#: наименьший кадр не меньше `px` (иначе наибольший), до `px` — билинейно, по премноженному цвету.
fn glyph(px: u32, taskbar_dark: bool) -> Vec<u8> {
    let size = if px <= 16 { 16 } else { 32 };
    let src = frame(taskbar_dark, size);
    if px == size {
        return src.to_vec();
    }
    let ratio = size as f32 / px as f32;
    let at = |x: i32, y: i32| -> [f32; 4] {
        let i = ((y.clamp(0, size as i32 - 1) as u32 * size + x.clamp(0, size as i32 - 1) as u32) * 4) as usize;
        let a = src[i + 3] as f32 / 255.0;
        [src[i] as f32 * a, src[i + 1] as f32 * a, src[i + 2] as f32 * a, a]
    };
    let mut out = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let (fx, fy) = ((x as f32 + 0.5) * ratio - 0.5, (y as f32 + 0.5) * ratio - 0.5);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (tx, ty) = (fx - x0, fy - y0);
            let mut sum = [0.0f32; 4];
            for (dx, dy, w) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
                let p = at(x0 as i32 + dx, y0 as i32 + dy);
                for c in 0..4 {
                    sum[c] += p[c] * w;
                }
            }
            let a = sum[3];
            let rgb = |c: f32| if a > 0.0 { (c / a).round().clamp(0.0, 255.0) as u8 } else { 0 };
            out.extend_from_slice(&[rgb(sum[0]), rgb(sum[1]), rgb(sum[2]), (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Покрытие пикселя кругом: знаковое расстояние от центра пикселя до края, на границе — половина.
fn disc(x: u32, y: u32, (cx, cy, r): (f32, f32, f32)) -> f32 {
    let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
    (0.5 - (d - r)).clamp(0.0, 1.0)
}

/// Покрытие скруглённым прямоугольником `(x, y, w, h)` с радиусом `r`. Почти полное считаем полным: тело плашки одного цвета.
fn plate(px_x: u32, px_y: u32, (x, y, w, h): (f32, f32, f32, f32), r: f32) -> f32 {
    let (qx, qy) = ((px_x as f32 + 0.5 - (x + w / 2.0)).abs() - (w / 2.0 - r), (px_y as f32 + 0.5 - (y + h / 2.0)).abs() - (h / 2.0 - r));
    let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
    let cover = (0.5 - d).clamp(0.0, 1.0);
    if cover >= 0.9 { 1.0 } else { cover }
}

/// `src` поверх `dst` (прямая альфа).
fn over(dst: &mut [u8], src: [u8; 3], alpha: f32) {
    let da = dst[3] as f32 / 255.0;
    let out = alpha + da * (1.0 - alpha);
    if out <= 0.0 {
        return;
    }
    for c in 0..3 {
        dst[c] = ((src[c] as f32 * alpha + dst[c] as f32 * da * (1.0 - alpha)) / out).round() as u8;
    }
    dst[3] = (out * 255.0).round() as u8;
}

/// Значок `px`×`px`, RGBA8 с прямой альфой, как `RenderTrayIcon` у C#: глиф для панели задач, внизу справа плашка с числом
/// во «Входящих» («9+» выше 9), вверху справа оранжевая точка перегруза с прозрачным зазором шириной в `k` вокруг; цвета — темы
/// окна (`window_dark`), глиф — темы панели задач (`taskbar_dark`). Цифры — свой растровый шрифт, поэтому плашка у одной цифры —
/// круг, а у «9+» шире (у C# ширина по Segoe UI).
pub fn icon(px: u32, taskbar_dark: bool, window_dark: bool, badge: Badge) -> Vec<u8> {
    let mut img = glyph(px, taskbar_dark);
    let k = px as f32 / 16.0;
    let theme = window_dark as usize;
    let dot = (px as f32 - 3.5 * k, 3.5 * k, 3.5 * k);
    // зазор: круг больше точки ровно на `k`, как у C# (`dotR + k`): шире — съедал верх цифры (у «7» выходило «/»)
    let gap = (dot.0, dot.1, dot.2 + k);

    if badge.inbox > 0 {
        let text: &[usize] = if badge.inbox > 9 { &[9, PLUS] } else { &[badge.inbox] };
        let scale = (k.round() as u32).max(1);
        let ink = (text.len() as u32 * 6 - 1) * scale;
        let h = (12.0 * k).round();
        let w = (ink as f32 + 4.0 * k).max(h).round().min(px as f32);
        let (left, top) = (px as f32 - w, px as f32 - h);
        let (left_i, top_i) = (left as u32, top as u32);
        let (text_x, text_y) = (left_i + (w as u32).saturating_sub(ink) / 2, top_i + (h as u32).saturating_sub(7 * scale) / 2);
        for y in top_i..px {
            for x in left_i..px {
                let alpha = plate(x, y, (left, top, w, h), h / 2.0);
                if alpha <= 0.0 {
                    continue;
                }
                let p = &mut img[((y * px + x) * 4) as usize..][..4];
                over(p, ACCENT[theme], alpha);
                // цифра заменяет цвет плашки, а не смешивается с ним: цвет цифры остаётся чистым
                let (dx, dy) = (x.wrapping_sub(text_x), y.wrapping_sub(text_y));
                if alpha >= 0.5 && dy < 7 * scale && dx < ink {
                    let (ch, col) = ((dx / scale) as usize / 6, (dx / scale) % 6);
                    if col < 5 && FONT[text[ch]][(dy / scale) as usize] >> (4 - col) & 1 == 1 {
                        p[..3].copy_from_slice(&ON_ACCENT[theme]);
                    }
                }
            }
        }
    }
    if badge.overloaded {
        for y in 0..px {
            for x in 0..px {
                let p = &mut img[((y * px + x) * 4) as usize..][..4];
                // кольцо вырезано из глифа и плашки, точка — поверх
                p[3] = (p[3] as f32 * (1.0 - disc(x, y, gap))).round() as u8;
                let cover = disc(x, y, dot);
                if cover > 0.0 {
                    over(p, CAUTION[theme], cover);
                }
            }
        }
    }
    img
}
