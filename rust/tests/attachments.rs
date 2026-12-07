//! Правила имён вложений панели (карточка Б1-1): имя для «Сохранить», путь в папке временных, «запустит ли Windows» —
//! таблицами сверки (ответы пишет код C#: `Attachments.SaveName`, `CachePath`, `Runs`); папка вложений сервера — законом
//! (ключ — не SHA-256 C#, а FNV-1a: сверять с C# нечего).

mod common;

use std::path::{Path, PathBuf};
use ticketboard::attachments::{cache_path, files_folder, runs, save_name};

fn report(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "расхождений с C#: {}\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn save_names_agree_with_csharp_on_every_table_row() {
    report(common::parity_mismatches("attach-save-name", |c| save_name(c[0].parse().unwrap(), &c[1])));
}

#[test]
fn cache_paths_agree_with_csharp_on_every_table_row() {
    // папки в таблице — через «/», ответы C# — с Linux; на Windows `join` ставит «\» — сравниваем с «/» (в самом имени
    // «\» не бывает: `windows_name` меняет его на пробел, так что «\» — только разделитель, поставленный `join`)
    report(common::parity_mismatches("attach-cache-path", |c| {
        cache_path(Path::new(&c[0]), c[1].parse().unwrap(), &c[2]).to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")
    }));
}

#[test]
fn what_windows_would_run_agrees_with_csharp_on_every_table_row() {
    report(common::parity_mismatches("attach-runs", |c| (if runs(&c[0]) { "да" } else { "нет" }).to_string()));
}

// ---------------------------------------------------------------------------------------------------------------------
// Папка вложений сервера: закон, а не значение (ключ — FNV-1a 32 бит, 8 заглавных шестнадцатеричных цифр)
// ---------------------------------------------------------------------------------------------------------------------

fn root() -> PathBuf {
    PathBuf::from("/tmp/TicketBoard/files")
}

fn key_of(server: &str) -> String {
    files_folder(&root(), server, 123).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[test]
fn the_same_server_written_differently_has_one_folder() {
    let base = files_folder(&root(), "https://hd.example.com", 123);
    assert!(base.starts_with(root()) && base != root(), "папка {base:?} — не под корнем {:?}", root());
    for written in [
        "https://hd.example.com/",
        "https://hd.example.com//",
        "  https://hd.example.com  ",
        " https://hd.example.com/ ",
        "HTTPS://HD.EXAMPLE.COM",
        "Https://Hd.Example.Com/",
    ] {
        assert_eq!(files_folder(&root(), written, 123), base, "«{written}» — тот же сервер, что и «https://hd.example.com»");
    }
    // не только ASCII: регистр кириллицы сводится как у `lower_invariant`
    assert_eq!(files_folder(&root(), "https://ХелпДеск.example/", 5), files_folder(&root(), "https://хелпдеск.example", 5), "кириллица");
}

#[test]
fn another_server_has_another_folder() {
    let servers = [
        "https://hd.example.com",
        "https://hd.example.org",
        "http://hd.example.com",
        "https://hd.example.com/is",
        "https://hd2.example.com",
    ];
    let keys: Vec<String> = servers.iter().map(|s| key_of(s)).collect();
    for (i, a) in keys.iter().enumerate() {
        for (j, b) in keys.iter().enumerate().skip(i + 1) {
            assert_ne!(a, b, "«{}» и «{}» — разные серверы, а папка одна", servers[i], servers[j]);
        }
    }
}

#[test]
fn the_folder_is_cache_root_then_server_key_then_ticket() {
    let folder = files_folder(&root(), "https://hd.example.com", 691552);
    assert!(folder.starts_with(root()), "папка {folder:?} вне корня {:?}", root());
    assert_eq!(folder.file_name().and_then(|n| n.to_str()), Some("691552"), "последнее звено — номер заявки");
    let key = key_of("https://hd.example.com");
    assert!(
        key.len() == 8 && key.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)),
        "ключ «{key}» — не 8 заглавных шестнадцатеричных цифр"
    );
    assert_eq!(folder.parent().and_then(|p| p.parent()), Some(root().as_path()), "между корнем и номером — один ключ сервера");
    // другая заявка — рядом, под тем же ключом
    let other = files_folder(&root(), "https://hd.example.com", 7);
    assert_eq!(other.parent(), folder.parent(), "заявки одного сервера — под одним ключом");
    assert_ne!(other, folder);
}

#[test]
fn the_key_is_fnv_1a_32_of_the_lowered_address() {
    // контрольные значения FNV-1a 32 бит — из описания алгоритма (Fowler–Noll–Vo), не из кода: слабый хеш (`|` вместо `^`) закон
    // «один сервер — одна папка» не нарушит, а лишние совпадения у разных серверов даст
    assert_eq!(key_of("a"), "E40C292C");
    assert_eq!(key_of("foobar"), "BF9CF968");
    assert_eq!(key_of(" FooBar/ "), "BF9CF968", "адрес перед ключом: без пробелов, без «/» на конце, в нижнем регистре");
}
