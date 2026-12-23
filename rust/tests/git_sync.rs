//! База знаний уходит на GitHub сама (1.1.0): коммит папки базы и push обычным `git` пользователя. Проверки гоняют
//! настоящий `git` во временных папках; «GitHub» — голый репозиторий. Ожидания берутся из того, что git оставил в
//! репозиториях (log, ls-tree, status), а не из кода.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

use ticketboard::git::{Git, GitOutcome, GitState};

/// Запустить настоящий git в `dir`, вернуть stdout; сбой — паника с текстом (это ошибка подготовки, не проверки).
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git запускается");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Стенд: «GitHub» (`remote.git`), рабочая копия `work`, папка базы `work/kb`, чужая копия `other`.
struct Rig {
    root: PathBuf,
    remote: PathBuf,
    work: PathBuf,
    kb: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Rig {
        let root = std::env::temp_dir().join(format!("tb-git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let remote = root.join("remote.git");
        let work = root.join("work");
        git(&root, &["init", "--bare", "-b", "main", "remote.git"]);
        git(&root, &["clone", "-q", "remote.git", "work"]);
        Rig::identify(&work);
        git(&work, &["checkout", "-q", "-B", "main"]);
        let kb = work.join("kb");
        fs::create_dir_all(&kb).unwrap();
        // база — подпапка хранилища Obsidian: подпапку TicketBoard отправляет, только когда корень — хранилище
        fs::create_dir_all(work.join(".obsidian")).unwrap();
        fs::write(kb.join("seed.md"), "одна\nвторая\nтретья\n").unwrap();
        fs::write(kb.join("gone.md"), "удалим\n").unwrap();
        fs::write(work.join("outside.txt"), "вне базы\n").unwrap();
        fs::write(work.join("staged.txt"), "вне базы 2\n").unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-q", "-m", "init"]);
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        Rig { root, remote, work, kb }
    }

    fn identify(repo: &Path) {
        git(repo, &["config", "user.name", "Тест"]);
        git(repo, &["config", "user.email", "test@example.invalid"]);
        // Прокси окружения не должен подменять сеть (проверка с токеном в адресе).
        git(repo, &["config", "http.proxy", ""]);
        // Git for Windows ставит core.autocrlf=true: после checkout/rebase файл — с CRLF, а проверки сравнивают байты
        git(repo, &["config", "core.autocrlf", "false"]);
    }

    /// Чужая копия: кто-то другой уже отправил `file` с `text` в `main`.
    fn someone_pushed(&self, file: &str, text: &str) {
        git(&self.root, &["clone", "-q", "remote.git", "other"]);
        let other = self.root.join("other");
        Rig::identify(&other);
        let path = other.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        git(&other, &["add", "-A"]);
        git(&other, &["commit", "-q", "-m", "чужой"]);
        git(&other, &["push", "-q", "origin", "main"]);
    }

    fn remote_count(&self) -> u32 {
        git(&self.remote, &["rev-list", "--count", "main"]).parse().unwrap()
    }

    fn remote_file(&self, path: &str) -> String {
        git(&self.remote, &["show", &format!("main:{path}")])
    }

    fn break_origin(&self) {
        git(&self.work, &["remote", "set-url", "origin", self.root.join("nowhere.git").to_str().unwrap()]);
    }

    fn fix_origin(&self) {
        git(&self.work, &["remote", "set-url", "origin", self.remote.to_str().unwrap()]);
    }

    fn sync(&self, message: &str) -> GitOutcome {
        Git::default().sync(&self.kb, message, true)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn failed_text(outcome: GitOutcome) -> String {
    match outcome {
        GitOutcome::Failed(text) => text,
        other => panic!("ждали Failed, получили {other:?}"),
    }
}

// 1. Не репозиторий / нет папки.

#[test]
fn folder_outside_a_repository_is_not_repo_and_gets_no_dot_git() {
    let root = std::env::temp_dir().join(format!("tb-git-norepo-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a.md"), "x").unwrap();
    let outcome = Git::default().sync(&root, "msg", true);
    let has_git = root.join(".git").exists();
    let _ = fs::remove_dir_all(&root);
    assert_eq!(outcome, GitOutcome::NotRepo, "папка не в git — ничего не делаем");
    assert!(!has_git, "в чужой папке не должно появиться .git");
}

#[test]
fn missing_folder_is_not_repo() {
    let missing = std::env::temp_dir().join(format!("tb-git-missing-{}", std::process::id())).join("kb");
    assert_eq!(Git::default().sync(&missing, "msg", true), GitOutcome::NotRepo, "нет папки — не репозиторий");
    assert!(!missing.exists(), "папку никто не создаёт");
}

// 2. Коммит только файлов папки.

#[test]
fn new_modified_and_deleted_files_of_the_folder_are_committed_and_pushed_with_the_message() {
    let rig = Rig::new("commit");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    fs::write(rig.kb.join("seed.md"), "изменённая\n").unwrap();
    fs::remove_file(rig.kb.join("gone.md")).unwrap();
    assert_eq!(rig.sync("База знаний: 3 изменения"), GitOutcome::Pushed { commits: 1 });
    assert_eq!(rig.remote_count(), 2, "на сервере один новый коммит");
    assert_eq!(git(&rig.remote, &["log", "-1", "--format=%s", "main"]), "База знаний: 3 изменения");
    assert_eq!(rig.remote_file("kb/new.md"), "новая");
    assert_eq!(rig.remote_file("kb/seed.md"), "изменённая");
    let files = git(&rig.remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(!files.lines().any(|f| f == "kb/gone.md"), "удалённый файл удалён и на сервере: {files}");
    assert_eq!(git(&rig.work, &["status", "--porcelain"]), "", "у себя после отправки чисто");
}

#[test]
fn files_outside_the_folder_stay_out_of_the_commit_and_keep_their_state() {
    let rig = Rig::new("outside");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    fs::write(rig.work.join("outside.txt"), "правка вне базы\n").unwrap(); // изменён, не в индексе
    fs::write(rig.work.join("staged.txt"), "в индексе\n").unwrap();
    git(&rig.work, &["add", "staged.txt"]); // изменён и в индексе
    assert_eq!(rig.sync("msg"), GitOutcome::Pushed { commits: 1 });
    assert_eq!(rig.remote_file("kb/new.md"), "новая");
    assert_eq!(rig.remote_file("outside.txt"), "вне базы", "чужие файлы в коммит не попали");
    assert_eq!(rig.remote_file("staged.txt"), "вне базы 2", "даже добавленные в индекс");
    // без `git()`: он обрезает края, а у первой строки статуса пробел в начале — смысловой (« M» — изменён, не в индексе)
    let out = Command::new("git").args(["status", "--porcelain"]).current_dir(&rig.work).output().unwrap();
    let status = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(status.lines().any(|l| l == " M outside.txt"), "outside.txt остался изменённым: {status:?}");
    assert!(status.lines().any(|l| l == "M  staged.txt"), "staged.txt остался в индексе: {status:?}");
    assert_eq!(status.lines().count(), 2, "больше ничего: {status:?}");
}

// 3. Push, «ничего», «впереди после неудачи».

#[test]
fn nothing_to_commit_and_not_ahead_does_nothing_and_does_not_touch_the_remote() {
    let rig = Rig::new("nothing");
    rig.break_origin(); // если бы пошли на сервер — получили бы Failed
    assert_eq!(rig.sync("msg"), GitOutcome::Nothing);
    assert_eq!(git(&rig.work, &["rev-list", "--count", "HEAD"]), "1", "нового коммита нет");
    assert_eq!(rig.remote_count(), 1);
}

#[test]
fn changes_only_outside_the_folder_are_nothing() {
    let rig = Rig::new("onlyoutside");
    fs::write(rig.work.join("outside.txt"), "правка вне базы\n").unwrap();
    assert_eq!(rig.sync("msg"), GitOutcome::Nothing, "вне папки — нечего коммитить");
    assert_eq!(git(&rig.work, &["rev-list", "--count", "HEAD"]), "1");
}

#[test]
fn failed_push_is_reported_and_the_commit_stays_for_the_next_time() {
    let rig = Rig::new("pushfail");
    rig.break_origin();
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.starts_with("git push:"), "другие сбои push — «git push: …», а не {text:?}");
    assert_eq!(git(&rig.work, &["rev-list", "--count", "HEAD"]), "2", "свой коммит остался локально");
    assert_eq!(git(&rig.work, &["status", "--porcelain"]), "");
}

#[test]
fn ahead_from_an_earlier_failure_with_nothing_new_is_pushed() {
    let rig = Rig::new("retry");
    rig.break_origin();
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    failed_text(rig.sync("msg"));
    rig.fix_origin();
    assert_eq!(rig.sync("msg2"), GitOutcome::Pushed { commits: 1 }, "нового нет, но прошлый коммит уходит");
    assert_eq!(rig.remote_count(), 2);
    assert_eq!(rig.remote_file("kb/new.md"), "новая");
}

#[test]
fn pushed_counts_the_left_over_commit_and_the_new_one() {
    let rig = Rig::new("two");
    rig.break_origin();
    fs::write(rig.kb.join("one.md"), "раз\n").unwrap();
    failed_text(rig.sync("первый"));
    rig.fix_origin();
    fs::write(rig.kb.join("two.md"), "два\n").unwrap();
    assert_eq!(rig.sync("второй"), GitOutcome::Pushed { commits: 2 });
    assert_eq!(rig.remote_count(), 3);
    assert_eq!(rig.remote_file("kb/one.md"), "раз");
    assert_eq!(rig.remote_file("kb/two.md"), "два");
}

// 4. Сервер ушёл вперёд.

#[test]
fn rejected_push_is_rebased_and_pushed_again_without_force() {
    let rig = Rig::new("rebase");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    let outcome = rig.sync("msg");
    assert!(matches!(outcome, GitOutcome::Pushed { .. }), "после pull --rebase отправлено: {outcome:?}");
    assert_eq!(rig.remote_count(), 3, "init + чужой + наш, чужой не потерян");
    assert_eq!(rig.remote_file("kb/theirs.md"), "чужая");
    assert_eq!(rig.remote_file("kb/mine.md"), "моя");
    assert_eq!(git(&rig.remote, &["rev-list", "--merges", "--count", "main"]), "0", "история линейная (rebase)");
}

#[test]
fn rebase_conflict_is_aborted_and_explained_and_nothing_is_forced() {
    let rig = Rig::new("conflict");
    rig.someone_pushed("kb/seed.md", "их версия\n");
    let theirs = git(&rig.remote, &["rev-parse", "main"]);
    fs::write(rig.kb.join("seed.md"), "наша версия\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("git pull"), "подсказка — git pull в папке базы: {text:?}");
    let gitdir = rig.work.join(".git");
    assert!(!gitdir.join("rebase-merge").exists() && !gitdir.join("rebase-apply").exists(), "rebase прерван");
    assert_eq!(git(&rig.work, &["status", "--porcelain"]), "", "как до pull: чисто");
    assert_eq!(fs::read_to_string(rig.kb.join("seed.md")).unwrap(), "наша версия\n", "наш коммит на месте");
    assert_eq!(git(&rig.work, &["rev-list", "--count", "HEAD"]), "2", "наш коммит цел, чужой не подмешан");
    assert_eq!(git(&rig.remote, &["rev-parse", "main"]), theirs, "сервер не тронут, force не было");
}

// 5. Нет ветки на сервере.

#[test]
fn branch_without_upstream_is_a_failure_naming_upstream() {
    let rig = Rig::new("noupstream");
    git(&rig.work, &["checkout", "-q", "-b", "feature"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("upstream"), "текст называет upstream: {text:?}");
    assert_eq!(git(&rig.remote, &["branch", "--format=%(refname:short)"]), "main", "на сервере только main");
}

// 6–8. Поддельный git.

#[test]
fn missing_git_program_is_reported_in_russian() {
    let rig = Rig::new("nogit");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let git = Git { program: rig.root.join("no-such-git"), timeout: Duration::from_secs(5) };
    let text = failed_text(git.sync(&rig.kb, "msg", true));
    assert!(text.starts_with("git не найден"), "ждали «git не найден …», получили {text:?}");
}

#[cfg(unix)]
fn fake_git(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("fake-git");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn git_that_runs_longer_than_the_timeout_is_killed_and_reported() {
    // срок — у сетевых шагов (push): они ждут сеть и пароль; локальные коммит и индекс не убиваются никогда
    let rig = Rig::new("timeout");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let program = wrapper_git(&rig.root, "push", "exec sleep 30");
    let git_ = Git { program, timeout: Duration::from_secs(1) };
    let started = Instant::now();
    let outcome = git_.sync(&rig.kb, "msg", true);
    assert!(started.elapsed() < Duration::from_secs(10), "ждать 30 с нельзя: {:?}", started.elapsed());
    let text = failed_text(outcome);
    assert!(text.contains("git") && text.contains('1'), "«git не ответил за 1 с»: {text:?}");
    assert_eq!(git(&rig.work, &["rev-list", "--count", "HEAD"]), "2", "коммит сделан до push и остался");
    assert!(!rig.work.join(".git/index.lock").exists(), "индекс не заперт");
}

#[cfg(unix)]
#[test]
fn local_steps_have_no_time_limit_so_the_index_is_never_left_locked() {
    // `git add` на большой базе (антивирус, LFS) идёт дольше срока — его не убивают: иначе остался бы .git/index.lock
    let rig = Rig::new("slowadd");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let program = wrapper_git(&rig.root, "add", "sleep 2");
    let git = Git { program, timeout: Duration::from_secs(1) };
    assert_eq!(git.sync(&rig.kb, "msg", true), GitOutcome::Pushed { commits: 1 }, "медленный add дождались");
    assert!(!rig.work.join(".git/index.lock").exists());
    assert_eq!(rig.remote_file("kb/new.md"), "новая");
}

#[cfg(unix)]
#[test]
fn a_url_with_credentials_in_git_output_is_masked_up_to_the_at_sign() {
    // настоящий git 2.43 сам прячет пароль в адресе, но старый или чужой (LFS, помощник) может напечатать как есть
    let rig = Rig::new("mask");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let say = "fatal: unable to access 'https://user:s3cret@example.invalid/x.git/' and ssh://tok3n@host.invalid:22/r";
    let program = wrapper_git(&rig.root, "push", &format!("echo \"{say}\" >&2\nexit 1"));
    let git_ = Git { program, timeout: Duration::from_secs(20) };
    assert_eq!(
        failed_text(git_.sync(&rig.kb, "msg", true)),
        "git push: fatal: unable to access 'https://***@example.invalid/x.git/' and ssh://***@host.invalid:22/r"
    );
}

#[cfg(unix)]
#[test]
fn the_failure_text_skips_git_hints_and_takes_the_real_error() {
    let rig = Rig::new("hint");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let program = wrapper_git(&rig.root, "push", "printf 'hint: подсказка\\nerror: real failure\\n' >&2\nexit 1");
    let git = Git { program, timeout: Duration::from_secs(20) };
    assert_eq!(failed_text(git.sync(&rig.kb, "msg", true)), "git push: error: real failure");
}

#[cfg(target_os = "linux")]
#[test]
fn every_git_process_gets_no_prompt_english_messages_and_null_stdin() {
    let rig = Rig::new("env");
    let log = rig.root.join("env.log");
    let body = format!(
        "{{ echo \"PROMPT=$GIT_TERMINAL_PROMPT\"; echo \"LC=$LC_ALL\"; echo \"STDIN=$(readlink /proc/$$/fd/0)\"; echo \"ARGS=$*\"; }} >> '{}'\nexit 1",
        log.display()
    );
    let git = Git { program: fake_git(&rig.root, &body), timeout: Duration::from_secs(5) };
    let _ = git.sync(&rig.kb, "msg", true);
    let text = fs::read_to_string(&log).unwrap_or_default();
    assert!(text.contains("ARGS="), "git вообще был запущен: {text:?}");
    let runs = text.matches("ARGS=").count();
    assert_eq!(text.matches("PROMPT=0\n").count(), runs, "GIT_TERMINAL_PROMPT=0 в каждом запуске: {text}");
    assert_eq!(text.matches("LC=C\n").count(), runs, "LC_ALL=C в каждом запуске: {text}");
    assert_eq!(text.matches("STDIN=/dev/null\n").count(), runs, "stdin пустой в каждом запуске: {text}");
}

// 9. Пароль не попадает в текст.

fn push_failure_with_remote_url(name: &str, url: &str, secret: &str) {
    let rig = Rig::new(name);
    git(&rig.work, &["remote", "set-url", "origin", url]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(!text.contains(secret), "пароль/токен в тексте сбоя: {text:?}");
}

#[test]
fn credentials_user_and_password_in_the_url_never_reach_the_failure_text() {
    push_failure_with_remote_url("cred1", "https://user:s3cret-token@127.0.0.1:9/x.git", "s3cret-token");
}

#[test]
fn credentials_token_only_in_the_url_never_reach_the_failure_text() {
    push_failure_with_remote_url("cred2", "https://s3cret-token2@127.0.0.1:9/x.git", "s3cret-token2");
}

// ---- Раунд 1.1.0, исправления по ревью (карта F-git) ----

impl Rig {
    fn sync_with(&self, dir: &Path, subfolder_ok: bool) -> GitOutcome {
        Git::default().sync(dir, "msg", subfolder_ok)
    }

    fn local_count(&self) -> String {
        git(&self.work, &["rev-list", "--count", "HEAD"])
    }
}

/// Поддельный git: на команду `sub` делает `body`, остальное отдаёт настоящему git.
#[cfg(unix)]
fn wrapper_git(dir: &Path, sub: &str, body: &str) -> PathBuf {
    fake_git(dir, &format!("if [ \"$1\" = {sub} ]; then\n{body}\nfi\nexec git \"$@\""))
}

// G1. Папка базы — подпапка репозитория, а настройка этого не разрешает.

#[test]
fn g1_subfolder_is_not_repo_when_the_setting_does_not_allow_it_and_nothing_is_committed() {
    let rig = Rig::new("g1sub");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    assert_eq!(rig.sync_with(&rig.kb, false), GitOutcome::NotRepo, "подпапка чужого репозитория — не наш репозиторий");
    assert_eq!(rig.local_count(), "1", "ничего не закоммичено");
    assert!(git(&rig.work, &["status", "--porcelain"]).contains("kb/"), "файл остался неотслеживаемым");
}

#[test]
fn g1_repository_top_level_works_when_the_setting_does_not_allow_subfolders() {
    let rig = Rig::new("g1top");
    fs::write(rig.work.join("top.md"), "верхняя\n").unwrap();
    assert_eq!(rig.sync_with(&rig.work, false), GitOutcome::Pushed { commits: 1 });
    assert_eq!(rig.remote_file("top.md"), "верхняя");
}

// G2. Не отправляем чужие неотправленные коммиты.

#[test]
fn g2_own_unpushed_commit_outside_the_folder_blocks_the_push() {
    let rig = Rig::new("g2own");
    fs::write(rig.work.join("outside.txt"), "личная правка\n").unwrap();
    git(&rig.work, &["commit", "-q", "-am", "личный коммит"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("вне папки базы"), "объясняем, почему не отправили: {text:?}");
    assert_eq!(rig.remote_count(), 1, "личный коммит на сервер не попал");
    assert_eq!(rig.remote_file("outside.txt"), "вне базы");
}

#[test]
fn g2_own_unpushed_commit_outside_the_folder_blocks_the_push_even_with_nothing_new() {
    let rig = Rig::new("g2idle");
    fs::write(rig.work.join("outside.txt"), "личная правка\n").unwrap();
    git(&rig.work, &["commit", "-q", "-am", "личный коммит"]);
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("вне папки базы"), "{text:?}");
    assert_eq!(rig.remote_count(), 1);
}

#[test]
fn g2_push_default_matching_does_not_push_other_branches() {
    let rig = Rig::new("g2match");
    git(&rig.work, &["checkout", "-q", "-b", "side"]);
    git(&rig.work, &["push", "-q", "-u", "origin", "side"]);
    fs::write(rig.work.join("outside.txt"), "в другой ветке\n").unwrap();
    git(&rig.work, &["commit", "-q", "-am", "в side"]);
    git(&rig.work, &["checkout", "-q", "main"]);
    git(&rig.work, &["config", "push.default", "matching"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    assert_eq!(rig.sync("msg"), GitOutcome::Pushed { commits: 1 });
    assert_eq!(rig.remote_file("kb/new.md"), "новая");
    assert_eq!(git(&rig.remote, &["rev-list", "--count", "side"]), "1", "ветка side не отправлена");
}

// G3. Сервер новее, а в репозитории есть чужие несохранённые правки.

#[test]
fn g3_rejected_push_with_a_modified_file_outside_is_not_pulled_and_the_file_is_untouched() {
    let rig = Rig::new("g3mod");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    fs::write(rig.work.join("outside.txt"), "правка вне базы\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("несохранённые правки"), "{text:?}");
    assert_eq!(git(&rig.work, &["stash", "list"]), "", "stash не создаётся");
    // без `git()`: он обрезает края, а пробел в начале строки статуса — смысловой (« M» — изменён, не в индексе)
    let out = Command::new("git").args(["status", "--porcelain"]).current_dir(&rig.work).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), " M outside.txt\n", "файл как был");
    assert_eq!(fs::read_to_string(rig.work.join("outside.txt")).unwrap(), "правка вне базы\n");
    assert!(!rig.kb.join("theirs.md").exists(), "pull не делали");
    assert_eq!(rig.remote_count(), 2, "наш коммит на сервер не ушёл");
}

#[test]
fn g3_rejected_push_with_a_staged_file_outside_is_not_pulled_and_stays_staged() {
    let rig = Rig::new("g3staged");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    fs::write(rig.work.join("staged.txt"), "в индексе\n").unwrap();
    git(&rig.work, &["add", "staged.txt"]);
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("несохранённые правки"), "{text:?}");
    assert_eq!(git(&rig.work, &["stash", "list"]), "");
    assert_eq!(git(&rig.work, &["status", "--porcelain"]), "M  staged.txt", "остался в индексе");
    assert!(!rig.kb.join("theirs.md").exists(), "pull не делали");
}

#[test]
fn g3_an_untracked_file_outside_does_not_block_the_pull_and_stays() {
    // `pull --rebase` неотслеживаемые файлы не трогает: в хранилище Obsidian их бывает много, отправку они не держат
    let rig = Rig::new("g3untracked");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    fs::write(rig.work.join("draft.txt"), "черновик вне базы\n").unwrap();
    assert!(matches!(rig.sync("msg"), GitOutcome::Pushed { .. }), "неотслеживаемый файл вне базы — не помеха");
    assert!(rig.kb.join("theirs.md").exists(), "pull сделан");
    assert_eq!(fs::read_to_string(rig.work.join("draft.txt")).unwrap(), "черновик вне базы\n", "файл на месте, как был");
    assert_eq!(rig.remote_count(), 3, "чужой и наш коммиты на сервере");
}

// G4. Pull упал без конфликта.

#[cfg(unix)]
#[test]
fn g4_pull_failing_without_a_conflict_is_reported_as_git_pull_failure() {
    // подтянуть сервер — fetch (сеть, со сроком) и rebase (локально, без срока): упал fetch — так и сказано
    let rig = Rig::new("g4net");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    let program = wrapper_git(&rig.root, "fetch", "echo 'fatal: simulated network failure' >&2\nexit 1");
    let git_ = Git { program, timeout: Duration::from_secs(20) };
    let text = failed_text(git_.sync(&rig.kb, "msg", true));
    assert!(text.starts_with("git fetch:"), "ждали «git fetch: …», получили {text:?}");
    assert!(text.contains("simulated network failure"), "{text:?}");
    let gitdir = rig.work.join(".git");
    assert!(!gitdir.join("rebase-merge").exists() && !gitdir.join("rebase-apply").exists());
    assert_eq!(rig.local_count(), "2", "наш коммит на месте");
}

// G5. «Нечего отправлять» не прячет то, что отправлять некуда или git не ответил.

#[test]
fn g5_no_upstream_with_nothing_new_is_still_a_failure_on_every_pass() {
    let rig = Rig::new("g5noup");
    git(&rig.work, &["checkout", "-q", "-b", "feature"]);
    for pass in 1..=2 {
        let text = failed_text(rig.sync("msg"));
        assert!(text.contains("upstream"), "проход {pass}: {text:?}");
        assert!(text.contains("feature"), "проход {pass}: текст называет ветку: {text:?}");
    }
}

#[test]
fn g5_detached_head_with_a_change_is_a_failure_and_nothing_is_committed() {
    let rig = Rig::new("g5detached");
    git(&rig.work, &["checkout", "-q", "--detach"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("detached HEAD"), "{text:?}");
    assert_eq!(rig.local_count(), "1", "коммит на оторванной HEAD не создан");
    assert!(git(&rig.work, &["status", "--porcelain"]).contains("kb/"), "файл остался неотслеживаемым");
}

#[cfg(unix)]
#[test]
fn g5_rev_list_that_does_not_answer_is_a_failure_never_nothing() {
    let rig = Rig::new("g5revlist");
    let program = wrapper_git(&rig.root, "rev-list", "echo 'fatal: broken repository' >&2\nexit 1");
    let git_ = Git { program, timeout: Duration::from_secs(20) };
    let text = failed_text(git_.sync(&rig.kb, "msg", true));
    assert!(text.contains("broken repository"), "{text:?}");
}

// ---- Финальная проверка ведущего (1.1.0) ----

#[test]
fn our_commits_are_not_signed_even_if_the_repository_asks_for_signing() {
    // commit.gpgsign=true: подпись открыла бы окно пароля GPG из трея (или упала бы) — свои коммиты TicketBoard не подписывает
    let rig = Rig::new("gpgsign");
    git(&rig.work, &["config", "commit.gpgsign", "true"]);
    git(&rig.work, &["config", "gpg.format", "openpgp"]); // не SSH-ключ из глобальных настроек машины
    git(&rig.work, &["config", "gpg.program", "false"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    assert_eq!(rig.sync("msg"), GitOutcome::Pushed { commits: 1 });
}

#[cfg(unix)]
#[test]
fn a_local_step_that_never_returns_is_stopped_late_and_leaves_no_lock() {
    // зависший коммит (хук, окно пароля) не держит заход вечно: срок локальных шагов — пять сетевых; после — замок снят
    let rig = Rig::new("hungcommit");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    // `commit` — где угодно среди аргументов: перед ним бывает `-c commit.gpgsign=false`
    let body = "for a in \"$@\"; do\nif [ \"$a\" = commit ]; then\ntouch \"$(git rev-parse --git-path index.lock)\"\nexec sleep 60\nfi\ndone\nexec git \"$@\"";
    let git_ = Git { program: fake_git(&rig.root, body), timeout: Duration::from_secs(1) };
    let started = Instant::now();
    let text = failed_text(git_.sync(&rig.kb, "msg", true));
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(4) && took < Duration::from_secs(30), "локальный срок — 5 сетевых: {took:?}");
    assert!(text.contains("не ответил"), "{text:?}");
    assert!(!rig.work.join(".git/index.lock").exists(), "замок, оставленный убитым коммитом, снят");
}

#[cfg(unix)]
#[test]
fn a_fetch_that_hangs_after_a_rejected_push_is_killed_by_the_time_limit() {
    // fetch — сетевой шаг: висит (нет сети, ждёт вход) — убит по сроку, заход не держит очередь вечно
    let rig = Rig::new("fetchhang");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    let git_ = Git { program: wrapper_git(&rig.root, "fetch", "exec sleep 30"), timeout: Duration::from_secs(1) };
    let started = Instant::now();
    let text = failed_text(git_.sync(&rig.kb, "msg", true));
    assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    assert!(text.contains("не ответил"), "{text:?}");
}

#[test]
fn a_local_branch_named_otherwise_pushes_to_its_own_server_branch() {
    // локальная `kb` следит за `origin/main`: push идёт в main, а не создаёт на сервере ветку kb
    let rig = Rig::new("othername");
    git(&rig.work, &["checkout", "-q", "-b", "kb", "--track", "origin/main"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    assert_eq!(rig.sync("msg"), GitOutcome::Pushed { commits: 1 });
    assert_eq!(rig.remote_file("kb/new.md"), "новая", "ушло в main");
    let branches = git(&rig.remote, &["branch", "--list"]);
    assert!(!branches.contains("kb"), "ветка kb на сервере не появилась: {branches:?}");
}

#[test]
fn an_upstream_without_its_remote_is_named_as_missing() {
    // настроена только ветка на сервере (merge), а remote нет — та же подсказка, а не push в пустоту
    let rig = Rig::new("halfup");
    git(&rig.work, &["config", "--unset", "branch.main.remote"]);
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("upstream") && text.contains("main"), "{text:?}");
}

#[cfg(unix)]
#[test]
fn a_rebase_that_fails_without_stopping_is_reported_as_it_is() {
    // rebase упал, но не остановился на конфликте: это не «на сервере свои правки», а ошибка git как есть, без --abort
    let rig = Rig::new("rebasefail");
    rig.someone_pushed("kb/theirs.md", "чужая\n");
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    let body = "if [ \"$1\" = rebase ] && [ \"$2\" = -q ]; then\necho 'fatal: simulated rebase failure' >&2\nexit 1\nfi\nexec git \"$@\"";
    let git_ = Git { program: fake_git(&rig.root, body), timeout: Duration::from_secs(20) };
    assert_eq!(failed_text(git_.sync(&rig.kb, "msg", true)), "git rebase: fatal: simulated rebase failure");
}

#[test]
fn a_clone_of_an_empty_github_repository_gets_its_first_push() {
    // самый естественный путь: пустой репозиторий на GitHub, клон — папка базы; ветка ещё «не родилась», @{u} нет
    let root = std::env::temp_dir().join(format!("tb-git-empty-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "--bare", "-b", "main", "remote.git"]);
    git(&root, &["clone", "-q", "remote.git", "work"]);
    let work = root.join("work");
    Rig::identify(&work);
    fs::write(work.join("OPEN.md"), "# Открытые\n").unwrap();
    assert_eq!(Git::default().sync(&work, "первая", false), GitOutcome::Pushed { commits: 1 });
    assert_eq!(git(&root.join("remote.git"), &["show", "main:OPEN.md"]), "# Открытые");
    assert_eq!(Git::default().sync(&work, "вторая", false), GitOutcome::Nothing, "дальше — как обычно");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn upstream_files_fetched_by_someone_else_are_not_taken_for_own_commits() {
    // IDE подтянула чужой коммит вне базы (origin/main впереди): это не «ваши неотправленные коммиты»
    let rig = Rig::new("fetchedahead");
    rig.someone_pushed("CLAUDE.md", "агент\n");
    git(&rig.work, &["fetch", "-q"]);
    fs::write(rig.kb.join("mine.md"), "моя\n").unwrap();
    assert!(matches!(rig.sync("msg"), GitOutcome::Pushed { .. }), "подтянули и отправили");
    assert_eq!(rig.remote_file("kb/mine.md"), "моя");
    assert_eq!(rig.remote_file("CLAUDE.md"), "агент");
}

#[test]
fn a_file_moved_into_the_folder_from_outside_is_not_pushed() {
    // переименование показывает только новый путь (внутри базы), а удаление снаружи ушло бы на сервер
    let rig = Rig::new("renamein");
    git(&rig.work, &["mv", "outside.txt", "kb/outside.txt"]);
    git(&rig.work, &["commit", "-q", "-m", "своё: перенёс"]);
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("вне папки базы"), "{text:?}");
    assert_eq!(rig.remote_count(), 1, "ничего не отправлено");
}

#[test]
fn a_subfolder_of_a_repository_that_is_not_an_obsidian_vault_is_left_alone() {
    // папка базы, выбранная внутри чужого репозитория (код компании): переписка туда не уходит — и это сказано, а не молча
    let rig = Rig::new("notvault");
    fs::remove_dir_all(rig.work.join(".obsidian")).unwrap();
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    let text = failed_text(rig.sync("msg"));
    assert!(text.contains("Obsidian") && text.contains("корнем"), "что не так и что сделать: {text:?}");
    assert_eq!(rig.local_count(), "1", "ничего не закоммичено");
    assert_eq!(rig.remote_count(), 1);
}

// ---------- Состояние для окна «База знаний» (1.5.0, проверка 7): только чтение ----------

/// Что ждёт отправки и когда была последняя; не репозиторий или отказ — паника.
fn waiting(rig: &Rig, dir: &Path) -> Vec<String> {
    match Git::default().state(dir, true) {
        GitState::Repo { waiting, .. } => waiting.into_iter().collect(),
        other => panic!("ждали репозиторий {}: {other:?}", rig.root.display()),
    }
}

fn refused(state: GitState) -> String {
    match state {
        GitState::Refused(text) => text,
        other => panic!("ждали отказ, получили {other:?}"),
    }
}

#[test]
fn state_of_a_sent_folder_names_the_server_the_address_and_the_last_commit_of_the_folder() {
    let rig = Rig::new("st-clean");
    let sent = git(&rig.work, &["log", "-1", "--format=%cI"]);
    // чужой коммит вне папки базы — не «последняя отправка базы»
    fs::write(rig.work.join("outside.txt"), "правка\n").unwrap();
    let later = Command::new("git")
        .args(["commit", "-q", "-am", "вне базы"])
        .env("GIT_COMMITTER_DATE", "2031-01-01T00:00:00+00:00")
        .current_dir(&rig.work)
        .status()
        .unwrap();
    assert!(later.success());
    git(&rig.work, &["push", "-q"]);
    let GitState::Repo { server, address, waiting, sent: at } = Git::default().state(&rig.kb, true) else {
        panic!("репозиторий")
    };
    assert_eq!(server, "origin/main");
    assert_eq!(address, git(&rig.work, &["remote", "get-url", "origin"]));
    assert!(waiting.is_empty(), "{waiting:?}");
    assert_eq!(at, Some(chrono::DateTime::parse_from_rfc3339(&sent).unwrap()));
}

#[test]
fn state_lists_changed_new_deleted_and_committed_files_from_the_folder_root() {
    let rig = Rig::new("st-wait");
    let month = rig.kb.join("tickets").join("2026-12");
    fs::create_dir_all(&month).unwrap();
    fs::write(month.join("5 — Не печатает «принтер».md"), "а\n").unwrap();
    git(&rig.work, &["add", "-A"]);
    git(&rig.work, &["commit", "-q", "-m", "ещё не ушло"]);
    fs::write(rig.kb.join("seed.md"), "правка\n").unwrap();
    fs::remove_file(rig.kb.join("gone.md")).unwrap();
    fs::write(month.join("6 — Новая.md"), "б\n").unwrap();
    fs::write(rig.work.join("outside.txt"), "вне базы — не в счёт\n").unwrap();
    fs::write(rig.work.join("чужой.md"), "и новый вне базы\n").unwrap();
    assert_eq!(
        waiting(&rig, &rig.kb),
        ["gone.md", "seed.md", "tickets/2026-12/5 — Не печатает «принтер».md", "tickets/2026-12/6 — Новая.md"]
    );
}

#[test]
fn state_of_a_renamed_file_waits_under_both_names() {
    let rig = Rig::new("st-rename");
    git(&rig.work, &["mv", "kb/seed.md", "kb/новое имя.md"]);
    assert_eq!(waiting(&rig, &rig.kb), ["seed.md", "новое имя.md"]);
}

#[test]
fn state_after_a_sync_has_nothing_waiting() {
    let rig = Rig::new("st-sync");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    assert_eq!(waiting(&rig, &rig.kb), ["new.md"]);
    assert_eq!(rig.sync("msg"), GitOutcome::Pushed { commits: 1 });
    assert_eq!(waiting(&rig, &rig.kb), Vec::<String>::new());
}

#[test]
fn state_of_the_root_folder_keeps_the_paths_as_they_are() {
    let rig = Rig::new("st-root");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    fs::write(rig.work.join("top.md"), "верхняя\n").unwrap();
    assert_eq!(waiting(&rig, &rig.work), ["kb/new.md", "top.md"]);
}

#[test]
fn state_before_the_first_push_waits_for_everything_and_was_never_sent() {
    let root = std::env::temp_dir().join(format!("tb-git-st-empty-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "--bare", "-b", "main", "remote.git"]);
    git(&root, &["clone", "-q", "remote.git", "work"]);
    let work = root.join("work");
    Rig::identify(&work);
    git(&work, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let of = || match Git::default().state(&work, false) {
        GitState::Repo { waiting, sent, .. } => (waiting.into_iter().collect::<Vec<_>>(), sent),
        other => panic!("{other:?}"),
    };
    assert_eq!(of(), (vec![], None), "пустой клон");
    fs::write(work.join("a.md"), "а\n").unwrap();
    assert_eq!(of(), (vec!["a.md".to_string()], None), "коммитов ещё нет");
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-q", "-m", "первый"]);
    assert_eq!(of(), (vec!["a.md".to_string()], None), "коммит есть, а на сервере ещё ничего");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn state_refuses_what_sync_refuses_with_the_same_words() {
    let rig = Rig::new("st-refuse");
    assert_eq!(Git::default().state(&rig.kb, false), GitState::NotRepo, "подпапка, которую никто не выбирал");
    assert_eq!(Git::default().state(&rig.root.join("нет"), true), GitState::NotRepo, "папки нет");
    assert_eq!(Git::default().state(&rig.root, true), GitState::NotRepo, "не репозиторий");
    let same = |what: &str| {
        let state = refused(Git::default().state(&rig.kb, true));
        assert_eq!(state, failed_text(rig.sync("msg")), "{what}");
        state
    };
    git(&rig.work, &["checkout", "-q", "--detach"]);
    assert!(same("не на ветке").contains("detached"));
    git(&rig.work, &["checkout", "-q", "main"]);
    git(&rig.work, &["branch", "--unset-upstream"]);
    assert!(same("нет ветки сервера").contains("upstream"));
    git(&rig.work, &["branch", "-u", "origin/main"]);
    fs::write(rig.work.join("outside.txt"), "личная правка\n").unwrap();
    git(&rig.work, &["commit", "-q", "-am", "личный коммит"]);
    assert!(same("свои коммиты вне базы").contains("вне папки базы"));
    fs::remove_dir_all(rig.work.join(".obsidian")).unwrap();
    assert!(same("не хранилище Obsidian").contains("Obsidian"));
    let none = Git { program: PathBuf::from("/nonexistent/tb-git"), timeout: Duration::from_secs(5) };
    assert!(refused(none.state(&rig.kb, true)).starts_with("git не найден"));
}

#[test]
fn state_never_shows_the_login_or_the_password_of_the_address() {
    let rig = Rig::new("st-secret");
    git(&rig.work, &["remote", "set-url", "origin", "https://me:ghp_SECRET@github.com/me/kb.git"]);
    let GitState::Repo { address, .. } = Git::default().state(&rig.kb, true) else { panic!("репозиторий") };
    assert_eq!(address, "https://***@github.com/me/kb.git");
}

#[test]
fn state_changes_nothing_and_does_not_go_to_the_server() {
    let rig = Rig::new("st-read");
    fs::write(rig.kb.join("new.md"), "новая\n").unwrap();
    // тот же текст, другое время файла: обычный `git status` переписал бы индекс
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(rig.kb.join("seed.md"), "одна\nвторая\nтретья\n").unwrap();
    rig.break_origin(); // сервера нет — а состояние всё равно есть
    let index = rig.work.join(".git").join("index");
    let before = (fs::read(&index).unwrap(), git(&rig.work, &["rev-parse", "HEAD"]));
    fs::write(rig.work.join(".git").join("index.lock"), "").unwrap(); // в это время пишет заход или сам пользователь
    assert_eq!(waiting(&rig, &rig.kb), ["new.md"]);
    fs::remove_file(rig.work.join(".git").join("index.lock")).unwrap();
    assert_eq!((fs::read(&index).unwrap(), git(&rig.work, &["rev-parse", "HEAD"])), before);
}
