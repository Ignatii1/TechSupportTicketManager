//! Настройки, применённые на лету: то же и в том же порядке, что `App.ApplySettings` и `MainViewModel.ApplySettings` у C#
//! (`App.xaml.cs`, `MainViewModel.cs`, `QuickCaptureViewModel.cs`, `SearchViewModel.cs`). Окно «Настройки» уже записало файл;
//! здесь пишется только то, что пишет и C#: учётная запись в настройках и забытая отметка выгрузки.

use super::autosync::save_settings;
use super::*;
use crate::autosync::skip;
use crate::settings::form::account_changed;

impl App {
    /// Как собирать клиента из настроек (проверки — вместо DPAPI: на Linux пароль не расшифровать); None — клиента нет.
    pub fn use_client_maker(&self, make: impl Fn(&Settings) -> Option<intraservice::Client> + 'static) {
        self.state.borrow_mut().outside.client_maker = Some(Rc::new(make));
    }

    /// Кого позвать после того, как приложение применило настройки (main.rs: таймер, клавиша, предупреждение об http): один
    /// вызов на каждое применение, доска к этому часу уже новая.
    pub fn on_settings_applied(&self, host: impl Fn(&Settings) + 'static) {
        self.state.borrow_mut().outside.applied = Some(Rc::new(host));
    }

    /// Клиент Интрасервиса есть (адрес, логин и пароль заданы и пароль расшифровался): main.rs по нему решает, предупреждать ли об http.
    pub fn has_client(&self) -> bool {
        self.state.borrow().client.is_ok()
    }

    /// Новые настройки (окно их уже записало) — в работу сразу, без перезапуска.
    pub fn apply_settings(&self, new: Settings) {
        let (account_moved, switched_mode, before) = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let old = std::mem::replace(&mut st.settings, new);
            let account_moved = account_changed(&old, &st.settings);
            st.marking.settings_changed(&old, &st.settings);
            // клиент — из новых настроек, один раз
            let before =
                std::mem::replace(&mut st.client, client_for(st.journal.as_deref(), &st.settings, st.outside.client_maker.as_ref()));
            self.show_mode_of(&st.settings); // раньше доски и панели: они рисуются уже по нему
            self.window.set_hotkey_text(st.settings.hotkey.as_str().into());
            self.capture.set_hotkey_text(st.settings.hotkey.as_str().into()); // подвал окна добавления
            st.asks.me = None;
            st.sync.generation += 1; // «кто я» — заново, и у захода, что идёт сейчас
            if let Some(memory) = &mut st.sync.memory {
                memory.me = None;
            }
            // настройки прочитаны хорошие — «settings.json не прочитан…» в шапке больше не нужно
            if !st.header.settings_problem.is_empty() {
                let head = format!("{}. ", st.header.settings_problem);
                st.header.notice = st.header.notice.strip_prefix(&head).unwrap_or(&st.header.notice).to_string();
                st.header.settings_problem.clear();
                App::show_notice(&self.window, st);
            }
            st.parser = LinkParser::new(&st.settings.id_pattern);
            let switched_mode = old.use_intraservice != st.settings.use_intraservice;
            if switched_mode {
                self.forget_mode(st);
            }
            st.capture.forget_lookup();
            // переписка прежнего ответа не годится всегда; свежесть карточек и размеры вложений — только у другой учётной записи
            // (лимит, пороги их не меняют: `ForgetPanelLookups`)
            st.conversations.clear();
            if account_moved {
                st.reading.at.clear();
                st.attachments.forget_idle();
            }
            let cleared = App::forget_account(st);
            if account_moved {
                st.exports.line.clear(); // строка прежней учётной записи в подсказке трея ни к чему (`ForgetExport`)
                st.known_rows.clear(); // номера прежнего сервера — другие заявки
            }
            self.exports_applied(st, &old, account_moved);
            if st.settings.auto_sync_minutes <= 0 || st.client.is_err() {
                st.sync.last = Default::default(); // прежнее «обновлено» уже ни к чему
            }
            App::updates_applied(&self.window, st);
            App::reply_settings_applied(&self.window, st, account_moved);
            App::refresh_in(st, now());
            App::show_panel_in(&self.window, st, false);
            App::show_sync_state(&self.window, st);
            st.dirty |= cleared;
            (account_moved, switched_mode, before)
        };
        if self.state.borrow().dirty {
            App::changed_all(&self.window, &self.state, &self.save_timer, Scope::Nothing, &[""]);
        }
        if switched_mode {
            self.mode_applied(before);
        }
        if account_moved {
            self.forget_found(true);
            let mut st = self.state.borrow_mut();
            if !st.settings.base_url.trim().is_empty() {
                save_settings(&mut st); // номера в `LastSearch` забыты — на диск (адреса нет — не затираем непрочитанный файл)
            }
        }
        // открытая переписка — заново, не дожидаясь паузы (`LoadComments(SelectedTicket)`)
        let selected = self.window.get_selected_key().to_string();
        if !selected.is_empty() && !App::quiet_read(&self.window, &self.state, &self.inbox, &selected, false) {
            App::probe_next(&self.window, &self.state, &self.inbox);
        }
        let (host, settings) = {
            let st = self.state.borrow();
            (st.outside.applied.clone(), st.settings.clone())
        };
        if let Some(host) = host {
            host(&settings);
        }
        App::base_changed(&self.state); // папка базы, автообновление, выгрузка: и окно поиска говорит о них в шапке
    }

    /// Интрасервис включили или выключили: что относилось к прежнему режиму, забыто.
    fn forget_mode(&self, st: &mut State) {
        st.reading.said = Default::default(); // «обновляю…» и ошибки прежнего режима
        st.conversations.forget_shown(); // раздела на экране нет — и «прочитано» ставить не по чему
        st.attachments.restart(); // размер, что ещё спрашивают, спросим снова, когда включат
        st.sync.click = None; // уведомление о закрытых: перенести их предлагал Интрасервис
        let parser = st.parser.clone();
        st.capture.set_alone(st.alone(), &parser);
        App::show_capture_in_window(&self.capture, st);
    }

    /// Режим другой, и состояние уже новое: поиск, запросы в пути, фокус.
    fn mode_applied(&self, before: Result<Arc<intraservice::Client>, String>) {
        // найденное и справочники — заново, запомненные условия (та же учётная запись) целы; искать не у кого — окно ни к чему
        self.forget_found(false);
        // F5 или заход посреди доски: впереди ещё запросы. После того как выгрузкам сказали «остановиться»: отказы закрытого клиента
        // для них — остановка, а не сбой сервера
        if let Ok(client) = before {
            client.close();
        }
        if self.state.borrow().alone() {
            let _ = self.finder.hide();
        }
        // поле с фокусом могло уйти вместе с разделом; у быстрого поиска поверх доски фокус свой
        if !self.window.get_palette_open() {
            self.window.invoke_focus_board();
        }
    }

    /// Выгрузка под новыми настройками: заход, что ещё идёт, не нужен, если она не может идти или учётная запись, папка, галочки другие.
    fn exports_applied(&self, st: &mut State, old: &Settings, account_moved: bool) {
        // выключили выгрузку — отметку забываем: включат — неделя назад, как обещает подсказка
        if !st.settings.auto_export_closed && st.settings.auto_export_since.is_some() {
            autoexport::forget_mark(&mut st.settings);
            save_settings(st);
        }
        let folder_moved = !autoexport::same_folder(&old.knowledge_dir, &st.settings.knowledge_dir, &st.data_dir);
        if folder_moved {
            // папка базы — одна на всех: окно поиска, показанное раньше, выгружало бы в прежнюю и вернуло бы её в настройки, а
            // выгрузка, что уже идёт, прежнюю назад не вернёт
            self.finder.set_folder(st.settings.knowledge_path(&st.data_dir).to_string_lossy().as_ref().into());
            st.finder.export_dir.clear();
        }
        let moved = account_moved || folder_moved;
        if moved {
            st.centre.forget();
        }
        if moved || !open_can_run(st) {
            st.silence.forget(); // доска ниже рисуется заново — уже без отметок
        }
        let switched = (old.auto_export_closed, old.knowledge_open_tickets, old.knowledge_git_push)
            != (st.settings.auto_export_closed, st.settings.knowledge_open_tickets, st.settings.knowledge_git_push);
        if moved || switched || !export_can_run(st) {
            st.exports.stop.store(true, Ordering::SeqCst);
            st.exports.stop = Arc::default();
        }
        // ponytail: состояние выгрузки (кто я, «не мои», сбои, отдых зеркала) начинается заново — у C# оно живёт дольше; цена —
        // один лишний круг после сохранения настроек. Заход, что шёл на прежнем состоянии, отдаёт свою отметку уже новому
        // (`Message::AutoExport`), так что отметка не откатывается
        st.exports.state = Arc::new(Mutex::new(AutoExport::new(&st.settings, &st.data_dir, st.journal.clone())));
        if !export_can_run(st) {
            st.exports.line.clear();
        }
    }

    /// Режим и названия колонок — окнам, где о них есть слова: глобальное свойство Slint у каждого окна своё.
    pub(super) fn show_mode(&self) {
        self.show_mode_of(&self.state.borrow().settings);
    }

    fn show_mode_of(&self, s: &Settings) {
        fn tell<'a, W>(w: &'a W, s: &Settings)
        where
            W: ComponentHandle,
            Mode<'a>: slint::Global<'a, W>,
        {
            let columns = s.columns();
            let names = |name: &dyn Fn(Status) -> SharedString| ModelRc::from(Status::ALL.map(name));
            let mode = w.global::<Mode>();
            mode.set_alone(!s.use_intraservice);
            mode.set_titles(names(&|status| columns.title(status).into()));
            mode.set_own(names(&|status| columns.own(status).into()));
        }
        tell(&self.window, s);
        tell(&self.capture, s);
        tell(&self.settings, s);
        tell(&self.centre, s);
    }

    /// Правило учётной записи: чужая «была моей», пропуски и отметка выгрузки забываются; новая — в настройки и, если адрес
    /// задан, на диск (не прочитанный при запуске `settings.json` так не затереть). Возвращает, менялась ли доска.
    fn forget_account(st: &mut State) -> bool {
        let stamp = st.settings.auto_sync_account.clone();
        let mut changed = false;
        if skip::apply_account(&mut st.settings) {
            let keys: Vec<String> = st.board.all().filter(|t| t.assigned_to_me.is_some()).map(|t| t.id.clone()).collect();
            changed = !keys.is_empty();
            for key in &keys {
                if let Some(t) = st.board.find_mut(key) {
                    t.assigned_to_me = None;
                }
            }
        }
        if st.settings.auto_sync_account != stamp && !st.settings.base_url.trim().is_empty() {
            save_settings(st);
        }
        changed
    }
}
