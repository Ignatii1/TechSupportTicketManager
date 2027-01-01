//! Просмотр выбранной строки: пауза, чтение, показ.

use super::*;

/// Пауза перед чтением для просмотра (`PreviewDelay` у C#) и сколько текстов держит кэш (`_texts.Count >= 60`).
pub(super) const PREVIEW_DELAY: Duration = Duration::from_millis(250);

impl App {
    /// Выбрали строку: просмотр — её карточка и переписка, в потоке.
    pub(super) fn preview(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, index: usize) {
        let ready = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let f = &mut st.finder;
            let Some(row) = f.results.rows.get(index) else { return };
            let row = row.clone();
            f.selected = Some(index);
            f.clear_preview();
            f.preview_title = format!("#{} {}", row.id, row.name);
            f.preview_meta = search::about(&row);
            match (st.client.clone(), f.cached(&row)) {
                (Err(why), _) => {
                    f.fail_preview(why);
                    None
                }
                (Ok(_), Some(page)) => {
                    f.show_page(row.id, page);
                    None
                }
                (Ok(_), None) => {
                    f.preview_busy = true;
                    Some(f.preview_pause())
                }
            }
        };
        App::show_finder_state(s, &state.borrow());
        let Some(delay) = ready else { return };
        if delay.is_zero() {
            return App::read_preview(s, state, inbox, index);
        }
        // выбор сменят — паузу остановит `clear_preview`, запроса не будет (`Task.Delay` с отменой у C#)
        let (weak, again, inbox) = (s.as_weak(), Rc::downgrade(state), inbox.clone());
        state.borrow().finder.pause.start(TimerMode::SingleShot, delay, move || {
            if let (Some(s), Some(state)) = (weak.upgrade(), again.upgrade()) {
                App::read_preview(&s, &state, &inbox, index);
            }
        });
    }

    /// Пауза прошла, строка всё ещё выбрана — читать её карточку и переписку, в потоке.
    pub(super) fn read_preview(s: &SearchWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Found>>>, index: usize) {
        let (job, id, changed, generation) = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Some(row) = st.finder.results.rows.get(index).cloned() else { return };
            let client = match st.client.clone() {
                Ok(client) => client,
                // пауза прошла, а клиента уже нет (настройки сменили): как в `preview()` — причина, а не вечное «читаю»
                Err(why) => {
                    let f = &mut st.finder;
                    f.preview_busy = false;
                    f.fail_preview(why);
                    drop(guard);
                    return App::show_finder_state(s, &state.borrow());
                }
            };
            let (id, changed, generation) = (row.id, row.changed, st.finder.preview_generation);
            (TextJob::of(st, client, row), id, changed, generation)
        };
        let (tell, fell) = (answers(inbox, s), answers(inbox, s));
        let of = move |(me, page)| Found::Preview { generation, id, changed, me, page: Box::new(page) };
        let read = move || {
            let got = job.run();
            let done = work::first([got.1.as_ref().err()]);
            tell(of(got));
            done
        };
        work(Job::FindPreview, read, move |why| fell(of((None, Err(why)))));
    }

    /// Просмотр: заявка целиком — описание, переписка, вложения и текст для агента.
    pub(super) fn show_preview(s: &SearchWindow, st: &State) {
        let f = &st.finder;
        s.set_preview_title(f.preview_title.as_str().into());
        s.set_preview_meta(f.preview_meta.as_str().into());
        s.set_preview_busy(f.preview_busy);
        s.set_preview_failed(f.preview_failed);
        // текст тот же — строки переписки не пересоздаются: правка условия или ход выгрузки не сбивают прокрутку и выделение
        if s.get_preview_text() != f.preview.text.as_str() || s.get_preview_comments().row_count() != f.preview.comments.len() {
            s.set_preview_text(f.preview.text.as_str().into());
            s.set_preview_description(f.preview.description.as_str().into());
            // найденная заявка бывает и трёхлетней давности — дата с годом (в панели доски — без него)
            let when = |r: &crate::conversation::Row| r.date.map_or("—".to_string(), |d| d.format("%d.%m.%Y %H:%M").to_string());
            let rows: Vec<CommentData> =
                f.preview.comments.iter().map(|r| CommentData { when: when(r).into(), ..panel::comment_data(r) }).collect();
            s.set_preview_comments(ModelRc::new(VecModel::from(rows)));
        }
        App::show_found_files(st);
        let on_board = f.selected.and_then(|i| f.results.rows.get(i)).is_some_and(|r| st.board.numbers().contains(&r.id));
        s.set_preview_on_board(on_board);
        s.set_can_ask(f.shown && !f.asking_base);
    }

    /// Вкладка «Вложения»: строки показанной заявки с ходом скачивания.
    pub(in crate::app) fn show_found_files(st: &State) {
        st.attachments.put(&st.finder.file_keys, &st.finder.files);
    }
}
