//! Проводка окна поиска: какой вызов окна что делает.

use super::*;

impl App {
    /// Окно поиска: его кнопки и поля, кнопка и Enter доски (`App.OnStartup`: `SearchRequested`, `ServerSearchRequested`).
    pub(in crate::app) fn wire_finder(&self) {
        // Интрасервис выключен — искать не у кого: ни кнопки, ни пункта трея нет, а Enter в поиске доски окна не открывает
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.window.on_open_search(move || {
            if let Some(s) = sw.upgrade().filter(|_| !state.borrow().alone()) {
                App::show_search_in(&s, &state, &inbox, None);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.window.on_server_search(move |text| {
            if let Some(s) = sw.upgrade().filter(|_| !state.borrow().alone()) {
                App::show_search_in(&s, &state, &inbox, Some(&text));
            }
        });

        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_search(move || {
            if let Some(s) = sw.upgrade() {
                App::find(&s, &state, &inbox, true);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_more(move || {
            if let Some(s) = sw.upgrade() {
                App::more(&s, &state, &inbox);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_select(move |i| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::pick(&s, &state, &inbox, i, false, false);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_pick(move |i, ctrl, shift| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::pick(&s, &state, &inbox, i, ctrl, shift);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_list_key(move |key, shift| {
            if let Some(s) = sw.upgrade() {
                App::list_key(&s, &state, &inbox, &key, shift);
            }
        });
        self.wire_line();
        self.wire_base();
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_toggle(move |i, shift| {
            if let (Some(s), Ok(i)) = (sw.upgrade(), usize::try_from(i)) {
                App::tick_rows(&s, &state, |p, n| {
                    if i < n {
                        p.tick(i, shift);
                    }
                });
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_toggle_all(move || {
            if let Some(s) = sw.upgrade() {
                App::tick_rows(&s, &state, |p, n| p.tick_all(n));
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_untick(move || {
            if let Some(s) = sw.upgrade() {
                App::tick_rows(&s, &state, |p, _| *p = Selection::default());
            }
        });
        // вложения показанной заявки качает и открывает механизм панели: ход и итог приходят окну доски, строки — общие
        let (main, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.finder.on_open_file(move |i| {
            if let Some(w) = main.upgrade() {
                let key = App::file_key(&state.borrow(), i);
                App::open_attachment(&w, &state, &inbox, key);
            }
        });
        let (main, state, inbox) = (self.window.as_weak(), self.state.clone(), self.inbox.clone());
        self.finder.on_save_file(move |i| {
            if let Some(w) = main.upgrade() {
                let key = App::file_key(&state.borrow(), i);
                App::save_attachment(&w, &state, &inbox, key);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_dismiss_work(move || {
            if let Some(s) = sw.upgrade() {
                state.borrow_mut().finder.work_message.clear();
                App::show_finder_state(&s, &state.borrow());
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_export_selected(move || {
            if let Some(s) = sw.upgrade() {
                App::export_selected(&s, &state, &inbox);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_export_found(move || {
            if let Some(s) = sw.upgrade() {
                App::export_found(&s, &state, &inbox);
            }
        });
        for yes in [true, false] {
            let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
            let answer = move || {
                if let Some(s) = sw.upgrade() {
                    App::answer(&s, &state, &inbox, yes);
                }
            };
            if yes {
                self.finder.on_ask_yes(answer);
            } else {
                self.finder.on_ask_no(answer);
            }
        }
        // поле «Не больше, заявок» поменялось — подпись кнопки следом (условием поиска оно не считается: список не устарел)
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_limit_edited(move |_| {
            if let Some(s) = sw.upgrade() {
                App::show_finder_state(&s, &state.borrow());
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_stop(move || {
            if let Some(s) = sw.upgrade() {
                App::stop(&s, &state);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_open_folder(move || {
            if let Some(s) = sw.upgrade() {
                App::open_folder(&s, &state);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_copy(move || {
            if let Some(s) = sw.upgrade() {
                App::copy(&s, &state, &inbox);
            }
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_clear(move || {
            let Some(s) = sw.upgrade() else { return };
            s.set_service_search("".into());
            s.set_limit(search::DEFAULT_LIMIT.into());
            {
                let mut st = state.borrow_mut();
                st.finder.stop_waiting();
                st.finder.show_services("", 0);
                show_choices(&s, &st.finder);
                set_form(&s, &SearchFilter::default(), &st.finder);
                st.finder.wanted = SearchFilter::default();
                st.finder.stale = true; // условия сброшены, а список на экране — по прежним
                st.finder.message.clear();
            }
            App::show_finder_state(&s, &state.borrow());
        });
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_edited(move || {
            let Some(s) = sw.upgrade() else { return };
            {
                let mut st = state.borrow_mut();
                let f = &mut st.finder;
                f.stop_waiting();
                f.stale = true;
                // выбрали другое — запомненное, чего в списке не было, ушло: возврат на «любой» его не вернёт
                f.wanted = wanted_of(&s, f);
            }
            App::show_finder_state(&s, &state.borrow());
        });
        // ввод в «часть названия»: список перестраивается, выбор остаётся; сам ввод ничего не выбирает — даже единственный
        // найденный (по первой букве он молча подменял бы уже выбранный сервис)
        let (sw, state) = (self.finder.as_weak(), self.state.clone());
        self.finder.on_service_search_edited(move |text| {
            let Some(s) = sw.upgrade() else { return };
            {
                let mut st = state.borrow_mut();
                let f = &mut st.finder;
                let wanted = wanted_of(&s, f);
                f.show_services(&text, wanted.service_id);
                f.wanted = wanted.clone();
                show_choices(&s, f);
                set_form(&s, &wanted, f);
            }
            App::show_finder_state(&s, &state.borrow());
        });
        let sw = self.finder.as_weak();
        self.finder.on_cancel(move || {
            if let Some(s) = sw.upgrade() {
                let _ = s.hide();
            }
        });
        let state = self.state.clone();
        self.finder.on_open(move |i| {
            // адрес копируем и отпускаем состояние до вызова оболочки
            let (url, opener) = {
                let st = state.borrow();
                let url = usize::try_from(i).ok().and_then(|i| st.finder.results.rows.get(i)).map(|f| st.settings.ticket_url(f.id));
                (url, st.opener.clone())
            };
            if let Some(url) = url {
                opener(&url);
            }
        });
        let (sw, main, state, inbox, timer) =
            (self.finder.as_weak(), self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.finder.on_add(move |i| {
            let (Some(s), Some(w), Ok(i)) = (sw.upgrade(), main.upgrade(), usize::try_from(i)) else { return };
            App::add_found(&s, &w, &state, &inbox, &timer, i);
        });
        let (sw, main, state, inbox, timer) =
            (self.finder.as_weak(), self.window.as_weak(), self.state.clone(), self.inbox.clone(), self.save_timer.clone());
        self.finder.on_add_picked(move || {
            let (Some(s), Some(w)) = (sw.upgrade(), main.upgrade()) else { return };
            App::add_picked(&s, &w, &state, &inbox, &timer);
        });
        let (main, state) = (self.window.as_weak(), self.state.clone());
        self.finder.on_open_on_board(move || {
            if let Some(w) = main.upgrade() {
                App::open_on_board(&w, &state);
            }
        });
        let (sw, state, inbox) = (self.finder.as_weak(), self.state.clone(), self.finder_inbox.clone());
        self.finder.on_deliver(move || {
            let Some(s) = sw.upgrade() else { return };
            let messages = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
            for m in messages {
                App::found(&s, &state, &inbox, m);
            }
        });
        // окно начинается с запомненных условий, а без них — с «моих закрытых» (`ApplyFilter(LastSearch ?? …)` в конструкторе)
        {
            let mut st = self.state.borrow_mut();
            let filter = st.settings.last_search.clone().unwrap_or_else(SearchFilter::usual);
            restore_form(&self.finder, &filter, &mut st.finder);
            st.finder.had_client = st.client.is_ok();
            st.finder.handle = Some((self.finder.as_weak(), self.finder_inbox.clone()));
            self.finder.set_preview_files(ModelRc::from(st.finder.files.clone()));
            self.finder.set_chips(ModelRc::from(st.finder.chips.clone()));
            self.finder.set_ready(ModelRc::from(st.finder.ready.clone()));
        }
        App::show_finder_in(&self.finder, &self.state.borrow());
    }
}
