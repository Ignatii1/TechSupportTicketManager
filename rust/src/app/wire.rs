//! Проводка окна доски и быстрого добавления: какой вызов окна что делает. У разделов (поиск, настройки, база, ответ…) — своя, в их файлах.

use super::*;

impl App {
    pub(super) fn wire(&self) {
        let (l, w) = (self.links(), &self.window);
        // Ctrl+V, C, X, A, Z, Y на русской раскладке — в каждом окне (keys.rs)
        let weak = w.as_weak();
        w.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));
        let weak = self.capture.as_weak();
        self.capture.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));
        let weak = self.finder.as_weak();
        self.finder.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));

        let capture = self.capture.as_weak();
        w.on_deliver(l.on(w, move |w, l| {
            let Some(c) = capture.upgrade() else { return };
            let messages = std::mem::take(&mut *l.inbox.lock().unwrap_or_else(|e| e.into_inner()));
            for m in messages {
                App::receive(w, &c, &l.state, &l.inbox, &l.save, m);
            }
        }));
        w.on_import_mine(l.on(w, |w, l| App::import_mine(w, &l.state, &l.inbox)));
        w.on_refresh_all(l.on(w, |w, l| App::refresh_all(w, &l.state, &l.inbox)));
        self.wire_updates();
        self.wire_choice();
        self.wire_filters();
        self.wire_moves();
        self.wire_fields();
        self.wire_card();
        self.wire_dialog();
        self.wire_capture();
        self.wire_finder();
        self.wire_palette();
        self.wire_settings();
        self.wire_centre();
        self.wire_similar();
        self.wire_pages();
        self.wire_reply();
        self.wire_attach_note();
        self.wire_marking();
        self.wire_queries();
        self.wire_silence();
        self.wire_turns();
    }

    /// Выбор карточки и её панель.
    fn wire_choice(&self) {
        let (l, w) = (self.links(), &self.window);
        w.on_select(l.with(w, |w, l, key: SharedString| {
            App::reply_gives_way(w, &l.state, &key);
            let changed = App::select_key(w, &l.state, &key);
            // выбор «никакой» (Esc при закрытой панели) панель не открывает
            w.set_panel_open(!key.is_empty());
            // щелчок по выбранной карточке ничего не меняет: показанная переписка остаётся (`IsSelected = true` у выбранной)
            if changed {
                l.state.borrow_mut().conversations.select(&key);
            }
            App::ask_anew(&l.state.borrow());
            App::show_panel_in(w, &l.state.borrow(), true);
            App::mark_seen(w, &l.state, &l.save); // выбрали — значит, смотрят: переписка, если уже на экране, прочитана
            if changed && !key.is_empty() {
                App::look_up(w, &l.state, &l.inbox, &l.lookup, &key);
            }
        }));
        // ↑/↓, Home/End — к соседней карточке: тем же путём, что щелчок по ней
        w.on_walk(l.with(w, |w, l, step: i32| {
            let step = [Step::Up, Step::Down, Step::First, Step::Last][step.clamp(0, 3) as usize];
            let to = neighbour_in(&l.state.borrow().shown(now()), &w.get_selected_key(), step);
            if let Some(key) = to {
                w.invoke_select(key.as_str().into());
                w.set_reveal(true);
            }
        }));
        // любая клавиша на доске — «прочитано» открытой переписки; щелчок по уведомлению; двойной щелчок по карточке
        w.on_acted(l.on(w, |w, l| App::mark_seen(w, &l.state, &l.save)));
        w.on_notification_clicked(l.on(w, |w, l| App::clicked(w, &l.state, &l.inbox, &l.save, &l.lookup)));
        w.on_open_card(l.with(w, |_, l, key: SharedString| App::open_card_url(&l.state, &key)));
        // панель открыли (`OnIsPanelOpenChanged`): «прочитано» и тихое чтение выбранной
        w.on_panel_opened(l.on(w, |w, l| {
            // доску показало окно итога (`show_dialog`), пока состояние занято, — дочитать, как только оно освободится
            if l.state.try_borrow_mut().is_err() {
                slint::Timer::single_shot(Duration::ZERO, l.on(w, App::panel_opened));
            } else {
                App::panel_opened(w, l);
            }
        }));
    }

    fn panel_opened(w: &MainWindow, l: &Links) {
        App::mark_seen(w, &l.state, &l.save);
        App::look_up(w, &l.state, &l.inbox, &l.lookup, &w.get_selected_key());
        App::ask_anew(&l.state.borrow());
        App::show_similar(w, &l.state.borrow());
    }

    /// Поиск по доске (`Matches`): не правка — файл не пишется, выбор остаётся.
    fn wire_filters(&self) {
        let (l, w) = (self.links(), &self.window);
        w.on_filter_text(l.with(w, |_, l, text: SharedString| App::filter(&l.state, |f| f.text = text.into())));
        w.on_filter_priority(l.with(w, |_, l, i| {
            let priority = match i {
                1 => Some(Priority::High),
                2 => Some(Priority::Mid),
                3 => Some(Priority::Low),
                _ => None,
            };
            App::filter(&l.state, |f| f.priority = priority);
        }));
        // пустой набор — «нажат»: номера подставит `sync_marked`. Нажата одна из двух
        w.on_filter_silent(l.with(w, |_, l, on: bool| {
            App::filter(&l.state, |f| (f.silent, f.mine) = (on.then(Default::default), f.mine.take().filter(|_| !on)));
        }));
        w.on_filter_mine(l.with(w, |_, l, on: bool| {
            App::filter(&l.state, |f| (f.mine, f.silent) = (on.then(Default::default), f.silent.take().filter(|_| !on)));
        }));
        w.on_toggle_old_done(l.on(w, |_, l| App::filter(&l.state, |f| f.hide_old_done = !f.hide_old_done)));
    }

    /// Переносы рукой: мышью, ←/→, списком колонок в панели.
    fn wire_moves(&self) {
        let (l, w) = (self.links(), &self.window);
        w.on_payload(|key| {
            let mut data = DataTransfer::default();
            data.set_user_data(Rc::new(key.to_string()));
            data
        });
        let dropped = l.with(w, |w, l, (data, column, place): (DataTransfer, i32, i32)| {
            let Some(key) = data.user_data().and_then(|d| d.downcast::<String>().ok()) else { return };
            App::dropped(w, &l.state, &l.inbox, &l.save, &key, column as usize, place.max(0) as usize);
        });
        w.on_drop_card(move |data, column, place| dropped((data, column, place)));
        w.on_move_to(l.with(w, |w, l, index: i32| {
            if let Some(to) = Status::from_index(index as usize) {
                let key = w.get_selected_key();
                App::move_by_hand(w, &l.state, &l.inbox, &l.save, &key, Hand { to: Some(to), turn: None });
            }
        }));
        w.on_shift(l.with(w, |w, l, delta| {
            let key = w.get_selected_key();
            let hand = l.state.borrow().shifted(&key, delta);
            if let Some(hand) = hand {
                App::move_by_hand(w, &l.state, &l.inbox, &l.save, &key, hand);
                w.set_reveal(true);
            }
        }));
    }

    /// Правки полей панели.
    fn wire_fields(&self) {
        let (l, w) = (self.links(), &self.window);
        // название — одной строкой, как у C#: перевод строки (вставка) — пробел, и в поле тоже
        let set_title = App::edit(self, Scope::Card, |st, key, text: String| st.board.find_mut(key).map(|t| t.title = text).is_some());
        w.on_edit_title(l.with(w, move |w, _, text: SharedString| {
            let line = one_line(&text);
            if line != text.as_str() {
                w.set_title_text(line.as_str().into());
            }
            set_title(line);
        }));
        w.on_edit_url(App::edit(self, Scope::Nothing, |st, key, text: SharedString| {
            st.board.find_mut(key).map(|t| t.url = text.into()).is_some()
        }));
        w.on_edit_description(App::edit(self, Scope::Nothing, |st, key, text: SharedString| {
            st.board.find_mut(key).map(|t| t.description = text.into()).is_some()
        }));
        // приоритет — доска целиком: при отборе по приоритету карточка может уйти с неё (`RefreshFilters` у C#)
        w.on_set_priority(App::edit(self, Scope::Board, |st, key, level: i32| {
            let p = Priority::ALL.get(level as usize).copied();
            st.board.find_mut(key).filter(|t| p.is_some_and(|p| t.priority != p)).zip(p).map(|(t, p)| t.priority = p).is_some()
        }));
    }

    /// Кнопки панели и меню карточки.
    fn wire_card(&self) {
        let (l, w) = (self.links(), &self.window);
        w.on_sync(l.on(w, |w, l| App::sync_card(w, &l.state, &l.inbox, &w.get_selected_key(), false)));
        w.on_refresh_comments(l.on(w, |w, l| App::refresh_comments(w, &l.state, &l.inbox)));
        w.on_toggle_all_events(l.on(w, |w, l| App::toggle_all_events(w, &l.state)));
        w.on_export_to_base(l.on(w, |w, l| App::base_command(w, &l.state, &l.inbox, ask::Command::Export)));
        w.on_ask_base(l.on(w, |w, l| App::base_command(w, &l.state, &l.inbox, ask::Command::Ask)));
        w.on_open_link(l.on(w, |w, l| App::open_card_url(&l.state, &w.get_selected_key())));
        // «Копировать ссылку» (`CopyLink`): поле ссылки как есть — без обрезки и без адреса из настроек; пустое — ничего, и без слов
        w.on_copy_link(l.on(w, |w, l| {
            let st = l.state.borrow();
            let Some(t) = st.board.find(&w.get_selected_key()) else { return };
            if !t.url.trim().is_empty() {
                let _ = (st.outside.clipboard)(&t.url); // буфер занят другой программой — как в C#, без слов
            }
        }));
        w.on_delete_card(l.on(w, |w, l| {
            let key = w.get_selected_key().to_string();
            let mut st = l.state.borrow_mut();
            let Some(t) = st.board.find(&key).filter(|_| st.store.is_some()) else { return };
            let text = delete_question(t);
            let title =
                if st.alone() { "Удалить задачу с доски?" } else { "Удалить заявку с доски?" };
            App::ask(w, &mut st, Ask::Delete(key), title, &text, "Удалить", "Отмена");
        }));
        // «Открыть» и «Сохранить…» у вложения
        w.on_open_attachment(l.with(w, |w, l, i| {
            let key = l.state.borrow().attachments.key_at(i);
            App::open_attachment(w, &l.state, &l.inbox, key);
        }));
        w.on_save_attachment(l.with(w, |w, l, i| {
            let key = l.state.borrow().attachments.key_at(i);
            App::save_attachment(w, &l.state, &l.inbox, key);
        }));
    }

    /// Вопрос поверх доски.
    fn wire_dialog(&self) {
        let (l, w) = (self.links(), &self.window);
        w.on_dialog_accept(l.on(w, |w, l| App::accept(w, &l.state, &l.inbox, &l.save))); // «Удалить» / «Перенести»
        w.on_dialog_decline(l.on(w, |w, l| App::decline(w, &l.state, &l.save))); // «Оставить» (у удаления — «Отмена»: ничего)
        // Esc и «Закрыть»: ничего не решено
        w.on_dialog_close(l.on(w, |w, l| {
            let mut st = l.state.borrow_mut();
            st.dialogs.asking = Ask::Nothing;
            w.set_dialog_open(false);
            App::next_dialog(w, &mut st);
        }));
    }

    /// Окно быстрого добавления.
    fn wire_capture(&self) {
        let (l, w, c) = (self.links(), &self.window, &self.capture);
        w.on_new_ticket(l.on(c, |c, l| App::show_capture_in(c, &l.state, &l.inbox, &l.main)));
        c.on_edited(l.with(c, |c, l, text: SharedString| {
            App::capture_edited(&l.state, &l.inbox, &l.main, &text);
            App::show_capture_in_window(c, &l.state.borrow());
        }));
        c.on_set_priority(l.with(c, |c, l, level: i32| {
            let Some(&p) = Priority::ALL.get(level as usize) else { return };
            l.state.borrow_mut().capture.priority = p;
            c.set_priority_level(level);
        }));
        let hide = |c: &CaptureWindow| {
            let _ = c.hide(); // не спряталось — нажмут ещё раз
        };
        c.on_cancel(l.on(c, move |c, _| hide(c)));
        c.on_deactivated(l.on(c, move |c, _| hide(c)));
        c.on_accepted(l.on(c, move |c, l| {
            hide(c);
            let Some(w) = l.main.upgrade() else { return };
            let key = {
                let mut st = l.state.borrow_mut();
                let text = st.capture.text.trim().to_string();
                if text.is_empty() || st.store.is_none() {
                    return;
                }
                let t = capture::add_from_capture(&text, st.capture.priority, &st.parser, &st.settings, now());
                let key = t.id.clone();
                let id = t.intraservice_id;
                st.board.insert(t);
                App::allow_on_sync(&mut st, &id.into_iter().collect::<Vec<_>>()); // вернули руками удалённую — снова ведём
                key
            };
            App::show_added(&w, &l.state, &l.inbox, &l.save, &key);
        }));
    }
}
