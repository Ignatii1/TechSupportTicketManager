//! Одна заявка: прочитать, скачать вложения, записать файл, убрать прежние (`ExportCoreAsync`).

use super::*;

impl Job<'_> {
    /// Карточка и вся история заявки (с повторами) — из них пишется файл; не прочиталось одно из двух — ошибка (`ReadAsync`).
    fn read(&self, id: i32) -> Option<Result<Read, String>> {
        let task = match self.retrying(|| self.client.get_task(id))? {
            Ok(task) => task,
            Err(e) => return Some(Err(e)),
        };
        let (all, result) = lifetime_with(|page| self.retrying(|| self.client.get_lifetime_page(id, page)))?;
        Some(result.map(|truncated| (task, all, truncated)))
    }

    /// Одна заявка: не менялась — пропуск; иначе карточка и переписка с сервера и файл на место. Сбой одной заявки считается
    /// и не останавливает остальные (до выключателя). false — остановили: заявка не обработана и не считается (`ExportCoreAsync`).
    pub(super) fn export_core(&self, f: &Found, existing: &HashMap<i32, Known>) -> bool {
        let (shard, name) = files::place_of(&self.tickets, f);
        // наши файлы с номером этой заявки; заметка пользователя с номером в имени не удаляется и не мешает заявке считаться
        // неизменной; не менялась с прошлой выгрузки — переписку не перечитываем
        let (ours, unchanged) = files::ours_of(self.root, &self.tickets, existing, f, self.context.attachments);
        if unchanged {
            self.unchanged.fetch_add(1, SeqCst);
            self.ready(f.id);
            return true;
        }
        let (task, events, truncated) = match self.read(f.id) {
            None => return false,
            Some(Err(error)) => {
                self.fail(f.id, &error);
                return true;
            }
            Some(Ok(read)) => read,
        };
        self.transient.store(0, SeqCst); // сервер отвечает — серии сбоев прервались
        self.server_errors.store(0, SeqCst);
        let row = with_details(f, &task);
        let attachments = self.save_attachments(&row, &events, &shard);
        // ponytail: остановили — файл заявки не пишется, следующая выгрузка перечитает её. C# не пишет его, только если
        // остановка прервала закачку (`ct` смотрят перед вызовом), а `retrying` здесь смотрит и после: заявка, дочитанная в миг
        // остановки, не пишется и у той, что вложений не качала
        if self.cancelled() {
            return false;
        }
        let rel = format!("{shard}/{name}");
        let noted = match self.former_notes(existing.get(&f.id), &rel) {
            Ok(noted) => noted,
            Err(why) => {
                self.write_failed(f.id, &why, true); // беда этой заявки, а не папки
                return true;
            }
        };
        let text = format_with(&row, &events, &(self.ticket_url)(f.id), &crate::board::now(), truncated, self.context, Some(&attachments));
        if !self.write_ticket(f.id, &shard, &name, &notes::put(&text, &noted)) {
            return true;
        }
        // переименовали заявку (или остался дубль) — прежние наши файлы с этим номером больше не нужны
        for stale in ours.iter().filter(|s| !files::same_path(s, &rel)) {
            // занят — уберёт следующая запись этой заявки
            let _ = fs::remove_file(self.tickets.join(stale));
            if let Some(folder) = Path::new(stale).parent().and_then(Path::file_name) {
                self.touch(&folder.to_string_lossy());
            }
        }
        self.write_fails.store(0, SeqCst);
        if self.track {
            locked(&self.wrote).insert(f.id, ours.is_empty());
        }
        if ours.is_empty() {
            self.created.fetch_add(1, SeqCst)
        } else {
            self.updated.fetch_add(1, SeqCst)
        };
        files::prune_files(self.root, &row, &shard, &attachments);
        self.settled(f.id, &attachments);
        true
    }

    /// Вложения — до файла заявки: ссылки в нём ведут на уже лежащие файлы.
    fn save_attachments(&self, row: &Found, events: &[Event], shard: &str) -> Vec<Attachment> {
        let mut seen = FilesSeen::default();
        let mut fetch = |file: &TaskFile, name: &str, plain: &Path, large: &Path| self.download(row.id, file, name, plain, large);
        let download: Option<files::Download<'_>> =
            if downloads(self.context.attachments, &role_of(row, events, self.context)) { Some(&mut fetch) } else { None };
        // папку вложений не прочитать — полная ошибка диска нужна итогу (`FileFailed(…, ex.Message, …)`), а в состоянии вложения — только
        // короткая строка для файла заявки
        let unreadable = Mutex::new(String::new());
        let list = |folder: &Path| {
            (self.options.list_files)(folder).inspect_err(|e| *locked(&unreadable) = format!("папка вложений не читается: {e}"))
        };
        let attachments: Vec<Attachment> = files::save_files_with(self.root, row, shard, &mut seen, &list, download);
        let unreadable = locked(&unreadable).clone();
        if self.track && !unreadable.is_empty() {
            for a in attachments.iter().filter(|a| matches!(a.state, AttachmentState::Failed { .. })) {
                locked(&self.file_errors).insert((row.id, a.file.id), unreadable.clone());
            }
        }
        self.add_files(seen);
        attachments
    }

    /// Файл заявки — на диск; false — не лёг, и это сказано: занят редактором, антивирусом — в следующий раз; много подряд — диск.
    fn write_ticket(&self, id: i32, shard: &str, name: &str, text: &str) -> bool {
        let folder = self.tickets.join(shard);
        let path = folder.join(name);
        if let Err(e) = fs::create_dir_all(&folder).and_then(|()| disk::write_atomic(&path, text)) {
            self.write_failed(id, &format!("{e}: '{}'", path.display()), disk::is_path_blocked(&e));
            return false;
        }
        locked(&self.written).push((id, path, self.now()));
        self.touch(shard);
        true
    }

    /// Файл заявки лёг — верен ли он. Вложение не скачалось — файл записан без ревизии (следующая выгрузка перечитает её), но ещё не
    /// верный. Это беда самой заявки, даже сетевой сбой или 401 (к файлам, может, не пускает вход API): автовыгрузка повторит её
    /// несколько заходов и пропустит, а не встанет на ней навсегда — первая строка постоянная, без кода и не «сеть» (`OfTicket`).
    fn settled(&self, id: i32, attachments: &[Attachment]) {
        match attachments.iter().find(|a| matches!(a.state, AttachmentState::Failed { .. })) {
            Some(failed) => {
                let AttachmentState::Failed { note } = &failed.state else { unreachable!("найдено по состоянию") };
                let error = locked(&self.file_errors).get(&(id, failed.file.id)).cloned().unwrap_or_else(|| note.clone());
                self.landed(
                    id,
                    format!(
                        "не скачалось вложение — файл заявки записан без него\n«{}»: {error}",
                        crate::export::attachment_title(&failed.file)
                    ),
                );
            }
            None => self.ready(id),
        }
    }

    /// Заметки карточки из прежних файлов заявки, и под другими именами, — новый их перенесёт (1.13.0). Прежний не прочёлся — ошибка:
    /// запись поверх потеряла бы их. `rel` — место нового: там ищем, даже если просмотр папки файла не показал.
    fn former_notes(&self, former: Option<&Known>, rel: &str) -> Result<Vec<Noted>, String> {
        let listed: Vec<&str> = former.iter().flat_map(|k| k.rel.iter().chain(&k.others)).map(String::as_str).collect();
        let own = Some(rel).filter(|rel| !listed.iter().any(|p| files::same_path(p, rel)));
        let mut all: Vec<Noted> = Vec::new();
        for path in listed.into_iter().chain(own).map(|p| self.tickets.join(p)) {
            match fs::read(&path) {
                Ok(bytes) => {
                    let mut more = notes::read(&String::from_utf8_lossy(&bytes));
                    more.retain(|n| !all.contains(n)); // одна заметка в двух файлах — одна
                    all.extend(more);
                }
                // файла нет или на его месте папка: что мешает, скажет сама запись
                Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) || path.is_dir() => {}
                Err(e) => return Err(format!("прежний не читается: {e}: '{}'", path.display())),
            }
        }
        all.sort_by_key(|n| n.when);
        Ok(all)
    }

    /// Пришло байт вложения (для хода) (`Received`).
    fn received(&self, bytes: u64) {
        self.bytes_seen.fetch_add(bytes, SeqCst);
        self.report(false);
    }

    fn file_failed(&self, ticket: i32, file: &TaskFile, error: &str, note: &str) -> Attachment {
        if self.track {
            locked(&self.file_errors).insert((ticket, file.id), error.to_string());
        }
        files::failed(ticket, file, error, note, &mut locked(&self.files))
    }

    /// Один файл: во временный рядом с местом в files/ (сбой сети и 5xx — повтор с начала), дорос до `lfs_from` — переезжает в
    /// files-lfs/ (без правила LFS — не кладётся). Временный не остаётся ни при сбое, ни при «Остановить» (`DownloadAsync`).
    fn download(&self, ticket: i32, file: &TaskFile, name: &str, plain: &Path, large_dir: &Path) -> Attachment {
        // ponytail: остановили — вложение не считается и в файл заявки не попадёт (его не пишут): состояние для вида
        let stopped = Attachment { file: file.clone(), state: AttachmentState::Skipped };
        if self.cancelled() {
            return stopped;
        }
        let (target, lfs_from) = (plain.join(name), self.options.lfs_from);
        // правила LFS нет — крупный не положить: дальше порога его и не качаем
        let limit = if self.lfs_note.is_empty() { u64::MAX } else { lfs_from };
        // html ждём только у html-вложения: у безымянного страницу входа не отличить от файла, а сочтённая файлом, она осталась
        // бы в базе навсегда — лучше видимый сбой
        let html = is_html(name);
        let (tmp, disk) = (RefCell::new(None::<PathBuf>), RefCell::new(None::<io::Error>));
        let written = |e: &dyn std::fmt::Display| self.file_failed(ticket, file, &format!("файл не записан: {e}"), "файл не записан");
        let run = || -> Option<Attachment> {
            if let Err(e) = fs::create_dir_all(plain) {
                return Some(written(&e));
            }
            let got = self.retrying(|| {
                if let Some(old) = tmp.borrow_mut().take() {
                    // временный прошлой попытки: уберёт `sweep_temps`
                    let _ = fs::remove_file(old);
                }
                let path = disk::file_temp(&target);
                let mut out = match (self.options.create_temp)(&path) {
                    Ok(out) => out,
                    Err(e) => {
                        *disk.borrow_mut() = Some(e);
                        return Err(String::new()); // не сеть — повтор не лечит
                    }
                };
                *tmp.borrow_mut() = Some(path);
                let mut seen = 0;
                let got = self.client.download_file(
                    file.id,
                    &mut out,
                    &mut |n| {
                        self.received(n - seen);
                        seen = n;
                    },
                    &|| self.cancelled(),
                    limit,
                    html,
                );
                match got {
                    Ok(done) if done.error.is_empty() => Ok(done.bytes),
                    Ok(done) => Err(done.error),
                    Err(e) => {
                        *disk.borrow_mut() = Some(e); // остановка тоже тут: `retrying` увидит её и ответит None
                        Err(String::new())
                    }
                }
            })?;
            let bytes = match got {
                Ok(bytes) => bytes,
                Err(error) => {
                    return Some(match disk.borrow_mut().take() {
                        Some(e) => written(&e),
                        None => self.file_failed(ticket, file, &error, &headline(&error)),
                    });
                }
            };
            let large = bytes >= lfs_from;
            if large && !self.lfs_note.is_empty() {
                return Some(self.file_failed(
                    ticket,
                    file,
                    &format!("крупный файл (от {}) не сохранён: {}", files::size(lfs_from), self.lfs_note),
                    &format!("крупный файл (от {}): нет правила Git LFS в .gitattributes", files::size(lfs_from)),
                ));
            }
            let place = if large { large_dir.join(name) } else { target.clone() };
            let from = tmp.borrow().clone().unwrap_or_default();
            if let Err(e) = (if large { fs::create_dir_all(large_dir) } else { Ok(()) })
                .and_then(|()| disk::move_into_place(&from, &place, self.options.move_file, &|| self.cancelled()))
            {
                // остановили, пока ждали занятый файл, — как остановка посреди файла: не считается, файл заявки не пишется
                return (e.kind() != io::ErrorKind::Interrupted).then(|| written(&e));
            }
            *tmp.borrow_mut() = None;
            self.files_saved.fetch_add(1, SeqCst);
            self.files_bytes.fetch_add(bytes, SeqCst);
            if large {
                self.files_large.fetch_add(1, SeqCst);
            }
            // на месте ли (антивирус удаляет через миг) — проверит `check_written`
            locked(&self.written).push((ticket, place.clone(), self.now()));
            Some(Attachment { file: file.clone(), state: AttachmentState::Saved { path: files::in_base(self.root, &place), size: bytes } })
        };
        let result = run();
        if let Some(left) = tmp.take() {
            // временный: уберёт `sweep_temps`
            let _ = fs::remove_file(left);
        }
        result.unwrap_or(stopped)
    }

    pub(super) fn add_files(&self, seen: FilesSeen) {
        let mut all = locked(&self.files);
        all.present += seen.present;
        all.skipped += seen.skipped;
        all.failed += seen.failed;
        if all.first_error.is_empty() {
            all.first_error = seen.first_error;
        }
    }
}
