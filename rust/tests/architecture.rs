//! Как устроен код `src/` и `ui/` — проверкой, а не договорённостью (1.19.0): правила не знают об окне; часы, потоки и окно Windows — в своих
//! местах; функции и файлы не растут; потерянная ошибка объяснена. Читается текст программы, поэтому правила простые: что запрещено, где можно и почему.
//!
//! Кто уже длиннее предела, записан со своим числом (`LONG_FUNCTIONS`, `LONG_FILES`): оно только убывает. Стало больше — разделите; стало меньше —
//! запишите новое.

use std::fs;

/// Файл программы: путь от `rust/` и строки до своих проверок (`#[cfg(test)] mod …`).
struct Source {
    path: String,
    lines: Vec<String>,
}

impl Source {
    fn is_window(&self) -> bool {
        self.path == "src/app.rs" || self.path.starts_with("src/app/")
    }

    /// Строка без примечания: `//` внутри строки с адресом — не примечание.
    fn code(line: &str) -> &str {
        let start = line
            .match_indices("//")
            .map(|(at, _)| at)
            .find(|&at| !line[..at].ends_with(':') && line[..at].matches('"').count().is_multiple_of(2));
        &line[..start.unwrap_or(line.len())]
    }
}

fn sources(dir: &str, kind: &str) -> Vec<Source> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_string()];
    while let Some(folder) = folders.pop() {
        for e in fs::read_dir(&folder).unwrap() {
            let path = e.unwrap().path();
            let name = path.to_str().unwrap().replace('\\', "/");
            if path.is_dir() {
                folders.push(name);
            } else if name.ends_with(kind) {
                let text = fs::read_to_string(&path).unwrap();
                let lines: Vec<String> = text.lines().map(String::from).collect();
                let own =
                    |i: usize| lines[i].trim() == "#[cfg(test)]" && lines.get(i + 1).is_some_and(|l| l.trim_start().starts_with("mod "));
                let end = (0..lines.len()).find(|&i| own(i)).unwrap_or(lines.len());
                found.push(Source { path: name, lines: lines[..end].to_vec() });
            }
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    assert!(!found.is_empty(), "проверка сама: в {dir} есть файлы {kind}");
    found
}

/// Где в программе встретилось что-то из `words`, кроме `allowed` (файл и причина). Разрешённое, которого нет, — тоже ошибка: список не врёт.
fn found_in(files: &[Source], words: &[&str], allowed: &[(&str, &str)]) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut used = Vec::new();
    for f in files {
        for (i, line) in f.lines.iter().enumerate() {
            let Some(word) = words.iter().find(|word| Source::code(line).contains(**word)) else { continue };
            match allowed.iter().find(|(path, _)| *path == f.path) {
                Some((path, _)) => used.push(*path),
                None => wrong.push(format!("{}:{}: {word}", f.path, i + 1)),
            }
        }
    }
    wrong.extend(
        allowed.iter().filter(|(path, _)| !used.contains(path)).map(|(path, why)| format!("{path}: разрешение («{why}») больше не нужно")),
    );
    wrong
}

#[track_caller]
fn clean(wrong: &[String], rule: &str) {
    assert!(wrong.is_empty(), "{rule}\n  {}", wrong.join("\n  "));
}

// ---------- слои ----------

#[test]
fn the_rules_know_nothing_of_the_window() {
    let files: Vec<Source> =
        sources("src", ".rs").into_iter().filter(|f| !f.is_window() && !["src/lib.rs", "src/main.rs"].contains(&f.path.as_str())).collect();
    let words = ["slint::", "MainWindow", "SearchWindow", "SettingsWindow", "crate::app"];
    let allowed = [("src/keys.rs", "клавиши окон: русская раскладка")];
    clean(&found_in(&files, &words, &allowed), "правила живут без окна: проверяются без него и переживут его замену — окно в src/app");
}

#[test]
fn there_is_one_clock() {
    let files = sources("src", ".rs");
    let dates = ["Local::now", "Utc::now", "SystemTime::now"];
    let allowed = [
        ("src/clock.rs", "сами часы"),
        ("src/disk.rs", "возраст временного файла: дата на диске — настоящая"),
        ("src/board.rs", "случайность номера карточки, а не время"),
    ];
    clean(&found_in(&files, &dates, &allowed), "который час — спросите `clock::now()`: иначе исход проверки зависит от дня запуска");
    let window: Vec<Source> = sources("src", ".rs").into_iter().filter(Source::is_window).collect();
    clean(&found_in(&window, &["Instant::now"], &[]), "давно ли — спросите `clock::instant()`: его проверка умеет двигать");
    clean(&found_in(&files, &["clock::set", "clock::advance"], &[]), "часы ставят только проверки");
}

#[test]
fn a_window_starts_its_threads_in_one_place() {
    let files: Vec<Source> = sources("src", ".rs").into_iter().filter(Source::is_window).collect();
    let allowed = [("src/app/work.rs", "обёртка: сбой потока — ответ окну")];
    clean(
        &found_in(&files, &["thread::spawn", "thread::Builder"], &allowed),
        "фоновая работа — через `work`: её сбой не оставит раздел «читающим» и не закроет программу",
    );
}

/// Поток, что упал, должен стать ошибкой своего раздела, а не концом программы (`app/work.rs`); с `abort` не работает ни одна такая защита, а
/// проверки этого не видят: они собраны без него.
#[test]
fn the_release_survives_a_crash_of_a_thread() {
    let cargo = fs::read_to_string("Cargo.toml").unwrap();
    let release = cargo.split("[profile.release]").nth(1).expect("профиль выпуска");
    let abort = release.lines().take_while(|l| !l.starts_with('[')).any(|l| l.starts_with("panic") && l.contains("abort"));
    assert!(!abort, "в [profile.release] — `panic = \"abort\"`");
}

/// Описание выпуска на GitHub — `RELEASE.md`: первая строка называет версию из `Cargo.toml`. Восемь выпусков, 1.11–1.18, вышли с описанием 1.10.0.
#[test]
fn the_release_notes_tell_of_this_version() {
    let version = env!("CARGO_PKG_VERSION");
    let notes = fs::read_to_string("RELEASE.md").unwrap();
    let first = notes.lines().next().unwrap_or_default();
    assert!(first.starts_with(&format!("**TicketBoard {version}** — ")), "RELEASE.md не говорит о {version}: «{first}»");
}

/// Условие бесплатной лицензии Slint — его значок на странице, откуда скачивают программу.
#[test]
fn the_readme_credits_slint() {
    let readme = fs::read_to_string("../README.md").unwrap();
    let badge = readme.find("MadeWithSlint-logo").expect("значок «Made with Slint» в README");
    assert!(badge < readme.find("## Установка").unwrap(), "значок виден до «Установки»");
}

// ---------- длина ----------

const FUNCTION: usize = 100;
const FILE: usize = 1000;
/// Насколько записанное число может отстать: правка на пару строк не заставляет трогать список.
const SLACK: usize = 15;

const LONG_FUNCTIONS: &[(&str, usize)] = &[
    ("src/app.rs::wire", 343),
    ("src/app/finder.rs::found", 263),
    ("src/export/run/found.rs::walk_found", 256),
    ("src/app/finder.rs::wire_finder", 244),
    ("src/main.rs::run", 221),
    ("src/export/pass.rs::run_pass", 165),
    ("src/app.rs::open_loaded", 164),
    ("src/export.rs::format_with", 147),
    ("src/app/apply.rs::apply_settings", 132),
    ("src/autoexport.rs::open_part", 130),
    ("src/autoexport.rs::pass_at", 123),
    ("src/app.rs::receive", 117),
    ("src/export/run/found.rs::found_notes", 110),
    ("src/autosync/news.rs::note", 109),
    ("src/app/palette.rs::arrange", 105),
    ("src/app/autosync.rs::auto_synced", 104),
    ("src/export/run.rs::export_core", 101),
];
const LONG_FILES: &[(&str, usize)] = &[
    ("ui/board.slint", 4701),
    ("src/app/finder.rs", 2280),
    ("src/app.rs", 1883),
    ("ui/search.slint", 1810),
    ("src/export/run.rs", 1204),
    ("src/app/palette.rs", 1137),
    ("src/intraservice/mod.rs", 1103),
    ("src/app/reply.rs", 1023),
    ("src/export/files.rs", 1008),
];
/// Полей у общего состояния окна: новое — в состояние своего раздела.
const STATE_FIELDS: usize = 67;

/// Функции файла: имя и число строк. rustfmt ставит закрывающую скобку под `fn` — по отступу и считаем.
fn functions(f: &Source) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    for (i, line) in f.lines.iter().enumerate() {
        let body = line.trim_start();
        let words: Vec<&str> = body.split_whitespace().collect();
        let Some(at) = words.iter().position(|w| *w == "fn").filter(|at| {
            words[..*at]
                .iter()
                .all(|w| w.starts_with("pub") || ["const", "unsafe", "extern", "\"system\"", "in"].contains(w) || w.ends_with(')'))
        }) else {
            continue;
        };
        let name = words[at + 1].split(['(', '<']).next().unwrap();
        let close = format!("{}}}", &line[..line.len() - body.len()]);
        let end = (i..f.lines.len()).find(|&j| {
            f.lines[j] == close || (j == i && line.ends_with('}')) || (j > i && f.lines[j] == format!("{};", &close[..close.len() - 1]))
        });
        found.push((format!("{}::{name}", f.path), end.map_or(1, |end| end - i + 1)));
    }
    found
}

fn over(sizes: &[(String, usize)], limit: usize, known: &[(&str, usize)], what: &str) -> Vec<String> {
    let mut wrong = Vec::new();
    for (name, n) in sizes {
        match known.iter().find(|(k, _)| k == name) {
            None if *n > limit => wrong.push(format!("{name}: {n} строк, предел {limit} — разделите {what}")),
            Some((_, was)) if n > was => wrong.push(format!("{name}: {n} строк, было {was} — длинное не растёт, разделите")),
            Some((_, was)) if *n + SLACK < *was || *n <= limit => {
                wrong.push(format!("{name}: теперь {n} строк — запишите новое число (не больше {limit} — уберите из списка)"))
            }
            _ => {}
        }
    }
    wrong.extend(
        known
            .iter()
            .filter(|(k, _)| !sizes.iter().any(|(name, _)| name == k))
            .map(|(k, _)| format!("{k}: такого больше нет — уберите из списка")),
    );
    wrong
}

#[test]
fn functions_do_not_grow() {
    let sizes: Vec<(String, usize)> = sources("src", ".rs").iter().flat_map(functions).collect();
    assert!(sizes.len() > 1500, "проверка сама: функции находятся — {}", sizes.len());
    clean(&over(&sizes, FUNCTION, LONG_FUNCTIONS, "функцию"), "длинную функцию не удержать в голове и не проверить по частям");
}

#[test]
fn files_do_not_grow() {
    let sizes: Vec<(String, usize)> =
        sources("src", ".rs").into_iter().chain(sources("ui", ".slint")).map(|f| (f.path, f.lines.len())).collect();
    clean(&over(&sizes, FILE, LONG_FILES, "файл"), "файл — одна забота");
}

#[test]
fn the_shared_state_does_not_grow() {
    let text = fs::read_to_string("src/app.rs").unwrap();
    let body = text.split("\nstruct State {\n").nth(1).and_then(|rest| rest.split("\n}\n").next()).expect("State в src/app.rs");
    let field = |l: &&str| {
        l.starts_with("    ")
            && !l.starts_with("     ")
            && !l.trim_start().starts_with("//")
            && !l.trim_start().starts_with('#')
            && l.contains(": ")
    };
    let n = body.lines().filter(field).count();
    assert!(
        n <= STATE_FIELDS,
        "полей у State {n}, было {STATE_FIELDS}: новое — в состояние своего раздела (`finder`, `replies`, `centre`…)"
    );
    assert!(n + 3 > STATE_FIELDS, "полей у State теперь {n} — запишите это число");
}

// ---------- ошибки ----------

/// `let _ = …`, `….ok();` и `map_err(|_| …)` теряют ошибку. Иногда так и надо — тогда рядом, в этой строке или над ней, сказано почему.
fn drops(files: &[Source]) -> Vec<String> {
    // здесь терять нечего: запись в строку не ошибается, а окна, которому говорят или которое прячут, уже может не быть
    let harmless = ["write!(", "writeln!(", "upgrade_in_event_loop(", ".hide();"];
    let mut wrong = Vec::new();
    for f in files {
        for (i, line) in f.lines.iter().enumerate() {
            let code = Source::code(line).trim();
            let value = code.starts_with("let ") || code.starts_with("return ") || code.contains(" = ");
            let drops = code.starts_with("let _ = ") || (code.ends_with(".ok();") && !value) || code.contains("map_err(|_|");
            let above = i.checked_sub(1).is_some_and(|j| f.lines[j].trim_start().starts_with("//"));
            if drops && !above && !line.contains("//") && !harmless.iter().any(|h| code.contains(h)) {
                wrong.push(format!("{}:{}: {code}", f.path, i + 1));
            }
        }
    }
    wrong
}

#[test]
fn a_dropped_error_is_explained() {
    clean(&drops(&sources("src", ".rs")), "ошибка потеряна молча: обработайте или скажите рядом, почему она не важна");
}

// ---------- проверка самой проверки ----------

/// Каждое правило видит то, что запрещает, — на подложенном коде.
#[test]
fn every_rule_sees_what_it_forbids() {
    let file = |path: &str, text: &str| Source { path: path.into(), lines: text.lines().map(String::from).collect() };
    let one = [file("src/a.rs", "let a = 1; // slint::\nuse slint::Model;\nlet url = \"https://slint::x\";")];
    assert_eq!(
        found_in(&one, &["slint::"], &[]),
        ["src/a.rs:2: slint::", "src/a.rs:3: slint::"],
        "примечание — не код, адрес в строке — код"
    );
    assert!(found_in(&one, &["slint::"], &[("src/a.rs", "можно")]).is_empty());
    assert_eq!(found_in(&one, &["thread::spawn"], &[("src/a.rs", "можно")]).len(), 1, "лишнее разрешение");
    let long =
        file("src/b.rs", "pub(super) fn long() {\n    a();\n    if b {\n    }\n}\n\nfn short() {}\npub const fn third() -> u8 {\n    1\n}");
    let sizes = functions(&long);
    assert_eq!(sizes, [("src/b.rs::long".to_string(), 5), ("src/b.rs::short".to_string(), 1), ("src/b.rs::third".to_string(), 3)]);
    assert_eq!(over(&sizes, 4, &[], "функцию").len(), 1, "длиннее предела");
    assert_eq!(over(&sizes, 4, &[("src/b.rs::long", 4)], "функцию").len(), 1, "выросла");
    assert_eq!(over(&sizes, 2, &[("src/b.rs::long", 5), ("src/b.rs::third", 40)], "функцию").len(), 1, "стала короче");
    assert_eq!(over(&sizes, 4, &[("src/b.rs::long", 5), ("src/b.rs::gone", 200)], "функцию").len(), 1, "такой нет");
    let lost = file(
        "src/c.rs",
        "let _ = a();\nb().ok();\nc().map_err(|_| 1)?;\n// причина\nlet _ = d();\nlet _ = e(); // причина\nlet f = g().ok();\nlet _ = w.hide();",
    );
    assert_eq!(drops(&[lost]).len(), 3, "первые три");
}
