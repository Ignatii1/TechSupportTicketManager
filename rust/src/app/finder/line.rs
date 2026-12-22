//! Строка поиска окна: условия из неё — в форму, фишки, готовые поиски и свои, порядок списка. Правила — `conditions.rs`.

use super::*;
use crate::conditions::{Lists, Ready};
use crate::intraservice::query::{DEFAULT_SORT, STABLE_SORT, TaskQuery};

/// Порядок списка — как в поле окна: изменённые, новые, старые.
const SORTS: [&str; 3] = [DEFAULT_SORT, "Created desc, Id desc", STABLE_SORT];

pub(super) fn sort_of(index: i32) -> &'static str {
    usize::try_from(index).ok().and_then(|i| SORTS.get(i)).copied().unwrap_or(DEFAULT_SORT)
}

/// Тот же запрос в порядке списка: сам запрос (по нему идёт и выгрузка найденного) порядка не меняет.
pub(super) fn sorted(q: &TaskQuery, sort: &str) -> TaskQuery {
    TaskQuery { sort: sort.to_string(), ..q.clone() }
}

fn lists(f: &Finder) -> Lists<'_> {
    Lists { statuses: f.statuses.as_deref(), services: f.services.as_deref(), types: f.types.as_deref(), filters: f.filters.as_deref() }
}

/// Готовые поиски и за ними свои — в порядке кнопок окна.
fn all_ready(st: &State) -> Vec<Ready> {
    let mut all = conditions::ready(st.finder.statuses.as_deref(), &st.settings.closed_names(), now().date_naive());
    all.extend(st.settings.search_presets.iter().cloned());
    all
}

/// Модель — по новым строкам: меняются только изменившиеся, окно не пересоздаёт кнопки под мышью.
fn put<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    if model.row_count() != new.len() {
        return model.set_vec(new);
    }
    for (i, row) in new.into_iter().enumerate() {
        if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
}

impl App {
    /// Условия поиска: поля формы и то, что набрано в строке, — оно уходит в поля (и в фишки), в строке остаются слова. `plain` —
    /// в строке номер, разбирать нечего.
    pub(super) fn take_typed(s: &SearchWindow, f: &mut Finder, plain: bool) -> Result<SearchFilter, String> {
        let form = wanted_of(s, f);
        if plain {
            return Ok(form);
        }
        let typed = conditions::typed(&form.words, &form, &lists(f))?;
        // и пробелы по краям: в поле — ровно то, что ищется, иначе «условия изменены» не сходило бы со списка
        if typed != form {
            apply_form(s, &typed, f);
        }
        Ok(typed)
    }

    /// Фишки, готовые поиски и имя для «Запомнить» — по тому, что сейчас в форме.
    pub(super) fn show_line(s: &SearchWindow, st: &State) {
        let f = &st.finder;
        let form = wanted_of(s, f);
        let chips = conditions::chips(&form, &lists(f));
        put(&f.chips, chips.into_iter().map(|c| ChipData { key: c.key.name().into(), text: c.text.into() }).collect());
        let all = all_ready(st);
        let own_from = all.len() - st.settings.search_presets.len();
        let ready: Vec<ReadyData> = all
            .into_iter()
            .enumerate()
            .map(|(i, r)| ReadyData { active: conditions::same_search(&r.filter, &form), own: i >= own_from, name: r.name.into() })
            .collect();
        // запоминать есть что и куда: условия заданы (номер — не условие), такого поиска ещё нет, доска своя
        let number = conditions::number_of(&form.words, &st.parser).is_some();
        let new = !number && !conditions::same_search(&form, &SearchFilter::default()) && ready.iter().all(|r| !r.active);
        put(&f.ready, ready);
        s.set_can_save_ready(st.store.is_some() && new);
        s.set_can_forget_ready(st.store.is_some());
        // имя — по тому, что запомнится: условия, что ещё в строке, — условиями
        let named = conditions::typed(&form.words, &form, &lists(f)).unwrap_or(form);
        s.set_suggested_name(conditions::suggested_name(&named, &lists(f)).into());
    }

    /// × у фишки: условие убрано; список на экране (или ищется) — сразу новый поиск, иначе ждёт «Найти».
    fn drop_chip(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, key: &str) {
        let Some(key) = conditions::Key::parse(key) else { return };
        let again = {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            let left = conditions::without(&wanted_of(s, f), key);
            apply_form(s, &left, f);
            f.busy || f.resolved.is_some()
        };
        if again {
            App::find(s, state, inbox, true);
        } else {
            App::show_finder_state(s, &state.borrow());
        }
    }

    /// Готовый поиск: его условия — в форму («не больше, заявок» остаётся своим), и сразу «Найти».
    fn run_ready(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, i: usize) {
        {
            let mut st = state.borrow_mut();
            let Some(ready) = all_ready(&st).into_iter().nth(i) else { return };
            s.set_service_search("".into());
            apply_form(s, &ready.filter, &mut st.finder);
        }
        App::find(s, state, inbox, true);
    }

    /// «Запомнить этот поиск»: под именем (одной строкой); такое имя уже есть — условия у него новые. Условия, что ещё в строке,
    /// уходят в фишки, как при «Найти»: запомненные словами, они после запуска стали бы условиями, и свой поиск себя не узнал бы.
    fn save_ready(s: &SearchWindow, state: &Rc<RefCell<State>>, name: &str) {
        let name = one_line(name).trim().to_string();
        {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            if name.is_empty() || st.store.is_none() {
                return;
            }
            let filter = match App::take_typed(s, &mut st.finder, false) {
                Ok(filter) => filter,
                Err(why) => {
                    st.finder.message = why;
                    drop(guard);
                    return App::show_finder_state(s, &state.borrow());
                }
            };
            let own = &mut st.settings.search_presets;
            match own.iter_mut().find(|r| crate::rules::fold(&r.name) == crate::rules::fold(&name)) {
                Some(same) => *same = Ready { name: name.clone(), filter },
                None => own.push(Ready { name: name.clone(), filter }),
            }
            if !autosync::save_settings(st) {
                st.finder.work_message =
                    format!("Поиск «{name}» запомнен только до выхода: настройки не сохранились (подробности — в errors.log)");
            }
        }
        App::show_finder_state(s, &state.borrow());
    }

    /// Забыть свой поиск; условия на экране остаются.
    fn forget_ready(s: &SearchWindow, state: &Rc<RefCell<State>>, i: usize) {
        {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let own_from = all_ready(st).len() - st.settings.search_presets.len();
            let Some(own) = i.checked_sub(own_from).filter(|&n| n < st.settings.search_presets.len()) else { return };
            if st.store.is_none() {
                return;
            }
            let name = st.settings.search_presets.remove(own).name;
            if !autosync::save_settings(st) {
                st.finder.work_message =
                    format!("Поиск «{name}» забыт только до выхода: настройки не сохранились (подробности — в errors.log)");
            }
        }
        App::show_finder_state(s, &state.borrow());
    }

    /// Поиск ждал справочник, и тот пришёл (или не загрузился — тогда об этом и скажет): искать.
    pub(super) fn resume(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let waiting = state.borrow_mut().finder.waiting.take();
        if let Some(by_user) = waiting {
            App::find(s, state, inbox, by_user);
        }
    }

    /// Условие строки ждёт справочник, который сейчас читается.
    pub(super) fn waits(s: &SearchWindow, f: &Finder) -> bool {
        f.references_reading && conditions::waits_for_lists(&s.get_words(), &lists(f))
    }

    pub(super) fn wire_line(&self) {
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_drop_chip(move |key| {
            if let Some(s) = sw.upgrade() {
                App::drop_chip(&s, &state, &inbox, &key);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_run_ready(move |i| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::run_ready(&s, &state, &inbox, i);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_save_ready(move |name| {
            if let Some(s) = sw.upgrade() {
                App::save_ready(&s, &state, &name);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_forget_ready(move |i| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::forget_ready(&s, &state, i);
            }
        });
        // другой порядок — тот же поиск ещё раз; быстрый поиск с доски от этого не становится «последним»
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_sort_changed(move || {
            let Some(s) = sw.upgrade() else { return };
            let (again, by_user) = (state.borrow().finder.resolved.is_some(), !state.borrow().finder.quick);
            if again {
                App::find(&s, &state, &inbox, by_user);
            }
        });
    }
}
