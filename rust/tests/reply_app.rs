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
            // сверку нажатие начинает сразу; после `turn` сервер мог уже ответить, и сказано было бы другое
            let started = e.note() == CHECKING;
            e.turn();
            if !e.is_open() {
                e.open(A); // это была «Закрыть»
            } else if started {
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

// =====================================================================================================================
// «Напомнить» (1.17.0, решение 10, проверки 23–25): та же форма с короткой фразой; отправляет её только человек, своей кнопкой
// =====================================================================================================================

/// Фраза целиком: с именем и без, с приветствием и без (сегодня уже писали).
const ASK_ANNA: &str = "Добрый день, Анна! Подскажите, пожалуйста, есть ли новости по заявке?";
const ASK: &str = "Добрый день! Подскажите, пожалуйста, есть ли новости по заявке?";
const AGAIN_ANNA: &str = "Анна, подскажите, пожалуйста, есть ли новости по заявке?";
const AGAIN: &str = "Подскажите, пожалуйста, есть ли новости по заявке?";

/// Заявитель по умолчанию в этих сценариях.
const ANNA: &str = "Заявкина Анна Петровна";
const OLGA: &str = "Кузнецова Ольга Петровна";

/// Открытая или внутренняя запись переписки: `ago` дней назад в `time`.
fn word(ago: u64, time: &str, who: &str, text: &str, public: bool) -> Value {
    let day = ticketboard::clock::now().date_naive() - chrono::Days::new(ago);
    let mut e = json!({"Date": format!("{day}T{time}"), "Editor": who, "EditorId": if who == ME { 7 } else { 9 },
        "StatusId": WORK, "IsPublic": public});
    if !text.is_empty() {
        e["Comments"] = text.into();
    }
    e
}

/// Переписка заявки на сервере; `events` — свежие первыми.
fn talk(e: &Env, events: Vec<Value>) {
    e.world.edit(A, |t| t.life = events);
}

/// Программа, где карточку `A` поправил `patch`; `me` — имя пользователя. Заход берёт и открытые заявки.
fn board_of(name: &str, jobs: &Jobs, me: &str, patch: impl Fn(&mut Value)) -> Env {
    let settings = json!({"KnowledgeOpenTickets": true});
    let e = boot_cards(name, jobs, settings, true, Duration::from_secs(20), me, &|cards| patch(&mut cards[0]));
    talk(&e, vec![word(12, "10:05:00", me, "Проверьте, пожалуйста", true)]);
    e
}

/// Карточка `A` ждёт по своей колонке, заявитель — `creator`.
fn waiting(name: &str, jobs: &Jobs, creator: &str) -> Env {
    board_of(name, jobs, ME, |c| {
        c["Status"] = "Waiting".into();
        c["Creator"] = creator.into();
    })
}

/// Ход рукой: «ждём», а `until` — дней от сегодня.
fn hand(ours: bool, until: Option<i64>) -> Value {
    let now = ticketboard::clock::now();
    let mut turn = json!({"Ours": ours, "At": (now - chrono::Duration::days(3)).to_rfc3339()});
    if let Some(days) = until {
        turn["Until"] = (now.date_naive() + chrono::Duration::days(days)).to_string().into();
    }
    turn
}

/// Разбор заявки `A` в папке базы.
fn analysis(e: &Env, turn: &str) {
    let dir = e.base.join("answers");
    std::fs::create_dir_all(&dir).unwrap();
    common::window::write_that_day(&dir.join(format!("{A}.md")), &format!("# {A}\n\n**Суть.** Выдуманная.\n\n**Ход:** {turn}\n"));
}

/// Заход выгрузки от начала до конца: он читает файлы заявок и разборы и узнаёт, как меня зовут.
#[track_caller]
fn pass(e: &Env) {
    assert!(e.app.auto_export_now(), "проверка сама: заход начат");
    e.wait("конец захода", || !e.app.auto_sync_running() && !e.app.auto_export_running());
    e.wait("присланное разобрано", || true);
}

fn reminders(e: &Env, n: i32) -> Vec<i_slint_backend_testing::ElementHandle> {
    e.turn();
    look::named(e.w(), &format!("Напомнить: #{n}"))
}

/// Есть ли «Напомнить» у выбранной карточки `n`.
fn offers(e: &Env, n: i32) -> bool {
    !reminders(e, n).is_empty()
}

/// Нажать «Напомнить» (панель уже показывает карточку): форма на экране сразу.
#[track_caller]
fn press_reminder(e: &Env, n: i32) {
    let buttons = reminders(e, n);
    assert_eq!(buttons.len(), 1, "у ждущей карточки #{n} одна кнопка «Напомнить: #{n}»{}", e.dump());
    buttons[0].invoke_accessible_default_action();
    e.turn();
    assert!(e.is_open(), "«Напомнить» открывает форму сразу, не дожидаясь сервера{}", e.dump());
    // обход элементов создаёт форму и отдаёт ей клавиши, как первый кадр на экране
    let _ = look::inputs(e.w());
    e.turn();
}

#[track_caller]
fn remind(e: &Env, n: i32) {
    e.select(n);
    press_reminder(e, n);
}

fn text(e: &Env) -> String {
    e.w().get_reply_text().to_string()
}

fn the_reminder_is_there_only_for_a_card_that_waits(jobs: &Jobs) {
    type Patch = fn(&mut Value);
    let cases: [(&str, Patch, bool); 10] = [
        ("колонка «Ждёт ответа»", |c| c["Status"] = "Waiting".into(), true),
        ("ждём по статусу в Интрасервисе", |c| c["ExternalStatus"] = WAITS_NAME.into(), true),
        ("«ждём», отмечено рукой", |c| c["HandTurn"] = hand(false, None), true),
        ("ждём до дня впереди", |c| c["HandTurn"] = hand(false, Some(5)), true),
        ("день настал: пора вернуться («Мой ход»)", |c| c["HandTurn"] = hand(false, Some(0)), true),
        ("день прошёл", |c| c["HandTurn"] = hand(false, Some(-1)), true),
        ("в работе, о ходе ничего не известно («Мой ход»)", |_| {}, false),
        (
            "«мой ход» рукой поверх колонки «Ждёт ответа»",
            |c| {
                c["Status"] = "Waiting".into();
                c["HandTurn"] = hand(true, None);
            },
            false,
        ),
        ("«Готово»", |c| c["Status"] = "Done".into(), false),
        (
            "«Готово», а раньше рукой отмечали «ждём»",
            |c| {
                c["Status"] = "Done".into();
                c["HandTurn"] = hand(false, Some(-1));
            },
            false,
        ),
    ];
    let mut wrong = Vec::new();
    for (what, patch, want) in cases {
        let e = board_of("rem-there", jobs, ME, patch);
        e.select(A);
        assert!(e.w().get_can_reply(), "{what}: проверка сама: «Ответить…» есть");
        if offers(&e, A) != want {
            wrong.push(format!("{what}: кнопка {}", if want { "пропала" } else { "лишняя" }));
        }
        e.puts(0, what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn no_reminder_where_answers_are_not_allowed(jobs: &Jobs) {
    let e = waiting("rem-locked", jobs, ANNA);
    e.select(A);
    assert!(offers(&e, A), "у ждущей карточки «Напомнить» есть{}", e.dump());
    apply(&e, |s| allow(s, false));
    e.select(A);
    assert!(!offers(&e, A), "отвечать из программы выключили — нет и «Напомнить»");
    apply(&e, |s| allow(s, true));
    assert!(offers(&e, A), "включили — кнопка сразу, без щелчка по карточке");
    e.app.use_client(None);
    e.select(B);
    e.select(A);
    assert!(!offers(&e, A), "пароля нет");
    let foreign = boot_cards("rem-foreign", jobs, json!({}), false, Duration::from_secs(20), ME, &|c| c[0]["Status"] = "Waiting".into());
    foreign.select(A);
    assert!(!offers(&foreign, A), "доска только для чтения");
    let plain = boot_cards("rem-plain", jobs, json!({}), true, Duration::from_secs(20), ME, &|c| c[2]["Status"] = "Waiting".into());
    plain.w().invoke_select(key(PLAIN).into());
    plain.turn();
    assert_eq!(look::texts_starting(plain.w(), "Напомнить"), Vec::<String>::new(), "у карточки без номера напоминать некому");
}

fn the_reminder_comes_and_goes_with_the_hand_turn(jobs: &Jobs) {
    let e = boot("rem-hand", jobs, json!({"BoardByTurn": true}));
    e.select(A);
    assert!(!offers(&e, A), "проверка сама: ход мой — кнопки нет");
    e.w().invoke_shift(1); // в «Ждём»
    e.turn();
    assert!(offers(&e, A), "назвали «ждём» — кнопка сразу, без щелчка по карточке{}", e.dump());
    e.w().invoke_shift(-1);
    e.turn();
    assert!(!offers(&e, A), "вернули в «Мой ход» — кнопки нет");
    e.puts(0, "переносы по ходу");
}

fn the_reminder_follows_what_a_pass_and_the_panel_learn(jobs: &Jobs) {
    let e = board_of("rem-follows", jobs, ME, |c| c["Creator"] = ANNA.into());
    e.select(A);
    assert!(!offers(&e, A), "проверка сама: до захода о ходе ничего не известно");
    pass(&e);
    assert_eq!(e.card(A).mark.as_str(), "молчат 12 д", "проверка сама: заход поставил отметку");
    assert!(offers(&e, A), "заход узнал, что молчат, — кнопка у выбранной карточки сразу{}", e.dump());
    // заявитель ответил — это видит панель
    talk(&e, vec![word(0, "00:00:01", ANNA, "Уже печатает", true), word(12, "10:05:00", ME, "Проверьте", true)]);
    e.read_panel();
    e.wait("проверка сама: панель услышала ответ", || e.card(A).mark.as_str() == "ваш ход");
    assert!(!offers(&e, A), "ход стал моим — кнопки нет{}", e.dump());
}

/// Фраза в форме — сразу, курсор в конце, остальное — как у новой формы; прочитанная заявка ничего из этого не меняет.
fn the_reminder_opens_the_form_with_the_phrase_and_the_caret_at_its_end(jobs: &Jobs) {
    let e = waiting("rem-open", jobs, ANNA);
    e.select(A);
    e.world.hold("GET");
    press_reminder(&e, A);
    assert_eq!(text(&e), ASK_ANNA, "фраза в форме, пока заявка ещё читается{}", e.dump());
    press(e.w().window(), "!", false);
    assert_eq!(text(&e), format!("{ASK_ANNA}!"), "курсор — в конце фразы");
    e.world.release();
    e.loaded();
    press(e.w().window(), "!", false);
    assert_eq!(text(&e), format!("{ASK_ANNA}!!"), "прочитали — ни текст, ни курсор не тронуты");
    let r = e.r();
    assert_eq!((r.heading.as_str(), r.internal, r.chosen), ("Ответ в заявку #702180", false, -1), "заявителю, статус не меняется");
    assert_eq!((r.button.as_str(), r.enabled), ("Отправить заявителю", true));
    e.puts(0, "фразу вписала программа — отправляет только человек");
}

fn the_reminder_asks_the_server_what_reply_asks(jobs: &Jobs) {
    let asked = |name: &str, reminder: bool| -> Vec<String> {
        let e = waiting(name, jobs, ANNA);
        e.select(A);
        assert!(offers(&e, A), "у ждущей карточки «Напомнить» есть{}", e.dump());
        let before = e.paths().len();
        if reminder {
            press_reminder(&e, A);
        } else {
            e.press_reply(A);
        }
        e.loaded();
        e.puts(0, name); // и круг до сервера: всё отправленное дошло
        let mut paths = e.paths()[before..].to_vec();
        paths.retain(|p| !p.starts_with("/api/fence"));
        paths.sort();
        paths
    };
    assert_eq!(asked("rem-asks", true), asked("rem-asks-reply", false), "«Напомнить» спрашивает то же, что «Ответить…», и не больше");
}

fn the_reminder_goes_only_by_the_button_of_the_form(jobs: &Jobs) {
    let e = waiting("rem-send", jobs, ANNA);
    e.select(A);
    press_reminder(&e, A);
    e.loaded();
    e.puts(0, "открыли — ничего не ушло");
    let stamp = changed(&e, A);
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "нажали кнопку формы"), [(path(A), words(ASK_ANNA, &stamp))], "уходит фраза заявителю, без статуса");
}

/// Обход молчащих (1.23.0): ответили — «Напомнить» ушла, а «Следующая молчащая» осталась и ведёт дальше; отправляет по-прежнему только кнопка формы.
fn after_a_reminder_the_next_silent_one_is_a_click_away(jobs: &Jobs) {
    let e = waiting("rem-walk", jobs, ANNA);
    e.world.edit(B, |t| t.life = vec![word(9, "10:05:00", ME, "Проверьте", true)]);
    pass(&e);
    let marks = [A, B].map(|n| e.card(n).mark.to_string());
    assert_eq!(marks, ["молчат 12 д", "молчат 9 д"], "проверка сама: обе молчат");
    e.select(A);
    let next = || {
        e.turn();
        e.w().get_next_silent()
    };
    assert_eq!(next(), 1);
    press_reminder(&e, A);
    e.loaded();
    e.send();
    e.sent();
    e.wait("заявка перечитана", || e.card(A).mark.as_str() != "молчат 12 д");
    assert_eq!(next(), 1, "ответили — обход идёт дальше");
    let button = look::named(e.w(), "Следующая молчащая, ещё 1");
    assert_eq!(button.len(), 1, "кнопка на экране{}", e.dump());
    button[0].invoke_accessible_default_action();
    e.turn();
    assert_eq!(e.w().get_selected_key(), key(B).as_str(), "открыта следующая");
    assert!(offers(&e, B) && !e.is_open(), "напомнить ей — снова своим нажатием");
    assert_eq!(next(), 0, "других нет");
    e.puts(1, "ушло одно, то, что отправил человек");
}

/// Ответ закрыл молчавшую заявку, или её отложили до дня: она пройдена, и обход идёт дальше — и с карточки в «Готово», где строки «Ход» нет.
fn the_walk_goes_on_from_a_closed_and_from_a_put_off_card(jobs: &Jobs) {
    let silent = |name: &str| {
        let e = waiting(name, jobs, ANNA);
        e.world.edit(B, |t| t.life = vec![word(9, "10:05:00", ME, "Проверьте", true)]);
        pass(&e);
        e.select(A);
        e.turn();
        assert_eq!(e.w().get_next_silent(), 1, "проверка сама");
        e
    };
    let goes_on = |e: &Env, what: &str| {
        e.turn();
        let button = look::named(e.w(), "Следующая молчащая, ещё 1");
        assert_eq!(button.len(), 1, "{what}: кнопка на экране{}", e.dump());
        button[0].invoke_accessible_default_action();
        e.turn();
        assert_eq!(e.w().get_selected_key(), key(B).as_str(), "{what}");
    };
    let e = silent("rem-walk-done");
    e.open(A);
    e.loaded();
    e.write(WORDS);
    e.choose("Выполнена");
    e.send();
    e.sent();
    e.puts(1, "ответ — один");
    assert_eq!(e.column(A), 3, "проверка сама: карточка в «Готово»");
    goes_on(&e, "ответили и закрыли");

    let e = silent("rem-walk-off");
    let day = ticketboard::clock::now().date_naive() + chrono::Days::new(5);
    let said = e.w().global::<ticketboard::CardTurn>().invoke_put_off(day.format("%d.%m").to_string().into());
    assert_eq!(said, "", "проверка сама: отложили");
    goes_on(&e, "отложили до дня");
}

/// «Перезапустить» после обновления (1.22.0) закрывает программу, а черновики живут до выхода: сначала сказать.
fn a_restart_warns_of_an_unsent_answer(jobs: &Jobs) {
    let sum = "b49f425a7e1f9cff3856329ada223f2f9d368f15a00cf48df16ca95986137fe8";
    let site = "https://github.com/Ignatii1/TechSupportTicketManager/releases";
    let answer = format!(
        r#"{{"tag_name":"v999.0.0","html_url":"{site}/tag/v999.0.0","assets":[{{"name":"TicketBoard.exe","size":3,"digest":"sha256:{sum}","browser_download_url":"{site}/download/v999.0.0/TicketBoard.exe"}}]}}"#
    );
    let (url, _seen) = common::serve_paths(move |path| {
        if path.contains("/download/") { common::Reply::new(200, "application/octet-stream", "bye") } else { common::Reply::json(&answer) }
    });
    let url = url.trim_end_matches('/');
    let ready = |name: &str| {
        let e = boot(name, jobs, json!({"CheckUpdates": true}));
        let exe = e.dir.join("TicketBoard.exe");
        std::fs::write(&exe, "прежняя").unwrap();
        e.app.use_update_api(url);
        e.app.use_update_site(url, &exe);
        e.app.ask_updates_at(ticketboard::clock::now());
        e.wait("предложена", || e.w().get_update_action() == "Обновить");
        e.w().invoke_update_go();
        e.wait("на месте", || e.w().get_update_ready());
        (e, exe)
    };
    let (e, exe) = ready("restart-plain");
    e.w().invoke_update_go();
    assert_eq!(e.app.restart(), Some(exe), "терять нечего — сразу");

    let (e, exe) = ready("restart-draft");
    written(&e, A, WORDS);
    e.w().invoke_reply_close();
    e.turn();
    e.w().invoke_update_go();
    assert_eq!(e.app.restart(), None, "есть черновик — сначала сказано");
    assert_eq!(e.w().get_update_words(), "Есть неотправленный ответ — при перезапуске он пропадёт");
    assert_eq!(e.w().get_update_action(), "Всё равно перезапустить");
    e.w().invoke_update_go();
    assert_eq!(e.app.restart(), Some(exe));

    let (e, _) = ready("restart-form");
    written(&e, A, WORDS);
    e.w().invoke_update_go();
    assert_eq!(e.app.restart(), None, "форма со словами открыта");
    e.puts(0, "ни один ответ сам не ушёл");
}

/// К кому обращаться, когда разбор никого не назвал: заявитель по «Фамилия Имя Отчество», кроме самого пользователя.
fn the_requester_is_addressed_by_name(jobs: &Jobs) {
    let cases: [(&str, &str, &str, Option<Value>); 5] = [
        ("заявитель с отчеством", ANNA, ASK_ANNA, None),
        ("заявитель двумя словами", "Заявкина Анна", ASK, None),
        ("заявителя на карточке нет", "", ASK, None),
        ("«ждём» рукой: имени в отметке нет", ANNA, ASK_ANNA, Some(hand(false, Some(5)))),
        ("пора вернуться: имени в отметке нет", ANNA, ASK_ANNA, Some(hand(false, Some(-1)))),
    ];
    let mut wrong = Vec::new();
    for (what, creator, want, turn) in cases {
        let e = board_of("rem-requester", jobs, ME, |c| {
            c["Status"] = "Waiting".into();
            if !creator.is_empty() {
                c["Creator"] = creator.into();
            }
            if let Some(turn) = &turn {
                c["HandTurn"] = turn.clone();
            }
        });
        remind(&e, A);
        same(&mut wrong, what, text(&e), want);
    }
    // отметка «молчат» — от захода
    let e = waiting("rem-silent", jobs, ANNA);
    pass(&e);
    assert_eq!(e.card(A).mark.as_str(), "молчат 12 д", "проверка сама: молчат");
    remind(&e, A);
    same(&mut wrong, "молчат", text(&e), ASK_ANNA);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn same(wrong: &mut Vec<String>, what: &str, got: String, want: &str) {
    if got != want {
        wrong.push(format!("{what}: вышло «{got}», ждали «{want}»"));
    }
}

fn the_user_is_not_addressed_as_the_requester(jobs: &Jobs) {
    const SELF: &str = "Новиков Пётр Ильич";
    let e = board_of("rem-self", jobs, SELF, |c| {
        c["Status"] = "Waiting".into();
        c["Creator"] = "новиков  пётр ильич".into(); // тот же человек, записанный иначе
        c["Executors"] = OLGA.into();
    });
    pass(&e);
    remind(&e, A);
    assert_eq!(text(&e), ASK, "сам себе по имени не пишет");
}

/// Случай: что, кого назвал разбор, исполнители, кто писал, читала ли панель, чего ждали.
type Named = (&'static str, &'static str, &'static str, &'static [&'static str], bool, &'static str);

/// Разбор назвал, кого ждём: ищем среди заявителя, исполнителей и тех, кто писал в прочитанной переписке, — по «Фамилия И.О.» или
/// по фамилии. Нет такого, нашлись двое или имя не по форме — без имени: чужим именем не называем.
fn the_one_the_mark_names_is_addressed(jobs: &Jobs) {
    const INNA: &str = "Кузнецова Инна Олеговна";
    const OKSANA: &str = "Кузнецова Оксана Павловна";
    const ASK_OLGA: &str = "Добрый день, Ольга! Подскажите, пожалуйста, есть ли новости по заявке?";
    // (что, кого назвал разбор, исполнители, кто писал в переписке, читала ли её панель, ждали)
    let cases: [Named; 11] = [
        ("исполнитель по «Фамилия И.О.»", "Кузнецова О.П.", OLGA, &[], false, ASK_OLGA),
        ("исполнитель по фамилии", "Кузнецова", OLGA, &[], false, ASK_OLGA),
        ("второй из исполнителей", "Кузнецова О.П.", "Сидоров Семён Ильич, Кузнецова Ольга Петровна", &[], false, ASK_OLGA),
        ("заявитель", "Заявкина А.П.", OLGA, &[], false, ASK_ANNA),
        ("писал в прочитанной переписке", "Кузнецова О.П.", ME, &[OLGA], true, ASK_OLGA),
        ("писал, да переписку не читали", "Кузнецова О.П.", ME, &[OLGA], false, ASK),
        ("исполнитель и писал — один человек", "Кузнецова", OLGA, &[OLGA], true, ASK_OLGA),
        ("две фамилии одинаковы", "Кузнецова", OLGA, &[INNA], true, ASK),
        ("и «Фамилия И.О.» одинаковы", "Кузнецова О.П.", OLGA, &[OKSANA], true, ASK),
        ("такого в заявке нет", "Травина Т.А.", OLGA, &[], false, ASK),
        ("найден, да имя не по форме", "Сидоров С.", "Сидоров Семён", &[], false, ASK),
    ];
    let mut wrong = Vec::new();
    for (what, who, executors, wrote, read, want) in cases {
        let e = board_of("rem-named", jobs, ME, |c| {
            c["Creator"] = ANNA.into();
            c["Executors"] = executors.into();
        });
        let mut life: Vec<Value> = wrote.iter().map(|w| word(13, "09:00:00", w, "Смотрю", false)).collect();
        life.push(word(12, "10:05:00", ME, "Проверьте", true));
        talk(&e, life);
        analysis(&e, &format!("{who} — проверить лоток"));
        pass(&e);
        e.select(A);
        assert!(e.card(A).mark.contains(who), "{what}: проверка сама: отметка называет «{who}», а на карточке «{}»", e.card(A).mark);
        if read {
            e.read_panel();
        }
        remind(&e, A);
        same(&mut wrong, what, text(&e), want);
        e.puts(0, what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Кого назвал разбор, ждали до дня, и он настал: в отметке «пора вернуться» имени нет, а ждали его — его и спросить.
fn on_the_day_the_one_we_waited_for_is_addressed(jobs: &Jobs) {
    let e = board_of("rem-due", jobs, ME, |c| {
        c["Creator"] = ANNA.into();
        c["Executors"] = OLGA.into();
        c["HandTurn"] = hand(false, Some(-1));
    });
    let life = vec![word(12, "10:05:00", ME, "Проверьте", true), word(13, "09:00:00", ANNA, "Не печатает", true)];
    talk(&e, life);
    let named = (ticketboard::clock::now().date_naive() - chrono::Days::new(10)).format("%d.%m.%Y");
    analysis(&e, &format!("Кузнецова О.П. — проверить лоток ({named})"));
    pass(&e);
    assert_eq!(e.card(A).mark.as_str(), "пора вернуться", "проверка сама: день настал");
    remind(&e, A);
    assert_eq!(text(&e), "Добрый день, Ольга! Подскажите, пожалуйста, есть ли новости по заявке?");
}

/// Случай: что, заявитель, переписка, был ли заход, читала ли панель, чего ждали.
type Today = (&'static str, &'static str, Vec<Value>, bool, bool, &'static str);

/// Сегодня пользователь уже писал в заявке (открыто или внутренне) — без приветствия.
fn no_second_hello_on_the_same_day(jobs: &Jobs) {
    let earlier = || word(12, "10:05:00", ME, "Проверьте", true);
    let today = |who: &str, text: &str, public: bool| word(0, "00:00:01", who, text, public);
    // (что, заявитель, переписка свежими вперёд, заход был, панель читала, ждали)
    let cases: [Today; 9] = [
        ("открыто писал сегодня", ANNA, vec![today(ME, "Жду", true), earlier()], true, true, AGAIN_ANNA),
        ("внутренне писал сегодня", ANNA, vec![today(ME, "Жду", false), earlier()], true, true, AGAIN_ANNA),
        ("сегодня и без имени", "Заявкина Анна", vec![today(ME, "Жду", true), earlier()], true, true, AGAIN),
        ("писал вчера под полночь", ANNA, vec![word(1, "23:59:59", ME, "Жду", true), earlier()], true, true, ASK_ANNA),
        ("сегодня писал исполнитель", ANNA, vec![today(OLGA, "Смотрю", true), earlier()], true, true, ASK_ANNA),
        ("сегодня только смена статуса", ANNA, vec![today(ME, "", true), earlier()], true, true, ASK_ANNA),
        ("переписку не читали", ANNA, vec![today(ME, "Жду", true), earlier()], true, false, ASK_ANNA),
        ("как меня зовут, неизвестно", ANNA, vec![today(ME, "Жду", true), earlier()], false, true, ASK_ANNA),
        ("переписка пуста", ANNA, Vec::new(), true, false, ASK_ANNA),
    ];
    let mut wrong = Vec::new();
    for (what, creator, life, passed, read, want) in cases {
        let e = board_of("rem-today", jobs, ME, |c| {
            c["Status"] = "Waiting".into();
            c["Creator"] = creator.into();
            c["Executors"] = OLGA.into();
        });
        talk(&e, life);
        if passed {
            pass(&e);
        }
        e.select(A);
        if read {
            e.read_panel();
        }
        remind(&e, A);
        same(&mut wrong, what, text(&e), want);
        e.loaded();
        same(&mut wrong, &format!("{what}, заявка прочитана"), text(&e), want);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn a_draft_with_words_is_not_replaced(jobs: &Jobs) {
    let e = waiting("rem-draft", jobs, ANNA);
    written(&e, A, WORDS);
    e.w().invoke_reply_internal(true);
    e.choose("Выполнена");
    e.w().invoke_reply_close();
    remind(&e, A);
    assert_eq!(text(&e), WORDS, "черновик не тронут");
    e.loaded();
    assert_eq!((text(&e).as_str(), e.r().internal), (WORDS, true));
    assert_eq!(e.r().button, "Отправить сотрудникам и сменить статус на «Выполнена»", "черновик — весь, как у «Ответить…»");
    e.puts(0, "черновик");
}

fn an_open_form_is_left_as_it_is(jobs: &Jobs) {
    let e = waiting("rem-opened", jobs, ANNA);
    e.open(A);
    press_reminder(&e, A);
    assert_eq!(text(&e), "", "форма этой заявки уже открыта, пустая, — фраза в неё не вписывается");
    e.write(WORDS);
    press_reminder(&e, A);
    assert_eq!(text(&e), WORDS, "и набранное не тронуто");
    e.puts(0, "форма открыта");
}

fn an_answer_on_its_way_is_shown_locked_not_replaced(jobs: &Jobs) {
    let e = waiting("rem-way", jobs, ANNA);
    written(&e, A, WORDS);
    sending(&e);
    e.w().invoke_reply_close();
    remind(&e, A);
    assert_eq!((text(&e).as_str(), e.r().busy), (WORDS, true), "та же запертая форма с тем, что уходит{}", e.dump());
    e.world.release();
    e.sent();
    e.puts(1, "одна запись");
}

/// Фразу, которую никто не менял, программа черновиком не считает, как бы форму ни закрыли.
fn the_untouched_phrase_is_not_a_draft(jobs: &Jobs) {
    type Close = fn(&Env);
    let ways: [(&str, Close); 5] = [
        ("«Закрыть»", |e| e.w().invoke_reply_close()),
        ("Esc", |e| press(e.w().window(), Key::Escape, false)),
        ("другая карточка", |e| e.select(B)),
        ("отвечать выключили", |e| {
            apply(e, |s| allow(s, false));
            apply(e, |s| allow(s, true));
        }),
        ("закрыли, пока заявка сверялась", |e| {
            checking(e);
            e.w().invoke_reply_close();
            e.world.release();
        }),
    ];
    let mut wrong = Vec::new();
    for (what, close) in ways {
        let e = waiting("rem-kept", jobs, ANNA);
        remind(&e, A);
        e.loaded();
        same(&mut wrong, what, text(&e), ASK_ANNA);
        close(&e);
        e.turn();
        assert!(!e.is_open(), "{what}: проверка сама: форма закрылась");
        e.select(A);
        if e.w().get_reply_draft() {
            wrong.push(format!("{what}: у «Ответить…» отметка «черновик»"));
        }
        e.open(A);
        same(&mut wrong, &format!("{what}, потом «Ответить…»"), text(&e), "");
        e.w().invoke_reply_close();
        remind(&e, A);
        same(&mut wrong, &format!("{what}, потом снова «Напомнить»"), text(&e), ASK_ANNA);
        e.puts(0, what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Фразу отправляли и не вышло, когда форму уже закрыли: сказано вопросом, а черновиком фраза всё равно не становится.
fn the_untouched_phrase_refused_after_closing_is_not_a_draft(jobs: &Jobs) {
    let e = waiting("rem-refused", jobs, ANNA);
    remind(&e, A);
    e.loaded();
    e.world.answers(Put::Refuse(403, "Нет прав"));
    sending(&e);
    e.w().invoke_reply_close();
    e.world.release();
    e.told("Не отправлено");
    close_dialog(&e);
    e.open(A);
    assert_eq!(text(&e), "", "следующее «Ответить…» — пустое");
    e.puts(1, "одна попытка");
}

fn a_changed_phrase_is_a_draft(jobs: &Jobs) {
    let e = waiting("rem-changed", jobs, ANNA);
    remind(&e, A);
    e.loaded();
    press(e.w().window(), "!", false);
    let mine = format!("{ASK_ANNA}!");
    assert_eq!(text(&e), mine, "проверка сама: дописали в конец");
    e.w().invoke_reply_close();
    e.select(A);
    assert!(e.w().get_reply_draft(), "поправленная фраза — черновик");
    e.open(A);
    assert_eq!(text(&e), mine, "и «Ответить…» открывает его");
    e.w().invoke_reply_close();
    remind(&e, A);
    assert_eq!(text(&e), mine, "и «Напомнить» фразой его не заменяет");
    // стёрли всё — черновика нет, фраза снова своя
    e.write("");
    e.w().invoke_reply_close();
    remind(&e, A);
    assert_eq!(text(&e), ASK_ANNA, "стёртый черновик — пустой");
    e.puts(0, "черновики");
}

/// Статус, выбранный человеком, — черновик, как и без фразы; сама нетронутая фраза в него не идёт. Черновик из одного статуса слов не
/// держит: «Напомнить» вписывает фразу, а статус оставляет.
fn a_chosen_status_is_kept_without_the_untouched_phrase(jobs: &Jobs) {
    let e = waiting("rem-status", jobs, ANNA);
    remind(&e, A);
    e.loaded();
    e.choose("Выполнена");
    e.w().invoke_reply_close();
    e.open(A);
    assert_eq!((text(&e).as_str(), e.r().button.as_str()), ("", "Сменить статус на «Выполнена»"), "статус цел, фразы нет");
    e.w().invoke_reply_close();
    remind(&e, A);
    e.loaded();
    assert_eq!(text(&e), ASK_ANNA, "черновик без слов — пустой: фраза вписана");
    assert_eq!(e.r().button, "Отправить заявителю и сменить статус на «Выполнена»", "а выбранный статус не потерян");
    e.puts(0, "черновик со статусом");
}

/// В самом узком окне (панель 380): «Напомнить» — под строкой «Ход», где и сказано, что молчат, ни на что не налезает и нажимается мышью.
fn the_reminder_fits_the_narrowest_panel(jobs: &Jobs) {
    let e = waiting("rem-narrow", jobs, ANNA);
    talk(&e, vec![word(12, "10:05:00", ME, "Проверьте", true), word(13, "10:05:00", ANNA, "", true)]);
    written(&e, A, WORDS);
    e.w().invoke_reply_close();
    for (width, height) in [(960, 1400), (1280, 1400), (1920, 1400)] {
        e.w().window().set_size(slint::PhysicalSize::new(width, height));
        e.select(B);
        e.select(A);
        e.read_panel();
        let w = e.w();
        let panel = look::place(w, "Заявка", look::Role::Complementary);
        let button = look::place(w, "Напомнить: #702180", look::Role::Button);
        let turn = look::rect(&look::named(w, "Ход: Ждём")[0]);
        let next = look::place(w, "Добавлена", look::Role::Text);
        assert!(button.x >= panel.x && button.right() <= panel.right() + 0.5, "{width}: внутри панели: {button:?}, {panel:?}");
        assert!(button.w >= 60.0 && button.h >= 20.0, "{width}: кнопка читается: {button:?}");
        let under = button.y >= turn.bottom() && button.bottom() <= next.y;
        assert!(under, "{width}: под «Ходом» и над «Добавлена»: {turn:?}, {button:?}, {next:?}");
        for (text, r) in look::placed_in(w, panel).into_iter().filter(|(text, _)| !text.contains("Напомнить")) {
            assert!(!button.overlaps(&r), "{width}: «Напомнить» {button:?} налезла на «{text}» {r:?}");
        }
    }
    // рядом — «Следующая молчащая» с двузначным числом: обе в панели и не одна на другой
    for width in [960, 1280, 1920] {
        e.w().window().set_size(slint::PhysicalSize::new(width, 1400));
        e.w().set_next_silent(88);
        e.turn();
        let panel = look::place(e.w(), "Заявка", look::Role::Complementary);
        let [remind, next] = ["Напомнить: #702180", "Следующая молчащая, ещё 88"].map(|name| look::place(e.w(), name, look::Role::Button));
        assert!(remind.right() <= next.x && next.right() <= panel.right() + 0.5, "{width}: {remind:?} {next:?} {panel:?}");
        assert!((remind.y - next.y).abs() < 0.5, "{width}: в один ряд");
    }
    let (x, y) = look::place(e.w(), "Напомнить: #702180", look::Role::Button).centre();
    look::click_at(e.w().window(), x, y);
    e.turn();
    assert!(e.is_open(), "щелчок мышью открывает форму");
    assert_eq!(text(&e), WORDS, "с черновиком");
    e.puts(0, "щелчки");
}

// =====================================================================================================================
// Свои фразы (1.18.0): ряд кнопок над текстом. Нажатие только вписывает слова в поле; отправляет человек, своей кнопкой
// =====================================================================================================================

const CHECK: &str = "Готово, проверьте, пожалуйста.";
const WAIT_YOU: &str = "Спасибо! Жду вашего ответа.";
const USUAL_NAMES: [&str; 6] = ["Напомнить", "Закрываем?", "Проверьте", "Смотрю", "Пришлите", "Жду"];
const HI_ANNA: &str = "Добрый день, Анна! ";
const HI: &str = "Добрый день! ";

/// Кнопки фраз на экране, по строкам слева направо: (имя после «Фраза: », кнопка).
fn phrase_buttons(e: &Env) -> Vec<(String, i_slint_backend_testing::ElementHandle)> {
    e.turn();
    let _ = look::inputs(e.w());
    e.turn();
    let mut found: Vec<(look::Rect, String, i_slint_backend_testing::ElementHandle)> = Vec::new();
    for b in i_slint_backend_testing::ElementQuery::from_root(e.w()).match_accessible_role(look::Role::Button).find_all() {
        let Some(name) = b.accessible_label().and_then(|l| l.strip_prefix("Фраза: ").map(String::from)) else { continue };
        let r = look::rect(&b);
        if !found.iter().any(|(o, n, _)| *n == name && (o.x, o.y) == (r.x, r.y)) {
            found.push((r, name, b));
        }
    }
    found.sort_by(|a, b| a.0.y.total_cmp(&b.0.y).then(a.0.x.total_cmp(&b.0.x)));
    found.into_iter().map(|(_, name, b)| (name, b)).collect()
}

fn phrase_names(e: &Env) -> Vec<String> {
    phrase_buttons(e).into_iter().map(|(name, _)| name).collect()
}

/// Нажать фразу — как чтец экрана.
#[track_caller]
fn phrase(e: &Env, name: &str) {
    let all = phrase_buttons(e);
    let found = all.iter().find(|(n, _)| n == name);
    let (_, button) = found.unwrap_or_else(|| panic!("в форме нет «Фраза: {name}»: {:?}{}", phrase_names(e), e.dump()));
    button.invoke_accessible_default_action();
    e.turn();
    let _ = look::inputs(e.w());
    e.turn();
}

/// Свои фразы в настройках программы.
fn own(phrases: &[(&str, &str)]) -> Value {
    Value::from(phrases.iter().map(|(name, words)| json!({"Name": name, "Text": words})).collect::<Vec<_>>())
}

/// Открытая форма `A`, заход был (программа знает, как меня зовут), заявитель — `creator`; `events` — переписка свежими вперёд.
#[track_caller]
fn greeting(name: &str, jobs: &Jobs, me: &str, creator: &str, events: Vec<Value>) -> Env {
    let e = board_of(name, jobs, me, |c| {
        if !creator.is_empty() {
            c["Creator"] = creator.into();
        }
    });
    talk(&e, events);
    pass(&e);
    e.open(A);
    e
}

fn the_row_is_there_and_a_press_sends_nothing(jobs: &Jobs) {
    let e = boot("phr-row", jobs, json!({}));
    e.open(A);
    assert_eq!(phrase_names(&e), USUAL_NAMES, "в форме — обычные фразы по порядку{}", e.dump());
    let field = look::rect(&look::named(e.w(), "Текст ответа")[0]);
    let segment = look::rect(&look::named(e.w(), "только сотрудники")[0]);
    for (name, button) in phrase_buttons(&e) {
        let r = look::rect(&button);
        assert!(r.y >= segment.bottom() && r.bottom() <= field.y, "«{name}» между «Увидит…» и полем: {segment:?} {r:?} {field:?}");
    }
    e.puts(0, "открыли"); // и круг до сервера: всё отправленное дошло
    let before = e.paths();
    for name in USUAL_NAMES {
        phrase(&e, name);
    }
    assert!(text(&e).contains(CHECK) && text(&e).contains(WAIT_YOU), "проверка сама: фразы в поле: «{}»", text(&e));
    assert!(e.is_open() && !e.r().busy, "форма на экране, ничего не уходит{}", e.dump());
    e.puts(0, "нажатие фразы ничего не отправляет");
    assert_eq!(e.paths(), before, "и ничего не спрашивает");
}

fn a_press_greets_and_the_words_go_only_by_the_button(jobs: &Jobs) {
    let e = greeting("phr-send", jobs, ME, ANNA, vec![word(12, "10:05:00", ANNA, "Не печатает", true)]);
    let stamp = changed(&e, A);
    assert!(!e.r().enabled, "проверка сама: отправлять пока нечего");
    phrase(&e, "Проверьте");
    let want = format!("{HI_ANNA}{CHECK}");
    assert_eq!(text(&e), want, "пустое поле: приветствие и фраза{}", e.dump());
    assert_eq!((e.r().button.as_str(), e.r().enabled), ("Отправить заявителю", true), "кнопка отправки видит эти слова");
    e.puts(0, "само ничего не ушло");
    e.send();
    e.sent();
    assert_eq!(e.puts(1, "нажали «Отправить»"), [(path(A), words(&want, &stamp))], "уходит то, что встало в поле");
}

/// Случай: что, заявитель, переписка свежими вперёд, чего ждали перед фразой.
type Greeted = (&'static str, &'static str, Vec<Value>, &'static str);

fn who_is_greeted_by_name(jobs: &Jobs) {
    const HI_OLGA: &str = "Добрый день, Ольга! ";
    let by = |who: &str, words: &str| word(12, "10:05:00", who, words, true);
    let older = |who: &str| word(13, "10:05:00", who, "Раньше", true);
    let approval = "Пользователь Кузнецова Ольга Петровна согласовал заявку.";
    let cases: [Greeted; 11] = [
        ("писал исполнитель — его", ANNA, vec![by(OLGA, "Смотрю"), older(ANNA)], HI_OLGA),
        ("писал заявитель", ANNA, vec![by(ANNA, "Не печатает"), older(OLGA)], HI_ANNA),
        ("внутренняя запись — не в счёт", ANNA, vec![word(12, "10:05:00", OLGA, "Смотрю", false), older(ANNA)], HI_ANNA),
        ("смена статуса без слов — не в счёт", ANNA, vec![by(OLGA, ""), older(ANNA)], HI_ANNA),
        ("запись робота — не в счёт", ANNA, vec![by("IntraService", "Заявка просрочена"), older(OLGA)], HI_OLGA),
        ("согласование — не в счёт", ANNA, vec![by(OLGA, approval), older(ANNA)], HI_ANNA),
        ("мои слова — не в счёт", ANNA, vec![by(ME, "Проверьте"), older(OLGA)], HI_OLGA),
        ("писал только я — заявителя", ANNA, vec![by(ME, "Проверьте")], HI_ANNA),
        ("переписка пуста — заявителя", ANNA, Vec::new(), HI_ANNA),
        ("у писавшего имя не по форме — без имени, а не заявителя", ANNA, vec![by("Кузнецова Ольга", "Смотрю"), older(ANNA)], HI),
        ("у заявителя имя не по форме", "Заявкина Анна", vec![by(ME, "Проверьте")], HI),
    ];
    let mut wrong = Vec::new();
    for (what, creator, events, hi) in cases {
        let e = greeting("phr-whom", jobs, ME, creator, events);
        phrase(&e, "Проверьте");
        same(&mut wrong, what, text(&e), &format!("{hi}{CHECK}"));
        e.puts(0, what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn the_user_himself_is_not_greeted(jobs: &Jobs) {
    const SELF: &str = "Новиков Пётр Ильич";
    let mine = || word(12, "10:05:00", "новиков  пётр ильич", "Проверьте", true);
    let older = word(13, "10:05:00", OLGA, "Смотрю", true);
    let mut wrong = Vec::new();
    for (what, events, want) in [
        ("заявитель — я сам", vec![mine()], format!("{HI}{CHECK}")),
        ("мои слова, записанные иначе, — не в счёт", vec![mine(), older], format!("Добрый день, Ольга! {CHECK}")),
    ] {
        let e = greeting("phr-self", jobs, SELF, SELF, events);
        phrase(&e, "Проверьте");
        same(&mut wrong, what, text(&e), &want);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// До первого захода программа не знает, как меня зовут: последним мог писать я сам — здоровается без имени.
fn before_the_first_pass_nobody_is_named(jobs: &Jobs) {
    let e = board_of("phr-early", jobs, ME, |c| c["Creator"] = ANNA.into());
    talk(&e, vec![word(12, "10:05:00", ME, "Проверьте", true), word(13, "10:05:00", ANNA, "Не печатает", true)]);
    e.open(A);
    e.loaded();
    phrase(&e, "Проверьте");
    assert_eq!(text(&e), format!("{HI}{CHECK}"));
}

fn no_second_hello_from_a_phrase(jobs: &Jobs) {
    let earlier = || word(12, "10:05:00", ANNA, "Не печатает", true);
    let today = |who: &str, words: &str, public: bool| word(0, "00:00:01", who, words, public);
    let bare = CHECK.to_string();
    let hi = format!("{HI_ANNA}{CHECK}");
    let cases = [
        ("открыто писал сегодня", vec![today(ME, "Жду", true), earlier()], bare.clone()),
        ("внутренне писал сегодня", vec![today(ME, "Жду", false), earlier()], bare),
        ("писал вчера под полночь", vec![word(1, "23:59:59", ME, "Жду", true), earlier()], hi.clone()),
        ("сегодня только смена статуса", vec![today(ME, "", true), earlier()], hi.clone()),
        ("сегодня писал заявитель", vec![today(ANNA, "Жду", true), earlier()], hi),
    ];
    let mut wrong = Vec::new();
    for (what, events, want) in cases {
        let e = greeting("phr-today", jobs, ME, ANNA, events);
        phrase(&e, "Проверьте");
        same(&mut wrong, what, text(&e), &want);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// «Только сотрудники» — без приветствия; переключили после нажатия — в поле ничего не меняется.
fn the_staff_is_not_greeted_and_switching_changes_nothing(jobs: &Jobs) {
    let e = greeting("phr-staff", jobs, ME, ANNA, vec![word(12, "10:05:00", ANNA, "Не печатает", true)]);
    e.w().invoke_reply_internal(true);
    phrase(&e, "Проверьте");
    assert_eq!(text(&e), CHECK, "сотрудникам — без приветствия{}", e.dump());
    e.w().invoke_reply_internal(false);
    assert_eq!(text(&e), CHECK, "переключили на заявителя — приветствие не дописывается");
    e.write("");
    phrase(&e, "Проверьте");
    let greeted = format!("{HI_ANNA}{CHECK}");
    assert_eq!(text(&e), greeted, "заявителю в пустое поле — с приветствием");
    e.w().invoke_reply_internal(true);
    assert_eq!(text(&e), greeted, "переключили на сотрудников — набранное не трогают");
    assert_eq!(e.r().button, "Отправить сотрудникам");
}

/// Набранное не пропадает: фраза встаёт в конец, где бы ни был курсор и что бы ни было выделено.
fn a_press_keeps_what_was_typed(jobs: &Jobs) {
    let e = boot("phr-typed", jobs, json!({}));
    e.open(A);
    let w = e.w().window();
    e.write("");
    for k in ["Н", "е", "т", "."] {
        press(w, k, false);
    }
    phrase(&e, "Проверьте");
    let first = format!("Нет. {CHECK}");
    assert_eq!(text(&e), first, "набранное клавишами цело, фраза — в конце, через пробел{}", e.dump());
    phrase(&e, "Проверьте");
    assert_eq!(text(&e), first, "та же фраза второй раз не дописывается");
    press(w, Key::Home, true);
    phrase(&e, "Жду");
    let second = format!("{first} {WAIT_YOU}");
    assert_eq!(text(&e), second, "курсор был в начале — фраза всё равно в конце");
    press(w, "!", false);
    assert_eq!(text(&e), format!("{second}!"), "курсор после нажатия — в конце, фокус — в тексте");
    press(w, "a", true);
    phrase(&e, "Смотрю");
    let third = format!("{second}! Сейчас проверю.");
    assert_eq!(text(&e), third, "было выделено всё — не заменено, а дописано");
    press(w, "!", false);
    assert_eq!(text(&e), format!("{third}!"), "и выделения не осталось: набор ничего не стирает");
    e.write("Сделал.\n");
    phrase(&e, "Жду");
    assert_eq!(text(&e), format!("Сделал.\n{WAIT_YOU}"), "после перевода строки — как есть");
    e.write("  \n ");
    e.w().invoke_reply_internal(true);
    phrase(&e, "Жду");
    assert_eq!(text(&e), WAIT_YOU, "одни пробелы — поле пустое");
    e.puts(0, "набор и фразы");
}

/// Пока заявка читается, не прочиталась или изменилась — фраза встаёт, и ответ сервера её не стирает.
fn the_reading_of_the_ticket_does_not_wipe_a_phrase(jobs: &Jobs) {
    let e = boot("phr-reading", jobs, json!({}));
    e.world.hold("GET");
    e.press_reply(A);
    phrase(&e, "Жду");
    assert!(e.r().loading && text(&e).ends_with(WAIT_YOU), "пока читается, фраза уже в поле{}", e.dump());
    let typed = text(&e);
    e.world.release();
    e.loaded();
    assert_eq!(text(&e), typed, "прочитали — текст тот же");
    // пока писали, в заявке появилась запись: не отправлено, а набранное на месте
    e.world.say(A, REQUESTER, "Уже не надо");
    e.send();
    e.told("Не отправлено");
    assert_eq!(text(&e), typed, "и после новостей");
    e.puts(0, "чтения");
}

fn the_row_is_locked_while_the_answer_is_on_its_way(jobs: &Jobs) {
    let e = boot("phr-way", jobs, json!({}));
    written(&e, A, WORDS);
    sending(&e);
    let locked = |what: &str| {
        let buttons = phrase_buttons(&e);
        assert_eq!(buttons.len(), 6, "{what}: ряд на месте{}", e.dump());
        for (name, b) in &buttons {
            assert_eq!(b.accessible_enabled(), Some(false), "{what}: «{name}» заперта");
        }
        phrase(&e, "Проверьте");
        assert_eq!(text(&e), WORDS, "{what}: в поле — то, что уходит{}", e.dump());
    };
    locked("пока уходит");
    e.w().invoke_reply_close();
    e.select(A);
    e.press_reply(A);
    locked("закрыли и открыли, а ответ в пути");
    e.world.release();
    e.sent();
    e.puts(1, "одна запись");
}

/// Пока заявка сверяется, поля ещё открыты: что в форме к концу сверки, то и уходит — и фраза, нажатая в это время.
fn a_phrase_pressed_while_checking_goes_with_the_answer(jobs: &Jobs) {
    let e = boot("phr-checking", jobs, json!({}));
    written(&e, A, WORDS);
    let stamp = changed(&e, A);
    checking(&e);
    phrase(&e, "Жду");
    let both = format!("{WORDS} {WAIT_YOU}");
    assert_eq!(text(&e), both, "сверяется — фраза встаёт в поле{}", e.dump());
    e.world.release();
    e.sent();
    assert_eq!(e.puts(1, "одна запись"), [(path(A), words(&both, &stamp))], "и уходит вместе с ответом");
}

/// Что вписала кнопка — набранный текст: черновик, как любой другой, и у каждой заявки свой.
fn what_a_press_put_is_a_draft(jobs: &Jobs) {
    let e = boot("phr-draft", jobs, json!({}));
    e.open(A);
    phrase(&e, "Проверьте");
    let put = text(&e);
    assert!(put.ends_with(CHECK), "проверка сама: фраза в поле: «{put}»");
    e.w().invoke_reply_close();
    e.select(A);
    assert!(e.w().get_reply_draft(), "у «Ответить…» — «черновик»{}", e.dump());
    e.open(B);
    assert_eq!(text(&e), "", "у другой заявки — своё");
    e.w().invoke_reply_close();
    e.open(A);
    assert_eq!(text(&e), put, "открыли снова — фраза на месте");
    e.puts(0, "черновик");
}

/// Форму открыл перенос карточки: фраза — это уже правка, и закрытая форма её не теряет.
fn a_phrase_in_the_form_of_a_hand_move_is_not_lost(jobs: &Jobs) {
    let e = boot("phr-moved", jobs, json!({"AllowStatusWrite": true}));
    e.select(A);
    e.w().invoke_shift(1);
    e.turn();
    assert!(e.is_open(), "проверка сама: перенос предложил статус{}", e.dump());
    e.loaded();
    phrase(&e, "Жду");
    let put = text(&e);
    assert!(put.ends_with(WAIT_YOU), "фраза в форме переноса{}", e.dump());
    e.w().invoke_reply_close();
    e.turn();
    e.open(A);
    assert_eq!(text(&e), put, "«Только на доске» — набранное в черновике");
    e.puts(0, "перенос");
}

fn the_key_held_on_a_phrase_does_not_type(jobs: &Jobs) {
    for hold in [slint::SharedString::from(Key::Return), " ".into()] {
        let e = boot("phr-held", jobs, json!({}));
        e.open(A);
        let w = e.w().window();
        // назад из текста — последняя фраза ряда
        tab(&e, true);
        w.dispatch_event(WindowEvent::KeyPressed { text: hold.clone() });
        e.turn();
        let _ = look::inputs(e.w());
        for _ in 0..5 {
            w.dispatch_event(WindowEvent::KeyPressRepeated { text: hold.clone() });
        }
        w.dispatch_event(WindowEvent::KeyReleased { text: hold.clone() });
        e.turn();
        let put = text(&e);
        assert!(put.ends_with(WAIT_YOU), "клавиша на «Фраза: Жду» вписала её: «{put}»{}", e.dump());
        assert_eq!(put.matches(WAIT_YOU).count(), 1, "один раз");
        press(w, "!", false);
        assert_eq!(text(&e), format!("{put}!"), "повторы зажатой клавиши в ответ не попали, курсор — в конце");
        e.puts(0, "зажатая клавиша");
    }
}

fn tab(e: &Env, back: bool) {
    let w = e.w().window();
    if back {
        w.dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    }
    press(w, if back { Key::Backtab } else { Key::Tab }, false);
    if back {
        w.dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
    }
}

/// Круг Tab: «только сотрудники» → фразы по порядку → текст; назад — так же.
fn tab_goes_through_the_phrases_in_their_place(jobs: &Jobs) {
    let e = boot("phr-tab", jobs, json!({}));
    e.open(A);
    let w = e.w().window();
    let pressed = |e: &Env| {
        press(w, " ", false);
        e.turn();
        let _ = look::inputs(e.w());
        e.turn();
        text(e)
    };
    let want = ["Подскажите", "Ещё нужна", "Готово, проверьте", "Сейчас проверю", "отчёт с ошибкой", "Жду вашего"];
    let mut wrong = Vec::new();
    // назад из текста: k-й шаг — k-я фраза с конца
    for k in 1..=6 {
        e.write("");
        (0..k).for_each(|_| tab(&e, true));
        let got = pressed(&e);
        if !got.contains(want[6 - k]) {
            wrong.push(format!("Shift+Tab ×{k}: ждали «{}», в поле «{got}»", want[6 - k]));
        }
        e.write("");
    }
    // дальше назад — «только сотрудники», и вперёд от них — первая фраза
    for (k, words) in want.iter().enumerate() {
        e.write("");
        (0..7).for_each(|_| tab(&e, true));
        (0..=k).for_each(|_| tab(&e, false));
        let got = pressed(&e);
        if !got.contains(words) {
            wrong.push(format!("от «только сотрудники» Tab ×{}: ждали «{words}», в поле «{got}»", k + 1));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}{}", e.dump());
    assert!(!e.r().internal, "пробел на «только сотрудники» не нажимали");
    // а после последней фразы — текст
    e.write("");
    (0..7).for_each(|_| tab(&e, true));
    (0..7).for_each(|_| tab(&e, false));
    press(w, "ы", false);
    assert_eq!(text(&e), "ы", "после фраз — поле ответа");
    e.puts(0, "Tab и пробел на фразах");
}

fn own_phrases_are_on_the_buttons(jobs: &Jobs) {
    const LONG: &str = "Очень длинное название фразы, которое в кнопку целиком не влезет никак";
    let wide = "ж".repeat(24);
    let phrases = own(&[("Акт", "Пришлите акт."), (LONG, "Длинная."), (&wide, "Широкая."), ("Акт", "Акт получен.")]);
    let e = boot("phr-own", jobs, json!({"ReplyPhrases": phrases}));
    e.open(A);
    let buttons = phrase_buttons(&e);
    let names: Vec<&str> = buttons.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), 4, "свои фразы вместо обычных: {names:?}{}", e.dump());
    assert_eq!((names[0], names[2], names[3]), ("Акт", wide.as_str(), "Акт"), "по порядку, одинаковые названия — обе");
    assert!(names[1].starts_with("Очень длинное назв"), "длинное: «{}»", names[1]);
    let width = |i: usize| look::rect(&buttons[i].1).w;
    assert!(width(1) <= width(2) * 1.25, "длинное название на кнопке обрезано: {} против {} у 24 знаков", width(1), width(2));
    buttons[3].1.invoke_accessible_default_action();
    e.turn();
    assert!(text(&e).ends_with("Акт получен."), "вторая «Акт» вписывает своё: «{}»", text(&e));
    e.write("");
    phrase(&e, names[1]);
    assert!(text(&e).ends_with("Длинная."), "и длинная — свои слова: «{}»", text(&e));
}

fn no_phrases_no_row(jobs: &Jobs) {
    let e = boot("phr-none", jobs, json!({"ReplyPhrases": []}));
    e.open(A);
    assert_eq!(phrase_names(&e), Vec::<String>::new(), "список пуст — кнопок нет");
    // проверка сама: без этой настройки кнопки есть
    let usual = boot("phr-some", jobs, json!({}));
    usual.open(A);
    assert_eq!(phrase_names(&usual), USUAL_NAMES);
}

/// Сохранённый список действует сразу, и в открытой форме; набранное в ней цело.
fn a_saved_list_acts_in_the_open_form(jobs: &Jobs) {
    let e = boot("phr-saved", jobs, json!({}));
    e.open(A);
    e.write(WORDS);
    let set = |list: Option<Vec<(&str, &str)>>| {
        apply(&e, |s| {
            s.reply_phrases =
                list.map(|l| l.iter().map(|(n, t)| ticketboard::reply::Phrase { name: n.to_string(), text: t.to_string() }).collect())
        })
    };
    set(Some(vec![("Акт", "Пришлите акт.")]));
    assert_eq!(phrase_names(&e), ["Акт"], "в открытой форме — новые кнопки{}", e.dump());
    assert_eq!(text(&e), WORDS, "набранное цело");
    phrase(&e, "Акт");
    assert_eq!(text(&e), format!("{WORDS} Пришлите акт."), "и вписывают новые слова");
    set(Some(vec![]));
    assert_eq!(phrase_names(&e), Vec::<String>::new(), "убрали все — ряда нет");
    set(None);
    assert_eq!(phrase_names(&e), USUAL_NAMES, "вернули обычные");
    e.puts(0, "настройки");
}

/// Программа, где «ждём» ответа, а свои фразы — `phrases`.
fn waiting_with(name: &str, jobs: &Jobs, creator: &str, phrases: Value) -> Env {
    let settings = json!({"KnowledgeOpenTickets": true, "ReplyPhrases": phrases});
    let e = boot_cards(name, jobs, settings, true, Duration::from_secs(20), ME, &|c| {
        c[0]["Status"] = "Waiting".into();
        c[0]["Creator"] = creator.into();
    });
    talk(&e, vec![word(12, "10:05:00", ME, "Проверьте, пожалуйста", true)]);
    e
}

fn the_reminder_takes_its_own_phrase(jobs: &Jobs) {
    const MINE: &str = "Есть новости по акту?";
    let custom = || own(&[("Смотрю", "Смотрю."), ("Напомнить", MINE)]);
    let spoke = || vec![word(0, "00:00:01", ME, "Жду", true), word(12, "10:05:00", ME, "Проверьте", true)];
    let earlier = || vec![word(12, "10:05:00", ME, "Проверьте", true)];
    let anna = format!("{HI_ANNA}{MINE}");
    let cases = [
        ("своя фраза с именем", ANNA, custom(), earlier(), anna.clone()),
        ("без имени", "Заявкина Анна", custom(), earlier(), format!("{HI}{MINE}")),
        ("сегодня уже писали — с маленькой буквы", ANNA, custom(), spoke(), "Анна, есть новости по акту?".to_string()),
        ("сегодня писали и без имени — как есть", "Заявкина Анна", custom(), spoke(), MINE.to_string()),
        ("название другими буквами", ANNA, own(&[("НАПОМНИТЬ", MINE)]), earlier(), anna.clone()),
        ("две — берётся первая", ANNA, own(&[("напомнить", MINE), ("Напомнить", "Вторая?")]), earlier(), anna),
        ("убрали из списка — обычная", ANNA, own(&[("Напомнить про акт", MINE), ("Смотрю", "Смотрю.")]), earlier(), ASK_ANNA.to_string()),
        ("список пуст — обычная", ANNA, own(&[]), spoke(), AGAIN_ANNA.to_string()),
    ];
    let mut wrong = Vec::new();
    for (what, creator, phrases, events, want) in cases {
        let e = waiting_with("phr-remind", jobs, creator, phrases);
        talk(&e, events);
        pass(&e);
        e.select(A);
        e.read_panel();
        remind(&e, A);
        same(&mut wrong, what, text(&e), &want);
        e.puts(0, what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Нетронутая своя фраза «Напомнить» — не черновик, и нажатие той же фразы в ряду её не трогает.
fn the_untouched_own_reminder_is_not_a_draft(jobs: &Jobs) {
    let custom = own(&[("Напомнить", "Есть новости по акту?"), ("Жду", "Жду акт.")]);
    let mut wrong = Vec::new();
    for (what, phrases, mine, want) in [
        ("своя", custom.clone(), "Есть новости по акту?", format!("{HI_ANNA}Есть новости по акту?")),
        ("обычная", Value::Null, "Подскажите", ASK_ANNA.to_string()),
    ] {
        let e = waiting_with("phr-untouched", jobs, ANNA, phrases);
        remind(&e, A);
        e.loaded();
        same(&mut wrong, what, text(&e), &want);
        phrase(&e, "Напомнить");
        same(&mut wrong, &format!("{what}: «Напомнить» в ряду поверх той же фразы ({mine})"), text(&e), &want);
        e.w().invoke_reply_close();
        e.select(A);
        if e.w().get_reply_draft() {
            wrong.push(format!("{what}: нетронутая фраза стала черновиком"));
        }
        e.open(A);
        same(&mut wrong, &format!("{what}: потом «Ответить…»"), text(&e), "");
    }
    // дописали фразу из ряда — это уже набранное
    let e = waiting_with("phr-added", jobs, ANNA, custom);
    remind(&e, A);
    e.loaded();
    phrase(&e, "Жду");
    let both = format!("{HI_ANNA}Есть новости по акту? Жду акт.");
    same(&mut wrong, "«Напомнить» и ещё фраза", text(&e), &both);
    e.w().invoke_reply_close();
    e.open(A);
    same(&mut wrong, "и это черновик", text(&e), &both);
    e.puts(0, "черновики");
    assert!(wrong.is_empty(), "{wrong:#?}");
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
        ("напомнить: где кнопка", the_reminder_is_there_only_for_a_card_that_waits),
        ("напомнить: где отвечать нельзя", no_reminder_where_answers_are_not_allowed),
        ("напомнить: ход рукой", the_reminder_comes_and_goes_with_the_hand_turn),
        ("напомнить: заход и переписка", the_reminder_follows_what_a_pass_and_the_panel_learn),
        ("напомнить: фраза и курсор", the_reminder_opens_the_form_with_the_phrase_and_the_caret_at_its_end),
        ("напомнить: запросы те же", the_reminder_asks_the_server_what_reply_asks),
        ("напомнить: отправка", the_reminder_goes_only_by_the_button_of_the_form),
        ("напомнить: заявитель", the_requester_is_addressed_by_name),
        ("напомнить: следующая молчащая", after_a_reminder_the_next_silent_one_is_a_click_away),
        ("обход: закрытая и отложенная", the_walk_goes_on_from_a_closed_and_from_a_put_off_card),
        ("перезапуск и черновик", a_restart_warns_of_an_unsent_answer),
        ("напомнить: сам себе", the_user_is_not_addressed_as_the_requester),
        ("напомнить: кого назвал разбор", the_one_the_mark_names_is_addressed),
        ("напомнить: кого ждали до дня", on_the_day_the_one_we_waited_for_is_addressed),
        ("напомнить: сегодня уже писали", no_second_hello_on_the_same_day),
        ("напомнить: черновик со словами", a_draft_with_words_is_not_replaced),
        ("напомнить: форма уже открыта", an_open_form_is_left_as_it_is),
        ("напомнить: ответ в пути", an_answer_on_its_way_is_shown_locked_not_replaced),
        ("напомнить: нетронутая фраза", the_untouched_phrase_is_not_a_draft),
        ("напомнить: отказ после закрытия", the_untouched_phrase_refused_after_closing_is_not_a_draft),
        ("напомнить: поправленная фраза", a_changed_phrase_is_a_draft),
        ("напомнить: выбранный статус", a_chosen_status_is_kept_without_the_untouched_phrase),
        ("напомнить: узкая панель", the_reminder_fits_the_narrowest_panel),
        ("фразы: ряд, нажатие ничего не шлёт", the_row_is_there_and_a_press_sends_nothing),
        ("фразы: приветствие и отправка кнопкой", a_press_greets_and_the_words_go_only_by_the_button),
        ("фразы: кому «добрый день»", who_is_greeted_by_name),
        ("фразы: себя по имени не зовут", the_user_himself_is_not_greeted),
        ("фразы: до первого захода — без имени", before_the_first_pass_nobody_is_named),
        ("фразы: сегодня уже писали", no_second_hello_from_a_phrase),
        ("фразы: сотрудникам и переключение", the_staff_is_not_greeted_and_switching_changes_nothing),
        ("фразы: набранное цело", a_press_keeps_what_was_typed),
        ("фразы: пока читается и после новостей", the_reading_of_the_ticket_does_not_wipe_a_phrase),
        ("фразы: пока уходит — заперты", the_row_is_locked_while_the_answer_is_on_its_way),
        ("фразы: нажали, пока сверяется", a_phrase_pressed_while_checking_goes_with_the_answer),
        ("фразы: черновик", what_a_press_put_is_a_draft),
        ("фразы: форма после переноса", a_phrase_in_the_form_of_a_hand_move_is_not_lost),
        ("фразы: зажатая клавиша", the_key_held_on_a_phrase_does_not_type),
        ("фразы: Tab", tab_goes_through_the_phrases_in_their_place),
        ("фразы: свои на кнопках", own_phrases_are_on_the_buttons),
        ("фразы: список пуст", no_phrases_no_row),
        ("фразы: сохранили при открытой форме", a_saved_list_acts_in_the_open_form),
        ("напомнить: своя фраза", the_reminder_takes_its_own_phrase),
        ("напомнить: своя нетронутая", the_untouched_own_reminder_is_not_a_draft),
    ]);
}
