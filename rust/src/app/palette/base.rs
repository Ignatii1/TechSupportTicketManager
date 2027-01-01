//! База знаний в быстром поиске (1.8.0): группа между «На доске» и «Интрасервис» — по указателю (`export::index`), в потоках. Сервера не
//! спрашивает, так что работает и без него, и с выключенным Интрасервисом.

use super::*;
use crate::export::index::{self, Found, Hit, INDEX_FILE, Progress, Refreshed};
use crate::export::texts::{self, Owner};
use crate::export::{ask::listable, read};
use std::sync::atomic::{AtomicBool, Ordering};

/// Пауза после буквы: указатель читается весь, на каждую букву это лишнее, а человеку такой паузы не видно.
const INDEX_PAUSE: Duration = Duration::from_millis(120);
/// Столько строк при живом сервере: его строки ниже не должны уехать за край.
const BESIDE_SERVER: usize = 3;
/// …и столько без него или раскрытыми.
const MOST: usize = 30;
/// Столько знаков текста снимков в просмотре: сотня снимков окна программы не нужна целиком.
const PICTURES_SHOWN: usize = 20_000;

/// Что известно о базе.
#[derive(Default)]
pub(super) struct Base {
    /// Папка, о которой всё это: сменили — ничего из этого не годится.
    dir: PathBuf,
    /// Папки `tickets` в ней нет.
    none: bool,
    /// Строка длинная (или номер): группа нужна.
    wanted: bool,
    /// Нашлось по строке; None — ответа ещё не было или указателя нет.
    found: Option<Found>,
    /// Найдено по прежней строке, ответ на новую в пути.
    stale: bool,
    generation: u64,
    /// «ещё N» раскрыли.
    all: bool,
    /// Указатель приводится к папке; попросили снова, пока шло, — после него ещё раз.
    refreshing: Runs,
    again: bool,
    /// Папку сменили: читать прежнюю дальше незачем.
    stop: Arc<AtomicBool>,
    /// Ход чтения файлов.
    progress: Option<Progress>,
    /// Поиск ответил, что указателя ещё нет: база читается впервые.
    first: bool,
    failed: String,
}

/// Просмотр заявки базы — из её файла.
pub(in crate::app) struct FilePage {
    pub service: String,
    pub description: String,
    /// Новые сверху, как в панели.
    pub talk: Vec<read::Comment>,
    /// Текст со снимков; пусто — раздела нет.
    pub pictures: String,
}

/// Ответ потока о базе.
pub(in crate::app) enum BaseAnswer {
    Reading {
        dir: PathBuf,
        progress: Progress,
    },
    Refreshed {
        run: u64,
        dir: PathBuf,
        result: Refreshed,
    },
    Found {
        generation: u64,
        found: Result<Option<Found>, String>,
    },
    /// Файл выбранной или почему его не прочитать.
    File {
        generation: u64,
        run: u64,
        page: Result<FilePage, &'static str>,
    },
}

/// Строки группы и что за ними.
pub(super) type Rows = Vec<(PaletteRow, Option<Pick>)>;

impl Base {
    pub fn hit(&self, id: i32) -> Option<&Hit> {
        self.found.as_ref()?.hits.iter().find(|h| h.id == id)
    }

    /// По прежней строке найденное само не выбирается.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// База есть, искали — и ничего не нашлось.
    pub fn is_empty(&self) -> bool {
        !self.none && self.found.as_ref().is_some_and(|f| f.total == 0)
    }

    pub fn expand(&mut self) {
        self.all = true;
    }

    /// Группа списка: `above` — заявки, что уже показаны карточками; `server` — сервер жив и покажет своё ниже. Вторым — показанные номера.
    pub fn rows(&self, above: &HashSet<i32>, server: bool) -> (Rows, HashSet<i32>) {
        let (mut rows, mut shown) = (Rows::new(), HashSet::new());
        if self.none || !self.wanted {
            return (rows, shown);
        }
        let line = |kind, title: String| (PaletteRow { kind, title: title.into(), ..Default::default() }, None);
        let thousands = |n: usize| search::thousands(n as i32);
        let Some(found) = &self.found else {
            let said = match self.progress.as_ref().filter(|_| self.first) {
                Some(p) => format!("База знаний · читаю впервые: {} из {}", thousands(p.read), thousands(p.of)),
                None if !self.failed.is_empty() => format!("База знаний не прочиталась: {}", self.failed),
                None => return (rows, shown),
            };
            rows.push(line(NOTE, said));
            return (rows, shown);
        };
        let hits: Vec<&Hit> = found.hits.iter().filter(|h| !above.contains(&h.id)).collect();
        let total = found.total - (found.hits.len() - hits.len());
        if total == 0 {
            return (rows, shown);
        }
        rows.push(line(HEAD, format!("База знаний · {}", thousands(total))));
        let few = server && !self.all;
        for hit in hits.iter().take(if few { BESIDE_SERVER } else { MOST }) {
            shown.insert(hit.id);
            let row = PaletteRow {
                kind: TICKET,
                number: format!("#{}", hit.id).into(),
                title: hit.title.as_str().into(),
                place: about(hit).into(),
                tone: 0,
                stale: self.stale,
            };
            rows.push((row, Some(Pick::Base(hit.id))));
        }
        match total - shown.len() {
            0 => {}
            n if few => {
                let title = format!("ещё {} в базе", thousands(n)).into();
                rows.push((PaletteRow { kind: ALL, title, ..Default::default() }, Some(Pick::More)));
            }
            n => rows.push(line(NOTE, format!("ещё {} — уточните слова", thousands(n)))),
        }
        (rows, shown)
    }
}

/// «Закрыта · 14.10.2026», у найденной только по снимку или письму — с припиской.
fn about(hit: &Hit) -> String {
    let on_picture = if hit.by_picture { "слова на скриншоте, в письме или таблице" } else { "" };
    [meta(hit, "").as_str(), on_picture].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn page_of(dir: &Path, id: i32, file: &str) -> Result<FilePage, &'static str> {
    let text = read::text(dir, file).ok_or_else(|| if listable(dir) { GONE } else { AWAY })?;
    let mut talk = read::comments(&text);
    talk.reverse();
    let owner = Owner { id, month: file.split('/').nth(1).unwrap_or_default().to_string() };
    let mut pictures = texts::words_of(dir, &owner).unwrap_or_default();
    if let Some((at, _)) = pictures.char_indices().nth(PICTURES_SHOWN) {
        pictures.truncate(at);
        pictures.push('…');
    }
    Ok(FilePage { service: read::prop(&text, "service"), description: read::description(&text), talk, pictures })
}

impl Desk {
    /// Указатель — к папке базы, в потоке. Идёт уже — после него ещё раз. Доска только для чтения ничего не пишет: ищет по тому, что есть.
    pub(super) fn refresh_index(&self) {
        let (dir, index, stop, run) = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let dir = st.settings.knowledge_path(&st.data_dir);
            let b = &mut st.palette.base;
            if b.dir != dir {
                b.stop.store(true, Ordering::Relaxed);
                *b = Base {
                    dir: dir.clone(),
                    generation: b.generation + 1,
                    refreshing: b.refreshing.clone(),
                    wanted: b.wanted,
                    ..Base::default()
                };
            }
            if st.store.is_none() {
                return;
            }
            if b.refreshing.on() {
                b.again = true;
                return;
            }
            (dir, st.data_dir.join(INDEX_FILE), b.stop.clone(), b.refreshing.start())
        };
        let (out, of) = (self.outbox(), dir.clone());
        let done = move |result| out.send(Answer::OfBase(BaseAnswer::Refreshed { run, dir: of.clone(), result }));
        let (out, fell) = (self.outbox(), done.clone());
        let read = move || {
            let mut told = |progress| out.send(Answer::OfBase(BaseAnswer::Reading { dir: dir.clone(), progress }));
            let refreshed = index::refresh(&dir, &index, &mut told, &|| stop.load(Ordering::Relaxed));
            let went = if let Refreshed::Failed(why) = &refreshed { Err(why.clone()) } else { Ok(()) };
            done(refreshed);
            went
        };
        work(work::Job::PaletteIndex, read, move |why| fell(Refreshed::Failed(why)));
    }

    /// После паузы — поискать; None — искать нечего.
    pub(super) fn look_after(&self, pause: Option<Duration>) {
        self.tools.base.stop();
        if let Some(pause) = pause {
            let weak = self.window.clone();
            self.tools.base.start(TimerMode::SingleShot, pause, move || {
                if let Some(w) = weak.upgrade() {
                    w.invoke_palette_base();
                }
            });
        }
    }

    /// Поискать строку в указателе — в потоке.
    pub(super) fn look_in_base(&self) {
        let (dir, index, line, number, generation) = {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let line = words_for_base(st);
            let index = st.data_dir.join(INDEX_FILE);
            let number = st.palette.number;
            let b = &mut st.palette.base;
            if !b.wanted {
                return;
            }
            b.generation += 1;
            (b.dir.clone(), index, line, number, b.generation)
        };
        // с запасом на карточки доски: они уже показаны, и в группе их не будет
        let of = move |found| Answer::OfBase(BaseAnswer::Found { generation, found });
        let look = move || of(Ok(index::find(&dir, &index, &line, number, MOST + BOARD_ROWS)));
        self.spawn(work::Job::PaletteBase, look, move |why| of(Err(why)));
    }

    /// Файл выбранной заявки — в потоке: база бывает и на сетевом диске.
    pub(super) fn read_file(&self, id: i32, generation: u64) {
        let (dir, file, run) = {
            let p = &mut self.state.borrow_mut().palette;
            let Some(file) = p.base.hit(id).map(|hit| hit.file.clone()) else { return };
            (p.base.dir.clone(), file, p.files.start())
        };
        let of = move |page| Answer::OfBase(BaseAnswer::File { generation, run, page });
        self.spawn(work::Job::PaletteFile, move || of(page_of(&dir, id, &file)), move |_| of(Err(work::CRASHED)));
    }

    pub(super) fn base_answered(&self, answer: BaseAnswer) {
        let (mut look, mut found_now) = (false, false);
        {
            let mut guard = self.state.borrow_mut();
            let st = &mut *guard;
            let p = &mut st.palette;
            match answer {
                BaseAnswer::Reading { dir, progress } => {
                    if dir == p.base.dir {
                        p.base.progress = Some(progress);
                    }
                }
                BaseAnswer::Refreshed { run, dir, result } => {
                    if !p.base.refreshing.end(run) {
                        return;
                    }
                    let again = std::mem::take(&mut p.base.again) || dir != p.base.dir;
                    if dir == p.base.dir {
                        p.base.progress = None;
                        p.base.none = result == Refreshed::NoBase;
                        look = result == Refreshed::Changed || p.base.found.is_none();
                        p.base.failed = if let Refreshed::Failed(why) = result { why } else { String::new() };
                    }
                    if again {
                        drop(guard);
                        self.refresh_index();
                        if look {
                            self.look_in_base();
                        }
                        return;
                    }
                }
                BaseAnswer::Found { generation, found } => {
                    if taken(&mut p.base.generation, generation) {
                        p.base.stale = false;
                        match found {
                            Ok(found) => (p.base.first, p.base.found) = (found.is_none(), found),
                            Err(why) => (p.base.first, p.base.found, p.base.failed) = (false, None, why),
                        }
                        found_now = true;
                    }
                }
                BaseAnswer::File { generation, run, page } => {
                    if p.files.end(run) && generation == p.page_generation {
                        (p.reading, p.file) = (false, Some(page));
                    }
                }
            }
        }
        with(&mut self.state.borrow_mut(), |p, around| p.arrange(around));
        if look {
            self.look_in_base();
        }
        // выбрана та же, а файл её могли переписать или вернуть: перечитать, не сбивая просмотра
        let same = {
            let p = &self.state.borrow().palette;
            match p.shown {
                Some(Pick::Base(id)) if found_now && p.selected == p.shown => Some((id, p.page_generation)),
                _ => None,
            }
        };
        if let Some((id, generation)) = same {
            self.read_file(id, generation);
        }
    }

    /// Файл заявки — программой, что открывает .md.
    pub(super) fn open_file(&self, id: i32) {
        let (path, open, unread) = {
            let st = self.state.borrow();
            let Some(hit) = st.palette.base.hit(id) else { return };
            let unread = st.palette.file.as_ref().and_then(|f| f.as_ref().err().copied());
            (st.palette.base.dir.join(&hit.file), st.attachments.shell.open.clone(), unread)
        };
        // просмотр уже не прочитал его — не спрашивать отключённый диск ещё раз: окно ждало бы вместе с ним
        let said = match unread {
            Some(why) => Some(why.to_string()),
            None if path.is_file() => open(&path).err().map(|e| format!("не открылся: {e}")),
            None => Some(GONE.to_string()),
        };
        self.state.borrow_mut().palette.said = said.unwrap_or_default();
    }
}

/// «Закрыта · Печать · 14.10.2026».
pub(super) fn meta(hit: &Hit, service: &str) -> String {
    [&hit.status, service, &day(hit)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

fn day(hit: &Hit) -> String {
    hit.date.split('-').rev().collect::<Vec<_>>().join(".")
}

pub(super) fn talk(c: &read::Comment) -> CommentData {
    CommentData {
        when: c.when.as_str().into(),
        author: c.author.as_str().into(),
        text: c.text.as_str().into(),
        internal: c.internal,
        status: c.status.as_str().into(),
    }
}

/// Файла в базе нет, хотя указатель его помнит: удалили только что.
const GONE: &str = "файла заявки в базе уже нет";
/// Сетевой диск не подключён: заявка нашлась по указателю, а прочитать её неоткуда.
const AWAY: &str = "папка базы знаний недоступна";

/// Строка сменилась: найденное по прежней пока видно, но бледно; короткой группа не нужна. Ответ — через сколько искать (`look_after`).
pub(super) fn line_changed(st: &mut State) -> Option<Duration> {
    let long = st.palette.number.is_some() || words_for_base(st).encode_utf16().count() >= search::MIN_WORDS;
    let pause = st.palette.index_pause.unwrap_or(INDEX_PAUSE);
    let b = &mut st.palette.base;
    b.generation += 1; // ответ на прежнюю строку уже не нужен
    (b.wanted, b.stale, b.all) = (long, b.found.is_some(), false);
    if !long {
        (b.found, b.stale) = (None, false);
    }
    long.then_some(pause)
}

/// Слова строки для базы: условия относятся к серверу; без него «тип: дом» — просто слова.
fn words_for_base(st: &State) -> String {
    let line = &st.palette.line;
    if st.alone() { conditions::plain_words(line) } else { conditions::words(line) }.join(" ")
}
