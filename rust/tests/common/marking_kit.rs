//! Доска с заявками, в которых есть номера маркировки (1.16.0), — для `marking_app` и `marking_look`. Стоит на `paste_kit.rs` (доска, клавиши, часы
//! окна) и `marking_server.rs` (сервер маркировки). Подключается `#[path = "common/marking_kit.rs"] mod bench;` рядом с `mod desk;`, `mod marks;`
//! и тем, что нужно им.
//!
//! Часы окна стоят, пока проверка их не передвинет (`pass_time`): всё, что раздел делает «через время», — таймером Slint. Но секунды в «спрашиваю…
//! 12 с» — настоящие, от нажатия: таймер только обновляет строку, иначе за долгой работой окна они отстали бы.
//!
//! Имена, по которым раздел находят и проверки, и чтец экрана: кнопка строки — «Спросить: <номер>» (button), остальное — своими словами на
//! экране. Раздел — от слова «Маркировка» до следующего раздела панели.

#![allow(dead_code)]

use crate::common::window::Jobs;
use crate::desk::{self, Desk, pass_time, update};
use crate::kit::{self, Setup};
use crate::look::{self, Rect, Role};
use crate::marks::{FOREIGN, LOGIN, Marks, PASSWORD, locked, maker};
use i_slint_backend_testing::{ElementHandle, ElementQuery};
use serde_json::{Value, json};
use std::ops::Deref;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use ticketboard::app::App;

pub const HEAD: &str = "Маркировка";
pub const ASKING: &str = "спрашиваю…";
pub const FAILED: &str = "Не удалось: ";
/// Чем начинается то, что стоит в панели ниже раздела.
const BELOW: [&str; 5] = ["Из базы знаний", "Похожие решённые", "в базе знаний похожих нет", "Вложения", "Заметки"];
/// Окно так высоко, что вся панель на виду: чего за краем, того проверка не найдёт.
pub const TALL: u32 = 3000;

pub struct Bench {
    pub d: Desk,
    pub marks: Marks,
}

impl Deref for Bench {
    type Target = Desk;
    fn deref(&self) -> &Desk {
        &self.d
    }
}

/// Карточка с номером заявки `n` и этим описанием.
pub fn card(n: i32, description: &str) -> Value {
    let mut card = kit::card(n, "InProgress");
    card["Description"] = description.into();
    card["Url"] = desk::url_of(n).into();
    card
}

pub fn bench(name: &str, jobs: &Jobs, cards: Vec<Value>) -> Bench {
    bench_with(name, jobs, cards, json!({}), true)
}

/// `settings` — поверх обычных: система маркировки настроена, заметки в базу не идут — лишних заходов нет.
pub fn bench_with(name: &str, jobs: &Jobs, cards: Vec<Value>, settings: Value, owner: bool) -> Bench {
    let marks = Marks::new();
    let mut all = json!({"KnowledgeOpenTickets": false, "MarkingUrl": marks.url, "MarkingLogin": LOGIN, "MarkingPasswordProtected": locked(PASSWORD)});
    for (name, value) in settings.as_object().expect("settings — объект") {
        all[name] = value.clone();
    }
    // папка у каждой доски своя: показанное окно прежней живёт дальше, и её отложенная запись легла бы поверх этой
    static BENCHES: AtomicUsize = AtomicUsize::new(0);
    let name = format!("{name}-{}", BENCHES.fetch_add(1, SeqCst));
    let e = kit::boot(&name, jobs, Setup { cards, settings: all, owner });
    seams(&e.app);
    let d = Desk::around(e);
    d.size(1280, TALL);
    Bench { d, marks }
}

fn seams(app: &App) {
    app.use_marking(maker);
    app.use_protector(|plain| if plain == "не шифруется" { Err("нет ключа".into()) } else { Ok(locked(plain)) });
}

/// Настройки, как их сохраняет окно «Настройки».
pub fn apply(b: &Bench, change: impl FnOnce(&mut ticketboard::settings::Settings)) {
    kit::apply(&b.e, change);
    update();
}

/// Пароль, который не расшифровать.
pub fn foreign(s: &mut ticketboard::settings::Settings) {
    s.marking_password_protected = FOREIGN.into();
}

/// Элементы окна: слова и место; повторов и пустых нет, сверху вниз, слева направо.
fn shown(d: &Desk, roles: &'static [Role]) -> Vec<(String, Rect, ElementHandle)> {
    let found = ElementQuery::from_root(d.w()).match_predicate(move |e| e.accessible_role().is_some_and(|r| roles.contains(&r))).find_all();
    let mut all: Vec<(String, Rect, ElementHandle)> = Vec::new();
    for e in found {
        // у выделяемого текста слова — значение, у надписи и кнопки — имя
        let value = if e.accessible_role() == Some(Role::TextInput) { e.accessible_value() } else { e.accessible_label() };
        let (text, r) = (value.unwrap_or_default().to_string(), look::rect(&e));
        if r.w > 0.0 && r.h > 0.0 && !all.iter().any(|(t, o, _)| *t == text && *o == r) {
            all.push((text, r, e));
        }
    }
    all.sort_by(|(_, a, _), (_, b, _)| (a.y, a.x).partial_cmp(&(b.y, b.x)).expect("места — числа"));
    all
}

impl Bench {
    /// Та же папка, программа открыта заново.
    pub fn reopened(self) -> Bench {
        let d = self.d.reopened();
        seams(&d.e.app);
        d.size(1280, TALL);
        Bench { d, marks: self.marks }
    }

    // ----- что на экране

    /// Номера, у которых стоит «Спросить», сверху вниз, и можно ли нажать.
    pub fn buttons_of(&self) -> Vec<(String, bool)> {
        let all = shown(&self.d, &[Role::Button]);
        let numbers = all
            .iter()
            .filter_map(|(name, _, e)| Some((name.strip_prefix("Спросить: ")?.to_string(), e.accessible_enabled() != Some(false))));
        numbers.collect()
    }

    pub fn rows(&self) -> Vec<String> {
        self.buttons_of().into_iter().map(|(number, _)| number).collect()
    }

    /// Те, что можно нажать.
    pub fn free(&self) -> Vec<String> {
        self.buttons_of().into_iter().filter(|(_, free)| *free).map(|(number, _)| number).collect()
    }

    /// Место раздела: от его слова до следующего раздела, во всю панель; раздела нет — None.
    pub fn place(&self) -> Option<Rect> {
        let head = look::find(self.w(), HEAD, Role::Text).first().map(look::rect)?;
        let panel = look::place(self.w(), "Заявка", Role::Complementary);
        let next = BELOW.iter().flat_map(|name| look::find(self.w(), name, Role::Text)).map(|e| look::rect(&e).y);
        let end = next.filter(|y| *y > head.y).fold(panel.bottom(), f32::min);
        Some(Rect { x: panel.x, y: head.y, w: panel.w, h: end - head.y })
    }

    /// Слова раздела с их местами (без кнопок); раздела нет — ничего.
    pub fn words(&self) -> Vec<(String, Rect)> {
        let Some(place) = self.place() else { return Vec::new() };
        let all = shown(&self.d, &[Role::Text, Role::TextInput]).into_iter().filter(|(_, r, _)| place.holds(r.x + 1.0, r.y));
        all.map(|(text, r, _)| (text, r)).collect()
    }

    /// Раздел одним текстом, по строке на элемент.
    pub fn section(&self) -> String {
        self.words().into_iter().map(|(text, _)| text).collect::<Vec<_>>().join("\n")
    }

    /// Сколько раз строка (целиком) есть в разделе.
    pub fn lines(&self, line: &str) -> usize {
        self.section().lines().filter(|l| *l == line).count()
    }

    pub fn has(&self, part: &str) -> bool {
        self.section().contains(part)
    }

    /// Секунд в строке «спрашиваю… 12 с»; не спрашивает — None.
    pub fn seconds(&self) -> Option<u64> {
        let section = self.section();
        let after = section.split_once(ASKING)?.1.trim_start();
        after.split(' ').next()?.parse().ok()
    }

    // ----- что делают

    /// Где кнопка этого номера.
    #[track_caller]
    pub fn button(&self, number: &str) -> Rect {
        look::place(self.w(), &format!("Спросить: {number}"), Role::Button)
    }

    /// Щёлкнуть «Спросить» у этого номера.
    #[track_caller]
    pub fn press_on(&self, number: &str) {
        let (x, y) = self.button(number).centre();
        look::click_at(self.window(), x, y);
    }

    /// Дождаться, пока у открытой карточки кончится «спрашиваю…». Часы окна при этом стоят.
    #[track_caller]
    pub fn settled(&self) {
        self.e.wait("«спрашиваю…» кончилось", || !self.has(ASKING));
    }

    /// Дождаться конца вопроса, чей бы он ни был: нажать можно любую строку. После ответа строки гаснут ещё на мгновение (`rest`), поэтому часы
    /// окна, пока ждём, понемногу идут.
    #[track_caller]
    pub fn answered(&self) {
        self.settled();
        self.e.wait("вопрос кончился, и строки свободны", || {
            let free = self.free() == self.rows();
            if !free {
                pass_time(20);
            }
            free
        });
    }

    /// Нажать и дождаться ответа.
    #[track_caller]
    pub fn ask(&self, number: &str) {
        self.rest();
        self.press_on(number);
        self.answered();
    }

    /// Прошла секунда по часам окна: следующее нажатие — не вторая половина двойного щелчка.
    pub fn rest(&self) {
        pass_time(1_000);
    }

    /// Нажать и дождаться, пока сервер получит запрос; ответ придержан.
    #[track_caller]
    pub fn ask_and_hold(&self, number: &str) {
        self.marks.hold();
        let was = self.marks.requests().len();
        self.rest();
        self.press_on(number);
        assert!(self.marks.reached(was + 1), "нажали «Спросить» — запрос дошёл до системы маркировки");
    }

    /// Дойти клавишей Tab до «Спросить» этого номера: дошли — рамка кнопки нарисована иначе. false — не дошли.
    #[track_caller]
    pub fn tab_to(&self, number: &str) -> bool {
        let at = self.button(number);
        let part = || {
            let all = self.drawn();
            let (x, w) = (at.x as usize, at.w as usize);
            let rows = all.points.chunks(all.width).skip(at.y as usize).take(at.h as usize);
            rows.flat_map(|row| row[x..x + w].to_vec()).collect::<Vec<_>>()
        };
        let before = part();
        (0..60).any(|_| {
            self.key(slint::platform::Key::Tab);
            part() != before
        })
    }

    /// Отпустить придержанный ответ и дождаться, пока поток отдаст его окну; окно его ещё не видело.
    #[track_caller]
    pub fn release_unseen(&self) {
        let since = crate::common::window::posted();
        self.marks.release();
        crate::common::window::wait_posted("ответ системы маркировки", since, 1, std::time::Duration::from_secs(6));
    }

    /// Выполнить всё, что потоки прислали окну.
    pub fn deliver(&self) {
        self.e.wait("очередь выполнена", || self.e.jobs.lock().unwrap().is_empty());
        update();
    }

    /// Удалить открытую карточку, как это делает человек.
    pub fn delete_card(&self) {
        self.w().invoke_delete_card();
        self.w().invoke_dialog_accept();
        update();
    }

    /// Тексты заметок, новые первыми.
    pub fn noted(&self, n: i32) -> Vec<String> {
        desk::texts(&self.notes(n))
    }
}
