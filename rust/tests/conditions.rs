//! Поиск одной строкой без окна (1.2.0, карточка 1.2.0-1): фишки условий, разбор набранной строки, «только номер», готовые
//! поиски, имя для «Запомнить», вид статуса. У C# этого нет — оракул карточка и `docs/HISTORY.md` 2026-12-22.

use chrono::NaiveDate;
use ticketboard::conditions::*;
use ticketboard::intraservice::{Ref, Status};
use ticketboard::link::{DEFAULT_ID_PATTERN, LinkParser};
use ticketboard::rules::ClosedNames;
use ticketboard::search::{SearchFilter, SearchStatus};

fn report(wrong: Vec<String>) {
    assert!(wrong.is_empty(), "расхождений: {}\n{}", wrong.len(), wrong.join("\n"));
}

/// Расхождение — в список: один случай не прячет следующий.
fn want<T: PartialEq + std::fmt::Debug>(wrong: &mut Vec<String>, what: &str, got: T, expected: T) {
    if got != expected {
        wrong.push(format!("{what}: ждали {expected:?}, пришло {got:?}"));
    }
}

fn filter(edit: impl FnOnce(&mut SearchFilter)) -> SearchFilter {
    let mut f = SearchFilter::default();
    edit(&mut f);
    f
}

fn status(id: i32, name: &str) -> Status {
    Status { id, name: name.into(), ..Status::default() }
}

fn entry(id: i32, name: &str) -> Ref {
    Ref { id, name: name.into(), ..Ref::default() }
}

fn service(id: i32, name: &str, path: &str) -> Ref {
    Ref { id, name: name.into(), path: Some(path.into()), ..Ref::default() }
}

/// Справочники проверок.
struct World {
    statuses: Vec<Status>,
    services: Vec<Ref>,
    types: Vec<Ref>,
    filters: Vec<Ref>,
}

impl World {
    fn new() -> World {
        World {
            statuses: vec![
                status(31, "Открыта"),
                status(29, "Выполнена"),
                status(27, "В работе"),
                status(35, "Ожидание ответа"),
                status(36, "Ожидание согласования"),
                status(37, "Ожидание"),
                status(41, "Приём"),
                status(42, "Отложена"),
            ],
            services: vec![
                service(840, "Оргтехника", "840|"),
                service(844, "Принтеры", "840|844|"),
                service(845, "Принтеры этажные", "840|844|845|"),
                service(850, "Сеть", "850|"),
                service(861, "Доступ", "850|861|"),
                service(860, "Телефония", "860|"),
                service(862, "Доступ", "860|862|"),
                service(870, "Склад: печать чеков", "870|"),
                service(871, "Склад: печать этикеток", "871|"),
                service(880, "Учёт рабочего времени", "880|"),
            ],
            types: vec![
                entry(1009, "Запрос на обслуживание"),
                entry(1010, "Инцидент"),
                entry(1011, "Запрос на доступ"),
                entry(1012, "Запрос"),
                entry(1013, "Приёмка"),
            ],
            filters: vec![entry(45, "Мои"), Ref { is_default: true, ..entry(46, "Основной") }],
        }
    }

    fn lists(&self) -> Lists<'_> {
        Lists { statuses: Some(&self.statuses), services: Some(&self.services), types: Some(&self.types), filters: Some(&self.filters) }
    }
}

const ALL: [Key; 11] = [
    Key::Executor,
    Key::Creator,
    Key::Observer,
    Key::Status,
    Key::Service,
    Key::Type,
    Key::Created,
    Key::Changed,
    Key::Closed,
    Key::SavedFilter,
    Key::Archived,
];

/// Все условия разом; слова и предел — не условия.
fn everything() -> SearchFilter {
    filter(|f| {
        f.words = "принтер".into();
        f.mine = true;
        f.executor = " Петров ".into();
        f.creator = "  Сидоров".into();
        f.observer_mine = true;
        f.observer = "Иванов ".into();
        f.status = SearchStatus::One;
        f.status_id = 27;
        f.service_id = 844;
        f.with_children = false;
        f.type_id = 1010;
        f.created_from = " 01.11.2026 ".into();
        f.changed_to = "05.11.2026".into();
        f.closed_from = "01.11.2026".into();
        f.closed_to = "05.11.2026".into();
        f.saved_filter_id = 45;
        f.include_archived = false;
        f.limit = 7;
    })
}

fn chip(key: Key, text: &str) -> Chip {
    Chip { key, text: text.into() }
}

/// Тексты фишек фильтра.
fn texts(f: &SearchFilter, lists: &Lists) -> Vec<String> {
    chips(f, lists).into_iter().map(|c| c.text).collect()
}

// ---------------------------------------------------------------------------------------------------------------------
// R1: фишки
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn every_condition_has_its_chip_in_the_order_of_the_form() {
    let w = World::new();
    assert_eq!(
        chips(&everything(), &w.lists()),
        vec![
            chip(Key::Executor, "Исполнитель: я, Петров"),
            chip(Key::Creator, "Заявитель: Сидоров"),
            chip(Key::Observer, "Наблюдатель: я, Иванов"),
            chip(Key::Status, "Статус: В работе"),
            chip(Key::Service, "Сервис: Принтеры (без вложенных)"),
            chip(Key::Type, "Тип: Инцидент"),
            chip(Key::Created, "Создана: с 01.11.2026"),
            chip(Key::Changed, "Изменена: по 05.11.2026"),
            chip(Key::Closed, "Закрыта: 01.11.2026 – 05.11.2026"),
            chip(Key::SavedFilter, "Фильтр: Мои"),
            chip(Key::Archived, "Без архивных сервисов"),
        ]
    );
}

#[test]
fn people_chips_say_me_the_name_or_both_and_blank_is_nothing() {
    let w = World::new();
    let mut wrong = Vec::new();
    let cases: [(&str, SearchFilter, &[&str]); 6] = [
        ("исполнитель — я", filter(|f| f.mine = true), &["Исполнитель: я"]),
        ("исполнитель — имя", filter(|f| f.executor = "  Петров ".into()), &["Исполнитель: Петров"]),
        ("наблюдатель — я", filter(|f| f.observer_mine = true), &["Наблюдатель: я"]),
        ("наблюдатель — имя", filter(|f| f.observer = "Петров".into()), &["Наблюдатель: Петров"]),
        (
            "я и пустое имя",
            filter(|f| {
                f.mine = true;
                f.executor = "   ".into();
                f.creator = " \t".into();
                f.observer = " ".into();
            }),
            &["Исполнитель: я"],
        ),
        (
            "слова и предел — не фишки",
            filter(|f| {
                f.words = "принтер".into();
                f.limit = 3;
                f.creator = "Ёлкин".into();
            }),
            &["Заявитель: Ёлкин"],
        ),
    ];
    for (what, f, expected) in cases {
        want(&mut wrong, what, texts(&f, &w.lists()), expected.iter().map(|s| s.to_string()).collect());
    }
    report(wrong);
}

#[test]
fn a_status_chip_names_the_kind_or_the_status_and_shows_the_number_when_unknown() {
    let w = World::new();
    let one = |id: i32| {
        filter(|f| {
            f.status = SearchStatus::One;
            f.status_id = id;
        })
    };
    let mut wrong = Vec::new();
    let with = |wrong: &mut Vec<String>, what: &str, f: &SearchFilter, lists: &Lists, expected: &[&str]| {
        want(wrong, what, texts(f, lists), expected.iter().map(|s| s.to_string()).collect());
    };
    let none = Lists::default();
    with(&mut wrong, "закрытые", &filter(|f| f.status = SearchStatus::Closed), &none, &["Статус: закрытые"]);
    with(&mut wrong, "открытые", &filter(|f| f.status = SearchStatus::Open), &none, &["Статус: открытые"]);
    with(&mut wrong, "один из списка", &one(35), &w.lists(), &["Статус: Ожидание ответа"]);
    with(&mut wrong, "нет в списке", &one(5), &w.lists(), &["Статус: №5"]);
    with(&mut wrong, "список не загружен", &one(5), &none, &["Статус: №5"]);
    // «любой» — без фишки, даже если номер остался; рядом настоящее условие, чтобы пустой ответ не прошёл
    let any = filter(|f| {
        f.status_id = 27;
        f.mine = true;
    });
    with(&mut wrong, "любой", &any, &w.lists(), &["Исполнитель: я"]);
    report(wrong);
}

#[test]
fn service_type_and_filter_chips_show_the_name_or_the_number() {
    let w = World::new();
    let none = Lists::default();
    let mut wrong = Vec::new();
    let cases: [(&str, SearchFilter, Lists, &str); 8] = [
        ("сервис с вложенными", filter(|f| f.service_id = 844), w.lists(), "Сервис: Принтеры"),
        (
            "неизвестный сервис без вложенных",
            filter(|f| {
                f.service_id = 12;
                f.with_children = false;
            }),
            w.lists(),
            "Сервис: №12 (без вложенных)",
        ),
        ("неизвестный сервис", filter(|f| f.service_id = 12), w.lists(), "Сервис: №12"),
        ("сервисы не загружены", filter(|f| f.service_id = 844), none, "Сервис: №844"),
        ("тип неизвестен", filter(|f| f.type_id = 3), w.lists(), "Тип: №3"),
        ("типы не загружены", filter(|f| f.type_id = 1010), none, "Тип: №1010"),
        // имя фильтра — без пометки «(по умолчанию)» из списка выбора
        ("фильтр по умолчанию", filter(|f| f.saved_filter_id = 46), w.lists(), "Фильтр: Основной"),
        ("фильтр неизвестен", filter(|f| f.saved_filter_id = 7), w.lists(), "Фильтр: №7"),
    ];
    for (what, f, lists, expected) in cases {
        want(&mut wrong, what, texts(&f, &lists), vec![expected.to_string()]);
    }
    report(wrong);
}

#[test]
fn a_date_chip_shows_from_to_range_or_one_day() {
    let mut wrong = Vec::new();
    let dates = |from: &str, to: &str| (from.to_string(), to.to_string());
    let cases = [
        (dates("01.11.2026", ""), "с 01.11.2026"),
        (dates("", "05.11.2026"), "по 05.11.2026"),
        (dates("01.11.2026", "05.11.2026"), "01.11.2026 – 05.11.2026"),
        (dates(" 05.11.2026", "05.11.2026 "), "05.11.2026"),
        // текст как в форме, а не разобранная дата
        (dates("1.11.26", "  "), "с 1.11.26"),
    ];
    for ((from, to), tail) in cases {
        for (key, label) in [(Key::Created, "Создана"), (Key::Changed, "Изменена"), (Key::Closed, "Закрыта")] {
            let f = filter(|f| {
                let (a, b) = match key {
                    Key::Created => (&mut f.created_from, &mut f.created_to),
                    Key::Changed => (&mut f.changed_from, &mut f.changed_to),
                    _ => (&mut f.closed_from, &mut f.closed_to),
                };
                *a = from.clone();
                *b = to.clone();
            });
            want(
                &mut wrong,
                &format!("{label} «{from}»-«{to}»"),
                chips(&f, &Lists::default()),
                vec![chip(key, &format!("{label}: {tail}"))],
            );
        }
    }
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R2: × на фишке
// ---------------------------------------------------------------------------------------------------------------------

/// Что должно остаться от формы без условия — по R2, членами по умолчанию.
fn reset(mut f: SearchFilter, key: Key) -> SearchFilter {
    let d = SearchFilter::default();
    match key {
        Key::Executor => (f.mine, f.executor) = (d.mine, d.executor),
        Key::Creator => f.creator = d.creator,
        Key::Observer => (f.observer_mine, f.observer) = (d.observer_mine, d.observer),
        Key::Status => (f.status, f.status_id) = (d.status, d.status_id),
        Key::Service => (f.service_id, f.with_children) = (d.service_id, d.with_children),
        Key::Type => f.type_id = d.type_id,
        Key::Created => (f.created_from, f.created_to) = (d.created_from, d.created_to),
        Key::Changed => (f.changed_from, f.changed_to) = (d.changed_from, d.changed_to),
        Key::Closed => (f.closed_from, f.closed_to) = (d.closed_from, d.closed_to),
        Key::SavedFilter => f.saved_filter_id = d.saved_filter_id,
        Key::Archived => f.include_archived = d.include_archived,
    }
    f
}

#[test]
fn removing_a_condition_resets_its_members_and_nothing_else() {
    let mut wrong = Vec::new();
    // форма, где заданы обе даты каждого периода, — чтобы было что сбрасывать
    let full = SearchFilter { created_to: "02.11.2026".into(), changed_from: "03.11.2026".into(), ..everything() };
    for key in ALL {
        want(&mut wrong, &format!("убрать {key:?}"), without(&full, key), reset(full.clone(), key));
    }
    let nothing = filter(|f| f.words = "принтер".into());
    for key in ALL {
        want(&mut wrong, &format!("убрать незаданное {key:?}"), without(&nothing, key), nothing.clone());
    }
    report(wrong);
}

#[test]
fn after_removing_a_condition_its_chip_is_gone_and_the_others_stay() {
    let w = World::new();
    let full = everything();
    let before = chips(&full, &w.lists());
    assert_eq!(before.len(), ALL.len(), "у формы со всеми условиями — все фишки: {before:?}");
    let mut wrong = Vec::new();
    for key in ALL {
        let expected: Vec<Chip> = before.iter().filter(|c| c.key != key).cloned().collect();
        want(&mut wrong, &format!("без {key:?}"), chips(&without(&full, key), &w.lists()), expected);
    }
    report(wrong);
}

#[test]
fn every_key_has_its_own_name_and_is_found_by_it() {
    let mut wrong = Vec::new();
    let mut names = Vec::new();
    for key in ALL {
        want(&mut wrong, &format!("имя {key:?} → ключ"), Key::parse(key.name()), Some(key));
        names.push(key.name());
    }
    names.sort();
    names.dedup();
    want(&mut wrong, "разных имён", names.len(), ALL.len());
    want(&mut wrong, "чужое имя", Key::parse("чепуха"), None);
    want(&mut wrong, "пустое имя", Key::parse(""), None);
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R3: набранная строка
// ---------------------------------------------------------------------------------------------------------------------

/// Разбор строки от пустой формы: что вышло, против формы, собранной `edit`.
fn typed_is(wrong: &mut Vec<String>, line: &str, edit: impl FnOnce(&mut SearchFilter)) {
    let w = World::new();
    want(wrong, &format!("строка «{line}»"), typed(line, &SearchFilter::default(), &w.lists()), Ok(filter(edit)));
}

/// Ошибка строки: текст содержит каждый из `parts` (без учёта регистра).
fn typed_fails(wrong: &mut Vec<String>, line: &str, lists: &Lists, parts: &[&str]) {
    match typed(line, &SearchFilter::default(), lists) {
        Err(e) => {
            let low = e.to_lowercase();
            for part in parts {
                if !low.contains(&part.to_lowercase()) {
                    wrong.push(format!("строка «{line}»: в ошибке нет «{part}»: «{e}»"));
                }
            }
        }
        Ok(f) => wrong.push(format!("строка «{line}»: ждали ошибку, пришла форма {f:?}")),
    }
}

#[test]
fn a_line_without_conditions_becomes_words_with_single_spaces() {
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "", |_| {});
    typed_is(&mut wrong, "   \t ", |_| {});
    typed_is(&mut wrong, "  принтер \t  не   печатает ", |f| f.words = "принтер не печатает".into());
    typed_is(&mut wrong, "диск с принтером по сети", |f| f.words = "диск с принтером по сети".into());
    // слова формы не в счёт, остальное в ней остаётся
    let f = filter(|f| {
        f.words = "старые слова".into();
        f.mine = true;
        f.type_id = 1010;
        f.saved_filter_id = 45;
        f.include_archived = false;
        f.limit = 7;
    });
    let w = World::new();
    want(&mut wrong, "форма с прежними словами", typed("новые", &f, &w.lists()), Ok(SearchFilter { words: "новые".into(), ..f.clone() }));
    want(&mut wrong, "пустая строка стирает слова", typed("", &f, &w.lists()), Ok(SearchFilter { words: String::new(), ..f.clone() }));
    want(
        &mut wrong,
        "условие не трогает остального",
        typed("заяв: Петров", &f, &w.lists()),
        Ok(SearchFilter { words: String::new(), creator: "Петров".into(), ..f.clone() }),
    );
    report(wrong);
}

#[test]
fn people_keys_and_their_long_names_fill_the_form() {
    let mut wrong = Vec::new();
    for key in ["исп", "исполнитель", "ИСП", "Исполнитель", "исполнитёль"] {
        typed_is(&mut wrong, &format!("{key}: Петров"), |f| f.executor = "Петров".into());
    }
    for key in ["набл", "наблюдатель", "НАБЛ", "Наблюдатель"] {
        typed_is(&mut wrong, &format!("{key}: Петров"), |f| f.observer = "Петров".into());
    }
    for key in ["заяв", "заявитель", "автор", "Заяв", "АВТОР"] {
        typed_is(&mut wrong, &format!("{key}: Петров"), |f| f.creator = "Петров".into());
    }
    typed_is(&mut wrong, "принтер исп:Петров сеть", |f| {
        f.words = "принтер сеть".into();
        f.executor = "Петров".into();
    });
    typed_is(&mut wrong, "исп:  \t Петров", |f| f.executor = "Петров".into());
    // ключ начинается только в начале строки или после пробела
    typed_is(&mut wrong, "xисп:Петров (исп:Петров исп :Петров", |f| {
        f.words = "xисп:Петров (исп:Петров исп :Петров".into()
    });
    report(wrong);
}

#[test]
fn me_in_the_line_ticks_the_form_instead_of_a_name() {
    let w = World::new();
    let mut wrong = Vec::new();
    let named = filter(|f| {
        f.executor = "Старый".into();
        f.observer = "Прежний".into();
    });
    let ticked = filter(|f| {
        f.mine = true;
        f.observer_mine = true;
    });
    let check = |wrong: &mut Vec<String>, line: &str, from: &SearchFilter, edit: &dyn Fn(&mut SearchFilter)| {
        let mut expected = from.clone();
        edit(&mut expected);
        want(wrong, &format!("строка «{line}»"), typed(line, from, &w.lists()), Ok(expected));
    };
    check(&mut wrong, "исп: я", &named, &|f| {
        f.mine = true;
        f.executor = String::new();
    });
    check(&mut wrong, "исп: Я", &named, &|f| {
        f.mine = true;
        f.executor = String::new();
    });
    check(&mut wrong, "исп: Петров", &ticked, &|f| {
        f.mine = false;
        f.executor = "Петров".into();
    });
    check(&mut wrong, "набл: Петров", &ticked, &|f| {
        f.observer_mine = false;
        f.observer = "Петров".into();
    });
    // «набл: я» снимает «я» у исполнителя, как щелчок в форме — пока в строке нет своего исполнителя
    let mine = filter(|f| f.mine = true);
    check(&mut wrong, "набл: я", &mine, &|f| {
        f.mine = false;
        f.observer_mine = true;
    });
    for line in ["исп: я набл: я", "набл: я исполнитель: я"] {
        check(&mut wrong, line, &SearchFilter::default(), &|f| {
            f.mine = true;
            f.observer_mine = true;
        });
    }
    check(&mut wrong, "набл: я исп: Петров", &mine, &|f| {
        f.mine = false;
        f.executor = "Петров".into();
        f.observer_mine = true;
    });
    // имя наблюдателя «я» исполнителя не снимает
    check(&mut wrong, "набл: Петров ", &mine, &|f| f.observer = "Петров".into());
    report(wrong);
}

#[test]
fn there_is_no_me_for_the_creator() {
    let w = World::new();
    let mut wrong = Vec::new();
    for line in ["заяв: я", "заявитель: Я", "принтер автор:я"] {
        typed_fails(&mut wrong, line, &w.lists(), &["заявител"]);
    }
    report(wrong);
}

#[test]
fn a_quoted_value_keeps_its_spaces_and_an_open_quote_runs_to_the_end() {
    let mut wrong = Vec::new();
    for line in ["исп: \"Петров Иван\"", "исп:«Петров Иван»", "исп: \"Петров Иван", "исп: «Петров Иван"]
    {
        typed_is(&mut wrong, line, |f| f.executor = "Петров Иван".into());
    }
    typed_is(&mut wrong, "сбой исп: \"Петров Иван\" принтер", |f| {
        f.words = "сбой принтер".into();
        f.executor = "Петров Иван".into();
    });
    // всё в кавычках после открытой — значение, и чужой ключ тоже
    typed_is(&mut wrong, "заяв: \"Петров тип: x", |f| f.creator = "Петров тип: x".into());
    // кавычки среди слов — просто слова
    typed_is(&mut wrong, "ошибка \"702185\"", |f| f.words = "ошибка \"702185\"".into());
    report(wrong);
}

#[test]
fn the_same_key_twice_takes_the_last() {
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "исп: Петров исп: Сидоров", |f| f.executor = "Сидоров".into());
    typed_is(&mut wrong, "исп: Петров исполнитель: я", |f| f.mine = true);
    typed_is(&mut wrong, "исп: я исп: Петров", |f| f.executor = "Петров".into());
    typed_is(&mut wrong, "с: 01.11.2026 с: 02.11.2026", |f| f.changed_from = "02.11.2026".into());
    typed_is(&mut wrong, "тип: инцидент тип: запрос", |f| f.type_id = 1012);
    report(wrong);
}

#[test]
fn since_and_till_with_a_date_set_the_change_period() {
    let mut wrong = Vec::new();
    for line in ["с:01.11.2026", "с: 01.11.2026", "С: 01.11.2026"] {
        typed_is(&mut wrong, line, |f| f.changed_from = "01.11.2026".into());
    }
    typed_is(&mut wrong, "по: 05.11.2026", |f| f.changed_to = "05.11.2026".into());
    typed_is(&mut wrong, "принтер с: 1.11.2026 по:05.11.2026", |f| {
        f.words = "принтер".into();
        f.changed_from = "1.11.2026".into();
        f.changed_to = "05.11.2026".into();
    });
    report(wrong);
}

#[test]
fn since_without_a_date_is_an_ordinary_word() {
    let mut wrong = Vec::new();
    for line in ["диск с: полный", "с:", "отчёт по:", "с: 32.01.2026", "с: 01.01.1999", "по: пятницам не работает"]
    {
        typed_is(&mut wrong, line, |f| f.words = line.into());
    }
    // разбор идёт дальше сразу после «с:»
    typed_is(&mut wrong, "с: исп: Петров", |f| {
        f.words = "с:".into();
        f.executor = "Петров".into();
    });
    report(wrong);
}

#[test]
fn an_unknown_key_is_just_a_word() {
    let mut wrong = Vec::new();
    for line in ["http://hd.example/Task/View/702185", "RDP:3389 не открывается", "ошибка: нет связи", "статуса: новый", "исп"]
    {
        typed_is(&mut wrong, line, |f| f.words = line.into());
    }
    report(wrong);
}

#[test]
fn a_condition_without_a_value_is_an_error_naming_it() {
    let w = World::new();
    let mut wrong = Vec::new();
    let cases = [
        ("исп:", "исполнител"),
        ("принтер набл:   ", "наблюдател"),
        ("заяв: \"\"", "заявител"),
        ("статус: «»", "статус"),
        ("сервис:", "сервис"),
        ("тип:", "тип"),
        ("исп: статус: Отложена", "исполнител"),
        ("тип: набл: Петров", "тип"),
    ];
    for (line, name) in cases {
        typed_fails(&mut wrong, line, &w.lists(), &[name]);
    }
    report(wrong);
}

#[test]
fn all_keys_in_one_line_fill_the_form_together() {
    let mut wrong = Vec::new();
    typed_is(
        &mut wrong,
        "сбой исп: я заяв: \"Сидоров Пётр\" набл: Иванов статус: работ сервис: этаж тип: инцид с: 01.11.2026 по: 05.11.2026 печати",
        |f| {
            f.words = "сбой печати".into();
            f.mine = true;
            f.creator = "Сидоров Пётр".into();
            f.observer = "Иванов".into();
            f.status = SearchStatus::One;
            f.status_id = 27;
            f.service_id = 845;
            f.type_id = 1010;
            f.changed_from = "01.11.2026".into();
            f.changed_to = "05.11.2026".into();
        },
    );
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R4: статус:
// ---------------------------------------------------------------------------------------------------------------------

fn one(f: &mut SearchFilter, id: i32) {
    f.status = SearchStatus::One;
    f.status_id = id;
}

#[test]
fn a_status_by_exact_name_beats_parts_and_kind_words() {
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "статус: Ожидание", |f| one(f, 37));
    typed_is(&mut wrong, "статус: открыта", |f| one(f, 31));
    typed_is(&mut wrong, "статус: ВЫПОЛНЕНА", |f| one(f, 29));
    typed_is(&mut wrong, "статус: \"в работе\"", |f| one(f, 27));
    typed_is(&mut wrong, "статус: прием", |f| one(f, 41));
    typed_is(&mut wrong, "статус: приём", |f| one(f, 41));
    report(wrong);
}

#[test]
fn kind_words_need_no_status_list_and_drop_the_number() {
    let mut wrong = Vec::new();
    let from = filter(|f| one(f, 27));
    let cases = [
        ("любой", SearchStatus::Any),
        ("Любые", SearchStatus::Any),
        ("все", SearchStatus::Any),
        ("открытые", SearchStatus::Open),
        ("открытая", SearchStatus::Open),
        ("открыта", SearchStatus::Open),
        ("ЗАКРЫТЫЕ", SearchStatus::Closed),
        ("закрытая", SearchStatus::Closed),
        ("закрыта", SearchStatus::Closed),
    ];
    for (word, status) in cases {
        let line = format!("статус: {word}");
        want(&mut wrong, &line, typed(&line, &from, &Lists::default()), Ok(SearchFilter { status, ..SearchFilter::default() }));
    }
    report(wrong);
}

#[test]
fn a_part_of_exactly_one_status_name_is_that_status() {
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "статус: согласов", |f| one(f, 36));
    typed_is(&mut wrong, "статус: ЛОЖЕН", |f| one(f, 42));
    typed_is(&mut wrong, "статус: \"ние отв\"", |f| one(f, 35));
    report(wrong);
}

#[test]
fn a_part_of_several_statuses_or_of_none_is_an_error() {
    let w = World::new();
    let mut wrong = Vec::new();
    typed_fails(&mut wrong, "статус: ожид", &w.lists(), &["Ожидание ответа", "Ожидание согласования"]);
    typed_fails(&mut wrong, "статус: зависла", &w.lists(), &["зависла", "не найден"]);
    typed_fails(&mut wrong, "статус: работ", &Lists::default(), &["ещё не загрузился"]);
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R5: сервис:
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_service_by_its_exact_name_is_taken_with_children() {
    let w = World::new();
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "сервис: принтеры", |f| f.service_id = 844);
    typed_is(&mut wrong, "сервис: ОРГТЕХНИКА", |f| f.service_id = 840);
    typed_is(&mut wrong, "сервис: \"учет рабочего времени\"", |f| f.service_id = 880);
    let from = filter(|f| {
        f.service_id = 1;
        f.with_children = false;
    });
    want(&mut wrong, "набранный сервис берётся с вложенными", typed("сервис: сеть", &from, &w.lists()), Ok(filter(|f| f.service_id = 850)));
    report(wrong);
}

#[test]
fn a_part_of_a_service_name_takes_the_parent_over_its_children() {
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "сервис: оргтех", |f| f.service_id = 840);
    typed_is(&mut wrong, "сервис: принт", |f| f.service_id = 844);
    typed_is(&mut wrong, "сервис: этаж", |f| f.service_id = 845);
    typed_is(&mut wrong, "сервис: чеков", |f| f.service_id = 870);
    typed_is(&mut wrong, "сервис: учет", |f| f.service_id = 880);
    report(wrong);
}

#[test]
fn several_or_no_services_are_an_error() {
    let w = World::new();
    let mut wrong = Vec::new();
    typed_fails(&mut wrong, "сервис: печать", &w.lists(), &["Склад: печать чеков", "Склад: печать этикеток"]);
    // одно собственное название у двух сервисов
    typed_fails(&mut wrong, "сервис: доступ", &w.lists(), &["Доступ"]);
    typed_fails(&mut wrong, "сервис: бухгалтерия", &w.lists(), &["бухгалтерия", "не найден"]);
    typed_fails(&mut wrong, "сервис: принтеры", &Lists::default(), &["не загрузил"]);
    report(wrong);
}

#[test]
fn an_error_lists_at_most_five_services() {
    let many: Vec<Ref> = (1..=7).map(|i| service(i, &format!("Архив {i}"), &format!("{i}|"))).collect();
    let mut wrong = Vec::new();
    for (count, shown, more) in [(5, 5, false), (6, 5, true), (7, 5, true)] {
        let lists = Lists { services: Some(&many[..count]), ..Lists::default() };
        match typed("сервис: архи", &SearchFilter::default(), &lists) {
            Err(e) => {
                want(&mut wrong, &format!("из {count}: названо"), e.matches("Архив ").count(), shown);
                want(&mut wrong, &format!("из {count}: «…» в «{e}»"), e.contains('…'), more);
            }
            Ok(f) => wrong.push(format!("из {count}: ждали ошибку, пришла форма {f:?}")),
        }
    }
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R6: тип:
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_type_by_exact_name_or_a_part_of_exactly_one() {
    let mut wrong = Vec::new();
    typed_is(&mut wrong, "тип: запрос", |f| f.type_id = 1012);
    typed_is(&mut wrong, "тип: ИНЦИДЕНТ", |f| f.type_id = 1010);
    typed_is(&mut wrong, "тип: инцид", |f| f.type_id = 1010);
    typed_is(&mut wrong, "тип: \"на доступ\"", |f| f.type_id = 1011);
    typed_is(&mut wrong, "тип: приемк", |f| f.type_id = 1013);
    report(wrong);
}

#[test]
fn several_or_no_types_are_an_error() {
    let w = World::new();
    let mut wrong = Vec::new();
    typed_fails(&mut wrong, "тип: \"запрос на\"", &w.lists(), &["Запрос на обслуживание", "Запрос на доступ"]);
    typed_fails(&mut wrong, "тип: авария", &w.lists(), &["авария", "не найден"]);
    typed_fails(&mut wrong, "тип: инцидент", &Lists::default(), &["не загрузил"]);
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R7: только номер
// ---------------------------------------------------------------------------------------------------------------------

fn numbers(cases: &[(&str, Option<i32>)]) {
    let links = LinkParser::new(DEFAULT_ID_PATTERN);
    let mut wrong = Vec::new();
    for (line, expected) in cases {
        want(&mut wrong, &format!("строка «{line}»"), number_of(line, &links), *expected);
    }
    report(wrong);
}

#[test]
fn a_bare_number_of_four_to_eight_digits_is_a_ticket() {
    numbers(&[
        ("702185", Some(702185)),
        ("  702185 \t", Some(702185)),
        ("#702185", Some(702185)),
        ("№702185", Some(702185)),
        ("# 702185", Some(702185)),
        ("№  702185", Some(702185)),
        ("1234", Some(1234)),
        ("12345678", Some(12345678)),
    ]);
}

#[test]
fn anything_but_a_bare_number_is_not_a_ticket() {
    numbers(&[
        ("", None),
        ("   ", None),
        ("#", None),
        ("123", None),
        ("123456789", None),
        ("#12", None),
        ("##702185", None),
        ("-702185", None),
        ("+702185", None),
        ("702185 принтер", None),
        ("заявка 702185", None),
        ("\"702185\"", None),
        ("«702185»", None),
        ("70 2185", None),
        ("７０２１８５", None),
        // число в строке — настоящий ответ, чтобы проверка не прошла на пустышке
        ("702185.", None),
    ]);
}

#[test]
fn a_link_alone_is_its_ticket_and_a_link_among_words_is_not() {
    numbers(&[
        ("https://hd.example.ru/Task/View/702185", Some(702185)),
        ("  HTTP://hd.example.ru/Task/View/702185?tab=1  ", Some(702185)),
        ("https://hd.example.ru/", None),
        ("см https://hd.example.ru/Task/View/702185", None),
        ("https://hd.example.ru/Task/View/702185 принтер", None),
        ("ftp://hd.example.ru/Task/View/702185", None),
        ("hd.example.ru/Task/View/702185", None),
    ]);
}

#[test]
fn quotes_around_a_number_alone_are_taken_off() {
    let mut wrong = Vec::new();
    for (words, expected) in [
        ("\"702185\"", "702185"),
        ("«702185»", "702185"),
        ("  \"702185\" ", "702185"),
        ("702185", "702185"),
        ("\"702185 принтер\"", "\"702185 принтер\""),
        ("\"ошибка\"", "\"ошибка\""),
        ("\"\"", "\"\""),
        ("\"702185", "\"702185"),
        ("\"702185»", "\"702185»"),
        ("ошибка \"702185\"", "ошибка \"702185\""),
        ("  принтер  ", "  принтер  "),
        ("", ""),
    ] {
        want(&mut wrong, &format!("слова «{words}»"), unquoted_number(words), expected);
    }
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R8: готовые поиски
// ---------------------------------------------------------------------------------------------------------------------

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn closed_names() -> ClosedNames {
    ClosedNames::new(&["Закрыта".to_string(), "Ожидание ответа с автозакрытием".to_string()])
}

fn preset(name: &str, filter: SearchFilter) -> Ready {
    Ready { name: name.into(), filter }
}

fn my_open() -> Ready {
    preset("Мои открытые", SearchFilter { mine: true, status: SearchStatus::Open, ..SearchFilter::default() })
}

fn my_closed(from: &str) -> Ready {
    preset(
        "Мои закрытые за месяц",
        SearchFilter { mine: true, status: SearchStatus::Closed, closed_from: from.into(), ..SearchFilter::default() },
    )
}

fn waiting(id: i32) -> Ready {
    preset("Ждут ответа", SearchFilter { mine: true, status: SearchStatus::One, status_id: id, ..SearchFilter::default() })
}

#[test]
fn without_statuses_there_are_two_ready_searches() {
    let expected = vec![my_open(), my_closed("15.10.2026")];
    assert_eq!(ready(None, &closed_names(), day(2026, 11, 15)), expected, "статусы не загружены");
    assert_eq!(ready(Some(&[]), &closed_names(), day(2026, 11, 15)), expected, "статусов нет");
    let dull = [status(31, "Открыта"), status(27, "В работе")];
    assert_eq!(ready(Some(&dull), &closed_names(), day(2026, 11, 15)), expected, "ждущего статуса нет");
}

#[test]
fn a_month_ago_is_the_same_day_or_the_end_of_a_shorter_month() {
    let mut wrong = Vec::new();
    for (today, from) in [
        (day(2026, 3, 31), "28.02.2026"),
        (day(2028, 3, 31), "29.02.2028"),
        (day(2026, 1, 31), "31.12.2025"),
        (day(2026, 7, 31), "30.06.2026"),
        (day(2026, 1, 5), "05.12.2025"),
    ] {
        want(&mut wrong, &format!("сегодня {today}"), ready(None, &closed_names(), today), vec![my_open(), my_closed(from)]);
    }
    report(wrong);
}

#[test]
fn waiting_for_an_answer_is_the_best_open_status_of_that_sense() {
    let today = day(2026, 11, 15);
    let mut wrong = Vec::new();
    let mut check = |what: &str, statuses: &[Status], id: Option<i32>| {
        let mut expected = vec![my_open(), my_closed("15.10.2026")];
        expected.extend(id.map(waiting));
        want(&mut wrong, what, ready(Some(statuses), &closed_names(), today), expected);
    };
    let wait = status(1, "Ожидание поставки");
    let clarify = status(2, "На уточнении");
    let answer = status(3, "Нужен ОТВЕТ");
    let answer_too = status(4, "Ожидание ответа");
    check("«ответ» сильнее стоящих раньше", &[wait.clone(), clarify.clone(), answer.clone()], Some(3));
    check("«уточн» сильнее «ожид»", &[wait.clone(), clarify.clone()], Some(2));
    check("только «ожид»", &[status(31, "Открыта"), wait.clone()], Some(1));
    check("из двух с «ответ» — первый", &[answer.clone(), answer_too.clone()], Some(3));
    check("закрытый по названию не в счёт", &[status(9, "Ожидание ответа с автозакрытием"), wait.clone()], Some(1));
    let fixed = Status { is_fixed: true, ..status(10, "Ответ дан") };
    let last = Status { is_final: true, ..status(11, "Ответ получен") };
    check("закрытые по признаку сервера не в счёт", &[fixed.clone(), last.clone(), clarify.clone()], Some(2));
    check("одни закрытые — двух готовых достаточно", &[fixed, last], None);
    report(wrong);
}

#[test]
fn the_same_search_ignores_the_limit_and_spaces_around_texts() {
    let a = everything();
    let mut wrong = Vec::new();
    want(&mut wrong, "сама с собой", same_search(&a, &a), true);
    want(&mut wrong, "другой предел", same_search(&a, &SearchFilter { limit: 500, ..a.clone() }), true);
    let pad = |s: &str| format!("  {}\t", s.trim());
    let padded = SearchFilter {
        words: pad(&a.words),
        executor: pad(&a.executor),
        creator: pad(&a.creator),
        observer: pad(&a.observer),
        created_from: pad(&a.created_from),
        created_to: pad(&a.created_to),
        changed_from: pad(&a.changed_from),
        changed_to: pad(&a.changed_to),
        closed_from: pad(&a.closed_from),
        closed_to: pad(&a.closed_to),
        ..a.clone()
    };
    want(&mut wrong, "пробелы вокруг текстов", same_search(&a, &padded), true);
    report(wrong);
}

#[test]
fn any_other_difference_makes_another_search() {
    let a = everything();
    let mut wrong = Vec::new();
    want(&mut wrong, "сама с собой", same_search(&a, &a), true);
    let edits: [fn(&mut SearchFilter); 20] = [
        |f| f.words = "Принтер".into(),
        |f| f.mine = false,
        |f| f.executor = "Пет ров".into(),
        |f| f.creator = "Другой".into(),
        |f| f.status = SearchStatus::Open,
        |f| f.status_id = 31,
        |f| f.service_id = 845,
        |f| f.with_children = true,
        |f| f.type_id = 1009,
        |f| f.created_from = "02.11.2026".into(),
        |f| f.created_to = "02.11.2026".into(),
        |f| f.changed_from = "02.11.2026".into(),
        |f| f.changed_to = "06.11.2026".into(),
        |f| f.closed_from = "".into(),
        |f| f.closed_to = "".into(),
        |f| f.saved_filter_id = 46,
        |f| f.include_archived = true,
        |f| f.observer_mine = false,
        |f| f.observer = "Другой".into(),
        |f| f.words = String::new(),
    ];
    for (i, edit) in edits.iter().enumerate() {
        let mut b = a.clone();
        edit(&mut b);
        want(&mut wrong, &format!("отличие №{i}: {b:?}"), same_search(&a, &b), false);
    }
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R9: имя для «Запомнить этот поиск»
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn the_suggested_name_is_the_words_and_the_values_of_the_chips() {
    let w = World::new();
    let mut wrong = Vec::new();
    let cases: [(SearchFilter, &str); 8] = [
        (
            filter(|f| {
                f.words = "  принтер ".into();
                f.mine = true;
                f.status = SearchStatus::Closed;
            }),
            "принтер · мои · закрытые",
        ),
        (
            filter(|f| {
                f.mine = true;
                f.executor = "Петров".into();
            }),
            "мои, Петров",
        ),
        // «мои» — только у исполнителя
        (filter(|f| f.observer_mine = true), "я"),
        (filter(|f| f.executor = "Яковлев".into()), "Яковлев"),
        (filter(|f| f.executor = "яковлев".into()), "яковлев"),
        (
            filter(|f| {
                f.mine = true;
                f.observer_mine = true;
            }),
            "мои · я",
        ),
        (
            filter(|f| {
                f.service_id = 870;
                f.include_archived = false;
            }),
            "Склад: печать чеков · Без архивных сервисов",
        ),
        (
            filter(|f| {
                f.creator = "Сидоров".into();
                f.changed_from = "01.11.2026".into();
            }),
            "Сидоров · с 01.11.2026",
        ),
    ];
    for (f, expected) in cases {
        want(&mut wrong, &format!("{f:?}"), suggested_name(&f, &w.lists()), expected.to_string());
    }
    report(wrong);
}

#[test]
fn a_search_with_nothing_set_is_named_all_tickets() {
    let mut wrong = Vec::new();
    for f in [
        SearchFilter::default(),
        filter(|f| {
            f.words = "   ".into();
            f.executor = " ".into();
            f.limit = 9;
        }),
    ] {
        want(&mut wrong, &format!("{f:?}"), suggested_name(&f, &Lists::default()), "Все заявки".to_string());
    }
    report(wrong);
}

#[test]
fn a_name_longer_than_sixty_characters_is_cut_with_an_ellipsis() {
    let named = |n: usize| suggested_name(&filter(|f| f.words = "ж".repeat(n)), &Lists::default());
    let mut wrong = Vec::new();
    want(&mut wrong, "59 знаков", named(59), "ж".repeat(59));
    want(&mut wrong, "ровно 60", named(60), "ж".repeat(60));
    want(&mut wrong, "61", named(61), format!("{}…", "ж".repeat(59)));
    // предел — на всё имя, а не на слова
    let long = filter(|f| {
        f.words = "ж".repeat(55);
        f.mine = true;
    });
    want(&mut wrong, "слова и фишка вместе", suggested_name(&long, &Lists::default()), format!("{} · м…", "ж".repeat(55)));
    report(wrong);
}

// ---------------------------------------------------------------------------------------------------------------------
// R10: вид статуса
// ---------------------------------------------------------------------------------------------------------------------

#[test]
fn a_status_named_closed_is_closed_even_if_it_waits() {
    let mut wrong = Vec::new();
    for name in ["Закрыта", " закрыта ", "Ожидание ответа с автозакрытием"] {
        want(&mut wrong, name, kind_of(name, &closed_names()), Kind::Closed);
    }
    report(wrong);
}

#[test]
fn a_status_that_waits_is_told_from_an_open_one() {
    let mut wrong = Vec::new();
    for name in ["Ожидание ответа", "Нужен ОТВЕТ", "На уточнении", "Уточнение", "Ожидает поставки"]
    {
        want(&mut wrong, name, kind_of(name, &closed_names()), Kind::Waiting);
    }
    for name in ["Открыта", "В работе", "Выполнена", ""] {
        want(&mut wrong, name, kind_of(name, &closed_names()), Kind::Open);
    }
    report(wrong);
}

/// Условие без значения перед другим условием — ошибка и тогда, когда следующее — дата («исп: с: 01.11.2026»); а «с:» без даты — слово, и
/// значением оно быть может; слитное «с:полный» остаётся одним словом.
#[test]
fn a_condition_before_another_one_has_no_value() {
    let lists = Lists::default();
    let f = SearchFilter::default();
    let why = typed("исп: с: 01.11.2026", &f, &lists).expect_err("у «исп:» нет значения");
    assert!(why.contains("Исполнитель"), "сказано, у чего: {why}");
    assert_eq!(typed("диск с:полный", &f, &lists).unwrap().words, "диск с:полный");
}

/// Рядом с условиями было одно число: дальше оно остаётся словами (в кавычках), а не становится номером заявки при следующем «Найти».
#[test]
fn a_number_left_of_the_conditions_stays_words() {
    let lists = Lists::default();
    let f = SearchFilter::default();
    for line in ["702185 исп: Петров", "исп: Петров #702185", "№ 702185 исп: Петров"] {
        let words = typed(line, &f, &lists).unwrap().words;
        assert_eq!(words, "\"702185\"", "«{line}»");
        assert_eq!(number_of(&words, &LinkParser::new(DEFAULT_ID_PATTERN)), None, "«{line}» — снова не номер");
        assert_eq!(unquoted_number(&words), "702185", "а на сервер — без кавычек");
    }
    assert_eq!(typed("702185", &f, &lists).unwrap().words, "702185", "без условий — как набрано");
    assert_eq!(typed("12 исп: Петров", &f, &lists).unwrap().words, "12", "две цифры — не номер, кавычки ни к чему");
}

/// Чего строка ждёт: условие по справочнику, который ещё не загружен; остальное ждать нечего.
#[test]
fn a_line_waits_only_for_a_list_it_needs() {
    let w = World::new();
    let none = Lists::default();
    for line in ["сервис: печать", "x тип: инцидент", "статус: в работе"] {
        assert!(waits_for_lists(line, &none), "«{line}» — справочника нет");
        assert!(!waits_for_lists(line, &w.lists()), "«{line}» — справочник есть");
    }
    for line in ["", "принтер", "исп: Петров", "статус: закрытые", "сервис:", "ошибка: сервис"]
    {
        assert!(!waits_for_lists(line, &none), "«{line}» — ждать нечего");
    }
}

// =====================================================================================================================
// Быстрый поиск поверх доски (1.4.0): слова строки и `Tab`
// =====================================================================================================================

/// По каким словам строки искать карточки: условия — не слова, и недописанное условие в конце — тоже; кавычки снимаются.
#[test]
fn the_words_of_a_line_are_what_is_left_of_its_conditions() {
    let mut wrong = Vec::new();
    for (line, expected) in [
        ("", vec![]),
        ("  принтер   этаж ", vec!["принтер", "этаж"]),
        ("принтер исп: я статус: закрытые", vec!["принтер"]),
        ("исп: Петров принтер", vec!["принтер"]),
        // условие ещё набирают
        ("принтер исп:", vec!["принтер"]),
        ("принтер исп: ", vec!["принтер"]),
        ("исп: статус: закрытые бумага", vec!["бумага"]),
        ("принтер с:", vec!["принтер"]),
        ("принтер по: ", vec!["принтер"]),
        // «с:» не перед датой, но не последняя, — слово, как и при поиске
        ("диск с: полный", vec!["диск", "с:", "полный"]),
        ("принтер с: 01.11.2026", vec!["принтер"]),
        ("\"702185\"", vec!["702185"]),
        ("«702185» \"\"", vec!["702185"]),
        ("сервис: \"склад печать", vec![]),
    ] {
        want(&mut wrong, &format!("слова «{line}»"), words(line), expected);
    }
    report(wrong);
}

fn completes(wrong: &mut Vec<String>, lists: &Lists, cases: &[(&str, Option<&str>)]) {
    for (line, expected) in cases {
        want(wrong, &format!("Tab после «{line}»"), complete(line, lists), expected.map(String::from));
    }
}

/// `Tab`: начало имени — до условия, готовое — следующее; пустое условие меняется на следующее по кругу, уже заданные пропускаются.
#[test]
fn tab_writes_the_next_condition() {
    let (mut wrong, w) = (Vec::new(), World::new());
    completes(
        &mut wrong,
        &w.lists(),
        &[
            ("", Some("исп: ")),
            ("принтер", Some("принтер исп: ")),
            ("принтер ", Some("принтер исп: ")),
            ("принтер ис", Some("принтер исп: ")),
            ("ст", Some("статус: ")),
            ("СЕР", Some("сервис: ")),
            ("т", Some("тип: ")),
            ("по", Some("по: ")),
            // «с» — начало трёх имён: первое по порядку, дальше — по кругу
            ("с", Some("статус: ")),
            ("исп:", Some("заяв: ")),
            ("исп: ", Some("заяв: ")),
            ("принтер заяв: ", Some("принтер набл: ")),
            ("набл: ", Some("статус: ")),
            ("статус: ", Some("сервис: ")),
            ("сервис: ", Some("тип: ")),
            ("тип: ", Some("с: ")),
            ("с: ", Some("по: ")),
            ("по: ", Some("исп: ")),
            ("исполнитель: ", Some("заяв: ")),
            // заданные второй раз не предлагаются
            ("исп: я ", Some("исп: я заяв: ")),
            ("исп: я", Some("исп: я заяв: ")),
            ("исп: я заяв: ", Some("исп: я набл: ")),
            ("исп: я по: ", Some("исп: я заяв: ")),
            ("заяв: Петров исп: ", Some("заяв: Петров набл: ")),
            ("исп: я ис", Some("исп: я ис заяв: ")),
            ("с: 01.11.2026", Some("с: 01.11.2026 исп: ")),
            (
                "исп: я заяв: П набл: Р статус: открытые сервис: Сеть тип: Инцидент с: 01.11.2026 ",
                Some("исп: я заяв: П набл: Р статус: открытые сервис: Сеть тип: Инцидент с: 01.11.2026 по: "),
            ),
            ("исп: я заяв: П набл: Р статус: открытые сервис: Сеть тип: Инцидент с: 01.11.2026 по: 02.11.2026", None),
        ],
    );
    report(wrong);
}

/// `Tab` после начала значения статуса, сервиса или типа: название из справочника (с пробелами — в кавычках), дальше — следующее условие.
#[test]
fn tab_finishes_a_value_from_the_lists() {
    let (mut wrong, w) = (Vec::new(), World::new());
    completes(
        &mut wrong,
        &w.lists(),
        &[
            ("статус: зак", Some("статус: закрытые ")),
            ("статус: ОТК", Some("статус: открытые ")),
            ("статус: лю", Some("статус: любой ")),
            ("статус: закрытые", Some("статус: закрытые исп: ")),
            ("статус: закрытые ", Some("статус: закрытые исп: ")),
            ("статус: вы", Some("статус: Выполнена ")),
            ("статус: ожид", Some("статус: \"Ожидание ответа\" ")),
            // не с начала — тоже: начало важнее
            ("статус: согл", Some("статус: \"Ожидание согласования\" ")),
            ("статус: прием", Some("статус: прием исп: ")),
            ("принтер сервис: принт", Some("принтер сервис: Принтеры ")),
            ("сервис: \"склад: печать э", Some("сервис: \"Склад: печать этикеток\" ")),
            ("сервис: «склад: печать э", Some("сервис: \"Склад: печать этикеток\" ")),
            ("сервис: \"склад: печать этикеток\"", Some("сервис: \"склад: печать этикеток\" исп: ")),
            ("статус: ъъъ", None),
            ("тип: инц", Some("тип: Инцидент ")),
            ("тип: ожид", None),
            ("сервис: сет", Some("сервис: Сеть ")),
            // имена людей не из справочника: значение как есть
            ("исп: Пет", Some("исп: Пет заяв: ")),
        ],
    );
    let none = Lists::default();
    completes(
        &mut wrong,
        &none,
        &[("сервис: печ", None), ("тип: инц", None), ("статус: ожид", None), ("статус: зак", Some("статус: закрытые "))],
    );
    let odd = [status(1, "Ждёт \"счёт\" от нас")];
    completes(
        &mut wrong,
        &Lists { statuses: Some(&odd), ..Lists::default() },
        &[("статус: ждет", Some("статус: «Ждёт \"счёт\" от нас» "))],
    );
    report(wrong);
}
