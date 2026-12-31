//! Новый exe на место прежнего (1.22.0): скачать, сверить с суммой выпуска, прежний отложить рядом. Начинает только нажатие (`app/update.rs`).
//! На месте всегда целая программа: новая встаёт, только когда скачана вся и сошлась. Одно исключение — питание пропало между двумя
//! переименованиями: тогда программа лежит рядом, под именем «….old».

use super::sha256::Sha256;
use super::{Exe, NO_ANSWER};
use crate::intraservice::{agent, redact};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

/// Откуда качать; проверки — со своего сервера.
pub const SITE: &str = "https://github.com";

/// Сколько ждём файл целиком: 22 МБ и по медленной сети успеют.
const LOAD_TIME: Duration = Duration::from_secs(15 * 60);
/// GitHub отдаёт файлы с другого адреса; дальше стольких переходов не идём.
const HOPS: usize = 5;

const WRONG: &str = "скачанный файл не сошёлся с выпуском";
const STOPPED: &str = "остановлено";

/// Почему не вышло с сетью — словами и причиной: по ней видно, прокси это, сертификат или обрыв. Подписанный адрес хранилища в них не нужен.
fn told_by(words: &str, why: &dyn std::fmt::Display) -> String {
    format!("{words}: {}", redact(&why.to_string(), &[]))
}

/// Файл рядом с программой: «TicketBoard.exe.new», «TicketBoard.exe.old».
fn beside(running: &Path, end: &str) -> PathBuf {
    let mut name = OsString::from(running);
    name.push(end);
    name.into()
}

/// Скачать новый exe рядом с работающим, сверить и поставить на его место. Прежний остаётся рядом — «….old». `told` — сколько байт уже есть.
pub fn install(site: &str, exe: &Exe, running: &Path, stop: &AtomicBool, told: &mut dyn FnMut(u64)) -> Result<(), String> {
    let new = beside(running, ".new");
    let done = load(site, exe, &new, stop, told).and_then(|()| swap(running, &new));
    if done.is_err() {
        // половина файла не нужна; не убралась — её перепишет следующая попытка
        let _ = fs::remove_file(&new);
    }
    done
}

fn load(site: &str, exe: &Exe, to: &Path, stop: &AtomicBool, told: &mut dyn FnMut(u64)) -> Result<(), String> {
    let unwritten = |e: std::io::Error| format!("не записать в папку программы: {e}");
    let mut answer = ask(site, exe)?;
    // что бы под этим именем ни лежало, пишем в свой новый файл: у чужого остались бы его хозяин и права
    match fs::remove_file(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(unwritten(e)),
        _ => {}
    }
    let mut file = File::create_new(to).map_err(unwritten)?;
    // байтом больше обещанного — уже видно, что файл не тот; ureq отказывает на ровно `limit`
    let mut body = answer.body_mut().with_config().limit(exe.size + 2).reader();
    let (mut sum, mut got, mut piece) = (Sha256::default(), 0, vec![0; 64 * 1024]);
    loop {
        let n = body.read(&mut piece).map_err(|e| told_by("связь с GitHub оборвалась", &e))?;
        // после чтения: остановить могли, пока его ждали
        if stop.load(SeqCst) {
            return Err(STOPPED.into());
        }
        if n == 0 {
            break;
        }
        got += n as u64;
        if got > exe.size {
            return Err(WRONG.into());
        }
        file.write_all(&piece[..n]).map_err(unwritten)?;
        sum.update(&piece[..n]);
        told(got);
    }
    if got != exe.size || sum.finish() != exe.sum {
        return Err(WRONG.into());
    }
    file.sync_all().map_err(unwritten)
}

/// Ответ с файлом: за переадресацией — только к GitHub.
fn ask(site: &str, exe: &Exe) -> Result<ureq::http::Response<ureq::Body>, String> {
    let agent = agent(LOAD_TIME, false);
    let mut url = format!("{site}{}", exe.path);
    for _ in 0..=HOPS {
        let answer = agent.get(&url).header("User-Agent", "TicketBoard").call().map_err(|e| told_by(NO_ANSWER, &e))?;
        match answer.status().as_u16() {
            200 => return Ok(answer),
            301 | 302 | 303 | 307 | 308 => {}
            code => return Err(format!("GitHub отказал: HTTP {code}")),
        }
        let next = answer.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default();
        if !trusted(site, next) {
            return Err("GitHub отправил за файлом на чужой адрес".into());
        }
        url = next.to_string();
    }
    Err("GitHub не отдаёт файл: слишком много переадресаций".into())
}

/// Свой ли это адрес: тот же сайт или хранилище файлов GitHub, и только по https.
pub fn trusted(site: &str, url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|rest| rest.split('/').next()).unwrap_or_default();
    let plain = host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'));
    url.starts_with(&format!("{site}/")) || plain && host.ends_with(".githubusercontent.com")
}

/// Поставить `new` на место `running`. Работающий exe Windows удалить не даст, а переименовать — даёт. Не вышло — всё как было.
pub fn swap(running: &Path, new: &Path) -> Result<(), String> {
    let old = beside(running, ".old");
    fs::rename(running, &old).map_err(|e| format!("прежний файл не отложить: {e}"))?;
    fs::rename(new, running).map_err(|e| match fs::rename(&old, running) {
        Ok(()) => format!("новый файл не встал на место: {e}"),
        Err(_) => format!("новый файл не встал на место: {e}. Программа осталась под именем {}", old.display()),
    })
}
