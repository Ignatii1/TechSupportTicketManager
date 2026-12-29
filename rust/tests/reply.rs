//! Правила формы «Ответить…» (1.14.0, docs/HISTORY.md «1.14.0», проверки 6–11): что на кнопке и что уходит, какие статусы
//! предложить, изменилась ли переписка, пока писали, дошёл ли комментарий, куда встанет карточка, что сказать заявителю.
//! Люди, заявки и статусы придуманы.

use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use std::fmt::Debug;
use ticketboard::board::Status as Column;
use ticketboard::intraservice::html::html_to_text;
use ticketboard::intraservice::{Change, Event, Said, Status};
use ticketboard::pages::page;
use ticketboard::reply::{Button, Form, News, arrived, choices, column_after, first_name, hint, news, offered, reminder};
use ticketboard::rules::ClosedNames;

/// Строка таблицы: что за случай, что вышло, чего ждали.
type Row<T> = (String, T, T);

/// Все строки таблицы, где вышло не то, — разом: первая не прячет остальных.
#[track_caller]
fn check<T: PartialEq + Debug>(rows: impl IntoIterator<Item = Row<T>>) {
    let rows: Vec<Row<T>> = rows.into_iter().collect();
    let wrong: Vec<String> = rows
        .iter()
        .filter(|(_, got, want)| got != want)
        .map(|(what, got, want)| format!("{what}\n    вышло: {got:?}\n    ждали: {want:?}"))
        .collect();
    assert!(wrong.is_empty(), "не так {} из {}:\n  {}", wrong.len(), rows.len(), wrong.join("\n  "));
}

fn status(id: i32, name: &str) -> Status {
    Status { id, name: name.into(), ..Status::default() }
}

/// Статус, для которого комментарий обязателен.
fn strict(id: i32, name: &str) -> Status {
    Status { is_comment_required: true, ..status(id, name) }
}

// ---------- кнопка и запрос ----------

const WAITS: &str = "Ожидание ответа пользователя";

/// Что набрано: слова, внутренний ли, статус.
fn form(text: &str, internal: bool, status: Option<Status>) -> Form {
    Form { text: text.into(), internal, status }
}

#[test]
fn the_button_says_what_will_happen_and_is_off_when_there_is_nothing_to_send() {
    let done = || Some(status(29, "Выполнена"));
    let waits = || Some(strict(46, WAITS));
    let rows = [
        // нечего отправлять
        (form("", false, None), "Отправить", false),
        (form("", true, None), "Отправить", false),
        (form(" \r\n\t \u{a0}", false, None), "Отправить", false),
        // только слова
        (form("Готово", false, None), "Отправить заявителю", true),
        (form("Готово", true, None), "Отправить сотрудникам", true),
        // слова и статус
        (form("Готово", false, done()), "Отправить заявителю и сменить статус на «Выполнена»", true),
        (form("Готово", true, done()), "Отправить сотрудникам и сменить статус на «Выполнена»", true),
        (form("Какая модель?", false, waits()), "Отправить заявителю и сменить статус на «Ожидание ответа пользователя»", true),
        // только статус: слов нет — и увидеть некому, внутренний он или нет
        (form("", false, done()), "Сменить статус на «Выполнена»", true),
        (form("", true, done()), "Сменить статус на «Выполнена»", true),
        (form("\n \n", false, done()), "Сменить статус на «Выполнена»", true),
        // комментарий обязателен: пробелы — не комментарий
        (form("", false, waits()), "Сменить статус на «Ожидание ответа пользователя»", false),
        (form(" \r\n ", false, waits()), "Сменить статус на «Ожидание ответа пользователя»", false),
        (form(" \r\n ", true, waits()), "Сменить статус на «Ожидание ответа пользователя»", false),
    ];
    check(rows.map(|(f, text, enabled)| (format!("{f:?}"), f.button(), Button { text: text.into(), enabled })));
}

#[test]
fn the_words_go_without_outer_blanks_and_with_their_lines() {
    let rows = [
        ("", ""),
        (" \r\n\t \u{a0}", ""),
        ("  Готово. ", "Готово."),
        ("\r\n\r\nЗдравствуйте.\r\n\r\nПечать работает.\r\n", "Здравствуйте.\n\nПечать работает."),
        ("а\r\nб\nв", "а\nб\nв"),
        // внутри — как написано: отступы, пробелы в конце строки, пустые строки подряд
        ("Шаги:\n  1. Пуск  \n\n\n\t2. Печать", "Шаги:\n  1. Пуск  \n\n\n\t2. Печать"),
    ];
    check(rows.map(|(text, want)| (format!("{text:?}"), form(text, false, None).words(), want.to_string())));
}

#[test]
fn the_request_holds_only_what_the_person_chose() {
    let said = |text: &str, internal| Some(Said { text: text.into(), internal });
    let done = || Some(status(29, "Выполнена"));
    let read = || Some("2026-12-28T10:00:00.1234567".to_string());
    let rows = [
        ("только слова", form(" Готово.\r\nПроверьте ", false, None), read(), None, said("Готово.\nПроверьте", false)),
        ("только слова, внутренний", form("Готово", true, None), read(), None, said("Готово", true)),
        ("слова и статус", form("Готово", false, done()), read(), Some(29), said("Готово", false)),
        // пустой комментарий не уходит: заявитель увидел бы пустую запись
        ("только статус", form("", false, done()), read(), Some(29), None),
        ("статус и пробелы", form(" \r\n ", true, done()), read(), Some(29), None),
        ("ничего", form(" ", false, None), read(), None, None),
        ("когда меняли заявку, сервер не сказал", form("Готово", false, done()), None, Some(29), said("Готово", false)),
    ];
    check(rows.map(|(what, f, changed, status_id, comment)| {
        let want = Change { status_id, comment, changed: changed.clone() };
        (what.to_string(), f.change(changed), want)
    }));
}

// ---------- какие статусы предложить ----------

/// Справочник сервера: частые — не первыми, «Выполнена» раньше «Ожидания».
fn directory() -> Vec<Status> {
    vec![
        status(31, "Открыта"),
        status(27, "В процессе"),
        Status { is_fixed: true, ..status(29, "Выполнена") },
        status(30, "Отменена"),
        strict(46, WAITS),
        status(28, "Закрыта"),
    ]
}

/// Случай, справочник, права, нынешний статус, номера предложенных.
type Offer<'a> = (&'a str, Vec<Status>, Option<&'a [i32]>, Option<i32>, &'a [i32]);

#[test]
fn the_statuses_are_the_allowed_ones_with_the_usual_two_first() {
    let with = |extra: &[Status]| [directory(), extra.to_vec()].concat();
    let rows: Vec<Offer> = vec![
        ("прав сервер не дал — весь справочник", directory(), None, Some(31), &[46, 29, 27, 30, 28]),
        ("права пусты — некуда", directory(), Some(&[]), Some(31), &[]),
        ("права — порядок всё равно справочника", directory(), Some(&[28, 29, 30, 27]), Some(31), &[29, 27, 30, 28]),
        ("права: частых среди них нет", directory(), Some(&[28, 27]), Some(31), &[27, 28]),
        ("права: номер дважды и номер не из справочника", directory(), Some(&[27, 99, 27]), Some(31), &[27]),
        ("нынешнего нет, даже если права его дают", directory(), Some(&[29, 46, 31]), Some(46), &[29, 31]),
        ("нынешний — частый", directory(), None, Some(29), &[46, 31, 27, 30, 28]),
        ("нынешний неизвестен — убирать нечего", directory(), None, None, &[46, 29, 31, 27, 30, 28]),
        ("нынешний неизвестен, права даны", directory(), Some(&[31, 29]), None, &[29, 31]),
        ("справочник пуст", vec![], None, Some(31), &[]),
        ("справочник пуст, права даны", vec![], Some(&[29]), None, &[]),
        ("один статус в справочнике дважды — показан один раз", with(&directory()), None, Some(31), &[46, 29, 27, 30, 28]),
        // номер другой — и статус другой: права дали второй, он и нужен
        ("тёзка с другим номером, права — на него", with(&[status(59, "Выполнена")]), Some(&[59, 27]), Some(31), &[59, 27]),
        (
            "регистр в названии не важен",
            vec![status(1, "Открыта"), status(2, "ВЫПОЛНЕНА"), status(3, "ожидание ответа Пользователя")],
            None,
            Some(1),
            &[3, 2],
        ),
        (
            "похожие названия — не частые",
            vec![status(1, "Не выполнена"), status(2, "Выполнена частично"), status(3, "Ожидание ответа"), status(4, "Выполнена")],
            None,
            None,
            &[4, 1, 2, 3],
        ),
    ];
    check(rows.into_iter().map(|(what, directory, allowed, current, want)| {
        let got: Vec<i32> = choices(&directory, allowed, current).iter().map(|s| s.id).collect();
        (what.to_string(), got, want.to_vec())
    }));
    // статус — целиком: по нему форма узнаёт, обязателен ли комментарий
    assert_eq!(choices(&directory(), Some(&[46]), None), [strict(46, WAITS)]);
}

// ---------- изменилась ли переписка, пока писали ----------

const ME: &str = "Петрова Ольга";
const ASKER: &str = "Заявкина Анна";
const ROBOT: &str = "IntraService";

/// Запись «28.12.2026 10:05:00»; `text` пуст — смена статуса без слов.
fn event(at: &str, author: &str, status: &str, text: &str) -> Event {
    let at = NaiveDateTime::parse_from_str(at, "%d.%m.%Y %H:%M:%S").unwrap_or_else(|e| panic!("«{at}»: {e}"));
    Event {
        date: Some(FixedOffset::east_opt(3 * 3600).unwrap().from_local_datetime(&at).unwrap()),
        author: author.into(),
        status: status.into(),
        comment: (!text.is_empty()).then(|| text.into()),
        is_public: Some(true),
        ..Event::default()
    }
}

fn internal(e: Event) -> Event {
    Event { is_public: Some(false), ..e }
}

/// Переписка на экране, свежие сверху: вопрос, взяли в работу, сама заявка.
fn talk() -> Vec<Event> {
    vec![
        event("28.12.2026 10:05:00", ASKER, "В процессе", "Не печатает весь этаж"),
        event("28.12.2026 09:50:00", ME, "В процессе", ""),
        event("28.12.2026 09:40:00", ASKER, "Открыта", "Спасибо"),
    ]
}

/// `talk()` и новые записи над ней.
fn after(new: &[Event]) -> Vec<Event> {
    [new.to_vec(), talk()].concat()
}

/// `talk()`, где запись `i` стала другой.
fn edited(i: usize, edit: impl Fn(&mut Event)) -> Vec<Event> {
    let mut events = talk();
    edit(&mut events[i]);
    events
}

#[test]
fn whatever_came_while_writing_is_news() {
    let at = "28.12.2026 10:20:00";
    let said = |author| event(at, author, "В процессе", "Уже заработало");
    let moved = |author| event("28.12.2026 10:21:00", author, "Выполнена", "");
    let rows = vec![
        ("ничего не пришло", talk(), talk(), News::Nothing),
        ("переписки ещё нет", vec![], vec![], News::Nothing),
        ("ответил заявитель", talk(), after(&[said(ASKER)]), News::Records(vec![0])),
        // «новое — всё равно новое»: ни своё, ни записи робота не угадываем
        ("свой комментарий, из браузера", talk(), after(&[said(ME)]), News::Records(vec![0])),
        ("запись робота со словами", talk(), after(&[said(ROBOT)]), News::Records(vec![0])),
        ("внутренний комментарий коллеги", talk(), after(&[internal(said("Сидоров Пётр"))]), News::Records(vec![0])),
        ("комментарий вместе со сменой статуса", talk(), after(&[event(at, ASKER, "Открыта", "Снова")]), News::Records(vec![0])),
        ("сменили только статус", talk(), after(&[moved("Сидоров Пётр")]), News::StatusOnly(vec![0])),
        ("статус сменил сам", talk(), after(&[moved(ME)]), News::StatusOnly(vec![0])),
        ("статус сменил робот", talk(), after(&[moved(ROBOT)]), News::StatusOnly(vec![0])),
        ("запись из одних пробелов — без слов", talk(), after(&[event(at, ME, "Выполнена", " \n ")]), News::StatusOnly(vec![0])),
        (
            "статус сменили дважды в одну секунду",
            talk(),
            after(&[moved(ME), Event { status: "Закрыта".into(), ..moved(ME) }]),
            News::StatusOnly(vec![0, 1]),
        ),
        ("и статус, и слова — важнее слова", talk(), after(&[moved(ME), said(ASKER)]), News::Records(vec![1])),
        ("слова, потом статус", talk(), after(&[said(ASKER), event("28.12.2026 10:19:00", ME, "Открыта", "")]), News::Records(vec![0])),
        // место — в свежей переписке, а не «сколько сверху»
        (
            "новые не подряд",
            talk(),
            vec![
                said(ASKER),
                talk()[0].clone(),
                event("28.12.2026 10:00:00", ME, "В процессе", "Смотрю"),
                talk()[1].clone(),
                talk()[2].clone(),
            ],
            News::Records(vec![0, 2]),
        ),
        ("переписки не было, а теперь есть", vec![], talk(), News::Records(vec![0, 2])),
        // запись — это время, автор, статус, вид и слова: другое одно из них — запись другая
        ("те же слова, но сегодня", talk(), after(&[event(at, ASKER, "Открыта", "Спасибо")]), News::Records(vec![0])),
        (
            "те же слова в ту же секунду, но другой человек",
            talk(),
            after(&[event("28.12.2026 10:05:00", "Сидоров Пётр", "В процессе", "Не печатает весь этаж")]),
            News::Records(vec![0]),
        ),
        (
            "слова в ту же секунду, что и показанная смена статуса",
            talk(),
            vec![talk()[0].clone(), event("28.12.2026 09:50:00", ME, "В процессе", "Беру"), talk()[1].clone(), talk()[2].clone()],
            News::Records(vec![1]),
        ),
        (
            "второй статус в ту же секунду, что и первый",
            talk(),
            vec![talk()[0].clone(), event("28.12.2026 09:50:00", ME, "Отложена", ""), talk()[1].clone(), talk()[2].clone()],
            News::StatusOnly(vec![1]),
        ),
        // записи те же, только пришли иначе — не повод не отправлять
        ("те же записи в другом порядке", talk(), vec![talk()[1].clone(), talk()[0].clone(), talk()[2].clone()], News::Nothing),
        ("одна запись дважды", talk(), after(&[talk()[0].clone()]), News::Nothing),
    ];
    check(rows.into_iter().map(|(what, shown, fresh, want)| (what.to_string(), news(&shown, &fresh), want)));
}

#[test]
fn a_record_gone_or_edited_is_a_changed_conversation_unless_something_new_came() {
    let said = || event("28.12.2026 10:20:00", ASKER, "В процессе", "Уже заработало");
    let moved = || event("28.12.2026 10:21:00", ME, "Выполнена", "");
    let rows = vec![
        ("убрали последнюю", talk(), talk()[1..].to_vec(), News::Edited),
        ("убрали первую", talk(), talk()[..2].to_vec(), News::Edited),
        ("убрали смену статуса", talk(), vec![talk()[0].clone(), talk()[2].clone()], News::Edited),
        ("убрали всё", talk(), vec![], News::Edited),
        // поправленная — та же запись (время и автор прежние), а не новая
        ("поправили слова", talk(), edited(0, |e| e.comment = Some("Не печатает только третий этаж".into())), News::Edited),
        ("сделали внутренней", talk(), edited(0, |e| e.is_public = Some(false)), News::Edited),
        ("слова убрали, запись осталась", talk(), edited(0, |e| e.comment = None), News::Edited),
        // пришло и новое — оно важнее
        ("убрали одну, пришла другая", talk(), [vec![said()], talk()[..2].to_vec()].concat(), News::Records(vec![0])),
        ("убрали одну, сменился статус", talk(), [vec![moved()], talk()[1..].to_vec()].concat(), News::StatusOnly(vec![0])),
        (
            "поправили одну, пришла другая",
            talk(),
            [vec![said()], edited(0, |e| e.comment = Some("Печатает".into()))].concat(),
            News::Records(vec![0]),
        ),
    ];
    check(rows.into_iter().map(|(what, shown, fresh, want)| (what.to_string(), news(&shown, &fresh), want)));
}

#[test]
fn each_kind_of_news_has_its_own_words() {
    let (records, status, edited) = (News::Records(vec![0]).words(), News::StatusOnly(vec![0]).words(), News::Edited.words());
    let rows = [
        ("новостей нет — сказать нечего", News::Nothing.words().is_empty()),
        ("новые записи", records.contains("пока вы писали, в заявке появились новые записи")),
        ("сменился только статус — про статус, а не про записи", status.contains("статус") && !status.contains("новые записи")),
        ("убрали или поправили — не «новые записи»", edited.contains("переписка изменилась") && !edited.contains("новые записи")),
        ("сколько новых, словам неважно", News::Records(vec![0, 2]).words() == records && News::StatusOnly(vec![1]).words() == status),
    ];
    check(rows.map(|(what, ok)| (format!("{what}: {records:?} / {status:?} / {edited:?}"), ok, true)));
}

// ---------- дошёл ли ----------

#[test]
fn a_comment_has_arrived_when_a_new_own_record_says_the_same() {
    const SENT: &str = "Здравствуйте.\n\nСлужба печати перезапущена, проверьте.";
    let at = "28.12.2026 10:30:00";
    let mine = |text: &str| event(at, ME, "В процессе", text);
    let yesterday = || event("27.12.2026 16:00:00", ME, "В процессе", SENT);
    let old = || [vec![yesterday()], talk()].concat();
    // как его отдаст сервер: разметкой, которую разбирает клиент
    let html = "<p>Здравствуйте.</p><p>Служба&nbsp;печати перезапущена,<br>проверьте.</p>";
    let from_html = || mine(&html_to_text(html).expect("в разметке есть слова"));
    // (случай, до отправки, после, имя пользователя, что отправляли, внутренний ли, дошёл ли)
    let rows = vec![
        ("дошёл", talk(), after(&[mine(SENT)]), ME, SENT, false, true),
        ("не дошёл", talk(), talk(), ME, SENT, false, false),
        ("переписка пуста", vec![], vec![], ME, SENT, false, false),
        ("первая запись заявки", vec![], vec![mine(SENT)], ME, SENT, false, true),
        ("дошёл вместе со статусом", talk(), after(&[event(at, ME, "Выполнена", SENT)]), ME, SENT, false, true),
        (
            "после него уже ответили",
            talk(),
            after(&[event("28.12.2026 10:31:00", ASKER, "Открыта", "Да"), mine(SENT)]),
            ME,
            SENT,
            false,
            true,
        ),
        // слова — без оглядки на пробелы и переводы строк
        ("переводы строк свои", talk(), after(&[mine("Здравствуйте.\r\nСлужба печати  перезапущена, проверьте. ")]), ME, SENT, false, true),
        ("пришёл разметкой", talk(), after(&[from_html()]), ME, SENT, false, true),
        ("отправляли с лишними пробелами", talk(), after(&[mine("Готово, проверьте")]), ME, " Готово,\r\n\tпроверьте\n", false, true),
        ("слова другие", talk(), after(&[mine("Здравствуйте. Служба печати перезапущена.")]), ME, SENT, false, false),
        ("те же слова внутри других", talk(), after(&[mine(&format!("{SENT} Спасибо."))]), ME, SENT, false, false),
        ("слитно — не те же слова", talk(), after(&[mine("Непечатает")]), ME, "Не печатает", false, false),
        // чей
        ("написал другой", talk(), after(&[event(at, "Сидоров Пётр", "В процессе", SENT)]), ME, SENT, false, false),
        ("имя в другом регистре и с пробелами", talk(), after(&[mine(SENT)]), " ПЕТРОВА  ольга ", SENT, false, true),
        ("имени не знаем — чей угодно", talk(), after(&[event(at, "Сидоров Пётр", "В процессе", SENT)]), "", SENT, false, true),
        ("имя из пробелов — не знаем", talk(), after(&[mine(SENT)]), "  ", SENT, false, true),
        // кому
        ("внутренний дошёл", talk(), after(&[internal(mine(SENT))]), ME, SENT, true, true),
        ("отправляли заявителю, а там внутренний", talk(), after(&[internal(mine(SENT))]), ME, SENT, false, false),
        ("отправляли сотрудникам, а там для заявителя", talk(), after(&[mine(SENT)]), ME, SENT, true, false),
        ("вид не прислан — для заявителя", talk(), after(&[Event { is_public: None, ..mine(SENT) }]), ME, SENT, false, true),
        // те же слова уже были
        ("те же слова вчера — не этот", old(), old(), ME, SENT, false, false),
        (
            "те же слова вчера, а новое — чужое",
            old(),
            [vec![event(at, ASKER, "Открыта", "Спасибо")], old()].concat(),
            ME,
            SENT,
            false,
            false,
        ),
        ("те же слова вчера — и снова сегодня", old(), [vec![mine(SENT)], old()].concat(), ME, SENT, false, true),
        (
            "вчера внутренним, сегодня заявителю",
            [vec![internal(yesterday())], talk()].concat(),
            [vec![mine(SENT), internal(yesterday())], talk()].concat(),
            ME,
            SENT,
            false,
            true,
        ),
        // отправляли один статус: искать нечего, запись без слов — не комментарий
        ("слов не было", talk(), after(&[event(at, ME, "Выполнена", "")]), ME, "", false, false),
    ];
    check(
        rows.into_iter().map(|(what, before, after, me, words, internal, want)| {
            (what.to_string(), arrived(&before, &after, me, words, internal), want)
        }),
    );
}

// ---------- куда встанет карточка и что предложить ----------

/// Закрытые, как в настройках по умолчанию.
fn closed() -> ClosedNames {
    ClosedNames::new(&["Выполнена", "Ожидание ответа с автозакрытием", "Закрыта", "Отменена"].map(String::from))
}

#[test]
fn the_card_goes_where_its_new_status_belongs() {
    use Column::{Done, InProgress, Waiting};
    let none = ClosedNames::default;
    let rows = [
        ("Выполнена", closed(), Some(Done)),
        ("Отменена", closed(), Some(Done)),
        ("ЗАКРЫТА", closed(), Some(Done)),
        // «Выполнена» закрыта и без списка, остальные — только по нему
        ("Выполнена", none(), Some(Done)),
        ("выполнена", none(), Some(Done)),
        ("Отменена", none(), None),
        (WAITS, closed(), Some(Waiting)),
        ("ОЖИДАНИЕ ответа пользователя", closed(), Some(Waiting)),
        ("Ожидание ответа", closed(), Some(Waiting)),
        ("Ожидание ответа поставщика", none(), Some(Waiting)),
        // закрытый важнее ждущего
        ("Ожидание ответа с автозакрытием", closed(), Some(Done)),
        ("Ожидание ответа с автозакрытием", none(), Some(Waiting)),
        ("В процессе", closed(), Some(InProgress)),
        ("в ПРОЦЕССЕ", none(), Some(InProgress)),
        // остальные — где была
        ("Открыта", closed(), None),
        ("Ожидание закупки", closed(), None),
        ("Получено: ожидание ответа", closed(), None),
        ("В процессе согласования", closed(), None),
        ("Не выполнена", closed(), None),
        ("Выполнена частично", closed(), None),
        ("", closed(), None),
    ];
    check(rows.map(|(status, closed, want)| (format!("«{status}», закрытых: {}", closed.len()), column_after(status, &closed), want)));
}

#[test]
fn a_hand_move_offers_the_status_of_its_column() {
    use Column::{Done, InProgress, Inbox, Waiting};
    let all = || choices(&directory(), None, None);
    let without = |id: i32| -> Vec<Status> { all().into_iter().filter(|s| s.id != id).collect() };
    let named = |name: &str| Err(name.to_string());
    // (случай, колонка, статус из настроек, что доступно, номер предложенного)
    let rows = vec![
        // настройки молчат — по колонке
        ("ждёт ответа", Waiting, None, all(), Ok(Some(46))),
        ("готово", Done, None, all(), Ok(Some(29))),
        ("входящие", Inbox, None, all(), Ok(None)),
        ("в работе: «В процессе» есть, но не предлагаем", InProgress, None, all(), Ok(None)),
        ("ждёт ответа, а статуса нет — молчим", Waiting, None, without(46), Ok(None)),
        ("готово, а статуса нет — молчим", Done, None, without(29), Ok(None)),
        ("выбирать не из чего", Done, None, vec![], Ok(None)),
        ("похожий — не тот", Waiting, None, vec![status(47, "Ожидание ответа с автозакрытием"), status(48, "Ожидание ответа")], Ok(None)),
        ("регистр на сервере другой", Done, None, vec![status(2, "ВЫПОЛНЕНА")], Ok(Some(2))),
        // настройки главнее — в любой колонке
        ("настройки: другой статус", Done, Some((28, "Закрыта")), all(), Ok(Some(28))),
        ("настройки: ждёт ответа", Waiting, Some((30, "Отменена")), all(), Ok(Some(30))),
        ("настройки: входящие", Inbox, Some((31, "Открыта")), all(), Ok(Some(31))),
        ("настройки: в работе", InProgress, Some((27, "В процессе")), all(), Ok(Some(27))),
        // статус другого сервера — сказать, а не подставить свой по колонке
        ("номер есть, название другое", Done, Some((29, "Решена")), all(), named("Решена")),
        ("название есть, номер другой", Done, Some((129, "Выполнена")), all(), named("Выполнена")),
        ("номер и название — от разных статусов", Done, Some((28, "Выполнена")), all(), named("Выполнена")),
        ("ни номера, ни названия", Waiting, Some((901, "Ждём клиента")), all(), named("Ждём клиента")),
        ("ни номера, ни названия — и в работе", InProgress, Some((902, "Work")), all(), named("Work")),
        // у C# название сверяется буква в букву: переименовали — статус уже другой
        ("название в другом регистре", Done, Some((29, "ВЫПОЛНЕНА")), all(), named("ВЫПОЛНЕНА")),
        ("права не дают", Done, Some((29, "Выполнена")), without(29), named("Выполнена")),
        ("выбирать не из чего, а настройки есть", Waiting, Some((46, WAITS)), vec![], named(WAITS)),
    ];
    check(rows.into_iter().map(|(what, column, on_move, choices, want)| {
        (what.to_string(), offered(column, on_move, &choices).map(|s| s.map(|s| s.id)), want)
    }));
    // предложенный — целиком: по нему форма узнаёт, обязателен ли комментарий
    assert_eq!(offered(Waiting, None, &all()), Ok(Some(strict(46, WAITS))));
    assert_eq!(offered(Done, Some((46, WAITS)), &all()), Ok(Some(strict(46, WAITS))));
}

// ---------- что сказать заявителю ----------

#[test]
fn the_hint_is_what_the_answer_page_says_to_tell() {
    let rows: [(&str, &str, &[&str]); 7] = [
        (
            "один раздел",
            "# 70114 — Не печатает\n\nСуть.\n\n## Что сделать\n1. Перезапустить.\n\n\
             ## Что сказать заявителю\n> Служба **печати** перезапущена.\n\n## Ход\nЗаявитель\n",
            &["Служба печати перезапущена."],
        ),
        ("несколько строк", "## Что сказать заявителю\nЗдравствуйте.\n\nПроверьте печать.\n", &["Здравствуйте.", "Проверьте печать."]),
        (
            "два раздела — по порядку, без заголовков",
            "## Что сказать заявителю\nПечать работает.\n\n## Что сделать\nЖдать.\n\n\
             ## Что сказать, если снова не печатает\nПозвоните нам.\n",
            &["Печать работает.", "Позвоните нам."],
        ),
        ("первый из двух пуст", "## Что сказать заявителю\n\n## Что сказать коллегам\nСервер цел.\n", &["Сервер цел."]),
        ("раздел пуст", "## Что сделать\nЖдать.\n\n## Что сказать заявителю\n", &[]),
        (
            "раздела нет: слова — в тексте и посреди заголовка",
            "# 70114\n\nЧто сказать — решим.\n\n## Кому и Что сказать\nВсем.\n\n## Что сказал заявитель\nСпасибо.\n",
            &[],
        ),
        ("страница пуста", "", &[]),
    ];
    check(rows.map(|(what, text, want)| {
        let hint = hint(&page("answers/70114.md", text));
        let lines: Vec<String> = hint.lines().filter(|l| !l.trim().is_empty()).map(String::from).collect();
        // по краям — ни пустых строк, ни пробелов
        (what.to_string(), (lines, hint.trim().len() == hint.len()), (want.iter().map(|l| l.to_string()).collect(), true))
    }));
}

// ---------- «Напомнить» (1.17.0, решение 10, проверки 23–25) ----------

fn names(rows: &[(&str, Option<&str>)]) {
    check(rows.iter().map(|&(full, want)| (format!("«{full}»"), first_name(full), want.map(String::from))));
}

#[test]
fn a_person_is_called_by_the_name_from_surname_name_patronymic() {
    names(&[
        // мужские отчества: «вич», «ьич»
        ("Заявкин Пётр Петрович", Some("Пётр")),
        ("Заявкин Олег Сергеевич", Some("Олег")),
        ("Заявкин Пётр Ильич", Some("Пётр")),
        ("Заявкин Лука Лукич", Some("Лука")),
        ("Заявкин Семён Кузьмич", Some("Семён")),
        // женские: «вна», «чна», «шна»
        ("Заявкина Анна Петровна", Some("Анна")),
        ("Заявкина Вера Сергеевна", Some("Вера")),
        ("Заявкина Мария Ильинична", Some("Мария")),
        ("Заявкина Мария Саввишна", Some("Мария")),
        // «оглы» и «кызы» — через черту и отдельным словом
        ("Мамедов Али Гасан оглы", Some("Али")),
        ("Мамедов Али Гасан-оглы", Some("Али")),
        ("Мамедова Лейла Гасан-кызы", Some("Лейла")),
        // лишние пробелы — не лишние слова
        ("  Заявкина \u{a0} Анна\tПетровна ", Some("Анна")),
        ("Петрова-Водкина Анна-Мария Петровна", Some("Анна-Мария")),
        // как написано, так и зовём
        ("заявкина анна петровна", Some("анна")),
    ]);
}

#[test]
fn anything_but_surname_name_patronymic_gives_no_name() {
    names(&[
        // проверка сама: три слова с отчеством имя дают
        ("Заявкина Анна Петровна", Some("Анна")),
        ("", None),
        ("   ", None),
        ("Заявкина", None),
        ("Заявкина Анна", None),
        ("Заявкина А.П.", None),
        ("Заявкина А. П.", None),
        ("Анна Петровна", None),
        // четыре слова
        ("Заявкина Анна Петровна (склад)", None),
        ("Отдел продаж второго склада", None),
        // три слова без отчества
        ("ООО Ромашка Сервис", None),
        ("Служба технической поддержки", None),
        ("Иванов Иван Иванов", None),
        // латиница
        ("Zayavkina Anna Petrovna", None),
    ]);
}

#[test]
fn the_reminder_is_a_short_polite_phrase() {
    const PLEASE: &str = "пожалуйста, есть ли новости по заявке?";
    let rows = [
        (Some("Анна"), false, format!("Добрый день, Анна! Подскажите, {PLEASE}")),
        (None, false, format!("Добрый день! Подскажите, {PLEASE}")),
        // сегодня уже писали — без приветствия
        (Some("Анна"), true, format!("Анна, подскажите, {PLEASE}")),
        (None, true, format!("Подскажите, {PLEASE}")),
    ];
    check(rows.map(|(name, today, want)| (format!("имя {name:?}, сегодня писали: {today}"), reminder(name, today), want)));
}
