//! Сообщение под ⟳ в панели — у своей карточки (C#: `MainViewModel.Intraservice.cs` пишет его, только пока заявка выбрана;
//! `MainViewModel.cs` при выборе другой — стирает). Ответ по карточке A не должен подменять то, что видно у B, а выбрать A
//! снова — не показывать старый текст её ответа. Сервер придерживает ответы по номерам, пока тест не откроет им дорогу: порядок
//! «A ушла, B ушла, ответ A пришёл раньше ответа B» задан не паузами, а замками. Одна проверка на процесс (платформа окна).

mod common;

use common::window::{install, wait_for};
use slint::Model;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::intraservice::Client;

const BOARD: &str = r#"[
  {"Id": "00000000-0000-4000-8000-00000000000a", "Title": "Первая", "Status": "Inbox", "IntraserviceId": 702180, "Service": "Печать"},
  {"Id": "00000000-0000-4000-8000-00000000000b", "Title": "Вторая", "Status": "Inbox", "IntraserviceId": 702181}
]"#;
const A: &str = "00000000-0000-4000-8000-00000000000a";
const B: &str = "00000000-0000-4000-8000-00000000000b";

/// Пока замок закрыт, запрос по номеру стоит на сервере.
fn hold(gate: &AtomicBool) {
    while !gate.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn context_of(app: &App, key: &str) -> String {
    let col = app.window.get_columns().row_data(0).unwrap();
    col.cards.iter().find(|c| c.key == key).map(|c| c.context.to_string()).unwrap()
}

#[test]
fn the_sync_message_belongs_to_its_card() {
    let (_windows, jobs) = install();
    let (a_open, b_open) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let a_missing = Arc::new(AtomicBool::new(false));
    let (ga, gb, miss) = (a_open.clone(), b_open.clone(), a_missing.clone());
    let (url, _requests) = common::route_parallel(move |p| match p {
        p if p.contains("702180") => {
            hold(&ga);
            if miss.load(Ordering::SeqCst) {
                return common::Reply::new(404, "application/json", r#"{"Message":"нет такой"}"#);
            }
            if p.starts_with("/api/tasklifetime?") {
                return common::Reply::json(common::LIVE_LIFE);
            }
            common::Reply::json(r#"{"Task":{"Id":702180,"Name":"Первая","StatusName":"В работе","ServiceName":"Сеть"}}"#)
        }
        p if p.contains("702181") => {
            hold(&gb);
            if p.starts_with("/api/tasklifetime?") {
                return common::Reply::json(common::LIVE_LIFE);
            }
            common::Reply::json(r#"{"Task":{"Id":702181,"Name":"Вторая","StatusName":"В работе"}}"#)
        }
        _ => common::Reply::new(404, "text/plain", "мимо"),
    });
    let dir = std::env::temp_dir().join(format!("tb-rs-sync-message-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), BOARD).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"WipLimit": 0, "IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#),
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(20))));

    let mut failures = Vec::new();
    let mut scenario = |name: &str, run: &mut dyn FnMut()| {
        if let Err(e) = catch_unwind(AssertUnwindSafe(run)) {
            let why = e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failures.push(format!("{name}: {why}"));
        }
    };

    // 1. ⟳ A, выбрали B, ⟳ B, пришёл ответ A: у B по-прежнему «обновляю…» и ⟳ занят
    scenario("ответ A не стирает «обновляю…» у B", &mut || {
        app.window.invoke_select(A.into());
        app.window.invoke_sync();
        app.window.invoke_select(B.into());
        app.window.invoke_sync();
        assert!(app.window.get_syncing() && app.window.get_sync_message() == "обновляю…", "до ответа");
        a_open.store(true, Ordering::SeqCst);
        // ответ A пришёл и применён — видно по её карточке (сервис с сервера), B всё ещё ждёт своего ответа
        wait_for(&jobs, "ответ по A применился", Duration::from_secs(10), || context_of(&app, A) == "Сеть");
        assert_eq!(app.window.get_selected_key(), B);
        assert_eq!(app.window.get_sync_message(), "обновляю…", "у B — своё сообщение, не пустое от ответа A");
        assert!(app.window.get_syncing(), "B ещё ждёт ответа");
    });

    // 2. Выбрали A снова после её ошибки: старый текст ответа не показывается (выбор стирает сообщение)
    scenario("выбор стирает старый ответ", &mut || {
        a_missing.store(true, Ordering::SeqCst);
        app.window.invoke_select(A.into());
        app.window.invoke_sync();
        wait_for(&jobs, "ошибка A под ⟳", Duration::from_secs(10), || {
            app.window.get_sync_message().starts_with("заявка не найдена")
        });
        app.window.invoke_select(B.into());
        app.window.invoke_select(A.into());
        assert_eq!(app.window.get_sync_message(), "", "выбрали A снова — старого ответа нет: {}", app.window.get_sync_message());
    });

    // 2б. Щелчок по уже выбранной A: выбранная заявка не меняется — ошибка под ⟳ остаётся (у C# OnSelectedTicketChanged не вызывается)
    scenario("щелчок по выбранной карточке не стирает ответ", &mut || {
        a_missing.store(true, Ordering::SeqCst);
        app.window.invoke_select(A.into());
        app.window.invoke_sync();
        wait_for(&jobs, "ошибка A под ⟳", Duration::from_secs(10), || {
            app.window.get_sync_message().starts_with("заявка не найдена")
        });
        app.window.invoke_select(A.into());
        assert!(
            app.window.get_sync_message().starts_with("заявка не найдена"),
            "щёлкнули по выбранной A — ошибка на месте: «{}»",
            app.window.get_sync_message()
        );
    });

    // 3. Одна карточка, как раньше: «обновляю…», потом ответ — сообщение пусто при успехе
    scenario("одна карточка", &mut || {
        a_missing.store(false, Ordering::SeqCst);
        b_open.store(true, Ordering::SeqCst);
        app.window.invoke_select(B.into());
        app.window.invoke_sync();
        wait_for(&jobs, "ответ по B", Duration::from_secs(10), || !app.window.get_syncing());
        assert_eq!(app.window.get_sync_message(), "", "ответ удался — под ⟳ пусто");
        assert!(app.window.get_panel().synced.starts_with("обновлено"), "{}", app.window.get_panel().synced);
    });

    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
