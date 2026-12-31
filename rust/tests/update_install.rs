//! «Обновить» (1.22.0, docs/HISTORY.md «1.22.0»): exe выпуска из ответа GitHub, скачать и сверить, поставить на место работающего. Главное:
//! что бы ни случилось, под именем программы лежит целый exe. Окно — `update_window.rs`.

mod common;

use common::{Reply, serve_paths};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use ticketboard::update::install::{install, swap, trusted};
use ticketboard::update::sha256::Sha256;
use ticketboard::update::{Exe, newer};

const FILE: &str = "/Ignatii1/TechSupportTicketManager/releases/download/v1.12.0/TicketBoard.exe";

fn hex(sum: [u8; 32]) -> String {
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

fn sum_of(bytes: &[u8]) -> [u8; 32] {
    let mut sum = Sha256::default();
    sum.update(bytes);
    sum.finish()
}

fn exe_of(bytes: &[u8]) -> Exe {
    Exe { path: FILE.into(), size: bytes.len() as u64, sum: sum_of(bytes) }
}

// ---------- сумма ----------

#[test]
fn the_sums_are_those_of_the_standard() {
    // FIPS 180-4, примеры NIST; последний — миллион «a»
    let rows = [
        (Vec::new(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        (b"abc".to_vec(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq".to_vec(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (vec![b'a'; 1_000_000], "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"),
    ];
    for (bytes, sum) in rows {
        assert_eq!(hex(sum_of(&bytes)), sum, "{} байт", bytes.len());
    }
}

/// Файл приходит кусками как попало: сумма от их границ не зависит.
#[test]
fn the_sum_does_not_depend_on_the_pieces() {
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
    for length in [0, 1, 55, 56, 57, 63, 64, 65, 119, 120, 128, 1000] {
        let whole = sum_of(&bytes[..length]);
        for piece in [1, 3, 64, 100] {
            let mut sum = Sha256::default();
            bytes[..length].chunks(piece).for_each(|part| sum.update(part));
            assert_eq!(sum.finish(), whole, "{length} байт по {piece}");
        }
    }
}

// ---------- exe выпуска ----------

fn release(asset: Value) -> String {
    let page = "https://github.com/Ignatii1/TechSupportTicketManager/releases/tag/v1.12.0";
    json!({"tag_name": "v1.12.0", "html_url": page, "assets": [{"name": "notes.txt", "size": 1}, asset]}).to_string()
}

fn asset() -> Value {
    json!({"name": "TicketBoard.exe", "size": 22171136, "digest": format!("sha256:{}", "f0a1".repeat(16)),
        "browser_download_url": format!("https://github.com{FILE}")})
}

fn exe(asset: Value) -> Option<Exe> {
    newer(&release(asset), "1.11.0").expect("выпуск есть и без годного файла: остаётся его страница").exe
}

#[test]
fn the_file_of_the_release_is_taken_with_its_size_and_sum() {
    assert_eq!(exe(asset()), Some(Exe { path: FILE.into(), size: 22_171_136, sum: [[0xf0, 0xa1]; 16].concat().try_into().unwrap() }));
}

#[test]
fn a_file_described_wrong_is_not_offered() {
    let with = |name: &str, value: Value| {
        let mut asset = asset();
        asset[name] = value;
        asset
    };
    let sum = "0a".repeat(32);
    let rows = [
        with("name", json!("TicketBoard-debug.exe")),
        with("size", json!(0)),
        with("size", json!(100 * 1024 * 1024 + 1)),
        with("size", json!("22171136")),
        with("digest", Value::Null),
        with("digest", json!(sum)),
        with("digest", json!(format!("sha512:{sum}"))),
        with("digest", json!(format!("sha256:{}", &sum[1..]))),
        with("digest", json!(format!("sha256:{sum}0a"))),
        with("digest", json!(format!("sha256:{}g", &sum[1..]))),
        with("browser_download_url", json!(format!("https://github.com.evil.example{FILE}"))),
        with("browser_download_url", json!(format!("http://github.com{FILE}"))),
        with("browser_download_url", json!(format!("https://github.com{}", FILE.replace("v1.12.0", "v1.11.0")))),
        with("browser_download_url", Value::Null),
    ];
    for asset in rows {
        assert_eq!(exe(asset.clone()), None, "{asset}");
    }
    assert!(exe(with("size", json!(100 * 1024 * 1024))).is_some(), "предел — включительно");
}

#[test]
fn a_file_comes_only_from_github() {
    let site = "https://github.com";
    for good in ["https://github.com/a/b", "https://release-assets.githubusercontent.com/x?y=1", "https://objects.githubusercontent.com/"] {
        assert!(trusted(site, good), "{good}");
    }
    for bad in [
        "",
        "/a/b",
        "http://release-assets.githubusercontent.com/x",
        "https://githubusercontent.com/x",
        "https://evilgithubusercontent.com/x",
        "https://release-assets.githubusercontent.com.evil.example/x",
        "https://evil.example/release-assets.githubusercontent.com/",
        "https://evil.example?.githubusercontent.com/",
        "https://me@release-assets.githubusercontent.com/x",
        "https://evil.example:1@a.githubusercontent.com/x",
        "https://github.com.evil.example/a",
        "https://github.comx/a",
    ] {
        assert!(!trusted(site, bad), "{bad}");
    }
}

// ---------- скачать и поставить ----------

/// Папка программы: работающий exe — слова «прежняя».
struct Place {
    exe: PathBuf,
}

impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("tb-rs-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("TicketBoard.exe"), "прежняя").unwrap();
        Place { exe: dir.join("TicketBoard.exe") }
    }

    /// Файлы папки: имя и что в них.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut all: Vec<_> = fs::read_dir(self.exe.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap()))
            .collect();
        all.sort();
        all
    }

    fn untouched(&self) -> bool {
        self.files() == [("TicketBoard.exe".to_string(), "прежняя".as_bytes().to_vec())]
    }
}

fn served(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> String {
    serve_paths(answer).0.trim_end_matches('/').to_string()
}

fn file(bytes: &[u8]) -> Reply {
    Reply::new(200, "application/octet-stream", bytes)
}

fn bytes(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 253) as u8).collect()
}

fn run(site: &str, exe: &Exe, place: &Place) -> Result<(), String> {
    install(site, exe, &place.exe, &AtomicBool::new(false), &mut |_| {})
}

#[test]
fn the_new_one_stands_in_place_and_the_former_beside() {
    let new = bytes(200_000);
    let sent = new.clone();
    let (site, seen) = serve_paths(move |_| file(&sent));
    let place = Place::new("good");
    fs::write(place.exe.with_file_name("TicketBoard.exe.old"), "позапрошлая").unwrap();
    let mut told = Vec::new();
    install(site.trim_end_matches('/'), &exe_of(&new), &place.exe, &AtomicBool::new(false), &mut |got| told.push(got)).unwrap();
    let expected = [("TicketBoard.exe".to_string(), new), ("TicketBoard.exe.old".to_string(), "прежняя".as_bytes().to_vec())];
    assert!(
        place.files() == expected,
        "новая — на месте, прежняя — рядом: {:?}",
        place.files().iter().map(|f| (&f.0, f.1.len())).collect::<Vec<_>>()
    );
    assert_eq!(*seen.lock().unwrap(), [FILE], "один запрос, и тот — за файлом");
    assert!(told.is_sorted() && told.last() == Some(&200_000), "сказано, сколько скачано: {told:?}");
}

#[test]
fn a_file_that_is_not_the_one_leaves_everything_as_it_was() {
    let good = bytes(100_000);
    let mut other = good.clone();
    other[50_000] ^= 1;
    let exe = exe_of(&good);
    let longer = [&good[..], b"x"].concat();
    let endless = bytes(3_000_000);
    for (name, sent) in
        [("one byte", other), ("shorter", good[..99_999].to_vec()), ("longer", longer), ("much longer", endless), ("empty", Vec::new())]
    {
        let place = Place::new(&name.replace(' ', "-"));
        let site = served(move |_| file(&sent));
        assert_eq!(run(&site, &exe, &place), Err("скачанный файл не сошёлся с выпуском".into()), "{name}");
        assert!(place.untouched(), "{name}");
    }
}

#[test]
fn a_broken_connection_and_a_refusal_are_said() {
    let good = bytes(100_000);
    let exe = exe_of(&good);
    let place = Place::new("broken");
    let site = served(move |_| Reply { sent: Some(40_000), hang_up: true, ..file(&good) });
    let said = run(&site, &exe, &place).unwrap_err();
    assert!(said.starts_with("связь с GitHub оборвалась: "), "{said}");
    assert!(place.untouched());
    let site = served(|_| Reply::new(404, "text/plain", "нет"));
    assert_eq!(run(&site, &exe, &place), Err("GitHub отказал: HTTP 404".into()));
    let said = run("http://127.0.0.1:9", &exe, &place).unwrap_err();
    assert!(said.starts_with("нет ответа от GitHub: ") && !said.contains("http"), "{said}");
    assert!(place.untouched());
}

#[test]
fn a_redirect_is_followed_only_to_a_place_of_github() {
    let good = bytes(1000);
    let exe = exe_of(&good);
    let moved = |to: &str| Reply { location: Some(to.into()), ..Reply::new(302, "text/plain", "") };
    // тот же сайт: полный адрес он узнаёт сам
    let place = Place::new("moved");
    let sent = good.clone();
    let address = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let own = address.clone();
    let site =
        served(move |request| if request.contains("/stored/") { file(&sent) } else { moved(&format!("{}/stored/1", own.lock().unwrap())) });
    *address.lock().unwrap() = site.clone();
    run(&site, &exe, &place).unwrap();
    assert_eq!(fs::read(&place.exe).unwrap(), good);

    let place = Place::new("moved-away");
    let site = served(move |_| moved("https://evil.example/TicketBoard.exe"));
    assert_eq!(run(&site, &exe, &place), Err("GitHub отправил за файлом на чужой адрес".into()));
    let site = served(|_| Reply::new(302, "text/plain", ""));
    assert_eq!(run(&site, &exe, &place), Err("GitHub отправил за файлом на чужой адрес".into()), "адреса нет");
    // по кругу
    let address = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let own = address.clone();
    let (site, seen) = serve_paths(move |_| moved(&format!("{}/again", own.lock().unwrap())));
    let site = site.trim_end_matches('/').to_string();
    *address.lock().unwrap() = site.clone();
    assert_eq!(run(&site, &exe, &place), Err("GitHub не отдаёт файл: слишком много переадресаций".into()));
    assert_eq!(seen.lock().unwrap().len(), 6, "пять переходов — и хватит");
    assert!(place.untouched());
}

#[test]
fn a_stopped_one_leaves_everything_as_it_was() {
    let good = bytes(500_000);
    let exe = exe_of(&good);
    let site = served(move |_| file(&good));
    let place = Place::new("stopped");
    let stop = AtomicBool::new(false);
    let done = install(&site, &exe, &place.exe, &stop, &mut |_| stop.store(true, SeqCst));
    assert_eq!(done, Err("остановлено".into()));
    assert!(place.untouched());
    // остановили на последнем куске: скачано всё, но не поставлено
    let stop = AtomicBool::new(false);
    let done = install(&site, &exe, &place.exe, &stop, &mut |got| stop.store(got == exe.size, SeqCst));
    assert_eq!(done, Err("остановлено".into()));
    assert!(place.untouched());
}

/// Под именем скачанного мог уже лежать чужой файл: скачанное пишется в новый, а не поверх, — иначе хозяин чужого остался бы хозяином программы.
#[test]
fn a_file_planted_beside_is_not_written_over() {
    let good = bytes(1000);
    let sent = good.clone();
    let site = served(move |_| file(&sent));
    let place = Place::new("planted");
    let other = place.exe.with_file_name("чужой");
    fs::write(&other, "чужое").unwrap();
    fs::hard_link(&other, place.exe.with_file_name("TicketBoard.exe.new")).unwrap();
    run(&site, &exe_of(&good), &place).unwrap();
    assert_eq!(fs::read(&place.exe).unwrap(), good);
    assert_eq!(fs::read(&other).unwrap(), "чужое".as_bytes(), "в чужой файл ничего не попало");
}

/// Остановили, пока ждали следующего куска: пришедший уже не пишется.
#[test]
fn a_piece_that_comes_after_the_stop_is_not_taken() {
    use std::io::{Read, Write};
    let good = bytes(10_000);
    let exe = exe_of(&good);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0; 1024];
        let _ = stream.read(&mut head).unwrap();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", good.len()).unwrap();
        stream.write_all(&good[..5_000]).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !stopped.load(SeqCst) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = stream.write_all(&good[5_000..]);
    });
    let place = Place::new("late-piece");
    let mut told = Vec::new();
    let waiting = stop.clone();
    let done = install(&site, &exe, &place.exe, &stop, &mut |got| {
        told.push(got);
        if got == 5_000 {
            // поток уже ждёт следующего куска
            let waiting = waiting.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                waiting.store(true, SeqCst);
            });
        }
    });
    server.join().unwrap();
    assert_eq!(done, Err("остановлено".into()));
    assert_eq!(told.last(), Some(&5_000), "после остановки не взято ничего: {told:?}");
    assert!(place.untouched());
}

#[test]
fn a_folder_that_takes_no_files_is_named() {
    let good = bytes(1000);
    let exe = exe_of(&good);
    let site = served(move |_| file(&good));
    let place = Place::new("no-room");
    // на месте нового файла — папка: файла там не создать никому, и root'у тоже
    fs::create_dir(place.exe.with_file_name("TicketBoard.exe.new")).unwrap();
    let said = run(&site, &exe, &place).unwrap_err();
    assert!(said.starts_with("не записать в папку программы: "), "{said}");
    assert_eq!(fs::read(&place.exe).unwrap(), "прежняя".as_bytes());
}

#[test]
fn a_swap_that_fails_halfway_is_taken_back() {
    let place = Place::new("halfway");
    // нового файла нет: прежний уже отложен, а поставить нечего
    let said = swap(&place.exe, &place.exe.with_file_name("нет такого")).unwrap_err();
    assert!(said.starts_with("новый файл не встал на место: ") && !said.contains("под именем"), "{said}");
    assert!(place.untouched(), "прежний вернулся на место");
    // отложить некуда: под этим именем папка, и не пустая
    let old = place.exe.with_file_name("TicketBoard.exe.old");
    fs::create_dir_all(old.join("занято")).unwrap();
    let new = place.exe.with_file_name("TicketBoard.exe.new");
    fs::write(&new, "новая").unwrap();
    let said = swap(&place.exe, &new).unwrap_err();
    assert!(said.starts_with("прежний файл не отложить: "), "{said}");
    assert_eq!(fs::read(&place.exe).unwrap(), "прежняя".as_bytes());
}

/// То, ради чего прежний переименовывают, а не удаляют: в Windows файл работающей программы занят. Работающая — эта же проверка, запущенная
/// под именем программы и ждущая, пока её не отпустят.
#[test]
fn a_running_program_is_replaced() {
    if std::env::var_os("TB_RUNNING").is_some() {
        println!("работаю");
        let _ = std::io::stdin().read_line(&mut String::new());
        return;
    }
    let place = Place::new("running");
    fs::copy(std::env::current_exe().unwrap(), &place.exe).unwrap();
    let mut running = Command::new(&place.exe)
        .args(["--exact", "a_running_program_is_replaced", "--nocapture"])
        .env("TB_RUNNING", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = std::io::BufReader::new(running.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("работаю") {
        line.clear();
        assert!(std::io::BufRead::read_line(&mut said, &mut line).unwrap() > 0, "проверка сама: программа запустилась");
    }
    let new = place.exe.with_file_name("TicketBoard.exe.new");
    fs::write(&new, "новая").unwrap();
    let done = swap(&place.exe, &new);
    let alive = running.try_wait().unwrap().is_none();
    drop(running.stdin.take());
    let ended = running.wait().unwrap();
    done.unwrap();
    assert!(alive && ended.success(), "работающая доработала как ни в чём не бывало");
    assert_eq!(fs::read(&place.exe).unwrap(), "новая".as_bytes());
}
