//! Выгрузка по отбору (`KnowledgeExport.RunAsync`): список страницами и сразу файлы по каждой странице, второй проход, итог.

use super::*;

impl Job<'_> {
    /// Страница списка под одним из четырёх мест; паузы между повторами место не держат. None — остановили (`Fetch`).
    fn fetch_list(&self, query: &TaskQuery, page: i32, counted: bool) -> Option<Result<SearchPage, String>> {
        self.retrying_noting(
            || {
                if !self.gate.enter(|| self.cancelled()) {
                    return Err(String::new()); // остановили — `retrying` это видит и отвечает None
                }
                let page = self.client.get_task_list(query, page, counted, self.options.list_timeout);
                self.gate.leave();
                page
            },
            |error| (self.progress)(format!("Список: {} — повторяю…", brief(error))),
        )
    }

    /// Список страницами и сразу файлы по каждой странице, затем второй проход (`RunInTurnAsync`). Что вышло — числа и флаги
    /// для `found_notes`.
    fn walk_found(&self, query: &TaskQuery, limit: i32) -> FoundRun {
        let everything = limit == 0;
        let mut list_query = if everything { TaskQuery { sort: STABLE_SORT.into(), ..query.clone() } } else { query.clone() };
        let (outside_where, outside_which) = query.outside_words();
        let mut r = FoundRun { limit, outside_where: outside_where.into(), outside_which: outside_which.into(), ..FoundRun::default() };
        let mut seen: HashSet<i32> = HashSet::new();
        let (mut taken, mut sort_fallback, mut counting) = (0, false, false);
        let mut first_repeats: HashSet<i32> = HashSet::new();
        let mut last_created = None;
        std::thread::scope(|scope| {
            // следующая страница, запрошенная заранее: пока выгружается эта, сервер готовит следующую
            let fetch = |page: i32, query: &TaskQuery, counting: bool| {
                let query = query.clone();
                scope.spawn(move || self.fetch_list(&query, page, page == 1 || counting))
            };
            let mut ahead: Option<std::thread::ScopedJoinHandle<'_, Option<Result<SearchPage, String>>>> = None;
            (self.progress)("Смотрю, что уже выгружено…".into());
            (self.progress)("Читаю список заявок…".into());
            let mut page = 0;
            loop {
                page += 1;
                let got = match ahead.take() {
                    Some(handle) => handle.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
                    None => self.fetch_list(&list_query, page, page == 1 || counting),
                };
                let Some(got) = got else {
                    r.cancelled = true;
                    break;
                };
                let listed = match got {
                    Ok(listed) => listed,
                    Err(error) => {
                        let code = http_code(&error);
                        // порядок по созданию сервер, возможно, не принял (отказ бывает и 4xx, и 500 на незнакомое поле): с первой
                        // страницы — к порядку по изменению. Логин и доступ тут ни при чём, а срок и «слишком часто» (408, 429)
                        // повторы уже исчерпали — это не сортировка
                        if page == 1
                            && everything
                            && !sort_fallback
                            && code.is_some_and(|c| c >= 400 && !matches!(c, 401 | 403 | 408 | 429))
                        {
                            sort_fallback = true;
                            list_query = query.clone();
                            page = 0;
                            continue;
                        }
                        // count=false живой сервер принять должен, но не проверено — отказ (400) на странице после первой не
                        // обрывает выгрузку: та же страница ещё раз со счётом, и дальше так же
                        if page > 1 && !counting && code == Some(400) {
                            counting = true;
                            page -= 1;
                            continue;
                        }
                        r.list_error = error;
                        break;
                    }
                };
                r.fallback_worked |= sort_fallback; // тот же запрос без сортировки по созданию прошёл — дело было в ней
                r.counting_worked |= counting; // а со счётом страница пришла — дело было в count=false
                r.saw_has_next |= listed.has_next.is_some();
                r.total = r.total.max(listed.total);
                let (mut batch, mut fresh, mut page_repeats) = (Vec::new(), 0, Vec::new());
                for f in &listed.found {
                    if !seen.insert(f.id) {
                        page_repeats.push(f.id); // список сдвинулся, порядок не постоянный или заявка в нём дважды
                        continue;
                    }
                    fresh += 1;
                    if list_query.sort == STABLE_SORT
                        && let Some(created) = f.created
                    {
                        r.unsorted |= last_created.is_some_and(|before| created < before); // заказанный порядок не соблюдён
                        last_created = Some(created);
                    }
                    if list_query.past_end(f) {
                        r.reached_end = true;
                        break;
                    }
                    if list_query.outside(f) {
                        r.outside += 1;
                        continue;
                    }
                    if limit > 0 && taken + batch.len() as i32 >= limit {
                        r.hit_limit = true;
                        break;
                    }
                    batch.push(f.clone());
                }
                taken += batch.len() as i32;
                // общее число «тысяча или больше» — лишь нижняя граница: сколько всего, неизвестно (0 — ход без «из»), разве что
                // «Не больше, заявок» не выше неё
                let exact = !capped(r.total);
                let target = if exact {
                    (if everything { r.total } else { limit.min(r.total) }).max(taken)
                } else if limit > 0 && limit <= r.total {
                    limit
                } else {
                    0
                };
                self.target.store(target as usize, SeqCst);
                // ни одной новой: на второй странице или полная — сервер отдаёт ту же страницу снова, дальше не пройти; неполная
                // дальше второй — он повторил последнюю страницу за концом списка: это конец. Повторы на странице без новых — это
                // и есть такой повтор, а не стык страниц: в счёт повторов не идут
                let on_page = listed.found.len();
                let repeated_page = fresh == 0 && on_page > 0;
                r.stuck = repeated_page && (page == 2 || on_page >= LIST_PAGE_SIZE as usize);
                if !repeated_page {
                    r.repeated += page_repeats.len() as i32;
                    first_repeats.extend(page_repeats);
                }
                if limit > 0 && taken >= limit {
                    r.hit_limit = true;
                }
                // Нужна ли следующая страница, известно до выгрузки этой — запрос уходит сразу. Сказал сервер — верим. Не сказал:
                // последняя страница — неполная, когда набрано всё обещанное; но без счёта или с «тысячей» неполная страница ничего
                // не доказывает — её мог урезать сам сервер, и конец подтвердит только пустая
                let more = !(r.reached_end || r.hit_limit || repeated_page || on_page == 0)
                    && listed.has_next.unwrap_or(
                        !(exact && seen.len() as i32 >= r.total && on_page < LIST_PAGE_SIZE as usize && r.total > on_page as i32),
                    );
                if more {
                    ahead = Some(fetch(page + 1, &list_query, counting));
                }
                if !batch.is_empty() && !self.export_listed(&batch) {
                    r.cancelled = true;
                    break;
                }
                self.check_written(false);
                self.report(true);
                if !more {
                    break;
                }
            }

            // Второй проход — весь список в другом порядке, выгружаются только не встреченные в первом: номера страниц теряют
            // заявки, когда порядок у сервера не постоянный или список за время выгрузки укоротился. Нужен, когда первый
            // недосчитался по точному счёту или были повторы; а при «тысяче или больше» — всегда. С пределом — так же, когда
            // весь список в него умещается; тогда порядок по изменению от давних, а найденное выгружается в конце — самые свежие
            r.first_seen = seen.len() as i32;
            let whole = if everything { list_query.sort == STABLE_SORT } else { !capped(r.total) && r.total <= limit };
            // (предел первый проход уже набрал — второму добавить нечего)
            if whole
                && !r.hit_limit
                && !r.cancelled
                && r.list_error.is_empty()
                && !r.stuck
                && !r.reached_end
                && r.outside == 0
                && locked(&self.fatal).is_empty()
                && (capped(r.total) || r.repeated > 0 || (seen.len() as i32) < r.total)
            {
                r.second_pass = true;
                list_query = TaskQuery { sort: (if everything { DEFAULT_SORT } else { CHANGED_ASC_SORT }).into(), ..query.clone() };
                let mut found: Vec<Found> = Vec::new(); // с пределом: найденное — в конце, свежие
                let mut pass_seen: HashSet<i32> = HashSet::new();
                let mut page = 0;
                loop {
                    page += 1;
                    let tail =
                        if everything { format!("дочитано {}", r.recovered) } else { format!("найдено {}", found.len()) };
                    (self.progress)(format!("Сверяю список вторым проходом: страница {page}, {tail}…"));
                    let got = match ahead.take() {
                        Some(handle) => handle.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
                        None => self.fetch_list(&list_query, page, page == 1 || counting),
                    };
                    let Some(got) = got else {
                        r.cancelled = true;
                        break;
                    };
                    let listed = match got {
                        Ok(listed) => listed,
                        Err(error) => {
                            // count=false не принят (400) — та же страница со счётом, как в первом проходе
                            if page > 1 && !counting && http_code(&error) == Some(400) {
                                counting = true;
                                page -= 1;
                                continue;
                            }
                            r.second_error = error;
                            break;
                        }
                    };
                    if listed.found.is_empty() {
                        break;
                    }
                    // ни одной новой для этого прохода: неполная — сервер повторил последнюю страницу (за концом), это конец;
                    // полная — он не понимает page, дальше не пройти
                    let pass_repeats: Vec<i32> = listed.found.iter().filter(|f| !pass_seen.insert(f.id)).map(|f| f.id).collect();
                    if pass_repeats.len() == listed.found.len() {
                        r.second_stuck = page == 2 || listed.found.len() >= LIST_PAGE_SIZE as usize;
                        break;
                    }
                    // повтор на стыке страниц — сдвиг списка; одна и та же заявка повторилась в обоих проходах — она в списке дважды
                    if r.twice.is_none() {
                        r.twice = pass_repeats.iter().find(|id| first_repeats.contains(id)).copied();
                    }
                    let mut batch = Vec::new();
                    for f in &listed.found {
                        if !seen.insert(f.id) {
                            continue;
                        }
                        if query.outside(f) {
                            r.outside += 1; // сервер, похоже, не применил условие по дате — как в первом проходе
                        } else {
                            batch.push(f.clone());
                        }
                    }
                    if !everything {
                        found.extend(batch.iter().cloned());
                        // список не длиннее предела (так насчитал сервер): прочитано на страницу больше — счёт неверен, а найденное
                        // сверх предела всё равно не выгрузить; дальше не читаем
                        // у C# сумма у самого i32::MAX переполняется; здесь — нет
                        if pass_seen.len() as i32 > limit.saturating_add(LIST_PAGE_SIZE) && listed.has_next != Some(false) {
                            r.second_long = pass_seen.len() as i32;
                            break;
                        }
                    }
                    if listed.has_next != Some(false) {
                        ahead = Some(fetch(page + 1, &list_query, counting)); // следующую — пока выгружается эта
                    }
                    if everything && !batch.is_empty() {
                        r.recovered += batch.len() as i32;
                        if !self.export_recovered(&batch) {
                            r.cancelled = true;
                            break;
                        }
                    }
                    if listed.has_next == Some(false) {
                        break;
                    }
                }
                if !r.cancelled && !found.is_empty() {
                    found.sort_by(|a, b| b.changed.cmp(&a.changed).then(b.id.cmp(&a.id)));
                    let room = (limit - taken).max(0) as usize;
                    r.overflow = found.len().saturating_sub(room) as i32;
                    found.truncate(room);
                    if !found.is_empty() {
                        r.recovered += found.len() as i32;
                        if !self.export_recovered(&found) {
                            r.cancelled = true;
                        }
                    }
                }
                self.report(true); // ход — снова «выгружено N», а не «сверяю»
            }
            // страница, запрошенная вперёд, не понадобилась (остановили, прервали, список кончился) — дожидаемся её, не бросая
            if let Some(handle) = ahead {
                // страница не нужна, и её ошибка тоже
                let _ = handle.join();
            }
        });
        r.seen = seen.len() as i32;
        r.twice = r.twice.filter(|_| r.second_pass);
        r.fatal = locked(&self.fatal).clone();
        r
    }
}

/// Страница списка при выгрузке по отбору — та, что спрашивает `get_task_list` (`ListPageSize = ExecutorPageSize`).
pub const LIST_PAGE_SIZE: i32 = crate::intraservice::EXECUTOR_PAGE_SIZE;

/// Чем кончилась выгрузка по отбору (`FoundRun`): числа и флаги хода, из них — примечания к итогу и «закончена ли».
#[derive(Clone, Debug, Default)]
pub struct FoundRun {
    pub total: i32,
    pub seen: i32,
    pub first_seen: i32,
    pub list_error: String,
    pub stuck: bool,
    pub second_pass: bool,
    pub second_error: String,
    pub second_stuck: bool,
    pub cancelled: bool,
    pub twice: Option<i32>,
    pub recovered: i32,
    pub repeated: i32,
    pub overflow: i32,
    pub second_long: i32,
    pub limit: i32,
    pub outside: i32,
    pub outside_where: String,
    pub outside_which: String,
    pub counting_worked: bool,
    pub fallback_worked: bool,
    pub unsorted: bool,
    pub saw_has_next: bool,
    pub reached_end: bool,
    pub hit_limit: bool,
    pub fatal: String,
}

/// Примечания к итогу выгрузки по отбору и закончена ли она (`FoundNotes`).
pub fn found_notes(r: &FoundRun) -> (Vec<String>, bool) {
    let mut notes: Vec<String> = Vec::new();
    let mut short_list = false;
    let second_clean = r.second_pass && r.second_error.is_empty() && !r.second_stuck && !r.cancelled && !capped(r.total);
    if !r.list_error.is_empty() {
        notes.push(format!("Список пришёл не целиком: {}", r.list_error));
    } else if r.stuck {
        notes.push(format!("Сервер отдаёт одну и ту же страницу списка — дальше не пройти (прочитано {})", r.seen));
    } else if second_clean && r.seen < r.total && r.total - r.seen <= (r.total / 100).max(1) {
        let who = match r.twice {
            Some(id) => format!("заявка #{id} пришла в списке дважды (в обоих проходах), похоже, сервер её и посчитал дважды. "),
            None => "похоже, сервер считает какую-то заявку дважды или её удалили либо скрыли, пока шла выгрузка. ".into(),
        };
        notes.push(format!(
            "Сервер насчитал {}, а разных заявок в списке {}: недостающих второй проход, в другом порядке, не нашёл — {who}Выгружено всё, что есть в списке.",
            r.total, r.seen
        ));
    } else if second_clean && r.seen < r.total {
        notes.push(format!(
            "Список закончился раньше, чем обещал сервер ({} из {}), и второй проход, в другом порядке, недостающих не нашёл — выгружено то, что пришло. Пришлите этот итог.",
            r.seen, r.total
        ));
        short_list = true;
    } else if !r.cancelled && r.fatal.is_empty() && !r.reached_end && !r.hit_limit && r.seen < r.total {
        notes.push(format!(
            "Список закончился раньше, чем обещал сервер ({} из {}) — выгружено то, что пришло. Повторите выгрузку позже: недостающее подтянется",
            r.seen, r.total
        ));
    }
    if r.recovered > 0 {
        let repeats = if r.repeated > 0 {
            format!(" (сервер повторял заявки на стыке страниц: {})", r.repeated)
        } else {
            String::new()
        };
        notes.push(format!(
            "Второй проход по списку нашёл заявок, которых не было в первом: {} — пропущенные на стыке страниц или появившиеся за время выгрузки{repeats}; они выгружены вместе с остальными.",
            r.recovered
        ));
    }
    if r.overflow > 0 && r.second_long == 0 {
        // не ошибка: просили не больше стольких — столько и выгружено
        notes.push(format!(
            "В списке оказалось больше заявок, чем «Не больше, заявок» ({}): из найденных вторым проходом выгружены самые свежие, ещё {} — за пределом. Нужны все — поднимите предел и выгрузите снова.",
            r.limit, r.overflow
        ));
    }
    if r.second_long > 0 {
        notes.push(format!(
            "Второй проход прочёл {} заявок — больше, чем насчитал сервер ({}) и вмещает предел ({}): список сильно изменился за время выгрузки, дальше он не читан, и недавно изменённые могли не попасть — повторите выгрузку.",
            r.second_long, r.total, r.limit
        ));
    }
    if !r.second_error.is_empty() {
        notes.push(format!(
            "Второй проход по списку не удался: {} — пропущенное первым проходом могло не попасть.",
            headline(&r.second_error)
        ));
    }
    if r.second_stuck {
        notes.push("Второй проход по списку: сервер отдаёт одну и ту же страницу — дальше не пройти, пропущенное первым проходом могло не попасть.".into());
    }
    if r.outside > 0 {
        notes.push(format!(
            "Сервер вернул заявки {} ({}) — они пропущены: {} он, похоже, не применил",
            r.outside_where, r.outside, r.outside_which
        ));
    }
    if r.counting_worked {
        notes.push("Сервер не принял список без счёта (count=false) — страницы списка шли со счётом.".into());
    }
    if r.fallback_worked {
        notes.push("Сервер не принял сортировку по дате создания — список читался по дате изменения. Заявки, тронутые за время выгрузки, могли не попасть: запустите выгрузку ещё раз, она дозагрузит".into());
    } else if r.unsorted {
        notes.push("Сервер отдал список не по дате создания, как заказано. Заявки, тронутые за время выгрузки, могли не попасть: запустите выгрузку ещё раз, она дозагрузит".into());
    }
    // счёт упёрся в потолок, ни разу не сказано, есть ли следующая страница, и список кончился, не перевалив за потолок: похоже,
    // сервер обрезал сам список — «всё» выгружено не всё. Ровно тысяча найденных выглядит так же — потому «похоже», и выгрузка не
    // названа законченной
    let cut = capped(r.total)
        && !r.saw_has_next
        && r.first_seen == r.total
        && !r.reached_end
        && !r.hit_limit
        && !r.stuck
        && r.list_error.is_empty()
        && !r.cancelled
        && r.fatal.is_empty();
    if cut {
        let more = if r.recovered > 0 {
            format!(" (второй проход, в другом порядке, дочитал ещё {})", r.recovered)
        } else {
            String::new()
        };
        notes.push(format!(
            "Список кончился ровно на потолке счёта сервера ({0}): если найдено больше, сервер, похоже, отдаёт только первые {0} заявок списка{more} — часть могла не попасть. Пришлите этот итог.",
            r.total
        ));
    }
    let complete = !r.cancelled
        && r.fatal.is_empty()
        && r.list_error.is_empty()
        && !r.stuck
        && !cut
        && r.second_error.is_empty()
        && !r.second_stuck
        && !short_list
        && r.second_long == 0;
    (notes, complete)
}

/// Что не так с числом заявок (`InvalidLimit`); None — всё в порядке. 0 — без ограничения, все найденные.
pub fn invalid_limit(limit: i32) -> Option<&'static str> {
    (limit < 0).then_some("«Не больше, заявок» — число заявок или 0, если нужны все")
}

/// Выгрузка по отбору (`KnowledgeExport.RunAsync`): список страницами и сразу файлы по каждой странице. `limit` — не больше
/// стольких заявок (свежие по изменению первыми, строки вне периода не в счёт); 0 — все, тогда список идёт по дате создания от
/// старых к новым: порядок не «едет», пока выгрузка идёт часами. Остановили, прервалась или оборвалась сеть — что записано,
/// остаётся, повторный запуск продолжит. Условия по дате сервер, возможно, не применит — чтение обрывается за границей периода,
/// строки вне него не берутся, о чём сказано в итоге.
#[allow(clippy::too_many_arguments, reason = "как у C#: всё, от чего зависит заход, названо по одному")]
pub fn export_found(
    client: &Client,
    query: &TaskQuery,
    limit: i32,
    dir: &Path,
    ticket_url: &(dyn Fn(i32) -> String + Sync),
    context: &Context,
    progress: &(dyn Fn(String) + Sync),
    stop: &AtomicBool,
    options: &Options,
) -> ExportResult {
    if let Some(why) = invalid_limit(limit) {
        return not_started(why.into()); // неверный ввод — сразу
    }
    in_turn(client, dir, ticket_url, context, progress, stop, options, 0, false, |job, git_note| {
        let run = job.walk_found(query, limit);
        let stopped = run.cancelled && stop.load(SeqCst); // остановили не на самом последнем шаге, когда всё уже готово
        let (notes, complete) = found_notes(&run);
        if job.done.load(SeqCst) == 0 && !run.list_error.is_empty() {
            return not_started(run.list_error); // список не пришёл вовсе — ответ сервера как есть
        }
        if !run.cancelled {
            job.settle(); // записанное последним — проверить не сразу: антивирус удаляет через мгновение
        }
        job.conclude(dir, stopped, complete, git_note, notes)
    })
}
