//! Что отвечает сервер: карточка, история, строка списка, люди и справочники. Имена полей API — в `parse.rs`.

use super::*;

/// Заявка из `api/task/{id}` (`IntraserviceTask`). «Не прислал» — None; `executors`, `executor_group`, контакты — `Some("")`,
/// когда поле есть, но пусто (синхронизация отличит «никого» от «не знаю»). `changed_text` — `Changed` строкой, как прислал
/// сервер (уходит обратно с записью); `cut_description` — что сделал бы из описания разбор до 0.15.1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Task {
    pub id: i32,
    pub name: String,
    pub status: String,
    pub description: Option<String>,
    pub creator: Option<String>,
    pub executors: Option<String>,
    pub executor_group: Option<String>,
    pub changed: Option<Date>,
    pub creator_phone: Option<String>,
    pub creator_email: Option<String>,
    pub extra: Option<Extra>,
    pub cut_description: Option<String>,
    pub created: Option<Date>,
    pub creator_position: Option<String>,
    pub observer_ids: Option<Vec<i32>>,
    pub observers: Option<String>,
    pub changed_text: Option<String>,
    pub status_id: Option<i32>,
}

/// Что ещё известно о заявке (`IntraserviceExtra`): сервис, тип, категории и оборудование через запятую, когда решена и
/// закрыта, организация инициатора, вложения. None — поле не прислано.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extra {
    pub service: Option<String>,
    pub task_type: Option<String>,
    pub categories: Option<String>,
    pub resolved: Option<Date>,
    pub company: Option<String>,
    pub assets: Option<String>,
    pub files: Option<Vec<TaskFile>>,
    pub closed: Option<Date>,
}

/// Вложение: номер файла (`api/taskfile/{id}`) и имя; None — имён не столько, сколько номеров.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskFile {
    pub id: i32,
    pub name: Option<String>,
}

/// Запись истории (`IntraserviceEvent`): `comment` — None у простой смены статуса; `is_final` — у статуса записи признак
/// «выполнена» или «конечный» из блока Statuses ответа.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub date: Option<Date>,
    pub author: String,
    pub status: String,
    pub comment: Option<String>,
    pub is_public: Option<bool>,
    pub author_id: Option<i32>,
    pub is_final: bool,
}

/// Страница истории: записи (свежие сверху), есть ли ещё, прислал ли сервер номера страниц (`paged`: без них `has_more`
/// ничего не знает).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LifetimePage {
    pub events: Vec<Event>,
    pub has_more: bool,
    pub paged: bool,
}

/// Строка списка заявок (`IntraserviceFound`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub id: i32,
    pub name: String,
    pub status: String,
    pub creator: Option<String>,
    pub created: Option<Date>,
    pub description: Option<String>,
    pub executors: Option<String>,
    pub executor_group: Option<String>,
    pub changed: Option<Date>,
    pub creator_phone: Option<String>,
    pub creator_email: Option<String>,
    pub extra: Option<Extra>,
    pub creator_id: Option<i32>,
    pub executor_ids: Option<Vec<i32>>,
    pub cut_description: Option<String>,
    pub observer_ids: Option<Vec<i32>>,
    pub observers: Option<String>,
}

/// Страница списка: строки, общее число (`Paginator.Count`, нет его — сколько пришло; 1000 — «столько или больше»,
/// `capped`) и есть ли следующая, если сервер сказал (`HasNextPage` при `count=false`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub found: Vec<Found>,
    pub total: i32,
    pub has_next: Option<bool>,
}

/// Текущий пользователь API.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct User {
    pub id: i32,
    pub name: String,
}

/// Строка справочника (`IntraserviceRef`): сервис, тип, фильтр, сотрудник.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ref {
    pub id: i32,
    pub name: String,
    pub path: Option<String>,
    pub is_archive: bool,
    pub is_default: bool,
}

/// Страница справочника: строки, общее число, есть ли следующая.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refs {
    pub items: Vec<Ref>,
    pub total: i32,
    pub has_more: bool,
}

/// Сервисы из блока Services списка заявок и сколько заявок на странице.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskServices {
    pub services: Vec<Ref>,
    pub rows: usize,
}

/// Сервисы для условия «сервис» окна поиска: список, ошибка (пусто — нет) и пояснение, если список не весь справочник.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Services {
    pub items: Vec<Ref>,
    pub error: String,
    pub note: String,
}

/// Статус заявки (`IntraserviceStatus`): «Заявка выполнена» (`is_fixed`), «Конечный» (`is_final`), нужен ли комментарий.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub id: i32,
    pub name: String,
    pub is_fixed: bool,
    pub is_final: bool,
    pub is_comment_required: bool,
}

impl Status {
    /// Закрытый: по признаку или назван в `ClosedStatusNames` — одно правило у импорта, F5, поиска и автовыгрузки.
    pub fn closed_by(&self, closed: &ClosedNames) -> bool {
        self.is_fixed || self.is_final || closed.contains(&self.name)
    }
}

/// Мои открытые заявки (`FetchMyOpenAsync` импорта): строки, общее число, целый ли список, ошибка, названия закрытых
/// (из настроек и по признакам справочника) и кто я.
#[derive(Clone, Debug, Default)]
pub struct MyOpen {
    pub rows: Vec<Found>,
    pub total: i32,
    pub complete: bool,
    pub error: String,
    pub closed: ClosedNames,
    pub me: Option<User>,
}
