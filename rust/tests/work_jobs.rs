//! Список фоновых работ окна (1.19.0): у каждой имя по-русски, по нему её видно в errors.log. Сценарии сбоя — в `work_*.rs`
//! (`common/work_kit.rs`: `suite_of`).

use std::collections::HashSet;
use ticketboard::app::work::{CRASHED, Job};

#[test]
fn every_job_is_listed_once_and_named_in_russian() {
    let all: HashSet<Job> = Job::ALL.iter().copied().collect();
    assert_eq!((Job::ALL.len(), all.len()), (42, 42), "все работы окна, без повторов");
    let mut names = HashSet::new();
    let mut wrong = Vec::new();
    for &job in Job::ALL {
        let name = job.name();
        let russian = name.chars().any(|c| ('а'..='я').contains(&c)) && !name.contains(['\n', '`', '"']) && name.chars().count() <= 60;
        if !russian || !names.insert(name) {
            wrong.push(format!("{job:?}: «{name}»"));
        }
    }
    assert!(wrong.is_empty(), "имя — короткое, по-русски и своё: {wrong:#?}");
    assert_eq!((Job::Similar.name(), Job::ReplySend.name()), ("похожие заявки", "ответ в заявку"));
}

#[test]
fn a_crash_is_told_in_these_words() {
    assert_eq!(CRASHED, "сбой программы — подробности в errors.log");
}
