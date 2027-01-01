//! Тексты заявок для агента: прочитать одну для просмотра, «Копировать» отмеченные, помнить прочитанные три минуты.

use super::*;

/// Больше заявок в буфер не кладём (`MaxCopy`): в чат больше не поместится.
pub(super) const MAX_COPY: usize = 30;

/// Сколько показанный текст годится для «Копировать» (`TextTtl` у C#): дольше — список мог устареть вместе с «изменена».
pub(super) const TEXT_TTL: Duration = Duration::from_secs(180);

pub(super) const MAX_TEXTS: usize = 60;

/// Заявка, прочитанная «Копировать»: номер, «изменена» и она сама — в кэш просмотра.
pub(super) type CachedRead = (i32, intraservice::Date, Page);

/// Прочитанная заявка: текст, каким его увидит агент, и она же для человека — описание, переписка, вложения.
#[derive(Clone, Default)]
pub(in crate::app) struct Page {
    pub(super) text: String,
    pub(in crate::app) description: String,
    pub(in crate::app) comments: Vec<crate::conversation::Row>,
    pub(super) files: Vec<intraservice::TaskFile>,
}

/// Текст заявки для агента — что нужно потоку (`TextOfAsync` и `ContextAsync` у C#): клиент, строка, ссылка, закрытые
/// названия из настроек и «я», если уже знаем.
pub(in crate::app) struct TextJob {
    client: Arc<intraservice::Client>,
    row: intraservice::Found,
    /// У строки — только номер (карточка доски): всё остальное — из прочитанной карточки.
    bare: bool,
    url: String,
    closed: crate::rules::ClosedNames,
    me: Option<intraservice::User>,
}

impl TextJob {
    pub(in crate::app) fn of(st: &State, client: Arc<intraservice::Client>, row: intraservice::Found) -> TextJob {
        TextJob {
            url: st.settings.ticket_url(row.id),
            closed: st.settings.closed_names(),
            me: st.finder.me.clone(),
            client,
            row,
            bare: false,
        }
    }

    /// Заявка карточки доски: строки списка у неё нет.
    pub(in crate::app) fn of_number(st: &State, client: Arc<intraservice::Client>, id: i32) -> TextJob {
        TextJob { bare: true, ..TextJob::of(st, client, intraservice::Found { id, ..Default::default() }) }
    }

    /// В потоке: «я» не знаем — спросить (не вышло — текст без роли, не ошибка), потом текст.
    pub(in crate::app) fn run(self) -> (Option<intraservice::User>, Result<Page, String>) {
        let me = self.me.clone().or_else(|| self.client.get_current_user().ok());
        let page = self.page(&me);
        (me, page)
    }

    /// Заявка при уже известном «я» (пачка заявок спрашивает «кто я» один раз): карточка и вся история — одним чтением и для
    /// агента, и для человека.
    fn page(&self, me: &Option<intraservice::User>) -> Result<Page, String> {
        let context = export::Context { me: me.clone(), closed: self.closed.clone(), attachments: export::AttachmentScope::None };
        let task = self.client.get_task(self.row.id)?;
        let (events, truncated) = self.client.read_lifetime(self.row.id, export::MAX_LIFETIME_PAGES)?;
        let full = if self.bare { export::row_of(&task) } else { export::with_details(&self.row, &task) };
        Ok(Page {
            text: export::format(&full, &events, &self.url, &crate::board::now(), truncated, &context),
            description: full.description.unwrap_or_default().trim().to_string(),
            comments: crate::conversation::to_rows(&events),
            files: full.extra.and_then(|x| x.files).unwrap_or_default(),
        })
    }
}

/// Итог «Копировать» (`Copy` у C#): сколько заявок легло и сколько знаков (`Length` — в UTF-16), не прочитавшиеся —
/// сколько и первая; не легло ни одной — «Ничего не скопировано»; буфер занят — нажать ещё раз.
pub(super) fn summary(put: bool, texts: &[String], errors: &[String]) -> String {
    let failed = errors.first().map_or(String::new(), |first| format!("\nНе прочитались: {}. Первая ошибка — {first}", errors.len()));
    if texts.is_empty() {
        return format!("Ничего не скопировано.{failed}");
    }
    if !put {
        return "Буфер обмена занят другой программой — нажмите «Копировать» ещё раз.".into();
    }
    let chars = texts.iter().map(|t| t.encode_utf16().count()).sum::<usize>() + 2 * (texts.len() - 1);
    let (n, chars) = (i32::try_from(texts.len()).unwrap_or(i32::MAX), i32::try_from(chars).unwrap_or(i32::MAX));
    format!("В буфере обмена — заявок: {}, {} символов. Вставьте в чат.{failed}", search::thousands(n), search::thousands(chars))
}

/// Тексты — в буфер обмена одним куском, через пустую строку, и итог — в окно. Запись идёт без занятого состояния:
/// писатель (буфер Windows с повторами или подмена в проверках) не держит окно и может к нему обратиться.
pub(super) fn put_and_tell(state: &Rc<RefCell<State>>, texts: &[String], errors: &[String]) {
    let clipboard = state.borrow().outside.clipboard.clone();
    let put = !texts.is_empty() && clipboard(&texts.join("\n\n"));
    state.borrow_mut().finder.work_message = summary(put, texts, errors);
}

/// Текст строки: уже есть или его читать.
enum Text {
    Ready(String),
    Read(Box<TextJob>),
}

impl App {
    /// «Копировать» (`Copy`): тексты выбранных заявок — в буфер обмена, одна за другой, не больше 30. Текст в просмотре
    /// (заявка с тех пор не менялась) берётся как есть, остальные читаются в потоке — по 4 разом, «кто я» — один раз.
    pub(super) fn copy(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &st.finder;
            // под вопросом ничего не начинается: у C# он — окно поверх (модальное)
            if f.copying || f.exporting || f.asking.is_some() {
                return;
            }
            let rows = f.acting();
            match st.client.clone() {
                Err(why) => {
                    st.finder.work_message = why;
                    None
                }
                Ok(_) if rows.is_empty() => return,
                Ok(_) if rows.len() > MAX_COPY => {
                    st.finder.work_message = format!(
                        "В буфер — не больше {MAX_COPY} заявок за раз: в чат больше не поместится. Для большего — выгрузка файлами."
                    );
                    None
                }
                Ok(client) => {
                    let texts: Vec<Text> = rows
                        .into_iter()
                        .map(|row| match f.cached(&row) {
                            Some(page) => Text::Ready(page.text),
                            None => Text::Read(Box::new(TextJob::of(st, client.clone(), row))),
                        })
                        .collect();
                    if texts.iter().all(|t| matches!(t, Text::Ready(_))) {
                        let texts: Vec<String> =
                            texts.into_iter().filter_map(|t| if let Text::Ready(t) = t { Some(t) } else { None }).collect();
                        drop(guard);
                        put_and_tell(state, &texts, &[]);
                        return App::show_finder_state(s, &state.borrow());
                    }
                    let f = &mut st.finder;
                    f.copying = true;
                    f.copy_stop = Arc::new(AtomicBool::new(false));
                    next(&mut f.copy_generation);
                    f.work_message = format!("Готовлю текст: 0 из {}…", texts.len());
                    Some((texts, f.me.clone(), client, f.copy_generation, f.copy_stop.clone()))
                }
            }
        };
        App::show_finder_state(s, &state.borrow());
        let Some((texts, me, client, generation, stop)) = ready else { return };
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let read = move || {
            let me = me.or_else(|| client.get_current_user().ok());
            let total = texts.len();
            let (queue, done) = (Mutex::new(texts.into_iter().enumerate().collect::<Vec<_>>()), AtomicUsize::new(0));
            // тексты — по порядку строк, ошибки — по порядку прихода (`errors.Add` у C#): первая — кто кончил первым
            let (results, errors, read) = (Mutex::new(vec![None; total]), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
            // по 4 запроса разом, как у C#: сервер общий
            std::thread::scope(|scope| {
                for _ in 0..total.min(4) {
                    work::beside(Job::FindCopy, scope, || {
                        loop {
                            // очередь — только на время «взять следующую»: читаются четыре разом, а не по одной
                            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).pop();
                            let Some((i, text)) = next else { break };
                            if stop.load(Ordering::SeqCst) {
                                break;
                            }
                            let result = match text {
                                Text::Ready(t) => Ok(t),
                                Text::Read(job) => job.page(&me).map_err(|e| format!("#{}: {e}", job.row.id)).map(|page| {
                                    let text = page.text.clone();
                                    // прочитанное — в кэш просмотра (`TextOfAsync` у C#); без «изменена» не кэшируется
                                    if let Some(changed) = job.row.changed {
                                        read.lock().unwrap_or_else(|e| e.into_inner()).push((job.row.id, changed, page));
                                    }
                                    text
                                }),
                            };
                            match result {
                                Ok(t) => results.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(t),
                                Err(e) => errors.lock().unwrap_or_else(|e| e.into_inner()).push(e),
                            }
                            let done = done.fetch_add(1, Ordering::SeqCst) + 1;
                            tell(Found::Copying { generation, done, total });
                        }
                    });
                }
            });
            let texts = results.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().flatten().collect();
            let errors = errors.into_inner().unwrap_or_else(|e| e.into_inner());
            let read = read.into_inner().unwrap_or_else(|e| e.into_inner());
            let done = work::first([errors.first()]);
            tell(Found::Copied { generation, me, texts, read, errors });
            done
        };
        let nothing = move |why| Found::Copied { generation, me: None, texts: Vec::new(), read: Vec::new(), errors: vec![why] };
        work(Job::FindCopy, read, move |why| fell(nothing(why)));
    }
}
