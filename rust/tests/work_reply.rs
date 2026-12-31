//! Сбой фоновой работы формы «Ответить…» (1.19.0). Главное: сбой во время отправки — исход неизвестен, как при обрыве связи: сказано, заявка
//! перечитана, второй записи сама программа не шлёт, и «не отправлено» не говорит. Доска и сервер — `common/reply_kit.rs`; записи считаются.

mod common;
#[path = "common/reply_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;
#[path = "common/work_kit.rs"]
mod work_kit;

use common::window::{Jobs, conversation_text};
use kit::{A, Env, Put, boot, pass_time, run};
use serde_json::json;
use work_kit::{At, CRASHED, Job, Scenario, Suite, crash, fell, only, says, scenarios};

const WORDS: &str = "Перезапустил службу печати, проверьте, пожалуйста.";

#[track_caller]
fn written(name: &str, jobs: &Jobs) -> Env {
    let e = boot(name, jobs, json!({}));
    e.open(A);
    e.write(WORDS);
    e
}

/// Нигде нет «не отправлено»: запись могла уйти.
#[track_caller]
fn never_says_not_sent(e: &Env) {
    let all = format!("{}\n{}", e.said(), e.journal()).to_lowercase();
    assert!(!all.contains("не отправлено"), "при неизвестном исходе «не отправлено» не говорят: {all}{}", e.dump());
}

/// Чтений карточки с правами после этого места.
fn looked_again(e: &Env, since: usize, n: usize) -> bool {
    e.looks() >= since + n
}

// ---------- чтение ----------

fn the_form_that_could_not_be_read_offers_to_try_again(jobs: &Jobs) {
    let e = boot("wr-read", jobs, json!({}));
    let crashed = crash(Job::ReplyRead, At::Start);
    e.press_reply(A);
    says(jobs, "форма говорит, почему не прочиталась", CRASHED, || e.note());
    fell(jobs, crashed);
    assert!(e.r().failed && !e.r().loading && !e.r().busy, "не прочитана, не «читаю»: предлагает повторить{}", e.dump());
    e.w().invoke_reply_retry();
    e.loaded();
    assert!(!e.note().contains(CRASHED), "повтор прочитал: {}", e.note());
    e.write(WORDS);
    assert!(e.r().enabled, "и отправить можно{}", e.dump());
    e.puts(0, "чтение ничего не пишет");
}

fn a_crash_after_the_reading_changes_nothing(jobs: &Jobs) {
    let e = boot("wr-read-end", jobs, json!({}));
    let crashed = crash(Job::ReplyRead, At::End);
    e.open(A);
    fell(jobs, crashed);
    assert!(e.is_open() && !e.r().failed && !e.r().loading && !e.r().busy, "форма прочитана и свободна{}", e.dump());
    assert!(!e.said().contains(CRASHED), "сказать не о чем: {}", e.said());
    e.write(WORDS);
    e.send();
    e.sent();
    e.puts(1, "отправлено один раз");
}

// ---------- сверка ----------

fn a_crash_while_checking_sends_nothing(jobs: &Jobs) {
    let e = written("wr-check", jobs);
    let crashed = crash(Job::ReplyCheck, At::Start);
    e.send();
    says(jobs, "сверка упала — ничего не ушло", &format!("отправлено: {CRASHED}"), || e.said());
    fell(jobs, crashed);
    assert!(e.said().to_lowercase().contains("не отправлено"), "«Не отправлено: …»{}", e.dump());
    assert_eq!((e.is_open(), e.r().busy, e.w().get_reply_text().as_str()), (true, false, WORDS), "форма свободна, слова целы{}", e.dump());
    e.puts(0, "сверка ничего не отправляет");
    e.send();
    e.sent();
    e.puts(1, "повтор отправил");
}

// ---------- отправка ----------

fn a_crash_while_sending_is_an_unknown_outcome(jobs: &Jobs) {
    let e = written("wr-send", jobs);
    let looks = e.looks();
    let crashed = crash(Job::ReplySend, At::Start);
    e.send();
    says(jobs, "отправка упала — исход неизвестен", "неизвестно, дошёл ли", || e.said());
    fell(jobs, crashed);
    e.told("в переписке его пока не видно");
    assert!(e.said().contains(CRASHED), "и почему: {}", e.said());
    never_says_not_sent(&e);
    assert!(looked_again(&e, looks, 2), "заявка перечитана: сверка и взгляд после сбоя, а всего с правами читали {}", e.looks() - looks);
    assert_eq!((e.is_open(), e.r().busy, e.w().get_reply_text().as_str()), (true, false, WORDS), "слова целы, форма свободна{}", e.dump());
    assert!(e.journal().contains(&format!("Ответ в заявку #{A}: неизвестно, дошёл ли: {CRASHED}")), "в журнале: {}", e.journal());
    e.puts(0, "тело не исполнялось, и сама программа запрос не повторяет");
    pass_time(600_000);
    e.turn();
    e.puts(0, "и через десять минут");
    e.send();
    e.sent();
    e.puts(1, "решил и нажал сам");
}

fn a_crash_while_sending_only_a_status_is_unknown_too(jobs: &Jobs) {
    let e = boot("wr-status", jobs, json!({}));
    e.open(A);
    e.choose("Выполнена");
    let crashed = crash(Job::ReplySend, At::Start);
    e.send();
    says(jobs, "отправка статуса упала", "неизвестно, сменился ли статус", || e.said());
    fell(jobs, crashed);
    e.told("статус у заявки прежний");
    never_says_not_sent(&e);
    assert_eq!((e.is_open(), e.column(A)), (true, 1), "карточка на месте{}", e.dump());
    e.puts(0, "не повторяется");
}

fn a_crash_after_the_answer_was_sent_changes_nothing(jobs: &Jobs) {
    let e = written("wr-end", jobs);
    let crashed = crash(Job::ReplySend, At::End);
    e.send();
    e.sent();
    fell(jobs, crashed);
    e.turn();
    assert!(!e.is_open() && e.sent_line(), "отправлено — так и осталось{}", e.dump());
    assert!(!e.w().get_dialog_open() && !e.said().contains("неизвестно"), "вопросов о неизвестном исходе нет{}", e.dump());
    assert!(!e.journal().contains("неизвестно") && !e.journal().contains("Не отправлено"), "журнал: {}", e.journal());
    e.puts(1, "одна запись");
}

fn a_crash_after_a_lost_answer_was_found_changes_nothing(jobs: &Jobs) {
    let e = written("wr-end-lost", jobs);
    e.world.answers(Put::Lost);
    let crashed = crash(Job::ReplySend, At::End);
    e.send();
    e.wait("ответ нашёлся в переписке", || !e.is_open() && e.said().contains("ответ в переписке есть"));
    fell(jobs, crashed);
    e.turn();
    assert!(!e.is_open() && e.said().contains("ответ в переписке есть") && !e.w().get_dialog_open(), "так и осталось{}", e.dump());
    assert!(conversation_text(e.w()).contains("Перезапустил"), "в панели мой ответ: {}", conversation_text(e.w()));
    e.puts(1, "одна запись");
}

fn a_crash_after_a_refusal_keeps_the_refusal(jobs: &Jobs) {
    let e = written("wr-end-no", jobs);
    e.world.answers(Put::Refuse(400, "Недостаточно прав"));
    let crashed = crash(Job::ReplySend, At::End);
    e.send();
    e.told("Недостаточно прав");
    fell(jobs, crashed);
    e.turn();
    assert!(e.note().contains("Не отправлено") && e.note().contains("Недостаточно прав"), "отказ остаётся отказом{}", e.dump());
    assert!(!e.said().contains("неизвестно") && !e.r().busy, "сервер ответил: исход известен{}", e.dump());
    e.puts(1, "одна запись");
}

// ---------- упало после ответа: сказанное и сделанное остаются, второго ответа нет ----------

fn the_ticket_checked(jobs: &Jobs) {
    let e = written("zr-check", jobs);
    let c = crash(Job::ReplyCheck, At::End);
    e.send();
    work_kit::until(jobs, "сбой", || c.over());
    fell(jobs, c);
    e.sent();
    assert!(!e.said().contains("не отправлено") && !e.said().contains(CRASHED), "{}", e.said());
    e.puts(1, "одна запись");
}

fn after_the_answer() -> Vec<Scenario> {
    vec![("после ответа: сверка", the_ticket_checked)]
}

fn of(job: Job) -> Vec<Scenario> {
    match job {
        Job::ReplyRead => vec![
            ("ответ, чтение: упало — сказано и «Повторить»", the_form_that_could_not_be_read_offers_to_try_again),
            ("ответ, чтение: упало после ответа", a_crash_after_the_reading_changes_nothing),
        ],
        Job::ReplyCheck => vec![("ответ, сверка: не отправлено", a_crash_while_checking_sends_nothing)],
        Job::ReplySend => vec![
            ("ответ, отправка: исход неизвестен", a_crash_while_sending_is_an_unknown_outcome),
            ("ответ, отправка статуса: неизвестно", a_crash_while_sending_only_a_status_is_unknown_too),
            ("ответ, отправка: упало после успеха", a_crash_after_the_answer_was_sent_changes_nothing),
            ("ответ, отправка: упало после потерянного ответа", a_crash_after_a_lost_answer_was_found_changes_nothing),
            ("ответ, отправка: упало после отказа", a_crash_after_a_refusal_keeps_the_refusal),
        ],
        _ => Vec::new(),
    }
}

#[test]
fn work_reply() {
    run(&[scenarios(Suite::Reply, of), only(after_the_answer())].concat());
}
