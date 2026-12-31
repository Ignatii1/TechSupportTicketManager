//! Форма «Ответить…» (1.14.0): открыть, сверить заявку перед отправкой, отправить один раз, сказать, чем кончилось. Что на кнопке и что считать
//! новостью — `reply.rs`; сам запрос — `Client::change_task`.
//!
//! Одна форма — одна заявка, а у формы — одна ступень (`Stage`). Запись начинается в одном месте (`App::put_reply`) и только со ступени «сверяется»;
//! пока ответа на неё нет, форма жива, даже если её закрыли: открыть заявку снова — увидеть ту же форму, запертую, а не начать вторую запись.

use super::*;
use crate::conversation::{Row, to_rows};
use crate::intraservice::{Client, Event, LifetimePage, Outcome};
use crate::knowledge::Mark;
use crate::pages;
use crate::reply::{
    Form, News, Phrase, arrived, choices, column_after, first_name, hello, hint, news, offered, put as put_phrase, reminder, title, whom,
};
use crate::rules::same_name;
use crate::turns::Side;
use crate::{ReplyData, ReplyRecord};

/// Столько выход ждёт ответа на запись, что уже ушла.
const LEAVE_WAIT: Duration = Duration::from_secs(10);
/// Прежних записей со словами в форме — не больше; новые видны все.
const OLDER: usize = 4;

const NOT_SENT: &str = "Не отправлено";

/// Куда ответ: карточка доски, номер заявки и чья это учётная запись — у другой под этим номером другая заявка.
#[derive(Clone)]
pub(super) struct To {
    key: String,
    number: i32,
    account: String,
}

impl To {
    /// Та же заявка — и с другой карточки: номер на доске может повториться.
    fn same(&self, to: &To) -> bool {
        (self.number, &self.account) == (to.number, &to.account)
    }

    /// Всё та же учётная запись, и карточка этой заявки на доске.
    fn here(&self, st: &State) -> bool {
        self.ours(st) && st.board.find(&self.key).is_some_and(|t| t.intraservice_id == Some(self.number))
    }

    fn ours(&self, st: &State) -> bool {
        account_key(&st.settings) == self.account
    }
}

#[derive(PartialEq)]
enum Stage {
    /// Заявка читается: писать можно, отправить — ещё нет.
    Reading,
    /// Не прочиталась — «Повторить».
    Unread,
    Ready,
    /// Кнопку нажали: заявку перечитывают. Правки до конца сверки ещё попадут в ответ.
    Checking,
    /// Запись ушла.
    Sending,
    /// Запись ушла, а ответа сервера не было (почему): смотрим в заявке, дошла ли.
    Lost(String),
}

/// Заявка, как её отдал сервер.
pub(super) struct Look {
    task: intraservice::Task,
    allowed: Option<Vec<i32>>,
    page: LifetimePage,
}

/// Сначала карточка, потом переписка: написали между ними — запись в переписке есть, и сверка её увидит. Наоборот — у карточки был бы уже новый
/// `Changed`, и сервер принял бы ответ поверх записи, которой никто не видел.
fn look(client: &Client, number: i32) -> Result<Look, String> {
    let (task, allowed) = client.get_task_with_rights(number)?;
    Ok(Look { task, allowed, page: client.get_lifetime_page(number, 1)? })
}

/// Ответы потоков; `id` — какой форме.
pub(super) enum Answer {
    Read {
        id: u64,
        read: Result<(Vec<intraservice::Status>, Look), String>,
    },
    Hint {
        id: u64,
        text: String,
    },
    Checked {
        id: u64,
        look: Result<Look, String>,
    },
    Outcome {
        id: u64,
        outcome: Outcome,
    },
    /// Заявка после записи; `me` — моё имя, если ищут мой ответ.
    After {
        id: u64,
        to: To,
        look: Result<(Look, String), String>,
    },
}

/// Карточку перенесли рукой — форма предлагает тот же шаг в Интрасервисе.
struct Offer {
    column: Status,
    /// Колонка, как она названа на доске.
    title: String,
    /// Статус, назначенный ей в настройках; None — обычное правило.
    named: Option<(i32, String)>,
    /// Что выбрано за человека.
    chosen: Option<i32>,
    /// Черновик, каким он был до переноса.
    draft: Form,
    /// В форме что-то набрали или выбрали сами.
    touched: bool,
}

struct Open {
    id: u64,
    to: To,
    stage: Stage,
    form: Form,
    title: String,
    status: String,
    status_id: Option<i32>,
    directory: Vec<intraservice::Status>,
    /// Куда можно перевести — по правам и справочнику.
    choices: Vec<intraservice::Status>,
    /// Переписка, что на экране: с ней и сверяют.
    page: LifetimePage,
    /// Записи, что появились, пока писали.
    fresh: Vec<Event>,
    reads: i32,
    hint: String,
    note: String,
    problem: bool,
    /// None — форму открыли кнопкой, а не переносом.
    offer: Option<Offer>,
    /// Фраза, что вписала «Напомнить».
    phrase: Option<String>,
}

impl Open {
    /// Перенесли, а форму ещё не трогали.
    fn untouched_offer(&self) -> bool {
        self.offer.as_ref().is_some_and(|o| !o.touched)
    }

    /// Заявка прочитана: выбрать статус колонки, а нельзя — сказать почему (`OfferStatusCoreAsync` у C#). false — предлагать нечего: он уже стоит
    /// или на сервере такого нет, а в настройках его и не называли.
    fn choose_offered(&mut self) -> bool {
        let Some(offer) = &mut self.offer else { return true };
        let named = offer.named.as_ref().map(|(id, name)| (*id, name.as_str()));
        // «уже стоит» — по номеру: название в настройках могло устареть
        if named.is_some_and(|(id, _)| self.status_id == Some(id)) {
            return false;
        }
        let note = match offered(offer.column, named, &self.directory) {
            Ok(None) => return false,
            Ok(Some(s)) if self.status_id == Some(s.id) => return false,
            Ok(Some(s)) if self.choices.iter().any(|c| c.id == s.id) => {
                offer.chosen = Some(s.id);
                self.form.status = Some(s);
                return true;
            }
            Ok(Some(s)) => format!("«{}» этой заявке сейчас недоступен — права не дают. Можно выбрать из доступных.", s.name),
            Err(name) => format!(
                "В настройках для «{}» — «{name}», а на сервере такого статуса нет: выберите сами или «Только на доске».",
                offer.title
            ),
        };
        self.say(&note);
        true
    }

    /// Фраза, которую никто не менял, — не набранное: в черновик не идёт.
    fn drop_phrase(&mut self) {
        if self.phrase.as_ref() == Some(&self.form.text) {
            self.form.text.clear();
        }
    }

    /// Что из закрытой формы станет черновиком. После переноса: не трогали — черновик, каким был; трогали — слова и кто их увидит, но не
    /// предложенный статус: его выбрал не человек.
    fn into_draft(mut self) -> Form {
        self.drop_phrase();
        match self.offer {
            None => self.form,
            Some(offer) if !offer.touched => offer.draft,
            Some(_) if self.form.words().is_empty() => Form::default(),
            Some(offer) => Form { status: self.form.status.filter(|s| offer.chosen != Some(s.id)), ..self.form },
        }
    }

    fn on_its_way(&self) -> bool {
        matches!(self.stage, Stage::Sending | Stage::Lost(_))
    }

    fn say(&mut self, note: &str) {
        (self.note, self.problem) = (note.to_string(), false);
    }

    fn trouble(&mut self, why: String) {
        (self.note, self.problem) = (why, true);
    }

    /// Показать заявку такой, как она прочитана. Ответ — что стало новым и, если выбранного статуса больше нет, почему он снят.
    fn take(&mut self, look: Look) -> (News, Option<String>) {
        let (shown, now) = same_depth(&self.page, &look.page);
        let mut news = news(&shown, &now);
        if news == News::Nothing && self.status_id != look.task.status_id {
            news = News::StatusOnly(Vec::new()); // сменили без записи в переписке
        }
        self.fresh = match &news {
            News::Records(at) => at.iter().map(|&i| now[i].clone()).collect(),
            _ => Vec::new(),
        };
        self.title = one_line(&look.task.name);
        (self.status, self.status_id) = (look.task.status, look.task.status_id);
        self.choices = choices(&self.directory, look.allowed.as_deref(), self.status_id);
        self.page = look.page;
        self.reads += 1;
        (news, self.drop_gone_status())
    }

    /// Кнопка обещает только то, что можно сейчас.
    fn drop_gone_status(&mut self) -> Option<String> {
        let chosen = self.form.status.take()?;
        self.form.status = self.choices.iter().find(|s| s.id == chosen.id).cloned();
        self.form.status.is_none().then(|| match self.status_id == Some(chosen.id) {
            true => format!("заявка уже в статусе «{}»", chosen.name),
            false => format!("статус «{}» этой заявке сейчас недоступен", chosen.name),
        })
    }

    /// Все новые записи и до четырёх прежних, свежие первыми; голых смен статуса здесь нет.
    fn records(&self) -> Vec<ReplyRecord> {
        let (fresh, mut older) = (to_rows(&self.fresh), 0);
        // статус строки зависит от соседних — по нему не узнать
        let same = |a: &Row, b: &Row| (a.date, &a.author, &a.text, a.internal) == (b.date, &b.author, &b.text, b.internal);
        let mut out = Vec::new();
        for row in to_rows(&self.page.events).iter().filter(|r| r.text.is_some()) {
            let fresh = fresh.iter().any(|f| same(f, row));
            older += usize::from(!fresh);
            if fresh || older <= OLDER {
                out.push(ReplyRecord { data: panel::comment_data(row), fresh });
            }
        }
        out
    }

    /// Статусы к показу: пока справочника нет — один выбранный, из черновика.
    fn statuses(&self) -> Vec<intraservice::Status> {
        if self.directory.is_empty() { self.form.status.iter().cloned().collect() } else { self.choices.clone() }
    }

    fn data(&self) -> ReplyData {
        let (button, chosen) = (self.form.button(), self.form.status.as_ref());
        ReplyData {
            heading: format!("Ответ в заявку #{}", self.to.number).into(),
            title: self.title.as_str().into(),
            status: self.status.as_str().into(),
            hint: self.hint.as_str().into(),
            chosen: chosen.and_then(|c| self.statuses().iter().position(|s| s.id == c.id)).map_or(-1, |i| i as i32),
            internal: self.form.internal,
            required: chosen.is_some_and(|s| s.is_comment_required) && self.form.words().is_empty(),
            button: button.text.into(),
            enabled: self.stage == Stage::Ready && button.enabled,
            loading: self.stage == Stage::Reading,
            busy: self.on_its_way(),
            failed: self.stage == Stage::Unread,
            note: self.note.as_str().into(),
            note_problem: self.problem,
            close_text: if self.offer.is_some() { "Только на доске" } else { "Закрыть" }.into(),
            reads: self.reads,
        }
    }
}

/// Обе первые страницы — на одну глубину: запись, что ушла за край или пришла из-за него, — не новость.
fn same_depth(shown: &LifetimePage, now: &LifetimePage) -> (Vec<Event>, Vec<Event>) {
    let edge = |p: &LifetimePage| p.events.iter().filter_map(|e| e.date).min().filter(|_| p.has_more);
    let from = edge(shown).max(edge(now));
    let cut = |p: &LifetimePage| p.events.iter().filter(|e| e.date.is_none() || e.date >= from).cloned().collect();
    (cut(shown), cut(now))
}

/// Все формы программы: та, что на экране, и те, чей ответ ещё в пути.
#[derive(Default)]
pub(super) struct Replies {
    forms: Vec<Open>,
    shown: Option<u64>,
    /// Набранное в закрытых формах — по номерам заявок этой учётной записи; живёт запуск.
    drafts: HashMap<i32, Form>,
    last_id: u64,
    leave_wait: Option<Duration>,
    /// Программу закрывают: сказать человеку уже негде — остаётся errors.log.
    pub leaving: bool,
    records: Rc<VecModel<ReplyRecord>>,
    statuses: Rc<VecModel<SharedString>>,
    phrases: Rc<VecModel<SharedString>>,
}

impl Replies {
    fn find(&mut self, id: u64) -> Option<&mut Open> {
        self.forms.iter_mut().find(|f| f.id == id)
    }

    fn on_screen(&self) -> Option<&Open> {
        self.forms.iter().find(|f| self.shown == Some(f.id))
    }

    fn on_screen_mut(&mut self) -> Option<&mut Open> {
        self.shown.and_then(|id| self.find(id))
    }

    fn remove(&mut self, id: u64) -> Option<Open> {
        if self.shown == Some(id) {
            self.shown = None;
        }
        let at = self.forms.iter().position(|f| f.id == id)?;
        Some(self.forms.remove(at))
    }

    /// Набранное — в черновик; один вид («только сотрудники») без слов и статуса — не черновик.
    fn keep(&mut self, number: i32, form: Form) {
        if !form.words().is_empty() || form.status.is_some() {
            self.drafts.insert(number, form);
        }
    }

    /// Форма ушла с экрана. Ответ в пути идёт дальше; сверка бросается — тогда в ответе та, что сверялась.
    fn hide(&mut self) -> Option<To> {
        let form = self.on_screen()?;
        if form.on_its_way() {
            self.shown = None;
            return None;
        }
        let form = self.shown.and_then(|id| self.remove(id))?;
        let interrupted = (form.stage == Stage::Checking).then(|| form.to.clone());
        self.keep(form.to.number, form.into_draft());
        interrupted
    }
}

impl App {
    /// Сколько выход (`finish`) ждёт ответа на запись, что уже ушла.
    pub fn leave_wait(&self) -> Duration {
        self.state.borrow().replies.leave_wait.unwrap_or(LEAVE_WAIT)
    }

    /// Другой срок: проверки не ждут десять секунд.
    pub fn use_leave_wait(&self, limit: Duration) {
        self.state.borrow_mut().replies.leave_wait = Some(limit);
    }

    /// Отвечать из программы разрешено, и есть чем: выключатель, Интрасервис, доска своя.
    fn may_reply(st: &State) -> bool {
        st.settings.allow_reply() && st.settings.use_intraservice && st.store.is_some() && st.client.is_ok()
    }

    pub(super) fn can_reply(st: &State, t: &Ticket) -> bool {
        App::may_reply(st) && t.intraservice_id.is_some()
    }

    // ---------- на экране ----------

    /// Кнопки «Ответить…» и «Напомнить» у выбранной карточки; вторая — пока карточка ждёт, по тому же судье, что рисует отметку.
    pub(super) fn show_reply_button(w: &MainWindow, st: &State) {
        let ticket = st.board.find(&w.get_selected_key()).filter(|t| App::can_reply(st, t));
        let number = ticket.and_then(|t| t.intraservice_id);
        let waits = ticket.is_some_and(|t| {
            let place = st.silence.place(t, now().date_naive(), &st.settings);
            matches!(place.side, Side::Waiting | Side::Silent) || place.mark == Some(Mark::Due)
        });
        let remind = number.filter(|_| waits).map(|n| format!("Напомнить: #{n}"));
        w.set_remind(remind.unwrap_or_default().into());
        w.set_can_reply(number.is_some());
        w.set_reply_draft(number.is_some_and(|n| st.replies.drafts.contains_key(&n)));
    }

    fn show_reply(w: &MainWindow, st: &State) {
        App::show_reply_button(w, st);
        put(&st.replies.phrases, st.settings.phrases().iter().map(|p| title(&p.name).into()).collect());
        if let Some(f) = st.replies.on_screen() {
            put(&st.replies.statuses, f.statuses().iter().map(|s| s.name.as_str().into()).collect());
            put(&st.replies.records, f.records());
            w.set_reply(f.data());
        }
        w.set_reply_open(st.replies.on_screen().is_some());
    }

    /// «Ответить…», R или «Напомнить» (`remind`): форма заявки выбранной карточки — сразу, с тем, что о ней известно; остальное дочитывается.
    fn open_reply(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, remind: bool) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Some(to) = App::reply_to(st, &w.get_selected_key()) else { return };
        if st.replies.on_screen().is_some_and(|f| f.to.same(&to)) {
            return;
        }
        App::drop_reply(w, st, "открыли ответ в другую заявку");
        // её ответ ещё в пути — та же форма, запертая
        match st.replies.forms.iter().find(|f| f.to.same(&to)).map(|f| f.id) {
            Some(id) => st.replies.shown = Some(id),
            None => App::new_reply(w, st, inbox, to, None, remind),
        }
        App::show_opened(w, st);
    }

    /// Карточку перенесли рукой в эту колонку — предложить тот же шаг в Интрасервисе. Перенос стоит при любом исходе.
    pub(super) fn offer_status(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, key: &str, column: Status) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        // два переноса подряд: считается последний
        if st.replies.on_screen().is_some_and(|f| f.stage == Stage::Reading && f.untouched_offer()) {
            st.replies.hide();
        }
        // пишут ответ или он ещё в пути — с ним и разберутся
        let to = App::reply_to(st, key).filter(|to| st.replies.on_screen().is_none() && !st.replies.forms.iter().any(|f| f.to.same(to)));
        if let (Some(to), Some(offer)) = (to, App::offer_for(st, column)) {
            App::new_reply(w, st, inbox, to, Some(offer), false);
        }
        App::show_opened(w, st);
    }

    /// Что предлагать колонке; None — ничего: выключено или статуса у неё нет.
    fn offer_for(st: &State, column: Status) -> Option<Offer> {
        if !st.settings.allow_status_offer() {
            return None;
        }
        let named = match st.settings.status_on_move() {
            Some(mut map) => Some(map[column.index()].take()?),
            None if matches!(column, Status::Waiting | Status::Done) => None,
            None => return None,
        };
        let title = st.settings.columns().title(column).to_string();
        Some(Offer { column, title, named, chosen: None, draft: Form::default(), touched: false })
    }

    /// Куда уйдёт ответ с этой карточки; None — отвечать нельзя или некуда.
    fn reply_to(st: &State, key: &str) -> Option<To> {
        let t = st.board.find(key).filter(|t| App::can_reply(st, t))?;
        Some(To { key: t.id.clone(), number: t.intraservice_id?, account: account_key(&st.settings) })
    }

    /// Новая форма на экране; заявка читается.
    fn new_reply(w: &MainWindow, st: &mut State, inbox: &Arc<Mutex<Vec<Message>>>, to: To, mut offer: Option<Offer>, remind: bool) {
        let Some(t) = st.board.find(&to.key) else { return };
        let (title, status) = (one_line(&t.title), t.external_status.clone().unwrap_or_default());
        let known = st.conversations.life_of(&to.key).and_then(|life| life.as_ref().ok()).or(st.conversations.fresh(&to.key));
        let page = known.cloned().unwrap_or_default();
        let mut form = st.replies.drafts.remove(&to.number).unwrap_or_default();
        if let Some(offer) = &mut offer {
            offer.draft = form.clone();
            form.status = None; // выберется статус колонки
        }
        // черновик со словами не заменяется; без слов — пустой, его статус остаётся
        let phrase = (remind && form.words().is_empty()).then(|| {
            // и в день возврата: отметка «пора вернуться» имени уже не говорит, а ждали его
            let awaited = st.silence.named(t).map(|named| named.who).unwrap_or_default();
            reminder_for(&st.settings.phrases(), t, &page, st.silence.me(), &awaited)
        });
        if let Some(phrase) = &phrase {
            form.text = phrase.clone();
        }
        st.replies.last_id += 1;
        let id = st.replies.last_id;
        st.replies.forms.push(Open {
            id,
            to,
            stage: Stage::Reading,
            form,
            title,
            status,
            status_id: None,
            directory: Vec::new(),
            choices: Vec::new(),
            page,
            fresh: Vec::new(),
            reads: 0,
            hint: String::new(),
            note: String::new(),
            problem: false,
            offer,
            phrase,
        });
        st.replies.shown = Some(id);
        App::read_reply(st, id, w, inbox);
    }

    /// На экране другая форма: её текст — в поле.
    fn show_opened(w: &MainWindow, st: &State) {
        if let Some(f) = st.replies.on_screen() {
            w.set_reply_text(f.form.text.as_str().into());
        }
        App::show_reply(w, st);
    }

    /// Прочитать заявку для формы; подсказка агента — после: база бывает на сетевом диске, и ответ её не ждёт.
    fn read_reply(st: &mut State, id: u64, w: &MainWindow, inbox: &Arc<Mutex<Vec<Message>>>) {
        let Ok(client) = st.client.clone() else { return };
        let dir = st.settings.knowledge_path(&st.data_dir);
        let Some(f) = st.replies.find(id) else { return };
        f.stage = Stage::Reading;
        f.say("");
        let (number, weak, inbox) = (f.to.number, w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let read = client.get_statuses().and_then(|statuses| Ok((statuses, look(&client, number)?)));
            post(&inbox, &weak, Message::Reply(Box::new(Answer::Read { id, read })));
            let text = pages::answer(&dir, Some(number)).ok().flatten().map(|page| hint(&page)).unwrap_or_default();
            if !text.is_empty() {
                post(&inbox, &weak, Message::Reply(Box::new(Answer::Hint { id, text })));
            }
        });
    }

    /// Правка в форме: пока ответ в пути, поля заперты.
    fn edit_reply(w: &MainWindow, state: &Rc<RefCell<State>>, change: impl FnOnce(&mut Open)) {
        let mut st = state.borrow_mut();
        if let Some(f) = st.replies.on_screen_mut().filter(|f| !f.on_its_way()) {
            change(f);
            f.offer.iter_mut().for_each(|offer| offer.touched = true);
            App::show_reply(w, &st);
        }
    }

    /// Кнопка фразы: поле меняется тем же путём, что и набором, — оттуда черновик, слова на кнопке отправки и замок.
    fn press_phrase(w: &MainWindow, state: &Rc<RefCell<State>>, at: i32) {
        let text = {
            let st = state.borrow();
            let phrase = usize::try_from(at).ok().and_then(|at| st.settings.phrases().into_iter().nth(at));
            st.replies
                .on_screen()
                .filter(|f| !f.on_its_way())
                .zip(phrase)
                .map(|(f, phrase)| put_phrase(&f.form.text, &phrase.text, &greeting(&st, f)))
        };
        let Some(text) = text else { return };
        w.set_reply_text(text.as_str().into());
        App::edit_reply(w, state, |f| f.form.text = text);
    }

    /// «Закрыть» и Esc. Сверялась — не отправлено, и строка панели говорит об этом: вопросом поверх доски закрывшего не отвлекают.
    fn close_reply(w: &MainWindow, state: &Rc<RefCell<State>>) {
        let mut st = state.borrow_mut();
        if let Some(to) = st.replies.hide() {
            let why = "не отправлено: форму закрыли";
            if w.get_selected_key() == to.key.as_str() {
                st.sync_message = (to.key, why.to_string());
            } else {
                App::reply_report(w, &mut st, &to, why);
            }
        }
        App::show_reply(w, &st);
        App::show_panel_in(w, &st, false);
    }

    /// Форму убирает не её «Закрыть»: прерванная сверка сказана вопросом поверх доски.
    fn drop_reply(w: &MainWindow, st: &mut State, why: &str) {
        if let Some(to) = st.replies.hide() {
            App::reply_report(w, st, &to, &format!("{NOT_SENT}: {why}, пока заявка сверялась."));
        }
        App::show_reply(w, st);
    }

    /// Человек открыл другую карточку (уведомление, «Открыть на доске»): форма прежней закрывается, черновик цел.
    pub(super) fn reply_gives_way(w: &MainWindow, state: &Rc<RefCell<State>>, key: &str) {
        let mut st = state.borrow_mut();
        if !key.is_empty() && st.replies.on_screen().is_some_and(|f| f.to.key != key) {
            App::drop_reply(w, &mut st, "открыли другую заявку");
        }
    }

    /// Поверх доски пишут ответ: новая карточка его не заслоняет.
    pub(super) fn replying(st: &State) -> bool {
        st.replies.on_screen().is_some()
    }

    /// Настройки применены: отвечать запретили — форма закрыта, черновик цел; другая учётная запись — забыто всё, кроме ответа, что уже в пути.
    pub(super) fn reply_settings_applied(w: &MainWindow, st: &mut State, account_moved: bool) {
        if account_moved {
            App::drop_reply(w, st, "сменили учётную запись");
            st.replies.drafts.clear();
        } else if !App::may_reply(st) {
            App::drop_reply(w, st, "отвечать из программы выключили");
        }
        // сохранённый список фраз виден сразу и в открытой форме
        App::show_reply(w, st);
    }

    fn reply_report(w: &MainWindow, st: &mut State, to: &To, text: &str) {
        App::tell(w, st, &format!("Ответ в заявку #{}", to.number), text);
    }

    // ---------- отправка ----------

    /// Почему в эту заявку сейчас не отправить.
    fn reply_barrier(st: &State, to: &To) -> Option<&'static str> {
        if !to.ours(st) {
            Some("сменили учётную запись")
        } else if !App::may_reply(st) {
            Some("отвечать из программы выключили")
        } else {
            (!to.here(st)).then_some("карточки уже нет на доске")
        }
    }

    /// Кнопка: заявку — перечитать, и только потом отправить (`reply_checked`). Нажатие, пока идёт прежнее, — ничего.
    fn send_reply(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Some(f) = st.replies.on_screen().filter(|f| f.stage == Stage::Ready && f.form.button().enabled) else { return };
        let (id, number, barrier) = (f.id, f.to.number, App::reply_barrier(st, &f.to));
        let client = st.client.clone();
        let Some(f) = st.replies.find(id) else { return };
        match (barrier, client) {
            (Some(why), _) => f.trouble(format!("{NOT_SENT}: {why}")),
            (None, Err(why)) => f.trouble(format!("{NOT_SENT}: {why}")),
            (None, Ok(client)) => {
                f.stage = Stage::Checking;
                f.say("проверяю заявку…");
                let (weak, inbox) = (w.as_weak(), inbox.clone());
                std::thread::spawn(move || {
                    let look = look(&client, number);
                    post(&inbox, &weak, Message::Reply(Box::new(Answer::Checked { id, look })));
                });
            }
        }
        App::show_reply(w, st);
    }

    /// Заявка перечитана: всё, как видел человек, — отправить то, что в форме сейчас; нет — сказать и показать, какая она теперь.
    fn reply_checked(w: &MainWindow, st: &mut State, inbox: &Arc<Mutex<Vec<Message>>>, id: u64, look: Result<Look, String>) {
        let Some(to) = st.replies.find(id).filter(|f| f.stage == Stage::Checking).map(|f| f.to.clone()) else { return };
        let barrier = App::reply_barrier(st, &to);
        let Some(f) = st.replies.find(id) else { return };
        let why = match (barrier, look) {
            (Some(why), _) => format!("{NOT_SENT}: {why}"),
            (None, Err(e)) => format!("{NOT_SENT}: {e}"),
            (None, Ok(look)) => {
                let changed = look.task.changed_text.clone();
                match f.take(look) {
                    (News::Nothing, None) if f.form.button().enabled => return App::put_reply(w, st, inbox, id, changed),
                    // стёрли, пока сверялась
                    (News::Nothing, None) => match &f.form.status {
                        Some(s) => format!("{NOT_SENT}: статусу «{}» нужен комментарий", s.name),
                        None => format!("{NOT_SENT}: ответ пуст"),
                    },
                    (News::Nothing, Some(gone)) => format!("{NOT_SENT}: {gone}"),
                    (news, gone) => with_gone(news.words().to_string(), gone),
                }
            }
        };
        f.stage = Stage::Ready;
        App::reply_failed(w, st, id, why);
    }

    /// Единственное место, откуда в Интрасервис уходит запись: форма только что сверена, и с этой ступени она уйдёт один раз.
    fn put_reply(w: &MainWindow, st: &mut State, inbox: &Arc<Mutex<Vec<Message>>>, id: u64, changed: Option<String>) {
        let Ok(client) = st.client.clone() else { return };
        let Some(f) = st.replies.find(id).filter(|f| f.stage == Stage::Checking) else { return };
        f.stage = Stage::Sending;
        f.say("отправляю…");
        let (to, change, weak, inbox) = (f.to.clone(), f.form.change(changed), w.as_weak(), inbox.clone());
        std::thread::spawn(move || {
            let outcome = client.change_task(to.number, &change);
            let lost = matches!(outcome, Outcome::Unknown(_));
            let settled = matches!(outcome, Outcome::Refused { conflict: false, .. });
            post(&inbox, &weak, Message::Reply(Box::new(Answer::Outcome { id, outcome })));
            if settled {
                return; // в заявке ничего не изменилось
            }
            // кто я — узнать свой ответ среди чужих; без имени «дошёл» сказать нельзя
            let me = if lost { client.get_current_user().map(|me| me.name) } else { Ok(String::new()) };
            let look = me.and_then(|me| Ok((look(&client, to.number)?, me)));
            post(&inbox, &weak, Message::Reply(Box::new(Answer::After { id, to, look })));
        });
        App::show_reply(w, st);
    }

    // ---------- чем кончилось ----------

    fn reply_outcome(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        id: u64,
        outcome: Outcome,
    ) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let leaving = st.replies.leaving;
        let Some(f) = st.replies.find(id).filter(|f| f.stage == Stage::Sending) else { return };
        match outcome {
            Outcome::Done => {
                let status = f.form.status.clone();
                drop(guard);
                let sent = now().format("отправлено %d.%m в %H:%M").to_string();
                App::reply_done(w, state, inbox, timer, id, &sent, status);
            }
            Outcome::Refused { why, conflict } => {
                // заявка уже другая: пока новое не показано, снова не отправить
                f.stage = if conflict { Stage::Reading } else { Stage::Ready };
                App::reply_failed(w, st, id, format!("{NOT_SENT}: {why}"));
            }
            Outcome::Unknown(why) => {
                let line = format!("Ответ в заявку #{}: неизвестно, дошёл ли: {why}", f.to.number);
                f.stage = Stage::Lost(why);
                f.say("ответа сервера не было — смотрю, что в заявке…");
                log(st, &line); // слов ответа в журнале нет
                if leaving {
                    st.replies.remove(id);
                }
                App::show_reply(w, st);
            }
        }
    }

    /// Отправлено: набранное ушло вместе с формой, карточка — по новому статусу, под заголовком панели — `line`.
    fn reply_done(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        id: u64,
        line: &str,
        status: Option<intraservice::Status>,
    ) {
        let key = {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            let Some(f) = st.replies.remove(id) else { return };
            App::show_reply(w, st);
            if !f.to.here(st) {
                return;
            }
            let To { key, number, .. } = f.to;
            if let Some(status) = status {
                let closed = st.settings.closed_names().with_flagged(&f.directory);
                // после переноса рукой карточка уже там, где её хотят видеть
                if let Some(to) = column_after(&status.name, &closed).filter(|_| f.offer.is_none()) {
                    st.board.move_card(&key, to, now());
                }
                if let Some(t) = st.board.find_mut(&key) {
                    t.external_status = Some(status.name);
                }
            }
            if w.get_selected_key() == key.as_str() {
                st.sync_message = (key.clone(), line.to_string());
            }
            // всё, что о заявке прочитано раньше, — ещё без ответа: и переписка, и строка для захода базы
            st.conversations.forget(&key);
            st.card_read.remove(&key);
            st.known_rows.remove(&number);
            if open_can_run(st) {
                App::pass_after_notes(st, Rc::downgrade(state), inbox.clone());
            }
            key
        };
        App::changed(w, state, timer, Scope::Board, &key);
    }

    /// Не ушло или неизвестно: причина — в самой форме; её на экране нет (или нет карточки) — вопросом поверх доски, а набранное — в черновик.
    fn reply_failed(w: &MainWindow, st: &mut State, id: u64, why: String) {
        let shown = st.replies.shown == Some(id);
        let Some(mut f) = st.replies.remove(id) else { return };
        if st.replies.leaving {
            log(st, &format!("Ответ в заявку #{}: {why}", f.to.number));
        } else if shown && f.to.here(st) {
            f.trouble(why);
            st.replies.forms.push(f);
            st.replies.shown = Some(id);
        } else {
            App::reply_report(w, st, &f.to, &why);
            if f.to.ours(st) {
                f.drop_phrase();
                st.replies.keep(f.to.number, f.form);
            }
        }
        App::show_reply(w, st);
    }

    /// Заявка перечитана после записи: переписка и карточка — на доску; форма, что ждала, узнаёт, что в заявке теперь.
    fn reply_after(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        id: u64,
        to: To,
        look: Result<(Look, String), String>,
    ) {
        if let Ok((look, _)) = &look {
            App::reread_after_reply(w, state, timer, &to, look);
        }
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Some(f) = st.replies.find(id) else { return };
        match (&f.stage, look) {
            (Stage::Reading, look) => {
                f.stage = Stage::Ready;
                if let Ok((look, _)) = look {
                    let (_, gone) = f.take(look);
                    f.trouble(with_gone(f.note.clone(), gone));
                }
                App::show_reply(w, st);
            }
            (Stage::Lost(why), Err(_)) => {
                let why = format!(
                    "{}: {why}\nПеречитать заявку не вышло — посмотрите в Интрасервисе, прежде чем отправлять снова",
                    unknown(&f.form)
                );
                f.stage = Stage::Ready;
                App::reply_failed(w, st, id, why);
            }
            (Stage::Lost(why), Ok((look, me))) => {
                let (words, wanted) = (f.form.words(), f.form.status.clone());
                let turned = wanted.as_ref().is_some_and(|s| look.task.status_id == Some(s.id));
                // со словами «дошёл» доказывают только слова: статус мог сменить и другой
                let (found, line, missing) = if words.is_empty() {
                    (turned, "ответа сервера не было, но статус сменился", "Статус у заявки прежний")
                } else {
                    let found = arrived(&f.page.events, &look.page.events, &me, &words, f.form.internal);
                    (found, "ответа сервера не было, но ответ в переписке есть", "В переписке его пока не видно")
                };
                if found {
                    drop(guard);
                    App::reply_done(w, state, inbox, timer, id, line, wanted.clone().filter(|_| turned));
                    if let Some(s) = wanted.filter(|_| !turned) {
                        let text = format!("Ответ в переписке есть, а статус «{}» не поставлен: ответа сервера не было.", s.name);
                        App::reply_report(w, &mut state.borrow_mut(), &to, &text);
                    }
                    return;
                }
                let why = format!("{}: {why}\n{missing} — посмотрите в Интрасервисе, прежде чем отправлять снова", unknown(&f.form));
                let (_, gone) = f.take(look);
                f.stage = Stage::Ready;
                App::reply_failed(w, st, id, with_gone(why, gone));
            }
            _ => {}
        }
    }

    /// То же, что ⟳, только без его сообщения: под заголовком панели — «отправлено».
    fn reread_after_reply(w: &MainWindow, state: &Rc<RefCell<State>>, timer: &Rc<Timer>, to: &To, look: &Look) {
        {
            let mut guard = state.borrow_mut();
            let st = &mut *guard;
            if !to.here(st) || st.store.is_none() {
                return;
            }
            let life = Ok(look.page.clone());
            st.conversations.take(&to.key, &life, w.get_selected_key() == to.key.as_str());
            App::hear(st, &to.key, &life);
            st.known_rows.insert(to.number, crate::export::row_of(&look.task));
            st.card_read.insert(to.key.clone(), crate::clock::instant());
            if let Some(t) = st.board.find_mut(&to.key) {
                sync::apply(t, to.number, &look.task, now());
            }
        }
        App::changed(w, state, timer, Scope::Card, &to.key);
    }

    /// Выход: что уже ушло — дождаться, не дольше `leave_wait`, исход ещё попадёт на доску или в журнал; новое не начинается.
    pub(super) fn finish_replies(&self) {
        let until = crate::clock::instant() + self.leave_wait();
        let sending = || self.state.borrow().replies.forms.iter().any(|f| f.stage == Stage::Sending);
        App::log_unsent(&mut self.state.borrow_mut(), Stage::Checking, "не отправлено — программу закрыли, пока заявка сверялась");
        while sending() && crate::clock::instant() < until {
            std::thread::sleep(Duration::from_millis(20));
            self.window.invoke_deliver();
        }
        App::log_unsent(
            &mut self.state.borrow_mut(),
            Stage::Sending,
            "неизвестно, дошёл ли: программу закрыли, не дождавшись ответа сервера",
        );
    }

    /// Формы с этой ступени больше не ждут: в журнал — номер и почему.
    fn log_unsent(st: &mut State, stage: Stage, why: &str) {
        let (gone, left): (Vec<_>, Vec<_>) = std::mem::take(&mut st.replies.forms).into_iter().partition(|f| f.stage == stage);
        st.replies.forms = left;
        for f in gone {
            log(st, &format!("Ответ в заявку #{}: {why}", f.to.number));
        }
    }

    // ---------- вызовы окна и потоков ----------

    pub(super) fn reply_answered(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        answer: Answer,
    ) {
        match answer {
            Answer::Read { id, read } => {
                let mut st = state.borrow_mut();
                let Some(f) = st.replies.find(id).filter(|f| f.stage == Stage::Reading) else { return };
                match read {
                    Ok((directory, look)) => {
                        f.stage = Stage::Ready;
                        f.directory = directory;
                        let (_, gone) = f.take(look);
                        f.fresh.clear(); // отвечать ещё не начали: всё, что в заявке, — не новость
                        f.say(&gone.map_or_else(String::new, |gone| format!("Статус из черновика снят: {gone}.")));
                        if !f.choose_offered() && f.untouched_offer() {
                            st.replies.hide(); // предлагать нечего — и говорить не о чем
                        }
                    }
                    Err(why) => {
                        f.stage = Stage::Unread;
                        f.trouble(why);
                    }
                }
                App::show_reply(w, &st);
            }
            Answer::Hint { id, text } => {
                let mut st = state.borrow_mut();
                if let Some(f) = st.replies.find(id) {
                    f.hint = text;
                    App::show_reply(w, &st);
                }
            }
            Answer::Checked { id, look } => App::reply_checked(w, &mut state.borrow_mut(), inbox, id, look),
            Answer::Outcome { id, outcome } => App::reply_outcome(w, state, inbox, timer, id, outcome),
            Answer::After { id, to, look } => App::reply_after(w, state, inbox, timer, id, to, look),
        }
    }

    pub(super) fn wire_reply(&self) {
        let w = &self.window;
        {
            let st = self.state.borrow();
            w.set_reply_records(ModelRc::from(st.replies.records.clone()));
            w.set_reply_statuses(ModelRc::from(st.replies.statuses.clone()));
            w.set_reply_phrases(ModelRc::from(st.replies.phrases.clone()));
        }
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_open_reply(move || weak.upgrade().into_iter().for_each(|w| App::open_reply(&w, &state, &inbox, false)));
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_open_reminder(move || weak.upgrade().into_iter().for_each(|w| App::open_reply(&w, &state, &inbox, true)));
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_reply_send(move || weak.upgrade().into_iter().for_each(|w| App::send_reply(&w, &state, &inbox)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_reply_close(move || weak.upgrade().into_iter().for_each(|w| App::close_reply(&w, &state)));
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_reply_retry(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if let Some(id) = st.replies.on_screen().filter(|f| f.stage == Stage::Unread).map(|f| f.id) {
                App::read_reply(&mut st, id, &w, &inbox);
                App::show_reply(&w, &st);
            }
        });
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_reply_phrase(move |i| weak.upgrade().into_iter().for_each(|w| App::press_phrase(&w, &state, i)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_reply_edited(move |text| {
            weak.upgrade().into_iter().for_each(|w| App::edit_reply(&w, &state, |f| f.form.text = text.to_string()))
        });
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_reply_internal(move |on| weak.upgrade().into_iter().for_each(|w| App::edit_reply(&w, &state, |f| f.form.internal = on)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_reply_status(move |i| {
            let Some(w) = weak.upgrade() else { return };
            App::edit_reply(&w, &state, |f| match (usize::try_from(i), f.statuses()) {
                (Err(_), _) => f.form.status = None,
                (Ok(i), mut all) if i < all.len() => f.form.status = Some(all.swap_remove(i)),
                _ => {}
            });
        });
    }
}

/// Фраза «Напомнить»: кого спросить и писал ли пользователь сегодня — по карточке и прочитанной переписке. `me` не известно — здороваемся.
fn reminder_for(phrases: &[Phrase], t: &Ticket, page: &LifetimePage, me: Option<&str>, awaited: &str) -> String {
    let me = me.unwrap_or("");
    let executors = t.executors.as_deref().unwrap_or("").split(',');
    let others: Vec<&str> = executors.chain(page.events.iter().map(|e| e.author.as_str())).collect();
    let name = whom(awaited, t.creator.as_deref().unwrap_or(""), &others, me).and_then(first_name);
    reminder(phrases, name.as_deref(), spoke_today(page, me))
}

/// Писал ли пользователь сегодня в этой заявке; имя ещё не известно — не сказать, значит нет.
fn spoke_today(page: &LifetimePage, me: &str) -> bool {
    let today = now().date_naive();
    let mine = |e: &Event| !me.is_empty() && same_name(me, &e.author) && silence::has_words(e);
    page.events.iter().any(|e| mine(e) && e.date.is_some_and(|d| d.with_timezone(&Local).date_naive() == today))
}

/// Приветствие перед фразой: тому, кто последним писал открыто, кроме меня и автоматики, а не писал никто — заявителю. Пока имя пользователя
/// не известно, по имени не зовут никого: последним мог писать он сам.
fn greeting(st: &State, f: &Open) -> String {
    let me = st.silence.me();
    let last = f.page.events.iter().find(|e| silence::by_person(e) && me.is_none_or(|me| !same_name(me, &e.author)));
    let creator = st.board.find(&f.to.key).and_then(|t| t.creator.as_deref()).unwrap_or("");
    let full = last.map_or(creator, |e| e.author.as_str());
    let name = me.and_then(|me| whom("", full, &[], me)).and_then(first_name);
    hello(name.as_deref(), spoke_today(&f.page, me.unwrap_or("")), f.form.internal)
}

/// Причина и, если выбранного статуса больше нет, — что он снят.
fn with_gone(why: String, gone: Option<String>) -> String {
    match gone {
        Some(gone) => format!("{why}\nВыбранный статус снят: {gone}."),
        None => why,
    }
}

/// Со словами — «дошёл ли» ответ, без них — сменился ли статус.
fn unknown(form: &Form) -> &'static str {
    if form.words().is_empty() {
        "неизвестно, сменился ли статус"
    } else {
        "неизвестно, дошёл ли"
    }
}
