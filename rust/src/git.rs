//! База знаний уходит на GitHub сама (1.1.0): коммит и push папки базы обычным `git` пользователя.
//! Пароль остаётся у самого git (Credential Manager) — мы его не видим и не храним; трогаем только файлы папки базы: чужие коммиты и ветки не отправляем, чужие правки не прячем и не подтягиваем.

use chrono::{DateTime, FixedOffset};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Чем кончилась отправка папки базы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitOutcome {
    /// Папка не в git-репозитории (или её нет) — ничего не сделано, git не ругается.
    NotRepo,
    /// В папке нечего коммитить и ветка не впереди — ничего не сделано.
    Nothing,
    /// Отправлено столько коммитов (свой новый + оставшиеся от прошлой неудачи).
    Pushed { commits: u32 },
    /// По-русски, одной-двумя строками, для строки трея и errors.log.
    Failed(String),
}

/// Как папка базы стоит относительно GitHub — только чтение: ни коммита, ни сети.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitState {
    /// Папка не в git-репозитории (или её нет, или это чужой репозиторий, а папку никто не выбирал).
    NotRepo,
    /// Отправка не выйдет, пока это не поправят: теми же словами, что у `sync`.
    Refused(String),
    Repo {
        /// Ветка на сервере: «origin/main».
        server: String,
        /// Адрес сервера без логина и пароля.
        address: String,
        /// Файлы базы, которых на сервере ещё нет или там прежние: пути от корня базы через «/».
        waiting: BTreeSet<String>,
        /// Последний коммит с файлами базы на сервере (каким его знает эта копия).
        sent: Option<DateTime<FixedOffset>>,
    },
}

#[derive(Clone)]
pub struct Git {
    pub program: PathBuf,
    /// Срок сетевых шагов (push, fetch): сеть и вход в GitHub могут не ответить. Локальные шаги — без срока.
    pub timeout: Duration,
}

impl Default for Git {
    fn default() -> Self {
        Git { program: PathBuf::from("git"), timeout: Duration::from_secs(120) }
    }
}

/// Итог одного запуска git: успех, stdout и stderr; `killed` — убит по сроку (сколько секунд был срок).
struct Run {
    ok: bool,
    out: String,
    err: String,
    killed: Option<u64>,
}

impl Git {
    /// Изменения в папке `dir` (только её файлы) — коммит с сообщением `message`; ветка впереди — push.
    /// Папка базы — корень репозитория; подпапка — только при `subfolder_ok` и если корень — хранилище Obsidian
    /// (`.obsidian`): папка, выбранная внутри чужого репозитория (кода компании), переписку туда не отправляет.
    pub fn sync(&self, dir: &Path, message: &str, subfolder_ok: bool) -> GitOutcome {
        match self.try_sync(dir, message, subfolder_ok) {
            Ok(outcome) => outcome,
            Err(text) => GitOutcome::Failed(text),
        }
    }

    /// Что из папки базы ещё не на сервере. Ничего не меняет и в сеть не ходит; `subfolder_ok` — как у `sync`.
    pub fn state(&self, dir: &Path, subfolder_ok: bool) -> GitState {
        match self.try_state(dir, subfolder_ok) {
            Ok(Some(state)) => state,
            Ok(None) => GitState::NotRepo,
            Err(text) => GitState::Refused(text),
        }
    }

    fn try_state(&self, dir: &Path, subfolder_ok: bool) -> Result<Option<GitState>, String> {
        let Some((prefix, branch)) = self.place(dir, subfolder_ok)? else { return Ok(None) };
        let (remote, merge) = self.upstream(dir, &branch)?;
        // без замка индекса: в это время может писать заход или сам пользователь
        let status = ["--no-optional-locks", "status", "--porcelain", "-z", "--untracked-files=all", "--no-renames", "--", "."];
        let status = self.local(dir, &status, "git status")?;
        let changed = status.split('\0').filter_map(|entry| entry.get(3..)); // «XY путь»
        let unsent = if self.ahead(dir)? > 0 { self.unsent(dir, &prefix)? } else { Vec::new() };
        let from_folder = |path: &str| path.strip_prefix(prefix.as_str()).unwrap_or(path).to_string();
        let waiting = changed.map(from_folder).chain(unsent.iter().map(|path| from_folder(path))).collect();
        let sent = self.run(dir, &["log", "-1", "--format=%cI", "@{u}", "--", "."])?; // ветки на сервере ещё нет — пусто
        Ok(Some(GitState::Repo {
            server: format!("{remote}/{}", merge.strip_prefix("refs/heads/").unwrap_or(&merge)),
            address: redact_urls(self.run(dir, &["remote", "get-url", &remote])?.out.trim()),
            waiting,
            sent: DateTime::parse_from_rfc3339(sent.out.trim()).ok(),
        }))
    }

    // ponytail: «чужой» сбой git (не push) отдаём как есть, без разбора причин; потолок — текст на английском.
    fn try_sync(&self, dir: &Path, message: &str, subfolder_ok: bool) -> Result<GitOutcome, String> {
        let Some((prefix, branch)) = self.place(dir, subfolder_ok)? else { return Ok(GitOutcome::NotRepo) };
        if !self.local(dir, &["status", "--porcelain", "--", "."], "git status")?.trim().is_empty() {
            self.local(dir, &["add", "-A", "--", "."], "git add")?;
            // `-- .` — только файлы папки базы, чужие правки в индексе остаются как были; без подписи: свой коммит из трея
            // не должен ждать окно пароля GPG
            self.local(dir, &["-c", "commit.gpgsign=false", "commit", "-q", "-m", message, "--", "."], "git commit")?;
        }
        let (remote, merge) = self.upstream(dir, &branch)?;
        let ahead = self.ahead(dir)?;
        if ahead == 0 {
            return Ok(GitOutcome::Nothing);
        }
        let push = self.guarded_push(dir, &prefix, &remote, &merge)?;
        if push.ok {
            return Ok(GitOutcome::Pushed { commits: ahead });
        }
        if !push.err.contains("rejected") {
            return Err(format!("git push: {}", first_line(&push)));
        }
        // Сервер ушёл вперёд. Чужие несохранённые правки не трогаем (ни stash, ни pull): пусть пользователь сам.
        // Неотслеживаемые не в счёт: rebase их не трогает (а заденет — откажет сам, ничего не испортив).
        if !self.local(dir, &["status", "--porcelain", "--untracked-files=no"], "git status")?.trim().is_empty() {
            return Err("на сервере новее, а в репозитории есть несохранённые правки вне базы — TicketBoard их не \
                        трогает; отправьте сами: git pull, git push"
                .to_string());
        }
        // подтянуть сервер — fetch (сеть: со сроком) и rebase (локально: без срока — убитый rebase сломал бы репозиторий)
        self.network(dir, &["fetch", "-q", &remote], "git fetch")?;
        let rebase = self.run(dir, &["rebase", "-q", "@{u}"])?;
        if let Some(secs) = rebase.killed {
            let _ = self.run(dir, &["rebase", "--abort"]); // убитый rebase оставил бы полу-rebase
            return Err(format!("git не ответил за {secs} с — остановлен"));
        }
        if !rebase.ok {
            if !self.rebase_stopped(dir)? {
                return Err(format!("git rebase: {}", first_line(&rebase)));
            }
            // не отменился — человек разберёт сам: об этом и ответ
            let _ = self.run(dir, &["rebase", "--abort"]);
            return Err("на сервере свои правки тех же файлов — git не свёл их сам; разберите в папке базы: git pull".to_string());
        }
        let commits = self.ahead(dir)?;
        let again = self.guarded_push(dir, &prefix, &remote, &merge)?;
        if again.ok { Ok(GitOutcome::Pushed { commits }) } else { Err(format!("git push: {}", first_line(&again))) }
    }

    /// Где папка базы в репозитории: приставка её путей («kb/», у корня — пусто) и ветка. None — не репозиторий; отказ — причиной.
    fn place(&self, dir: &Path, subfolder_ok: bool) -> Result<Option<(String, String)>, String> {
        if !dir.is_dir() {
            return Ok(None);
        }
        let top = self.run(dir, &["rev-parse", "--show-toplevel"])?;
        if !top.ok {
            return Ok(None);
        }
        let prefix = self.local(dir, &["rev-parse", "--show-prefix"], "git rev-parse")?.trim().to_string();
        // пусто — папка базы и есть корень репозитория
        if !prefix.is_empty() && !subfolder_ok {
            return Ok(None); // папка по умолчанию внутри чужого репозитория — её никто не выбирал: молча
        }
        if !prefix.is_empty() && !Path::new(top.out.trim()).join(".obsidian").is_dir() {
            return Err(format!(
                "папка базы — внутри репозитория {}, но не его корень и не хранилище Obsidian: не отправляю. Сделайте папку \
                 базы корнем своего репозитория или выключите «Отправлять базу в GitHub»",
                top.out.trim()
            ));
        }
        // `symbolic-ref`, а не `rev-parse --abbrev-ref`: у клона пустого репозитория ветка есть, а коммитов ещё нет
        let head = self.run(dir, &["symbolic-ref", "--short", "-q", "HEAD"])?;
        if !head.ok {
            return Err("не выбрана ветка (detached HEAD) — выберите ветку в папке базы: git switch <ветка>".to_string());
        }
        Ok(Some((prefix, head.out.trim().to_string())))
    }

    /// Куда ветка отправляется: имя сервера и её ветка там.
    fn upstream(&self, dir: &Path, branch: &str) -> Result<(String, String), String> {
        let config = |key: String| self.run(dir, &["config", "--get", &key]).map(|r| r.out.trim().to_string());
        let (remote, merge) = (config(format!("branch.{branch}.remote"))?, config(format!("branch.{branch}.merge"))?);
        if remote.is_empty() || merge.is_empty() {
            return Err(format!("у ветки нет ветки на сервере (upstream): один раз git push -u origin {branch}"));
        }
        Ok((remote, merge))
    }

    /// Файлы неотправленных коммитов (пути от корня репозитория); есть коммит вне папки базы — отказ. Список — по самим коммитам
    /// (`log`), а не сравнением деревьев: подтянутое с сервера чужое — не «ваше»; `--no-renames` — перенос снаружи внутрь виден как
    /// удаление снаружи.
    fn unsent(&self, dir: &Path, prefix: &str) -> Result<Vec<String>, String> {
        let range = self.range(dir)?;
        let paths = self.local(dir, &["log", "-z", "--format=", "--name-only", "--no-renames", &range], "git log")?;
        let paths: Vec<String> = paths.split(['\0', '\n']).filter(|path| !path.is_empty()).map(str::to_string).collect();
        if paths.iter().any(|path| !path.starts_with(prefix)) {
            return Err("в ветке есть ваши неотправленные коммиты вне папки базы — TicketBoard их не отправляет; \
                        отправьте сами: git push"
                .to_string());
        }
        Ok(paths)
    }

    /// Push только текущей ветки (`HEAD:<её ветка на сервере>`) и только если неотправленные коммиты не трогают файлов вне
    /// папки базы (`unsent`).
    fn guarded_push(&self, dir: &Path, prefix: &str, remote: &str, merge: &str) -> Result<Run, String> {
        self.unsent(dir, prefix)?;
        let push = self.run_for(dir, &["push", "-q", remote, &format!("HEAD:{merge}")], self.timeout)?;
        match push.killed {
            Some(secs) => Err(format!("git не ответил за {secs} с — остановлен")),
            None => Ok(push),
        }
    }

    /// Неотправленные коммиты: после серверной ветки, а если её на сервере ещё нет (первый push) — все.
    fn range(&self, dir: &Path) -> Result<String, String> {
        let upstream = self.run(dir, &["rev-parse", "-q", "--verify", "@{u}"])?;
        Ok(if upstream.ok { "@{u}..HEAD".to_string() } else { "HEAD".to_string() })
    }

    /// Сколько коммитов впереди серверной ветки; ни одного коммита ещё нет — 0.
    fn ahead(&self, dir: &Path) -> Result<u32, String> {
        if !self.run(dir, &["rev-parse", "-q", "--verify", "HEAD"])?.ok {
            return Ok(0);
        }
        let range = self.range(dir)?;
        let count = self.local(dir, &["rev-list", "--count", &range], "git rev-list")?;
        // важно, что git ответил, а не почему это не число
        count.trim().parse().map_err(|_| format!("git rev-list: странный ответ «{}»", count.trim()))
    }

    /// Остановился ли rebase на самом деле (а не упал по другой причине).
    fn rebase_stopped(&self, dir: &Path) -> Result<bool, String> {
        for name in ["rebase-merge", "rebase-apply"] {
            let run = self.run(dir, &["rev-parse", "--git-path", name])?;
            if run.ok && dir.join(PathBuf::from(run.out.trim())).exists() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Локальный шаг: неудача — `Err` с подписью `what`; удача — stdout. Убит по сроку `add`/`commit` — замок индекса,
    /// оставленный им, снимается (иначе каждый следующий заход и сам пользователь упрутся в `index.lock`).
    fn local(&self, dir: &Path, args: &[&str], what: &str) -> Result<String, String> {
        let run = self.run(dir, args)?;
        if let Some(secs) = run.killed {
            if args.contains(&"add") || args.contains(&"commit") {
                let lock = self.run(dir, &["rev-parse", "--git-path", "index.lock"])?;
                // не удалился — следующий git назовёт замок сам
                let _ = std::fs::remove_file(dir.join(lock.out.trim()));
            }
            return Err(format!("git не ответил за {secs} с — остановлен"));
        }
        if run.ok { Ok(run.out) } else { Err(format!("{what}: {}", first_line(&run))) }
    }

    /// Сетевой шаг: со сроком `timeout` (сеть и вход в GitHub могут не ответить), неудача — `Err`.
    fn network(&self, dir: &Path, args: &[&str], what: &str) -> Result<String, String> {
        let run = self.run_for(dir, args, self.timeout)?;
        if let Some(secs) = run.killed {
            return Err(format!("git не ответил за {secs} с — остановлен"));
        }
        if run.ok { Ok(run.out) } else { Err(format!("{what}: {}", first_line(&run))) }
    }

    /// Локальный запуск — со сроком в пять сетевых (10 мин): медленный `add` на большой базе дождётся, а зависший (хук,
    /// окно пароля) не держит заход вечно. Убитый — `killed`; что он оставил, убирает вызывающий.
    fn run(&self, dir: &Path, args: &[&str]) -> Result<Run, String> {
        self.run_for(dir, args, self.timeout * 5)
    }

    /// Один запуск git в `dir`: без запросов пароля, сообщения на английском; `limit` — срок (убит по нему).
    /// `Err` — git не запустился или не ответил вовремя (текст готов для показа).
    fn run_for(&self, dir: &Path, args: &[&str], limit: Duration) -> Result<Run, String> {
        let mut cmd = Command::new(&self.program);
        cmd.args(args)
            .current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: из трея консоль не мигает
        }
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "git не найден: установите Git for Windows или выключите «Отправлять в GitHub» в настройках".to_string()
            } else {
                redact_urls(&format!("git не запустился: {e}"))
            }
        })?;
        // Читаем потоки в отдельных потоках: полный канал не должен вешать git.
        let out = drain(child.stdout.take());
        let err = drain(child.stderr.take());
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() >= limit => {
                    // уже кончился — тоже хорошо
                    let _ = child.kill();
                    // ждём, чтобы не остался зомби; исход убитого не важен
                    let _ = child.wait();
                    return Ok(Run { ok: false, out: String::new(), err: String::new(), killed: Some(limit.as_secs()) });
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(redact_urls(&format!("git: {e}"))),
            }
        };
        let text = |t: std::thread::JoinHandle<String>| t.join().unwrap_or_default();
        Ok(Run { ok: status.success(), out: text(out), err: text(err), killed: None })
    }
}

/// Прочитать поток до конца в отдельном потоке.
fn drain<R: Read + Send + 'static>(stream: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut s) = stream {
            // оборвалось — покажем, что успели прочесть
            let _ = s.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Первая содержательная строка вывода git (без пустых и «hint:»), пароли в адресах закрыты.
fn first_line(run: &Run) -> String {
    let pick = |s: &str| s.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("hint:")).map(str::to_string);
    let line = pick(&run.err).or_else(|| pick(&run.out)).unwrap_or_else(|| "git завершился с ошибкой".to_string());
    redact_urls(&line)
}

/// `scheme://user:pass@host` и `scheme://token@host` → `scheme://***@host`.
fn redact_urls(text: &str) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        result.push_str(head);
        let end = tail.find(|c: char| c == '/' || c.is_whitespace()).unwrap_or(tail.len());
        match tail[..end].rfind('@') {
            Some(at) => {
                result.push_str("***");
                result.push_str(&tail[at..end]);
            }
            None => result.push_str(&tail[..end]),
        }
        rest = &tail[end..];
    }
    result.push_str(rest);
    result
}
