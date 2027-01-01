//! «В базу знаний» и «Всё найденное» из окна поиска: вопрос перед большой выгрузкой, ход, папка базы.

use super::*;

/// Доска только для чтения — программа ничего не пишет, и файлы базы знаний тоже.
pub const EXPORT_READ_ONLY: &str =
    "Доска только для чтения: выгрузка в файлы — только когда доска своя (пока её держит другая копия программы, ничего не пишется).";

/// Что выгружать: выбранные строки или всё найденное по условиям последнего поиска (предел; сколько найдено — для итога).
pub(super) enum Work {
    Rows(Vec<intraservice::Found>),
    Found { query: Box<intraservice::query::TaskQuery>, limit: i32, found: i32 },
}

/// Выгрузка найденного, что ждёт ответа на вопрос: запрос, предел, найдено, папка.
#[derive(Clone)]
pub(super) struct Pending {
    query: intraservice::query::TaskQuery,
    limit: i32,
    found: i32,
    dir: String,
}

/// Запомнить папку выгрузки в settings.json (`RememberFolder`): «knowledge» рядом с данными — пустой строкой, как её ни впиши
/// (переедет вместе с exe). Ответ — что дописать к итогу: автовыгрузка теперь пишет и сюда (папка у них общая) — только когда
/// она идёт и её отметка у другой папки; не записались настройки — и об этом.
pub(super) fn remember_folder(st: &mut State, dir: &str) -> String {
    let setting = if autoexport::same_folder(dir, "", &st.data_dir) { "" } else { dir };
    let s = &st.settings;
    let mut note = String::new();
    if s.auto_export_closed
        && s.auto_sync_minutes > 0
        && !autoexport::same_folder(s.auto_export_dir.as_deref().unwrap_or(&s.knowledge_dir), setting, &st.data_dir)
    {
        note.push_str("\nАвтовыгрузка теперь тоже пишет в эту папку (папка у них общая) и начнёт здесь с недели назад.");
    }
    let old = std::mem::replace(&mut st.settings.knowledge_dir, setting.to_string());
    // автовыгрузка берёт папку из настроек на каждом заходе, а отметку другой папки забывает (`AutoExportAsync`): состояние
    // выгрузки — заново, а заход, что идёт в прежнюю папку, остановлен (его итог всё равно отбросит `ExportStart::still`)
    // ponytail: как при сохранении настроек — отдых зеркала и «не мои» начинаются заново, цена — один лишний круг
    if !autoexport::same_folder(&old, setting, &st.data_dir) {
        st.exports.stop.store(true, Ordering::SeqCst);
        st.exports.stop = Arc::default();
        st.exports.state = Arc::new(Mutex::new(AutoExport::new(&st.settings, &st.data_dir, st.journal.clone())));
        st.centre.forget();
        App::change_silence(st, silence::Silence::forget); // отметки «молчат» — по файлам прежней папки
    }
    // ponytail: запись — как `autosync::save_settings` (один писатель, это окно), но с текстом ошибки для итога; общий
    // `save_settings` отдаёт только «вышло или нет»
    if st.store.is_some()
        && let Err(e) = st.settings.save(&st.data_dir)
    {
        log(st, &format!("Не удалось сохранить settings.json: {e}"));
        note.push_str(&format!(
            "\nНастройки не сохранились ({e}): новая папка пока только в памяти — после перезапуска она останется, только если настройки до того сохранятся."
        ));
    }
    note
}

/// Папку базы — в Проводнике; нет её — создать. Доска только для чтения ничего не пишет и папку не создаёт: открывает, только
/// если она есть. Не вышло — причина для человека.
pub(in crate::app) fn open_folder_of(dir: &Path, writable: bool) -> Result<(), String> {
    if let Some(part) = export::files::bad_folder_part(dir) {
        return Err(export::files::bad_folder_message(&part));
    }
    let made = if writable { std::fs::create_dir_all(dir) } else { Ok(()) };
    let opened = made.and_then(|()| match dir.is_dir() {
        true => open_in_explorer(dir),
        false => Err(std::io::Error::other("папки нет")),
    });
    opened.map_err(|e| format!("Не открыть папку: {e}"))
}

/// Папка — в Проводнике (Windows): оболочкой, как у C# (`UseShellExecute`), а не программой «explorer» — её Windows искала бы
/// сначала в папке прототипа. На других системах прототип не живёт.
#[cfg(windows)]
pub(super) fn open_in_explorer(dir: &Path) -> std::io::Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    // SAFETY: строки живут до конца вызова
    let code = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(dir.as_os_str()), None, None, SW_SHOWNORMAL) };
    // больше 32 — открыто; иначе ответ и есть код ошибки (ShellExecute не ставит last error)
    if code.0 as usize > 32 { Ok(()) } else { Err(std::io::Error::other(format!("ShellExecute: код {}", code.0 as usize))) }
}

#[cfg(not(windows))]
pub(super) fn open_in_explorer(_dir: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Окно выбора папки Windows (`IFileOpenDialog` с `FOS_PICKFOLDERS`, как `OpenFolderDialog` у C#): с папки `start`, заголовок
/// «Куда выгружать заявки». None — отмена или окно не открылось.
// ponytail: окно без хозяина — оно не привязано к окну поиска (у C# `ShowDialog(this)`); на Windows не проверено
#[cfg(windows)]
pub(in crate::app) fn pick_folder(start: &str) -> Option<String> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::core::{HSTRING, w};
    // SAFETY: COM-вызовы своего потока; строки живут до конца вызова, строка ответа освобождается один раз
    unsafe {
        // уже поднятый COM у потока окна — не ошибка (S_FALSE); разный режим — тоже: работаем в том, что есть
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let path = (|| {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
            dialog.SetTitle(w!("Куда выгружать заявки")).ok()?;
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None) {
                let _ = dialog.SetFolder(&item); // не вышло — выбор начнётся с другой папки
            }
            dialog.Show(None).ok()?; // «Отмена» — ошибка
            let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as _));
            path
        })();
        if initialized {
            CoUninitialize();
        }
        path
    }
}

/// Не Windows: прототип там не живёт — выбрать некому.
#[cfg(not(windows))]
pub(in crate::app) fn pick_folder(_start: &str) -> Option<String> {
    None
}

impl App {
    /// «В базу знаний» (`ExportSelected`): файлы отмеченных заявок (или показанной) — в папку базы знаний. Доска только для чтения —
    /// нет: прототип тогда ничего не пишет. «Кто я» не узнан — не начата: файл без роли сочли бы готовым.
    pub(super) fn export_selected(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &st.finder;
            let rows = f.acting();
            if f.copying || f.exporting || f.asking.is_some() || rows.is_empty() {
                return;
            }
            App::export_target(s, st).map(|dir| (Work::Rows(rows), dir))
        };
        match ready {
            Some((work, dir)) => App::start_export(s, state, inbox, work, dir),
            None => App::show_finder_state(s, &state.borrow()),
        }
    }

    /// «Выгрузить найденные» (`ExportFound`): всё найденное по этим условиям (не больше «Не больше, заявок»; 0 — все) —
    /// файлами в ту же папку. Много заявок (`CONFIRM_FROM` и больше) — сначала вопрос: это часы работы и тысячи запросов.
    pub(super) fn export_found(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &st.finder;
            let Some(resolved) = f.resolved.as_ref().filter(|_| App::can_export_found(f)) else { return };
            let query = resolved.query.clone();
            let limit = search::limit_of(&s.get_limit());
            let found = f.results.total; // за время выгрузки можно искать снова: к концу это уже другой список
            match export::run::invalid_limit(limit) {
                Some(bad) => {
                    st.finder.work_message = bad.into();
                    None
                }
                None => App::export_target(s, st).map(|dir| Pending { query, limit, found, dir }),
            }
        };
        let Some(pending) = ready else { return App::show_finder_state(s, &state.borrow()) };
        // сколько выгрузится самое большее: неизвестно (найдено «1 000+») — столько, сколько задано, а при 0 — сколько угодно
        let (found, limit) = (pending.found, pending.limit);
        let up_to = search::export_count(found, limit).unwrap_or(if limit == 0 { i32::MAX } else { limit });
        if up_to >= search::CONFIRM_FROM {
            let (title, text) = (search::confirm_title(found, limit), search::confirm_text(found, limit, &pending.dir));
            state.borrow_mut().finder.asking = Some((title, text, pending));
            return App::show_finder_state(s, &state.borrow());
        }
        App::start_found(s, state, inbox, pending);
    }

    /// Ответ на вопрос перед большой выгрузкой: «Выгрузить» — начать, «Отмена» и Esc — ничего не начато (`Confirm`).
    pub(super) fn answer(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, yes: bool) {
        let pending = state.borrow_mut().finder.asking.take().map(|(_, _, p)| p);
        s.invoke_focus_words(); // фокус был в вопросе — его больше нет
        match (pending, yes) {
            (Some(p), true) => App::start_found(s, state, inbox, p),
            (Some(_), false) => {
                state.borrow_mut().finder.work_message = "Выгрузка отменена.".into();
                App::show_finder_state(s, &state.borrow());
            }
            (None, _) => App::show_finder_state(s, &state.borrow()),
        }
    }

    pub(super) fn start_found(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, p: Pending) {
        // пока думали, могло стать нельзя (доска, клиент): проверить ещё раз
        if App::export_target(s, &mut state.borrow_mut()).is_none() {
            return App::show_finder_state(s, &state.borrow());
        }
        App::start_export(s, state, inbox, Work::Found { query: Box::new(p.query), limit: p.limit, found: p.found }, p.dir);
    }

    /// «Выгрузить найденные» можно (`CanExportFound`): не занято, поиск был, условия с тех пор не меняли, найдено что-то.
    pub(super) fn can_export_found(f: &Finder) -> bool {
        !f.copying && !f.exporting && f.asking.is_none() && f.resolved.is_some() && !f.stale && f.results.total > 0
    }

    /// Куда писать: доска своя, клиент есть, папка — полный путь без части с пробелом или точкой в конце; нет — причина
    /// строкой под кнопками и None.
    pub(super) fn export_target(s: &SearchWindow, st: &mut State) -> Option<String> {
        let dir = s.get_folder().trim().to_string();
        let why = match (&st.store, st.client.clone()) {
            (None, _) => EXPORT_READ_ONLY.to_string(),
            (_, Err(why)) => why,
            (_, Ok(_)) if !Path::new(&dir).is_absolute() => "Папка — полный путь, например D:\\Obsidian\\База\\Заявки".into(),
            (_, Ok(_)) if let Some(part) = export::files::bad_folder_part(Path::new(&dir)) => export::files::bad_folder_message(&part),
            (_, Ok(_)) => return Some(dir),
        };
        st.finder.work_message = why;
        None
    }

    /// Начать выгрузку в потоке: «кто я» (не узнан — не начата), потом движок; итог — строкой под кнопками (`FinishWork`).
    pub(super) fn start_export(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, work: Work, dir: String) {
        let (client, closed, settings, me, stop, generation, epoch, options) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Ok(client) = st.client.clone() else { return };
            let (closed, settings) = (st.settings.closed_names(), st.settings.clone());
            let f = &mut st.finder;
            f.exporting = true;
            f.export_stop = Arc::new(AtomicBool::new(false));
            next(&mut f.export_generation);
            f.work_message = export::run::STARTING.into();
            f.export_dir = dir.clone();
            f.folder_note.clear();
            (
                client,
                closed,
                settings,
                f.me.clone(),
                f.export_stop.clone(),
                f.export_generation,
                f.client_generation,
                st.exports.options.clone(),
            )
        };
        App::show_finder_state(s, &state.borrow());
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let export = move || {
            let me = match me.map_or_else(|| client.get_current_user(), Ok) {
                Ok(me) => me,
                Err(e) => {
                    let summary = format!("Выгрузка не начата: {e}");
                    tell(Found::Exported { generation, client: epoch, me: None, summary: summary.clone(), failed: true });
                    return Err(summary);
                }
            };
            // «Вложения в базу знаний» — из settings.json, как у C# `ContextAsync`
            let context = export::Context { me: Some(me.clone()), closed, attachments: settings.knowledge_attachments };
            let progress = |line: String| tell(Found::Exporting { generation, line });
            // папку запоминает окно, когда выгрузка и правда пошла — не раньше (`started` у `InTurnAsync`)
            let started = tell.clone();
            let started = export::run::Started::new(move || started(Found::Started { generation }));
            let options = export::run::Options { started: Some(started), ..options };
            let url = |id: i32| settings.ticket_url(id);
            let dir = Path::new(&dir);
            let (r, what, tail) = match work {
                Work::Rows(rows) => {
                    (export::run::export_rows(&client, &rows, dir, &url, &context, &progress, &stop, &options), "Выбрано", String::new())
                }
                Work::Found { query, limit, found } => (
                    export::run::export_found(&client, &query, limit, dir, &url, &context, &progress, &stop, &options),
                    "По отбору",
                    search::found_tail(found, limit),
                ),
            };
            let (summary, failed) = (export::run::summary(&r, what) + &tail, r.failed > 0 || !r.complete);
            // остановленная человеком — не сбой
            let done = if failed && !stop.load(Ordering::SeqCst) { Err(summary.clone()) } else { Ok(()) };
            tell(Found::Exported { generation, client: epoch, me: Some(me), summary, failed });
            done
        };
        work::work(Job::FindExport, export, move |why| {
            let summary = format!("Выгрузка прервана: {why}");
            fell(Found::Exported { generation, client: epoch, me: None, summary, failed: true });
        });
    }

    /// «Остановить» (`Stop`): выгрузка дописывает начатое и останавливается; копирование дочитывает начатое, в буфер — ничего.
    pub(super) fn stop(s: &SearchWindow, state: &Rc<RefCell<State>>) {
        {
            let mut st = state.borrow_mut();
            let f = &mut st.finder;
            if f.exporting {
                f.export_stop.store(true, Ordering::SeqCst);
                f.work_message = "Останавливаю — дописываю начатое…".into();
            } else if f.copying {
                // начатые чтения не прервать (у ureq нет отмены) — окно занято, пока они не кончатся, новых нет
                f.copy_stop.store(true, Ordering::SeqCst);
                f.work_message = "Останавливаю — дочитываю начатое…".into();
            }
        }
        App::show_finder_state(s, &state.borrow());
    }

    /// «Открыть» (`OpenFolder`): папку — в Проводнике (нет — создать).
    pub(super) fn open_folder(s: &SearchWindow, state: &Rc<RefCell<State>>) {
        let dir = s.get_folder().trim().to_string();
        if !Path::new(&dir).is_absolute() {
            return;
        }
        let writable = state.borrow().store.is_some();
        if let Err(why) = open_folder_of(Path::new(&dir), writable) {
            state.borrow_mut().finder.work_message = why;
            App::show_finder_state(s, &state.borrow());
        }
    }
}
