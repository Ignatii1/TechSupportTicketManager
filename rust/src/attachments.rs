//! Правила имён вложений панели (`Attachments` в `KnowledgeExport.Attachments.cs`): имя для «Сохранить», путь в папке
//! временных, запустит ли Windows файл, папка вложений сервера. Длины — в единицах UTF-16, как у C#.

use crate::export::files::{MAX_PATH_LENGTH, SHELL_READS, fit, u16len};
use crate::export::visible;
use crate::rules::fold;
use crate::settings::lower_invariant;
use std::path::{Path, PathBuf};

const SEPARATOR: &str = " — ";

/// Окончания, которые Windows запускает, а не показывает (`Runnable`): запрещённые вложения Outlook, пакеты, сценарии, базы,
/// html и svg (в браузере со сценариями из file://).
const RUNNABLE: [&str; 156] = [
    ".ade",
    ".adp",
    ".app",
    ".appcontent-ms",
    ".application",
    ".appref-ms",
    ".asp",
    ".aspx",
    ".asx",
    ".bas",
    ".bat",
    ".bgi",
    ".cab",
    ".cer",
    ".chm",
    ".cmd",
    ".cnt",
    ".com",
    ".cpl",
    ".crt",
    ".csh",
    ".der",
    ".diagcab",
    ".exe",
    ".fxp",
    ".gadget",
    ".grp",
    ".hlp",
    ".hpj",
    ".hta",
    ".htc",
    ".img",
    ".inf",
    ".ins",
    ".iso",
    ".isp",
    ".its",
    ".jar",
    ".jnlp",
    ".js",
    ".jse",
    ".ksh",
    ".lnk",
    ".mad",
    ".maf",
    ".mag",
    ".mam",
    ".maq",
    ".mar",
    ".mas",
    ".mat",
    ".mau",
    ".mav",
    ".maw",
    ".mcf",
    ".mda",
    ".mdb",
    ".mde",
    ".mdt",
    ".mdw",
    ".mdz",
    ".msc",
    ".msh",
    ".msh1",
    ".msh2",
    ".mshxml",
    ".msh1xml",
    ".msh2xml",
    ".msi",
    ".msp",
    ".mst",
    ".msu",
    ".ops",
    ".osd",
    ".pcd",
    ".pif",
    ".pl",
    ".plg",
    ".prf",
    ".prg",
    ".printerexport",
    ".ps1",
    ".ps1xml",
    ".ps2",
    ".ps2xml",
    ".psc1",
    ".psc2",
    ".psd1",
    ".psdm1",
    ".pst",
    ".py",
    ".pyc",
    ".pyo",
    ".pyw",
    ".pyz",
    ".pyzw",
    ".reg",
    ".scf",
    ".scr",
    ".sct",
    ".settingcontent-ms",
    ".shb",
    ".shs",
    ".theme",
    ".tmp",
    ".udl",
    ".url",
    ".vb",
    ".vbe",
    ".vbp",
    ".vbs",
    ".vhd",
    ".vhdx",
    ".vsmacros",
    ".vsw",
    ".webpnp",
    ".website",
    ".ws",
    ".wsb",
    ".wsc",
    ".wsf",
    ".wsh",
    ".xbap",
    ".xll",
    ".xnk",
    ".msix",
    ".msixbundle",
    ".appx",
    ".appxbundle",
    ".appinstaller",
    ".psm1",
    ".xlam",
    ".ppam",
    ".vsto",
    ".accda",
    ".accdb",
    ".accde",
    ".accdr",
    ".accdt",
    ".library-ms",
    ".search-ms",
    ".searchconnector-ms",
    ".rdp",
    ".themepack",
    ".deskthemepack",
    ".one",
    ".html",
    ".htm",
    ".xhtml",
    ".shtml",
    ".svg",
    ".svgz",
    ".mht",
    ".mhtml",
    ".xml",
    ".xsl",
];

fn ends_with_ci(a: &str, b: &str) -> bool {
    fold(a).ends_with(&fold(b))
}

/// Имя, каким его примет Windows (`WindowsName`): без невидимых знаков, запрещённые — пробелы, пробелы подряд — один, без
/// точек и пробелов в конце.
fn windows_name(name: &str) -> String {
    let spaced: String = visible(name).chars().map(|c| if "\\/:*?\"<>|".contains(c) || c < ' ' { ' ' } else { c }).collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', ' ']).to_string()
}

/// Имя для окна «Сохранить» (`SaveName`): то, что читает Проводник (ShellReads), — с «_»; пустое — «файл №…».
pub fn save_name(file_id: i32, name: &str) -> String {
    let clean = windows_name(name);
    if clean.is_empty() {
        return format!("файл №{file_id}");
    }
    if SHELL_READS.iter().any(|e| ends_with_ci(&clean, e)) { clean + "_" } else { clean }
}

/// Путь вложения в папке временных панели: «номер — имя для сохранения», укороченное по MAX_PATH папки (`CachePath`).
pub fn cache_path(folder: &Path, file_id: i32, name: &str) -> PathBuf {
    let id = file_id.to_string();
    let used = u16len(&folder.to_string_lossy()) + 1 + id.len() + SEPARATOR.chars().count();
    let budget = MAX_PATH_LENGTH as i64 - used as i64;
    let mut kept = fit(&save_name(file_id, name), budget);
    // укороченное может кончиться иначе, чем исходное: «_» — и после укорачивания
    if SHELL_READS.iter().any(|e| ends_with_ci(&kept, e)) {
        if (u16len(&kept) as i64) < budget {
            kept.push('_');
        } else {
            kept.pop();
            kept.push('_');
        }
    }
    folder.join(if kept.is_empty() { id } else { format!("{id}{SEPARATOR}{kept}") })
}

/// Запустит ли Windows такое вложение (`Runs`): решает последнее окончание имени (`Path.GetExtension`).
pub fn runs(name: &str) -> bool {
    let clean = windows_name(name);
    clean.rfind('.').is_some_and(|dot| RUNNABLE.iter().any(|e| e.eq_ignore_ascii_case(&clean[dot..])))
}

/// Папка вложений заявки под кэшем: `{cache_root}/{ключ сервера}/{ticket}`. Ключ — FNV-1a 32 бита от адреса без «/» на
/// конце, пробелов по краям и регистра: один сервер — одна папка, как бы ни был записан адрес.
pub fn files_folder(cache_root: &Path, server: &str, ticket: i32) -> PathBuf {
    let key = lower_invariant(server.trim().trim_end_matches('/'));
    let hash = key.bytes().fold(2166136261u32, |h, b| (h ^ u32::from(b)).wrapping_mul(16777619));
    cache_root.join(format!("{hash:08X}")).join(ticket.to_string())
}
