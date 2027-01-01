//! Раздел «Маркировка» в панели (1.16.0): номера заявки строками, «Спросить» и ответ. Номера, запрос и сводка — `marking.rs`; поля настроек —
//! `app/settings.rs`.
//!
//! Спрашивает только нажатие, и вопрос один на всю программу. Ответ принадлежит карточке, из которой спросили: на экране другая — он ждёт у своей
//! (до выхода), карточку удалили — пропадает. Сам ответ не остаётся нигде: из него берётся сводка, она же — заметка.

use super::*;
use crate::MarkingRow;
use crate::marking::{Answer, Client, Number, answer, numbers, summary};
use crate::queries::MOST_NUMBERS;

/// Больше упаковок строками не показываем, пока не попросят.
const FEW: usize = 5;
/// Столько после ответа строки ещё не нажать: вторая половина двойного щелчка — не новый вопрос.
const REST: Duration = Duration::from_millis(700);

type Maker = Rc<dyn Fn(&Settings) -> Result<Client, String>>;

/// Чем кончился вопрос.
pub(super) struct Answered {
    id: u64,
    result: Result<Answer, String>,
    at: Date,
}

/// Вопрос, который сейчас в пути: чей он и о чём.
struct Question {
    id: u64,
    key: String,
    number: Number,
    since: Instant,
}

/// Ответ — под строкой своего номера.
struct Shown {
    number: Number,
    text: String,
    at: Date,
}

#[derive(Default)]
pub(super) struct Marking {
    /// Как собрать клиента; нет — `client_of` (проверки подменяют).
    maker: Option<Maker>,
    last: u64,
    running: Option<Question>,
    /// Ответы по карточкам; о номере — последний.
    answers: HashMap<String, Vec<Shown>>,
    /// Карточка, у которой показаны все упаковки.
    whole: String,
    /// Секунды в «спрашиваю… 12 с».
    clock: Timer,
    rest: Timer,
    rows: Rc<VecModel<MarkingRow>>,
    /// Номера из писем и таблиц заявок, чьи карточки открывали: их читает тот же поток, что ищет похожих. Не одна последняя: ответ о маркировке
    /// приходит и когда открыли уже другую.
    pub attached: HashMap<i32, String>,
}

impl Marking {
    pub(super) fn client(&self, s: &Settings) -> Result<Client, String> {
        match &self.maker {
            Some(make) => make(s),
            None => client_of(s),
        }
    }

    /// Спрашивали ещё прежний сервер, прежним паролем или до своего режима: ответ не нужен, а строки свободны сразу.
    pub(super) fn settings_changed(&mut self, old: &Settings, new: &Settings) {
        let of = |s: &Settings| (s.marking_url.clone(), s.marking_login.clone(), s.marking_password_protected.clone());
        if of(old) != of(new) || !new.use_intraservice {
            self.running = None;
            self.clock.stop();
        }
    }

    fn busy(&self) -> bool {
        self.running.is_some() || self.rest.running()
    }

    fn keep(&mut self, key: &str, shown: Shown) {
        let answers = self.answers.entry(key.to_string()).or_default();
        answers.retain(|a| a.number != shown.number);
        answers.push(shown);
    }
}

fn client_of(s: &Settings) -> Result<Client, String> {
    Ok(Client::new(&s.marking_url, &s.marking_login, &dpapi::unprotect(&s.marking_password_protected)?))
}

fn text_of(number: &Number) -> &str {
    match number {
        Number::Order(text) | Number::Package(text) | Number::Code(text) => text,
    }
}

/// Всё, что сказано в карточке: название, описание, заметки, прочитанная переписка. Ответы 1С — не в счёт: в них десятки чужих номеров.
pub(super) fn texts_of(st: &State, t: &Ticket) -> String {
    let mut texts = vec![t.title.clone(), t.description.clone()];
    texts.extend(t.notes.iter().filter(|n| !n.text.starts_with(crate::queries::ANSWER)).map(|n| n.text.clone()));
    if let Some(Ok(page)) = st.conversations.life_of(&t.id) {
        texts.extend(crate::conversation::to_rows(&page.events).into_iter().filter_map(|row| row.text));
    }
    texts.extend(t.intraservice_id.and_then(|id| st.marking.attached.get(&id)).cloned());
    texts.join("\n")
}

/// Номера карточки. Спросить нельзя — пусто.
fn numbers_of(st: &State, t: &Ticket) -> Vec<Number> {
    let s = &st.settings;
    let set = [&s.marking_url, &s.marking_login, &s.marking_password_protected].iter().all(|field| !field.trim().is_empty());
    if !set || st.alone() || st.store.is_none() || t.intraservice_id.is_none() {
        return Vec::new();
    }
    numbers(&texts_of(st, t))
}

/// «спрошено 14:05»; не сегодня — с числом: программа живёт в трее днями.
pub fn asked_at(at: Date, now: Date) -> String {
    let (at, now) = (at.with_timezone(&Local), now.with_timezone(&Local));
    let form = if at.date_naive() == now.date_naive() { "спрошено %H:%M" } else { "спрошено %d.%m в %H:%M" };
    at.format(form).to_string()
}

impl App {
    /// Как собрать клиента системы маркировки из настроек (проверки — вместо DPAPI: на Linux пароль не расшифровать); Err — почему не собрался.
    pub fn use_marking(&self, make: impl Fn(&Settings) -> Result<Client, String> + 'static) {
        self.state.borrow_mut().marking.maker = Some(Rc::new(make));
    }

    /// Раздел выбранной карточки.
    pub(super) fn show_marking(w: &MainWindow, st: &State) {
        let (key, m) = (w.get_selected_key(), &st.marking);
        let all = st.board.find(&key).map_or(Vec::new(), |t| numbers_of(st, t));
        let orders: Vec<&Number> = all.iter().filter(|n| matches!(n, Number::Order(_))).collect();
        let packages: Vec<&Number> = all.iter().filter(|n| matches!(n, Number::Package(_))).collect();
        let codes = all.len() - orders.len() - packages.len();
        let asking = |n: &Number| m.running.as_ref().filter(|q| key == q.key.as_str() && q.number == *n);
        let answer = |n: &Number| m.answers.get(key.as_str())?.iter().find(|a| a.number == *n);
        // о чём спросили, видно и среди лишних: ответ стоит под своей строкой
        let whole = m.whole == key.as_str();
        let seen = |(i, n): &(usize, &&Number)| whole || *i < FEW || asking(n).is_some() || answer(n).is_some();
        let seen_orders: Vec<&Number> = orders.iter().enumerate().filter(seen).map(|(_, n)| *n).collect();
        let seen: Vec<&Number> = packages.iter().enumerate().filter(seen).map(|(_, n)| *n).collect();
        let (rest_orders, rest) = (orders.len() - seen_orders.len(), packages.len() - seen.len());
        let rows = seen_orders.iter().chain(&seen).map(|n| MarkingRow {
            number: text_of(n).into(),
            asking: asking(n).map_or(String::new(), |q| format!("спрашиваю… {} с", q.since.elapsed().as_secs())).into(),
            answer: answer(n).map_or("", |a| &a.text).into(),
            when: answer(n).map_or(String::new(), |a| asked_at(a.at, now())).into(),
        });
        put(&m.rows, rows.collect());
        let where_ = match (rest, orders.is_empty() || rest_orders > 0) {
            (_, true) => "", // о заказе спросить нельзя — и обещать нечего; а ждут строки и заказов — сказать надо о них
            (n, _) if n % 10 == 1 && n % 100 != 11 => " — найдётся в ответе о заказе",
            _ => " — найдутся в ответе о заказе",
        };
        let hidden: Vec<String> = [(rest_orders, ["заказ", "заказа", "заказов"]), (rest, ["упаковка", "упаковки", "упаковок"])]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, [one, few, many])| format!("{n} {}", plural(n as i64, one, few, many)))
            .collect();
        w.set_marking_more(if hidden.is_empty() { "".into() } else { format!("и ещё {}{where_}", hidden.join(" и ")).into() });
        let count = if codes > MOST_NUMBERS { format!("больше {MOST_NUMBERS}") } else { codes.to_string() };
        w.set_marking_codes(match codes {
            0 => "".into(),
            _ if all.len() == codes => {
                format!("Кодов в заявке: {count}. Спросить можно о заказе или упаковке — впишите номер в заметку.").into()
            }
            _ => format!("Кодов в заявке: {count} — найдутся в ответе о заказе или упаковке").into(),
        });

        w.set_marking_busy(m.busy());
        w.set_marking_there(!all.is_empty());
    }

    /// «Спросить» у номера открытой карточки: один запрос в потоке.
    fn ask_marking(w: &MainWindow, state: &Rc<RefCell<State>>, inbox: &Arc<Mutex<Vec<Message>>>, asked: &str) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        if st.marking.busy() {
            return;
        }
        let key = w.get_selected_key().to_string();
        let Some(t) = st.board.find(&key) else { return };
        let Some(number) = numbers_of(st, t).into_iter().find(|n| text_of(n) == asked) else { return };
        match st.marking.client(&st.settings) {
            Err(e) => st.marking.keep(&key, Shown { number, text: format!("Не удалось: {e}"), at: now() }),
            Ok(client) => {
                let m = &mut st.marking;
                m.last += 1;
                let id = m.last;
                if let Some(answers) = m.answers.get_mut(&key) {
                    answers.retain(|a| a.number != number);
                }
                m.running = Some(Question { id, key, number: number.clone(), since: crate::clock::instant() });
                let (weak, again) = (w.as_weak(), Rc::downgrade(state));
                m.clock.start(TimerMode::Repeated, Duration::from_secs(1), move || App::show_marking_again(&weak, &again));
                let tell = teller(inbox, w);
                let ask = move || client.ask(&number).and_then(|bytes| answer(&bytes));
                work::ask(Job::Marking, ask, move |result| tell(Message::Marking(Answered { id, result, at: now() })));
            }
        }
        App::show_marking(w, st);
    }

    fn show_marking_again(w: &slint::Weak<MainWindow>, state: &Weak<RefCell<State>>) {
        if let (Some(w), Some(state)) = (w.upgrade(), state.upgrade()) {
            App::show_marking(&w, &state.borrow());
        }
    }

    /// Ответ — своей карточке: под строку номера, а слова и данные сервера — ещё и заметкой, если такой у неё нет.
    pub(super) fn marking_answered(
        w: &MainWindow,
        state: &Rc<RefCell<State>>,
        inbox: &Arc<Mutex<Vec<Message>>>,
        timer: &Rc<Timer>,
        done: Answered,
    ) {
        let mut guard = state.borrow_mut();
        let st = &mut *guard;
        let Some(q) = st.marking.running.take_if(|q| q.id == done.id) else { return };
        st.marking.clock.stop();
        let (weak, again) = (w.as_weak(), Rc::downgrade(state));
        st.marking.rest.start(TimerMode::SingleShot, REST, move || App::show_marking_again(&weak, &again));
        let mut noted = false;
        if let Some(t) = st.board.find(&q.key) {
            let text = match &done.result {
                Ok(answer) => summary(&q.number, answer, &numbers_of(st, t)),
                Err(e) => format!("Не удалось: {e}"),
            };
            noted = done.result.is_ok() && !t.notes.iter().any(|n| n.text == text);
            if noted && let Some(t) = st.board.find_mut(&q.key) {
                t.add_note(&text, done.at);
            }
            st.marking.keep(&q.key, Shown { number: q.number, text, at: done.at });
        }
        if noted && open_can_run(st) {
            App::pass_after_notes(st, Rc::downgrade(state), inbox.clone());
        }
        App::show_marking(w, st);
        drop(guard);
        if noted {
            App::changed(w, state, timer, Scope::Card, &q.key);
        }
    }

    pub(super) fn wire_marking(&self) {
        let w = &self.window;
        w.set_marking_rows(ModelRc::from(self.state.borrow().marking.rows.clone()));
        let (weak, state, inbox) = (w.as_weak(), self.state.clone(), self.inbox.clone());
        w.on_ask_marking(move |number| weak.upgrade().into_iter().for_each(|w| App::ask_marking(&w, &state, &inbox, &number)));
        let (weak, state) = (w.as_weak(), self.state.clone());
        w.on_show_all_packages(move || {
            if let Some(w) = weak.upgrade() {
                let mut st = state.borrow_mut();
                st.marking.whole = w.get_selected_key().into();
                App::show_marking(&w, &st);
            }
        });
    }
}
