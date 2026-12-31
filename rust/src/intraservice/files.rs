//! Файл заявки: скачать на диск, узнать размер (`DownloadFileAsync`).

use super::*;

/// Сколько ждём заголовки ответа на файл и сколько — каждый следующий его кусок (`FileHeadersTimeout`, `FileIdleTimeout`).
pub const FILE_HEADERS_TIMEOUT: Duration = Duration::from_secs(60);

pub const FILE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Что скачали (`DownloadFileAsync`): сколько байт пришло, длина из Content-Length (нет его — None), ошибка текстом.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Downloaded {
    pub bytes: u64,
    pub length: Option<u64>,
    pub error: String,
}

/// Что пришло до тела файла (`Client::open_file`).
pub(super) struct Opened {
    code: u16,
    length: Option<u64>,
    content_range: Option<String>,
    rx: std::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
}

impl Client {
    /// `GET api/taskfile/{file_id}` потоком в `to` (`DownloadFileAsync`, без Range): `progress` — сколько байт пришло к этому
    /// мигу; чтение кончается на `stop_at` байтах; `html_expected` — html у вложения-html есть файл, а не страница входа.
    /// Беда сети или сервера — `Ok` с `error` теми же фразами, что у C#; ошибка записи в `to` — `Err`, как и остановка
    /// (`Interrupted`, слушается и пока ждём кусок). Общего срока нет: файл в гигабайт по VPN качается долго, а замолчавший
    /// сервер — сбой; запись куска на диск между чтениями в срок не входит.
    /// ponytail: переадресацию не выполняем, а сообщаем её путь — за страницей входа C# идёт сам и пишет путь, куда пришёл.
    pub fn download_file(
        &self,
        file_id: i32,
        to: &mut dyn std::io::Write,
        progress: &mut dyn FnMut(u64),
        stop: &dyn Fn() -> bool,
        stop_at: u64,
        html_expected: bool,
    ) -> std::io::Result<Downloaded> {
        let stop = &|| stop() || self.is_closed();
        let (idle, rx, length) = match self.open_file(file_id, None, stop, html_expected)? {
            Ok(opened) => (self.file_timeouts.1, opened.rx, opened.length),
            Err(error) => return Ok(Downloaded { error, ..Downloaded::default() }),
        };
        let mut done = Downloaded { length, ..Downloaded::default() };
        let size = |bytes: u64| export::files::size(bytes);
        loop {
            let read = match next_chunk(&rx, idle, stop)? {
                Chunk::Data(chunk) if chunk.is_empty() => return Ok(done),
                Chunk::Data(chunk) => chunk,
                Chunk::Silent => {
                    done.error = format!("{}: файл перестал приходить на {}", no_answer(idle), size(done.bytes));
                    return Ok(done);
                }
                Chunk::Broken(reason) => {
                    let at = if done.bytes > 0 { format!(" на {}", size(done.bytes)) } else { String::new() };
                    done.error = format!("соединение оборвалось{at}:\n{}", self.mask(&reason));
                    return Ok(done);
                }
            };
            to.write_all(&read)?;
            done.bytes += read.len() as u64;
            progress(done.bytes);
            if done.bytes >= stop_at {
                return Ok(done);
            }
        }
    }

    /// Запрос файла и разбор того, что пришло до тела (общий для `download_file` и `file_size`): отказ, переадресация, страница
    /// входа и срок на заголовки — `Err` с фразой; иначе заголовки и поток тела. `range_to` — `Range: bytes=0-{n}`; тогда 416
    /// не отказ (у пустого файла диапазона нет), его разбирает вызывающий.
    pub(super) fn open_file(
        &self,
        file_id: i32,
        range_to: Option<u64>,
        stop: &dyn Fn() -> bool,
        html_expected: bool,
    ) -> std::io::Result<Result<Opened, String>> {
        const CALL: &str = "download_file";
        let stop = &|| stop() || self.is_closed();
        let (headers, idle) = self.file_timeouts;
        let path = format!("api/taskfile/{file_id}");
        let stopped = || std::io::Error::from(std::io::ErrorKind::Interrupted);
        if stop() {
            return Err(stopped());
        }
        let url = format!("{}/{path}", self.base);
        // сроки ureq — лишь потолки для потока ниже, позже нашего срока (срок отмеряет он); общего срока у файла нет
        let (request, ceiling) = (self.agent.get(&url).config().timeout_global(None), Some(headers + Duration::from_secs(2)));
        let request = request.timeout_resolve(ceiling).timeout_connect(ceiling).timeout_recv_response(ceiling);
        // per_read у ureq — каждое чтение сокета, и заголовков тоже: срок куска считает читающий поток ниже, а это — потолок
        let request = request.timeout_per_read(Some(headers.max(idle))).build().header("Authorization", &self.auth);
        let request = match range_to {
            Some(n) => request.header("Range", &format!("bytes=0-{n}")),
            None => request,
        };
        // заголовков ждёт свой поток, а здесь — «Остановить» (у C# `ct` связан с `SendAsync`) и один срок до заголовков на всё:
        // имя, соединение, ответ (у C# — один `CancelAfter`)
        let (tx, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // не дождались и ушли — ответ никому не нужен
            let _ = tx.send(request.call());
        });
        let deadline = std::time::Instant::now() + headers;
        let resp = loop {
            if stop() {
                return Err(stopped());
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match answer.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(Ok(r)) => break r,
                Ok(Err(e)) => return Ok(Err(self.failure(e, headers))),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !left.is_zero() => {}
                Err(_) => return Ok(Err(no_answer(headers))),
            }
        };
        let fail = |error: String| Ok(Err(error));
        let code = resp.status().as_u16();
        let header = |name: &str| resp.headers().get(name).map(|v| v.as_bytes().to_vec());
        let content_type = header("content-type").map(|v| String::from_utf8_lossy(&v).into_owned());
        let charset = charset_of(content_type.as_deref());
        if let Some(at) = redirected(code, header("location").as_deref(), &url) {
            let at = self.mask(&at);
            return fail(format!(
                "сервер переадресовал запрос файла на {at} — похоже, на страницу входа: файл по логину и паролю API не отдан"
            ));
        }
        let length = header("content-length").and_then(|v| String::from_utf8_lossy(&v).trim().parse::<u64>().ok());
        let page = is_page(content_type.as_deref());
        let content_range = header("content-range").map(|v| String::from_utf8_lossy(&v).trim().to_string());
        let refused = !(200..300).contains(&code) && !(range_to.is_some() && code == 416);
        let rx = chunks(resp.into_body());
        if refused {
            let (bytes, cut) = head_within(&rx, idle, stop)?;
            return fail(self.refusal(code, None, "файл не найден", &path, CALL, &charset::decode(&bytes, charset.as_deref()), cut));
        }
        if page && !html_expected && code != 416 {
            let (bytes, cut) = head_within(&rx, idle, stop)?;
            let page = self.page(CALL, &path, "файла", &charset::decode(&bytes, charset.as_deref()), cut);
            return fail(format!("сервер вернул страницу вместо файла:\n{page}"));
        }
        Ok(Ok(Opened { code, length, content_range, rx }))
    }

    /// Размер вложения без скачивания: `Range: bytes=0-0`, тело не читается (`DownloadFileAsync(stopAt: 1, rangeTo: 0)`).
    /// 206 — общая длина из `Content-Range`; 416 — у пустого файла диапазона нет, длина там же (`bytes */0` — пустой, не отказ);
    /// 200 — сервер Range не знает, длина из `Content-Length`; нет длины — `None`. Отказ и сбой — теми же фразами, что у
    /// `download_file`; повторов нет.
    pub fn file_size(&self, file_id: i32, html_expected: bool) -> Result<Option<u64>, String> {
        let never = || false;
        let opened = self.open_file(file_id, Some(0), &never, html_expected).map_err(|e| e.to_string())??;
        // общая длина — после «/» в «bytes 0-0/N» и «bytes */N»; «*» — не известна
        let total = || opened.content_range.as_deref().and_then(|r| r.rsplit('/').next()).and_then(|n| n.trim().parse::<u64>().ok());
        Ok(match opened.code {
            206 | 416 => total(),
            _ => opened.length,
        })
    }
}
