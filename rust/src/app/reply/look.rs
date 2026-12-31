//! Заявка для формы «Ответить…»: прочитать её целиком — перед ответом, для сверки и после записи. Зовётся в потоке; сама запись — в `reply.rs`.

use crate::intraservice::{self, Client, Event, LifetimePage};

/// Заявка, как её отдал сервер.
pub(in crate::app) struct Look {
    pub task: intraservice::Task,
    pub allowed: Option<Vec<i32>>,
    pub page: LifetimePage,
}

/// Сначала карточка, потом переписка: написали между ними — запись в переписке есть, и сверка её увидит. Наоборот — у карточки был бы уже новый
/// `Changed`, и сервер принял бы ответ поверх записи, которой никто не видел.
pub(super) fn look(client: &Client, number: i32) -> Result<Look, String> {
    let (task, allowed) = client.get_task_with_rights(number)?;
    Ok(Look { task, allowed, page: client.get_lifetime_page(number, 1)? })
}

/// Заявка после записи. Ответа сервера не было — ещё и кто я: узнать свой ответ среди чужих; без имени «дошёл» сказать нельзя.
pub(super) fn look_after(client: &Client, number: i32, lost: bool) -> Result<(Look, String), String> {
    let me = if lost { client.get_current_user()?.name } else { String::new() };
    Ok((look(client, number)?, me))
}

/// Обе первые страницы — на одну глубину: запись, что ушла за край или пришла из-за него, — не новость.
pub(super) fn same_depth(shown: &LifetimePage, now: &LifetimePage) -> (Vec<Event>, Vec<Event>) {
    let edge = |p: &LifetimePage| p.events.iter().filter_map(|e| e.date).min().filter(|_| p.has_more);
    let from = edge(shown).max(edge(now));
    let cut = |p: &LifetimePage| p.events.iter().filter(|e| e.date.is_none() || e.date >= from).cloned().collect();
    (cut(shown), cut(now))
}
