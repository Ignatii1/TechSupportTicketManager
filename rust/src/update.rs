//! Вышла ли новая версия (1.11.0): один вопрос GitHub без единого слова о пользователе. Показывает `app/update.rs`.
//! Наружу выходит только «есть версия новее и вот её страница» в нашем репозитории; чужой адрес не откроется, а в тексте
//! ошибки нет слов ответа (он идёт в errors.log). Поставить её (1.22.0) — `install`.

pub mod install;
pub mod sha256;

use crate::intraservice::{Date, agent};
use serde_json::Value;
use std::time::Duration;

/// Сколько ждём ответ целиком: от соединения до последнего байта.
pub const ANSWER_TIME: Duration = Duration::from_secs(10);

/// Репозиторий выпусков: и в запросе, и в единственном годном адресе страницы.
const REPO: &str = "Ignatii1/TechSupportTicketManager";

/// Больше ответ о выпуске не бывает: дальше не читаем.
const BODY_BYTES: u64 = 256 * 1024;

/// Больше файл выпуска не бывает (сборка держит 25 МБ, `rust.yml`).
const EXE_BYTES: u64 = 100 * 1024 * 1024;

const NO_ANSWER: &str = "нет ответа от GitHub";

/// Последний выпуск: «1.12.0» и его страница.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    /// Её exe; None — в ответе его нет или он описан не так: поставить нечего, остаётся страница.
    pub exe: Option<Exe>,
}

/// Файл выпуска, каким его назвал GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exe {
    /// Путь от `install::SITE`.
    pub path: String,
    pub size: u64,
    /// SHA-256.
    pub sum: [u8; 32],
}

/// Выпуск из ответа GitHub, если он новее `current`.
pub fn newer(body: &str, current: &str) -> Option<Release> {
    let answer: Value = serde_json::from_str(body).ok()?;
    release(&answer, current)
}

fn release(answer: &Value, current: &str) -> Option<Release> {
    if answer["draft"] == true || answer["prerelease"] == true {
        return None;
    }
    let tag = answer["tag_name"].as_str()?;
    let version = tag.strip_prefix('v')?;
    // адрес программа отдаст Windows: только равенство целиком, без разбора и «начинается с»
    let url = format!("https://github.com/{REPO}/releases/tag/{tag}");
    let good = numbers(version)? > numbers(current)? && answer["html_url"].as_str() == Some(url.as_str());
    good.then(|| Release { version: version.into(), url, exe: exe(answer, tag) })
}

/// `TicketBoard.exe` выпуска: адрес — равенство целиком, как у страницы; без суммы ставить нечего — сверить не с чем.
fn exe(answer: &Value, tag: &str) -> Option<Exe> {
    const NAME: &str = "TicketBoard.exe";
    let file = answer["assets"].as_array()?.iter().find(|a| a["name"] == NAME)?;
    let path = format!("/{REPO}/releases/download/{tag}/{NAME}");
    let size = file["size"].as_u64().filter(|size| (1..=EXE_BYTES).contains(size))?;
    let sum = sum(file["digest"].as_str()?.strip_prefix("sha256:")?)?;
    (file["browser_download_url"].as_str()? == format!("{}{path}", install::SITE)).then_some(Exe { path, size, sum })
}

/// 64 шестнадцатеричные цифры.
fn sum(digits: &str) -> Option<[u8; 32]> {
    let (pairs, []) = digits.as_bytes().as_chunks::<2>() else { return None };
    let digit = |b: u8| char::from(b).to_digit(16);
    let byte = |pair: &[u8; 2]| u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok();
    pairs.iter().map(byte).collect::<Option<Vec<u8>>>()?.try_into().ok()
}

/// «1.12.0» → три числа. Цифры проверяем сами: `parse` берёт и «+1».
fn numbers(version: &str) -> Option<[u64; 3]> {
    let part = |p: &str| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok()).flatten();
    version.split('.').map(part).collect::<Option<Vec<u64>>>()?.try_into().ok()
}

/// Спросить `api` (боевой — `https://api.github.com`).
pub fn check(api: &str, current: &str) -> Result<Option<Release>, String> {
    check_within(api, current, ANSWER_TIME)
}

/// То же за `limit`: сокращают срок только проверки.
pub fn check_within(api: &str, current: &str, limit: Duration) -> Result<Option<Release>, String> {
    // ponytail: напрямую (как клиент Intraservice); сеть, пускающая к GitHub только через прокси, — уведомление молчит
    let mut resp = agent(limit, false)
        .get(format!("{api}/repos/{REPO}/releases/latest"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "TicketBoard")
        .call()
        // сети нет, прокси, имя не нашлось — пользователю всё равно: спросим завтра
        .map_err(|_| NO_ANSWER)?;
    let code = resp.status().as_u16();
    if code != 200 {
        return Err(format!("GitHub отказал: HTTP {code}"));
    }
    // ureq отказывает уже на ровно `limit` байтах — отсюда + 1
    let body = resp.body_mut().with_config().limit(BODY_BYTES + 1).read_to_vec().map_err(|e| match e {
        ureq::Error::BodyExceedsLimit(_) => "ответ GitHub больше 256 КБ",
        _ => NO_ANSWER,
    })?;
    // текст ошибки serde не берём: он цитирует значения из ответа
    let answer: Value = serde_json::from_slice(&body).map_err(|_| "ответ GitHub не разобран")?;
    Ok(release(&answer, current))
}

/// Пора ли спрашивать: раз в сутки. `last` в будущем — часы перевели назад.
pub fn due(last: Option<Date>, now: Date) -> bool {
    last.is_none_or(|last| now < last || now - last >= chrono::TimeDelta::hours(24))
}
