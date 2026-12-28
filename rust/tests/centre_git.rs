//! Окно «База знаний», когда базу отправляет не программа (1.13.0, проверки 26 и 27 из docs/HISTORY.md «1.13.0»): плитка «GitHub»
//! и колонка таблицы показывают настоящее состояние и тогда, когда папка базы содержит папку программы (читать безопасно, отказ —
//! об отправке); одна и та же ошибка отправки в журнале — раз. Окно без экрана — один `#[test]` со сценариями; правила — отдельными.

mod common;
#[path = "common/centre_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/finder_world.rs"]
mod world;

use common::window::Jobs;
use kit::*;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use ticketboard::autoexport::{self, Part, Report, Written};
use ticketboard::centre::Journal;
use ticketboard::git::{GitOutcome, GitState};
use ticketboard::settings::Settings;
use world::{Env, run};

const PUSH: &str = "Отправить в GitHub сейчас";
const INSIDE: &str = "папка базы содержит папку программы (settings.json, tickets.json) — не отправляю; выберите для базы другую папку";
const NOT_OURS: &str = "отправляет не программа";

/// Репозиторий `work` с «GitHub» (голый репозиторий `remote`): в нём только `.gitignore`, который берёт `tickets/` и `seed.md`, —
/// настройки и доску программы он не берёт.
fn repository(remote: &Path, work: &Path) {
    fs::create_dir_all(work).unwrap();
    git(work, &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
    git(work, &["init", "-q", "-b", "main"]);
    for (k, v) in [("user.name", "Тест"), ("user.email", "test@example.invalid"), ("http.proxy", ""), ("core.autocrlf", "false")] {
        git(work, &["config", k, v]);
    }
    fs::write(work.join(".gitignore"), "*\n!/.gitignore\n!/seed.md\n!/tickets/\n!/tickets/**\n").unwrap();
    fs::write(work.join("seed.md"), "одна\n").unwrap();
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", "init"]);
    git(work, &["remote", "add", "origin", remote.to_str().unwrap()]);
    git(work, &["push", "-q", "-u", "origin", "main"]);
}

/// «Другая программа» отправляет всё, что лежит в папке базы.
fn another_program_sends(work: &Path) {
    git(work, &["add", "-A"]);
    git(work, &["commit", "-q", "-m", "sync"]);
    git(work, &["push", "-q"]);
}

// ---------- 26. правило: состояние папки ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let dir = std::env::temp_dir().join(format!("tb-rs-centre-git-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Tmp(dir)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn chosen(base: &Path, push: bool) -> Settings {
    Settings { knowledge_dir: base.display().to_string(), knowledge_git_push: push, ..Settings::default() }
}

/// Папка базы с правкой и папка программы внутри неё.
fn base_around_the_program(tmp: &Tmp) -> (PathBuf, PathBuf) {
    let (base, program) = (tmp.0.join("base"), tmp.0.join("base").join("app"));
    repository(&tmp.0.join("remote.git"), &base);
    fs::create_dir_all(&program).unwrap();
    fs::write(base.join("seed.md"), "правка\n").unwrap();
    (base, program)
}

#[test]
fn with_the_switch_off_the_state_is_read_though_the_base_contains_the_program() {
    let tmp = Tmp::new("off");
    let (base, program) = base_around_the_program(&tmp);
    for (what, data) in [("папка программы внутри базы", &program), ("папка базы — сама папка программы", &base)]
    {
        let state = autoexport::git_state(&chosen(&base, false), data);
        let GitState::Repo { waiting, .. } = state else {
            panic!("{what}, «отправлять сами» выключено: читать безопасно, а {state:?}")
        };
        assert_eq!(waiting.into_iter().collect::<Vec<_>>(), ["seed.md"], "{what}: что ждёт отправки");
    }
}

#[test]
fn with_the_switch_on_a_base_around_the_program_is_refused_as_before() {
    let tmp = Tmp::new("on");
    let (base, program) = base_around_the_program(&tmp);
    assert_eq!(autoexport::git_state(&chosen(&base, true), &program), GitState::Refused(INSIDE.into()));
    assert_eq!(autoexport::git_state(&chosen(&base, true), &base), GitState::Refused(INSIDE.into()));
}

/// Выключенная отправка снимает только отказ о папке программы: правила подпапки — прежние.
#[test]
fn with_the_switch_off_a_sub_folder_of_a_foreign_repository_is_still_refused() {
    let tmp = Tmp::new("sub");
    let repo = tmp.0.join("repo");
    repository(&tmp.0.join("remote.git"), &repo);
    let (base, program) = (repo.join("kb"), repo.join("kb").join("app"));
    fs::create_dir_all(&program).unwrap();
    let state = autoexport::git_state(&chosen(&base, false), &program);
    assert!(
        matches!(&state, GitState::Refused(why) if why.contains("не его корень и не хранилище Obsidian")),
        "подпапка чужого репозитория без .obsidian: {state:?}"
    );
}

// ---------- 26. окно ----------

/// Программа, у которой папка базы — её собственная папка, в репозитории с «GitHub»; файл открытой заявки выгружен заходом.
#[track_caller]
fn around_itself(name: &str, jobs: &Jobs, push: bool) -> Env {
    let e = boot(name, jobs, Setup { settings: json!({"KnowledgeGitPush": push}), ..Setup::default() });
    repository(&e.dir.join("remote.git"), &e.dir);
    let base = e.dir.display().to_string();
    apply(&e, move |s| s.knowledge_dir = base);
    opened(&e);
    assert!(e.app.auto_export_now(), "заход начат");
    pass_over(&e);
    e.wait("файл заявки в папке базы, окно его прочитало", || {
        rows(&e)[0].base == 1 && tiles(&e)[2].1 != "…"
    });
    e
}

fn the_tile_and_the_table_show_what_waits_and_what_is_sent(jobs: &Jobs) {
    let e = around_itself("cgit-off", jobs, false);
    let t = tiles(&e);
    assert_eq!(t[2].1, "ждут отправки 3 файла", "плитка «GitHub»: {:?}", t[2]);
    // заявка, оглавление месяца и .gitignore, куда заход дописал временные
    assert_eq!(rows(&e)[0].sent, 2, "колонка «GitHub»: файл ждёт отправки");
    assert_eq!(e.app.centre.get_trouble(), "", "отправлять сами не просили — и жаловаться не на что");
    another_program_sends(&e.dir);
    open(&e);
    e.wait("отправленное другой программой видно", || {
        tiles(&e)[2].1 == "всё отправлено" && rows(&e)[0].sent == 1
    });
}

fn the_small_line_says_another_program_sends(jobs: &Jobs) {
    let e = boot("cgit-line", jobs, Setup::default());
    let _rig = Rig::new(&e);
    opened(&e);
    assert_eq!(e.settings()["KnowledgeGitPush"], json!(false), "проверка сама: «отправлять сами» выключено");
    let t = tiles(&e);
    assert_eq!((t[2].3.as_str(), t[2].4), (NOT_OURS, 0), "мелкая строка плитки «GitHub»");
}

fn the_button_still_refuses_to_send(jobs: &Jobs) {
    let e = around_itself("cgit-button", jobs, false);
    let remote = e.dir.join("remote.git");
    let commits = git(&remote, &["rev-list", "--count", "main"]);
    click(&e, PUSH);
    e.wait("кнопка ответила", || !e.app.centre.get_busy() && said(&e).iter().any(|l| l.starts_with("GitHub: ")));
    assert_eq!(said(&e)[0], format!("GitHub: не отправлено — {INSIDE}"), "кнопка отказывает, как раньше");
    assert_eq!(git(&remote, &["rev-list", "--count", "main"]), commits, "на «GitHub» ничего не ушло");
}

fn with_the_switch_on_the_window_refuses_as_before(jobs: &Jobs) {
    let e = around_itself("cgit-on", jobs, true);
    let t = tiles(&e);
    assert_eq!((t[2].0.as_str(), t[2].1.as_str(), t[2].2), ("—", "отправка не выйдет", 3), "плитка «GitHub»");
    assert_eq!(rows(&e)[0].sent, 0, "в колонке — прочерк");
    assert_eq!(e.app.centre.get_trouble(), format!("GitHub: {INSIDE}"), "почему — полосой");
}

#[test]
fn centre_git() {
    run(&[
        ("26: другая программа — плитка и таблица", the_tile_and_the_table_show_what_waits_and_what_is_sent),
        ("26: мелкая строка", the_small_line_says_another_program_sends),
        ("26: кнопка отказывает по-прежнему", the_button_still_refuses_to_send),
        ("26: «отправлять сами» включено", with_the_switch_on_the_window_refuses_as_before),
    ]);
}

// ---------- 27. одна и та же ошибка в журнале — раз ----------

const NO_NET: &str = "GitHub: не отправлено — нет сети";

fn at(minute: u32) -> chrono::DateTime<chrono::FixedOffset> {
    chrono::DateTime::parse_from_rfc3339(&format!("2026-12-23T12:{minute:02}:00+03:00")).unwrap()
}

/// Заход, что записал заявку `id`, и чем кончилась отправка.
fn wrote(id: i32, git: GitOutcome) -> Report {
    let part = Part { written: vec![Written { id, title: "Принтер".into(), new: true }], ..Part::default() };
    Report { open: Some(part), git: Some(git), ..Report::default() }
}

fn failed(why: &str) -> GitOutcome {
    GitOutcome::Failed(why.into())
}

/// Заход, где кроме неудачной отправки ничего.
fn only_git(git: GitOutcome) -> Report {
    Report { open: Some(Part::default()), git: Some(git), ..Report::default() }
}

/// Строки журнала, старые первыми.
fn lines(j: &Journal) -> Vec<String> {
    let mut all: Vec<String> = j.entries().map(|e| e.line.text.clone()).collect();
    all.reverse();
    all
}

fn said_times(j: &Journal, text: &str) -> usize {
    lines(j).iter().filter(|l| *l == text).count()
}

#[test]
fn the_same_failure_is_said_once_while_passes_keep_writing() {
    let mut j = Journal::default();
    j.pass(&wrote(1, failed("нет сети")), at(1));
    j.pass(&wrote(2, failed("нет сети")), at(2));
    j.pass(&wrote(3, failed("нет сети")), at(3));
    assert_eq!(
        lines(&j),
        ["#1 Принтер — добавлена", NO_NET, "#2 Принтер — добавлена", "#3 Принтер — добавлена"],
        "записанное — каждый раз, а та же ошибка отправки — только первый"
    );
}

#[test]
fn a_pass_with_nothing_but_the_same_failure_adds_no_line() {
    let mut j = Journal::default();
    j.pass(&wrote(1, failed("нет сети")), at(1));
    let before = lines(&j);
    j.pass(&only_git(failed("нет сети")), at(2));
    j.pass(&only_git(failed("нет сети")), at(3));
    assert_eq!(lines(&j), before, "ни ошибки заново, ни «Всё свежее» вместо неё");
}

#[test]
fn another_error_is_said() {
    let mut j = Journal::default();
    j.pass(&wrote(1, failed("нет сети")), at(1));
    j.pass(&wrote(2, failed("отказано в доступе")), at(2));
    j.pass(&wrote(3, failed("нет сети")), at(3));
    assert_eq!(said_times(&j, "GitHub: не отправлено — отказано в доступе"), 1, "другая ошибка — новость: {:?}", lines(&j));
    assert_eq!(said_times(&j, NO_NET), 2, "и прежняя после другой — снова: {:?}", lines(&j));
}

#[test]
fn after_a_success_or_nothing_to_send_the_same_failure_is_news_again() {
    for (what, between) in [("отправлено", GitOutcome::Pushed { commits: 1 }), ("отправлять нечего", GitOutcome::Nothing)]
    {
        let mut j = Journal::default();
        j.pass(&wrote(1, failed("нет сети")), at(1));
        j.pass(&wrote(2, failed("нет сети")), at(2));
        j.pass(&wrote(3, between), at(3));
        j.pass(&wrote(4, failed("нет сети")), at(4));
        assert_eq!(said_times(&j, NO_NET), 2, "между ошибками — «{what}»: {:?}", lines(&j));
    }
}

/// Заход, что не отправлял (`git` — None), исхода не меняет.
#[test]
fn a_pass_without_a_push_does_not_make_the_failure_news_again() {
    let mut j = Journal::default();
    j.pass(&wrote(1, failed("нет сети")), at(1));
    j.pass(&Report { git: None, ..wrote(2, GitOutcome::Nothing) }, at(2));
    j.pass(&wrote(3, failed("нет сети")), at(3));
    assert_eq!(said_times(&j, NO_NET), 1, "{:?}", lines(&j));
}

#[test]
fn the_button_always_says_its_result() {
    let mut j = Journal::default();
    j.pass(&wrote(1, failed("нет сети")), at(1));
    j.pushed(&failed("нет сети"), at(2));
    j.pushed(&failed("нет сети"), at(3));
    assert_eq!(said_times(&j, NO_NET), 3, "заход и два нажатия: {:?}", lines(&j));
    j.pass(&wrote(2, failed("нет сети")), at(4));
    assert_eq!(said_times(&j, NO_NET), 3, "заход после кнопки с той же ошибкой её не повторяет: {:?}", lines(&j));
}

/// Строки об этом нет, а когда пробовали в последний раз — видно в плитке.
#[test]
fn the_tile_tells_when_the_failed_push_was_tried_last() {
    let mut j = Journal::default();
    j.pass(&wrote(1, failed("нет сети")), at(1));
    j.pass(&wrote(2, failed("нет сети")), at(7));
    let tiles = ticketboard::centre::tiles(&j, None, &[], &Settings { knowledge_git_push: true, ..Settings::default() }, at(9));
    assert_eq!(tiles[2].detail.text, "не отправлено: 12:07", "проверка сама: время последней попытки");
    assert_eq!(said_times(&j, NO_NET), 1, "а строка в журнале одна: {:?}", lines(&j));
}
