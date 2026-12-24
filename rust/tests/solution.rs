//! Ответ по существу (1.9.0, docs/HISTORY.md «1.9.0», решение 4; проверки 12–18): чем заявку решили, если закрыли её словами «актуально ли ещё?».
//! Файл заявки — такой, как пишет выгрузка. У C# такой колонки нет: остальные — как у него (`export_table.rs`).

use chrono::{DateTime, Duration, FixedOffset};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticketboard::export::files::{TICKETS_FOLDER, months_on_disk};
use ticketboard::export::solution::solution;
use ticketboard::export::table::{self, TABLE_FILE};
use ticketboard::export::{Context, format, read};
use ticketboard::intraservice::{Event, Extra, Found};
use ticketboard::rules::ClosedNames;
use ticketboard::similar::{Question, look};

const MASTER: &str = "Мастеров Олег";
const ASKER: &str = "Заявкина Анна";
const NAGGING: &str = "Добрый день! Прошу уточнить, обращение актуально?";

fn day(n: i64) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339("2026-10-01T10:00:00+03:00").unwrap() + Duration::days(n)
}

/// Записи переписки по порядку: (кто, внутренняя, текст); на последней заявка закрывается.
fn events(said: &[(&str, bool, &str)]) -> Vec<Event> {
    let last = said.len() - 1;
    let event = |(i, (who, internal, text)): (usize, &(&str, bool, &str))| Event {
        date: Some(day(i as i64)),
        author: who.to_string(),
        status: if i == last { "Закрыта" } else { "" }.into(),
        comment: Some(text.to_string()),
        is_public: Some(!internal),
        is_final: i == last,
        ..Event::default()
    };
    said.iter().enumerate().map(event).collect()
}

/// Файл закрытой заявки, как его пишет выгрузка.
fn file(id: i32, title: &str, events: &[Event]) -> String {
    let found = Found {
        id,
        name: title.into(),
        status: "Закрыта".into(),
        creator: Some(ASKER.into()),
        created: Some(day(0)),
        extra: Some(Extra { closed: Some(day(20)), ..Extra::default() }),
        ..Found::default()
    };
    format(
        &found,
        events,
        "https://is.example",
        &day(30),
        false,
        &Context { closed: ClosedNames::new(&["Закрыта".to_string()]), ..Context::default() },
    )
}

/// Ответ по существу у заявки с такой перепиской.
fn solved(said: &[(&str, bool, &str)]) -> String {
    let text = file(1, "Не печатает", &events(said));
    let closing = read::prop(&text, "closing_comment");
    assert!(!closing.is_empty(), "образец: чем закрыли — в свойствах файла");
    solution(&closing, || Some(text))
}

/// То же, когда мастер сказал `text`, а закрыл пустым вопросом.
fn after(text: &str) -> String {
    solved(&[(MASTER, false, text), (MASTER, false, NAGGING)])
}

/// То же, когда мастер закрыл словами `text`, а до того сказал дело.
fn closed_with(text: &str) -> String {
    solved(&[(MASTER, false, "Перезапустил службу печати"), (MASTER, false, text)])
}

const REAL: &str = "Перезапустил службу печати";

// ---------- ответ по делу остаётся ----------

#[test]
fn a_closing_reply_that_says_what_was_done_stays() {
    for text in [
        "Заменил картридж, проверьте, пожалуйста",
        "Отменил",
        "Признак снят",
        "Проведено. Заявку закрываю?",
        "Добрый день! Доступ выдан, можно работать",
        "Повторная заявка, см. 712182",
    ] {
        assert_eq!(closed_with(text), text);
    }
}

// ---------- пустой — берётся прежний ----------

#[test]
fn a_question_a_request_or_a_stock_phrase_gives_way_to_an_earlier_reply() {
    for text in [
        "Заявка актуальна?",
        "Обращение актуально ?",
        "Добрый день! Прошу уточнить, обращение актуально?",
        "Добрый день. Заявка закрыта в связи с отсутствием обратной связи.",
        "Добрый день. Заявку закрыл, в связи с отсутствием обратной связи",
        "Уточните, пожалуйста: заявка решена? Можно ли её закрывать? Если остались вопросы или что-то не работает, напишите.",
        "Коллеги, подскажите, пожалуйста, заявку можно закрывать",
        "Проверьте сейчас, пожалуйста",
        "Пробуйте",
        "Готово",
        "Хорошей смены!",
        "Всегда пожалуйста! Хорошего дня.",
        "да, спасибо",
        ".",
        "Ещё один доступ к принтеру нужен?",
        "Напишите номер принтера",
        "Исправлено",
        "Выполнено, коллеги",
        "Сделал, всё работает",
        "Принято в работу, ожидаем",
        "Ок, понял",
        "Просьба подтвердить решение вопроса? Если нужно, создайте новое обращение",
        // просьба остаётся просьбой, что бы в предложении ни стояло
        "Пришлите скриншот ошибки",
        "Сообщи номер кабинета",
        "Приложите файл журнала",
        "Уточни, какой кабель стоит",
        "Скажите логин сотрудника",
        "Позовите дежурного инженера",
        "Созвонитесь с Ивановым",
        "Пользователь Петров Пётр согласовал заявку.",
        "Подскажи версию драйвера",
    ] {
        assert_eq!(closed_with(text), REAL, "закрыта словами «{text}»");
    }
}

#[test]
fn a_closing_reply_whose_first_line_says_what_was_done_stays() {
    // в свойствах файла она уже одной строкой: «Обновил драйвер принтера Подскажите, всё работает?» — будто один вопрос
    let closing = "Обновил драйвер принтера\nПодскажите, всё работает?";
    assert_eq!(closed_with(closing), "Обновил драйвер принтера Подскажите, всё работает?");
}

#[test]
fn a_reply_about_a_user_is_not_an_approval() {
    let text = "Пользователь был заблокирован, разблокировал учётную запись.";
    assert_eq!(after(text), text);
    assert_eq!(after("Начальник отдела согласовал заявку"), "Начальник отдела согласовал заявку", "словами человека");
}

#[test]
fn the_same_question_asked_twice_is_searched_from_its_last_time() {
    let said = [(MASTER, false, REAL), (MASTER, false, NAGGING), (MASTER, false, "Заменил картридж в принтере"), (MASTER, false, NAGGING)];
    assert_eq!(solved(&said), "Заменил картридж в принтере");
}

#[test]
fn of_several_earlier_replies_the_last_one_that_says_something_is_taken() {
    let said = [
        (MASTER, false, "Посмотрел журнал, служба печати стоит"),
        (MASTER, false, "Обновил драйвер и перезапустил службу"),
        (MASTER, false, "Проверьте, пожалуйста"),
        (MASTER, false, "Под каким пользователем входите?"),
        (MASTER, false, NAGGING),
    ];
    assert_eq!(solved(&said), "Обновил драйвер и перезапустил службу");
}

#[test]
fn an_earlier_reply_of_one_word_is_not_enough() {
    // у ответа, которым закрыли, одного слова довольно («отменил»), а прежний без разговора вокруг ничего не скажет
    assert_eq!(solved(&[(MASTER, false, REAL), (MASTER, false, "Снято"), (MASTER, false, NAGGING)]), REAL);
}

#[test]
fn a_sentence_that_only_asks_does_not_make_a_reply() {
    assert_eq!(after("Перезагрузили компьютер? Кабель питания проверяли?"), "", "одни вопросы");
    assert_eq!(after("Напишите номер кабинета и телефон"), "", "просьба");
    let both = "Напишите номер кабинета. Драйвер принтера обновлён";
    assert_eq!(after(both), both, "есть и дело — реплика целиком");
}

// ---------- чьи слова не в счёт ----------

#[test]
fn words_of_the_asker_and_internal_ones_are_passed_over() {
    let said = [
        (MASTER, false, REAL),
        (MASTER, true, "Внутренняя заметка про драйвер принтера"),
        (ASKER, false, "Всё заработало после перезагрузки компьютера"),
        (MASTER, false, NAGGING),
    ];
    assert_eq!(solved(&said), REAL);
}

#[test]
fn a_robot_and_an_approval_are_passed_over() {
    let said = [
        (MASTER, false, REAL),
        ("IntraService", false, "Срок выполнения заявки продлён регламентом"),
        ("Петров Пётр", false, "Пользователь Петров Пётр согласовал заявку."),
        (MASTER, false, NAGGING),
    ];
    assert_eq!(solved(&said), REAL);
}

#[test]
fn words_said_after_the_closing_reply_are_not_the_solution() {
    // после ответа, которым закрыли, могли дописать другие — это уже не про решение
    let mut all = events(&[(MASTER, false, REAL), (MASTER, false, NAGGING)]);
    for (n, text) in [(9, "Перенёс карточку в архив отдела"), (10, "Проставил трудозатраты за месяц")]
    {
        all.push(Event {
            date: Some(day(n)),
            author: "Диспетчер".into(),
            comment: Some(text.into()),
            is_public: Some(true),
            ..Event::default()
        });
    }
    let text = file(1, "Не печатает", &all);
    assert_eq!(read::prop(&text, "closing_comment"), NAGGING, "образец: закрыли вопросом");
    assert_eq!(solution(NAGGING, || Some(text)), REAL);
}

// ---------- нечего сказать, вид ----------

#[test]
fn nothing_said_gives_nothing() {
    assert_eq!(after("Спасибо"), "");
    let unread = || -> Option<String> { panic!("файл читать незачем") };
    assert_eq!(solution("", unread), "", "ответа, которым закрыли, нет — заявка не закрыта");
    assert_eq!(solution("Доступ выдан", unread), "Доступ выдан");
    assert_eq!(solution(NAGGING, || Some("не файл заявки".into())), "");
    assert_eq!(solution(NAGGING, || None), "", "файл не прочитался");
}

#[test]
fn a_long_reply_is_one_line_of_three_hundred_characters() {
    let long = format!("Обновил драйвер\n\nпринтера: {}", "слово ".repeat(80));
    let got = after(&long);
    assert!(got.starts_with("Обновил драйвер принтера: слово слово"), "{got}");
    assert!(got.ends_with('…') && !got.contains('\n'));
    assert_eq!(got.chars().count(), 301, "триста знаков и «…», как у ответа, которым закрыли");
}

#[test]
fn a_password_put_together_by_one_line_is_hidden() {
    // в файле пароль под словом «пароль:» через строку не виден как пара; в одной строке — виден
    let got = after("Учётка создана, вход общий, пароль:\n\n\nqwerty-55");
    assert!(!got.contains("qwerty-55"), "{got}");
    assert!(got.contains("Учётка создана"));
}

// ---------- таблица ----------

struct Tmp(PathBuf);

impl Tmp {
    fn new() -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!("tb-solution-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        fs::create_dir_all(path.join(TICKETS_FOLDER).join("2026-10")).unwrap();
        Tmp(path)
    }
    fn put(&self, id: i32, title: &str, events: &[Event]) {
        fs::write(self.0.join(TICKETS_FOLDER).join("2026-10").join(format!("{id} — t.md")), file(id, title, events)).unwrap();
    }
    fn write_table(&self) {
        let months = months_on_disk(&self.0.join(TICKETS_FOLDER)).unwrap();
        assert_eq!(table::write(&self.0, &[], &months, &|| false, &|_| {}).unwrap(), "");
    }
    /// Колонка таблицы по номеру заявки.
    fn cell(&self, id: i32, column: &str) -> String {
        let records = table::records(fs::read_to_string(self.0.join(TABLE_FILE)).unwrap().trim_start_matches('\u{FEFF}')).unwrap();
        let at = records[0].iter().position(|n| n == column).unwrap_or_else(|| panic!("нет колонки {column}"));
        records.iter().find(|r| r[0] == id.to_string()).expect("строка заявки")[at].clone()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_table_has_both_the_closing_reply_and_the_solution() {
    let base = Tmp::new();
    base.put(1, "Не печатает", &events(&[(MASTER, false, REAL), (MASTER, false, NAGGING)]));
    base.put(2, "Нет доступа", &events(&[(MASTER, false, "Доступ выдан")]));
    base.put(3, "Нет звука", &events(&[(MASTER, false, "Готово")]));
    base.write_table();
    assert_eq!([base.cell(1, "closing_comment"), base.cell(1, "solution")], [NAGGING, REAL]);
    assert_eq!([base.cell(2, "closing_comment"), base.cell(2, "solution")], ["Доступ выдан", "Доступ выдан"]);
    assert_eq!([base.cell(3, "closing_comment"), base.cell(3, "solution")], ["Готово", ""]);
}

#[test]
fn the_table_says_when_the_file_was_written() {
    let base = Tmp::new();
    base.put(1, "Не печатает", &events(&[(MASTER, false, REAL)]));
    base.write_table();
    assert_eq!(base.cell(1, "exported"), "2026-10-31T10:00:00+03:00", "как в свойствах файла: `day(30)`");
}

#[test]
fn html_and_plugin_commands_go_into_the_table_as_in_the_properties() {
    let base = Tmp::new();
    base.put(1, "Не печатает", &events(&[(MASTER, false, "Исправил <script> и $= в шаблоне печати"), (MASTER, false, NAGGING)]));
    base.put(2, "Не печатает", &events(&[(MASTER, false, "Исправил <script> и $= в шаблоне печати")]));
    base.write_table();
    let got = base.cell(1, "solution");
    assert_eq!(got, base.cell(2, "closing_comment"), "как в свойствах файла");
    assert!(!got.contains("<script>"), "{got}");
    assert_eq!(table::read(&base.0).unwrap()[0].solution, "Исправил <script> и $= в шаблоне печати", "прочитанное — словами человека");
}

#[test]
fn a_table_without_the_column_is_built_anew_by_a_pass_with_nothing_to_write() {
    let base = Tmp::new();
    base.put(1, "Не печатает", &events(&[(MASTER, false, REAL), (MASTER, false, NAGGING)]));
    base.write_table();
    // какой её писала 1.8: без колонки
    let path = base.0.join(TABLE_FILE);
    let text = fs::read_to_string(&path).unwrap();
    let old: String = table::records(text.trim_start_matches('\u{FEFF}'))
        .unwrap()
        .into_iter()
        .map(|mut r| {
            // какой её писала 1.8: без колонок 1.9 и 1.10, с конца
            for name in ["exported", "solution"] {
                r.remove(table::columns().iter().position(|c| c.name == name).unwrap());
            }
            table::line(&r)
        })
        .collect();
    fs::write(&path, format!("\u{FEFF}{old}")).unwrap();
    assert_eq!(table::read(&base.0).expect("прежняя таблица читается")[0].solution, NAGGING, "нет колонки — чем закрыли");
    base.write_table();
    assert_eq!(fs::read_to_string(&path).unwrap(), text, "собрана заново, как была");
}

#[test]
fn similar_solved_show_the_solution() {
    let base = Tmp::new();
    base.put(1, "Не печатает принтер", &events(&[(MASTER, false, REAL), (MASTER, false, NAGGING)]));
    base.put(2, "Не печатает плоттер", &events(&[(MASTER, false, "Готово")]));
    base.write_table();
    let ask = |title: &str| Question { title: title.into(), ..Question::default() };
    let closed = ClosedNames::new(&["Закрыта".to_string()]);
    let rows = table::read(&base.0).unwrap();
    let first = |title: &str| look(&base.0, &rows, &ask(title), &closed).remove(0).solution;
    assert_eq!(first("Не печатает принтер"), REAL);
    assert_eq!(first("Не печатает плоттер"), "Готово", "по существу не сказано ничего — чем закрыли");
}

#[test]
fn the_solution_is_not_taken_from_a_property_of_the_file() {
    // свойство с таким именем — не наше: выгрузка его не пишет
    let text = file(1, "Не печатает", &events(&[(MASTER, false, "Готово")])).replacen("source:", "solution: \"чужое\"\nsource:", 1);
    assert_eq!(read::prop(&text, "solution"), "чужое");
    let base = Tmp::new();
    fs::write(base.0.join(TICKETS_FOLDER).join("2026-10").join("1 — t.md"), text).unwrap();
    base.write_table();
    assert_eq!(base.cell(1, "solution"), "");
}
