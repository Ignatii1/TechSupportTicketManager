//! Тело ответа: чтение кусками со сроком на каждый, кодировка, html или json, тексты о сроке.

use super::*;

/// Тип содержимого — html (страница входа, а не данные).
pub(super) fn is_page(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|t| t.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("text/html"))
}

/// Начало тела ответа с ошибкой (`HeadAsync`): не больше `ERROR_BODY_BYTES`; cut — конца не видели: за пределом было ещё
/// (проба — ещё байт), или оборвалось, или замолчало до срока. Тогда — что успело прийти.
pub(super) fn head_of(mut body: impl std::io::Read) -> (Vec<u8>, bool) {
    let mut buf = vec![0u8; errors::ERROR_BODY_BYTES];
    let mut n = 0;
    while n < buf.len() {
        match body.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => {
                buf.truncate(n);
                return (buf, true);
            }
        }
    }
    buf.truncate(n);
    let cut = n == errors::ERROR_BODY_BYTES && body.read(&mut [0u8; 1]).map_or(true, |k| k > 0);
    (buf, cut)
}

/// Начало тела ответа с ошибкой текстом; урезано ли — как у `head_of`.
pub(crate) fn head_text(body: &mut ureq::Body, charset: Option<&str>) -> (String, bool) {
    let (bytes, cut) = head_of(body.as_reader());
    (charset::decode(&bytes, charset), cut)
}

pub(crate) fn in_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

pub(crate) fn in_json(text: &str) -> String {
    let quoted = serde_json::Value::from(text).to_string();
    quoted[1..quoted.len() - 1].to_string()
}

/// Срок запроса вышел: по часам ureq или у самой системы.
pub(crate) fn timed_out(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::Timeout(_) => true,
        ureq::Error::Io(io) => io.kind() == std::io::ErrorKind::TimedOut,
        _ => false,
    }
}

/// Срок чтения вышел: у ureq это `Error::Timeout` внутри `io::Error` (вид у него — Other, не TimedOut).
pub(crate) fn is_timeout(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|i| matches!(i.downcast_ref::<ureq::Error>(), Some(ureq::Error::Timeout(_))))
}

/// Тело ответа кусками по 80 КБ из отдельного потока, через канал без запаса: ждущий кусок сам отмеряет его срок (у ureq срок
/// чтения сокета один на заголовки и тело). Пустой кусок — конец. ponytail: замолчавший сервер держит поток до потолка
/// `timeout_per_read` или до закрытия соединения.
pub(super) fn chunks(body: ureq::Body) -> std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>> {
    use std::io::Read;
    let (tx, rx) = std::sync::mpsc::sync_channel::<std::io::Result<Vec<u8>>>(0);
    let mut reader = body.into_reader();
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; 81920];
        loop {
            let chunk = match reader.read(&mut buffer) {
                Ok(n) => Ok(buffer[..n].to_vec()),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            let last = chunk.as_ref().map_or(true, |c| c.is_empty());
            if tx.send(chunk).is_err() || last {
                break;
            }
        }
    });
    rx
}

/// Что пришло за срок куска.
pub(super) enum Chunk {
    Data(Vec<u8>),
    Silent,
    Broken(String),
}

/// Следующий кусок за `idle`; «Остановить» слушается раз в 100 мс (у C# отмена мгновенна). Поток чтения пропал (паника) —
/// обрыв: недочитанный файл не должен сойти за целый.
pub(super) fn next_chunk(
    rx: &std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    idle: Duration,
    stop: &dyn Fn() -> bool,
) -> std::io::Result<Chunk> {
    use std::sync::mpsc::RecvTimeoutError;
    let until = std::time::Instant::now() + idle;
    loop {
        if stop() {
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
        }
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(Chunk::Silent);
        }
        return Ok(match rx.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(Ok(chunk)) => Chunk::Data(chunk),
            Ok(Err(e)) if is_timeout(&e) => Chunk::Silent,
            Ok(Err(e)) => Chunk::Broken(e.to_string()),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => Chunk::Broken("чтение ответа прервалось".into()),
        });
    }
}

/// Начало тела отказа или страницы (`HeadAsync` с `start.CancelAfter(idleLimit)`): не больше `ERROR_BODY_BYTES` за одно окно
/// `idle` на всё тело; оборвалось, замолчало или окно кончилось — cut и что успело прийти; остановили — `Interrupted`.
pub(super) fn head_within(
    rx: &std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    idle: Duration,
    stop: &dyn Fn() -> bool,
) -> std::io::Result<(Vec<u8>, bool)> {
    let until = std::time::Instant::now() + idle;
    let mut body = Vec::new();
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        match next_chunk(rx, left, stop)? {
            Chunk::Data(chunk) if chunk.is_empty() => return Ok((body, false)),
            Chunk::Data(chunk) => {
                body.extend_from_slice(&chunk);
                // на пределе целым тело назовёт только конец сразу за ним: прочитано больше — cut
                if body.len() > errors::ERROR_BODY_BYTES {
                    body.truncate(errors::ERROR_BODY_BYTES);
                    return Ok((body, true));
                }
            }
            Chunk::Silent | Chunk::Broken(_) => return Ok((body, true)),
        }
    }
}

/// Кодировка из `Content-Type`: значение `charset=` (без учёта регистра имени), None — не указана.
pub(crate) fn charset_of(content_type: Option<&str>) -> Option<String> {
    content_type?.split(';').skip(1).find_map(|p| {
        let (name, value) = p.split_once('=')?;
        name.trim().eq_ignore_ascii_case("charset").then(|| value.trim().to_string())
    })
}

/// Срок запроса истёк: фраза называет срок этого запроса (у страницы заявок для сервисов — свой, 30 с).
pub(crate) fn no_answer(limit: Duration) -> String {
    format!("сервер не ответил за {} с", seconds(limit))
}

/// Срок словами, как `{0:0.##}` C# на русской Windows: «10», «1,5», «0,25».
pub(super) fn seconds(d: Duration) -> String {
    let hundredths = (d.as_millis() + 5) / 10;
    let (whole, frac) = (hundredths / 100, hundredths % 100);
    match frac {
        0 => whole.to_string(),
        f if f % 10 == 0 => format!("{whole},{}", f / 10),
        f => format!("{whole},{f:02}"),
    }
}

/// Путь, куда ведёт ответ: HttpClient идёт за 300, 301, 302, 303, 307, 308 — только с Location; без него (и 304, 305 …) это
/// просто код ответа, отказ.
pub(super) fn redirected(code: u16, location: Option<&[u8]>, url: &str) -> Option<String> {
    if !matches!(code, 300..=303 | 307 | 308) {
        return None;
    }
    redirect_path(url, location?)
}
