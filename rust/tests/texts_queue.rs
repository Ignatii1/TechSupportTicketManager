//! Очередь снимков (1.12.0, карточка O3): какие картинки базы читаются, в каком порядке и сколько за заход, что записано в
//! `texts/<месяц>/<номер>.md` и что бывает, когда картинка, распознавание или диск подвели. Нового у C# нет — ожидания из правил
//! карточки; вид самого файла проверен в `tests/texts.rs`, поэтому «что должно лежать» здесь — `texts::format` от снимков.
//! Картинки ненастоящие: распознавание стенда отвечает тем, что записано в файле, и помнит, какие файлы у него просили.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use ticketboard::export::texts::{Owner, Shot, file_of, format, parse};
use ticketboard::export::texts_queue::{Budget, Outcome, run};
use ticketboard::ocr::{Failure, Reader};

// ---------- база ----------

const DEC: &str = "2026-12";
const NOV: &str = "2026-11";
const NO_DATE: &str = "без даты";

struct Base(PathBuf);

impl Base {
    fn new() -> Base {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-tq-{}-{}", std::process::id(), N.fetch_add(1, SeqCst)));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Base(path)
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    fn put(&self, rel: &str, text: &str) {
        fs::create_dir_all(self.at(rel).parent().unwrap()).unwrap();
        fs::write(self.at(rel), text).unwrap();
    }

    /// Картинка заявки: «files/<месяц>/<заявка>/<имя>», внутри — что на ней «написано».
    fn picture(&self, month: &str, ticket: i32, name: &str, text: &str) {
        self.put(&picture(month, ticket, name), text);
    }

    fn drop_picture(&self, month: &str, ticket: i32, name: &str) {
        fs::remove_file(self.at(&picture(month, ticket, name))).unwrap();
    }

    /// Что лежит в файле текстов заявки; None — файла нет.
    fn texts(&self, month: &str, ticket: i32) -> Option<String> {
        fs::read_to_string(self.at(&texts(month, ticket))).ok()
    }

    /// Очередь без ограничений: порция и время не кончатся, никто не остановит.
    fn read_all(&self, eyes: &Eyes) -> Outcome {
        self.read(&[], eyes, 1000)
    }

    fn read(&self, first: &[i32], eyes: &Eyes, pictures: usize) -> Outcome {
        run(&self.0, first, &eyes.reader, Budget { pictures, time: HOUR }, &|| false)
    }

    /// Все файлы базы: путь → байты и время записи.
    fn files(&self) -> BTreeMap<String, (Vec<u8>, SystemTime)> {
        let mut out = BTreeMap::new();
        let mut folders = vec![self.0.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap().flatten() {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() {
                    out.insert(rel(&self.0, &path), (fs::read(&path).unwrap(), entry.metadata().unwrap().modified().unwrap()));
                }
            }
        }
        out
    }

    fn names(&self) -> BTreeSet<String> {
        self.files().into_keys().collect()
    }

    /// Состарить файлы базы: перезапись, даже теми же байтами, видна по времени.
    fn make_old(&self) {
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        for name in self.names() {
            fs::File::options().write(true).open(self.at(&name)).unwrap().set_modified(old).unwrap();
        }
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const HOUR: Duration = Duration::from_secs(3600);

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn picture(month: &str, ticket: i32, name: &str) -> String {
    format!("files/{month}/{ticket}/{name}")
}

fn texts(month: &str, ticket: i32) -> String {
    file_of(&owner(month, ticket))
}

fn owner(month: &str, id: i32) -> Owner {
    Owner { id, month: month.into() }
}

/// Снимок, прочитанный с картинки с таким содержимым.
fn shot(name: &str, text: &str) -> Shot {
    let file = name.split(' ').next().unwrap().parse().expect("имя начинается с номера файла");
    let lines = match text.strip_prefix(BROKEN) {
        Some(why) => Err(why.to_string()),
        None => Ok(text.lines().map(String::from).collect()),
    };
    Shot { file, name: name.into(), size: text.len() as u64, lines }
}

/// Файл текстов, каким он должен быть.
fn file(month: &str, ticket: i32, shots: &[Shot]) -> Option<String> {
    Some(format(&owner(month, ticket), shots))
}

/// Итог без происшествий.
fn went(total: usize, done: usize, read: usize) -> Outcome {
    Outcome { total, done, read, problem: String::new() }
}

// ---------- распознавание ----------

/// Картинка с таким началом «битая»: дальше — причина.
const BROKEN: &str = "БИТЫЙ:";
/// На такой картинке ломается само распознавание.
const DOWN: &str = "СБОЙ:";

/// Распознавание стенда: отвечает содержимым файла и помнит, что просили.
struct Eyes {
    asked: Arc<Mutex<Vec<String>>>,
    reader: Reader,
}

impl Eyes {
    fn new(base: &Base) -> Eyes {
        Eyes::with(base, |_| {})
    }

    /// `before` — что случается, когда просят этот файл (путь от корня базы), до ответа.
    fn with(base: &Base, before: impl Fn(&str) + Send + Sync + 'static) -> Eyes {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (seen, root) = (asked.clone(), base.0.clone());
        let read = move |path: &Path| {
            let name = rel(&root, path);
            seen.lock().unwrap().push(name.clone());
            before(&name);
            let Ok(text) = fs::read_to_string(path) else { return Err(Failure::Picture("не открылась".into())) };
            if let Some(why) = text.strip_prefix(BROKEN) {
                return Err(Failure::Picture(why.into()));
            }
            if let Some(why) = text.strip_prefix(DOWN) {
                return Err(Failure::Reader(why.into()));
            }
            Ok(text.lines().map(String::from).collect())
        };
        Eyes { asked, reader: Reader { ready: Arc::new(|| Ok(())), read: Arc::new(read) } }
    }

    /// Распознавания в Windows нет.
    fn blind(base: &Base, why: &'static str) -> Eyes {
        let mut eyes = Eyes::new(base);
        eyes.reader.ready = Arc::new(move || Err(why.into()));
        eyes
    }

    /// Что просили с прошлого вопроса, по порядку.
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

// ---------- 1. какие картинки ----------

#[test]
fn every_picture_gets_its_text_into_the_file_of_its_ticket() {
    let base = Base::new();
    base.picture(DEC, 702180, "98765 — снимок.png", "Не удалось провести документ\nОбратитесь к администратору");
    base.picture(DEC, 702180, "98770 — пусто.png", "");
    base.picture(DEC, 702180, "98771 — битый.png", "БИТЫЙ:картинка повреждена");
    base.picture(NO_DATE, 5, "7 — письмо.jpg", "Здравствуйте");
    assert_eq!(base.read_all(&Eyes::new(&base)), went(4, 4, 4));
    let want = [
        shot("98765 — снимок.png", "Не удалось провести документ\nОбратитесь к администратору"),
        shot("98770 — пусто.png", ""),
        shot("98771 — битый.png", "БИТЫЙ:картинка повреждена"),
    ];
    assert_eq!(base.texts(DEC, 702180), file(DEC, 702180, &want));
    assert_eq!(base.texts(NO_DATE, 5), file(NO_DATE, 5, &[shot("7 — письмо.jpg", "Здравствуйте")]));
}

#[test]
fn a_picture_is_told_by_its_extension_in_any_case() {
    let base = Base::new();
    let names = ["1 — a.png", "2 — a.jpg", "3 — a.jpeg", "4 — a.jfif", "5 — a.bmp", "6 — a.gif", "7 — a.webp"];
    let loud =
        ["11 — a.PNG", "12 — a.Jpg", "13 — a.JPEG", "14 — a.JFIF", "15 — a.Bmp", "16 — a.GIF", "17 — a.WebP", "18 — Отчёт. Лист 1.png"];
    let all: BTreeSet<String> = names.iter().chain(&loud).map(|name| picture(DEC, 5, name)).collect();
    for name in &all {
        base.put(name, "текст");
    }
    let eyes = Eyes::new(&base);
    let got = base.read_all(&eyes);
    let asked: BTreeSet<String> = eyes.asked().into_iter().collect();
    assert_eq!(all.difference(&asked).collect::<Vec<_>>(), Vec::<&String>::new(), "эти картинки не прочитаны");
    assert_eq!(got, went(15, 15, 15));
}

#[test]
fn everything_else_in_the_base_is_neither_read_nor_counted_nor_changed() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "текст");
    let others = [
        // в папке заявки: документы, временные, без номера выгрузки, номер не помещается
        "files/2026-12/5/2 — договор.pdf",
        "files/2026-12/5/3 — a.svg",
        "files/2026-12/5/4 — png",
        "files/2026-12/5/6",
        "files/2026-12/5/7 — a.png_",
        "files/2026-12/5/8 — a.png.1a2b.tmp",
        "files/2026-12/5/моя картинка.png",
        "files/2026-12/5/9.png",
        "files/2026-12/5/10 a.png",
        "files/2026-12/5/11- a.png",
        "files/2026-12/5/99999999999 — a.png",
        // папка с именем картинки и вложенная папка
        "files/2026-12/5/12 — папка.png/13 — a.png",
        "files/2026-12/5/старое/14 — a.png",
        // не папка заявки
        "files/2026-12/0/16 — a.png",
        "files/2026-12/15 — a.png",
        "files/2026-12/мои снимки/16 — a.png",
        "files/2026-12/5 — копия/17 — a.png",
        "files/2026-12/+5/18 — a.png",
        "files/2026-12/-5/19 — a.png",
        "files/2026-12/99999999999/20 — a.png",
        // не папка месяца
        "files/21 — a.png",
        "files/2026/5/22 — a.png",
        "files/2026-1/5/23 — a.png",
        "files/2026-12 копия/5/24 — a.png",
        "files/архив/5/25 — a.png",
        // не files
        "files-lfs/2026-12/5/26 — a.png",
        "2026-12/5/27 — a.png",
        "tickets/2026-12/5 — Заявка 5.md",
        // чужое в texts
        "texts/заметка.md",
        "texts/2026-12/заметка.md",
        "texts/2026-12/6.md",
        "texts/архив/5.md",
    ];
    for name in others {
        base.put(name, "чужое");
    }
    base.make_old();
    let mut before = base.files();
    let eyes = Eyes::new(&base);
    let got = base.read_all(&eyes);
    assert_eq!(eyes.asked(), [picture(DEC, 5, "1 — a.png")], "прочитана только картинка заявки");
    assert_eq!(got, went(1, 1, 1));
    let mut after = base.files();
    assert!(after.remove(&texts(DEC, 5)).is_some(), "файл текстов записан");
    before.retain(|name, was| after.remove(name).as_ref() != Some(was));
    assert_eq!(before.into_keys().collect::<Vec<_>>(), Vec::<String>::new(), "эти файлы пропали или переписаны");
    assert_eq!(after.into_keys().collect::<Vec<_>>(), Vec::<String>::new(), "эти файлы лишние");
}

/// Ссылка ведёт куда угодно, в том числе вон из базы. В Windows без прав разработчика ссылку не создать.
#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    use std::os::unix::fs::symlink;
    let (base, outside) = (Base::new(), Base::new());
    outside.put("чужая.png", "чужое");
    outside.put("8/2 — a.png", "чужое");
    outside.put("2026-10/9/3 — a.png", "чужое");
    base.picture(DEC, 5, "1 — a.png", "текст");
    symlink(outside.at("чужая.png"), base.at(&picture(DEC, 5, "2 — ссылка.png"))).unwrap();
    symlink(outside.at("нет такой.png"), base.at(&picture(DEC, 5, "3 — в никуда.png"))).unwrap();
    symlink(outside.at("8"), base.at("files/2026-12/8")).unwrap();
    symlink(outside.at("2026-10"), base.at("files/2026-10")).unwrap();
    let eyes = Eyes::new(&base);
    let got = base.read_all(&eyes);
    assert_eq!(eyes.asked(), [picture(DEC, 5, "1 — a.png")]);
    assert_eq!(got, went(1, 1, 1), "ссылки не посчитаны");
    assert_eq!(base.names(), [picture(DEC, 5, "1 — a.png"), texts(DEC, 5)].into());
}

#[test]
fn a_ticket_without_pictures_gets_no_file() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "текст");
    base.picture(DEC, 6, "2 — договор.pdf", "не картинка");
    base.picture(NOV, 7, "3 — договор.pdf", "не картинка");
    fs::create_dir_all(base.at("files/2026-12/8")).unwrap();
    assert_eq!(base.read_all(&Eyes::new(&base)), went(1, 1, 1));
    let written: Vec<_> = base.names().into_iter().filter(|name| name.starts_with("texts/")).collect();
    assert_eq!(written, [texts(DEC, 5)]);
}

#[test]
fn without_the_base_or_its_files_there_is_nothing_to_do_and_no_trouble() {
    // для сравнения: та же база с картинкой — работа есть, а без распознавания — и беда
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "текст");
    let trouble = base.read_all(&Eyes::blind(&base, "нет распознавания"));
    assert_eq!(trouble, Outcome { problem: "нет распознавания".into(), ..went(1, 0, 0) });
    assert_eq!(base.read_all(&Eyes::new(&base)), went(1, 1, 1));
    // папки `files` нет: файл текстов остаётся как был
    fs::rename(base.at("files"), base.at("files-потом")).unwrap();
    let before = base.files();
    for eyes in [Eyes::new(&base), Eyes::blind(&base, "нет распознавания")] {
        assert_eq!(base.read_all(&eyes), Outcome::default(), "нет папки files");
        let nowhere = base.at("нет такой");
        assert_eq!(run(&nowhere, &[5], &eyes.reader, Budget::default(), &|| false), Outcome::default(), "нет базы");
        assert!(!nowhere.exists(), "папка базы не создана");
    }
    assert!(base.files() == before, "ничего не изменилось: {:?}", base.names());
}

// ---------- 2. что уже прочитано ----------

#[test]
fn a_picture_with_any_result_is_not_read_again() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — текст.png", "текст");
    base.picture(DEC, 5, "2 — пусто.png", "");
    base.picture(DEC, 5, "3 — битый.png", "БИТЫЙ:картинка повреждена");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(3, 3, 3));
    assert_eq!(eyes.asked().len(), 3);
    assert_eq!(base.read_all(&eyes), went(3, 3, 0), "второй раз читать нечего");
    assert_eq!(eyes.asked(), Vec::<String>::new());
}

/// Копия Проводника — с тем же номером и того же размера: у каждой своя запись, и вторым заходом они не меняются местами.
#[test]
fn two_pictures_of_one_number_and_size_keep_their_own_texts() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    base.picture(DEC, 5, "1 — a — копия.png", "другая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    let first = base.texts(DEC, 5);
    let both = parse(&first.clone().unwrap()).unwrap();
    for (name, text) in [("1 — a.png", "первая"), ("1 — a — копия.png", "другая")] {
        assert!(both.contains(&shot(name, text)), "{name}: {both:?}");
    }
    let times = base.files();
    assert_eq!(base.read_all(&eyes), went(2, 2, 0));
    assert_eq!((base.texts(DEC, 5), base.files()), (first, times), "без новостей файл тот же");
}

#[test]
fn a_picture_of_another_size_is_read_again_and_its_neighbours_are_not() {
    let base = Base::new();
    for (name, text) in [("1 — a.png", "первая"), ("2 — b.png", "вторая"), ("3 — c.png", "БИТЫЙ:не читается")]
    {
        base.picture(DEC, 5, name, text);
    }
    let eyes = Eyes::new(&base);
    base.read_all(&eyes);
    eyes.asked();
    base.picture(DEC, 5, "2 — b.png", "вторая, исправленная");
    base.picture(DEC, 5, "3 — c.png", "теперь читается");
    assert_eq!(base.read_all(&eyes), went(3, 3, 2));
    assert_eq!(eyes.asked(), [picture(DEC, 5, "2 — b.png"), picture(DEC, 5, "3 — c.png")]);
    let want = [shot("1 — a.png", "первая"), shot("2 — b.png", "вторая, исправленная"), shot("3 — c.png", "теперь читается")];
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &want));
}

#[test]
fn a_renamed_picture_is_not_read_again_but_its_name_in_the_file_is_new() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — было.png", "первая");
    base.picture(DEC, 5, "2 — b.png", "вторая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    eyes.asked();
    fs::rename(base.at(&picture(DEC, 5, "1 — было.png")), base.at(&picture(DEC, 5, "1 — стало.png"))).unwrap();
    assert_eq!(base.read_all(&eyes), went(2, 2, 0));
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &[shot("1 — стало.png", "первая"), shot("2 — b.png", "вторая")]));
}

#[test]
fn a_picture_that_is_gone_leaves_the_file_even_when_nothing_else_changed() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    base.picture(DEC, 5, "2 — b.png", "вторая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    eyes.asked();
    base.drop_picture(DEC, 5, "1 — a.png");
    assert_eq!(base.read_all(&eyes), went(1, 1, 0));
    assert_eq!(eyes.asked(), Vec::<String>::new(), "оставшаяся не читается заново");
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &[shot("2 — b.png", "вторая")]));
}

#[test]
fn when_all_pictures_are_gone_the_file_stays_without_pictures() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    base.picture(DEC, 5, "2 — договор.pdf", "не картинка");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(1, 1, 1));
    base.drop_picture(DEC, 5, "1 — a.png");
    assert_eq!(base.read_all(&eyes), went(0, 0, 0));
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &[]));
}

/// Выгрузка убирает опустевшую папку вложений заявки (`prune_files`): текстов её снимков в базе тоже больше нет.
#[test]
fn when_the_folder_of_the_ticket_is_gone_its_file_stays_without_pictures() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    base.picture(DEC, 6, "2 — b.png", "вторая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    fs::remove_dir_all(base.at("files/2026-12/5")).unwrap();
    assert_eq!(base.read_all(&eyes), went(1, 1, 0));
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &[]));
    assert_eq!(base.texts(DEC, 6), file(DEC, 6, &[shot("2 — b.png", "вторая")]), "соседняя заявка — как была");
}

/// Месяц убрали из `files` целиком — освободили место. Это не «вложения сняли с заявок»: прочитанное с них ещё пригодится.
#[test]
fn when_a_whole_month_is_gone_what_was_read_stays() {
    let base = Base::new();
    base.picture(NOV, 5, "1 — a.png", "первая");
    base.picture(DEC, 6, "2 — b.png", "вторая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    fs::remove_dir_all(base.at("files/2026-11")).unwrap();
    let before = base.files();
    assert_eq!(base.read_all(&eyes), went(1, 1, 0));
    assert_eq!(base.files(), before, "ни один файл не тронут");
    assert_eq!(base.texts(NOV, 5), file(NOV, 5, &[shot("1 — a.png", "первая")]));
}

/// Проводник делает «5 — a — копия.png»: номер у двух файлов один. Очередь не должна из-за этого читать и писать каждым заходом.
#[test]
fn two_files_with_one_number_do_not_keep_the_queue_busy_forever() {
    for (what, second) in [("копия того же размера", "текст"), ("другого размера", "совсем другой текст")]
    {
        let base = Base::new();
        base.picture(DEC, 5, "1 — a.png", "текст");
        base.picture(DEC, 5, "1 — a — копия.png", second);
        let eyes = Eyes::new(&base);
        let first = base.read_all(&eyes);
        assert_eq!((first.total, first.done), (2, 2), "{what}: обе разобраны");
        eyes.asked();
        base.make_old();
        let before = base.files();
        assert_eq!(base.read_all(&eyes), went(2, 2, 0), "{what}: второй заход");
        assert_eq!(eyes.asked(), Vec::<String>::new(), "{what}: читать нечего");
        assert!(base.files() == before, "{what}: файл переписан без новостей: {:?}", base.texts(DEC, 5));
    }
}

// ---------- 3. порядок ----------

#[test]
fn tickets_of_the_board_go_first_in_the_order_of_the_board() {
    let base = Base::new();
    base.picture(DEC, 40, "1 — a.png", "a");
    base.picture(NOV, 30, "2 — a.png", "a");
    base.picture(DEC, 20, "3 — a.png", "a");
    base.picture(NO_DATE, 10, "4 — a.png", "a");
    let eyes = Eyes::new(&base);
    // №999 на доске есть, а снимков у неё нет; повтор номера ничего не меняет
    assert_eq!(base.read(&[10, 999, 30, 10], &eyes, 1000), went(4, 4, 4));
    let order = [(NO_DATE, 10, "4 — a.png"), (NOV, 30, "2 — a.png"), (DEC, 40, "1 — a.png"), (DEC, 20, "3 — a.png")];
    assert_eq!(eyes.asked(), order.map(|(month, ticket, name)| picture(month, ticket, name)));
}

#[test]
fn then_the_newest_months_and_the_tickets_without_a_date_are_the_last() {
    let base = Base::new();
    for month in ["2025-12", NO_DATE, "2026-02", "2026-10", "2026-09"] {
        base.picture(month, 5, "1 — a.png", "a");
    }
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(5, 5, 5));
    assert_eq!(eyes.asked(), ["2026-10", "2026-09", "2026-02", "2025-12", NO_DATE].map(|month| picture(month, 5, "1 — a.png")));
}

#[test]
fn within_a_month_the_bigger_ticket_number_goes_first() {
    let base = Base::new();
    for ticket in [99, 1000, 7, 100, 9] {
        base.picture(DEC, ticket, "1 — a.png", "a");
    }
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(5, 5, 5));
    assert_eq!(eyes.asked(), [1000, 100, 99, 9, 7].map(|ticket| picture(DEC, ticket, "1 — a.png")), "по числу, а не по буквам");
}

#[test]
fn within_a_ticket_pictures_go_by_file_number() {
    let base = Base::new();
    for name in ["100 — a.png", "9 — я.png", "20 — b.png"] {
        base.picture(DEC, 5, name, name);
    }
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(3, 3, 3));
    assert_eq!(eyes.asked(), ["9 — я.png", "20 — b.png", "100 — a.png"].map(|name| picture(DEC, 5, name)));
}

#[test]
fn the_file_lists_pictures_by_file_number_whenever_they_were_read() {
    let base = Base::new();
    base.picture(DEC, 5, "20 — b.png", "двадцатая");
    let eyes = Eyes::new(&base);
    base.read_all(&eyes);
    base.picture(DEC, 5, "9 — a.png", "девятая");
    base.picture(DEC, 5, "100 — c.png", "сотая");
    assert_eq!(base.read_all(&eyes), went(3, 3, 2));
    let want = [shot("9 — a.png", "девятая"), shot("20 — b.png", "двадцатая"), shot("100 — c.png", "сотая")];
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &want));
}

// ---------- 4. сколько за заход ----------

/// Пять картинок двух заявок: №9 читается первой.
fn five() -> Base {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 9, "2 — b.png", "БИТЫЙ:не читается");
    base.picture(DEC, 9, "3 — c.png", "третья");
    base.picture(DEC, 8, "4 — d.png", "четвёртая");
    base.picture(DEC, 8, "5 — e.png", "пятая");
    base
}

/// Пути картинок `five` по порядку очереди.
fn all_five() -> Vec<String> {
    let of = |ticket: i32, names: &[&str]| names.iter().map(|name| picture(DEC, ticket, name)).collect::<Vec<_>>();
    [of(9, &["1 — a.png", "2 — b.png", "3 — c.png"]), of(8, &["4 — d.png", "5 — e.png"])].concat()
}

/// Файлы текстов `five`, когда прочитано всё.
fn five_done(base: &Base) {
    let nine = [shot("1 — a.png", "первая"), shot("2 — b.png", "БИТЫЙ:не читается"), shot("3 — c.png", "третья")];
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &nine));
    assert_eq!(base.texts(DEC, 8), file(DEC, 8, &[shot("4 — d.png", "четвёртая"), shot("5 — e.png", "пятая")]));
}

/// Прочитаны только две первые картинки `five` и записаны; заявку, до которой не дошли, не трогали.
fn two_of_five(base: &Base) {
    let nine = [shot("1 — a.png", "первая"), shot("2 — b.png", "БИТЫЙ:не читается")];
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &nine), "прочитанное записано");
    assert_eq!(base.texts(DEC, 8), None, "до этой заявки не дошли");
}

#[test]
fn a_call_reads_its_portion_and_the_next_calls_read_the_rest_once() {
    let base = five();
    let eyes = Eyes::new(&base);
    // битая — тоже прочитанная: в порции она считается
    assert_eq!(base.read(&[], &eyes, 2), went(5, 2, 2));
    two_of_five(&base);
    assert_eq!(base.read(&[], &eyes, 2), went(5, 4, 2), "готовые места в порции не занимают");
    assert_eq!(base.read(&[], &eyes, 2), went(5, 5, 1));
    assert_eq!(base.read(&[], &eyes, 2), went(5, 5, 0));
    assert_eq!(eyes.asked(), all_five(), "каждая прочитана один раз");
    five_done(&base);
}

#[test]
fn a_ticket_the_portion_did_not_reach_is_left_as_it_is() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 8, "2 — b.png", "вторая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    let old = base.texts(DEC, 8);
    base.picture(DEC, 9, "1 — a.png", "первая, другая");
    base.picture(DEC, 8, "2 — b.png", "вторая, другая");
    assert_eq!(base.read(&[], &eyes, 1), went(2, 1, 1), "у второй снимок уже другой, а текст прежний");
    assert_eq!(base.texts(DEC, 8), old, "прежний текст лежит, пока не прочитан новый");
    assert_eq!(base.read(&[], &eyes, 1), went(2, 2, 1));
    assert_eq!(base.texts(DEC, 8), file(DEC, 8, &[shot("2 — b.png", "вторая, другая")]));
}

#[test]
fn no_picture_is_begun_when_the_time_is_up() {
    const TIME: Duration = Duration::from_secs(1);
    let base = five();
    // вторая картинка читается дольше всего срока: сколько бы ни прошло до неё, после неё срок вышел
    let eyes = Eyes::with(&base, |name| {
        if name.ends_with("2 — b.png") {
            std::thread::sleep(TIME + Duration::from_millis(20));
        }
    });
    let got = run(&base.0, &[], &eyes.reader, Budget { pictures: 1000, time: TIME }, &|| false);
    assert_eq!(eyes.asked(), all_five()[..2], "после срока новых не начато");
    assert_eq!(got, went(5, 2, 2));
    two_of_five(&base);
    assert_eq!(base.read_all(&eyes), went(5, 5, 3));
    assert_eq!(eyes.asked(), all_five()[2..], "остальное — следующему заходу");
    five_done(&base);
}

#[test]
fn a_call_without_time_reads_nothing_but_counts() {
    let base = five();
    let eyes = Eyes::new(&base);
    assert_eq!(base.read(&[], &eyes, 1), went(5, 1, 1));
    eyes.asked();
    let got = run(&base.0, &[], &eyes.reader, Budget { pictures: 1000, time: Duration::ZERO }, &|| false);
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert_eq!(got, went(5, 1, 0));
}

#[test]
fn a_stop_in_the_middle_of_a_ticket_keeps_what_was_read() {
    let base = five();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let eyes = Eyes::with(&base, move |name| flag.store(name.ends_with("2 — b.png"), SeqCst));
    let budget = Budget { pictures: 1000, time: HOUR };
    let got = run(&base.0, &[], &eyes.reader, budget, &|| stop.load(SeqCst));
    assert_eq!(eyes.asked(), all_five()[..2], "после «хватит» ничего не читается");
    assert_eq!(got, went(5, 2, 2));
    two_of_five(&base);
    stop.store(false, SeqCst);
    assert_eq!(run(&base.0, &[], &eyes.reader, budget, &|| stop.load(SeqCst)), went(5, 5, 3));
    assert_eq!(eyes.asked(), all_five()[2..], "дважды ничего не прочитано");
    five_done(&base);
}

#[test]
fn a_call_stopped_before_it_began_reads_nothing() {
    let base = five();
    let eyes = Eyes::new(&base);
    let got = run(&base.0, &[], &eyes.reader, Budget { pictures: 1000, time: HOUR }, &|| true);
    assert_eq!((got.read, eyes.asked()), (0, vec![]));
    assert_eq!((base.texts(DEC, 9), base.texts(DEC, 8)), (None, None));
    // для сравнения: не остановили — прочитано всё
    assert_eq!(base.read_all(&eyes), went(5, 5, 5));
}

/// Заготовка уже хранит эти числа — проверка зелёная и до кода: она держит их от случайной правки.
#[test]
fn by_default_a_call_takes_three_hundred_pictures_or_a_minute() {
    let Budget { pictures, time } = Budget::default();
    assert_eq!((pictures, time), (300, Duration::from_secs(60)));
}

// ---------- 5. запись ----------

#[test]
fn the_file_of_a_ticket_is_written_once_after_its_last_picture() {
    let base = Base::new();
    for name in ["1 — a.png", "2 — b.png", "3 — c.png"] {
        base.picture(DEC, 5, name, name);
    }
    // что лежит на месте файла, когда читают каждую картинку
    let lying = Arc::new(Mutex::new(Vec::new()));
    let (seen, path) = (lying.clone(), base.at(&texts(DEC, 5)));
    let eyes = Eyes::with(&base, move |_| seen.lock().unwrap().push(fs::read_to_string(&path).ok()));
    assert_eq!(base.read_all(&eyes), went(3, 3, 3));
    assert_eq!(std::mem::take(&mut *lying.lock().unwrap()), [None, None, None], "файла ещё нет");
    // две новых, одна пропала, одна переименована: до последней картинки лежит прежний файл
    let old = base.texts(DEC, 5);
    assert!(old.is_some(), "файл записан");
    base.drop_picture(DEC, 5, "1 — a.png");
    fs::rename(base.at(&picture(DEC, 5, "2 — b.png")), base.at(&picture(DEC, 5, "2 — бэ.png"))).unwrap();
    base.picture(DEC, 5, "4 — d.png", "четвёртая");
    base.picture(DEC, 5, "5 — e.png", "пятая");
    assert_eq!(base.read_all(&eyes), went(4, 4, 2));
    assert_eq!(*lying.lock().unwrap(), [old.clone(), old], "прежний файл не тронут, пока не прочитано всё");
    let want =
        [shot("2 — бэ.png", "2 — b.png"), shot("3 — c.png", "3 — c.png"), shot("4 — d.png", "четвёртая"), shot("5 — e.png", "пятая")];
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &want));
}

/// Прежний файл не правится на месте: у обрыва записи (выключили ПК) он остаётся целым. Видно по второму имени того же файла.
#[test]
fn a_rewritten_file_replaces_the_old_one_and_leaves_no_temporary_files() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(1, 1, 1));
    let old = base.texts(DEC, 5);
    fs::hard_link(base.at(&texts(DEC, 5)), base.at("второе имя.md")).unwrap();
    base.picture(DEC, 5, "2 — b.png", "вторая");
    assert_eq!(base.read_all(&eyes), went(2, 2, 1));
    assert_eq!(fs::read_to_string(base.at("второе имя.md")).ok(), old, "прежний файл цел");
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &[shot("1 — a.png", "первая"), shot("2 — b.png", "вторая")]));
    let pictures = [picture(DEC, 5, "1 — a.png"), picture(DEC, 5, "2 — b.png")];
    assert_eq!(base.names(), pictures.into_iter().chain([texts(DEC, 5), "второе имя.md".into()]).collect());
}

#[test]
fn a_call_without_news_reads_and_writes_nothing() {
    let base = five();
    base.picture(NOV, 7, "6 — f.png", "шестая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(6, 6, 6));
    // у одной заявки снимков не осталось: и такой файл дальше не переписывается
    base.drop_picture(NOV, 7, "6 — f.png");
    assert_eq!(base.read_all(&eyes), went(5, 5, 0));
    assert_eq!(base.texts(NOV, 7), file(NOV, 7, &[]));
    eyes.asked();
    base.make_old();
    let before = base.files();
    for _ in 0..2 {
        assert_eq!(base.read(&[8, 7], &eyes, 1000), went(5, 5, 0));
    }
    assert_eq!(eyes.asked(), Vec::<String>::new());
    let after = base.files();
    let changed: Vec<_> = after.iter().filter(|(name, now)| before.get(*name) != Some(now)).map(|(name, _)| name).collect();
    assert_eq!(changed, Vec::<&String>::new(), "переписаны без новостей");
    assert_eq!(after.len(), before.len());
}

// ---------- 6. что лежит на месте файла ----------

#[test]
fn a_file_that_is_not_ours_is_left_alone_with_its_pictures() {
    let ours = format(&owner(DEC, 5), &[]);
    let alien = [
        ("заметка", "# Мои мысли\n\nпозвонить\n".to_string()),
        ("другая версия файла", ours.replace("format: 1", "format: 2")),
        ("файл другой программы", ours.replace("source: intraservice", "source: other")),
    ];
    for (what, text) in alien {
        assert_eq!(parse(&text), None, "{what}: образец проверки не наш");
        let base = Base::new();
        base.picture(DEC, 5, "1 — a.png", "первая");
        base.picture(DEC, 4, "2 — b.png", "вторая");
        base.put(&texts(DEC, 5), &text);
        let eyes = Eyes::new(&base);
        assert_eq!(base.read_all(&eyes), went(1, 1, 1), "{what}: её снимки не в счёт, соседняя заявка прочитана");
        assert_eq!(eyes.asked(), [picture(DEC, 4, "2 — b.png")], "{what}");
        assert_eq!(base.texts(DEC, 5), Some(text), "{what}: не тронут");
    }
}

#[test]
fn an_empty_file_after_a_crash_is_written_anew() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    base.put(&texts(DEC, 5), "");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(1, 1, 1));
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &[shot("1 — a.png", "первая")]));
}

#[test]
fn a_file_cut_in_the_middle_reads_only_the_pictures_it_lost() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая");
    base.picture(DEC, 5, "2 — b.png", "вторая");
    let whole = file(DEC, 5, &[shot("1 — a.png", "первая"), shot("2 — b.png", "вторая")]).unwrap();
    base.put(&texts(DEC, 5), whole.strip_suffix("рая\n").unwrap());
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 1));
    assert_eq!(eyes.asked(), [picture(DEC, 5, "2 — b.png")]);
    assert_eq!(base.texts(DEC, 5), Some(whole));
}

/// Git для Windows кладёт файлы с CRLF: из-за одного этого файл не переписывается, а с новостями пишется с LF.
#[test]
fn line_ends_of_git_are_no_news() {
    let base = Base::new();
    base.picture(DEC, 5, "1 — a.png", "первая\nстрока");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(1, 1, 1));
    eyes.asked();
    let windows = base.texts(DEC, 5).unwrap().replace('\n', "\r\n");
    base.put(&texts(DEC, 5), &windows);
    assert_eq!(base.read_all(&eyes), went(1, 1, 0));
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert_eq!(base.texts(DEC, 5), Some(windows), "файл как лежал");
    base.picture(DEC, 5, "2 — b.png", "вторая");
    assert_eq!(base.read_all(&eyes), went(2, 2, 1));
    let want = [shot("1 — a.png", "первая\nстрока"), shot("2 — b.png", "вторая")];
    assert_eq!(base.texts(DEC, 5), file(DEC, 5, &want), "с новостями — целиком с LF");
}

// ---------- 7. что ломается ----------

#[test]
fn a_broken_reader_ends_the_call_and_the_picture_is_tried_again() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 8, "2 — b.png", "вторая");
    base.picture(DEC, 8, "3 — c.png", "СБОЙ:распознавание Windows не отвечает");
    base.picture(DEC, 8, "4 — d.png", "четвёртая");
    base.picture(DEC, 7, "5 — e.png", "пятая");
    let eyes = Eyes::new(&base);
    let problem = "распознавание Windows не отвечает".to_string();
    assert_eq!(base.read_all(&eyes), Outcome { problem, ..went(5, 2, 2) });
    let pictures = [(9, "1 — a.png"), (8, "2 — b.png"), (8, "3 — c.png"), (8, "4 — d.png"), (7, "5 — e.png")];
    let pictures = pictures.map(|(ticket, name)| picture(DEC, ticket, name));
    assert_eq!(eyes.asked(), pictures[..3], "после сбоя ничего не читается");
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &[shot("1 — a.png", "первая")]));
    assert_eq!(base.texts(DEC, 8), file(DEC, 8, &[shot("2 — b.png", "вторая")]), "прочитанное до сбоя записано, сам снимок — нет");
    assert_eq!(base.texts(DEC, 7), None);
    // распознавание заработало
    base.picture(DEC, 8, "3 — c.png", "третья");
    assert_eq!(base.read_all(&eyes), went(5, 5, 3));
    assert_eq!(eyes.asked(), pictures[2..], "с того же снимка, готовые — не заново");
    let want = [shot("2 — b.png", "вторая"), shot("3 — c.png", "третья"), shot("4 — d.png", "четвёртая")];
    assert_eq!(base.texts(DEC, 8), file(DEC, 8, &want));
}

#[test]
fn a_reader_broken_from_the_first_picture_leaves_no_files() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "СБОЙ:не отвечает");
    let eyes = Eyes::new(&base);
    for _ in 0..2 {
        assert_eq!(base.read_all(&eyes), Outcome { problem: "не отвечает".into(), ..went(1, 0, 0) });
        assert_eq!(eyes.asked(), [picture(DEC, 9, "1 — a.png")], "каждый заход пробует её снова");
        assert_eq!(base.texts(DEC, 9), None, "писать нечего");
    }
}

#[test]
fn without_recognition_nothing_is_read_or_written_but_counted() {
    const WHY: &str = "Нет русского распознавания: поставьте его в параметрах Windows";
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 8, "2 — b.png", "вторая");
    base.picture(DEC, 8, "3 — было.png", "третья");
    assert_eq!(base.read_all(&Eyes::new(&base)), went(3, 3, 3));
    // новости всех видов: новая заявка, новая картинка, пропавшая, переименованная
    base.picture(DEC, 10, "4 — d.png", "четвёртая");
    base.picture(DEC, 9, "5 — e.png", "пятая");
    base.drop_picture(DEC, 8, "2 — b.png");
    fs::rename(base.at(&picture(DEC, 8, "3 — было.png")), base.at(&picture(DEC, 8, "3 — стало.png"))).unwrap();
    base.make_old();
    let before = base.files();
    let eyes = Eyes::blind(&base, WHY);
    assert_eq!(base.read_all(&eyes), Outcome { problem: WHY.into(), ..went(4, 2, 0) });
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert!(base.files() == before, "ни один файл не записан: {:?}", base.names());
}

#[test]
fn a_picture_that_vanished_on_the_way_does_not_stop_the_others() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 9, "2 — b.png", "вторая");
    base.picture(DEC, 9, "3 — c.png", "третья");
    base.picture(DEC, 8, "4 — d.png", "четвёртая");
    base.picture(DEC, 7, "5 — e.png", "пятая");
    let gone = [picture(DEC, 9, "2 — b.png"), picture(DEC, 8, "4 — d.png")];
    let paths = gone.clone().map(|name| base.at(&name));
    let eyes = Eyes::with(&base, move |name| {
        if name.ends_with("1 — a.png") {
            paths.iter().for_each(|path| fs::remove_file(path).unwrap());
        }
    });
    let got = base.read_all(&eyes);
    assert_eq!((got.done, got.read, got.problem.as_str()), (3, 3, ""));
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &[shot("1 — a.png", "первая"), shot("3 — c.png", "третья")]));
    assert_eq!(base.texts(DEC, 8), None, "единственный снимок заявки пропал — писать нечего");
    assert_eq!(base.texts(DEC, 7), file(DEC, 7, &[shot("5 — e.png", "пятая")]));
    eyes.asked();
    for name in &gone {
        base.put(name, "вернулась");
    }
    assert_eq!(base.read(&[], &Eyes::new(&base), 1000), went(5, 5, 2), "вернулись — прочитаны следующим заходом");
}

/// Настоящее чтение (`ocr::read`) о файле, что не открылся, говорит «чтение не работает»: одна запертая картинка иначе останавливала бы
/// очередь каждым заходом.
#[test]
fn a_picture_the_reader_could_not_open_does_not_stop_the_others() {
    let base = Base::new();
    for (ticket, name) in [(9, "1 — a.png"), (9, "2 — b.png"), (8, "4 — d.png")] {
        base.picture(DEC, ticket, name, "слова");
    }
    let locked = base.at(&picture(DEC, 9, "1 — a.png"));
    let read = move |path: &Path| {
        if path == locked {
            let _ = fs::remove_file(path);
            return Err(Failure::Reader("файл занят".into()));
        }
        Ok(vec!["слова".to_string()])
    };
    let reader = Reader { ready: Arc::new(|| Ok(())), read: Arc::new(read) };
    let got = run(&base.0, &[], &reader, Budget::default(), &|| false);
    assert_eq!((got.read, got.problem.as_str()), (2, ""), "остальные прочитаны");
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &[shot("2 — b.png", "слова")]));
    assert_eq!(base.texts(DEC, 8), file(DEC, 8, &[shot("4 — d.png", "слова")]));
}

/// Картинка, которую держит другая программа: на месте, а не открывается. На Linux от root занятый файл не устроить — вместо
/// него на то же имя ставится сокет: он есть, но открыть его нельзя. На Windows файл занят по-настоящему.
#[cfg(unix)]
struct Held {
    path: PathBuf,
    aside: PathBuf,
}

#[cfg(unix)]
impl Held {
    fn new(path: &Path, aside: &Path) -> Held {
        fs::rename(path, aside).unwrap();
        std::os::unix::net::UnixListener::bind(path).unwrap();
        assert!(path.exists() && fs::File::open(path).is_err(), "есть, но не открывается");
        Held { path: path.into(), aside: aside.into() }
    }
    fn release(self) {
        fs::remove_file(&self.path).unwrap();
        fs::rename(&self.aside, &self.path).unwrap();
    }
}

#[cfg(windows)]
struct Held(fs::File);

#[cfg(windows)]
impl Held {
    fn new(path: &Path, _aside: &Path) -> Held {
        use std::os::windows::fs::OpenOptionsExt;
        let held = Held(fs::File::options().read(true).share_mode(0).open(path).unwrap());
        assert!(path.exists() && fs::File::open(path).is_err(), "есть, но не открывается");
        held
    }
    fn release(self) {
        drop(self.0);
    }
}

#[test]
fn a_picture_held_by_another_program_waits_for_the_next_call() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 9, "2 — b.png", "вторая");
    base.picture(DEC, 9, "3 — c.png", "третья");
    let held = Arc::new(Mutex::new(None));
    let (hold, path, aside) = (held.clone(), base.at(&picture(DEC, 9, "2 — b.png")), base.at("в стороне"));
    let eyes = Eyes::with(&base, move |name| {
        if name.ends_with("1 — a.png") {
            *hold.lock().unwrap() = Some(Held::new(&path, &aside));
        }
    });
    let got = base.read_all(&eyes);
    assert_eq!((got.done, got.read, got.problem.as_str()), (2, 2, ""));
    let want = [shot("1 — a.png", "первая"), shot("3 — c.png", "третья")];
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &want), "занятая не записана ни текстом, ни ошибкой");
    held.lock().unwrap().take().expect("картинку держали").release();
    eyes.asked();
    assert_eq!(base.read_all(&eyes), went(3, 3, 1));
    assert_eq!(eyes.asked(), [picture(DEC, 9, "2 — b.png")]);
    let want = [shot("1 — a.png", "первая"), shot("2 — b.png", "вторая"), shot("3 — c.png", "третья")];
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &want));
}

/// Файл текстов, что не прочитался (держит антивирус, моргнула сеть), — это не «пусто»: записать поверх значило бы потерять прочитанное.
#[test]
fn a_texts_file_that_cannot_be_opened_is_left_alone() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(DEC, 8, "2 — b.png", "вторая");
    let eyes = Eyes::new(&base);
    assert_eq!(base.read_all(&eyes), went(2, 2, 2));
    eyes.asked();
    base.picture(DEC, 9, "3 — c.png", "третья");
    let before = base.texts(DEC, 9);
    let held = Held::new(&base.at(&texts(DEC, 9)), &base.at("в стороне"));
    assert_eq!(base.read_all(&eyes), went(1, 1, 0), "заявки, чей файл заперт, как будто нет");
    assert_eq!(eyes.asked(), Vec::<String>::new());
    held.release();
    assert_eq!(base.texts(DEC, 9), before, "прежнее на месте");
    assert_eq!(base.read_all(&eyes), went(3, 3, 1), "отпустили — дочитана");
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &[shot("1 — a.png", "первая"), shot("3 — c.png", "третья")]));
}

// ---------- 8. диск ----------

/// Папку без записи от root не устроить: вместо неё на месте папки месяца лежит файл — в неё так же ничего не записать.
#[test]
fn a_file_that_cannot_be_written_ends_the_call_with_its_path() {
    let base = Base::new();
    base.picture(DEC, 9, "1 — a.png", "первая");
    base.picture(NOV, 8, "2 — b.png", "вторая");
    base.picture("2026-10", 7, "3 — c.png", "третья");
    base.put("texts/2026-11", "файл на месте папки");
    let eyes = Eyes::new(&base);
    let got = base.read_all(&eyes);
    let problem = got.problem.replace('\\', "/");
    assert!(problem.contains("texts/2026-11"), "в сообщении — куда не записалось: «{problem}»");
    assert_eq!((got.total, got.done), (3, 1), "не записанное не сделано");
    assert!(!eyes.asked().contains(&picture("2026-10", 7, "3 — c.png")), "дальше не читаем: записать, может быть, тоже не выйдет");
    assert_eq!(base.texts(DEC, 9), file(DEC, 9, &[shot("1 — a.png", "первая")]), "что записалось раньше, лежит");
    assert_eq!(fs::read_to_string(base.at("texts/2026-11")).unwrap(), "файл на месте папки");
    // место освободилось — остальное дочитано
    fs::remove_file(base.at("texts/2026-11")).unwrap();
    assert_eq!(base.read_all(&eyes), went(3, 3, 2));
}

// ---------- 10. большая база ----------

/// Пять тысяч готовых снимков полутора тысяч заявок: заход без новостей ничего не читает и быстр. Срок — с большим запасом:
/// ловит обход, что растёт как квадрат, а не медленную машину.
#[test]
fn a_big_base_that_is_done_costs_no_reading_and_little_time() {
    let base = Base::new();
    let mut number = 0;
    for ticket in 1..=1500 {
        let month = format!("2026-{:02}", ticket % 12 + 1);
        let shots: Vec<Shot> = (0..if ticket <= 500 { 4 } else { 3 })
            .map(|_| {
                number += 1;
                let (name, text) = (format!("{number} — снимок экрана.png"), format!("Ошибка {number}\nОбратитесь к администратору"));
                base.picture(&month, ticket, &name, &text);
                shot(&name, &text)
            })
            .collect();
        base.put(&texts(&month, ticket), &format(&owner(&month, ticket), &shots));
    }
    assert_eq!(number, 5000);
    let eyes = Eyes::new(&base);
    let board: Vec<i32> = (1..=60).collect();
    let start = Instant::now();
    let got = base.read(&board, &eyes, 300);
    let took = start.elapsed();
    assert_eq!(got, went(5000, 5000, 0));
    assert_eq!(eyes.asked(), Vec::<String>::new());
    assert!(took < Duration::from_secs(20), "заход без новостей: {took:?}");
    println!("обход большой базы: {took:?}");
}
