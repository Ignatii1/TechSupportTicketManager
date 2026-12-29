//! Правила окна «База знаний» (1.5.0, docs/HISTORY.md «1.5.0», проверки 1–5): строки журнала из итога захода, журнал, плитки, таблица
//! открытых, почему база не обновляется. У C# такого окна нет — ожидания из решений раунда.

use chrono::{DateTime, TimeZone, Utc};
use std::collections::{BTreeSet, HashMap};
use ticketboard::autoexport::{Part, Report, Written};
use ticketboard::board::{Priority, Status};
use ticketboard::centre::{self, Journal, KEPT, Look, Sent, Tile, Tone};
use ticketboard::export::ask::Place;
use ticketboard::export::closed::ExportReach;
use ticketboard::export::files::Volume;
use ticketboard::export::texts_queue::Outcome;
use ticketboard::git::{GitOutcome, GitState};
use ticketboard::intraservice::Date;
use ticketboard::knowledge::OpenCard;
use ticketboard::settings::Settings;

fn date(text: &str) -> Date {
    DateTime::parse_from_rfc3339(&format!("{text}:00+03:00")).unwrap()
}

fn now() -> Date {
    date("2026-12-23T12:10")
}

fn wrote(id: i32, title: &str, new: bool) -> Written {
    Written { id, title: title.into(), new }
}

fn many(added: i32, updated: i32) -> Vec<Written> {
    (0..added + updated).map(|i| wrote(100 + i, "Т", i < added)).collect()
}

fn part(written: Vec<Written>) -> Option<Part> {
    Some(Part { written, ..Part::default() })
}

fn failed(error: &str) -> Option<Part> {
    Some(Part { error: error.into(), ..Part::default() })
}

fn said(report: &Report) -> Vec<(Tone, String)> {
    centre::lines(report).into_iter().map(|l| (l.tone, l.text)).collect()
}

fn one(tone: Tone, text: &str) -> Vec<(Tone, String)> {
    vec![(tone, text.into())]
}

// ---------- 1. строки журнала ----------

#[test]
fn every_written_ticket_is_named_until_there_are_more_than_five() {
    let r = Report {
        open: part(vec![wrote(702205, "Медленно открывается 1С", true), wrote(702180, "Не печатает принтер", false)]),
        ..Report::default()
    };
    assert_eq!(
        said(&r),
        [
            (Tone::Plain, "#702205 Медленно открывается 1С — добавлена".to_string()),
            (Tone::Plain, "#702180 Не печатает принтер — обновлена".to_string())
        ]
    );
    let r = Report { closed: part(vec![wrote(7, "Сканер", true), wrote(8, "Почта", false)]), ..Report::default() };
    assert_eq!(
        said(&r),
        [(Tone::Plain, "#7 Сканер — закрыта, добавлена".to_string()), (Tone::Plain, "#8 Почта — закрыта, обновлена".to_string())],
        "закрытую не спутать с открытой"
    );
    assert_eq!(said(&Report { open: part(many(5, 0)), ..Report::default() }).len(), 5, "пять — ещё по одной");
    assert_eq!(said(&Report { open: part(many(4, 2)), ..Report::default() }), one(Tone::Plain, "Открытые: добавлено 4, обновлено 2"));
    assert_eq!(said(&Report { open: part(many(6, 0)), ..Report::default() }), one(Tone::Plain, "Открытые: добавлено 6"));
    assert_eq!(said(&Report { closed: part(many(0, 6)), ..Report::default() }), one(Tone::Plain, "Закрытые: обновлено 6"));
}

#[test]
fn a_ticket_title_stays_on_one_line() {
    let r = Report { open: part(vec![wrote(5, "Первая\r\nвторая", true)]), ..Report::default() };
    assert_eq!(said(&r), one(Tone::Plain, "#5 Первая вторая — добавлена"));
}

#[test]
fn troubles_are_told_in_words_after_what_was_written() {
    let r = Report {
        closed: Some(Part {
            written: vec![wrote(7, "Сканер", true)], error: "нет связи\nс сервером".into(), skipped: 2, more: true
        }),
        ..Report::default()
    };
    assert_eq!(
        said(&r),
        [
            (Tone::Plain, "#7 Сканер — закрыта, добавлена".to_string()),
            (Tone::Trouble, "Закрытые: пропущено 2 — подробности в errors.log".to_string()),
            (Tone::Plain, "Закрытые: это ещё не все — догоняю".to_string()),
            (Tone::Trouble, "Закрытые: не удалось — нет связи с сервером".to_string()),
        ]
    );
    let r = Report { open: Some(Part { error: "нет связи".into(), skipped: 1, ..Part::default() }), ..Report::default() };
    assert_eq!(
        said(&r),
        [
            (Tone::Trouble, "Открытые: не прочитано 1 — подробности в errors.log".to_string()),
            (Tone::Trouble, "Открытые: не удалось — нет связи".to_string())
        ]
    );
}

#[test]
fn github_is_told_when_something_went_there_or_could_not() {
    let r = Report { open: part(vec![wrote(5, "А", true)]), git: Some(GitOutcome::Pushed { commits: 1 }), ..Report::default() };
    assert_eq!(said(&r), [(Tone::Plain, "#5 А — добавлена".to_string()), (Tone::Good, "Отправлено в GitHub".to_string())]);
    // файл записан, а git его не взял (.gitignore) или отправил раньше: «всё свежее» рядом с записанным — неправда
    let r = Report { open: part(vec![wrote(5, "А", true)]), git: Some(GitOutcome::Nothing), ..Report::default() };
    assert_eq!(said(&r), one(Tone::Plain, "#5 А — добавлена"));
    let r = Report { git: Some(GitOutcome::Failed("git push: нет сети".into())), ..Report::default() };
    assert_eq!(said(&r), one(Tone::Trouble, "GitHub: не отправлено — git push: нет сети"));
}

#[test]
fn a_pass_with_nothing_new_is_one_quiet_line() {
    let quiet = Report { closed: part(Vec::new()), open: part(Vec::new()), ..Report::default() };
    assert_eq!(said(&quiet), one(Tone::Quiet, "Всё свежее"));
    assert_eq!(
        said(&Report { git: Some(GitOutcome::NotRepo), ..quiet.clone() }),
        one(Tone::Quiet, "Всё свежее"),
        "не репозиторий — отправки и нет"
    );
    assert_eq!(said(&Report { git: Some(GitOutcome::Nothing), ..quiet }), one(Tone::Quiet, "Всё свежее, отправлять нечего"));
    assert_eq!(said(&Report::default()), Vec::new(), "заход ничего не делал — и сказать нечего");
    assert_eq!(said(&Report { git: Some(GitOutcome::NotRepo), ..Report::default() }), Vec::new(), "только отправка, а отправлять некуда");
}

#[test]
fn the_full_mirror_does_not_call_open_tickets_closed() {
    let r = Report { closed: part(vec![wrote(7, "Сканер", false)]), everything: true, ..Report::default() };
    assert_eq!(said(&r), one(Tone::Plain, "#7 Сканер — обновлена"));
    let r = Report { closed: part(many(6, 0)), everything: true, ..Report::default() };
    assert_eq!(said(&r), one(Tone::Plain, "Зеркало: добавлено 6"));
    let r = Report { closed: failed("нет связи"), everything: true, ..Report::default() };
    assert_eq!(said(&r), one(Tone::Trouble, "Зеркало: не удалось — нет связи"));
}

#[test]
fn a_pass_says_everything_is_fresh_only_when_it_looked() {
    // включена одна отправка: заявок заход не смотрел
    let only_git = Report { git: Some(GitOutcome::Nothing), ..Report::default() };
    assert_eq!(said(&only_git), one(Tone::Quiet, "Отправлять нечего"));
    // остановили посреди: закрытые проверены, открытые — нет
    let cut = Report { closed: part(Vec::new()), cut: true, ..Report::default() };
    assert_eq!(said(&cut), Vec::new());
    let cut = Report {
        closed: part(vec![wrote(7, "Сканер", true)]),
        git: Some(GitOutcome::Pushed { commits: 1 }),
        cut: true,
        ..Report::default()
    };
    assert_eq!(said(&cut).len(), 2, "а сделанное остаётся");
}

// ---------- 2. журнал ----------

fn texts(j: &Journal) -> Vec<String> {
    j.entries().map(|e| format!("{} {}", e.at.format("%H:%M"), e.line.text)).collect()
}

fn quiet() -> Report {
    Report { open: part(Vec::new()), ..Report::default() }
}

#[test]
fn the_newest_line_is_on_top() {
    let mut j = Journal::default();
    j.pass(&quiet(), date("2026-12-23T09:00"));
    let r = Report { open: part(vec![wrote(5, "А", true)]), git: Some(GitOutcome::Pushed { commits: 1 }), ..Report::default() };
    j.pass(&r, date("2026-12-23T09:15"));
    j.tell(Tone::Plain, "своё", date("2026-12-23T09:20"));
    assert_eq!(texts(&j), ["09:20 своё", "09:15 Отправлено в GitHub", "09:15 #5 А — добавлена", "09:00 Всё свежее"]);
}

#[test]
fn a_pass_that_says_the_same_and_wrote_nothing_only_moves_the_time() {
    let mut j = Journal::default();
    j.pass(&quiet(), date("2026-12-23T09:00"));
    j.pass(&quiet(), date("2026-12-23T09:15"));
    assert_eq!(texts(&j), ["09:15 Всё свежее"]);
    let down = Report { closed: failed("нет связи"), open: failed("нет связи"), ..Report::default() };
    j.pass(&down, date("2026-12-23T09:30"));
    j.pass(&down, date("2026-12-23T09:45"));
    assert_eq!(
        texts(&j),
        ["09:45 Открытые: не удалось — нет связи", "09:45 Закрытые: не удалось — нет связи", "09:15 Всё свежее"],
        "беда — тоже раз"
    );
    j.pass(&quiet(), date("2026-12-23T10:00"));
    assert_eq!(texts(&j)[0], "10:00 Всё свежее");
    assert_eq!(j.entries().count(), 4, "после беды — новая строка");
    j.tell(Tone::Plain, "своё", date("2026-12-23T10:05"));
    j.pass(&quiet(), date("2026-12-23T10:15"));
    assert_eq!(
        texts(&j)[..3],
        ["10:15 Всё свежее", "10:05 своё", "10:00 Всё свежее"],
        "между ними сказано другое — прежняя строка на месте"
    );
}

#[test]
fn the_same_ticket_written_twice_is_two_lines() {
    let mut j = Journal::default();
    let r = Report { open: part(vec![wrote(5, "А", false)]), ..Report::default() };
    j.pass(&r, date("2026-12-23T09:00"));
    j.pass(&r, date("2026-12-23T09:15"));
    assert_eq!(texts(&j), ["09:15 #5 А — обновлена", "09:00 #5 А — обновлена"]);
    let sent = Report { git: Some(GitOutcome::Pushed { commits: 1 }), ..Report::default() };
    j.pass(&sent, date("2026-12-23T09:30"));
    j.pass(&sent, date("2026-12-23T09:45"));
    assert_eq!(texts(&j)[..2], ["09:45 Отправлено в GitHub", "09:30 Отправлено в GitHub"], "и две отправки");
}

#[test]
fn a_push_by_the_button_always_answers() {
    let mut j = Journal::default();
    j.pushed(&GitOutcome::Pushed { commits: 2 }, date("2026-12-23T09:00"));
    j.pushed(&GitOutcome::Nothing, date("2026-12-23T09:01"));
    j.pushed(&GitOutcome::NotRepo, date("2026-12-23T09:02"));
    j.pushed(&GitOutcome::Failed("нет сети".into()), date("2026-12-23T09:03"));
    let said: Vec<(Tone, &str)> = j.entries().map(|e| (e.line.tone, e.line.text.as_str())).collect();
    assert_eq!(
        said,
        [
            (Tone::Trouble, "GitHub: не отправлено — нет сети"),
            (Tone::Trouble, "Папка базы не в git-репозитории — отправлять некуда"),
            (Tone::Quiet, "Отправлять нечего: в GitHub всё уже есть"),
            (Tone::Good, "Отправлено в GitHub"),
        ]
    );
}

#[test]
fn the_journal_keeps_the_newest_lines_only() {
    let mut j = Journal::default();
    for i in 0..=KEPT {
        j.tell(Tone::Plain, &format!("строка {i}"), now());
    }
    let all: Vec<&str> = j.entries().map(|e| e.line.text.as_str()).collect();
    assert_eq!((all.len(), all[0], all[KEPT - 1]), (KEPT, "строка 200", "строка 1"));
}

// ---------- 3. плитки ----------

fn settings() -> Settings {
    Settings {
        auto_sync_minutes: 15,
        auto_export_closed: true,
        auto_export_reach: ExportReach::Mine,
        knowledge_open_tickets: true,
        knowledge_git_push: true,
        ..Settings::default()
    }
}

fn card(id: i32, status: Status) -> OpenCard {
    OpenCard { id, title: format!("Заявка {id}"), status, priority: Priority::Mid, unread: 0, hand: None }
}

fn path(id: i32) -> String {
    format!("tickets/2026-12/{id} — Заявка {id}.md")
}

fn repo(waiting: &[String], sent: Option<&str>) -> GitState {
    GitState::Repo {
        server: "origin/main".into(),
        address: "https://github.com/me/kb".into(),
        waiting: waiting.iter().cloned().collect::<BTreeSet<_>>(),
        sent: sent.map(date),
    }
}

fn look(places: &[(i32, Place)], git: GitState) -> Look {
    Look {
        volume: Volume::Read { tickets: 4312, bytes: 1_932_735_283 },
        places: places.iter().map(|(id, p)| (*id, (*p, path(*id)))).collect::<HashMap<_, _>>(),
        git,
    }
}

fn shown(t: &Tile) -> (String, Tone, String, Tone, String) {
    (t.value.clone(), t.note.tone, t.note.text.clone(), t.detail.tone, t.detail.text.clone())
}

fn tile(value: &str, tone: Tone, note: &str, below: Tone, detail: &str) -> (String, Tone, String, Tone, String) {
    (value.into(), tone, note.into(), below, detail.into())
}

/// Плитка `n` при этих данных.
fn at(n: usize, j: &Journal, look: Option<&Look>, open: &[OpenCard], s: &Settings) -> (String, Tone, String, Tone, String) {
    let all = centre::tiles(j, look, open, s, now());
    assert_eq!(all.len(), 4, "плиток четыре");
    shown(&all[n])
}

#[test]
fn the_tiles_are_named_and_the_closed_one_by_its_reach() {
    let titles = |reach| {
        let s = Settings { auto_export_reach: reach, ..settings() };
        centre::tiles(&Journal::default(), None, &[], &s, now()).into_iter().map(|t| t.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(ExportReach::Mine), ["В базе", "Открытые с доски", "GitHub", "Мои закрытые"]);
    assert_eq!(titles(ExportReach::Closed)[3], "Все закрытые");
    assert_eq!(titles(ExportReach::All)[3], "Все заявки");
    assert_eq!(titles(ExportReach::Other(9))[3], "Закрытые");
}

#[test]
fn the_base_tile_counts_tickets_and_their_volume() {
    let with = |volume| Look { volume, ..look(&[], GitState::NotRepo) };
    let of = |l: Option<&Look>| at(0, &Journal::default(), l, &[], &settings());
    assert_eq!(of(None), tile("…", Tone::Quiet, "читаю папку…", Tone::Quiet, ""));
    assert_eq!(of(Some(&look(&[], GitState::NotRepo))), tile("4 312", Tone::Plain, "заявок · 1,8 ГБ с вложениями", Tone::Quiet, ""));
    assert_eq!(
        of(Some(&with(Volume::Read { tickets: 1, bytes: 10 }))),
        tile("1", Tone::Plain, "заявка · 10 Б с вложениями", Tone::Quiet, "")
    );
    assert_eq!(of(Some(&with(Volume::Read { tickets: 0, bytes: 0 }))), tile("0", Tone::Quiet, "заявок пока нет", Tone::Quiet, ""));
    assert_eq!(of(Some(&with(Volume::Missing))), tile("0", Tone::Quiet, "папки ещё нет", Tone::Quiet, ""));
    assert_eq!(
        of(Some(&with(Volume::Unreadable("нет доступа".into())))),
        tile("—", Tone::Trouble, "папка не читается", Tone::Trouble, "нет доступа")
    );
}

#[test]
fn the_open_tile_says_how_many_are_fresh() {
    let cards: Vec<OpenCard> = (1..=4).map(|i| card(i, Status::Inbox)).collect();
    let of = |places: &[(i32, Place)], open: &[OpenCard]| {
        let l = look(places, GitState::NotRepo);
        let t = at(1, &Journal::default(), Some(&l), open, &settings());
        (t.0, t.1, t.2)
    };
    let all = |p| [(1, p), (2, p), (3, p), (4, p)];
    assert_eq!(of(&all(Place::Present), &cards), ("4".into(), Tone::Good, "все свежие".into()));
    assert_eq!(of(&[(1, Place::Present)], &cards[..1]), ("1".into(), Tone::Good, "свежая".into()));
    assert_eq!(of(&[], &[]), ("0".into(), Tone::Quiet, "открытых на доске нет".into()));
    let mixed = [(1, Place::Stale), (2, Place::Missing), (3, Place::Unknown)];
    assert_eq!(
        of(&mixed, &cards),
        ("4".into(), Tone::Trouble, "устарело 1 · нет в базе 1 · не проверено 2".into()),
        "без ответа — тоже «не проверено»"
    );
    assert_eq!(
        of(&[(1, Place::Present), (2, Place::Present), (3, Place::Present)], &cards),
        ("4".into(), Tone::Quiet, "не проверено 1".into())
    );
    assert_eq!(of(&[(1, Place::Stale)], &cards[..1]), ("1".into(), Tone::Trouble, "устарело 1".into()), "довольно и одной беды");
    assert_eq!(of(&[(1, Place::Missing)], &cards[..1]), ("1".into(), Tone::Trouble, "нет в базе 1".into()));
    let t = at(1, &Journal::default(), None, &cards, &settings());
    assert_eq!((t.0, t.1, t.2), ("4".into(), Tone::Quiet, "проверяю…".into()));
    assert_eq!(at(1, &Journal::default(), None, &[], &settings()).2, "открытых на доске нет", "проверять нечего");
}

#[test]
fn the_open_tile_says_when_they_were_checked() {
    let below = |j: &Journal, s: &Settings| {
        let t = at(1, j, None, &[], s);
        (t.3, t.4)
    };
    let mut j = Journal::default();
    assert_eq!(below(&j, &settings()), (Tone::Quiet, "захода ещё не было".into()));
    j.pass(&quiet(), date("2026-12-23T12:04"));
    assert_eq!(below(&j, &settings()), (Tone::Quiet, "проверены: 12:04".into()));
    j.pass(&Report { closed: part(Vec::new()), ..Report::default() }, date("2026-12-23T12:06"));
    assert_eq!(below(&j, &settings()), (Tone::Quiet, "проверены: 12:04".into()), "заход без открытых времени не двигает");
    j.pass(&Report { open: failed("нет связи"), ..Report::default() }, date("2026-12-23T12:08"));
    assert_eq!(below(&j, &settings()), (Tone::Trouble, "не удалось: 12:08".into()));
    let off = Settings { knowledge_open_tickets: false, ..settings() };
    assert_eq!(below(&j, &off), (Tone::Quiet, "в базу сами не пишутся".into()));
}

#[test]
fn the_github_tile_says_what_is_there_and_what_waits() {
    let of = |git: GitState| {
        let l = look(&[], git);
        let t = at(2, &Journal::default(), Some(&l), &[], &settings());
        (t.0, t.1, t.2)
    };
    let sent = Some("2026-12-23T12:05");
    assert_eq!(of(repo(&[], sent)), ("12:05".into(), Tone::Good, "всё отправлено".into()));
    assert_eq!(of(repo(&[path(1)], sent)), ("12:05".into(), Tone::Plain, "ждёт отправки 1 файл".into()));
    assert_eq!(of(repo(&[path(1), path(2), path(3)], sent)), ("12:05".into(), Tone::Plain, "ждут отправки 3 файла".into()));
    assert_eq!(of(repo(&[], None)), ("—".into(), Tone::Quiet, "отправлять нечего".into()));
    assert_eq!(of(repo(&[path(1)], None)), ("—".into(), Tone::Plain, "ждёт отправки 1 файл".into()));
    assert_eq!(of(GitState::NotRepo), ("—".into(), Tone::Quiet, "папка не в git-репозитории".into()));
    assert_eq!(
        of(GitState::Refused("нет ветки".into())),
        ("—".into(), Tone::Trouble, "отправка не выйдет".into()),
        "почему — строкой над плитками"
    );
    let t = at(2, &Journal::default(), None, &[], &settings());
    assert_eq!((t.0, t.1, t.2), ("…".into(), Tone::Quiet, "спрашиваю git…".into()));
}

#[test]
fn the_github_tile_remembers_how_the_last_push_went() {
    let below = |j: &Journal, git: GitState, s: &Settings| {
        let l = look(&[], git);
        let t = at(2, j, Some(&l), &[], s);
        (t.3, t.4)
    };
    let here = || repo(&[], Some("2026-12-23T12:05"));
    let off = Settings { knowledge_git_push: false, ..settings() };
    let mut j = Journal::default();
    assert_eq!(below(&j, here(), &settings()), (Tone::Quiet, "захода ещё не было".into()));
    assert_eq!(below(&j, here(), &off), (Tone::Quiet, "отправляет не программа".into()));
    j.pass(&Report { git: Some(GitOutcome::NotRepo), ..Report::default() }, date("2026-12-23T12:00"));
    assert_eq!(below(&j, here(), &settings()), (Tone::Quiet, "захода ещё не было".into()), "отправлять было некуда");
    j.pass(&Report { git: Some(GitOutcome::Nothing), ..Report::default() }, date("2026-12-23T12:06"));
    assert_eq!(below(&j, here(), &settings()), (Tone::Quiet, "проверено: 12:06".into()));
    j.pushed(&GitOutcome::Failed("нет сети".into()), date("2026-12-23T12:07"));
    assert_eq!(below(&j, here(), &settings()), (Tone::Trouble, "не отправлено: 12:07".into()));
    assert_eq!(below(&j, here(), &off), (Tone::Trouble, "не отправлено: 12:07".into()), "нажали сами и не вышло — видно и так");
    assert_eq!(below(&j, GitState::NotRepo, &settings()), (Tone::Quiet, String::new()), "не репозиторий — о прежней отправке ни слова");
    j.pushed(&GitOutcome::Pushed { commits: 1 }, date("2026-12-23T12:08"));
    assert_eq!(below(&j, here(), &settings()), (Tone::Quiet, "проверено: 12:08".into()));
}

#[test]
fn the_closed_tile_counts_since_the_start() {
    let of = |j: &Journal, s: &Settings| at(3, j, None, &[], s);
    let mut j = Journal::default();
    assert_eq!(of(&j, &settings()), tile("0", Tone::Plain, "с запуска", Tone::Quiet, "захода ещё не было"));
    j.pass(&Report { closed: part(many(1, 1)), ..Report::default() }, date("2026-12-23T11:30"));
    j.pass(&Report { closed: part(many(3, 0)), ..Report::default() }, date("2026-12-23T11:59"));
    j.pass(&Report { open: part(many(3, 0)), ..Report::default() }, date("2026-12-23T12:03"));
    assert_eq!(of(&j, &settings()), tile("+5", Tone::Plain, "с запуска", Tone::Quiet, "заход: 11:59"));
    j.pass(&Report { closed: failed("нет связи"), ..Report::default() }, date("2026-12-23T12:05"));
    assert_eq!(of(&j, &settings()), tile("+5", Tone::Plain, "с запуска", Tone::Trouble, "не удалось: 12:05"));
    let off = Settings { auto_export_closed: false, ..settings() };
    assert_eq!(of(&j, &off), tile("—", Tone::Quiet, "сами не выгружаются", Tone::Quiet, ""));
}

// ---------- 4. таблица ----------

#[test]
fn the_rows_follow_the_board_and_say_where_each_file_is() {
    let cards =
        [card(1, Status::Inbox), card(2, Status::InProgress), card(3, Status::Waiting), card(4, Status::Waiting), card(5, Status::Inbox)];
    let places = [(1, Place::Present), (2, Place::Stale), (3, Place::Missing), (4, Place::Unknown)];
    let l = look(&places, repo(&[path(2), path(3)], None));
    let got: Vec<_> = centre::rows(&cards, Some(&l)).into_iter().map(|r| (r.id, r.title, r.status, r.place, r.sent)).collect();
    let title = |i: i32| format!("Заявка {i}");
    assert_eq!(
        got,
        [
            (1, title(1), Status::Inbox, Some(Place::Present), Sent::Yes),
            (2, title(2), Status::InProgress, Some(Place::Stale), Sent::Waits),
            (3, title(3), Status::Waiting, Some(Place::Missing), Sent::Unknown),
            (4, title(4), Status::Waiting, Some(Place::Unknown), Sent::Unknown),
            (5, title(5), Status::Inbox, None, Sent::Unknown),
        ]
    );
    for git in [GitState::NotRepo, GitState::Refused("нет".into())] {
        assert!(centre::rows(&cards, Some(&look(&places, git))).iter().all(|r| r.sent == Sent::Unknown), "без репозитория — прочерк");
    }
    assert!(centre::rows(&cards, None).iter().all(|r| r.place.is_none() && r.sent == Sent::Unknown), "ещё не прочитано");
}

// ---------- 5. почему не обновляется ----------

#[test]
fn the_first_reason_that_stops_the_base_is_named() {
    let off = Settings { auto_export_closed: false, knowledge_open_tickets: false, knowledge_git_push: false, ..settings() };
    let never = Settings { auto_sync_minutes: 0, ..off.clone() };
    assert_eq!(centre::why_not(false, Err("нет API"), &never), "Доска только для чтения — база не обновляется");
    assert_eq!(centre::why_not(true, Err("нет API"), &never), "База не обновляется: нет API");
    assert_eq!(centre::why_not(true, Ok(()), &never), "База не обновляется: автообновление выключено (период 0 минут в настройках)");
    assert_eq!(centre::why_not(true, Ok(()), &off), "База не обновляется: всё, что держит её свежей, выключено внизу");
    assert_eq!(centre::why_not(true, Ok(()), &settings()), "");
    for one in [
        Settings { auto_export_closed: true, ..off.clone() },
        Settings { knowledge_open_tickets: true, ..off.clone() },
        Settings { knowledge_git_push: true, ..off.clone() },
        Settings { auto_sync_minutes: 1, ..settings() },
    ] {
        assert_eq!(centre::why_not(true, Ok(()), &one), "", "включено одно — уже обновляется");
    }
}

#[test]
fn every_trouble_has_its_own_line() {
    let refused = GitState::Refused("нет ветки".into());
    let off = Settings { knowledge_git_push: false, ..settings() };
    assert_eq!(centre::troubles("", "", None, &settings(), &Journal::default()), "");
    assert_eq!(centre::troubles("", "", Some(&repo(&[], None)), &settings(), &Journal::default()), "");
    assert_eq!(centre::troubles("", "", Some(&refused), &settings(), &Journal::default()), "GitHub: нет ветки");
    assert_eq!(
        centre::troubles("", "", Some(&refused), &off, &Journal::default()),
        "",
        "отправляет не программа — и просить чинить нечего"
    );
    assert_eq!(
        centre::troubles("не записалось", "не идёт", Some(&refused), &settings(), &Journal::default()),
        "не записалось\nне идёт\nGitHub: нет ветки"
    );
    assert_eq!(centre::troubles("не записалось", "", None, &settings(), &Journal::default()), "не записалось");
}

#[test]
fn the_time_is_short_today_and_has_a_date_otherwise() {
    let of = |at: Date| centre::moment(at, now());
    assert_eq!(of(date("2026-12-23T00:05")), "00:05");
    assert_eq!(of(date("2026-12-22T18:40")), "22.12 18:40");
    assert_eq!(of(date("2025-12-23T12:10")), "23.12.2025");
    let utc = Utc.with_ymd_and_hms(2026, 12, 22, 22, 30, 0).unwrap().fixed_offset();
    assert_eq!(of(utc), "01:30", "время коммита — по часам этого компьютера");
}

// ---------- 1.12.0: снимки (карточка O5) ----------

/// Заход, что читал снимки: всего в базе, разобрано, прочитано этим заходом, что сломалось.
fn pictures(total: usize, done: usize, read: usize, problem: &str) -> Report {
    Report { texts: Some(Outcome { total, done, read, problem: problem.into(), ..Outcome::default() }), ..Report::default() }
}

fn after(reports: &[Report]) -> Journal {
    let mut j = Journal::default();
    for (i, r) in reports.iter().enumerate() {
        j.pass(r, date(&format!("2026-12-23T11:{i:02}")));
    }
    j
}

/// Мелкая строка плитки «В базе»: тон и слова.
fn under_base(j: &Journal, s: &Settings) -> (Tone, String) {
    let t = at(0, j, Some(&look(&[], GitState::NotRepo)), &[], s);
    (t.3, t.4)
}

fn troubled(j: &Journal, s: &Settings) -> String {
    centre::troubles("", "", None, s, j)
}

fn nothing() -> (Tone, String) {
    (Tone::Quiet, String::new())
}

const BROKEN: &str = "Распознавалка заснула: разбудите её в параметрах";

#[test]
fn the_base_tile_says_how_many_pictures_are_read() {
    let j = after(&[pictures(1859, 1200, 300, "")]);
    assert_eq!(under_base(&j, &settings()), (Tone::Quiet, "скриншоты: 1\u{A0}200 из 1\u{A0}859".into()));
    let t = at(0, &j, Some(&look(&[], GitState::NotRepo)), &[], &settings());
    assert_eq!((t.0.as_str(), t.2.as_str()), ("4\u{A0}312", "заявок · 1,8 ГБ с вложениями"), "остальное в плитке — прежнее");
    let j = after(&[pictures(1859, 1200, 300, ""), pictures(1859, 1859, 659, "")]);
    assert_eq!(under_base(&j, &settings()), (Tone::Quiet, "скриншоты: все 1\u{A0}859".into()), "все прочитаны");
    let j = after(&[pictures(3, 0, 0, "")]);
    assert_eq!(under_base(&j, &settings()), (Tone::Quiet, "скриншоты: 0 из 3".into()), "ещё ни одного");
}

#[test]
fn the_picture_line_is_of_the_last_pass_that_read() {
    let j = after(&[pictures(10, 4, 4, ""), quiet(), Report { git: Some(GitOutcome::Nothing), ..Report::default() }]);
    assert_eq!(under_base(&j, &settings()).1, "скриншоты: 4 из 10", "заходы, что не читали, числа не стирают");
    let j = after(&[pictures(10, 4, 4, ""), pictures(12, 8, 4, "")]);
    assert_eq!(under_base(&j, &settings()).1, "скриншоты: 8 из 12", "новый читавший заход — новые числа");
}

#[test]
fn the_base_tile_says_nothing_of_pictures_without_them() {
    let shown = after(&[pictures(10, 4, 4, "")]);
    assert_eq!(under_base(&shown, &settings()).1, "скриншоты: 4 из 10", "проверка сама: читали — строка есть");
    let off = Settings { knowledge_image_text: false, ..settings() };
    assert_eq!(under_base(&shown, &off), nothing(), "чтение выключено");
    assert_eq!(under_base(&Journal::default(), &settings()), nothing(), "с запуска заходов не было");
    assert_eq!(under_base(&after(&[quiet()]), &settings()), nothing(), "заход не читал");
    assert_eq!(under_base(&after(&[pictures(0, 0, 0, "")]), &settings()), nothing(), "снимков в базе нет");
    let gone = after(&[pictures(10, 4, 4, ""), pictures(0, 0, 0, "")]);
    assert_eq!(under_base(&gone, &settings()), nothing(), "снимки из базы убрали");
}

#[test]
fn a_folder_that_is_not_read_keeps_its_own_line() {
    let j = after(&[pictures(10, 4, 4, "")]);
    let of = |volume| {
        let l = Look { volume, ..look(&[], GitState::NotRepo) };
        let t = at(0, &j, Some(&l), &[], &settings());
        (t.3, t.4)
    };
    assert_eq!(of(Volume::Read { tickets: 1, bytes: 1 }).1, "скриншоты: 4 из 10", "проверка сама: папка читается");
    assert_eq!(of(Volume::Missing), nothing(), "папки ещё нет");
    assert_eq!(of(Volume::Unreadable("нет доступа".into())), (Tone::Trouble, "нет доступа".into()), "почему не читается — не заслонено");
}

#[test]
fn pictures_that_cannot_be_read_are_said_in_the_tile_and_whole_below() {
    let j = after(&[pictures(10, 4, 0, BROKEN)]);
    assert_eq!(under_base(&j, &settings()), (Tone::Trouble, "скриншоты не читаются".into()));
    assert_eq!(troubled(&j, &settings()), BROKEN, "вся причина — в строке бед");
    let refused = GitState::Refused("нет ветки".into());
    assert_eq!(
        centre::troubles("не записалось", "не идёт", Some(&refused), &settings(), &j),
        format!("не записалось\nне идёт\nGitHub: нет ветки\n{BROKEN}"),
        "после прежних бед, своей строкой"
    );
    // прочли часть и сломались — тоже беда
    let j = after(&[pictures(10, 6, 2, BROKEN)]);
    assert_eq!(under_base(&j, &settings()).1, "скриншоты не читаются");
    assert_eq!(troubled(&j, &settings()), BROKEN);
}

#[test]
fn the_picture_trouble_goes_with_the_next_good_pass_or_the_switch() {
    let broken = after(&[pictures(10, 4, 0, BROKEN), quiet()]);
    assert_eq!(troubled(&broken, &settings()), BROKEN, "заход, что не читал, беду не снимает");
    assert_eq!(under_base(&broken, &settings()).1, "скриншоты не читаются");
    let off = Settings { knowledge_image_text: false, ..settings() };
    assert_eq!((under_base(&broken, &off), troubled(&broken, &off)), (nothing(), String::new()), "выключили — нет ни там, ни там");
    let fine = after(&[pictures(10, 4, 0, BROKEN), pictures(10, 7, 3, "")]);
    assert_eq!(under_base(&fine, &settings()), (Tone::Quiet, "скриншоты: 7 из 10".into()));
    assert_eq!(troubled(&fine, &settings()), "");
}

fn picture_lines(report: &Report) -> Vec<(Tone, String)> {
    said(report).into_iter().filter(|(_, t)| t.starts_with("Скриншоты:")).collect()
}

#[test]
fn a_pass_that_read_pictures_says_how_many_and_how_many_are_left() {
    assert_eq!(said(&pictures(1859, 600, 300, "")), one(Tone::Quiet, "Скриншоты: прочитано 300, осталось 1\u{A0}259"));
    assert_eq!(said(&pictures(1859, 1859, 59, "")), one(Tone::Quiet, "Скриншоты: прочитано 59 — это все"));
    assert_eq!(said(&pictures(2000, 1200, 1200, "")), one(Tone::Quiet, "Скриншоты: прочитано 1\u{A0}200, осталось 800"));
    assert_eq!(said(&pictures(10, 6, 2, BROKEN)), one(Tone::Quiet, "Скриншоты: прочитано 2, осталось 4"), "сломалось после двух");
}

#[test]
fn a_pass_that_read_no_picture_says_nothing_of_them() {
    assert_eq!(picture_lines(&pictures(10, 6, 2, "")).len(), 1, "проверка сама: прочитал — строка есть");
    assert_eq!(said(&pictures(10, 10, 0, "")), Vec::new(), "всё прочитано раньше");
    assert_eq!(said(&pictures(10, 4, 0, BROKEN)), Vec::new(), "беда — в строке бед, не в журнале каждым заходом");
}

#[test]
fn news_of_pictures_alone_is_not_everything_is_fresh() {
    let base = [
        (Report { open: part(Vec::new()), git: Some(GitOutcome::Nothing), ..Report::default() }, "Всё свежее, отправлять нечего"),
        (quiet(), "Всё свежее"),
        (Report { git: Some(GitOutcome::Nothing), ..Report::default() }, "Отправлять нечего"),
    ];
    for (report, phrase) in base {
        let with = |read| Report { texts: pictures(10, 6, read, "").texts, ..report.clone() };
        assert_eq!(said(&with(0)), one(Tone::Quiet, phrase), "проверка сама: снимков не читали — фраза прежняя");
        assert_eq!(said(&with(2)), one(Tone::Quiet, "Скриншоты: прочитано 2, осталось 4"), "рядом со снимками «{phrase}» не говорится");
    }
}

#[test]
fn the_picture_line_is_added_to_the_other_lines() {
    let plain = Report {
        open: Some(Part { written: vec![wrote(5, "А", true)], skipped: 1, ..Part::default() }),
        git: Some(GitOutcome::Pushed { commits: 1 }),
        ..Report::default()
    };
    let with = Report { texts: pictures(10, 6, 2, "").texts, ..plain.clone() };
    assert_eq!(picture_lines(&with), one(Tone::Quiet, "Скриншоты: прочитано 2, осталось 4"), "одна строка о снимках");
    let rest: Vec<_> = said(&with).into_iter().filter(|(_, t)| !t.starts_with("Скриншоты:")).collect();
    assert_eq!(rest, said(&plain), "остальные строки — прежние");
}

#[test]
fn every_pass_that_read_is_in_the_journal() {
    let same = pictures(1000, 500, 300, "");
    let j = after(&[same.clone(), same]);
    assert_eq!(
        texts(&j),
        ["11:01 Скриншоты: прочитано 300, осталось 500", "11:00 Скриншоты: прочитано 300, осталось 500"],
        "прочитали дважды — две строки, а не сдвиг времени"
    );
}
