//! Форма «Ответить…» (1.14.0, карточка Р3; docs/HISTORY.md «1.14.0», проверки 12–20): одно нажатие одной кнопки — не больше одного
//! `PUT`, ровно с тем, что сказала кнопка, только в эту заявку и только после свежего взгляда на неё. Поэтому в каждом сценарии
//! главное — сколько записей дошло до сервера, куда и с каким телом (`Env::puts`): и когда всё хорошо, и когда нажали дважды, закрыли
//! форму, выбрали другую карточку, поменяли настройки, удалили карточку или закрыли программу посреди отправки.
//!
//! Нажатия — теми же обратными вызовами окна, что зовёт разметка (`open-reply`, `reply-send`…): они не верят и самой разметке. Клавиши —
//! настоящими событиями окна. Как форма выглядит и что нажимают мышью — `reply_look.rs`; правила — `reply.rs`; сам запрос — `write.rs`.
//! Сервер и доска — `common/reply_kit.rs`. Оракул: `MainViewModel.Write.cs` (`SendCommentAsync`), `CommentCheck.cs`.

mod common;
#[path = "common/reply_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::{Jobs, conversation_text, posted, set_clipboard, wait_posted};
use kit::*;
use look::key as press;
use serde_json::{Value, json};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};
use std::path::Path;
use std::time::{Duration, Instant};
use ticketboard::board::Status;

/// Слова ответа — так, чтобы их нельзя было спутать ни с чем: в журнал они попасть не должны.
const WORDS: &str = "Лоток отрегулирован, проверьте печать накладной";

const NEW_RECORDS: &str = "Не отправлено: пока вы писали, в заявке появились новые записи.";
const NEW_STATUS: &str = "Не отправлено: пока вы писали, у заявки сменился статус.";
const EDITED: &str = "Не отправлено: пока вы писали, переписка изменилась.";
const CHECKING: &str = "проверяю заявку…";
const SENDING: &str = "отправляю…";
const FOUND: &str = "ответа сервера не было, но ответ в переписке есть";
const NOT_SEEN: &str = "В переписке его пока не видно — посмотрите в Интрасервисе, прежде чем отправлять снова";

fn path(n: i32) -> String {
    format!("/api/task/{n}")
}

/// Тело записи: только слова заявителю.
fn words(text: &str, changed: &str) -> Value {
    json!({"Comment": text, "IsPrivateComment": false, "Changed": changed})
}

fn changed(e: &Env, n: i32) -> String {
    e.world.ticket(n).changed
}

/// Форма открыта, в ней эти слова.
#[track_caller]
fn written(e: &Env, n: i32, text: &str) {
    e.open(n);
    e.write(text);
}

/// Отправка пошла и держится на сверке: заявку читают, запись ещё не ушла.
#[track_caller]
fn checking(e: &Env) {
    let looks = e.looks();
    e.world.hold("GET");
    e.send();
    e.wait("заявку перечитывают перед отправкой", || e.looks() > looks);
}

/// Отправка пошла и держится на самой записи.
#[track_caller]
fn sending(e: &Env) {
    let before = e.arrived();
    e.world.hold("PUT");
    e.send();
    e.on_its_way(before + 1);
}

fn close_dialog(e: &Env) {
    if e.w().get_dialog_open() {
        e.w().invoke_dialog_close();
    }
}

/// Удалить выбранную карточку с доски: вопрос и «Удалить».
#[track_caller]
fn delete_card(e: &Env, n: i32) {
    e.w().invoke_delete_card();
    assert!(e.w().get_dialog_open(), "проверка сама: удаление спрашивает");
    e.w().invoke_dialog_accept();
    assert_eq!(e.column(n), -1, "проверка сама: карточки #{n} на доске нет");
}

// =====================================================================================================================
// 12. Где отвечать нельзя
// =====================================================================================================================

/// Отвечать нельзя: кнопки нет, клавиша не слышна, и ни один вызов окна ничего не спрашивает и не посылает — даже если форма как-то
/// оказалась на экране.
fn locked(e: &Env, what: &str) -> Vec<String> {
    let w = e.w();
    let (looks, mut wrong) = (e.looks(), Vec::new());
    if w.get_can_reply() {
        wrong.push(format!("{what}: кнопка «Ответить…» есть"));
    }
    press(w.window(), "r", false);
    if e.is_open() {
        wrong.push(format!("{what}: клавиша R открыла форму"));
    }
    w.set_reply_open(false);
    w.invoke_open_reply();
    if e.is_open() {
        wrong.push(format!("{what}: форма открылась"));
    }
    w.set_reply_open(true);
    e.write(WORDS);
    w.invoke_reply_status(0);
    w.invoke_reply_internal(false);
    w.invoke_reply_retry();
    w.invoke_reply_send();
    w.invoke_reply_send();
    e.puts(0, what);
    if e.looks() != looks {
        wrong.push(format!("{what}: заявку спросили, хотя отвечать нельзя"));
    }
    w.invoke_reply_close();
    w.set_reply_open(false);
    wrong
}

fn no_way_in_where_answers_are_not_allowed(jobs: &Jobs) {
    type Change = fn(&mut ticketboard::settings::Settings);
    let cases: [(&str, Change); 5] = [
        ("выключено", |s| allow(s, false)),
        ("поля в настройках нет", |s| drop(s.kept.remove("AllowIntraserviceWrite"))),
        ("разрешена только смена статуса при переносе", |s| {
            allow(s, false);
            s.kept.insert("AllowStatusWrite".into(), true.into());
        }),
        ("Интрасервис выключен", |s| s.use_intraservice = false),
        ("адреса Интрасервиса нет", |s| s.base_url.clear()),
    ];
    let mut wrong = Vec::new();
    for (what, change) in cases {
        let e = boot("locked", jobs, json!({}));
        e.select(A);
        assert!(e.w().get_can_reply(), "{what}: пока разрешено, «Ответить…» есть");
        apply(&e, change);
        e.select(A);
        wrong.extend(locked(&e, what));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn no_way_in_without_a_number_a_card_a_client_or_a_board_of_our_own(jobs: &Jobs) {
    let e = boot("nowhere", jobs, json!({}));
    let mut wrong = Vec::new();
    for (what, select) in [("у карточки нет номера", key(PLAIN)), ("карточка не выбрана", String::new())]
    {
        e.select(A);
        assert!(e.w().get_can_reply(), "{what}: у карточки с номером «Ответить…» есть");
        e.w().invoke_select(select.into());
        wrong.extend(locked(&e, what));
    }
    e.select(A);
    e.app.use_client(None);
    wrong.extend(locked(&e, "пароля нет"));
    let e = boot_as("foreign", jobs, json!({}), false);
    e.select(A);
    wrong.extend(locked(&e, "доска только для чтения"));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn the_switch_works_at_once(jobs: &Jobs) {
    let e = boot("switch", jobs, json!({"AllowIntraserviceWrite": false}));
    e.select(A);
    assert!(!e.w().get_can_reply(), "выключено — кнопки нет");
    apply(&e, |s| allow(s, true));
    assert!(e.w().get_can_reply(), "включили в «Настройках» — кнопка у выбранной карточки сразу, без щелчка по ней");
    e.open(A);
}

// =====================================================================================================================
// 13. Открыть
// =====================================================================================================================

fn the_form_opens_at_once_with_what_is_known(jobs: &Jobs) {
    let e = boot("open", jobs, json!({}));
    e.select(A);
    e.read_panel();
    e.world.hold("GET");
    e.press_reply(A);
    let r = e.r();
    assert_eq!((r.heading.as_str(), r.title.as_str()), ("Ответ в заявку #702180", "Принтер"), "номер и название — сразу, с карточки");
    let known = [("Не печатает 702180".to_string(), false), ("Посмотрю завтра".to_string(), false)];
    assert_eq!(e.records(), known, "переписка, что уже в панели, — сразу");
    e.write(WORDS);
    assert!(e.r().loading && !e.r().enabled, "заявка читается: писать можно, отправить — ещё нет{}", e.dump());
    e.press_send();
    e.press_send();
    e.world.release();
    e.loaded();
    let r = e.r();
    assert_eq!((r.title.as_str(), r.status.as_str()), ("Принтер на складе", "В работе"), "название с сервера, одной строкой, и статус");
    assert_eq!(e.w().get_reply_text(), WORDS, "набранное, пока читалось, цело");
    assert_eq!(e.statuses(), [WAITS_NAME, "Выполнена", "Открыта", "Отменена"], "частые — первыми, нынешнего нет");
    assert_eq!(
        (r.chosen, r.internal, r.required, r.failed, r.busy),
        (-1, false, false, false, false),
        "статус не меняется, видит заявитель"
    );
    assert_eq!((r.button.as_str(), r.enabled), ("Отправить заявителю", true));
    assert_eq!(r.close_text, "Закрыть");
    assert_eq!(e.records(), known, "новых записей нет — ни одна не отмечена");
    e.puts(0, "нажатия, пока заявка читалась, не запомнены");
}

fn the_last_four_records_with_words(jobs: &Jobs) {
    let e = boot("records", jobs, json!({}));
    e.world.edit(A, |t| {
        t.life = vec![
            event(16, COLLEAGUE, "", true, WORK),
            event(15, REQUESTER, "Шестая", true, WORK),
            event(14, COLLEAGUE, "Пятая", false, WORK),
            event(13, REQUESTER, "Четвёртая", true, WORK),
            event(12, ME, "", true, WORK),
            event(11, ME, "Третья", true, WORK),
            event(10, REQUESTER, "Вторая", true, WORK),
            event(9, REQUESTER, "Первая", true, OPENED),
        ];
    });
    e.open(A);
    let shown: Vec<(String, String, String, bool, bool)> = (e.w().get_reply_records().iter())
        .map(|r| (r.data.when.into(), r.data.author.into(), r.data.text.into(), r.data.internal, r.fresh))
        .collect();
    let row =
        |day: u32, who: &str, text: &str, internal: bool| (format!("{day}.12 10:05"), who.to_string(), text.to_string(), internal, false);
    let want = [
        row(15, REQUESTER, "Шестая", false),
        row(14, COLLEAGUE, "Пятая", true),
        row(13, REQUESTER, "Четвёртая", false),
        row(11, ME, "Третья", false),
    ];
    assert_eq!(shown, want, "последние четыре записи со словами, свежие первыми: когда, кто, внутренняя ли, слова");
}

fn a_late_reading_does_not_fill_another_form(jobs: &Jobs) {
    let e = boot("late-reading", jobs, json!({}));
    for held in ["/api/task/702180", "/api/tasklifetime?taskid=702180"] {
        e.world.hold(held);
    }
    e.press_reply(A);
    e.write(WORDS);
    e.w().invoke_reply_close();
    e.open(B);
    let since = posted();
    e.world.release();
    wait_posted("ответ о первой заявке", since, 1, Duration::from_secs(6));
    e.turn();
    let r = e.r();
    assert_eq!((r.heading.as_str(), r.title.as_str()), ("Ответ в заявку #702181", "Сканер в архиве"), "форма — о второй заявке");
    assert_eq!(e.records()[0].0, "Не печатает 702181", "и переписка её");
    assert_eq!(e.w().get_reply_text(), "", "слова первой заявки во вторую не попали");
}

fn the_agents_hint_is_shown_and_never_inserted(jobs: &Jobs) {
    let e = boot("hint", jobs, json!({}));
    let answers = e.base.join("answers");
    std::fs::create_dir_all(&answers).unwrap();
    std::fs::write(answers.join("702180.md"), "# Принтер\n\nСуть.\n\n## Что сказать заявителю\nПроверьте лоток.\n\n## Ход\nМы\n").unwrap();
    e.open(A);
    e.wait("подсказка агента", || e.r().hint == "Проверьте лоток.");
    assert_eq!((e.w().get_reply_text().as_str(), e.r().enabled), ("", false), "подсказка сама в ответ не вставляется");
    e.w().invoke_reply_close();
    e.open(B);
    assert_eq!(e.r().hint, "", "у заявки без разбора подсказки нет");
}

fn what_is_not_read_is_told_and_retried(jobs: &Jobs) {
    for broken in ["/api/task/702180", "/api/taskstatus", "/api/tasklifetime"] {
        let e = boot("unread", jobs, json!({}));
        e.world.break_down(broken, 500);
        e.press_reply(A);
        e.write(WORDS);
        e.wait(&format!("{broken}: сказано, что не прочиталось"), || e.r().failed);
        assert!(e.note().contains("ошибка сервера") && e.r().note_problem, "{broken}: названа причина{}", e.dump());
        assert!(!e.r().enabled, "{broken}: не прочитано — не отправить");
        e.press_send();
        e.puts(0, "заявка не прочитана");
        e.world.mend();
        e.w().invoke_reply_retry();
        e.loaded();
        assert_eq!((e.w().get_reply_text().as_str(), e.note().as_str()), (WORDS, ""), "«Повторить»: прочитано, набранное цело");
        e.send();
        e.sent();
        e.puts(1, broken);
    }
}

fn statuses_come_from_the_rights_of_the_ticket(jobs: &Jobs) {
    let e = boot("rights", jobs, json!({}));
    let cases: [(Option<Vec<i32>>, &[&str]); 3] = [
        (Some(vec![CANCELLED, DONE, WORK]), &["Выполнена", "Отменена"]),
        (None, &[WAITS_NAME, "Выполнена", "Открыта", "Отменена"]),
        (Some(vec![]), &[]),
    ];
    for (rights, want) in cases {
        e.world.edit(A, |t| t.rights = rights.clone());
        e.open(A);
        assert_eq!(e.statuses(), want, "права {rights:?}");
        e.w().invoke_reply_close();
    }
    e.puts(0, "смотрели статусы");
}

fn a_status_that_needs_words_waits_for_them(jobs: &Jobs) {
    let e = boot("required", jobs, json!({}));
    e.open(A);
    assert!(!e.r().enabled, "пусто — отправлять нечего");
    e.press_send();
    e.choose("Отменена");
    assert!(e.r().required && !e.r().enabled, "«Отменена» — только со словами{}", e.dump());
    e.press_send();
    e.write("Дубль");
    let r = e.r();
    assert_eq!((r.required, r.enabled, r.button.as_str()), (false, true, "Отправить заявителю и сменить статус на «Отменена»"));
    e.w().invoke_reply_status(-1);
    assert_eq!((e.r().chosen, e.r().button.as_str()), (-1, "Отправить заявителю"), "«не менять» — снова без статуса");
    e.w().invoke_reply_status(99);
    assert_eq!((e.chosen().as_str(), e.r().button.as_str()), ("", "Отправить заявителю"), "статуса с таким местом нет — ничего");
    e.write("");
    e.press_send();
    e.puts(0, "кнопка была недоступна");
    assert_eq!(e.looks(), 1, "и заявку зря не перечитывали");
}

// =====================================================================================================================
// 13. Отправить
// =====================================================================================================================

fn one_press_sends_one_request(jobs: &Jobs) {
    let e = boot("one", jobs, json!({}));
    e.open(A);
    e.write("  Здравствуйте!\nПроверьте, пожалуйста, печать. \n");
    assert_eq!((e.r().button.as_str(), e.r().enabled), ("Отправить заявителю", true));
    let (before, was) = (e.paths().len(), changed(&e, A));
    e.send();
    e.sent();
    let put = e.puts(1, "слова заявителю");
    assert_eq!(put, [(path(A), words("Здравствуйте!\nПроверьте, пожалуйста, печать.", &was))], "ровно то, что сказала кнопка");
    // после нажатия: карточка и переписка — до записи, и снова они — после
    let at = |paths: &[String]| paths.iter().position(|p| p.starts_with("PUT")).unwrap();
    let reads = |paths: &[String]| {
        paths.iter().any(|p| p.starts_with("/api/task/702180?")) && paths.iter().any(|p| p.starts_with("/api/tasklifetime?taskid=702180"))
    };
    let asked = e.paths().split_off(before);
    assert!(reads(&asked[..at(&asked)]), "до записи заявка перечитана: {asked:#?}");
    e.wait("после записи карточка и переписка перечитаны", || {
        let asked = e.paths().split_off(before);
        reads(&asked[at(&asked)..])
    });
    e.wait("в панели — переписка с моим ответом", || {
        conversation_text(e.w()).contains("Проверьте, пожалуйста, печать.")
    });
    assert_eq!((e.column(A), e.column(B)), (1, 1), "статус не меняли — карточка на месте");
    assert!(!e.w().get_reply_draft() && !e.w().get_dialog_open(), "черновика больше нет, вопросов тоже{}", e.dump());
    assert!(!e.journal().contains("отрегулирован"));
}

fn words_and_a_status_go_together(jobs: &Jobs) {
    let e = boot("both", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    assert_eq!(e.r().button, "Отправить заявителю и сменить статус на «Ожидание ответа пользователя»");
    let was = changed(&e, A);
    e.send();
    e.sent();
    let want = json!({"StatusId": WAITS, "Comment": WORDS, "IsPrivateComment": false, "Changed": was});
    assert_eq!(e.puts(1, "слова и статус — одним запросом"), [(path(A), want)]);
    e.wait("карточка встала в «Ждёт ответа», статус в панели новый", || {
        e.column(A) == 2 && e.w().get_panel().external_status == WAITS_NAME
    });
    assert!(!e.is_open() && !e.w().get_dialog_open(), "перенос — следствие ответа: ничего не предлагают{}", e.dump());
    e.app.save_now();
    assert_eq!(e.saved(A), (Status::Waiting, WAITS_NAME.to_string()), "и записано на диск");
}

fn a_status_alone_goes_without_a_comment(jobs: &Jobs) {
    let e = boot("status", jobs, json!({}));
    written(&e, A, " \n ");
    e.choose("Выполнена");
    assert_eq!((e.r().button.as_str(), e.r().enabled), ("Сменить статус на «Выполнена»", true));
    let was = changed(&e, A);
    e.send();
    e.sent();
    let want = json!({"StatusId": DONE, "Changed": was});
    assert_eq!(e.puts(1, "только статус"), [(path(A), want)], "пустой комментарий заявителю не уходит");
    e.wait("карточка встала в «Готово»", || e.column(A) == 3);
}

fn a_status_of_no_column_leaves_the_card(jobs: &Jobs) {
    let e = boot("open-again", jobs, json!({}));
    e.open(A);
    e.choose("Открыта");
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "«Открыта»")[0].1["StatusId"], json!(OPENED));
    e.wait("статус в панели новый", || e.w().get_panel().external_status == "Открыта");
    assert_eq!(e.column(A), 1, "у «Открыта» своей колонки нет — карточка где была");
}

fn an_internal_word_goes_to_the_staff(jobs: &Jobs) {
    let e = boot("internal", jobs, json!({}));
    written(&e, A, WORDS);
    e.w().invoke_reply_internal(true);
    assert_eq!((e.r().internal, e.r().button.as_str()), (true, "Отправить сотрудникам"));
    let was = changed(&e, A);
    e.send();
    e.sent();
    let want = json!({"Comment": WORDS, "IsPrivateComment": true, "Changed": was});
    assert_eq!(e.puts(1, "внутренний"), [(path(A), want)]);
}

fn the_second_answer_is_not_stopped_by_the_first(jobs: &Jobs) {
    let e = boot("second", jobs, json!({}));
    written(&e, A, WORDS);
    e.send();
    e.sent();
    e.open(A);
    assert_eq!((e.w().get_reply_text().as_str(), e.r().chosen, e.r().enabled), ("", -1, false), "форма снова пуста");
    let was = changed(&e, A);
    e.write("И ещё: бумагу заказал");
    e.send();
    e.sent();
    let put = e.puts(2, "два ответа — две записи: своя прежняя запись — не новость");
    assert_eq!(put[1], (path(A), words("И ещё: бумагу заказал", &was)));
}

/// Есть ли в папке файл заявки с этими словами.
fn in_base(dir: &Path, text: &str) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|f| {
        let p = f.path();
        if p.is_dir() { in_base(&p, text) } else { std::fs::read_to_string(&p).is_ok_and(|t| t.contains(text)) }
    })
}

fn the_base_hears_of_the_answer(jobs: &Jobs) {
    let e = boot("base", jobs, json!({"KnowledgeOpenTickets": true}));
    let ended = || !e.app.auto_sync_running() && !e.app.auto_export_running();
    assert!(e.app.auto_export_now(), "проверка сама: заход базы начат");
    e.wait("конец захода", ended);
    e.wait("последним писал заявитель: на карточке «ваш ход»", || e.card(A).mark == "ваш ход");
    written(&e, A, WORDS);
    e.send();
    e.sent();
    e.puts(1, "ответ");
    e.wait("ответили: «ваш ход» с карточки ушёл сразу", || e.card(A).mark.is_empty());
    // как после заметки: через пять секунд заход базы начинается сам
    pass_time(6_000);
    e.wait("ответ в файле заявки", || ended() && in_base(&e.base.join("tickets"), WORDS));
}

fn own_words_are_not_unread(jobs: &Jobs) {
    let e = boot("unread-own", jobs, json!({}));
    let sync = || {
        assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
        e.wait("конец автообновления", || !e.app.auto_sync_running());
    };
    sync();
    written(&e, A, WORDS);
    e.send();
    e.sent();
    e.select(B);
    sync();
    assert_eq!(e.card(A).unread, 0, "свой ответ — не новый комментарий");
    e.world.say(A, REQUESTER, "Спасибо");
    sync();
    assert_eq!(e.card(A).unread, 1, "а ответ заявителя — новый");
    e.puts(1, "ответ и два автообновления");
}

// =====================================================================================================================
// Сверка перед отправкой
// =====================================================================================================================

fn the_ticket_is_read_again_before_sending(jobs: &Jobs) {
    let e = boot("reread", jobs, json!({}));
    written(&e, A, WORDS);
    // поправили приоритет: записей в переписке нет, а `Changed` другой — с прежним сервер отказал бы
    e.world.edit(A, |t| t.changed = "2026-12-12T01:02:03.4".into());
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "ответ"), [(path(A), words(WORDS, "2026-12-12T01:02:03.4"))], "`Changed` — от карточки, прочитанной по нажатию");
}

fn new_words_stop_the_sending(jobs: &Jobs) {
    let e = boot("news", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose("Выполнена");
    e.world.say(A, REQUESTER, "Уже не надо");
    e.send();
    e.told(NEW_RECORDS);
    e.puts(0, "в заявке новое — сначала прочитать");
    assert_eq!((e.note().as_str(), e.r().note_problem), (NEW_RECORDS, true));
    let fresh: Vec<bool> = e.records().iter().map(|r| r.1).collect();
    assert_eq!((e.records()[0].0.as_str(), fresh), ("Уже не надо", vec![true, false, false]), "новая запись показана и отмечена");
    assert_eq!((e.w().get_reply_text().as_str(), e.chosen().as_str(), e.column(A)), (WORDS, "Выполнена", 1), "набранное цело");
    let was = changed(&e, A);
    e.send();
    e.sent();
    let want = json!({"StatusId": DONE, "Comment": WORDS, "IsPrivateComment": false, "Changed": was});
    assert_eq!(e.puts(1, "прочитал и нажал ещё раз"), [(path(A), want)]);
}

/// Новых записей больше четырёх — показаны все: иначе отвечают, не видя пятой. Под ними — четыре прежних, как обычно.
fn every_new_record_is_shown(jobs: &Jobs) {
    let e = boot("many-news", jobs, json!({}));
    e.world.edit(A, |t| t.life = (1..=6).rev().map(|day| event(day, REQUESTER, &format!("Прежняя {day}"), true, WORK)).collect());
    written(&e, A, WORDS);
    let old = |from: u32| (3..=from).rev().map(|day| (format!("Прежняя {day}"), false)).collect::<Vec<_>>();
    assert_eq!(e.records(), old(6), "новых нет — четыре последних");
    for i in 1..=6 {
        e.world.say(A, if i % 2 == 0 { COLLEAGUE } else { REQUESTER }, &format!("Новая {i}"));
    }
    e.send();
    e.told(NEW_RECORDS);
    e.puts(0, "шесть новых записей");
    let mut want: Vec<(String, bool)> = (1..=6).rev().map(|i| (format!("Новая {i}"), true)).collect();
    want.extend(old(6));
    assert_eq!(e.records(), want, "все шесть новых показаны и отмечены, под ними — четыре прежних");
    e.send();
    e.sent();
    e.puts(1, "прочитал все и отправил");
}

fn a_changed_status_stops_the_sending(jobs: &Jobs) {
    let e = boot("news-status", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose("Выполнена");
    e.world.turn(A, WAITS);
    e.send();
    e.told(NEW_STATUS);
    e.puts(0, "у заявки сменился статус");
    assert_eq!(e.r().status, WAITS_NAME, "нынешний статус — новый");
    assert_eq!(e.statuses(), ["Выполнена", "Открыта", "Отменена"], "и выбирать — из новых прав");
    // список стал другим: выбранный — тот же статус, а не то же место
    assert_eq!((e.chosen().as_str(), e.r().chosen), ("Выполнена", 0), "выбран тот же статус{}", e.dump());
    assert_eq!(e.r().button, "Отправить заявителю и сменить статус на «Выполнена»");
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "ещё раз")[0].1["StatusId"], json!(DONE));
}

/// Статус сменили, а записи о том в переписке нет — всё равно новость; и форма узнаёт, что показанное сменилось (`reads`: по нему кнопка
/// молчит после новостей, а список прокручивается к свежим).
fn a_status_changed_without_a_record_stops_the_sending(jobs: &Jobs) {
    let e = boot("silent-status", jobs, json!({}));
    e.open(A);
    e.write(WORDS);
    e.choose("Выполнена");
    let reads = e.r().reads;
    e.world.edit(A, |t| t.status = DONE);
    e.send();
    e.told("сменился статус");
    e.told("заявка уже в статусе «Выполнена»");
    e.puts(0, "статус сменили без записи");
    assert!(e.r().reads > reads, "показано новое: было {reads}, стало {}", e.r().reads);
    assert_eq!(e.chosen(), "", "и выбирать его больше незачем{}", e.dump());
    // прочитал и нажал ещё раз — слова уходят, статус уже стоит
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "слова после новости")[0].1.get("StatusId"), None);
}

fn a_status_no_longer_allowed_stops_the_sending(jobs: &Jobs) {
    let e = boot("taken", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose("Выполнена");
    e.world.edit(A, |t| t.rights = Some(vec![OPENED]));
    e.send();
    e.told("не отправлено");
    e.puts(0, "в этот статус больше нельзя");
    assert_eq!((e.statuses(), e.r().chosen), (vec!["Открыта".to_string()], -1), "показано, что можно теперь");
    assert_eq!(
        (e.w().get_reply_text().as_str(), e.r().button.as_str()),
        (WORDS, "Отправить заявителю"),
        "кнопка говорит, что будет теперь"
    );
    let was = changed(&e, A);
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "без статуса"), [(path(A), words(WORDS, &was))]);
}

fn a_removed_record_stops_the_sending(jobs: &Jobs) {
    let e = boot("removed", jobs, json!({}));
    written(&e, A, WORDS);
    e.world.edit(A, |t| drop(t.life.remove(0)));
    e.send();
    e.told(EDITED);
    e.puts(0, "запись убрали");
    assert_eq!(e.records(), [("Посмотрю завтра".to_string(), false)], "переписка — нынешняя");
    e.send();
    e.sent();
    e.puts(1, "ещё раз");
}

fn a_failed_check_stops_the_sending(jobs: &Jobs) {
    for broken in ["/api/task/702180", "/api/tasklifetime"] {
        let e = boot("check-failed", jobs, json!({}));
        written(&e, A, WORDS);
        e.world.break_down(broken, 500);
        e.send();
        e.told("ошибка сервера");
        e.puts(0, "заявку не удалось перечитать");
        assert!(e.said().to_lowercase().contains("не отправлено") && e.r().note_problem, "{broken}: сказано, что не ушло{}", e.dump());
        assert_eq!(e.w().get_reply_text(), WORDS, "{broken}: набранное цело");
        e.world.mend();
        if e.r().failed {
            e.w().invoke_reply_retry();
            e.loaded();
        }
        e.send();
        e.sent();
        e.puts(1, broken);
    }
}

fn what_is_in_the_form_at_that_moment_goes(jobs: &Jobs) {
    let e = boot("edited", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    assert_eq!((e.note().as_str(), e.r().busy), (CHECKING, false), "пока сверяется, править можно");
    e.write("Другие слова");
    e.w().invoke_reply_internal(true);
    e.choose("Выполнена");
    let was = changed(&e, A);
    e.world.release();
    e.sent();
    let want = json!({"StatusId": DONE, "Comment": "Другие слова", "IsPrivateComment": true, "Changed": was});
    assert_eq!(e.puts(1, "поправлено, пока сверялось"), [(path(A), want)], "уходит то, что в форме сейчас");
}

fn a_form_emptied_while_checking_is_not_sent(jobs: &Jobs) {
    for status in ["", "Отменена"] {
        let e = boot("emptied", jobs, json!({}));
        written(&e, A, WORDS);
        if !status.is_empty() {
            e.choose(status);
        }
        checking(&e);
        e.write(" ");
        e.world.release();
        e.wait("сказано, что не ушло", || e.is_open() && !e.note().is_empty() && e.note() != CHECKING && !e.r().busy);
        assert!(e.r().note_problem, "«{status}»: слов больше нет{}", e.dump());
        e.puts(0, "слов больше нет");
    }
}

// =====================================================================================================================
// 17. Нажали дважды, ушли, вернулись — пока сверяется и пока уходит
// =====================================================================================================================

fn pressing_again_sends_nothing_more(jobs: &Jobs) {
    let e = boot("twice", jobs, json!({}));
    written(&e, A, WORDS);
    let looks = e.looks();
    e.world.hold("GET");
    e.world.hold("PUT");
    e.send();
    e.press_send();
    e.press_send();
    e.wait("заявку перечитывают", || e.looks() > looks);
    e.press_send();
    e.world.let_through("GET");
    e.on_its_way(1);
    assert_eq!((e.note().as_str(), e.r().busy), (SENDING, true), "уходит — поля заперты");
    e.press_send();
    e.press_send();
    assert_eq!(e.looks(), looks + 1, "пять лишних нажатий — сверка одна");
    e.world.release();
    e.sent();
    e.press_send();
    let put = e.puts(1, "шесть нажатий и одно после отправки");
    assert_eq!(put[0].0, path(A));
}

fn closing_while_checking_sends_nothing(jobs: &Jobs) {
    let e = boot("close", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    e.w().invoke_reply_close();
    assert!(!e.is_open(), "«Закрыть» закрывает сразу");
    e.world.release();
    e.wait("строка панели говорит, что не ушло", || e.w().get_sync_message() == "не отправлено: форму закрыли");
    e.puts(0, "закрыли, пока сверялось");
    assert!(!e.w().get_dialog_open(), "закрыл сам — вопросом поверх доски не отвлекают{}", e.dump());
    assert!(e.w().get_reply_draft(), "черновик остался");
    e.open(A);
    assert_eq!(e.w().get_reply_text(), WORDS, "и слова целы");
    e.puts(0, "открыли снова — само не ушло");
}

fn closing_and_opening_again_while_checking_sends_at_most_once(jobs: &Jobs) {
    let e = boot("reopen-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    e.w().invoke_reply_close();
    e.press_reply(A);
    e.press_send();
    e.world.release();
    e.wait("первая отправка чем-то кончилась", || {
        !e.is_open() && e.sent_line() || e.is_open() && !e.r().loading && !e.r().busy && e.note() != CHECKING
    });
    if e.is_open() {
        // отменена: слова на месте, и нажатие — осознанное
        assert_eq!(e.w().get_reply_text(), WORDS);
        close_dialog(&e);
        e.send();
        e.sent();
    }
    e.puts(1, "закрыли, открыли и нажали снова, пока шла первая");
}

fn closing_and_opening_again_while_sending(jobs: &Jobs) {
    let e = boot("reopen-put", jobs, json!({}));
    written(&e, A, WORDS);
    sending(&e);
    e.w().invoke_reply_close();
    e.w().invoke_open_reply();
    e.turn();
    assert!(!(e.is_open() && e.r().enabled && !e.r().busy), "пока первая в пути, снова не отправить{}", e.dump());
    e.press_send();
    e.wait("форма прочитана или занята", || !e.is_open() || !e.r().loading);
    e.press_send();
    e.world.release();
    e.wait("отправлено", || e.sent_line());
    assert!(!e.is_open() || e.w().get_reply_text() == "", "отправленное не предлагается отправить ещё раз{}", e.dump());
    assert!(!e.w().get_reply_draft());
    e.press_send();
    e.puts(1, "закрыли, открыли и нажимали, пока шла первая");
    // и следующий ответ не принимает мою же запись за чужую новость
    if !e.is_open() {
        e.press_reply(A);
    }
    e.loaded();
    e.write("И ещё");
    e.send();
    e.sent();
    let put = e.puts(2, "следующий ответ");
    assert_eq!([&put[0].1["Comment"], &put[1].1["Comment"]], [WORDS, "И ещё"]);
}

fn another_card_while_checking_sends_nothing(jobs: &Jobs) {
    let e = boot("other-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    e.select(B);
    e.world.release();
    e.wait("сказано, что в #702180 не ушло", || {
        let said = e.said().to_lowercase();
        said.contains("не отправлено") && said.contains("702180")
    });
    close_dialog(&e);
    e.press_send();
    e.puts(0, "выбрали другую карточку, пока сверялось");
    e.open(B);
    assert_eq!(e.w().get_reply_text(), "", "у другой заявки — своя форма");
    e.open(A);
    assert_eq!(e.w().get_reply_text(), WORDS, "а черновик первой цел");
}

fn another_form_while_checking_sends_nothing(jobs: &Jobs) {
    let e = boot("other-form-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    e.press_reply(B);
    e.write("Сканер заменён");
    e.world.release();
    e.wait("сказано, что в #702180 не ушло", || {
        e.w().get_dialog_open() && e.w().get_dialog_text().to_lowercase().contains("не отправлено")
    });
    close_dialog(&e);
    e.loaded();
    assert_eq!(
        (e.w().get_reply_text().as_str(), e.note().as_str()),
        ("Сканер заменён", ""),
        "форма второй заявки — сама по себе{}",
        e.dump()
    );
    e.puts(0, "сверка первой ничего не отправила: ни её слов, ни слов второй");
    e.send();
    e.sent();
    let put = e.puts(1, "вторая — своим нажатием");
    assert_eq!((put[0].0.clone(), &put[0].1["Comment"]), (path(B), &json!("Сканер заменён")));
}

/// Найти в окне поиска: строка заявки `n` в списке.
#[track_caller]
fn found(e: &Env, n: i32) -> i32 {
    let f = &e.app.finder;
    e.w().invoke_open_search();
    f.set_words("заявка".into());
    f.invoke_search();
    let place = || f.get_rows().iter().position(|r| r.number.contains(&n.to_string()));
    e.wait("окно поиска нашло заявку", || !f.get_busy() && place().is_some());
    place().unwrap() as i32
}

/// Человек сам пошёл к другой карточке — форма прежней закрылась, черновик цел; к своей же — форма остаётся.
fn going_to_another_card_closes_the_form(jobs: &Jobs) {
    type Go = fn(&Env, i32);
    let ways: [(&str, Go); 3] = [
        ("щелчок по уведомлению", |e, n| {
            let sync = || {
                assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
                e.wait("конец автообновления", || !e.app.auto_sync_running());
            };
            sync(); // первый заход только запоминает
            e.world.say(n, REQUESTER, "Как успехи?");
            sync();
            e.w().invoke_notification_clicked();
        }),
        ("«Открыть на доске» в окне поиска", |e, n| {
            let i = found(e, n);
            e.app.finder.invoke_select(i);
            e.app.finder.invoke_open_on_board();
        }),
        ("заявка в окне «База знаний»", |e, n| e.app.centre.invoke_open_ticket(n)),
    ];
    for (way, go) in ways {
        for (to, stays) in [(A, true), (B, false)] {
            let e = boot("go-to", jobs, json!({}));
            written(&e, A, WORDS);
            e.choose("Выполнена");
            go(&e, to);
            e.turn();
            let _ = e.app.finder.hide();
            assert_eq!(e.w().get_selected_key(), key(to).as_str(), "{way}: проверка сама — выбрана #{to}{}", e.dump());
            assert_eq!(e.is_open(), stays, "{way} → #{to}: форма #702180 — только своей заявки{}", e.dump());
            if !stays {
                e.press_send();
            }
            e.puts(0, way);
            e.open(A);
            let kept = (e.w().get_reply_text().to_string(), e.chosen());
            assert_eq!(kept, (WORDS.to_string(), "Выполнена".to_string()), "{way} → #{to}: черновик цел");
        }
    }
}

/// Новая карточка, пока открыта форма, — на доске, но не выбрана: человек пишет ответ, и форма с его словами и фокусом остаётся.
fn a_card_added_under_the_form_does_not_take_it_away(jobs: &Jobs) {
    type Add = fn(&Env);
    let ways: [(&str, Add); 2] = [
        ("быстрое добавление по клавише", |e| {
            e.app.toggle_capture();
            e.app.capture.set_text("702199".into());
            e.app.capture.invoke_edited("702199".into());
            e.app.capture.invoke_accepted();
        }),
        ("«На доску» в окне поиска", |e| {
            let i = found(e, 702199);
            e.app.finder.invoke_add(i);
            let _ = e.app.finder.hide();
        }),
    ];
    for (way, add) in ways {
        let e = boot("added", jobs, json!({}));
        let w = e.w();
        e.world.add(702199, "Новая заявка");
        written(&e, A, WORDS);
        e.choose("Выполнена");
        add(&e);
        e.wait(&format!("{way}: карточка на доске и прочитана"), || {
            e.column(702199) == 0 && e.card(702199).title == "Новая заявка"
        });
        assert_eq!(w.get_selected_key(), key(A).as_str(), "{way}: выбрана по-прежнему та, в которую отвечают");
        assert_eq!(
            (e.is_open(), w.get_reply_text().as_str(), e.chosen().as_str()),
            (true, WORDS, "Выполнена"),
            "{way}: форма цела{}",
            e.dump()
        );
        press(w.window(), "ю", false);
        assert!(w.get_reply_text().contains('ю'), "{way}: и фокус в ней — набор идёт в текст{}", e.dump());
        e.write(WORDS);
        assert_eq!(w.get_sync_message(), "", "{way}: под заголовком панели — ничего о чужой карточке");
        e.send();
        e.sent();
        let put = e.puts(1, way);
        assert_eq!((put[0].0.clone(), &put[0].1["Comment"]), (path(A), &json!(WORDS)), "{way}: ответ ушёл в свою заявку");
    }
}

fn a_card_added_while_checking_does_not_stop_it(jobs: &Jobs) {
    let e = boot("added-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    e.app.toggle_capture();
    e.app.capture.invoke_edited("купить картридж".into());
    e.app.capture.invoke_accepted();
    e.world.release();
    e.sent();
    let put = e.puts(1, "записали своё дело, пока сверялось");
    assert_eq!((put[0].0.clone(), &put[0].1["Comment"]), (path(A), &json!(WORDS)));
}

fn switched_off_while_checking_sends_nothing(jobs: &Jobs) {
    let e = boot("off-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    apply(&e, |s| allow(s, false));
    e.world.release();
    e.told("не отправлено");
    e.puts(0, "выключили, пока сверялось");
    assert!(!e.w().get_can_reply(), "кнопки больше нет");
    e.press_send();
    close_dialog(&e);
    e.w().invoke_reply_close();
    apply(&e, |s| allow(s, true));
    assert!(e.w().get_reply_draft(), "включили снова — черновик цел");
    e.open(A);
    assert_eq!(e.w().get_reply_text(), WORDS);
    e.puts(0, "включили снова — само не ушло");
}

fn switched_off_under_the_open_form(jobs: &Jobs) {
    let e = boot("off", jobs, json!({}));
    written(&e, A, WORDS);
    let looks = e.looks();
    apply(&e, |s| allow(s, false));
    assert!(!e.w().get_can_reply() && !(e.is_open() && e.r().enabled), "выключили — отправить нечем{}", e.dump());
    e.press_send();
    e.puts(0, "выключили под открытой формой");
    assert_eq!(e.looks(), looks, "и заявку не перечитывали");
}

fn the_personal_mode_while_checking_sends_nothing(jobs: &Jobs) {
    let e = boot("alone-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    apply(&e, |s| s.use_intraservice = false);
    e.world.release();
    e.wait("формы в своём режиме нет", || !e.is_open());
    e.press_send();
    e.puts(0, "Интрасервис выключили, пока сверялось");
}

fn another_account_while_checking_sends_nothing(jobs: &Jobs) {
    let (other, there) = another_server();
    for address in [false, true] {
        let e = boot("account-check", jobs, json!({}));
        written(&e, A, WORDS);
        checking(&e);
        let other = other.clone();
        apply(&e, move |s| if address { s.base_url = other } else { s.login = "other".into() });
        e.world.release();
        e.told("не отправлено");
        close_dialog(&e);
        e.puts(0, "учётная запись другая");
        assert_eq!(there.lock().unwrap().len(), 0, "у другого сервера под этим номером — другая заявка: туда не уходит");
        assert!(!(e.is_open() && e.w().get_reply_text() != "") && !e.w().get_reply_draft(), "черновики прежней забыты{}", e.dump());
        e.w().invoke_reply_close();
        e.open(A);
        assert_eq!((e.w().get_reply_text().as_str(), e.r().chosen), ("", -1), "форма новой учётной записи пуста");
        e.puts(0, "форма открыта снова");
    }
}

fn saving_other_settings_while_checking_is_no_reason(jobs: &Jobs) {
    let e = boot("other-settings", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    // клиент новый, а учётная запись та же: регистр логина не в счёт
    apply(&e, |s| (s.wip_limit, s.login) = (7, "ME".into()));
    e.world.release();
    e.sent();
    let put = e.puts(1, "сохранили лимит, пока сверялось");
    assert_eq!((put[0].0.clone(), &put[0].1["Comment"]), (path(A), &json!(WORDS)));
}

fn a_card_deleted_while_checking_sends_nothing(jobs: &Jobs) {
    let e = boot("deleted-check", jobs, json!({}));
    written(&e, A, WORDS);
    checking(&e);
    delete_card(&e, A);
    e.world.release();
    e.told("не отправлено");
    e.puts(0, "карточку удалили, пока сверялось");
}

fn a_card_deleted_under_the_form_sends_nothing(jobs: &Jobs) {
    let e = boot("deleted", jobs, json!({}));
    written(&e, A, WORDS);
    delete_card(&e, A);
    e.press_send();
    if e.is_open() {
        e.told("не отправлено");
    }
    e.puts(0, "карточки на доске нет");
}

// =====================================================================================================================
// Ушло, а человек уже в другом месте
// =====================================================================================================================

fn done_with_the_form_closed_is_told_in_the_panel(jobs: &Jobs) {
    let e = boot("closed-done", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    e.w().invoke_reply_close();
    e.world.release();
    e.wait("в панели — «отправлено», карточка в «Ждёт ответа»", || {
        e.sent_line() && e.column(A) == 2
    });
    assert!(!e.w().get_dialog_open() && !e.w().get_reply_draft(), "вопросов нет, черновика тоже{}", e.dump());
    e.puts(1, "закрыли, пока уходило");
}

fn done_with_another_card_selected_is_quiet(jobs: &Jobs) {
    let e = boot("other-done", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    e.select(B);
    e.world.release();
    e.wait("карточка встала в «Ждёт ответа»", || e.column(A) == 2);
    assert_eq!(e.said(), "", "под чужой карточкой об этом не говорится");
    assert_eq!(e.column(B), 1);
    e.select(A);
    assert!(!e.w().get_reply_draft(), "черновика больше нет");
    e.puts(1, "ушли к другой карточке, пока уходило");
}

/// Отказ и «неизвестно» находят человека вопросом поверх доски: номер и причина; черновик цел.
fn a_failure_finds_the_person(jobs: &Jobs) {
    type Leave = fn(&Env);
    let leaves: [(&str, Leave); 2] = [("закрыли форму", |e| e.w().invoke_reply_close()), ("выбрали другую карточку", |e| e.select(B))];
    for (left, leave) in leaves {
        for (put, reason) in
            [(Put::Refuse(400, "Недостаточно прав на смену статуса"), "Недостаточно прав на смену статуса"), (Put::Nowhere, "неизвестно")]
        {
            let e = boot("failure", jobs, json!({}));
            written(&e, A, WORDS);
            e.choose("Выполнена");
            e.world.answers(put);
            sending(&e);
            leave(&e);
            e.world.release();
            e.wait(&format!("{left}: «{reason}» — вопросом поверх доски"), || {
                let text = format!("{} {}", e.w().get_dialog_heading(), e.w().get_dialog_text());
                e.w().get_dialog_open() && text.contains("702180") && text.contains(reason)
            });
            e.puts(1, left);
            assert_eq!(e.column(A), 1, "{left}: карточка на месте");
            close_dialog(&e);
            e.open(A);
            let kept = (e.w().get_reply_text().to_string(), e.chosen());
            assert_eq!(kept, (WORDS.to_string(), "Выполнена".to_string()), "{left}: черновик цел");
            e.puts(1, "открыли снова — само не ушло");
        }
    }
}

fn switched_off_while_sending_the_outcome_still_comes(jobs: &Jobs) {
    let e = boot("off-put", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    apply(&e, |s| allow(s, false));
    e.world.release();
    e.wait("что ушло, то ушло: карточка в «Ждёт ответа»", || e.column(A) == 2 && !e.is_open());
    apply(&e, |s| allow(s, true));
    assert!(!e.w().get_reply_draft(), "черновика больше нет: он отправлен");
    e.puts(1, "выключили, пока уходило");
}

fn another_account_while_sending_gets_nothing(jobs: &Jobs) {
    let e = boot("account-put", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    apply(&e, |s| s.login = "other".into());
    e.wait("переписка новой учётной записи в панели", || e.w().get_comments().row_count() > 0);
    let since = posted();
    e.world.release();
    wait_posted("ответ на запись", since, 1, Duration::from_secs(6));
    e.turn();
    assert_eq!(e.column(A), 1, "под этим номером теперь другая заявка: её карточку не трогают");
    assert!(!e.w().get_sync_message().starts_with("отправлено"), "и об отправке под ней не говорят{}", e.dump());
    close_dialog(&e);
    e.w().invoke_reply_close();
    assert!(!e.w().get_reply_draft());
    e.open(A);
    assert_eq!(
        (e.w().get_reply_text().as_str(), e.column(A)),
        ("", 1),
        "слова прежней учётной записи в новую не попали, карточка где была"
    );
    e.puts(1, "сменили учётную запись, пока уходило");
}

/// Ответ ушёл, заявка перечитывается — и тут сменили учётную запись: прочитанное под прежней новой карточке не достаётся.
fn another_account_while_reading_after_the_answer(jobs: &Jobs) {
    let e = boot("account-after", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    let looks = e.looks();
    e.world.hold("GET");
    e.world.let_through("PUT");
    e.wait("после записи заявку перечитывают", || e.looks() > looks);
    // коллега тем временем её выполнил: по этому статусу и видно, дошло ли прочитанное до карточки
    e.world.edit(A, |t| t.status = DONE);
    apply(&e, |s| s.login = "other".into());
    let since = posted();
    e.world.release();
    wait_posted("перечитанное под прежней учётной записью", since, 1, Duration::from_secs(6));
    e.wait("переписка новой учётной записи в панели", || e.w().get_comments().row_count() > 0);
    e.turn();
    assert_eq!(
        e.w().get_panel().external_status,
        WAITS_NAME,
        "под этим номером теперь другая заявка: прочитанное раньше её не касается{}",
        e.dump()
    );
    e.puts(1, "сменили учётную запись после записи");
}

fn a_card_deleted_while_sending(jobs: &Jobs) {
    for (put, told) in [(Put::Honest, ""), (Put::Refuse(400, "Недостаточно прав"), "Недостаточно прав")] {
        let e = boot("deleted-put", jobs, json!({}));
        written(&e, A, WORDS);
        e.world.answers(put);
        sending(&e);
        delete_card(&e, A);
        let since = posted();
        e.world.release();
        wait_posted("ответ на запись", since, 1, Duration::from_secs(6));
        if told.is_empty() {
            e.turn();
        } else {
            e.wait("отказ всё равно сказан, с номером", || {
                e.said().contains(told) && e.said().contains("702180")
            });
        }
        assert_eq!((e.column(A), e.column(B)), (-1, 1), "удалённая карточка не вернулась");
        e.puts(1, "карточку удалили, пока уходило");
    }
}

fn two_tickets_at_once(jobs: &Jobs) {
    let e = boot("two", jobs, json!({}));
    let (was_a, was_b) = (changed(&e, A), changed(&e, B));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    written(&e, B, "Сканер заменён");
    e.choose("Выполнена");
    e.send();
    e.on_its_way(2);
    e.world.release();
    e.wait("обе карточки переехали, вторая форма закрылась", || {
        (e.column(A), e.column(B)) == (2, 3) && !e.is_open()
    });
    let put = e.puts(2, "два ответа в разные заявки");
    let one = json!({"StatusId": WAITS, "Comment": WORDS, "IsPrivateComment": false, "Changed": was_a});
    let two = json!({"StatusId": DONE, "Comment": "Сканер заменён", "IsPrivateComment": false, "Changed": was_b});
    assert_eq!(put, [(path(A), one), (path(B), two)], "каждый — в свою");
    assert!(e.sent_line(), "под второй — она выбрана — «отправлено»");
}

fn an_outcome_does_not_touch_another_form(jobs: &Jobs) {
    for (put, told) in [(Put::Honest, ""), (Put::Refuse(400, "Недостаточно прав"), "Недостаточно прав")] {
        let e = boot("foreign-form", jobs, json!({}));
        written(&e, A, WORDS);
        e.choose(WAITS_NAME);
        e.world.answers(put);
        sending(&e);
        written(&e, B, "Сканер заменён");
        e.choose("Выполнена");
        e.world.release();
        if told.is_empty() {
            e.wait("карточка первой переехала", || e.column(A) == 2);
        } else {
            e.wait("отказ первой — вопросом", || e.w().get_dialog_open() && e.w().get_dialog_text().contains(told));
        }
        let r = e.r();
        assert_eq!((e.is_open(), r.heading.as_str()), (true, "Ответ в заявку #702181"), "форма второй на экране");
        assert_eq!((e.w().get_reply_text().as_str(), e.chosen().as_str()), ("Сканер заменён", "Выполнена"), "набранное в ней цело");
        assert_eq!((r.note.as_str(), r.busy, r.enabled), ("", false, true), "и о чужой отправке в ней ни слова");
        e.puts(1, "вторую ещё не отправляли");
    }
}

// =====================================================================================================================
// Чем кончилось
// =====================================================================================================================

fn a_refusal_keeps_the_words(jobs: &Jobs) {
    let e = boot("refused", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose("Выполнена");
    e.world.answers(Put::Refuse(400, "Недостаточно прав на смену статуса"));
    e.send();
    e.told("Недостаточно прав на смену статуса");
    assert!(e.is_open() && e.r().note_problem && !e.w().get_dialog_open(), "причина — в самой форме{}", e.dump());
    assert_eq!(
        (e.w().get_reply_text().as_str(), e.chosen().as_str(), e.column(A)),
        (WORDS, "Выполнена", 1),
        "набранное цело, карточка на месте"
    );
    let looks = e.looks();
    e.puts(1, "отказано");
    e.world.answers(Put::Honest);
    e.send();
    e.sent();
    e.puts(2, "нажали снова");
    assert!(e.looks() > looks, "и снова — после свежего взгляда на заявку");
}

fn a_conflict_shows_what_is_new(jobs: &Jobs) {
    let e = boot("conflict", jobs, json!({}));
    written(&e, A, WORDS);
    // написали между сверкой и записью: сверка ничего не увидела — отказывает сервер
    *e.world.meddle.lock().unwrap() = Some(Box::new(|w| w.say(A, REQUESTER, "Уже починили")));
    e.send();
    e.told("изменили");
    e.wait("новая запись показана и отмечена", || {
        e.records().first() == Some(&("Уже починили".to_string(), true))
    });
    assert_eq!(e.w().get_reply_text(), WORDS, "набранное цело");
    e.puts(1, "сервер отказал: заявка уже другая");
    let was = changed(&e, A);
    e.send();
    e.sent();
    assert_eq!(e.puts(2, "прочитал и нажал ещё раз")[1], (path(A), words(WORDS, &was)));
}

/// Журнал знает номер и причину, но не слова и не пароль.
#[track_caller]
fn logged(e: &Env, reason: &str) {
    let log = e.journal();
    assert!(log.contains("702180") && log.contains(reason), "в errors.log — номер и «{reason}»: «{log}»");
    assert!(
        !log.contains(WORDS) && !log.contains("отрегулирован") && !log.contains(PASSWORD),
        "слов ответа и пароля в errors.log нет: «{log}»"
    );
}

fn a_lost_answer_is_found_in_the_conversation(jobs: &Jobs) {
    let e = boot("lost", jobs, json!({}));
    written(&e, A, &format!("{WORDS}\nи позвоните"));
    e.choose(WAITS_NAME);
    e.world.answers(Put::Lost);
    e.send();
    e.wait("ответ нашёлся в переписке: форма закрылась, в панели сказано", || {
        !e.is_open() && e.w().get_sync_message().contains(FOUND)
    });
    e.wait("карточка — как после обычной отправки", || e.column(A) == 2);
    assert!(!e.w().get_reply_draft() && !e.w().get_dialog_open(), "черновика нет{}", e.dump());
    e.puts(1, "ответа сервера не было — само второй раз не шлём");
    logged(&e, "500");
}

fn a_lost_status_is_found_on_the_ticket(jobs: &Jobs) {
    let e = boot("lost-status", jobs, json!({}));
    e.open(A);
    e.choose("Выполнена");
    e.world.answers(Put::Lost);
    e.send();
    e.wait("статус у заявки уже нужный: форма закрылась, карточка в «Готово»", || {
        !e.is_open() && e.column(A) == 3
    });
    assert!(!e.w().get_reply_draft());
    e.puts(1, "ответа сервера не было");
}

fn an_answer_that_is_not_there_is_unknown(jobs: &Jobs) {
    let e = boot("unknown", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    e.world.answers(Put::Nowhere);
    e.send();
    e.told("неизвестно, дошёл ли");
    assert!(e.note().contains(NOT_SEEN) && e.note().contains("500") && e.r().note_problem, "и причина, и что делать{}", e.dump());
    assert_eq!((e.is_open(), e.w().get_reply_text().as_str(), e.chosen().as_str()), (true, WORDS, WAITS_NAME), "черновик цел");
    assert_eq!(e.column(A), 1, "карточка на месте");
    e.puts(1, "неизвестно — само второй раз не шлём");
    logged(&e, "500");
    pass_time(600_000);
    e.puts(1, "и через десять минут — тоже");
    e.world.answers(Put::Honest);
    e.send();
    e.sent();
    e.puts(2, "решил и нажал сам");
}

fn a_status_that_is_not_there_is_unknown(jobs: &Jobs) {
    let e = boot("unknown-status", jobs, json!({}));
    e.open(A);
    e.choose("Выполнена");
    e.world.answers(Put::Nowhere);
    e.send();
    e.told("неизвестно");
    assert_eq!((e.is_open(), e.chosen().as_str(), e.column(A)), (true, "Выполнена", 1), "статус прежний — форма на месте{}", e.dump());
    e.puts(1, "только статус, неизвестно");
}

/// Ошибка сервера, а слов в переписке нет — «отправлено» говорить нельзя, что бы ни совпало.
fn what_only_looks_like_the_answer_is_not_it(jobs: &Jobs) {
    type Before = fn(&Env);
    let cases: [(&str, Put, Before); 3] = [
        ("статус сменился, а слова пропали", Put::StatusOnly, |e| e.choose(WAITS_NAME)),
        ("такие же мои слова — прежние", Put::Nowhere, |_| ()),
        ("такие же слова написал коллега", Put::Nowhere, |e| {
            *e.world.meddle.lock().unwrap() = Some(Box::new(|w| w.say(A, COLLEAGUE, WORDS)));
        }),
    ];
    for (i, (what, put, before)) in cases.into_iter().enumerate() {
        let e = boot("alike", jobs, json!({}));
        if i == 1 {
            e.world.edit(A, |t| t.life.insert(0, event(11, ME, WORDS, true, WORK)));
        }
        written(&e, A, WORDS);
        before(&e);
        e.world.answers(put);
        e.send();
        e.told("неизвестно");
        assert_eq!((e.is_open(), e.w().get_reply_text().as_str()), (true, WORDS), "{what}: слова не потеряны{}", e.dump());
        e.puts(1, what);
    }
}

fn an_answer_that_comes_late_is_not_sent_twice(jobs: &Jobs) {
    let e = boot_with("late", jobs, json!({}), true, Duration::from_millis(300));
    written(&e, A, WORDS);
    e.world.hold("PUT");
    e.send();
    e.told("неизвестно, дошёл ли");
    assert!(e.note().contains(NOT_SEEN), "{}", e.dump());
    // сервер думал дольше, чем его ждали, и всё-таки записал
    e.world.release();
    e.wait("сервер записал", || e.world.ticket(A).life[0]["Editor"] == ME);
    e.send();
    e.told("не отправлено");
    e.puts(1, "мой ответ уже там — второй такой же не уходит");
    assert_eq!(e.records().first(), Some(&(WORDS.to_string(), true)), "и он показан");
}

fn when_nothing_can_be_read_again_it_stays_unknown(jobs: &Jobs) {
    let e = boot("unknown-blind", jobs, json!({}));
    written(&e, A, WORDS);
    e.world.answers(Put::Lost);
    *e.world.meddle.lock().unwrap() = Some(Box::new(|w| w.break_down("/api/", 500)));
    e.send();
    e.told("неизвестно");
    assert_eq!((e.is_open(), e.w().get_reply_text().as_str()), (true, WORDS), "сервер лежит: ничего не решено, слова целы{}", e.dump());
    e.puts(1, "и перечитать не вышло");
}

// =====================================================================================================================
// 14–15. Черновики
// =====================================================================================================================

fn every_ticket_keeps_its_own_draft(jobs: &Jobs) {
    let e = boot("drafts", jobs, json!({}));
    written(&e, A, WORDS);
    e.w().invoke_reply_internal(true);
    e.choose("Выполнена");
    e.w().invoke_reply_close();
    assert!(!e.is_open() && e.w().get_reply_draft(), "закрыли — черновик ждёт");
    e.select(B);
    assert!(!e.w().get_reply_draft(), "у другой заявки черновика нет");
    e.open(B);
    assert_eq!((e.w().get_reply_text().as_str(), e.r().chosen), ("", -1), "её форма пуста");
    e.w().invoke_reply_internal(false);
    e.write("Сканер заменён");
    e.open(A);
    let r = e.r();
    let back = (e.w().get_reply_text().to_string(), r.internal, e.chosen(), r.button.to_string());
    let want = (WORDS.to_string(), true, "Выполнена".to_string(), "Отправить сотрудникам и сменить статус на «Выполнена»".to_string());
    assert_eq!(back, want, "вернулись — текст, вид и статус на месте");
    e.open(B);
    assert_eq!((e.w().get_reply_text().as_str(), e.r().internal, e.r().chosen), ("Сканер заменён", false, -1), "и у второй — свои");
    e.puts(0, "черновики сами не уходят");
}

fn a_draft_with_a_status_no_longer_offered(jobs: &Jobs) {
    let e = boot("draft-status", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose("Выполнена");
    e.w().invoke_reply_close();
    e.world.edit(A, |t| t.rights = Some(vec![WAITS, OPENED]));
    e.open(A);
    assert_eq!((e.r().chosen, e.r().button.as_str()), (-1, "Отправить заявителю"), "кнопка обещает только то, что можно{}", e.dump());
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "ответ")[0].1.get("StatusId"), None, "и уходит ровно это");
}

/// «Только сотрудники» — выбор одного ответа: следующий заявителю не должен молча уйти сотрудникам.
fn who_sees_it_is_not_remembered(jobs: &Jobs) {
    let e = boot("kind", jobs, json!({}));
    e.open(A);
    assert!(!e.r().internal, "сначала — заявителю");
    e.w().invoke_reply_internal(true);
    e.w().invoke_reply_close();
    e.open(B);
    assert!(!e.r().internal, "в следующей заявке — снова заявителю");
    e.write(WORDS);
    e.w().invoke_reply_internal(true);
    e.send();
    e.sent();
    e.open(B);
    assert!(!e.r().internal, "и в той же, сразу после внутреннего");
    e.write("Готово");
    assert_eq!(e.r().button, "Отправить заявителю");
    e.send();
    e.sent();
    let kinds: Vec<Value> = e.puts(2, "внутренний и обычный").iter().map(|(_, body)| body["IsPrivateComment"].clone()).collect();
    assert_eq!(kinds, [true, false]);
}

fn drafts_outlive_other_settings_but_not_another_account(jobs: &Jobs) {
    let e = boot("draft-settings", jobs, json!({}));
    written(&e, A, WORDS);
    e.w().invoke_reply_close();
    apply(&e, |s| s.wip_limit = 9);
    assert!(e.w().get_reply_draft(), "сохранили лимит — черновик цел");
    apply(&e, |s| s.login = "other".into());
    assert!(!e.w().get_reply_draft(), "у другого логина под этим номером — своя переписка");
    apply(&e, |s| s.login = "me".into());
    e.open(A);
    assert_eq!(e.w().get_reply_text(), "", "вернули логин — забытое не воскресло");
    // и под открытой формой
    e.write(WORDS);
    apply(&e, |s| s.login = "third".into());
    assert!(!(e.is_open() && e.w().get_reply_text() != ""), "учётная запись другая — слов прежней в форме нет{}", e.dump());
    e.press_send();
    e.puts(0, "черновики прежней учётной записи не уходят");
}

// =====================================================================================================================
// 19. Доска под формой живёт своей жизнью
// =====================================================================================================================

fn the_board_lives_under_the_form(jobs: &Jobs) {
    let e = boot("under", jobs, json!({}));
    // первый заход только запоминает, что уже есть; новую заявку приносит следующий
    assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
    e.wait("первое автообновление кончилось", || !e.app.auto_sync_running());
    e.select(A);
    e.read_panel();
    written(&e, A, WORDS);
    let shown = e.records();
    e.world.say(A, REQUESTER, "Уже не надо");
    e.world.add(702199, "Новая заявка");
    e.w().invoke_refresh_all();
    e.wait("F5 кончился", || !e.w().get_refreshing() && e.w().get_dialog_open());
    close_dialog(&e);
    assert!(e.app.auto_sync_now(), "проверка сама: автообновление начато");
    e.wait("автообновление кончилось, новая заявка на доске", || {
        !e.app.auto_sync_running() && e.column(702199) == 0
    });
    e.w().invoke_shift(1);
    assert_eq!(e.column(A), 2, "доска живёт: карточку перенесли");
    assert!(conversation_text(e.w()).contains("Уже не надо"), "и панель новую запись уже знает");
    assert_eq!((e.is_open(), e.w().get_reply_text().as_str(), e.records()), (true, WORDS, shown), "а форма — какой была{}", e.dump());
    e.puts(0, "F5, автообновление и перенос ничего не отправляют");
    e.send();
    e.told(NEW_RECORDS);
    e.puts(0, "новое человек видит в форме, а не за ней");
    assert_eq!(e.records()[0], ("Уже не надо".to_string(), true));
    e.send();
    e.sent();
    e.puts(1, "прочитал и отправил");
    assert_eq!(e.column(A), 2, "статус не меняли — карточка там, куда её поставили");
}

fn nothing_goes_without_a_press(jobs: &Jobs) {
    let e = boot("still", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose("Выполнена");
    e.w().invoke_reply_internal(true);
    e.w().invoke_reply_retry();
    e.loaded();
    e.w().invoke_reply_close();
    e.open(A);
    for to in [2, 3, 1] {
        e.w().invoke_move_to(to);
    }
    e.w().invoke_refresh_all();
    e.wait("F5 кончился", || !e.w().get_refreshing());
    close_dialog(&e);
    pass_time(3_600_000);
    e.turn();
    pass_time(3_600_000);
    e.puts(0, "открывали, писали, выбирали, закрывали, переносили, ждали — но не нажимали");
}

// =====================================================================================================================
// 20. Выход из программы
// =====================================================================================================================

fn leaving_waits_for_the_answer(jobs: &Jobs) {
    let e = boot("leave", jobs, json!({}));
    assert_eq!(e.app.leave_wait(), Duration::from_secs(10), "выход ждёт ответа на запись не дольше десяти секунд");
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    let world = e.world.clone();
    let server = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        world.release();
    });
    // цикла событий уже нет: ответ разбирает сам выход
    e.app.finish();
    server.join().unwrap();
    assert_eq!(e.saved(A).0, Status::Waiting, "дождались: карточка в «Ждёт ответа», и это записано");
    assert!(!e.journal().contains("702180"), "всё известно — в errors.log писать нечего: «{}»", e.journal());
    e.puts(1, "вышли, пока уходило");
}

/// Программу закрыли, а ответ сервера — отказ или «неизвестно»: сказать уже негде — остаётся errors.log.
fn a_failure_after_leaving_is_in_the_log(jobs: &Jobs) {
    let failures = [
        ("отказ", Put::Refuse(400, "Недостаточно прав на смену статуса"), "Недостаточно прав на смену статуса"),
        ("неизвестно", Put::Nowhere, "500"),
    ];
    for (what, put, reason) in failures {
        let e = boot("leave-failed", jobs, json!({}));
        written(&e, A, WORDS);
        e.choose(WAITS_NAME);
        e.world.answers(put);
        sending(&e);
        let world = e.world.clone();
        let server = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            world.release();
        });
        e.app.finish();
        server.join().unwrap();
        logged(&e, reason);
        assert_eq!(e.saved(A).0, Status::InProgress, "{what}: карточка на месте");
        e.puts(1, what);
    }
}

fn leaving_does_not_wait_for_ever(jobs: &Jobs) {
    let e = boot("leave-silent", jobs, json!({}));
    written(&e, A, WORDS);
    e.choose(WAITS_NAME);
    sending(&e);
    e.app.use_leave_wait(Duration::from_millis(200));
    let left = Instant::now();
    e.app.finish();
    assert!(left.elapsed() < Duration::from_secs(5), "сервер молчит — выход не висит: {:?}", left.elapsed());
    logged(&e, "неизвестно");
    assert_eq!(e.saved(A).0, Status::InProgress, "неизвестно — карточка на месте");
    e.puts(1, "вышли, не дождавшись");
}

fn leaving_while_checking_starts_nothing(jobs: &Jobs) {
    // ответа сверки ещё нет
    let e = boot("leave-check", jobs, json!({}));
    e.app.use_leave_wait(Duration::from_millis(200));
    written(&e, A, WORDS);
    checking(&e);
    e.app.finish();
    let since = posted();
    e.world.release();
    wait_posted("ответ сверки", since, 1, Duration::from_secs(6));
    e.jobs.lock().unwrap().clear(); // цикла событий уже нет
    e.puts(0, "вышли, пока сверялось");
    // ответ сверки пришёл, а окно его ещё не разобрало: что начато выходом, то им и дождано
    let e = boot("leave-checked", jobs, json!({}));
    written(&e, A, WORDS);
    let since = posted();
    e.send();
    wait_posted("ответ сверки", since, 1, Duration::from_secs(6));
    e.app.finish();
    let started = e.arrived();
    e.jobs.lock().unwrap().clear();
    assert!(started <= 1);
    e.puts(started, "после выхода не ушло ничего нового");
    assert_eq!(e.world.ticket(A).life[0]["Editor"] == ME, started == 1, "и что начато, то дождано");
}

// =====================================================================================================================
// 18. Клавиши
// =====================================================================================================================

/// Ctrl+Enter нажат и держится: `times` повторов.
fn hold_ctrl_enter(e: &Env, times: usize) {
    let w = e.w().window();
    w.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    w.dispatch_event(WindowEvent::KeyPressed { text: Key::Return.into() });
    repeat_enter(e, times);
}

fn repeat_enter(e: &Env, times: usize) {
    for _ in 0..times {
        e.w().window().dispatch_event(WindowEvent::KeyPressRepeated { text: Key::Return.into() });
    }
}

fn let_go(e: &Env) {
    let w = e.w().window();
    w.dispatch_event(WindowEvent::KeyReleased { text: Key::Return.into() });
    w.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
}

/// Что на доске могло бы услышать клавишу: ничего не случилось.
#[track_caller]
fn board_is_still(e: &Env, what: &str) {
    let w = e.w();
    assert!(!e.app.capture.window().is_visible(), "{what}: открылось быстрое добавление");
    assert!(!w.get_palette_open(), "{what}: открылся быстрый поиск");
    assert!(!w.get_dialog_open(), "{what}: открылся вопрос");
    assert!(!w.get_refreshing(), "{what}: начался F5");
    let board = (w.get_selected_key().to_string(), w.get_panel_open(), e.column(A), e.card(A).priority_level);
    assert_eq!(board, (key(A), true, 1, 1), "{what}: выбор, панель, колонка и приоритет прежние");
    let fields = (w.get_search_text().to_string(), w.get_title_text().to_string(), w.get_description_text().to_string());
    assert_eq!(fields, (String::new(), "Принтер".to_string(), String::new()), "{what}: поля под формой не тронуты");
}

fn r_opens_the_form(jobs: &Jobs) {
    let e = boot("key-r", jobs, json!({}));
    let w = e.w();
    for k in ["r", "R", "к", "К"] {
        e.select(A);
        press(w.window(), k, false);
        assert!(e.is_open(), "«{k}» открывает форму");
        assert_eq!(w.get_reply_text(), "", "«{k}»: сама буква в текст не попадает");
        press(w.window(), Key::Escape, false);
        assert!(!e.is_open(), "Esc закрывает");
    }
    w.set_panel_open(false);
    press(w.window(), "r", false);
    assert!(e.is_open(), "и с закрытой панелью: карточка выбрана");
    press(w.window(), Key::Escape, false);
    press(w.window(), "r", true);
    assert!(!e.is_open(), "Ctrl+R — не R");
    press(w.window(), "/", false);
    press(w.window(), "r", false);
    assert_eq!((e.is_open(), w.get_search_text().as_str()), (false, "r"), "в поле поиска R — буква");
    e.puts(0, "открывали и закрывали");
}

fn typing_goes_into_the_form(jobs: &Jobs) {
    let e = boot("typing", jobs, json!({}));
    let w = e.w();
    e.select(A);
    press(w.window(), "r", false);
    e.loaded();
    for k in ["Н", "е", "т", " ", "n", "1", "/", "."] {
        press(w.window(), k, false);
    }
    assert_eq!(
        (w.get_reply_text().as_str(), e.r().button.as_str(), e.r().enabled),
        ("Нет n1/.", "Отправить заявителю", true),
        "фокус — в тексте"
    );
    board_is_still(&e, "набор");
    press(w.window(), Key::Return, false);
    press(w.window(), "я", false);
    assert_eq!(w.get_reply_text(), "Нет n1/.\nя", "Enter — новая строка, а не отправка");
    e.puts(0, "Enter не отправляет");
    let keys: [(&str, slint::SharedString, bool); 12] = [
        ("←", Key::LeftArrow.into(), false),
        ("→", Key::RightArrow.into(), false),
        ("↑", Key::UpArrow.into(), false),
        ("↓", Key::DownArrow.into(), false),
        ("Home", Key::Home.into(), false),
        ("End", Key::End.into(), false),
        ("F5", Key::F5.into(), false),
        ("Ctrl+N", "n".into(), true),
        ("Ctrl+т", "т".into(), true),
        ("Ctrl+K", "k".into(), true),
        ("Ctrl+F", "f".into(), true),
        ("Ctrl+Delete", Key::Delete.into(), true),
    ];
    for (name, k, ctrl) in keys {
        press(w.window(), k, ctrl);
        board_is_still(&e, name);
        assert!(e.is_open(), "{name}: форма на экране");
    }
    press(w.window(), "ю", false);
    assert!(w.get_reply_text().contains('ю'), "и после них набор идёт в текст: «{}»", w.get_reply_text());
    // ответы вставляют; на русской раскладке у клавиши V — «м»
    e.write("");
    set_clipboard("Готово, проверьте");
    press(w.window(), "м", true);
    assert_eq!((w.get_reply_text().as_str(), e.r().enabled), ("Готово, проверьте", true), "Ctrl+V на русской раскладке вставляет");
    e.puts(0, "набор");
}

fn esc_closes_and_the_board_hears_again(jobs: &Jobs) {
    let e = boot("esc", jobs, json!({}));
    let w = e.w();
    written(&e, A, WORDS);
    press(w.window(), Key::Escape, false);
    assert!(!e.is_open() && w.get_reply_draft() && w.get_panel_open(), "Esc закрыл форму, черновик и панель на месте{}", e.dump());
    press(w.window(), "n", false);
    assert!(e.app.capture.window().is_visible(), "клавиши снова слышит доска");
    let _ = e.app.capture.hide();
    // отправлено — форма закрылась сама: доска тоже слышит
    e.open(A);
    e.send();
    e.sent();
    press(w.window(), "n", false);
    assert!(e.app.capture.window().is_visible(), "и после отправки");
    e.puts(1, "отправили один раз");
}

fn tab_walks_inside_the_form(jobs: &Jobs) {
    let e = boot("tab", jobs, json!({}));
    let w = e.w();
    written(&e, A, WORDS);
    for back in [false, true] {
        e.write(WORDS);
        let (mut typed, mut elsewhere) = (0, 0);
        for i in 0..40 {
            if back {
                w.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
            }
            press(w.window(), if back { Key::Backtab } else { Key::Tab }, false);
            if back {
                w.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
            }
            let before = w.get_reply_text().len();
            press(w.window(), "n", false);
            if w.get_reply_text().len() > before {
                typed += 1
            } else {
                elsewhere += 1
            }
            board_is_still(&e, &format!("Tab, шаг {i}, назад {back}"));
            assert!(e.is_open(), "Tab форму не закрывает");
        }
        assert!(typed >= 2 && elsewhere >= 2, "Tab обходит форму по кругу: в тексте {typed} раз, на другом {elsewhere}; назад {back}");
        assert!(!w.get_reply_text().contains('\t'), "и знака табуляции в ответ не добавляет");
    }
    press(w.window(), Key::Tab, false);
    press(w.window(), Key::Escape, false);
    assert!(!e.is_open(), "Esc закрывает, где бы ни был фокус");
    e.puts(0, "Tab ничего не нажимает");
}

fn ctrl_enter_is_the_button(jobs: &Jobs) {
    let e = boot("ctrl-enter", jobs, json!({}));
    let w = e.w();
    e.open(A);
    let looks = e.looks();
    press(w.window(), Key::Return, true);
    e.turn();
    assert_eq!((e.looks(), w.get_reply_text().as_str()), (looks, ""), "отправлять нечего — ничего");
    e.write(WORDS);
    // зажали и держат: и пока сверяется, и пока уходит, и после ответа
    e.world.hold("PUT");
    hold_ctrl_enter(&e, 5);
    e.wait("запись в пути", || {
        repeat_enter(&e, 1);
        e.arrived() >= 1
    });
    repeat_enter(&e, 5);
    e.world.release();
    e.wait("отправлено", || {
        repeat_enter(&e, 1);
        e.sent_line()
    });
    repeat_enter(&e, 5);
    let_go(&e);
    e.puts(1, "Ctrl+Enter держали");
    // и с фокусом не в тексте
    e.open(B);
    e.write("Сканер заменён");
    press(w.window(), Key::Tab, false);
    press(w.window(), Key::Tab, false);
    press(w.window(), Key::Return, true);
    e.sent();
    assert_eq!(e.puts(2, "Ctrl+Enter с кнопки")[1].0, path(B));
}

fn holding_ctrl_enter_does_not_answer_a_failure(jobs: &Jobs) {
    for (put, words) in [(Put::Nowhere, "неизвестно"), (Put::Refuse(400, "Недостаточно прав"), "Недостаточно прав")]
    {
        let e = boot("held", jobs, json!({}));
        written(&e, A, WORDS);
        e.world.answers(put);
        hold_ctrl_enter(&e, 1);
        e.wait("исход сказан, клавишу ещё держат", || {
            repeat_enter(&e, 1);
            e.note().contains(words)
        });
        let looks = e.looks();
        repeat_enter(&e, 20);
        e.turn();
        let_go(&e);
        e.puts(1, "зажатая клавиша — одно нажатие");
        assert_eq!(e.looks(), looks, "и новой сверки она не начинает");
    }
}

/// До кнопки дошли Tab и зажали Enter или пробел: одно нажатие, а не новая отправка после каждой неудачи.
fn holding_enter_on_the_button_sends_once(jobs: &Jobs) {
    for hold in [slint::SharedString::from(Key::Return), " ".into()] {
        let e = boot("held-button", jobs, json!({}));
        let w = e.w();
        written(&e, A, WORDS);
        e.world.answers(Put::Nowhere);
        let mut sent = 0;
        for _ in 0..16 {
            press(w.window(), Key::Tab, false);
            w.window().dispatch_event(WindowEvent::KeyPressed { text: hold.clone() });
            e.turn();
            if !e.is_open() {
                e.open(A); // это была «Закрыть»
            } else if e.note() == CHECKING {
                let repeat = || w.window().dispatch_event(WindowEvent::KeyPressRepeated { text: hold.clone() });
                e.wait("исход сказан, клавишу ещё держат", || {
                    repeat();
                    e.note().contains("неизвестно")
                });
                let looks = e.looks();
                (0..20).for_each(|_| repeat());
                e.turn();
                sent += 1;
                assert_eq!(e.looks(), looks, "держат дальше — новой сверки нет{}", e.dump());
            }
            w.window().dispatch_event(WindowEvent::KeyReleased { text: hold.clone() });
            e.write(WORDS);
        }
        // нажимать кнопку клавишей не обязательно: на то есть Ctrl+Enter
        e.puts(sent, "зажатая на кнопке клавиша — одно нажатие");
    }
}

fn keys_while_it_is_being_sent(jobs: &Jobs) {
    let e = boot("keys-put", jobs, json!({}));
    let w = e.w();
    written(&e, A, WORDS);
    sending(&e);
    for k in ["n", "т", "1", "r"] {
        press(w.window(), k, false);
        board_is_still(&e, &format!("«{k}», пока уходит"));
    }
    press(w.window(), Key::Return, true);
    assert_eq!(w.get_reply_text(), WORDS, "поля заперты: текст тот, что ушёл");
    e.world.release();
    e.sent();
    e.puts(1, "нажимали, пока уходило");
}

fn a_question_over_the_form_takes_the_keys(jobs: &Jobs) {
    let e = boot("question", jobs, json!({}));
    let w = e.w();
    written(&e, A, WORDS);
    let looks = e.looks();
    for (name, k, ctrl) in [("Ctrl+Enter", Key::Return, true), ("Esc", Key::Escape, false)] {
        w.invoke_refresh_all();
        e.wait("F5 кончился: его итог — поверх формы", || w.get_dialog_open());
        press(w.window(), k, ctrl);
        e.turn();
        assert!(e.is_open(), "{name}: форма под вопросом цела");
        assert_eq!(e.looks(), looks, "{name}: до формы клавиша не дошла");
        close_dialog(&e);
        press(w.window(), "я", false);
        assert!(w.get_reply_text().contains('я'), "{name}: вопрос закрыли — набор снова в тексте{}", e.dump());
        e.write(WORDS);
    }
    e.puts(0, "клавиши взял вопрос");
}

#[test]
fn reply_app() {
    run(&[
        ("отвечать не разрешено", no_way_in_where_answers_are_not_allowed),
        ("отвечать не во что или нечем", no_way_in_without_a_number_a_card_a_client_or_a_board_of_our_own),
        ("выключатель действует сразу", the_switch_works_at_once),
        ("форма открывается сразу", the_form_opens_at_once_with_what_is_known),
        ("последние четыре записи со словами", the_last_four_records_with_words),
        ("запоздалое чтение чужую форму не заполняет", a_late_reading_does_not_fill_another_form),
        ("подсказка агента", the_agents_hint_is_shown_and_never_inserted),
        ("не прочиталось — «Повторить»", what_is_not_read_is_told_and_retried),
        ("статусы — по правам", statuses_come_from_the_rights_of_the_ticket),
        ("статус, которому нужны слова", a_status_that_needs_words_waits_for_them),
        ("одно нажатие — один запрос", one_press_sends_one_request),
        ("слова и статус — вместе", words_and_a_status_go_together),
        ("только статус", a_status_alone_goes_without_a_comment),
        ("статус без своей колонки", a_status_of_no_column_leaves_the_card),
        ("внутренний", an_internal_word_goes_to_the_staff),
        ("второй ответ подряд", the_second_answer_is_not_stopped_by_the_first),
        ("ответ доходит до базы", the_base_hears_of_the_answer),
        ("свой ответ — не новый комментарий", own_words_are_not_unread),
        ("сверка: Changed — свежий", the_ticket_is_read_again_before_sending),
        ("сверка: новые записи", new_words_stop_the_sending),
        ("сверка: новых записей много", every_new_record_is_shown),
        ("сверка: другой статус", a_changed_status_stops_the_sending),
        ("сверка: статус сменили без записи", a_status_changed_without_a_record_stops_the_sending),
        ("сверка: статус больше нельзя", a_status_no_longer_allowed_stops_the_sending),
        ("сверка: запись убрали", a_removed_record_stops_the_sending),
        ("сверка не удалась", a_failed_check_stops_the_sending),
        ("поправили, пока сверялось", what_is_in_the_form_at_that_moment_goes),
        ("стёрли, пока сверялось", a_form_emptied_while_checking_is_not_sent),
        ("нажали много раз", pressing_again_sends_nothing_more),
        ("закрыли, пока сверялось", closing_while_checking_sends_nothing),
        ("закрыли и открыли, пока сверялось", closing_and_opening_again_while_checking_sends_at_most_once),
        ("закрыли и открыли, пока уходило", closing_and_opening_again_while_sending),
        ("другая карточка, пока сверялось", another_card_while_checking_sends_nothing),
        ("форма другой заявки, пока сверялось", another_form_while_checking_sends_nothing),
        ("человек пошёл к другой карточке", going_to_another_card_closes_the_form),
        ("карточку добавили под формой", a_card_added_under_the_form_does_not_take_it_away),
        ("карточку добавили, пока сверялось", a_card_added_while_checking_does_not_stop_it),
        ("выключили, пока сверялось", switched_off_while_checking_sends_nothing),
        ("выключили под открытой формой", switched_off_under_the_open_form),
        ("свой режим, пока сверялось", the_personal_mode_while_checking_sends_nothing),
        ("другая учётная запись, пока сверялось", another_account_while_checking_sends_nothing),
        ("другие настройки, пока сверялось", saving_other_settings_while_checking_is_no_reason),
        ("удалили карточку, пока сверялось", a_card_deleted_while_checking_sends_nothing),
        ("удалили карточку под формой", a_card_deleted_under_the_form_sends_nothing),
        ("ушло, форма закрыта", done_with_the_form_closed_is_told_in_the_panel),
        ("ушло, выбрана другая", done_with_another_card_selected_is_quiet),
        ("не ушло, а формы уже нет", a_failure_finds_the_person),
        ("выключили, пока уходило", switched_off_while_sending_the_outcome_still_comes),
        ("другая учётная запись, пока уходило", another_account_while_sending_gets_nothing),
        ("другая учётная запись, пока перечитывали", another_account_while_reading_after_the_answer),
        ("удалили карточку, пока уходило", a_card_deleted_while_sending),
        ("две заявки сразу", two_tickets_at_once),
        ("исход первой не трогает форму второй", an_outcome_does_not_touch_another_form),
        ("отказ", a_refusal_keeps_the_words),
        ("заявку изменили в последний миг", a_conflict_shows_what_is_new),
        ("ответа не было, а слова дошли", a_lost_answer_is_found_in_the_conversation),
        ("ответа не было, а статус сменился", a_lost_status_is_found_on_the_ticket),
        ("неизвестно, дошёл ли", an_answer_that_is_not_there_is_unknown),
        ("неизвестно, сменился ли статус", a_status_that_is_not_there_is_unknown),
        ("похоже на ответ, но не он", what_only_looks_like_the_answer_is_not_it),
        ("дошёл с опозданием", an_answer_that_comes_late_is_not_sent_twice),
        ("и перечитать не вышло", when_nothing_can_be_read_again_it_stays_unknown),
        ("у каждой заявки свой черновик", every_ticket_keeps_its_own_draft),
        ("черновик со статусом, которого больше нет", a_draft_with_a_status_no_longer_offered),
        ("кто увидит — не помнится", who_sees_it_is_not_remembered),
        ("черновики и настройки", drafts_outlive_other_settings_but_not_another_account),
        ("доска под формой", the_board_lives_under_the_form),
        ("без нажатия — ничего", nothing_goes_without_a_press),
        ("выход ждёт ответа", leaving_waits_for_the_answer),
        ("не ушло, а программу закрыли", a_failure_after_leaving_is_in_the_log),
        ("выход ждёт не вечно", leaving_does_not_wait_for_ever),
        ("выход посреди сверки", leaving_while_checking_starts_nothing),
        ("клавиша R", r_opens_the_form),
        ("набор", typing_goes_into_the_form),
        ("Esc", esc_closes_and_the_board_hears_again),
        ("Tab", tab_walks_inside_the_form),
        ("Ctrl+Enter", ctrl_enter_is_the_button),
        ("Ctrl+Enter держат после неудачи", holding_ctrl_enter_does_not_answer_a_failure),
        ("держат Enter или пробел на кнопке", holding_enter_on_the_button_sends_once),
        ("клавиши, пока уходит", keys_while_it_is_being_sent),
        ("вопрос поверх формы", a_question_over_the_form_takes_the_keys),
    ]);
}
