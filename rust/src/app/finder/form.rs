//! Условия окна поиска: из полей окна — отбор, из отбора — поля; списки выбора по справочникам.

use super::*;

/// Справочник, если он прочитан; нет — пустой.
pub(super) fn list(l: &Option<Vec<Ref>>) -> &[Ref] {
    l.as_deref().unwrap_or_default()
}

/// Строка списка (после «любой») с этим номером; нет номера или такого в списке — 0, «любой».
pub(super) fn place(list: &[Ref], id: i32) -> i32 {
    list.iter().position(|r| r.id == id && id > 0).map_or(0, |i| i as i32 + 1)
}

/// Строка списка статусов окна для этих условий (чего нет в справочнике — «любой»).
pub(super) fn status_index(f: &Finder, filter: &SearchFilter) -> i32 {
    match filter.status {
        SearchStatus::Any => 0,
        SearchStatus::Closed => 1,
        SearchStatus::Open => 2,
        SearchStatus::One => f.statuses.as_ref().and_then(|l| l.iter().position(|s| s.id == filter.status_id)).map_or(0, |i| i as i32 + 3),
    }
}

/// Условия поиска (`_wanted`) — по ним ищут, их показывают фишки и их запоминают: выбор в списках, который человек не трогал с
/// тех пор, как окно показало запомненное, остаётся запомненным — справочник ещё не загрузился или в нём нет номера, и в списке
/// «любой»; тронул — то, что выбрано. Искать по одному видимому нельзя: свой поиск по сервису, нажатый, пока сервисы читаются,
/// молча искал бы по всем (1.2.0).
pub(super) fn wanted_of(w: &SearchWindow, f: &Finder) -> SearchFilter {
    let mut now = form_of(w, f);
    let was = &f.wanted;
    if w.get_status_index() == status_index(f, was) {
        (now.status, now.status_id) = (was.status, was.status_id);
    }
    if w.get_service_index() == place(&f.shown_services, was.service_id) {
        now.service_id = was.service_id;
    }
    if w.get_type_index() == place(list(&f.types), was.type_id) {
        now.type_id = was.type_id;
    }
    if w.get_filter_index() == place(list(&f.filters), was.saved_filter_id) {
        now.saved_filter_id = was.saved_filter_id;
    }
    now
}

/// Условия из окна; выбор в списках — номерами справочников (`Finder`).
pub(super) fn form_of(w: &SearchWindow, f: &Finder) -> SearchFilter {
    let pick = |list: &[Ref], index: i32| -> i32 { usize::try_from(index - 1).ok().and_then(|i| list.get(i)).map_or(0, |r| r.id) };
    let (status, status_id) = match w.get_status_index() {
        1 => (SearchStatus::Closed, 0),
        2 => (SearchStatus::Open, 0),
        i => match usize::try_from(i - 3).ok().and_then(|i| f.statuses.as_ref()?.get(i)) {
            Some(s) => (SearchStatus::One, s.id),
            None => (SearchStatus::Any, 0),
        },
    };
    SearchFilter {
        words: w.get_words().into(),
        mine: w.get_mine(),
        executor: w.get_executor().into(),
        creator: w.get_creator().into(),
        observer_mine: w.get_observer_mine(),
        observer: w.get_observer().into(),
        status,
        status_id,
        service_id: pick(&f.shown_services, w.get_service_index()),
        with_children: w.get_with_children(),
        type_id: pick(list(&f.types), w.get_type_index()),
        created_from: w.get_created_from().into(),
        created_to: w.get_created_to().into(),
        changed_from: w.get_changed_from().into(),
        changed_to: w.get_changed_to().into(),
        closed_from: w.get_closed_from().into(),
        closed_to: w.get_closed_to().into(),
        saved_filter_id: pick(list(&f.filters), w.get_filter_index()),
        include_archived: w.get_archived(),
        limit: search::limit_of(&w.get_limit()),
    }
}

/// Условия — в окно; чего нет в списке (не загрузился, нет такого) — «любой» (`SelectWanted`).
pub(super) fn set_form(w: &SearchWindow, filter: &SearchFilter, f: &Finder) {
    w.set_words(filter.words.as_str().into());
    w.set_mine(filter.mine);
    w.set_executor(filter.executor.as_str().into());
    w.set_creator(filter.creator.as_str().into());
    w.set_observer_mine(filter.observer_mine);
    w.set_observer(filter.observer.as_str().into());
    w.set_status_index(status_index(f, filter));
    w.set_service_index(place(&f.shown_services, filter.service_id));
    w.set_with_children(filter.with_children);
    w.set_type_index(place(list(&f.types), filter.type_id));
    w.set_filter_index(place(list(&f.filters), filter.saved_filter_id));
    w.set_created_from(filter.created_from.as_str().into());
    w.set_created_to(filter.created_to.as_str().into());
    w.set_changed_from(filter.changed_from.as_str().into());
    w.set_changed_to(filter.changed_to.as_str().into());
    w.set_closed_from(filter.closed_from.as_str().into());
    w.set_closed_to(filter.closed_to.as_str().into());
    w.set_archived(filter.include_archived);
}

/// Условия — в окно вместе со списком сервисов: условие, скрытое набранным текстом, остаётся в списке сразу после
/// «— любой —» (`_wanted` → `FillChoices`), а не сужается молча до «любой».
pub(super) fn apply_form(w: &SearchWindow, filter: &SearchFilter, f: &mut Finder) {
    f.show_services(&w.get_service_search(), filter.service_id);
    show_choices(w, f);
    set_form(w, filter, f);
    f.wanted = filter.clone();
}

/// Форма целиком, с «Не больше, заявок» (`FillForm`): запомненные условия при запуске и после быстрого поиска, условия быстрого.
pub(super) fn restore_form(w: &SearchWindow, filter: &SearchFilter, f: &mut Finder) {
    apply_form(w, filter, f);
    w.set_limit(filter.limit.to_string().into());
}

/// Списки выбора из справочников (`FillChoices`): непрочитанные — только «любой» / «нет».
pub(super) fn show_choices(w: &SearchWindow, f: &Finder) {
    let model = |items: Vec<String>| ModelRc::new(VecModel::from(items.into_iter().map(SharedString::from).collect::<Vec<_>>()));
    let mut statuses: Vec<String> = ["Любой", "Закрытые", "Открытые"].map(String::from).to_vec();
    statuses.extend(f.statuses.iter().flatten().map(|s| s.name.clone()));
    w.set_status_choices(model(statuses));
    let mut services = vec!["— любой —".to_string()];
    // неполный список: родителя в нём может не быть — без отступов, иначе вложенный выглядел бы вложенным в соседа
    services.extend(
        f.shown_services
            .iter()
            .map(|s| if f.services_partial { search::service_label(&Ref { path: None, ..s.clone() }) } else { search::service_label(s) }),
    );
    w.set_service_choices(model(services));
    let mut types = vec!["— любой —".to_string()];
    types.extend(f.types.iter().flatten().map(search::type_label));
    w.set_type_choices(model(types));
    let mut filters = vec!["— нет —".to_string()];
    filters.extend(f.filters.iter().flatten().map(search::filter_label));
    w.set_filter_choices(model(filters));
    w.set_service_note(f.service_note.as_str().into());
    w.set_reference_notes(f.reference_notes().as_str().into());
}
