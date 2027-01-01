//! Сбой программы (1.19.0): обработчик паники (`crash::install`) и что из слов паники можно записать (`crash::words`). Обработчик ставится на
//! процесс и кончает его, поэтому проверяется в отдельном: проверка запускает саму себя с переменной окружения (`child`). Всё придумано.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use ticketboard::crash;
use ticketboard::diagnostics::{self, Tally};

const CASE: &str = "TB_CRASH_CASE";
const DIR: &str = "TB_CRASH_DIR";
/// Слова паники со «своими данными»: после кавычки — то, чего в журнале быть не должно.
const DATA: &str = "Заявка Петровой Анны";

// ---------- дочерний процесс ----------

fn show(text: &str) {
    use std::io::Write;
    let path = PathBuf::from(std::env::var(DIR).unwrap()).join("shown.txt");
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    write!(file, "{text}|конец|").unwrap();
}

fn mark(dir: &Path, name: &str, text: &str) {
    std::fs::write(dir.join(name), text).unwrap();
}

/// Паника в фоновом потоке с этим именем; место — строка вызова.
fn background(dir: &Path, name: &str, body: fn() -> u32) {
    let joined = std::thread::Builder::new().name(name.into()).spawn(body).unwrap().join();
    match joined {
        Ok(line) => mark(dir, "no-panic", &line.to_string()),
        Err(_) => mark(dir, "alive", "жив"),
    }
}

fn with_words() -> u32 {
    mark_line(line!() + 1);
    panic!("не разобрать ответ `{DATA}`");
}

fn with_slice() -> u32 {
    let text = std::hint::black_box(String::from(DATA));
    mark_line(line!() + 1);
    text[..1].len() as u32
}

fn mark_line(line: u32) {
    let dir = PathBuf::from(std::env::var(DIR).unwrap());
    mark(&dir, "line", &line.to_string());
}

#[test]
fn child() {
    let Ok(case) = std::env::var(CASE) else { return };
    let dir = PathBuf::from(std::env::var(DIR).unwrap());
    match case.as_str() {
        "background" => {
            crash::install(Some(dir.clone()), show);
            background(&dir, "похожие заявки", with_words);
        }
        "slice" => {
            crash::install(Some(dir.clone()), show);
            background(&dir, "разбор переписки", with_slice);
        }
        "quiet" => {
            crash::install(None, show);
            background(&dir, "похожие заявки", with_words);
        }
        "replaced" => {
            crash::install(Some(dir.join("first")), show);
            crash::install(Some(dir.clone()), show);
            background(&dir, "похожие заявки", with_words);
        }
        "window" | "window-quiet" => {
            crash::install((case == "window").then(|| dir.clone()), show);
            // пойманная паника не должна вернуть управление: окно могло остаться наполовину изменённым
            let _ = std::panic::catch_unwind(with_words);
            mark(&dir, "survived", "пережил");
        }
        "counted" | "counting" => {
            crash::install(Some(dir.clone()), show);
            diagnostics::start(&dir);
            // обработчик, что ждёт своего же замка, не кончился бы никогда
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(20));
                std::process::exit(9)
            });
            if case == "counted" {
                with_words();
            }
            diagnostics::fall_while_counting();
        }
        other => panic!("нет такого случая: {other}"),
    }
}

// ---------- запуск ----------

struct Ran {
    dir: PathBuf,
    status: ExitStatus,
    out: String,
}

impl Ran {
    fn new(case: &str) -> Ran {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("tb-rs-crash-{case}-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("first")).unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child", "--nocapture", "--test-threads=1"])
            .env(CASE, case)
            .env(DIR, &dir)
            .env("RUST_BACKTRACE", "0")
            .output()
            .unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        Ran { dir, status: out.status, out: text }
    }

    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.dir.join(name)).ok()
    }

    /// Строки журнала без отметок времени и пустых.
    fn journal(&self) -> Vec<String> {
        let text = self.read("errors.log").unwrap_or_default();
        text.lines().filter(|l| !l.is_empty()).map(|l| l.split_once("] ").map_or(l, |x| x.1).to_string()).collect()
    }

    /// Одна строка журнала: начало, место «файл:строка» и слова — без столбца и без данных.
    #[track_caller]
    fn line_of(&self, start: &str, words: &str) {
        let journal = self.journal();
        assert_eq!(journal.len(), 1, "одна строка в errors.log: {journal:?}\n{}", self.out);
        let at = format!("crash.rs:{}: {words}", self.read("line").expect("проверка сама: паника дошла до своей строки"));
        let line = &journal[0];
        assert!(line.starts_with(start), "строка начинается «{start}», а в журнале «{line}»");
        assert!(line.trim_end().ends_with(at.trim_end()), "место и слова: ждали «…{at}», в журнале «{line}»");
        assert!(!line.contains("Петров") && !line.contains('`'), "текст данных в журнал не идёт: «{line}»");
    }
}

impl Drop for Ran {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_background_panic_writes_one_line_and_the_program_lives() {
    let ran = Ran::new("background");
    assert!(ran.status.success() && ran.read("alive").is_some(), "сбой в фоне программу не закрывает: {}", ran.out);
    ran.line_of("Сбой в фоне (похожие заявки): ", "не разобрать ответ");
    assert_eq!(ran.read("shown.txt"), None, "окна о сбое в фоне нет");
}

#[test]
fn a_slice_panic_does_not_put_the_text_into_the_journal() {
    let ran = Ran::new("slice");
    assert!(ran.status.success(), "сбой в фоне программу не закрывает: {}", ran.out);
    let journal = ran.journal();
    assert_eq!(journal.len(), 1, "одна строка: {journal:?}\n{}", ran.out);
    let line = &journal[0];
    assert!(line.starts_with("Сбой в фоне (разбор переписки): "), "какая работа: «{line}»");
    let at = format!("crash.rs:{}: ", ran.read("line").unwrap());
    assert!(line.contains(&at) && line.contains("char boundary"), "место и начало слов: «{line}»");
    assert!(!line.contains("Петров") && !line.contains("Заявка П"), "текст, на котором упали, не пишется: «{line}»");
}

#[test]
fn a_background_panic_without_a_journal_writes_nothing() {
    let ran = Ran::new("quiet");
    assert!(ran.status.success() && ran.read("alive").is_some(), "программа жива: {}", ran.out);
    assert_eq!((ran.read("errors.log"), ran.read("shown.txt")), (None, None), "ни журнала, ни окна");
}

/// Упавшая программа попадает в счёт сразу: другого раза записать не будет.
#[test]
fn a_crash_is_counted_before_the_end() {
    let ran = Ran::new("counted");
    aborted(&ran);
    let (tally, _) = Tally::read(&ran.dir);
    assert_eq!(tally.problems.iter().map(|p| (p.words.as_str(), p.count)).collect::<Vec<_>>(), [("Программа упала …", 1)]);
    assert!(tally.running.is_some(), "следующий запуск увидит, что этот оборвался");
}

/// Упали, держа сам счёт: программа не виснет, журнал и окно — как всегда.
#[test]
fn a_crash_inside_the_count_does_not_hang() {
    let ran = Ran::new("counting");
    aborted(&ran);
    assert!(ran.read("shown.txt").is_some_and(|text| text.contains("посреди счёта")), "{}", ran.out);
    assert_eq!(ran.journal().len(), 1, "{:?}", ran.journal());
}

#[test]
fn installing_again_replaces_the_hook() {
    let ran = Ran::new("replaced");
    assert!(ran.status.success(), "{}", ran.out);
    ran.line_of("Сбой в фоне (похожие заявки): ", "не разобрать ответ");
    assert_eq!(ran.read("first/errors.log"), None, "прежний обработчик заменён: в его папку не пишется");
}

/// Конец процесса — именно `abort`, а не раскрутка: на Unix это сигнал.
#[track_caller]
fn aborted(ran: &Ran) {
    assert_eq!(ran.read("survived"), None, "после паники в потоке окна программа не продолжает: {}", ran.out);
    assert!(!ran.status.success(), "процесс кончился с ошибкой");
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(ran.status.signal(), Some(6), "кончился через std::process::abort: {:?}\n{}", ran.status, ran.out);
    }
}

/// Что получил `show`: заголовок, место и слова — один раз.
#[track_caller]
fn boxed(ran: &Ran) {
    let shown = ran.read("shown.txt").unwrap_or_default();
    let at = format!("crash.rs:{}: не разобрать ответ", ran.read("line").expect("проверка сама: строка паники"));
    assert_eq!(shown.matches("|конец|").count(), 1, "окно одно: «{shown}»");
    let text = shown.replace("|конец|", "");
    assert!(text.starts_with("Ошибка — программа закроется:\n"), "слова окна: «{text}»");
    assert!(text.trim_end().ends_with(at.trim_end()), "в окне место и слова без данных: ждали «…{at}», в окне «{text}»");
    assert!(!text.contains("Петров"), "данные в окно не идут: «{text}»");
}

#[test]
fn a_panic_on_the_window_thread_writes_shows_and_ends_the_process() {
    let ran = Ran::new("window");
    aborted(&ran);
    ran.line_of("Программа упала: ", "не разобрать ответ");
    boxed(&ran);
}

#[test]
fn a_panic_on_the_window_thread_without_a_journal_still_shows_the_box() {
    let ran = Ran::new("window-quiet");
    aborted(&ran);
    boxed(&ran);
    assert_eq!(ran.read("errors.log"), None, "журнала нет — в режиме чтения ничего не пишется");
}

// ---------- слова ----------

#[test]
fn words_keep_only_what_is_safe_to_write() {
    let long = "я".repeat(200);
    let longer = "я".repeat(201);
    let emoji = "🖨".repeat(250);
    let table: [(&str, &str, &str); 13] = [
        ("пусто", "", ""),
        (
            "обычные слова — целиком",
            "index out of bounds: the len is 3 but the index is 7",
            "index out of bounds: the len is 3 but the index is 7",
        ),
        ("только первая строка", "первая строка\nвторая: Петрова Анна", "первая строка"),
        ("перевод строки Windows", "первая строка\r\nвторая", "первая строка"),
        ("пустая первая строка", "\nПетрова Анна", ""),
        ("до обратной кавычки", "out of bounds of `Заявка Петровой`", "out of bounds of"),
        ("до кавычки", "bad value: \"Заявка Петровой\"", "bad value:"),
        ("раньше та, что раньше: кавычка", "a \"b` c", "a"),
        ("раньше та, что раньше: обратная", "a `b\" c", "a"),
        ("с кавычки начинается", "`Заявка`", ""),
        ("ровно 200 знаков", &long, &long),
        ("201 знак — 200", &longer, &long),
        ("знаки, а не байты", &emoji, &emoji[..200 * '🖨'.len_utf8()]),
    ];
    let wrong: Vec<String> = table
        .iter()
        .filter_map(|(what, given, want)| {
            let got = crash::words(given);
            (got.trim_end() != *want).then(|| format!("{what}: ждали «{want}», вышло «{got}»"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Настоящие сообщения Rust: срез посреди буквы, `unwrap` и `expect` отказа с чужим текстом в кавычках.
#[test]
#[allow(clippy::unnecessary_literal_unwrap)] // паника здесь и нужна: берутся настоящие слова Rust
fn words_of_real_panics_hold_no_data() {
    let message = |body: fn()| {
        let e = std::panic::catch_unwind(body).expect_err("проверка сама: паника");
        e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
    };
    let slice = message(|| {
        let text = std::hint::black_box(String::from("Заявка Петровой Анны"));
        let _ = text[..1].len();
    });
    let unwrap = message(|| {
        let got: Result<(), String> = Err(std::hint::black_box(String::from("пароль Заявкиной")));
        got.unwrap();
    });
    let expect = message(|| {
        let got: Result<(), String> = Err(std::hint::black_box(String::from("пароль Заявкиной")));
        got.expect("ответ не разобран");
    });
    // срез: нынешний Rust саму строку уже не приводит, прежние — приводили в `…`; после обрезки данных нет в обоих случаях
    let got = crash::words(&slice);
    assert!(got.contains("index") && !got.contains("Петров"), "срез: слова о срезе без текста, вышло «{got}»");
    for (what, said, start) in [("unwrap", &unwrap, "called"), ("expect", &expect, "ответ не разобран")] {
        assert!(said.contains("Заявкиной"), "проверка сама: в сообщении Rust есть данные: {said}");
        let got = crash::words(said);
        assert!(got.starts_with(start), "{what}: начало слов осталось, вышло «{got}»");
        assert!(!got.contains("Заявкин") && !got.contains("пароль"), "{what}: данных нет, вышло «{got}»");
    }
}

// ---------- сборка и запуск ----------

#[test]
fn the_release_unwinds_and_says_why() {
    let cargo = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let release = cargo.split("[profile.release]").nth(1).expect("раздел [profile.release]").split("\n[").next().unwrap();
    let abort: Vec<&str> = release.lines().filter(|l| l.trim_start().starts_with("panic") && l.contains("abort")).collect();
    assert!(abort.is_empty(), "в выпуске сбой фоновой работы не закрывает программу — `panic = \"abort\"` быть не должно: {abort:?}");
    assert!(release.lines().any(|l| l.contains('#')), "рядом комментарий: почему выпуск с раскруткой стека");
}

#[test]
fn the_program_installs_the_hook_twice_and_no_other() {
    let main = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs")).unwrap();
    assert_eq!(main.matches("crash::install(").count(), 2, "обработчик ставится при запуске и снова, когда доска своя");
    assert!(!main.contains("set_hook"), "свой обработчик мимо `crash::install` не остался");
}
