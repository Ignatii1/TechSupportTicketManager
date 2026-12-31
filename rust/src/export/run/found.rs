//! Выгрузка по отбору (`KnowledgeExport.RunAsync`): список страницами и сразу файлы по каждой странице, второй проход, итог.

use super::*;
use crate::intraservice::Date;
use std::thread::{Scope, ScopedJoinHandle};

/// Страница списка или почему её нет; None — остановили.
type Listed = Option<Result<SearchPage, String>>;

/// Список страницами: следующую спрашивают, пока выгружается эта, — сервер готовит её заранее.
struct Pages<'scope, 'env, 'job> {
    job: &'env Job<'job>,
    scope: &'scope Scope<'scope, 'env>,
    query: TaskQuery,
    /// Какая страница прочитана последней.
    page: i32,
    /// Спрашивать со счётом и страницы после первой.
    counting: bool,
    ahead: Option<ScopedJoinHandle<'scope, Listed>>,
}

impl<'scope, 'env, 'job> Pages<'scope, 'env, 'job> {
    fn new(job: &'env Job<'job>, scope: &'scope Scope<'scope, 'env>, query: TaskQuery) -> Self {
        Pages { job, scope, query, page: 0, counting: false, ahead: None }
    }

    /// С первой страницы — другим порядком.
    fn restart(&mut self, query: TaskQuery) {
        self.query = query;
        self.page = 0;
    }

    fn next(&mut self) -> Listed {
        self.page += 1;
        match self.ahead.take() {
            Some(handle) => handle.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
            None => self.job.fetch_list(&self.query, self.page, self.page == 1 || self.counting),
        }
    }

    fn ask_ahead(&mut self) {
        let (job, query, page, counted) = (self.job, self.query.clone(), self.page + 1, self.counting);
        self.ahead = Some(self.scope.spawn(move || job.fetch_list(&query, page, counted)));
    }

    /// count=false живой сервер принять должен, но не проверено — отказ (400) на странице после первой не обрывает выгрузку: та же
    /// страница ещё раз со счётом, и дальше так же. true — так и сделано, спросить снова.
    fn counts_instead(&mut self, error: &str) -> bool {
        let refused = self.page > 1 && !self.counting && http_code(error) == Some(400);
        if refused {
            self.counting = true;
            self.page -= 1;
        }
        refused
    }

    /// Страница, запрошенная вперёд, не понадобилась (остановили, прервали, список кончился) — дожидаемся её, не бросая.
    fn finish(self) {
        if let Some(handle) = self.ahead {
            // страница не нужна, и её ошибка тоже
            let _ = handle.join();
        }
    }
}

/// Ход по списку: что в нём уже встречено и чем он кончается. Правила — здесь; запросы и файлы — у `Job`.
struct Walk<'q> {
    query: &'q TaskQuery,
    everything: bool,
    run: FoundRun,
    seen: HashSet<i32>,
    /// Сколько взято на выгрузку первым проходом.
    taken: i32,
    /// Сервер не принял порядок по созданию — читаем по изменению.
    sort_fallback: bool,
    first_repeats: HashSet<i32>,
    last_created: Option<Date>,
}

/// Что делать со страницей первого прохода.
struct Step {
    batch: Vec<Found>,
    /// Сколько всего будет выгружено — для хода; 0 — неизвестно.
    target: i32,
    more: bool,
}

/// Второй проход с пределом: найденное — в конце, свежие.
#[derive(Default)]
struct Second {
    found: Vec<Found>,
    seen: HashSet<i32>,
}

impl<'q> Walk<'q> {
    fn new(query: &'q TaskQuery, limit: i32) -> Walk<'q> {
        let (outside_where, outside_which) = query.outside_words();
        Walk {
            query,
            everything: limit == 0,
            run: FoundRun { limit, outside_where: outside_where.into(), outside_which: outside_which.into(), ..FoundRun::default() },
            seen: HashSet::new(),
            taken: 0,
            sort_fallback: false,
            first_repeats: HashSet::new(),
            last_created: None,
        }
    }

    fn sorted(&self, sort: &str) -> TaskQuery {
        TaskQuery { sort: sort.into(), ..self.query.clone() }
    }

    fn first_query(&self) -> TaskQuery {
        if self.everything { self.sorted(STABLE_SORT) } else { self.query.clone() }
    }

    /// Порядок по созданию сервер, возможно, не принял (отказ бывает и 4xx, и 500 на незнакомое поле): с первой страницы — к порядку
    /// по изменению. Логин и доступ тут ни при чём, а срок и «слишком часто» (408, 429) повторы уже исчерпали — это не сортировка.
    fn sort_refused(&self, page: i32, error: &str) -> bool {
        page == 1
            && self.everything
            && !self.sort_fallback
            && http_code(error).is_some_and(|c| c >= 400 && !matches!(c, 401 | 403 | 408 | 429))
    }

    /// Страница первого прохода: что из неё выгружать и нужна ли следующая.
    fn step(&mut self, listed: &SearchPage, query: &TaskQuery, page: i32) -> Step {
        self.run.saw_has_next |= listed.has_next.is_some();
        self.run.total = self.run.total.max(listed.total);
        let (batch, fresh, repeats) = self.pick(listed, query);
        self.taken += batch.len() as i32;
        // ни одной новой: на второй странице или полная — сервер отдаёт ту же страницу снова, дальше не пройти; неполная
        // дальше второй — он повторил последнюю страницу за концом списка: это конец. Повторы на странице без новых — это
        // и есть такой повтор, а не стык страниц: в счёт повторов не идут
        let on_page = listed.found.len();
        let repeated_page = fresh == 0 && on_page > 0;
        self.run.stuck = repeated_page && (page == 2 || on_page >= LIST_PAGE_SIZE as usize);
        if !repeated_page {
            self.run.repeated += repeats.len() as i32;
            self.first_repeats.extend(repeats);
        }
        if self.run.limit > 0 && self.taken >= self.run.limit {
            self.run.hit_limit = true;
        }
        Step { batch, target: self.target(), more: !repeated_page && self.wants_more(listed) }
    }

    /// Новые заявки страницы внутри периода и предела; сколько новых всего и какие уже встречались.
    fn pick(&mut self, listed: &SearchPage, query: &TaskQuery) -> (Vec<Found>, usize, Vec<i32>) {
        let (mut batch, mut fresh, mut repeats) = (Vec::new(), 0, Vec::new());
        for f in &listed.found {
            if !self.seen.insert(f.id) {
                repeats.push(f.id); // список сдвинулся, порядок не постоянный или заявка в нём дважды
                continue;
            }
            fresh += 1;
            if query.sort == STABLE_SORT
                && let Some(created) = f.created
            {
                self.run.unsorted |= self.last_created.is_some_and(|before| created < before); // заказанный порядок не соблюдён
                self.last_created = Some(created);
            }
            if query.past_end(f) {
                self.run.reached_end = true;
                break;
            }
            if query.outside(f) {
                self.run.outside += 1;
                continue;
            }
            if self.run.limit > 0 && self.taken + batch.len() as i32 >= self.run.limit {
                self.run.hit_limit = true;
                break;
            }
            batch.push(f.clone());
        }
        (batch, fresh, repeats)
    }

    /// Общее число «тысяча или больше» — лишь нижняя граница: сколько всего, неизвестно (0 — ход без «из»), разве что «Не больше,
    /// заявок» не выше неё.
    fn target(&self) -> i32 {
        let (total, limit) = (self.run.total, self.run.limit);
        if !capped(total) {
            (if self.everything { total } else { limit.min(total) }).max(self.taken)
        } else if limit > 0 && limit <= total {
            limit
        } else {
            0
        }
    }

    /// Нужна ли следующая страница, известно до выгрузки этой. Сказал сервер — верим. Не сказал: последняя страница — неполная, когда
    /// набрано всё обещанное; но без счёта или с «тысячей» неполная страница ничего не доказывает — её мог урезать сам сервер, и конец
    /// подтвердит только пустая.
    fn wants_more(&self, listed: &SearchPage) -> bool {
        let (on_page, total) = (listed.found.len(), self.run.total);
        let last = !capped(total) && self.seen.len() as i32 >= total && on_page < LIST_PAGE_SIZE as usize && total > on_page as i32;
        !(self.run.reached_end || self.run.hit_limit || on_page == 0) && listed.has_next.unwrap_or(!last)
    }

    /// Второй проход — весь список в другом порядке, выгружаются только не встреченные в первом: номера страниц теряют заявки, когда
    /// порядок у сервера не постоянный или список за время выгрузки укоротился. Нужен, когда первый недосчитался по точному счёту или
    /// были повторы; а при «тысяче или больше» — всегда. С пределом — так же, когда весь список в него умещается; тогда порядок по
    /// изменению от давних, а найденное выгружается в конце — самые свежие.
    fn needs_second(&self, sort: &str) -> bool {
        let (r, seen) = (&self.run, self.seen.len() as i32);
        let whole = if self.everything { sort == STABLE_SORT } else { !capped(r.total) && r.total <= r.limit };
        // (предел первый проход уже набрал — второму добавить нечего)
        let clean = !r.hit_limit && !r.cancelled && r.list_error.is_empty() && !r.stuck && !r.reached_end && r.outside == 0;
        whole && clean && (capped(r.total) || r.repeated > 0 || seen < r.total)
    }

    fn second_query(&self) -> TaskQuery {
        self.sorted(if self.everything { DEFAULT_SORT } else { CHANGED_ASC_SORT })
    }

    /// Страница второго прохода: не встреченные прежде. None — страница прежняя, проход окончен.
    fn step_again(&mut self, second: &mut Second, listed: &SearchPage, page: i32) -> Option<Vec<Found>> {
        // ни одной новой для этого прохода: неполная — сервер повторил последнюю страницу (за концом), это конец;
        // полная — он не понимает page, дальше не пройти
        let repeats: Vec<i32> = listed.found.iter().filter(|f| !second.seen.insert(f.id)).map(|f| f.id).collect();
        if repeats.len() == listed.found.len() {
            self.run.second_stuck = page == 2 || listed.found.len() >= LIST_PAGE_SIZE as usize;
            return None;
        }
        // повтор на стыке страниц — сдвиг списка; одна и та же заявка повторилась в обоих проходах — она в списке дважды
        if self.run.twice.is_none() {
            self.run.twice = repeats.iter().find(|id| self.first_repeats.contains(id)).copied();
        }
        let mut batch = Vec::new();
        for f in &listed.found {
            if !self.seen.insert(f.id) {
                continue;
            }
            if self.query.outside(f) {
                self.run.outside += 1; // сервер, похоже, не применил условие по дате — как в первом проходе
            } else {
                batch.push(f.clone());
            }
        }
        Some(batch)
    }

    /// Список не длиннее предела (так насчитал сервер): прочитано на страницу больше — счёт неверен, а найденное сверх предела всё равно
    /// не выгрузить; дальше не читаем. (У C# сумма у самого `i32::MAX` переполняется; здесь — нет.)
    fn too_long(&mut self, second: &Second, listed: &SearchPage) -> bool {
        let read = second.seen.len() as i32;
        let long = read > self.run.limit.saturating_add(LIST_PAGE_SIZE) && listed.has_next != Some(false);
        if long {
            self.run.second_long = read;
        }
        long
    }

    /// Найденное вторым проходом под предел: самые свежие.
    fn freshest(&mut self, mut found: Vec<Found>) -> Vec<Found> {
        found.sort_by(|a, b| b.changed.cmp(&a.changed).then(b.id.cmp(&a.id)));
        let room = (self.run.limit - self.taken).max(0) as usize;
        self.run.overflow = found.len().saturating_sub(room) as i32;
        found.truncate(room);
        found
    }
}

impl Job<'_> {
    /// Страница списка под одним из четырёх мест; паузы между повторами место не держат. None — остановили (`Fetch`).
    fn fetch_list(&self, query: &TaskQuery, page: i32, counted: bool) -> Listed {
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
        let mut walk = Walk::new(query, limit);
        std::thread::scope(|scope| {
            let mut pages = Pages::new(self, scope, walk.first_query());
            (self.progress)("Смотрю, что уже выгружено…".into());
            (self.progress)("Читаю список заявок…".into());
            self.first_pass(&mut walk, &mut pages);
            walk.run.first_seen = walk.seen.len() as i32;
            if walk.needs_second(&pages.query.sort) && locked(&self.fatal).is_empty() {
                walk.run.second_pass = true;
                pages.restart(walk.second_query());
                self.second_pass(&mut walk, &mut pages);
                self.report(true); // ход — снова «выгружено N», а не «сверяю»
            }
            pages.finish();
        });
        let mut r = walk.run;
        r.seen = walk.seen.len() as i32;
        r.twice = r.twice.filter(|_| r.second_pass);
        r.fatal = locked(&self.fatal).clone();
        r
    }

    fn first_pass(&self, walk: &mut Walk, pages: &mut Pages) {
        loop {
            let Some(got) = pages.next() else {
                walk.run.cancelled = true;
                return;
            };
            let listed = match got {
                Ok(listed) => listed,
                Err(error) if walk.sort_refused(pages.page, &error) => {
                    walk.sort_fallback = true;
                    pages.restart(walk.query.clone());
                    continue;
                }
                Err(error) if pages.counts_instead(&error) => continue,
                Err(error) => {
                    walk.run.list_error = error;
                    return;
                }
            };
            walk.run.fallback_worked |= walk.sort_fallback; // тот же запрос без сортировки по созданию прошёл — дело было в ней
            walk.run.counting_worked |= pages.counting; // а со счётом страница пришла — дело было в count=false
            let step = walk.step(&listed, &pages.query, pages.page);
            self.target.store(step.target as usize, SeqCst);
            if step.more {
                pages.ask_ahead();
            }
            if !step.batch.is_empty() && !self.export_listed(&step.batch) {
                walk.run.cancelled = true;
                return;
            }
            self.check_written(false);
            self.report(true);
            if !step.more {
                return;
            }
        }
    }

    fn second_pass(&self, walk: &mut Walk, pages: &mut Pages) {
        let mut second = Second::default();
        loop {
            let tail = if walk.everything {
                format!("дочитано {}", walk.run.recovered)
            } else {
                format!("найдено {}", second.found.len())
            };
            (self.progress)(format!("Сверяю список вторым проходом: страница {}, {tail}…", pages.page + 1));
            let Some(got) = pages.next() else {
                walk.run.cancelled = true;
                return;
            };
            let listed = match got {
                Ok(listed) => listed,
                Err(error) if pages.counts_instead(&error) => continue,
                Err(error) => {
                    walk.run.second_error = error;
                    break;
                }
            };
            if listed.found.is_empty() {
                break;
            }
            let Some(batch) = walk.step_again(&mut second, &listed, pages.page) else { break };
            if !walk.everything {
                second.found.extend(batch.iter().cloned());
                if walk.too_long(&second, &listed) {
                    break;
                }
            }
            let last = listed.has_next == Some(false);
            if !last {
                pages.ask_ahead(); // следующую — пока выгружается эта
            }
            if walk.everything && !self.export_again(walk, &batch) {
                return;
            }
            if last {
                break;
            }
        }
        let found = walk.freshest(second.found);
        self.export_again(walk, &found);
    }

    /// Выгрузить найденное вторым проходом; false — остановили.
    fn export_again(&self, walk: &mut Walk, found: &[Found]) -> bool {
        if found.is_empty() {
            return true;
        }
        walk.run.recovered += found.len() as i32;
        walk.run.cancelled = !self.export_recovered(found);
        !walk.run.cancelled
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
    let mut notes: Vec<String> = r.list_note().into_iter().collect();
    notes.extend(r.second_notes());
    notes.extend(r.server_notes());
    if r.cut() {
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
        && !r.cut()
        && r.second_error.is_empty()
        && !r.second_stuck
        && !r.short()
        && r.second_long == 0;
    (notes, complete)
}

impl FoundRun {
    /// Второй проход прошёл список до конца, и счёт сервера точный.
    fn second_clean(&self) -> bool {
        self.second_pass && self.second_error.is_empty() && !self.second_stuck && !self.cancelled && !capped(self.total)
    }

    /// Недостающих немного — столько сервер мог посчитать дважды.
    fn few_missing(&self) -> bool {
        self.total - self.seen <= (self.total / 100).max(1)
    }

    /// Список короче обещанного, и второй проход недостающих не нашёл.
    fn short(&self) -> bool {
        self.list_error.is_empty() && !self.stuck && self.second_clean() && self.seen < self.total && !self.few_missing()
    }

    /// Счёт упёрся в потолок, ни разу не сказано, есть ли следующая страница, и список кончился, не перевалив за потолок: похоже,
    /// сервер обрезал сам список — «всё» выгружено не всё. Ровно тысяча найденных выглядит так же — потому «похоже», и выгрузка не
    /// названа законченной.
    fn cut(&self) -> bool {
        capped(self.total)
            && !self.saw_has_next
            && self.first_seen == self.total
            && !self.reached_end
            && !self.hit_limit
            && !self.stuck
            && self.list_error.is_empty()
            && !self.cancelled
            && self.fatal.is_empty()
    }

    /// Весь ли список прочитан.
    fn list_note(&self) -> Option<String> {
        let note = if !self.list_error.is_empty() {
            format!("Список пришёл не целиком: {}", self.list_error)
        } else if self.stuck {
            format!("Сервер отдаёт одну и ту же страницу списка — дальше не пройти (прочитано {})", self.seen)
        } else if self.second_clean() && self.seen < self.total && self.few_missing() {
            let who = match self.twice {
                Some(id) => format!("заявка #{id} пришла в списке дважды (в обоих проходах), похоже, сервер её и посчитал дважды. "),
                None => "похоже, сервер считает какую-то заявку дважды или её удалили либо скрыли, пока шла выгрузка. ".into(),
            };
            format!(
                "Сервер насчитал {}, а разных заявок в списке {}: недостающих второй проход, в другом порядке, не нашёл — {who}Выгружено всё, что есть в списке.",
                self.total, self.seen
            )
        } else if self.short() {
            format!(
                "Список закончился раньше, чем обещал сервер ({} из {}), и второй проход, в другом порядке, недостающих не нашёл — выгружено то, что пришло. Пришлите этот итог.",
                self.seen, self.total
            )
        } else if !self.cancelled && self.fatal.is_empty() && !self.reached_end && !self.hit_limit && self.seen < self.total {
            format!(
                "Список закончился раньше, чем обещал сервер ({} из {}) — выгружено то, что пришло. Повторите выгрузку позже: недостающее подтянется",
                self.seen, self.total
            )
        } else {
            return None;
        };
        Some(note)
    }

    /// Что дал второй проход.
    fn second_notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = Vec::new();
        if self.recovered > 0 {
            let repeats = if self.repeated > 0 {
                format!(" (сервер повторял заявки на стыке страниц: {})", self.repeated)
            } else {
                String::new()
            };
            notes.push(format!(
                "Второй проход по списку нашёл заявок, которых не было в первом: {} — пропущенные на стыке страниц или появившиеся за время выгрузки{repeats}; они выгружены вместе с остальными.",
                self.recovered
            ));
        }
        if self.overflow > 0 && self.second_long == 0 {
            // не ошибка: просили не больше стольких — столько и выгружено
            notes.push(format!(
                "В списке оказалось больше заявок, чем «Не больше, заявок» ({}): из найденных вторым проходом выгружены самые свежие, ещё {} — за пределом. Нужны все — поднимите предел и выгрузите снова.",
                self.limit, self.overflow
            ));
        }
        if self.second_long > 0 {
            notes.push(format!(
                "Второй проход прочёл {} заявок — больше, чем насчитал сервер ({}) и вмещает предел ({}): список сильно изменился за время выгрузки, дальше он не читан, и недавно изменённые могли не попасть — повторите выгрузку.",
                self.second_long, self.total, self.limit
            ));
        }
        if !self.second_error.is_empty() {
            notes.push(format!(
                "Второй проход по списку не удался: {} — пропущенное первым проходом могло не попасть.",
                headline(&self.second_error)
            ));
        }
        if self.second_stuck {
            notes.push("Второй проход по списку: сервер отдаёт одну и ту же страницу — дальше не пройти, пропущенное первым проходом могло не попасть.".into());
        }
        notes
    }

    /// Чего сервер не принял или не применил.
    fn server_notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = Vec::new();
        if self.outside > 0 {
            notes.push(format!(
                "Сервер вернул заявки {} ({}) — они пропущены: {} он, похоже, не применил",
                self.outside_where, self.outside, self.outside_which
            ));
        }
        if self.counting_worked {
            notes.push("Сервер не принял список без счёта (count=false) — страницы списка шли со счётом.".into());
        }
        if self.fallback_worked {
            notes.push("Сервер не принял сортировку по дате создания — список читался по дате изменения. Заявки, тронутые за время выгрузки, могли не попасть: запустите выгрузку ещё раз, она дозагрузит".into());
        } else if self.unsorted {
            notes.push("Сервер отдал список не по дате создания, как заказано. Заявки, тронутые за время выгрузки, могли не попасть: запустите выгрузку ещё раз, она дозагрузит".into());
        }
        notes
    }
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
