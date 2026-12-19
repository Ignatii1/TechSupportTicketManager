//! База знаний уходит на GitHub сама (1.1.0): коммит и push папки базы обычным `git` пользователя.
//! Пароль остаётся у самого git (Credential Manager) — мы его не видим и не храним; трогаем только файлы папки базы.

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

pub struct Git {
    pub program: PathBuf,
    pub timeout: Duration,
}

impl Default for Git {
    fn default() -> Self {
        Git { program: PathBuf::from("git"), timeout: Duration::from_secs(120) }
    }
}

/// Итог одного запуска git: успех, stdout и stderr.
struct Run {
    ok: bool,
    out: String,
    err: String,
}

impl Git {
    /// Изменения в папке `dir` (только её файлы) — коммит с сообщением `message`; ветка впереди — push.
    pub fn sync(&self, dir: &Path, message: &str) -> GitOutcome {
        match self.try_sync(dir, message) {
            Ok(outcome) => outcome,
            Err(text) => GitOutcome::Failed(text),
        }
    }

    // ponytail: «чужой» сбой git (не push) отдаём как есть, без разбора причин; потолок — текст на английском.
    fn try_sync(&self, dir: &Path, message: &str) -> Result<GitOutcome, String> {
        if !dir.is_dir() {
            return Ok(GitOutcome::NotRepo);
        }
        let inside = self.run(dir, &["rev-parse", "--is-inside-work-tree"])?;
        if !inside.ok || inside.out.trim() != "true" {
            return Ok(GitOutcome::NotRepo);
        }
        let status = self.run(dir, &["status", "--porcelain", "--", "."])?;
        if !status.ok {
            return Err(format!("git status: {}", first_line(&status)));
        }
        let committed = !status.out.trim().is_empty();
        if committed {
            let add = self.run(dir, &["add", "-A", "--", "."])?;
            if !add.ok {
                return Err(format!("git add: {}", first_line(&add)));
            }
            // `-- .` — только файлы папки базы, чужие правки в индексе остаются как были.
            let commit = self.run(dir, &["commit", "-q", "-m", message, "--", "."])?;
            if !commit.ok {
                return Err(format!("git commit: {}", first_line(&commit)));
            }
        }
        let Some(ahead) = self.ahead(dir) else {
            if !committed {
                return Ok(GitOutcome::Nothing); // не ругаемся при каждом проходе
            }
            let branch = self.run(dir, &["rev-parse", "--abbrev-ref", "HEAD"])?;
            let name = branch.out.trim();
            let name = if name.is_empty() { "<ветка>" } else { name };
            return Err(format!("у ветки нет ветки на сервере (upstream): один раз git push -u origin {name}"));
        };
        if ahead == 0 {
            return Ok(GitOutcome::Nothing);
        }
        let push = self.run(dir, &["push", "-q"])?;
        if push.ok {
            return Ok(GitOutcome::Pushed { commits: ahead });
        }
        let low = push.err.to_lowercase();
        if !(low.contains("rejected") || low.contains("non-fast-forward") || low.contains("fetch first")) {
            return Err(format!("git push: {}", first_line(&push)));
        }
        // Сервер ушёл вперёд: подтягиваем его правки под наши и отправляем ещё раз (без --force).
        let pull = self.run(dir, &["pull", "-q", "--rebase", "--autostash"])?;
        if !pull.ok {
            let _ = self.run(dir, &["rebase", "--abort"]);
            return Err("на сервере свои правки тех же файлов — git не свёл их сам; разберите в папке базы: git pull".to_string());
        }
        let commits = self.ahead(dir).unwrap_or(ahead);
        let again = self.run(dir, &["push", "-q"])?;
        if again.ok { Ok(GitOutcome::Pushed { commits }) } else { Err(format!("git push: {}", first_line(&again))) }
    }

    /// Сколько коммитов ветка впереди своей серверной; `None` — у ветки нет upstream (или git не ответил).
    fn ahead(&self, dir: &Path) -> Option<u32> {
        let run = self.run(dir, &["rev-list", "--count", "@{u}..HEAD"]).ok()?;
        if !run.ok {
            return None;
        }
        run.out.trim().parse().ok()
    }

    /// Один запуск git в `dir`: без запросов пароля, сообщения на английском, не дольше `timeout`.
    /// `Err` — git не запустился или не ответил вовремя (текст готов для показа).
    fn run(&self, dir: &Path, args: &[&str]) -> Result<Run, String> {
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
                Ok(None) if started.elapsed() >= self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("git не ответил за {} с — остановлен", self.timeout.as_secs()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(redact_urls(&format!("git: {e}"))),
            }
        };
        let text = |t: std::thread::JoinHandle<String>| t.join().unwrap_or_default();
        Ok(Run { ok: status.success(), out: text(out), err: text(err) })
    }
}

/// Прочитать поток до конца в отдельном потоке.
fn drain<R: Read + Send + 'static>(stream: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut s) = stream {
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
