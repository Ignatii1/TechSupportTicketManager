//! Проводка окна поиска: какой вызов окна что делает.

use super::*;
use crate::diagnostics::{self, Use};

impl App {
    /// Окно поиска: его кнопки и поля, кнопка и Enter доски (`App.OnStartup`: `SearchRequested`, `ServerSearchRequested`).
    pub(in crate::app) fn wire_finder(&self) {
        let (l, s) = (self.links(), &self.finder);
        // Интрасервис выключен — искать не у кого: ни кнопки, ни пункта трея нет, а Enter в поиске доски окна не открывает
        let show = |s: &SearchWindow, l: &Links, words: Option<&str>| {
            if !l.state.borrow().alone() {
                diagnostics::used(Use::Finder);
                App::show_search_in(s, &l.state, &l.finder_inbox, words);
            }
        };
        self.window.on_open_search(l.on(s, move |s, l| show(s, l, None)));
        self.window.on_server_search(l.with(s, move |s, l, text: SharedString| show(s, l, Some(&text))));
        self.wire_found_list();
        self.wire_conditions();
        self.wire_found_work();
        self.wire_line();
        self.wire_base();
        s.on_cancel(l.on(s, |s, _| {
            let _ = s.hide(); // не спряталось — нажмут ещё раз
        }));
        s.on_deliver(l.on(s, |s, l| {
            let messages = std::mem::take(&mut *l.finder_inbox.lock().unwrap_or_else(|e| e.into_inner()));
            for m in messages {
                App::found(s, &l.state, &l.finder_inbox, m);
            }
        }));
        // окно начинается с запомненных условий, а без них — с «моих закрытых» (`ApplyFilter(LastSearch ?? …)` в конструкторе)
        {
            let mut st = self.state.borrow_mut();
            let filter = st.settings.last_search.clone().unwrap_or_else(SearchFilter::usual);
            restore_form(s, &filter, &mut st.finder);
            st.finder.had_client = st.client.is_ok();
            st.finder.handle = Some((s.as_weak(), self.finder_inbox.clone()));
            s.set_preview_files(ModelRc::from(st.finder.files.clone()));
            s.set_chips(ModelRc::from(st.finder.chips.clone()));
            s.set_ready(ModelRc::from(st.finder.ready.clone()));
        }
        App::show_finder_in(s, &self.state.borrow());
    }

    /// Поиск, список, галочки, просмотр.
    fn wire_found_list(&self) {
        let (l, s) = (self.links(), &self.finder);
        s.on_search(l.on(s, |s, l| App::find(s, &l.state, &l.finder_inbox, true)));
        s.on_more(l.on(s, |s, l| App::more(s, &l.state, &l.finder_inbox)));
        let pick = |s: &SearchWindow, l: &Links, i: i32, ctrl, shift| {
            if let Ok(i) = usize::try_from(i) {
                App::pick(s, &l.state, &l.finder_inbox, i, ctrl, shift);
            }
        };
        s.on_select(l.with(s, move |s, l, i| pick(s, l, i, false, false)));
        let picked = l.with(s, move |s, l, (i, ctrl, shift)| pick(s, l, i, ctrl, shift));
        s.on_pick(move |i, ctrl, shift| picked((i, ctrl, shift)));
        let key = l.with(s, |s, l, (key, shift): (SharedString, bool)| App::list_key(s, &l.state, &l.finder_inbox, &key, shift));
        s.on_list_key(move |k, shift| key((k, shift)));
        let toggle = l.with(s, |s, l, (i, shift): (i32, bool)| {
            App::tick_rows(s, &l.state, |p, n| {
                if let Some(i) = usize::try_from(i).ok().filter(|i| *i < n) {
                    p.tick(i, shift);
                }
            });
        });
        s.on_toggle(move |i, shift| toggle((i, shift)));
        s.on_toggle_all(l.on(s, |s, l| App::tick_rows(s, &l.state, |p, n| p.tick_all(n))));
        s.on_untick(l.on(s, |s, l| App::tick_rows(s, &l.state, |p, _| *p = Selection::default())));
        // вложения показанной заявки качает и открывает механизм панели: ход и итог приходят окну доски, строки — общие
        let w = &self.window;
        s.on_open_file(l.with(w, |w, l, i| {
            let key = App::file_key(&l.state.borrow(), i);
            App::open_attachment(w, &l.state, &l.inbox, key);
        }));
        s.on_save_file(l.with(w, |w, l, i| {
            let key = App::file_key(&l.state.borrow(), i);
            App::save_attachment(w, &l.state, &l.inbox, key);
        }));
        s.on_open(l.with(s, |_, l, i| {
            // адрес копируем и отпускаем состояние до вызова оболочки
            let (url, opener) = {
                let st = l.state.borrow();
                let url = usize::try_from(i).ok().and_then(|i| st.finder.results.rows.get(i)).map(|f| st.settings.ticket_url(f.id));
                (url, st.outside.opener.clone())
            };
            if let Some(url) = url {
                opener(&url);
            }
        }));
        s.on_add(l.with(s, |s, l, i| {
            if let (Some(w), Ok(i)) = (l.main.upgrade(), usize::try_from(i)) {
                App::add_found(s, &w, &l.state, &l.inbox, &l.save, i);
            }
        }));
        s.on_add_picked(l.on(s, |s, l| {
            if let Some(w) = l.main.upgrade() {
                App::add_picked(s, &w, &l.state, &l.inbox, &l.save);
            }
        }));
        s.on_open_on_board(l.on(w, |w, l| App::open_on_board(w, &l.state)));
    }

    /// Условия полями: каждая правка помечает список устаревшим.
    fn wire_conditions(&self) {
        let (l, s) = (self.links(), &self.finder);
        // поле «Не больше, заявок» поменялось — подпись кнопки следом (условием поиска оно не считается: список не устарел)
        s.on_limit_edited(l.with(s, |s, l, _| App::show_finder_state(s, &l.state.borrow())));
        s.on_clear(l.on(s, |s, l| {
            s.set_service_search("".into());
            s.set_limit(search::DEFAULT_LIMIT.into());
            {
                let f = &mut l.state.borrow_mut().finder;
                f.stop_waiting();
                f.show_services("", 0);
                show_choices(s, f);
                set_form(s, &SearchFilter::default(), f);
                f.wanted = SearchFilter::default();
                f.stale = true; // условия сброшены, а список на экране — по прежним
                f.message.clear();
            }
            App::show_finder_state(s, &l.state.borrow());
        }));
        s.on_edited(l.on(s, |s, l| {
            {
                let f = &mut l.state.borrow_mut().finder;
                f.stop_waiting();
                f.stale = true;
                // выбрали другое — запомненное, чего в списке не было, ушло: возврат на «любой» его не вернёт
                f.wanted = wanted_of(s, f);
            }
            App::show_finder_state(s, &l.state.borrow());
        }));
        // ввод в «часть названия»: список перестраивается, выбор остаётся; сам ввод ничего не выбирает — даже единственный
        // найденный (по первой букве он молча подменял бы уже выбранный сервис)
        s.on_service_search_edited(l.with(s, |s, l, text: SharedString| {
            {
                let f = &mut l.state.borrow_mut().finder;
                let wanted = wanted_of(s, f);
                f.show_services(&text, wanted.service_id);
                f.wanted = wanted.clone();
                show_choices(s, f);
                set_form(s, &wanted, f);
            }
            App::show_finder_state(s, &l.state.borrow());
        }));
    }

    /// «Копировать», выгрузки, их ход и папка.
    fn wire_found_work(&self) {
        let (l, s) = (self.links(), &self.finder);
        s.on_copy(l.on(s, |s, l| App::copy(s, &l.state, &l.finder_inbox)));
        s.on_export_selected(l.on(s, |s, l| App::export_selected(s, &l.state, &l.finder_inbox)));
        s.on_export_found(l.on(s, |s, l| App::export_found(s, &l.state, &l.finder_inbox)));
        s.on_ask_yes(l.on(s, |s, l| App::answer(s, &l.state, &l.finder_inbox, true)));
        s.on_ask_no(l.on(s, |s, l| App::answer(s, &l.state, &l.finder_inbox, false)));
        s.on_stop(l.on(s, |s, l| App::stop(s, &l.state)));
        s.on_open_folder(l.on(s, |s, l| App::open_folder(s, &l.state)));
        s.on_dismiss_work(l.on(s, |s, l| {
            l.state.borrow_mut().finder.work_message.clear();
            App::show_finder_state(s, &l.state.borrow());
        }));
    }
}
