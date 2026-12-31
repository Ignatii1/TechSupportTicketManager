//! Что ответили потоки окна поиска.

use super::*;

/// Ответ потока окна поиска.
pub(in crate::app) enum Found {
    /// Справочники, которых не было (None — не спрашивали): статусы, сервисы, типы, сохранённые фильтры.
    References {
        run: u64,
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        services: Option<intraservice::Services>,
        types: Option<Result<Vec<Ref>, String>>,
        filters: Option<Result<Vec<Ref>, String>>,
    },
    /// Поиск: справочник (если читали), условия → запрос или ошибка, первая страница. «Ещё»: только страница.
    Page {
        generation: u64,
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        resolved: Option<Result<Box<Resolved>, String>>,
        page: Option<Result<intraservice::SearchPage, String>>,
    },
    /// Заявка по номеру из строки: она одна и есть список.
    Number { generation: u64, row: Box<intraservice::Found> },
    /// Что в базе знаний по строкам списка — или почему не узнать.
    Bases { generation: u64, places: Result<HashMap<i32, Place>, String> },
    /// «Спросить базу знаний»: запрос агенту и счётчик буфера в миг нажатия.
    Asked { generation: u64, clipboard: u32, answer: ask::Answer },
    /// Просмотр выбранной: «я» (если спрашивали) и она сама — или почему её нет.
    Preview {
        generation: u64,
        id: i32,
        changed: Option<intraservice::Date>,
        me: Option<intraservice::User>,
        page: Box<Result<Page, String>>,
    },
    /// «Копировать»: «я» и текст выбранной заявки — или почему его нет.
    Copied { generation: u64, me: Option<intraservice::User>, texts: Vec<String>, read: Vec<CachedRead>, errors: Vec<String> },
    /// «Копировать»: готово столько из стольких.
    Copying { generation: u64, done: usize, total: usize },
    /// «Выгрузить выбранные»: строка хода и итог (или почему не начата).
    Exporting { generation: u64, line: String },
    /// `client` — номер клиента (`client_generation`) на старте: «кто я» прежнего сервера новому не нужен.
    Exported { generation: u64, client: u64, me: Option<intraservice::User>, summary: String, failed: bool },
    /// Выгрузка пошла — первая заявка легла в папку (`Options::started`): папку пора запомнить.
    Started { generation: u64 },
}

impl Finder {
    /// Ждут ли этот ответ: он на последний вопрос, и на него ещё не отвечали. Ход после «Остановить» не пишется — итог скажет, что успели
    /// (`ProgressInto`).
    fn awaits(&mut self, m: &Found) -> bool {
        match *m {
            Found::References { run, .. } => self.references.end(run),
            Found::Page { generation, .. } | Found::Number { generation, .. } => taken(&mut self.generation, generation),
            Found::Bases { generation, .. } => taken(&mut self.base_generation, generation),
            Found::Asked { generation, .. } => taken(&mut self.ask_generation, generation),
            Found::Preview { generation, .. } => taken(&mut self.preview_generation, generation),
            Found::Copied { generation, .. } => taken(&mut self.copy_generation, generation),
            Found::Exported { generation, .. } => taken(&mut self.export_generation, generation),
            Found::Copying { generation, .. } => {
                generation == self.copy_generation && self.copying && !self.copy_stop.load(Ordering::SeqCst)
            }
            Found::Exporting { generation, .. } => {
                generation == self.export_generation && self.exporting && !self.export_stop.load(Ordering::SeqCst)
            }
            Found::Started { generation } => generation == self.export_generation,
        }
    }

    /// Список из одной заявки. В «последний поиск» номер не идёт: это не условия.
    fn take_number(&mut self, row: intraservice::Found) {
        self.busy = false;
        self.searched = None;
        self.message = format!("Заявка #{} по номеру", row.id);
        self.notes = format!("Искать это число в словах — в кавычках: \"{}\"", row.id);
        self.results.rows.push(row);
        self.results.total = 1;
    }

    /// Поиск понял условия — или нет. Ответ — условия, которые пора запомнить: искал человек.
    fn take_resolved(&mut self, s: &SearchWindow, resolved: Result<Box<Resolved>, String>) -> Option<SearchFilter> {
        let r = match resolved {
            Ok(r) => *r,
            Err(e) => {
                self.message = e;
                return None;
            }
        };
        self.notes = r.notes.join("\n");
        self.resolved = Some(r);
        let (searched, by_user) = self.searched.take()?;
        // вложенные берутся из списка сервисов: неполный или не загрузился — сказать, что вошли не все
        if let Some(note) = self.children_note(&searched) {
            self.notes = if self.notes.is_empty() { note } else { format!("{}\n{note}", self.notes) };
        }
        // пока искали, условия могли поменять — и вернуть как было: «изменены» — по сравнению
        self.stale = SearchFilter { limit: searched.limit, ..wanted_of(s, self) } != searched;
        if by_user {
            self.quick = false;
        }
        by_user.then_some(searched)
    }

    /// Страница списка; true — в окне новые строки.
    fn take_page(&mut self, page: Result<intraservice::SearchPage, String>) -> bool {
        let Some(r) = &self.resolved else { return false };
        match page {
            Ok(page) => {
                self.results.add_page(page, &r.query);
                self.message = self.results.message();
                true
            }
            Err(e) => {
                self.message = e;
                false
            }
        }
    }

    /// Справочник прочитан — в списки; не прочитан — в строку о несчитанных.
    fn take_list(&mut self, name: &'static str, read: Option<Result<Vec<Ref>, String>>) -> Option<Vec<Ref>> {
        match read? {
            Ok(list) => {
                self.failed(name, None);
                Some(list)
            }
            Err(e) => {
                self.failed(name, Some(intraservice::headline(&e)));
                None
            }
        }
    }

    fn take_statuses(&mut self, read: Result<Vec<intraservice::Status>, String>) {
        match read {
            // пока справочник читался, его прочитал поиск («Закрытые») — поздний отказ уже ни о чём
            Err(_) if self.statuses.is_some() => {}
            Err(e) => self.failed("статусы", Some(intraservice::headline(&e))),
            Ok(list) => {
                self.failed("статусы", None);
                // пустой не запоминаем — как и при поиске: спросим снова
                if !list.is_empty() {
                    self.statuses = Some(list);
                }
            }
        }
    }

    /// О сервисах — прямо под их списком: пустой список без объяснения выглядит как «выбрать нельзя».
    fn take_services(&mut self, read: intraservice::Services) {
        if read.error.is_empty() {
            self.services_partial = !read.note.is_empty();
            self.service_note = read.note;
            self.services = Some(read.items);
        } else {
            self.service_note = format!(
                "Список сервисов не загрузился: {}. Сервис можно задать сохранённым фильтром.",
                intraservice::headline(&read.error)
            );
        }
    }

    fn take_preview(&mut self, id: i32, changed: Option<intraservice::Date>, page: Result<Page, String>) {
        self.preview_busy = false;
        match page {
            Ok(page) => {
                // без «изменена» не кэшируем; на 60-й записи кэш стирается целиком (`_texts.Clear()`)
                if let Some(changed) = changed {
                    self.cache(id, changed, page.clone());
                }
                self.show_page(id, page);
            }
            Err(e) => self.fail_preview(format!("Не удалось прочитать заявку:\n{e}")),
        }
    }
}

impl App {
    /// Ответ потока — в окно, если он ещё про то, что на экране.
    pub(super) fn found(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, m: Found) {
        let mut st = state.borrow_mut();
        let f = &mut st.finder;
        if !f.awaits(&m) {
            return;
        }
        match m {
            Found::Number { row, .. } => {
                f.take_number(*row);
                drop(st);
                App::show_finder_in(s, &state.borrow());
                App::read_bases(s, state, inbox);
                return App::pick(s, state, inbox, 0, false, false); // и сразу в просмотре
            }
            Found::Page { statuses, resolved, page, .. } => {
                let fresh = App::page_found(s, &mut st, statuses, resolved, page);
                drop(st);
                App::show_finder_in(s, &state.borrow());
                if fresh {
                    App::read_bases(s, state, inbox); // что в базе знаний — перечитать
                }
                return;
            }
            Found::Bases { places, .. } => {
                f.bases = places.unwrap_or_else(|why| {
                    let said = format!("{}\nЧто из найденного есть в базе знаний, не прочиталось: {why}", f.work_message);
                    f.work_message = said.trim_start().into();
                    HashMap::new()
                });
                drop(st);
                return App::show_finder_in(s, &state.borrow());
            }
            Found::References { statuses, services, types, filters, .. } => {
                App::lists_read(s, f, statuses, services, types, filters);
                drop(st);
                App::show_finder_state(s, &state.borrow());
                App::tell_quick_search(state); // условие в его строке могло ждать справочник
                return App::resume(s, state, inbox);
            }
            Found::Asked { clipboard, answer, .. } => {
                f.asking_base = false;
                drop(st);
                let said = ask::said(state, clipboard, answer);
                state.borrow_mut().finder.work_message = said;
            }
            Found::Preview { id, changed, me, page, .. } => {
                f.me = f.me.take().or(me);
                f.take_preview(id, changed, *page);
                drop(st);
            }
            Found::Copying { done, total, .. } => {
                f.work_message = format!("Готовлю текст: {done} из {total}…");
                drop(st);
            }
            Found::Copied { me, texts, read, errors, .. } => {
                f.me = f.me.take().or(me);
                f.copying = false;
                for (id, changed, page) in read {
                    f.cache(id, changed, page);
                }
                let stopped = f.copy_stop.load(Ordering::SeqCst);
                if stopped {
                    f.work_message = "Остановлено, в буфер ничего не положено.".into();
                }
                drop(st);
                if !stopped {
                    put_and_tell(state, &texts, &errors);
                }
            }
            Found::Exporting { line, .. } => {
                f.work_message = line;
                drop(st);
            }
            Found::Exported { client, me, summary, failed, .. } => {
                App::exported(&mut st, client, me, summary, failed);
                drop(st);
                App::show_finder_state(s, &state.borrow());
                App::tell_quick_search(state);
                App::look_at_base(state);
                App::similar_again(state);
                return App::read_bases(s, state, inbox); // выгруженные теперь свежие
            }
            Found::Started { .. } => {
                // пока выгрузка шла, выбрали другую папку — она и есть база, прежнюю не возвращать
                let dir = f.export_dir.clone();
                if dir.is_empty() {
                    return;
                }
                // выгрузка пошла — папка в настройки; приписка уйдёт в итог (`noted(RememberFolder(dir))`)
                st.finder.folder_note = remember_folder(&mut st, &dir);
                drop(st);
                App::similar_again(state);
                return App::look_at_base(state);
            }
        }
        App::show_finder_state(s, &state.borrow());
    }

    /// Поиск ответил; true — в окне новые строки.
    fn page_found(
        s: &SearchWindow,
        st: &mut State,
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        resolved: Option<Result<Box<Resolved>, String>>,
        page: Option<Result<intraservice::SearchPage, String>>,
    ) -> bool {
        let f = &mut st.finder;
        // пустой справочник не запоминаем: «открытые» и «закрытые» без него не определить — спросим снова; прочитанный
        // поиском — и в список выбора, и долой из строки о несчитанных (у C# такой поиск идёт через
        // `LoadReferencesAsync` → `FillReferences`)
        if let Some(Ok(list)) = statuses.filter(|r| r.as_ref().is_ok_and(|l| !l.is_empty())) {
            let wanted = wanted_of(s, f);
            f.statuses = Some(list);
            f.failed("статусы", None);
            show_choices(s, f);
            set_form(s, &wanted, f);
            f.wanted = wanted;
        }
        f.busy = false;
        let remember = resolved.and_then(|resolved| f.take_resolved(s, resolved));
        let fresh = page.is_some_and(|page| f.take_page(page));
        if let Some(mut filter) = remember {
            // «не больше, заявок» не число — прежнее запомненное, а прежнего нет — 500: поиску поле не мешает (`Remember`)
            if filter.limit < 0 {
                filter.limit = st.settings.last_search.as_ref().map_or(SearchFilter::default().limit, |l| l.limit);
            }
            st.settings.last_search = Some(filter);
            autosync::save_settings(st);
        }
        fresh
    }

    /// Справочники прочитаны: списки сейчас заменятся, а выбранное в них должно остаться выбранным — оно помнится номерами.
    fn lists_read(
        s: &SearchWindow,
        f: &mut Finder,
        statuses: Option<Result<Vec<intraservice::Status>, String>>,
        services: Option<intraservice::Services>,
        types: Option<Result<Vec<Ref>, String>>,
        filters: Option<Result<Vec<Ref>, String>>,
    ) {
        let wanted = wanted_of(s, f);
        if let Some(read) = statuses {
            f.take_statuses(read);
        }
        if let Some(read) = services {
            f.take_services(read);
        }
        f.types = f.take_list("типы", types).or(f.types.take());
        f.filters = f.take_list("сохранённые фильтры", filters).or(f.filters.take());
        // пришедший список применяет текст поля, ничего не выбирая
        f.show_services(&s.get_service_search(), wanted.service_id);
        f.wanted = wanted.clone();
        show_choices(s, f);
        set_form(s, &wanted, f);
    }

    fn exported(st: &mut State, client: u64, me: Option<intraservice::User>, summary: String, failed: bool) {
        let f = &mut st.finder;
        // итог остановленной сменой клиента — показать, но «кто я» прежнего сервера не запоминать
        let same_client = client == f.client_generation;
        if same_client {
            f.me = f.me.take().or(me);
        }
        f.exporting = false;
        let told = format!("Из окна поиска: {summary}");
        f.work_message = summary + &std::mem::take(&mut f.folder_note);
        // папку за это время сменили — журнал уже о другой: «Сменить…» забывает `export_dir`, настройки — клиента
        let dir = std::mem::take(&mut f.export_dir);
        if same_client && !dir.is_empty() {
            st.centre.tell(failed, &told);
        }
    }
}
