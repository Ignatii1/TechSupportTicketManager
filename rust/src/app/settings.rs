//! Окно «Настройки» — как `SettingsWindow` и `SettingsViewModel` у C# (`Views/SettingsWindow.xaml(.cs)`,
//! `ViewModels/SettingsViewModel.cs`, `App.xaml.cs` ~321-331). Правила формы — `settings::form` (ошибки, запись в копию
//! настроек); здесь только окно: заполнить, показать ошибки, «Сохранить», «Проверить подключение». Окно одно; закрытое
//! (кнопка, Esc, крестик) забывает правки: следующее открытие заполняет форму заново из сохранённого.

use super::*;
use crate::diagnostics::{self, Use};
use crate::export::AttachmentScope;
use crate::export::closed::{BUDGET, ExportReach};
use crate::reply::{lines, usual};
use crate::settings::form::{self, Form};

/// Боевое шифрование пароля — DPAPI; на Linux его нет (как у `dpapi::unprotect`), и пароль набрать можно, а сохранить нет.
pub(super) fn default_protector() -> Protector {
    #[cfg(windows)]
    return Rc::new(dpapi::protect);
    #[cfg(not(windows))]
    return Rc::new(|_: &str| Err("пароль шифруется только в Windows (DPAPI)".to_string()));
}

/// Ответ потока «Проверить подключение»: чей он (`settings_gen`), с какой формой спрошено и что ответил сервер.
struct Checked {
    gen_: u64,
    form: Form,
    result: Result<(), String>,
}

/// То же — у «Проверить» раздела «Маркировка»: сервер ответил словами.
struct MarkingChecked {
    gen_: u64,
    form: Form,
    result: Result<String, String>,
}

/// Слабые ручки приложения для обратных вызовов окна: сильные дали бы круг (окно → обратный вызов → приложение → окно).
pub(super) struct WeakApp {
    window: slint::Weak<MainWindow>,
    capture: slint::Weak<CaptureWindow>,
    finder: slint::Weak<SearchWindow>,
    settings: slint::Weak<SettingsWindow>,
    centre: slint::Weak<CentreWindow>,
    finder_inbox: Arc<Mutex<Vec<finder::Found>>>,
    state: Rc<RefCell<State>>,
    inbox: Arc<Mutex<Vec<Message>>>,
    save_timer: Rc<Timer>,
    lookup_timer: Rc<Timer>,
    palette_tools: Rc<palette::Tools>,
}

impl WeakApp {
    pub(super) fn upgrade(&self) -> Option<App> {
        Some(App {
            window: self.window.upgrade()?,
            capture: self.capture.upgrade()?,
            finder: self.finder.upgrade()?,
            settings: self.settings.upgrade()?,
            centre: self.centre.upgrade()?,
            finder_inbox: self.finder_inbox.clone(),
            state: self.state.clone(),
            inbox: self.inbox.clone(),
            save_timer: self.save_timer.clone(),
            lookup_timer: self.lookup_timer.clone(),
            palette_tools: self.palette_tools.clone(),
        })
    }
}

/// Строка «Какие» → охват (порядок списка окна — как у C# `ReachChoices`).
fn reach_of(index: i32) -> ExportReach {
    match index {
        1 => ExportReach::Closed,
        2 => ExportReach::All,
        _ => ExportReach::Mine,
    }
}

fn reach_index(reach: ExportReach) -> i32 {
    match reach {
        ExportReach::Closed => 1,
        ExportReach::All => 2,
        _ => 0,
    }
}

/// Строка «Вложения» → кому качать (порядок — как у C# `AttachmentChoices`).
fn attachments_of(index: i32) -> AttachmentScope {
    match index {
        1 => AttachmentScope::All,
        2 => AttachmentScope::None,
        _ => AttachmentScope::Mine,
    }
}

fn attachments_index(scope: AttachmentScope) -> i32 {
    match scope {
        AttachmentScope::All => 1,
        AttachmentScope::None => 2,
        _ => 0,
    }
}

/// Что сейчас в полях окна.
fn read_form(w: &SettingsWindow) -> Form {
    Form {
        hotkey: w.get_hotkey().into(),
        id_pattern: w.get_id_pattern().into(),
        hide_done_days: w.get_hide_done_days().into(),
        wip_limit: w.get_wip_limit().into(),
        overdue_days: w.get_overdue_days().into(),
        silent_days: w.get_silent_days().into(),
        base_url: w.get_base_url().into(),
        login: w.get_login().into(),
        password: w.get_password().into(),
        auto_sync_minutes: w.get_auto_sync_minutes().into(),
        auto_export_closed: w.get_auto_export_closed(),
        auto_export_reach: reach_of(w.get_reach_index()),
        knowledge_attachments: attachments_of(w.get_attachments_index()),
        knowledge_open_tickets: w.get_knowledge_open_tickets(),
        knowledge_git_push: w.get_knowledge_git_push(),
        knowledge_image_text: w.get_knowledge_image_text(),
        use_intraservice: w.get_use_intraservice(),
        check_updates: w.get_check_updates(),
        diagnostics_report: w.get_diagnostics_report(),
        column_titles: [w.get_title_inbox(), w.get_title_work(), w.get_title_waiting(), w.get_title_done()].map(String::from),
        allow_reply: w.get_allow_reply(),
        allow_status_offer: w.get_allow_status_offer(),
        marking_url: w.get_marking_url().into(),
        marking_login: w.get_marking_login().into(),
        marking_password: w.get_marking_password().into(),
        reply_phrases: w.get_reply_phrases().into(),
    }
}

/// Пояснение под «Какие» (`AutoExportNote`): что уходит, как часто и куда.
fn auto_export_note(reach: ExportReach, folder: &str) -> String {
    if !matches!(reach, ExportReach::Closed | ExportReach::All) {
        return format!(
            "При каждом автообновлении закрытые заявки, где вы исполнитель, инициатор, наблюдатель или участник (комментарий, смена статуса), \
             уходят в папку выгрузки: {folder} (её меняют в окне «Поиск заявок»). Неизменённые не перечитываются; после включения — \
             за последнюю неделю (выключили и включили снова — опять с недели назад), раньше — выгрузкой из «Поиска заявок». \
             С автообновлением 0 минут не выгружает."
        );
    }
    let closed = reach == ExportReach::Closed;
    format!(
        "Зеркало: в базу — {} а не только ваши. Сначала один раз — полная выгрузка из «Поиска заявок»: «Сбросить» (запомненные условия \
         сузили бы её), {}, «Не больше, заявок» — 0; она грузит тысячи заявок без порций, по 4 разом (можно на ночь). Дальше зеркало раз в \
         час берёт только изменившиеся: отстало — догоняет при каждом автообновлении, по {BUDGET} заявок за заход; уже выгруженные и не \
         изменившиеся не перечитываются. Без полной выгрузки зеркало возьмёт только последнюю неделю. Вложения — только ваших заявок. \
         Папка выгрузки: {folder} (её меняют в окне «Поиск заявок»). С автообновлением 0 минут не выгружает.",
        if closed {
            "все закрытые заявки, что вам видны,"
        } else {
            "все заявки, что вам видны, и открытые (изменилась — файл обновится),"
        },
        if closed { "статус «Закрытые»" } else { "статус «Любой»" },
    )
}

/// Ошибки под полями, предупреждение про http и пояснение выгрузки — по тому, что сейчас в полях.
fn show_errors(w: &SettingsWindow, st: &State) {
    let f = read_form(w);
    let e = form::check(&f);
    w.set_hotkey_error(e.hotkey.into());
    w.set_id_pattern_error(e.id_pattern.into());
    w.set_hide_done_days_error(e.hide_done_days.into());
    w.set_wip_limit_error(e.wip_limit.into());
    w.set_overdue_days_error(e.overdue_days.into());
    w.set_silent_days_error(e.silent_days.into());
    w.set_base_url_error(e.base_url.into());
    w.set_auto_sync_minutes_error(e.auto_sync_minutes.into());
    w.set_base_url_warning(form::http_warning(&f).into());
    w.set_marking_url_error(e.marking_url.into());
    w.set_reply_phrases_error(e.reply_phrases.into());
    w.set_marking_url_warning(form::marking_http_warning(&f).into());
    w.set_marking_password_error(form::marking_password_error(&f, &st.settings).into());
    let folder = st.settings.knowledge_path(&st.data_dir);
    w.set_auto_export_note(auto_export_note(f.auto_export_reach, &folder.to_string_lossy()).into());
}

/// Свежая форма из сохранённых настроек (пароль пуст); ни результата проверки, ни ошибки записи.
fn fill(w: &SettingsWindow, st: &State) {
    let f = Form::of(&st.settings);
    w.set_hotkey(f.hotkey.into());
    w.set_id_pattern(f.id_pattern.into());
    w.set_hide_done_days(f.hide_done_days.into());
    w.set_wip_limit(f.wip_limit.into());
    w.set_overdue_days(f.overdue_days.into());
    w.set_silent_days(f.silent_days.into());
    w.set_base_url(f.base_url.into());
    w.set_login(f.login.into());
    w.set_password(f.password.into());
    w.set_auto_sync_minutes(f.auto_sync_minutes.into());
    w.set_auto_export_closed(f.auto_export_closed);
    w.set_reach_index(reach_index(f.auto_export_reach));
    w.set_attachments_index(attachments_index(f.knowledge_attachments));
    w.set_knowledge_open_tickets(f.knowledge_open_tickets);
    w.set_knowledge_git_push(f.knowledge_git_push);
    w.set_knowledge_image_text(f.knowledge_image_text);
    w.set_use_intraservice(f.use_intraservice);
    w.set_check_updates(f.check_updates);
    w.set_diagnostics_report(f.diagnostics_report);
    w.set_allow_reply(f.allow_reply);
    w.set_allow_status_offer(f.allow_status_offer);
    let [inbox, work, waiting, done] = f.column_titles;
    w.set_title_inbox(inbox.into());
    w.set_title_work(work.into());
    w.set_title_waiting(waiting.into());
    w.set_title_done(done.into());
    w.set_marking_url(f.marking_url.into());
    w.set_marking_login(f.marking_login.into());
    w.set_marking_password(f.marking_password.into());
    w.set_reply_phrases(f.reply_phrases.into());
    w.set_usual_phrases(lines(&usual()).into());
    let placeholder =
        |stored: &str| if stored.is_empty() { "Пароль" } else { "сохранён — пусто, чтобы не менять" };
    w.set_password_placeholder(placeholder(&st.settings.password_protected).into());
    w.set_marking_password_placeholder(placeholder(&st.settings.marking_password_protected).into());
    w.set_check_result("".into());
    w.set_checking(false);
    w.set_marking_check_result("".into());
    w.set_marking_checking(false);
    w.set_save_error("".into());
    show_errors(w, st);
}

/// Показать окно: открытое только выходит вперёд (правки на месте), закрытое заполняется заново.
fn show_in(w: &SettingsWindow, state: &Rc<RefCell<State>>) {
    let fresh = !w.window().is_visible();
    if fresh {
        let mut st = state.borrow_mut();
        st.checks.connection += 1; // ответ проверки из прежнего открытия уже не сюда
        st.checks.marking += 1;
        fill(w, &st);
        App::show_diagnosis(w);
        diagnostics::used(Use::Settings);
    }
    repaint::come_forward(w);
    if fresh {
        w.invoke_focus_first();
    }
}

/// «Сохранить»: ошибки в полях — отказ; запись не удалась — причина, настройки в памяти те же; иначе — в работу и закрыть.
fn save(app: &App) {
    let w = &app.settings;
    let form = read_form(w);
    if form::check(&form).any() || !form::marking_password_error(&form, &app.state.borrow().settings).is_empty() {
        w.set_save_error("Исправьте поля с ошибками".into());
        return;
    }
    // ponytail: C# сначала меняет настройки в памяти, потом пишет; здесь пишется копия, и неудача ничего не применяет
    let saved = {
        let st = app.state.borrow();
        if st.store.is_none() {
            // доска только для чтения ничего не пишет — и settings.json тоже
            Err("доска только для чтения, настройки не записываются".to_string())
        } else {
            form::apply(&st.settings, &form, &*st.outside.protector).and_then(|mut new| new.save(&st.data_dir).map(|()| new))
        }
    };
    match saved {
        Err(reason) => w.set_save_error(format!("Не удалось сохранить: {reason}").into()),
        Ok(new) => {
            w.set_save_error("".into());
            app.apply_settings(new);
            let _ = w.hide();
        }
    }
}

/// «Проверить подключение» (`CheckAsync`): по форме, не по сохранённому; запрос — в потоке.
fn check_connection(w: &SettingsWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Checked>>>) {
    if w.get_checking() {
        return;
    }
    let form = read_form(w);
    let mut guard = state.borrow_mut();
    let st = &mut *guard;
    if let Err(text) = form::connection_input(&form, !st.settings.password_protected.is_empty()) {
        w.set_check_result(text.into());
        return;
    }
    // клиент — из настроек, как их запишет «Сохранить» (набранный пароль зашифрован), но ничего не сохраняется
    // — только адрес, логин и пароль формы (`CheckAsync`): чужое поле с ошибкой проверке не помеха, поэтому не `form::apply`
    let account = || {
        let mut s = st.settings.clone();
        s.use_intraservice = form.use_intraservice;
        s.base_url = form.base_url.trim().into();
        s.login = form.login.trim().into();
        if !form.password.is_empty() {
            s.password_protected = (*st.outside.protector)(&form.password)?;
        }
        Ok::<_, String>(s)
    };
    let client = account().and_then(|s| client_for(None, &s, st.outside.client_maker.as_ref()));
    let client = match client {
        Ok(client) => client,
        Err(e) => {
            w.set_check_result(format!("Не удалось: {e}").into());
            return;
        }
    };
    st.checks.connection += 1;
    let gen_ = st.checks.connection;
    w.set_check_result("Проверяю…".into());
    w.set_checking(true);
    let tell = work::teller(inbox, w, |w| w.invoke_deliver());
    work::ask(Job::CheckConnection, move || client.check(), move |result| tell(Checked { gen_, form: form.clone(), result }));
}

/// Ответ потока: показан, только если окно то же, открыто и форма та, с которой спросили.
fn deliver(w: &SettingsWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Checked>>>) {
    let answers = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
    for a in answers {
        if !taken(&mut state.borrow_mut().checks.connection, a.gen_) || !w.window().is_visible() {
            continue;
        }
        w.set_checking(false);
        let text = if read_form(w) != a.form {
            String::new() // правили, пока шёл запрос: ответ про другие значения
        } else {
            match a.result {
                Ok(()) => "Подключение есть".to_string(),
                Err(e) => format!("Не удалось: {e}"),
            }
        };
        w.set_check_result(text.into());
    }
}

/// «Проверить» раздела «Маркировка»: по форме, пустым вопросом; ничего не сохраняется.
fn check_marking(w: &SettingsWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<MarkingChecked>>>) {
    if w.get_marking_checking() {
        return;
    }
    let form = read_form(w);
    let mut guard = state.borrow_mut();
    let st = &mut *guard;
    if let Err(text) = form::marking_input(&form, &st.settings) {
        w.set_marking_check_result(text.into());
        return;
    }
    let mut s = st.settings.clone();
    let client = match form::put_marking(&mut s, &form, &*st.outside.protector).and_then(|()| st.marking.client(&s)) {
        Ok(client) => client,
        Err(e) => {
            w.set_marking_check_result(format!("Не удалось: {e}").into());
            return;
        }
    };
    // второй проверки в этом открытии нет, пока идёт первая, а ответ номер расходует — номера открытия хватает
    let gen_ = st.checks.marking;
    w.set_marking_check_result("Проверяю…".into());
    w.set_marking_checking(true);
    let tell = work::teller(inbox, w, |w| w.invoke_deliver_marking());
    work::ask(Job::CheckMarking, move || client.check(), move |result| tell(MarkingChecked { gen_, form: form.clone(), result }));
}

/// Ответ о маркировке: показан, только если окно то же, открыто и в её полях то, с чем спросили.
fn deliver_marking(w: &SettingsWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<MarkingChecked>>>) {
    let answers = std::mem::take(&mut *inbox.lock().unwrap_or_else(|e| e.into_inner()));
    let asked = |f: Form| (f.marking_url, f.marking_login, f.marking_password);
    for a in answers {
        if !taken(&mut state.borrow_mut().checks.marking, a.gen_) || !w.window().is_visible() {
            continue;
        }
        w.set_marking_checking(false);
        let text = match a.result {
            _ if asked(read_form(w)) != asked(a.form) => String::new(),
            Ok(said) => format!("Адрес и пароль верны. Сервер ответил: {said}"),
            Err(e) => format!("Не удалось: {e}"),
        };
        w.set_marking_check_result(text.into());
    }
}

/// Две проверки окна «Настройки».
#[derive(Default)]
pub(super) struct Checks {
    /// Какое «открытие» окна «Настройки» и какая проверка в нём идёт: ответ потока чужого поколения не показывается.
    pub connection: u64,
    /// Какое «открытие» окна «Настройки» — для «Проверить» раздела «Маркировка».
    pub marking: u64,
}

impl App {
    pub(super) fn downgrade(&self) -> WeakApp {
        WeakApp {
            window: self.window.as_weak(),
            capture: self.capture.as_weak(),
            finder: self.finder.as_weak(),
            settings: self.settings.as_weak(),
            centre: self.centre.as_weak(),
            finder_inbox: self.finder_inbox.clone(),
            state: self.state.clone(),
            inbox: self.inbox.clone(),
            save_timer: self.save_timer.clone(),
            lookup_timer: self.lookup_timer.clone(),
            palette_tools: self.palette_tools.clone(),
        }
    }

    /// Окно «Настройки» (шестерёнка, пункт трея): одно; открытое — вперёд, закрытое — с формой из сохранённого.
    pub fn show_settings(&self) {
        show_in(&self.settings, &self.state);
    }

    /// Галочки базы переключили в окне «База знаний»: форма «Настроек», если она открыта, показывает то же.
    pub(super) fn show_knowledge_switches(&self, s: &Settings) {
        self.settings.set_knowledge_open_tickets(s.knowledge_open_tickets);
        self.settings.set_auto_export_closed(s.auto_export_closed);
        self.settings.set_knowledge_git_push(s.knowledge_git_push);
        self.settings.set_knowledge_image_text(s.knowledge_image_text);
    }

    /// Чем шифровать набранный пароль (проверки — вместо DPAPI: на Linux его нет); боевое — `dpapi::protect`.
    pub fn use_protector(&self, protect: impl Fn(&str) -> Result<String, String> + 'static) {
        self.state.borrow_mut().outside.protector = Rc::new(protect);
    }

    pub(super) fn wire_settings(&self) {
        self.wire_diagnostics();
        let weak = self.settings.as_weak();
        self.settings.on_latin_key(move |text| weak.upgrade().is_some_and(|w| keys::press_latin(w.window(), &text)));
        let (sw, state) = (self.settings.as_weak(), self.state.clone());
        self.window.on_open_settings(move || {
            if let Some(w) = sw.upgrade() {
                show_in(&w, &state);
            }
        });
        let (sw, state) = (self.settings.as_weak(), self.state.clone());
        self.settings.on_edited(move || {
            if let Some(w) = sw.upgrade() {
                show_errors(&w, &state.borrow());
            }
        });
        let app = self.downgrade();
        self.settings.on_save(move || {
            if let Some(app) = app.upgrade() {
                save(&app);
            }
        });
        let weak = self.settings.as_weak();
        self.settings.on_cancel(move || {
            if let Some(w) = weak.upgrade() {
                let _ = w.hide();
            }
        });
        let inbox: Arc<Mutex<Vec<MarkingChecked>>> = Arc::default();
        let (sw, state, answers) = (self.settings.as_weak(), self.state.clone(), inbox.clone());
        self.settings.on_check_marking(move || sw.upgrade().into_iter().for_each(|w| check_marking(&w, &state, &answers)));
        let (sw, state) = (self.settings.as_weak(), self.state.clone());
        self.settings.on_deliver_marking(move || sw.upgrade().into_iter().for_each(|w| deliver_marking(&w, &state, &inbox)));
        let inbox: Arc<Mutex<Vec<Checked>>> = Arc::default();
        let (sw, state, answers) = (self.settings.as_weak(), self.state.clone(), inbox.clone());
        self.settings.on_check_connection(move || {
            if let Some(w) = sw.upgrade() {
                check_connection(&w, &state, &answers);
            }
        });
        let (sw, state) = (self.settings.as_weak(), self.state.clone());
        self.settings.on_deliver(move || {
            if let Some(w) = sw.upgrade() {
                deliver(&w, &state, &inbox);
            }
        });
    }
}
