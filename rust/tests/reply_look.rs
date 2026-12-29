//! Как выглядит форма «Ответить…» (1.14.0, карточка Р3): всё на месте и нажимается мышью в самом узком окне, в среднем и в широком, в
//! светлой и тёмной теме, с длинным названием, ответом в сорок строк и длинными названиями статусов; что нажато, то и названо —
//! щелчок по статусу зовёт `reply-status` с его местом в списке, а не соседним. Данные форме даёт проверка, программа под ней не отвечает
//! (вызовы окна подменены и записываются); что программа по ним делает — `reply_app.rs`.
//!
//! Имена, по которым форму ищут и здесь, и чтец экрана (роль — в скобках): сама форма — её заголовок (form); поле — «Текст ответа»
//! (text-input); кнопка отправки — её же текст, «Закрыть», «Повторить», «Ответить…» у «Переписки» (button); «не менять», два первых
//! статуса, «другой…», «Увидит заявитель», «только сотрудники» — любая роль, кроме text; у выбранного — accessible-checked. «другой…»
//! раскрывает список, строка списка — list-item с названием статуса; имя у него всегда это, а выбранное из списка — accessible-value.

mod common;
#[path = "common/board_kit.rs"]
mod kit;
#[path = "common/look.rs"]
mod look;

use common::window::Jobs;
use i_slint_backend_testing::ElementHandle;
use kit::*;
use look::{Rect, Role, click_at, find, inputs, key, named, one, place, rect, texts_with};
use slint::language::ColorScheme;
use slint::platform::{Key, WindowEvent};
use slint::{Global, LogicalPosition, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use ticketboard::{CommentData, MainWindow, ReplyData, ReplyRecord};

const HEADING: &str = "Ответ в заявку #702180";
const WAITS: &str = "Ожидание ответа пользователя";
const STATUSES: [&str; 4] = [WAITS, "Выполнена", "Открыта", "Отменена"];
const LONG_STATUSES: [&str; 5] = [
    "Ожидание ответа пользователя с автоматическим закрытием через пять рабочих дней",
    "Выполнена подрядной организацией, ждёт подтверждения заявителя и его руководителя",
    "Передана на вторую линию поддержки центрального офиса",
    "Открыта",
    "Отменена",
];
const SIZES: [(u32, u32); 3] = [(960, 600), (1100, 720), (1920, 1080)];

/// Что форма сказала программе.
type Heard = Rc<RefCell<Vec<String>>>;

struct Look {
    k: Kit,
    heard: Heard,
}

fn update() {
    slint::platform::update_timers_and_animations();
}

fn list<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

fn record(author: &str, text: &str, internal: bool, fresh: bool) -> ReplyRecord {
    let data = CommentData { when: "28.12 17:40".into(), author: author.into(), text: text.into(), internal, status: "".into() };
    ReplyRecord { data, fresh }
}

/// Прочитанная заявка, пустой ответ.
fn data() -> ReplyData {
    ReplyData {
        heading: HEADING.into(),
        title: "Принтер на складе".into(),
        status: "В работе".into(),
        chosen: -1,
        button: "Отправить заявителю".into(),
        enabled: true,
        close_text: "Закрыть".into(),
        ..ReplyData::default()
    }
}

impl Look {
    /// Доска с одной карточкой, она выбрана; форма закрыта, все её вызовы записываются.
    fn new(name: &str, width: u32, height: u32) -> Look {
        let k = open(name, &json(&[card(1, "Принтер", "InProgress", r#", "IntraserviceId": 702180"#)]), None);
        k.size(width, height);
        k.select(&id(1));
        let heard = Heard::default();
        let w = &k.app.window;
        let say = |what: &'static str| {
            let heard = heard.clone();
            move || heard.borrow_mut().push(what.to_string())
        };
        w.on_open_reply(say("ответить"));
        w.on_reply_send(say("отправить"));
        w.on_reply_close(say("закрыть"));
        w.on_reply_retry(say("повторить"));
        let h = heard.clone();
        w.on_reply_status(move |i| h.borrow_mut().push(format!("статус {i}")));
        let h = heard.clone();
        w.on_reply_phrase(move |i| h.borrow_mut().push(format!("фраза {i}")));
        let h = heard.clone();
        w.on_reply_internal(move |on| h.borrow_mut().push(format!("внутренний {on}")));
        let h = heard.clone();
        w.on_reply_edited(move |text| h.borrow_mut().push(format!("набрано «{text}»")));
        Look { k, heard }
    }

    fn w(&self) -> &MainWindow {
        &self.k.app.window
    }

    /// Показать форму с этими данными.
    fn show(&self, data: ReplyData, statuses: &[&str], records: Vec<ReplyRecord>, text: &str) {
        let w = self.w();
        w.set_reply(data);
        w.set_reply_statuses(list(statuses.iter().map(|s| SharedString::from(*s)).collect()));
        w.set_reply_records(list(records));
        w.set_reply_text(text.into());
        w.set_reply_open(true);
        update();
        let _ = inputs(w);
        update();
    }

    fn plain(&self, data: ReplyData) {
        self.show(data, &STATUSES, vec![record("Петрова Анна", "Не печатает", false, false)], "");
    }

    #[track_caller]
    fn form(&self) -> Rect {
        place(self.w(), HEADING, Role::Form)
    }

    /// Чем нажимают: элемент с этим именем и любой ролью, кроме текста.
    #[track_caller]
    fn control(&self, name: &str) -> ElementHandle {
        let mut found: Vec<_> = named(self.w(), name).into_iter().filter(|e| e.accessible_role() != Some(Role::Text)).collect();
        assert!(!found.is_empty(), "в форме нет «{name}»");
        found.remove(0)
    }

    /// Щёлкнуть в середину и сказать, что услышала программа.
    #[track_caller]
    fn press(&self, name: &str) -> Vec<String> {
        let (x, y) = rect(&self.control(name)).centre();
        self.press_at(x, y)
    }

    fn press_at(&self, x: f32, y: f32) -> Vec<String> {
        self.heard.borrow_mut().clear();
        click_at(self.k.w(), x, y);
        self.heard.take()
    }

    /// Выбрать мышью в списке «другой…».
    #[track_caller]
    fn pick_other(&self, status: &str) -> Vec<String> {
        let closed = self.k.screen();
        self.press("другой…");
        let _ = inputs(self.w());
        update();
        let popup = popped_up(&closed, &self.k.screen(), self.k.w());
        // строка всплывшего окна знает место только в нём самом, а не на экране
        let (x, y) = rect(&one(self.w(), status, Role::ListItem)).centre();
        let (x, y) = if y >= popup.1 { (x, y) } else { (popup.0 + x, popup.1 + y) };
        self.press_at(x, y)
    }

    fn texts(&self, part: &str) -> bool {
        !texts_with(self.w(), part).is_empty()
    }

    fn theme(&self, dark: bool) {
        ticketboard::Palette::get(self.w()).set_color_scheme(if dark { ColorScheme::Dark } else { ColorScheme::Light });
        update();
    }
}

fn dark_and_light(l: &Look, look: impl Fn(&str)) {
    for (dark, name) in [(false, "светлая"), (true, "тёмная")] {
        l.theme(dark);
        look(name);
    }
}

/// Слова без единого пробела — не переносятся по словам.
fn solid(n: usize) -> String {
    "Ж".repeat(n)
}

/// Самое длинное, что бывает: название, записи, подсказка, причина, статусы, сорок строк ответа.
fn longest() -> (ReplyData, Vec<ReplyRecord>, String) {
    let long = "Не печатает накладные на втором складе после обновления. ".repeat(12);
    let data = ReplyData {
        title: format!("{}{}", "Списание со второго склада закрывается с ошибкой. ".repeat(8), solid(200)).into(),
        status: LONG_STATUSES[2].into(),
        hint: format!("{long}\n\n{long}").into(),
        chosen: 0,
        required: true,
        button: format!("Отправить заявителю и сменить статус на «{}»", LONG_STATUSES[0]).into(),
        note: "неизвестно, дошёл ли: ошибка сервера — записано ли, неизвестно (HTTP 500):\nСбой записи\nВ переписке его пока не видно — посмотрите в Интрасервисе, прежде чем отправлять снова".into(),
        note_problem: true,
        ..data()
    };
    let author = "Константинопольская-Рождественская Александра Владиславовна";
    let records = (0..10).map(|i| record(author, &format!("{long}{}", solid(150)), i == 1, i < 6)).collect();
    let text = (1..=40).map(|i| format!("строка {i}")).collect::<Vec<_>>().join("\n");
    (data, records, text)
}

/// Всё, что нажимают, — внутри формы, друг на друга не налезает и отвечает на щелчок своим вызовом.
fn everything_is_in_place_and_answers(_: &Jobs) {
    let mut wrong = Vec::new();
    for (width, height) in SIZES {
        let l = Look::new(&format!("place-{width}"), width, height);
        for long in [false, true] {
            let statuses: &[&str] = if long { &LONG_STATUSES } else { &STATUSES };
            let at = format!("окно {width}×{height}, длинное {long}");
            let data = if long {
                let (data, records, text) = longest();
                l.show(data.clone(), statuses, records, &text);
                data
            } else {
                let data = data();
                l.plain(data.clone());
                data
            };
            let form = l.form();
            if form.x < 0.0
                || form.y < 0.0
                || form.right() > width as f32
                || form.bottom() > height as f32
                || form.w < 480.0
                || form.h < 300.0
            {
                wrong.push(format!("{at}: форма не помещается или мала: {form:?}"));
            }
            let want: [(&str, &str); 9] = [
                ("Текст ответа", ""),
                ("не менять", "статус -1"),
                (statuses[0], "статус 0"),
                (statuses[1], "статус 1"),
                ("другой…", ""),
                ("Увидит заявитель", "внутренний false"),
                ("только сотрудники", "внутренний true"),
                (data.button.as_str(), "отправить"),
                ("Закрыть", "закрыть"),
            ];
            let places: Vec<(&str, Rect)> = want.iter().map(|(name, _)| (*name, rect(&l.control(name)))).collect();
            // поле длиннее своего окошка: у него сверяется только начало
            for (i, (name, r)) in places.iter().enumerate().skip(1) {
                let inside = r.x >= form.x && r.right() <= form.right() + 0.5 && r.y >= form.y && r.bottom() <= form.bottom() + 0.5;
                if !inside || r.w < 24.0 || r.h < 20.0 {
                    wrong.push(format!("{at}: «{name}» не помещается: {r:?} в {form:?}"));
                }
                for (other, o) in places.iter().skip(i + 1).filter(|(_, o)| r.overlaps(o)) {
                    wrong.push(format!("{at}: «{name}» {r:?} налез на «{other}» {o:?}"));
                }
            }
            for (name, say) in want.iter().filter(|(_, say)| !say.is_empty()) {
                let heard = l.press(name);
                if heard != [*say] {
                    wrong.push(format!("{at}: щелчок по «{name}» — {heard:?}, ждали «{say}»"));
                }
            }
            // список «другой…» — с местом статуса во всём списке, а не среди остальных
            for (i, status) in statuses.iter().enumerate().skip(2) {
                let heard = l.pick_other(status);
                if heard != [format!("статус {i}")] {
                    wrong.push(format!("{at}: «другой…» → «{}» — {heard:?}, ждали «статус {i}»", status));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "не так {}: {wrong:#?}", wrong.len());
}

/// Кнопка говорит, что будет: самые частые слова видны целиком и в самом узком окне.
fn the_button_is_readable(_: &Jobs) {
    let l = Look::new("button", 960, 600);
    let text = format!("Отправить заявителю и сменить статус на «{WAITS}»");
    l.plain(ReplyData { chosen: 0, button: text.as_str().into(), ..data() });
    let r = place(l.w(), &text, Role::Button);
    // буква — около 7 точек; слова могли встать и в две строки
    let (need, lines) = (text.chars().count() as f32 * 6.0, (r.h / 18.0).floor().max(1.0));
    assert!(r.w * lines >= need, "кнопке нужно около {need} точек, а у неё {} × {lines}", r.w);
}

/// Номер и название — в одну строку: длинное обрезано, а не разъехалось.
fn the_heading_is_one_line(_: &Jobs) {
    for (width, height) in SIZES {
        let l = Look::new(&format!("heading-{width}"), width, height);
        let (data, records, text) = longest();
        l.show(data.clone(), &LONG_STATUSES, records, &text);
        let form = l.form();
        for part in [HEADING.to_string(), data.title.chars().take(40).collect()] {
            let rows: Vec<Rect> = (texts_with(l.w(), &part).iter()).flat_map(|t| find(l.w(), t, Role::Text)).map(|e| rect(&e)).collect();
            assert!(!rows.is_empty(), "{width}: «{part}» на экране");
            for r in rows {
                assert!(
                    r.h <= 30.0 && r.right() <= form.right() + 0.5 && r.y < form.y + 60.0,
                    "{width}: «{part}» — одной строкой вверху формы: {r:?} в {form:?}"
                );
            }
        }
    }
}

fn the_records_and_the_hint_are_readable(_: &Jobs) {
    let l = Look::new("records", 1100, 720);
    let records = |fresh: bool| {
        vec![
            record("Петрова Анна", "Уже не надо", false, fresh),
            record("Кузнецова Ольга", "Посмотрю завтра", true, false),
            record("Я Сам", "Проверьте", false, false),
            record("Петрова Анна", "Не печатает", false, false),
        ]
    };
    l.show(data(), &STATUSES, records(false), "");
    for text in [
        "Уже не надо",
        "Посмотрю завтра",
        "Проверьте",
        "Не печатает",
        "Кузнецова Ольга",
        "28.12 17:40",
        "внутр.",
        "В работе",
        "Принтер на складе",
    ] {
        assert!(l.texts(text), "в форме видно «{text}»");
    }
    assert!(!l.texts("Подсказка агента"), "подсказки нет — нет и раздела");
    let before = l.k.screen();
    l.show(data(), &STATUSES, records(true), "");
    assert!(differ(&before, &l.k.screen(), l.form()) > 0, "новая запись отмечена: её видно среди прежних");
    l.show(ReplyData { hint: "Проверьте лоток.".into(), ..data() }, &STATUSES, records(false), "");
    assert!(l.texts("Подсказка агента"), "подсказка — под своим заголовком");
    // её выделяют и копируют
    let hint = inputs(l.w()).into_iter().find(|(text, _)| text == "Проверьте лоток.");
    let (_, r) = hint.expect("слова подсказки — выделяемый текст");
    look::double_click(l.k.w(), r.x + 8.0, r.y + r.h / 2.0);
    key(l.k.w(), "c", true);
    assert_eq!(common::window::clipboard().as_deref(), Some("Проверьте"), "слово из подсказки копируется");
    assert_eq!(l.w().get_reply_text(), "", "но само в ответ не попадает");
}

/// Левый верхний угол всплывшего окна: первая строка картинки, где другим стало много точек подряд идущей рамки (курсор и полосы
/// прокрутки меняют в строке единицы).
#[track_caller]
fn popped_up(a: &Screen, b: &Screen, w: &slint::Window) -> (f32, f32) {
    let size = w.size();
    for y in 0..size.height {
        let other: Vec<u32> = (0..size.width).filter(|&x| a.at(x as f32, y as f32) != b.at(x as f32, y as f32)).collect();
        if other.len() >= 80 {
            return (other[0] as f32, y as f32);
        }
    }
    panic!("«другой…» ничего не раскрыл");
}

/// Шесть новых записей и четыре прежних: список листается, и до последней записи доходят.
fn many_records_scroll(_: &Jobs) {
    for (width, height) in SIZES {
        let l = Look::new(&format!("many-{width}"), width, height);
        let text = "Не печатает накладные на втором складе после обновления, проверяли дважды. ".repeat(3);
        let records = (1..=10).map(|i| record("Петрова Анна", &format!("Запись {i}. {text}"), false, i <= 6)).collect();
        l.show(data(), &STATUSES, records, "");
        // запись, что ушла за край списка, не находится
        let place = |i: usize| -> Option<Rect> {
            let words = texts_with(l.w(), &format!("Запись {i}. "));
            let shown = words.iter().flat_map(|t| named(l.w(), t)).map(|e| rect(&e));
            let selectable = inputs(l.w()).into_iter().filter(|(t, _)| words.contains(t)).map(|(_, r)| r);
            shown.chain(selectable).next()
        };
        let form = l.form();
        let first = place(1).unwrap_or_else(|| panic!("{width}: самой новой записи не видно"));
        assert!(first.y >= form.y && first.y < form.y + 200.0, "{width}: сверху — самая новая: {first:?} в {form:?}");
        assert_eq!(place(10), None, "{width}: проверка сама: десять записей в форму разом не помещаются");
        let (x, y, below) = (first.x + 20.0, first.y + 10.0, rect(&l.control("не менять")).y);
        look::move_to(l.k.w(), x, y);
        for _ in 0..40 {
            let position = LogicalPosition::new(x, y);
            l.k.w().dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -120.0 });
            update();
        }
        let last = place(10).unwrap_or_else(|| panic!("{width}: колесо до последней записи не довело"));
        assert!(last.y >= form.y && last.bottom() <= below, "{width}: последняя видна целиком: {last:?}, статусы с {below}");
        assert_eq!(place(1), None, "{width}: первая ушла вверх");
    }
}

/// Точек в этом месте, что стали другими.
fn differ(a: &Screen, b: &Screen, r: Rect) -> usize {
    let xs = || r.x as usize..r.right() as usize;
    (r.y as usize..r.bottom() as usize)
        .flat_map(|y| xs().map(move |x| (x, y)))
        .filter(|&(x, y)| a.at(x as f32, y as f32) != b.at(x as f32, y as f32))
        .count()
}

fn what_is_wrong_is_said_in_words(_: &Jobs) {
    let l = Look::new("words", 960, 600);
    const REQUIRED: &str = "Комментарий — обязателен для этого статуса";
    l.plain(data());
    assert!(!l.texts(REQUIRED), "статусу слова не нужны — и говорить не о чем");
    assert!(named(l.w(), "Повторить").is_empty(), "прочитано — повторять нечего");
    l.plain(ReplyData { chosen: 3, required: true, enabled: false, ..data() });
    assert!(l.texts(REQUIRED), "сказано, чего не хватает");
    assert_eq!(l.control("Отправить заявителю").accessible_enabled(), Some(false), "чтец экрана слышит, что кнопка недоступна");
    assert!(l.press("Отправить заявителю").is_empty(), "и щелчок по ней ничего не отправляет");
    // не прочиталось: причина и «Повторить», писать можно
    let why = "сервер недоступен: нет ответа за 10 с";
    l.plain(ReplyData { failed: true, enabled: false, note: why.into(), note_problem: true, ..data() });
    let form = l.form();
    let line = find(l.w(), why, Role::Text)
        .into_iter()
        .map(|e| rect(&e))
        .chain(inputs(l.w()).into_iter().filter(|(t, _)| t == why).map(|(_, r)| r))
        .next();
    let line = line.expect("причина на экране");
    assert!(line.y >= form.y && line.bottom() <= form.bottom() + 0.5, "причина внутри формы: {line:?} в {form:?}");
    assert_eq!(l.press("Повторить"), ["повторить"]);
    // обычная строка и беда — разными цветами
    l.plain(ReplyData { note: why.into(), note_problem: true, ..data() });
    let bad = l.k.screen();
    l.plain(ReplyData { note: why.into(), note_problem: false, ..data() });
    assert!(differ(&bad, &l.k.screen(), l.form()) > 0, "беда выделена цветом");
    l.plain(ReplyData { close_text: "Только на доске".into(), ..data() });
    assert_eq!(l.press("Только на доске"), ["закрыть"], "слова закрытия — от программы");
}

fn the_choice_is_seen(_: &Jobs) {
    let l = Look::new("choice", 1100, 720);
    let checked = |name: &str| l.control(name).accessible_checked() == Some(true);
    for (chosen, internal) in [(-1, false), (0, true), (1, false), (3, true)] {
        l.plain(ReplyData { chosen, internal, button: "Отправить".into(), ..data() });
        let what = format!("статус {chosen}, внутренний {internal}");
        assert_eq!([checked("не менять"), checked(STATUSES[0]), checked(STATUSES[1])], [chosen == -1, chosen == 0, chosen == 1], "{what}");
        assert_eq!([checked("Увидит заявитель"), checked("только сотрудники")], [!internal, internal], "{what}");
        let other = l.control("другой…").accessible_value().unwrap_or_default();
        let want = if chosen >= 2 { STATUSES[chosen as usize] } else { "" };
        assert_eq!(
            STATUSES.iter().find(|s| other == **s).copied().unwrap_or(""),
            want,
            "{what}: у «другой…» — выбранный из списка, и только он"
        );
    }
}

/// Колесо над формой статуса не меняет: иначе ушло бы не то, что выбирали.
fn the_wheel_changes_nothing(_: &Jobs) {
    let l = Look::new("wheel", 1100, 720);
    l.plain(data());
    assert_eq!(l.pick_other("Открыта"), ["статус 2"]);
    l.plain(ReplyData { chosen: 2, ..data() });
    let mut wrong = Vec::new();
    for name in ["не менять", STATUSES[0], STATUSES[1], "другой…", "Увидит заявитель", "только сотрудники", "Отправить заявителю"]
    {
        let (x, y) = rect(&l.control(name)).centre();
        look::move_to(l.k.w(), x, y);
        l.heard.borrow_mut().clear();
        for delta_y in [-60.0, -60.0, 60.0] {
            l.k.w().dispatch_event(WindowEvent::PointerScrolled { position: LogicalPosition::new(x, y), delta_x: 0.0, delta_y });
            update();
        }
        if !l.heard.borrow().is_empty() {
            wrong.push(format!("колесо над «{name}»: {:?}", l.heard.take()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Сменился список статусов (свежая карточка), а не выбор: форма сама ничего не выбирает.
fn a_new_list_of_statuses_chooses_nothing(_: &Jobs) {
    let l = Look::new("new-list", 1100, 720);
    l.plain(data());
    l.pick_other("Отменена");
    l.plain(ReplyData { chosen: 3, ..data() });
    l.heard.borrow_mut().clear();
    for (statuses, chosen) in [(&["Выполнена", "Открыта", "Отменена"][..], 2), (&STATUSES[..], -1), (&[][..], -1)] {
        l.show(ReplyData { chosen, ..data() }, statuses, vec![], "");
        assert_eq!(l.heard.take(), [""; 0], "{statuses:?}: пришёл другой список — нажатия не было");
        let other = named(l.w(), "другой…").first().and_then(|e| e.accessible_value()).unwrap_or_default();
        let want = if chosen >= 2 { statuses[chosen as usize] } else { "" };
        assert_eq!(STATUSES.iter().find(|s| other == **s).copied().unwrap_or(""), want, "{statuses:?}: выбрано то же, что было");
    }
}

fn typing_and_mouse_when_it_is_being_sent(_: &Jobs) {
    let l = Look::new("busy", 960, 600);
    l.show(data(), &STATUSES, vec![], "Готово");
    // форма только что открыта: фокус в тексте
    l.heard.borrow_mut().clear();
    key(l.k.w(), Key::End, true);
    key(l.k.w(), "!", false);
    assert_eq!(l.heard.take(), ["набрано «Готово!»"], "набор слышит программа");
    l.show(ReplyData { busy: true, enabled: false, note: "отправляю…".into(), ..data() }, &STATUSES, vec![], "Готово");
    key(l.k.w(), "!", false);
    assert_eq!(l.w().get_reply_text(), "Готово", "уходит — текст заперт");
    for name in ["не менять", STATUSES[0], STATUSES[1], "Увидит заявитель", "только сотрудники", "Отправить заявителю"]
    {
        assert_eq!(l.press(name), [""; 0], "уходит — «{name}» не нажимается");
    }
    l.press("другой…");
    assert!(find(l.w(), "Отменена", Role::ListItem).is_empty(), "и список статусов не раскрывается");
    assert_eq!(l.press("Закрыть"), ["закрыть"], "а закрыть можно");
}

/// Двойной щелчок: сверка ответила между щелчками, и второй пришёлся на кнопку, когда новое уже на экране, но ещё не прочитано. Он ничего не
/// отправляет — ни мышью, ни клавишами; через секунду кнопка снова работает.
fn a_click_right_after_the_news_sends_nothing(_: &Jobs) {
    let l = Look::new("news", 960, 600);
    let shown = |reads: i32, note: &str| ReplyData { reads, note: note.into(), note_problem: !note.is_empty(), ..data() };
    l.show(shown(1, ""), &STATUSES, vec![record("Петрова Анна", "Не печатает", false, false)], "Готово");
    assert_eq!(l.press("Отправить заявителю"), ["отправить"], "проверка сама: кнопка работает");
    let news = || vec![record("Петрова Анна", "Уже печатает", false, true), record("Петрова Анна", "Не печатает", false, false)];
    l.show(shown(2, "Не отправлено: в заявке новые записи."), &STATUSES, news(), "Готово");
    assert_eq!(l.press("Отправить заявителю"), [""; 0], "второй щелчок двойного — не «прочитал и нажал ещё раз»");
    l.heard.borrow_mut().clear();
    key(l.k.w(), Key::Return, true);
    assert_eq!(l.heard.take(), [""; 0], "и Ctrl+Enter");
    // правки и закрытие паузы не ждут
    assert_eq!(l.press("только сотрудники"), ["внутренний true"], "выбор работает сразу");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    update();
    update();
    assert_eq!(l.press("Отправить заявителю"), ["отправить"], "прочитали — кнопка снова отправляет");
    // то же, что на экране, прочитано заново без новостей (отказ сервера) — паузы нет
    l.show(shown(2, "Не отправлено: сервер не принял запись."), &STATUSES, news(), "Готово");
    assert_eq!(l.press("Отправить заявителю"), ["отправить"]);
}

/// Сорок строк: видно то, что набирают сейчас.
fn a_long_answer_follows_the_caret(_: &Jobs) {
    for (width, height) in SIZES {
        let l = Look::new(&format!("caret-{width}"), width, height);
        let (_, records, text) = longest();
        l.show(data(), &STATUSES, records, &text);
        for (name, go) in [("в конце", Key::End), ("в начале", Key::Home)] {
            key(l.k.w(), go, true);
            update();
            let before = l.k.screen();
            for _ in 0..12 {
                key(l.k.w(), "Ж", false);
            }
            let after = l.k.screen();
            let form = l.form();
            // набранное шире полосы прокрутки
            let rows = (form.y as i32..form.bottom() as i32).map(|y| Rect { x: form.x, y: y as f32, w: form.w, h: 1.0 });
            let widest = rows.map(|r| differ(&before, &after, r)).max().unwrap_or(0);
            assert!(widest > 30, "{width}, {name}: набранное видно на экране (в строке стало другим {widest} точек)");
        }
    }
}

fn the_board_is_under_the_form(_: &Jobs) {
    let l = Look::new("under", 1100, 720);
    l.w().set_panel_open(false);
    update();
    let below = l.k.card("#702180 Принтер");
    dark_and_light(&l, |theme| {
        l.w().set_reply_open(false);
        update();
        let bare = l.k.screen().at(4.0, 4.0);
        l.plain(data());
        let (form, screen) = (l.form(), l.k.screen());
        assert_ne!(screen.at(4.0, 4.0), bare, "{theme}: доска под формой притенена");
        let layer = if theme == "тёмная" { (0x2b, 0x2b, 0x2b) } else { (0xff, 0xff, 0xff) };
        assert_eq!(screen.at(form.x + 5.0, form.y + form.h / 2.0), layer, "{theme}: форма — на своём слое, непрозрачна");
    });
    l.k.select("");
    l.plain(data());
    let form = l.form();
    let (x, y) = (below.x + 4.0, below.y + 4.0);
    if !form.holds(x, y) {
        click_at(l.k.w(), x, y);
        assert_eq!(l.k.selected(), "", "щелчок мимо формы доску под ней не трогает");
    }
    click_at(l.k.w(), form.x + 6.0, form.y + 6.0);
    assert_eq!(l.k.selected(), "", "и щелчок по самой форме — тоже");
    assert!(l.w().get_reply_open(), "и форму не закрывает");
}

/// «Ответить…» — в строке заголовка «Переписка», рядом с ⟳ и глазом.
fn the_button_stands_by_the_conversation(_: &Jobs) {
    for width in [960, 1100, 1920] {
        let l = Look::new(&format!("head-{width}"), width, 1400);
        let w = l.w();
        w.set_hidden_events(12);
        w.set_can_reply(false);
        update();
        assert!(texts_with(w, "Ответить…").is_empty(), "{width}: отвечать нельзя — кнопки нет");
        w.set_can_reply(true);
        for (draft, name) in [(false, "Ответить…"), (true, "Ответить… · черновик")] {
            w.set_reply_draft(draft);
            update();
            let (head, panel) = (place(w, "Переписка", Role::Text), l.k.panel());
            let button = place(w, name, Role::Button);
            assert!((button.centre().1 - head.centre().1).abs() <= 6.0, "{width}: «{name}» — в строке заголовка: {button:?}, {head:?}");
            assert!(
                button.x >= head.right() && button.right() <= panel.right(),
                "{width}: «{name}» правее заголовка и внутри панели: {button:?}"
            );
            for other in ["Обновить переписку", "Показать все события (12)"] {
                let o = place(w, other, Role::Button);
                assert!(!button.overlaps(&o) && o.right() <= panel.right(), "{width}: «{name}» {button:?} и «{other}» {o:?}");
            }
            assert_eq!(l.press(name), ["ответить"], "{width}: «{name}» нажимается");
        }
    }
}

// ---------- свои фразы (1.18.0) ----------

const USUAL_NAMES: [&str; 6] = ["Напомнить", "Закрываем?", "Проверьте", "Смотрю", "Пришлите", "Жду"];

/// Двенадцать разных названий по 24 знака.
fn twelve() -> Vec<String> {
    (1..=12).map(|i| format!("Подключение к базе №{i:02}ууу").chars().take(24).collect()).collect()
}

impl Look {
    fn phrases(&self, names: &[impl AsRef<str>]) {
        self.w().set_reply_phrases(list(names.iter().map(|s| SharedString::from(s.as_ref())).collect()));
        update();
        let _ = inputs(self.w());
        update();
    }

    #[track_caller]
    fn phrase(&self, name: &str) -> Rect {
        place(self.w(), &format!("Фраза: {name}"), Role::Button)
    }

    fn phrase_count(&self) -> usize {
        i_slint_backend_testing::ElementQuery::from_root(self.w())
            .match_predicate(|e| e.accessible_label().is_some_and(|l| l.starts_with("Фраза: ")))
            .find_all()
            .len()
    }
}

/// Без фраз ряда нет; с фразами он стоит между «Увидит…» и полем, а щелчок называет место фразы в списке.
fn the_phrases_stand_between_the_choice_and_the_text(_: &Jobs) {
    let l = Look::new("phr-where", 1100, 720);
    l.plain(data());
    let field = |l: &Look| rect(&l.control("Текст ответа"));
    let segment = |l: &Look| rect(&l.control("только сотрудники"));
    assert_eq!(l.phrase_count(), 0, "фраз нет — кнопок нет");
    let bare = field(&l).y - segment(&l).bottom();
    assert!(bare < 24.0, "и места под ряд не оставлено: {bare}");
    l.phrases(&USUAL_NAMES);
    let (over, under) = (segment(&l).bottom(), field(&l).y);
    let mut left = 0.0;
    for (i, name) in USUAL_NAMES.iter().enumerate() {
        let r = l.phrase(name);
        assert!(r.y >= over && r.bottom() <= under, "«{name}» между выбором и полем: {r:?}, {over}..{under}");
        assert!(r.x >= left, "«{name}» — по порядку, не налезает: {r:?} после {left}");
        left = r.right();
        assert_eq!(l.press(&format!("Фраза: {name}")), [format!("фраза {i}")], "щелчок по «{name}»");
    }
    l.phrases(&[] as &[&str]);
    assert_eq!(l.phrase_count(), 0, "список опустел — ряда нет");
    assert!(field(&l).y - segment(&l).bottom() < 24.0, "и поле вернулось на место");
}

/// Всё в форме, ничего друг на друге, всё нажимается.
fn check_phrases(l: &Look, at: &str, names: &[String], send: &str, wrong: &mut Vec<String>) {
    let form = l.form();
    let mut places: Vec<(String, Rect)> = names.iter().map(|n| (n.clone(), l.phrase(n))).collect();
    let count = places.len();
    for name in ["Увидит заявитель", "только сотрудники", "Текст ответа", "не менять", send, "Закрыть"]
    {
        places.push((name.to_string(), rect(&l.control(name))));
    }
    for (i, (name, r)) in places.iter().enumerate() {
        let inside = r.x >= form.x && r.right() <= form.right() + 0.5 && r.y >= form.y && r.bottom() <= form.bottom() + 0.5;
        if !inside && name != "Текст ответа" {
            wrong.push(format!("{at}: «{name}» не помещается: {r:?} в {form:?}"));
        }
        for (other, o) in places.iter().skip(i + 1).filter(|(_, o)| r.overlaps(o)) {
            wrong.push(format!("{at}: «{name}» {r:?} налез на «{other}» {o:?}"));
        }
    }
    let field = rect(&l.control("Текст ответа"));
    let below = rect(&l.control("не менять")).y;
    if below - field.y < 60.0 {
        wrong.push(format!("{at}: полю ответа мало места: {field:?}, статусы с {below}"));
    }
    for (i, (name, r)) in places.iter().take(count).enumerate() {
        // знак в 12 точек — не уже пяти с половиной
        let need = name.chars().count() as f32 * 5.5;
        if r.w < need || r.h < 24.0 {
            wrong.push(format!("{at}: «{name}» обрезана: {r:?}, словам нужно около {need}"));
        }
        let heard = l.press(&format!("Фраза: {name}"));
        if heard != [format!("фраза {i}")] {
            wrong.push(format!("{at}: щелчок по «{name}» — {heard:?}, ждали «фраза {i}»"));
        }
    }
}

fn twelve_long_names_fit_and_wrap(_: &Jobs) {
    let names = twelve();
    assert!(names.iter().all(|n| n.chars().count() == 24), "проверка сама: по 24 знака: {names:?}");
    let mut wrong = Vec::new();
    for (width, height) in SIZES.into_iter().chain([(1280, 720)]) {
        let l = Look::new(&format!("phr-{width}"), width, height);
        for (dark, theme) in [(false, "светлая"), (true, "тёмная")] {
            l.theme(dark);
            let at = format!("окно {width}×{height}, {theme}");
            l.plain(data());
            l.phrases(&names);
            check_phrases(&l, &at, &names, "Отправить заявителю", &mut wrong);
        }
        let rows: std::collections::BTreeSet<i32> = names.iter().map(|n| l.phrase(n).y as i32).collect();
        if rows.len() < 2 {
            wrong.push(format!("окно {width}×{height}: двенадцать длинных названий в одну строку не помещаются: {rows:?}"));
        }
    }
    assert!(wrong.is_empty(), "не так {}: {wrong:#?}", wrong.len());
}

/// Обычные фразы и всё самое длинное в форме разом — и в самом узком окне ряд не выталкивает кнопки.
fn the_usual_phrases_fit_with_the_longest_of_the_rest(_: &Jobs) {
    let usual: Vec<String> = USUAL_NAMES.map(String::from).to_vec();
    let mut wrong = Vec::new();
    for (width, height) in SIZES {
        let l = Look::new(&format!("phr-long-{width}"), width, height);
        let (data, records, text) = longest();
        l.show(data.clone(), &LONG_STATUSES, records, &text);
        l.phrases(&usual);
        check_phrases(&l, &format!("окно {width}×{height}, длинное"), &usual, data.button.as_str(), &mut wrong);
    }
    assert!(wrong.is_empty(), "не так {}: {wrong:#?}", wrong.len());
}

fn the_phrases_are_locked_while_it_is_being_sent(_: &Jobs) {
    let l = Look::new("phr-busy", 960, 600);
    l.plain(data());
    l.phrases(&USUAL_NAMES);
    assert_eq!(l.press("Фраза: Жду"), ["фраза 5"], "проверка сама: кнопка работает");
    l.plain(ReplyData { busy: true, enabled: false, note: "отправляю…".into(), ..data() });
    let _ = inputs(l.w());
    for name in USUAL_NAMES {
        let button = format!("Фраза: {name}");
        assert_eq!(l.control(&button).accessible_enabled(), Some(false), "чтец экрана слышит, что «{name}» недоступна");
        assert_eq!(l.press(&button), [""; 0], "уходит — «{name}» не нажимается");
    }
}

#[test]
fn reply_look() {
    run_sections(&[
        ("всё на месте и нажимается", everything_is_in_place_and_answers),
        ("кнопка читается целиком", the_button_is_readable),
        ("заголовок — одна строка", the_heading_is_one_line),
        ("записи и подсказка", the_records_and_the_hint_are_readable),
        ("записей много", many_records_scroll),
        ("что не так — словами", what_is_wrong_is_said_in_words),
        ("выбранное видно", the_choice_is_seen),
        ("колесо ничего не выбирает", the_wheel_changes_nothing),
        ("другой список ничего не выбирает", a_new_list_of_statuses_chooses_nothing),
        ("пока уходит — заперто", typing_and_mouse_when_it_is_being_sent),
        ("щелчок сразу за новостями", a_click_right_after_the_news_sends_nothing),
        ("длинный ответ", a_long_answer_follows_the_caret),
        ("доска под формой", the_board_is_under_the_form),
        ("«Ответить…» у «Переписки»", the_button_stands_by_the_conversation),
        ("фразы: место и щелчок", the_phrases_stand_between_the_choice_and_the_text),
        ("фразы: двенадцать длинных", twelve_long_names_fit_and_wrap),
        ("фразы: обычные и всё длинное", the_usual_phrases_fit_with_the_longest_of_the_rest),
        ("фразы: пока уходит — заперты", the_phrases_are_locked_while_it_is_being_sent),
    ]);
}
