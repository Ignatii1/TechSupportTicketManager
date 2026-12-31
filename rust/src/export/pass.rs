//! Один заход автовыгрузки закрытых заявок (`ClosedExport.RunAsync`): страница списка после отметки, строки по порядку,
//! не больше `budget` заявок с запросом, взятые — тем же движком, что и окно поиска; отметка — за разобранными подряд.

use super::closed::{ExportFailure, ExportFailures, ExportMark, ExportScope, before_mark, disorder, of_ticket, page_size};
use super::run::{ExportResult, Options, Written, export_rows, read_lifetime, unchanged};
use crate::intraservice::{Client, Date, Found, capped};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Итог захода (`ClosedExportPass`).
#[derive(Clone, Debug)]
pub struct ClosedExportPass {
    pub next: ExportMark,
    pub not_mine: BTreeMap<i32, Date>,
    pub failures: ExportFailures,
    pub exported: usize,
    /// Чьи файлы записаны и верны.
    pub written: Vec<Written>,
    pub more: bool,
    pub error: String,
    pub given_up: Vec<ExportFailure>,
    pub waited: Duration,
}

/// Что решено о строке страницы (`Verdict`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Take,
    NotMine,
    Current,
    Failed,
    GivenUp,
}

/// Заход (`RunAsync`): одна страница списка после отметки; строки по порядку — разобранные, верные, пропущенные, мои по строке
/// или по истории, известные «не мои»; не больше `budget` заявок, которым нужен запрос; взятые выгружаются тем же движком, что
/// и в окне поиска; отметка — за разобранными подряд, сбойные считаются и пропускаются.
#[allow(clippy::too_many_arguments, reason = "как у C#: всё, от чего зависит заход, названо по одному")]
pub fn run_pass(
    client: &Client,
    scope: &ExportScope,
    mark: &ExportMark,
    not_mine: &BTreeMap<i32, Date>,
    failures: &ExportFailures,
    dir: &Path,
    ticket_url: &(dyn Fn(i32) -> String + Sync),
    budget: usize,
    now: Date,
    stop: &AtomicBool,
    options: &Options,
) -> ClosedExportPass {
    let pass = Pass { scope, mark, not_mine, failures, now };
    // одна страница за заход, одним запросом — снимок: читай мы дальше, заявка, изменённая между страницами, сдвинула бы список,
    // и строка со следующей страницы ускользнула бы на прочитанную. Страница — 500 строк и номера минуты отметки (они придут
    // снова); следующий заход начнёт с новой отметки
    let size = page_size(mark);
    let list = match client.get_tasks_page(&scope.query(mark), size as i32, options.list_timeout) {
        Ok(list) => list,
        Err(error) => return pass.stopped(error),
    };
    // порядок и даты — до разбора: строка не по порядку, разобранная первой, увела бы отметку через более раннюю
    let wrong = disorder(&list.found);
    if !wrong.is_empty() {
        return pass.stopped(wrong);
    }
    // вся страница раньше отметки, и это не сдвиг поясов (страница полная или уходит дальше него) — сервер не применил условие
    // по дате: так и сказать, а не молча пропускать страницу за страницей или вечно отвечать «новых нет»
    let beyond = list.found.len() >= size || list.has_next == Some(true) || list.total > list.found.len() as i32 || capped(list.total);
    let early = before_mark(&list.found, mark, beyond);
    if !early.is_empty() {
        return pass.stopped(early);
    }

    let mut sifted = pass.sift(client, &list.found, dir, budget);
    let taken = sifted.taken();
    // выгрузка не началась — `tickets/` не создать: у C# это исключение внутри очереди, заход «не удался» и ничего не сдвинул (ни
    // отметку, ни «не мои», ни счёт сбойных): строки до взятых не считаются разобранными
    if !taken.is_empty()
        && let Err(e) = std::fs::create_dir_all(dir.join(super::files::TICKETS_FOLDER))
    {
        return pass.stopped(format!("Не удалось записать в папку {}:\n{e}", dir.display()));
    }
    let export = (!taken.is_empty()).then(|| {
        export_rows(client, &taken, dir, ticket_url, &scope.context(), &|_| {}, stop, &Options { listens: false, ..options.clone() })
    });
    sifted.missed.extend(not_exported(&taken, export.as_ref()));
    ClosedExportPass {
        exported: export.as_ref().map_or(0, |e| e.created + e.updated),
        written: export.as_ref().map_or(Vec::new(), |e| e.written_of(&taken)),
        waited: export.map_or(Duration::ZERO, |e| e.waited),
        ..pass.concluded(sifted, beyond, list.found.len())
    }
}

/// С чем заход начат.
struct Pass<'a> {
    scope: &'a ExportScope,
    mark: &'a ExportMark,
    not_mine: &'a BTreeMap<i32, Date>,
    failures: &'a ExportFailures,
    now: Date,
}

/// Номер заявки → что о ней сказать и в счёт ли это ей самой (нет — сеть, вход или папка).
type Missed = BTreeMap<i32, (String, bool)>;

/// Разобранная страница.
#[derive(Default)]
struct Sifted<'l> {
    /// По порядку списка.
    rows: Vec<(&'l Found, Verdict)>,
    missed: Missed,
    not_mine: BTreeMap<i32, Date>,
    /// Порция кончилась, а страница — нет.
    more: bool,
}

impl Sifted<'_> {
    fn taken(&self) -> Vec<Found> {
        self.rows.iter().filter(|(_, v)| *v == Verdict::Take).map(|(r, _)| (*r).clone()).collect()
    }
}

/// Чьи файлы не легли. Файл не записался: временный рядом записался, а на месте файла — папка или файл только для чтения — беда этой
/// заявки, в счёт; не записался и временный — беда папки (диск полон, нет доступа): ждём, не пропускаем.
fn not_exported(taken: &[Found], export: Option<&ExportResult>) -> Missed {
    let why = |id: i32| match export {
        Some(e) => match e.errors.get(&id) {
            Some(error) => (
                format!("не выгружена #{id}: {error}"),
                if e.not_written.contains(&id) { e.path_blocked.contains(&id) } else { of_ticket(error) },
            ),
            // своей ошибки нет — выгрузку остановил выключатель (логин, сеть): причина — в её итоге, и она не в счёт
            None => (format!("не выгружена #{id}: {}", if e.error.is_empty() { "файл не записан" } else { &e.error }), false),
        },
        None => (format!("не выгружена #{id}: файл не записан"), false),
    };
    taken.iter().filter(|r| !export.is_some_and(|e| e.current.contains(&r.id))).map(|r| (r.id, why(r.id))).collect()
}

impl Pass<'_> {
    /// Заход, который ничего не сдвинул.
    fn stopped(&self, error: String) -> ClosedExportPass {
        ClosedExportPass {
            next: self.mark.clone(),
            not_mine: self.not_mine.clone(),
            failures: self.failures.clone(),
            exported: 0,
            written: Vec::new(),
            more: false,
            error,
            given_up: Vec::new(),
            waited: Duration::ZERO,
        }
    }

    /// Строки по порядку, пока не кончится порция: что с каждой делать. История читается только у той, о которой строка не говорит.
    fn sift<'l>(&self, client: &Client, list: &'l [Found], dir: &Path, budget: usize) -> Sifted<'l> {
        // уже верные файлы (полная выгрузка из «Поиска заявок», прошлый заход) — ни запросов, ни места в порции: правило пропуска самой
        // выгрузки, по диску, по строке — только тех, до кого заход дойдёт; только чтение — вне очереди писать
        let uncovered: Vec<Found> = list.iter().filter(|r| !self.mark.covers(r)).cloned().collect();
        let mut current = unchanged(dir, &uncovered);
        let mut sifted = Sifted { not_mine: self.not_mine.clone(), ..Sifted::default() };
        let (mut cost, mut listed) = (0, HashSet::new());
        for row in list {
            if self.mark.covers(row) || !listed.insert(row.id) {
                continue;
            }
            if current(row, self.scope.current_for(row)) {
                sifted.rows.push((row, Verdict::Current));
                continue;
            }
            if self.failures.given_up(row, self.now) {
                sifted.rows.push((row, Verdict::GivenUp));
                continue;
            }
            let Some(changed) = row.changed else { continue }; // `disorder` строки без даты уже отверг
            let mut take = self.scope.takes_by_row(row);
            let known_not_mine = !take && sifted.not_mine.get(&row.id) == Some(&changed);
            if !known_not_mine {
                if cost == budget {
                    sifted.more = true;
                    break;
                }
                cost += 1;
            }
            if !take && !known_not_mine {
                let (events, error, truncated) = read_lifetime(client, row.id);
                if !error.is_empty() {
                    let own = of_ticket(&error);
                    sifted.missed.insert(row.id, (format!("#{}: история не читается — {error}", row.id), own));
                    sifted.rows.push((row, Verdict::Failed));
                    if own {
                        continue;
                    }
                    break; // сеть или учётная запись: остальные упадут так же — до следующего захода
                }
                // история обрезана (длиннее, чем читаем) — моё действие могло остаться в непрочитанной, ранней части: выгружаем, а не
                // записываем в «не мои» навсегда (лишний файл лучше потерянной заявки)
                take = truncated || self.scope.mine_by_history(&events);
                if !take {
                    sifted.not_mine.insert(row.id, changed);
                }
            }
            sifted.rows.push((row, if take { Verdict::Take } else { Verdict::NotMine }));
        }
        sifted
    }

    /// Чем заход кончился: отметка, счёт сбойных, что сказать. `beyond` — страница не последняя, `on_page` — сколько в ней строк.
    fn concluded(&self, sifted: Sifted, beyond: bool, on_page: usize) -> ClosedExportPass {
        let Sifted { rows, missed, not_mine, more } = sifted;
        // отметка — за разобранными подряд: неразобранная или моя, чей файл не стал актуальным, останавливает её на себе
        let done: Vec<&Found> = rows.iter().take_while(|(r, _)| !missed.contains_key(&r.id)).map(|(r, _)| *r).collect();
        let next = self.mark.after(&done);
        let mut error = rows.iter().find_map(|(r, _)| missed.get(&r.id)).map(|(message, _)| message.clone()).unwrap_or_default();
        if error.is_empty() && beyond && rows.is_empty() {
            error = format!(
                "в минуту {} изменилось больше заявок, чем сервер отдаёт за раз ({on_page}), и все отданные уже разобраны — отметка дальше не сдвинется",
                ExportMark::minute(self.mark.since).format("%d.%m.%Y %H:%M"),
            );
        }
        let minute = ExportMark::minute(next.since);
        // пропущенная остаётся в счёте, пока отметка её не прошла (впереди споткнулась другая): следующий заход пропустит её снова,
        // без запросов, а в лог она попадёт один раз — когда отметка пройдёт
        let failed: Vec<(&Found, String)> =
            rows.iter().filter_map(|(r, _)| missed.get(&r.id).filter(|(_, own)| *own).map(|(message, _)| (*r, message.clone()))).collect();
        let passed: Vec<i32> = rows
            .iter()
            .enumerate()
            .filter(|(i, (r, v))| !missed.contains_key(&r.id) && (*v != Verdict::GivenUp || *i < done.len()))
            .map(|(_, (r, _))| r.id)
            .collect();
        let given_up = rows
            .iter()
            .take(done.len())
            .filter(|(_, v)| *v == Verdict::GivenUp)
            .filter_map(|(r, _)| self.failures.items.get(&r.id).cloned())
            .collect();
        ClosedExportPass {
            next,
            not_mine: not_mine.into_iter().filter(|(_, at)| *at >= minute).collect(),
            failures: self.failures.after(&failed, &passed, self.now),
            more: (more || beyond) && error.is_empty(),
            given_up,
            ..self.stopped(error)
        }
    }
}
