//! «Открыть» в окне поиска идёт через открывалку приложения (`App::use_opener`), а не прямо в оболочку: иначе ни проверить,
//! ни подменить. Адрес — `ticket_url` настроек (`<адрес>/Task/View/<номер>`). Окно поиска — одна проверка на процесс.

mod common;

use common::window::pump_until;
use slint::Model;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use ticketboard::app::App;
use ticketboard::intraservice::Client;

#[test]
fn open_in_the_search_window_goes_through_the_opener() {
    let (_windows, jobs) = common::window::install();
    let (url, _requests) = common::route(move |p| match p {
        "/api/user?getcurrentuserinfo=true" => common::Reply::json(r#"{"Id":7,"Name":"Я Сам"}"#),
        "/api/taskstatus" => common::Reply::json(r#"[{"Id":28,"Name":"Закрыта","IsFinal":true}]"#),
        p if p.starts_with("/api/tasklifetime?") => common::Reply::json(common::LIVE_LIFE),
        p if p.starts_with("/api/task/") => common::Reply::json(r#"{"Task":{"Id":810001,"Name":"Заявка","StatusName":"Закрыта"}}"#),
        p if p.starts_with("/api/task?") => common::Reply::json(
            r#"{"Tasks":[{"Id":810001,"Name":"Заявка 810001","StatusId":28},{"Id":810002,"Name":"Заявка 810002","StatusId":28}],"Statuses":[{"Id":28,"Name":"Закрыта"}],"Paginator":{"Count":2,"Page":1,"PageCount":1}}"#,
        ),
        _ => common::Reply::new(404, "text/plain", "мимо"),
    });
    let dir = std::env::temp_dir().join(format!("tb-rs-finder-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tickets.json"), "[]").unwrap();
    std::fs::write(
        dir.join("settings.json"),
        format!(r#"{{"WipLimit": 0, "IntraserviceBaseUrl": "{url}", "IntraserviceLogin": "me", "IntraservicePasswordProtected": "AQAA"}}"#),
    )
    .unwrap();
    let app = App::open(&dir, true).unwrap();
    app.use_client(Some(Client::new(&url, "me", "p", Duration::from_secs(10))));
    let opened = Rc::new(RefCell::new(Vec::<String>::new()));
    let sink = opened.clone();
    app.use_opener(move |u| sink.borrow_mut().push(u.to_string()));

    app.window.invoke_open_search();
    app.finder.set_words("any".into());
    app.finder.invoke_search();
    pump_until(&jobs, || !app.finder.get_busy() && app.finder.get_rows().iter().count() == 2);
    let base = url.trim_end_matches('/');

    app.finder.invoke_open(1);
    assert_eq!(*opened.borrow(), [format!("{base}/Task/View/810002")], "«открыть» второй строки — в открывалку приложения");
    app.finder.invoke_open(0);
    assert_eq!(opened.borrow().len(), 2, "и первой — тоже");
    assert_eq!(opened.borrow()[1], format!("{base}/Task/View/810001"));
    app.finder.invoke_open(7);
    app.finder.invoke_open(-1);
    assert_eq!(opened.borrow().len(), 2, "строки нет — ничего не открывается");
}
