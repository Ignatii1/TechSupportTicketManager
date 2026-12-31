//! Имена файлов и папок базы: номер, название, месяц; что Windows и Obsidian в них не примут; ссылка и размер словами.

use super::*;

pub const MAX_PATH_LENGTH: usize = 250;
pub(super) const SEPARATOR: &str = " — ";

/// Начало имени файла заметки (1.15.0). Номера впереди нет: по нему выгрузка узнала бы вложение сервера и убрала бы его как лишнее.
pub(in crate::export) const OWN_STAMP: &str = "заметка %Y-%m-%d %H-%M-%S";

/// `a.EndsWith(b, OrdinalIgnoreCase)`.
pub(super) fn ends_with_ci(a: &str, b: &str) -> bool {
    fold(a).ends_with(&fold(b))
}

pub fn u16len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Начало строки не длиннее n единиц UTF-16; пару-заменитель не режет (`Cut`).
pub fn cut(s: &str, n: usize) -> &str {
    let mut units = 0;
    for (at, c) in s.char_indices() {
        units += c.len_utf16();
        if units > n {
            return &s[..at];
        }
    }
    s
}

pub(super) fn trim_end_dots(s: &str) -> &str {
    s.trim_end_matches(['.', ' '])
}

/// Знаки, запрещённые Windows, ломающие ссылки Obsidian (# ^ [ ] |) и код в ссылке (обратная кавычка), — пробелами; «%%» —
/// «%»; пробелы подряд — один; края и точки на конце убраны.
pub(super) fn clean_name(s: &str) -> String {
    let spaced: String = s.chars().map(|c| if "\\/:*?\"<>|#^[]`".contains(c) || c < ' ' { ' ' } else { c }).collect();
    let mut single = String::with_capacity(spaced.len());
    let mut percents = 0;
    for c in spaced.chars() {
        if c == '%' {
            percents += 1;
            if percents == 1 {
                single.push('%');
            }
            continue;
        }
        percents = 0;
        single.push(c);
    }
    trim_end_dots(one_line(&single).trim()).to_string()
}

/// Имя, какое могла дать сама выгрузка: файл в папке, а не путь, и без знаков, что рвут ссылку.
pub(in crate::export) fn is_clean(name: &str) -> bool {
    !name.is_empty() && clean_name(name) == name
}

/// Имя файла: «номер — название.md» (`FileName`); длинное название — до `title_max` знаков; пустое — «номер.md».
pub fn file_name(id: i32, title: &str, title_max: usize) -> String {
    let mut clean = clean_name(&mask(&one_line(title)));
    if u16len(&clean) > title_max {
        clean = trim_end_dots(cut(&clean, title_max)).to_string();
    }
    if clean.is_empty() { format!("{id}.md") } else { format!("{id}{SEPARATOR}{clean}.md") }
}

/// Папка заявки — месяц создания в поясе, в каком его прислал сервер; даты нет — «без даты» (`ShardOf`).
pub fn shard_of(created: Option<&Date>) -> String {
    created.map_or_else(|| NO_DATE_FOLDER.to_string(), |d| d.format("%Y-%m").to_string())
}

/// Папка месяца и имя файла заявки; имя укорачивается, чтобы путь не превысил `MAX_PATH_LENGTH` (`PlaceOf`).
pub fn place_of(tickets_dir: &Path, f: &Found) -> (String, String) {
    let shard = shard_of(f.created.as_ref());
    let fixed =
        u16len(&tickets_dir.to_string_lossy()) + 1 + u16len(&shard) + 1 + f.id.to_string().len() + SEPARATOR.chars().count() + ".md".len();
    let title_max = MAX_PATH_LENGTH.saturating_sub(fixed).min(80);
    (shard, file_name(f.id, &f.name, title_max))
}

/// Папка месяца, а не пользовательская папка со своими заметками (`IsShard`): «гггг-мм» или «без даты».
pub(in crate::export) fn is_shard(name: &str) -> bool {
    let b = name.as_bytes();
    name == NO_DATE_FOLDER
        || (b.len() == 7 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..].iter().all(u8::is_ascii_digit))
}

/// Цифры в начале, дальше — конец или « — …» (`^(\d+)( — .*)?$`): сами цифры.
pub(super) fn id_digits(s: &str) -> Option<&str> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &s[digits..];
    (digits > 0 && (rest.is_empty() || (rest.starts_with(SEPARATOR) && !rest.contains('\n')))).then(|| &s[..digits])
}

/// Номер в начале как число; не влезает в 32 бита — не наш (`int.TryParse`).
pub(super) fn leading_id(s: &str) -> Option<i32> {
    id_digits(s)?.parse().ok()
}

/// Имя подходит под «номер — название.md» или «номер.md» (`IdInName.IsMatch`) — номер не разбирается: оглавления считают и
/// перечисляют файлы по шаблону, как C#.
pub(in crate::export) fn is_ticket_name(name: &str) -> bool {
    name.strip_suffix(".md").and_then(id_digits).is_some()
}

/// Номер заявки в имени файла (`TryIdOf`): шаблон и номер в 32 бита.
pub(super) fn id_in_name(name: &str) -> Option<i32> {
    name.strip_suffix(".md").and_then(leading_id)
}

/// Номер файла вложения по его имени на диске; временный файл закачки и чужие — нет (`Attachments.TryIdOf`).
pub(in crate::export) fn attachment_id(name: &str) -> Option<i32> {
    (!ends_with_ci(name, ".tmp")).then(|| leading_id(name)).flatten()
}

/// Файл заметки — под именем, какое даёт только `notes::store`: удалить можно лишь его, чем бы ни назвала файл доска.
pub(in crate::export) fn is_own(name: &str) -> bool {
    let Ok((at, rest)) = NaiveDateTime::parse_and_remainder(name, OWN_STAMP) else { return false };
    let stamped = name[..name.len() - rest.len()] == at.format(OWN_STAMP).to_string();
    stamped && is_clean(name) && (rest.is_empty() || [".", " (", SEPARATOR].iter().any(|start| rest.starts_with(start)))
}

pub(crate) const SHELL_READS: [&str; 10] =
    [".lnk", ".url", ".website", ".scf", ".library-ms", ".searchconnector-ms", ".search-ms", ".theme", ".themepack", ".deskthemepack"];

/// Окончания, после которых имени вложения дописывается «_»: .tmp (его прячет *.tmp из .gitignore), заметки Obsidian (она
/// выполнила бы команды плагинов из текста вложения) и то, что читает Проводник, — `Neutralized`.
pub(super) const NEUTRALIZED: [&str; 5] = [".tmp", ".md", ".markdown", ".canvas", ".base"];

/// Основа имени и расширение с точкой: до 10 знаков, без пробелов; не такое — часть основы.
pub(in crate::export) fn split_ext(name: &str) -> (&str, &str) {
    let (stem, ext) = name.split_at(name.rfind('.').filter(|&dot| dot > 0).unwrap_or(name.len()));
    if u16len(ext) <= 10 && !ext.contains(' ') { (stem, ext) } else { (name, "") }
}

/// Имя не длиннее `budget` знаков: укорачивается основа, расширение цело; не влезает и расширение — пусто (`Fit`).
pub(crate) fn fit(name: &str, budget: i64) -> String {
    if (u16len(name) as i64) <= budget {
        return name.to_string();
    }
    let (stem, ext) = split_ext(name);
    let room = budget - u16len(ext) as i64;
    let stem = if room <= 0 { "" } else { trim_end_dots(cut(stem, room as usize)) };
    if ext.is_empty() || !stem.is_empty() { format!("{stem}{ext}") } else { String::new() }
}

/// Сколько знаков имени влезает в предел пути; `large` — папка крупных, её путь длиннее.
pub(in crate::export) fn name_room(large: &Path) -> usize {
    MAX_PATH_LENGTH.saturating_sub(u16len(&large.to_string_lossy()) + 1)
}

/// Имя файла вложения в папке заявки: «номер файла — имя» (`DiskName`). Номер впереди: имена в одной заявке повторяются, а по
/// номеру выгрузка узнаёт свой файл. От номера, имени и `max` зависит только это — файл не качается заново.
pub fn disk_name(file_id: i32, name: Option<&str>, max: usize) -> String {
    titled(&file_id.to_string(), name.unwrap_or(""), max)
}

/// «начало — имя», не длиннее `max`; имя чужое: вычищено, пароль скрыт, опасное окончание — с «_». От имени ничего не осталось — одно начало.
pub(in crate::export) fn titled(start: &str, name: &str, max: usize) -> String {
    let mut clean = clean_name(&mask(&one_line(&visible(name))));
    let budget = max as i64 - u16len(start) as i64 - SEPARATOR.chars().count() as i64;
    clean = fit(&clean, budget);
    if NEUTRALIZED.iter().chain(SHELL_READS.iter()).any(|e| ends_with_ci(&clean, e)) {
        // окончание — ASCII: последний знак одна единица UTF-16
        clean = if (u16len(&clean) as i64) < budget {
            clean + "_"
        } else {
            let mut kept = clean;
            kept.pop();
            kept + "_"
        };
    }
    if clean.is_empty() { start.to_string() } else { format!("{start}{SEPARATOR}{clean}") }
}

/// Картинка — Obsidian встроит её в заметку (`IsImage`).
pub(in crate::export) fn is_image(name: &str) -> bool {
    [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".webp"].iter().any(|e| ends_with_ci(name, e))
}

/// Ссылка Obsidian на файл базы (`path` — от её корня); картинка — встроенная.
pub(in crate::export) fn link(path: &str) -> String {
    format!("{}[[{path}]]", if is_image(path) { "!" } else { "" })
}

/// Размер для человека: «512 Б», «12 КБ», «3,4 МБ» (по 1024; до десяти — с десятыми, дальше — целое) (`Size`).
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["Б", "КБ", "МБ", "ГБ", "ТБ"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let text = if unit == 0 || value >= 10.0 {
        // Math.Round у C# — к чётному
        format!("{}", value.round_ties_even())
    } else {
        // «0.#» у C#: десятые, половина — вверх (значение точное: делили на степень двойки)
        let tenths = (value * 10.0 + 0.5).floor() as u64;
        if tenths.is_multiple_of(10) { format!("{}", tenths / 10) } else { format!("{},{}", tenths / 10, tenths % 10) }
    };
    format!("{text} {}", UNITS[unit])
}
