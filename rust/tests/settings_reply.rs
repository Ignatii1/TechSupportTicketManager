//! «Настройки», раздел «Запись в Интрасервис» (карточка 1.14-R4a): две галочки C# `AllowIntraserviceWrite` и
//! `AllowStatusWrite`, и поле «Фразы для ответа» (1.18.0). Платформа Slint ставится раз на процесс — проверка одна, разделы под `catch_unwind`, упавшие называются
//! все разом. Окно без экрана; запросов нет (клиента не из чего собрать).

mod common;
#[path = "common/look.rs"]
mod look;

use common::window::install;
use slint::ComponentHandle;
use std::cell::RefCell;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::rc::Rc;
use ticketboard::app::App;

const SECTION: &str = "Запись в Интрасервис";
const REPLY: &str = "Отвечать в заявки из программы";
const OFFER: &str = "Предлагать смену статуса, когда карточку переносят рукой";
const NOTE: &str = "Ответ уходит в Интрасервис только по кнопке в окне «Ответить…»: там видно, кто его увидит и какой станет статус. \
                    Сама программа ничего не пишет.";
/// Галочка, что стоит перед разделом (конец раздела «API Интрасервиса»), и та, что после него.
const BEFORE: &str = "Читать текст на скриншотах";
const AFTER: &str = "Сообщать о новых версиях";

struct Env {
    app: App,
    dir: PathBuf,
    /// Что получило приложение при применении настроек: (отвечать, предлагать статус).
    applied: Rc<RefCell<Vec<(bool, bool)>>>,
}

impl Env {
    /// Окно открыто и так высоко, что видны все разделы; `extra` — поля settings.json сверх обычных.
    fn open(tag: &str, extra: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("tb-rs-settings-reply-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tickets.json"), "[]").unwrap();
        let mut settings: serde_json::Value = serde_json::from_str(&format!("{{{extra}}}")).unwrap();
        settings["IntraserviceBaseUrl"] = "https://hd.invalid".into();
        settings["IntraserviceLogin"] = "me".into();
        settings["WipLimit"] = 5.into();
        settings["StatusOnMove"] = serde_json::json!({"Done": {"Id": 29, "Name": "Выполнена"}});
        fs::write(dir.join("settings.json"), serde_json::to_string(&settings).unwrap()).unwrap();
        let app = App::open(&dir, true).unwrap();
        app.use_client_maker(|_| None);
        let applied = Rc::new(RefCell::new(Vec::new()));
        let sink = applied.clone();
        app.on_settings_applied(move |s| sink.borrow_mut().push((s.allow_reply(), s.allow_status_offer())));
        let env = Env { app, dir, applied };
        env.show();
        env
    }

    fn show(&self) {
        self.app.window.invoke_open_settings();
        self.app.settings.window().set_size(slint::PhysicalSize::new(560, 3000));
        slint::platform::update_timers_and_animations();
    }

    fn w(&self) -> &ticketboard::SettingsWindow {
        &self.app.settings
    }

    fn click(&self, name: &str) {
        look::click(self.w().window(), self.w(), name, look::Role::Checkbox);
    }

    fn ticked(&self, name: &str) -> bool {
        look::one(self.w(), name, look::Role::Checkbox).accessible_checked().unwrap_or(false)
    }

    fn enabled(&self, name: &str) -> bool {
        look::one(self.w(), name, look::Role::Checkbox).accessible_enabled().unwrap_or(true)
    }

    /// (отмечена первая, отмечена вторая, вторую можно нажать).
    fn boxes(&self) -> (bool, bool, bool) {
        (self.ticked(REPLY), self.ticked(OFFER), self.enabled(OFFER))
    }

    /// Что от раздела есть на экране: заголовок, две галочки, пояснение.
    fn shown(&self) -> [usize; 4] {
        [
            look::find(self.w(), SECTION, look::Role::Text).len(),
            look::find(self.w(), REPLY, look::Role::Checkbox).len(),
            look::find(self.w(), OFFER, look::Role::Checkbox).len(),
            look::find(self.w(), NOTE, look::Role::Text).len(),
        ]
    }

    fn file(&self) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join("settings.json")).unwrap()).unwrap()
    }

    /// Два поля в файле.
    fn raw(&self) -> (serde_json::Value, serde_json::Value) {
        let v = self.file();
        (v["AllowIntraserviceWrite"].clone(), v["AllowStatusWrite"].clone())
    }

    fn save(&self) {
        self.w().invoke_save();
        assert!(!self.w().window().is_visible(), "сохранили — окно закрыто: {}", self.w().get_save_error());
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const ON: &str = r#""AllowIntraserviceWrite": true, "AllowStatusWrite": true"#;

fn the_section_is_in_its_place() {
    let e = Env::open("place", "");
    assert_eq!(e.shown(), [1, 1, 1, 1], "раздел «{SECTION}»: заголовок, две галочки и пояснение");
    let title = look::place(e.w(), SECTION, look::Role::Text);
    let reply = look::place(e.w(), REPLY, look::Role::Checkbox);
    let offer = look::place(e.w(), OFFER, look::Role::Checkbox);
    let note = look::place(e.w(), NOTE, look::Role::Text);
    let before = look::place(e.w(), BEFORE, look::Role::Checkbox);
    let after = look::place(e.w(), AFTER, look::Role::Checkbox);
    let order = [before.y, title.y, reply.y, offer.y, note.y, after.y];
    assert!(order.windows(2).all(|p| p[0] < p[1]), "сразу за «API Интрасервиса», до «Новых версий»: {order:?}");
    assert!(reply.right() <= 560.0 && offer.right() <= 560.0 && note.right() <= 560.0, "всё в ширине окна: {reply:?} {offer:?} {note:?}");
}

fn both_are_off_by_default() {
    let e = Env::open("default", "");
    assert_eq!(e.boxes(), (false, false, false), "из коробки обе не отмечены, вторая серая");
    assert_eq!((e.w().get_allow_reply(), e.w().get_allow_status_offer()), (false, false));
}

fn the_saved_values_are_shown() {
    for (tag, reply, offer) in [("tt", true, true), ("tf", true, false), ("ft", false, true)] {
        let e = Env::open(tag, &format!(r#""AllowIntraserviceWrite": {reply}, "AllowStatusWrite": {offer}"#));
        assert_eq!(e.boxes(), (reply, offer, reply), "в файле {reply} и {offer}");
    }
    let e = Env::open("odd-shown", r#""AllowIntraserviceWrite": "true", "AllowStatusWrite": 1"#);
    assert_eq!(e.boxes(), (false, false, false), "не настоящее true — не включено");
}

fn the_second_needs_the_first() {
    let e = Env::open("grey", "");
    e.click(OFFER);
    assert_eq!(e.boxes(), (false, false, false), "серая галочка на щелчок не отвечает");
    e.click(REPLY);
    assert_eq!(e.boxes(), (true, false, true), "первую включили — вторую можно нажать сразу, без «Сохранить»");
    e.click(OFFER);
    assert_eq!(e.boxes(), (true, true, true));
    e.click(REPLY);
    assert_eq!(e.boxes(), (false, true, false), "первую выключили — вторая серая, но отметка на месте");
    e.click(OFFER);
    assert_eq!(e.boxes(), (false, true, false), "и щелчком её не снять");
    e.click(REPLY);
    assert_eq!(e.boxes(), (true, true, true), "вернули первую — вторая как была");
}

fn save_writes_and_applies() {
    let e = Env::open("save", "");
    e.click(REPLY);
    e.click(OFFER);
    assert!(e.applied.borrow().is_empty(), "до «Сохранить» ничего не применено");
    e.save();
    assert_eq!(e.raw(), (true.into(), true.into()), "записано в поля C#");
    assert_eq!(*e.applied.borrow(), [(true, true)], "приложение получило новые настройки сразу");
    assert_eq!(e.file()["StatusOnMove"]["Done"]["Id"], 29, "статусы по колонкам из C# целы");
    e.show();
    assert_eq!(e.boxes(), (true, true, true), "открыли снова");
    e.click(OFFER);
    e.save();
    assert_eq!(e.raw(), (true.into(), false.into()), "выключили вторую — первая прежняя");
    assert_eq!(e.applied.borrow().last(), Some(&(true, false)));
}

fn switching_the_first_off_keeps_the_second_in_the_file() {
    let e = Env::open("keep", ON);
    e.click(REPLY);
    e.save();
    assert_eq!(e.raw(), (false.into(), true.into()), "выключены только ответы");
    assert_eq!(e.applied.borrow().last(), Some(&(false, false)), "а предлагать статус без них нечего");
    e.show();
    assert_eq!(e.boxes(), (false, true, false), "открыли снова: вторая отмечена и серая");
    e.click(REPLY);
    e.save();
    assert_eq!(e.applied.borrow().last(), Some(&(true, true)), "вернули ответы — и предложение статуса");
}

fn cancel_writes_nothing() {
    let e = Env::open("cancel", "");
    let before = fs::read(e.dir.join("settings.json")).unwrap();
    e.click(REPLY);
    e.w().invoke_cancel();
    assert_eq!(fs::read(e.dir.join("settings.json")).unwrap(), before, "«Отмена» ничего не пишет");
    e.show();
    assert_eq!(e.boxes(), (false, false, false), "правка забыта");
}

/// Против заглушки проходит: держит реализацию, что переписывает галочки при каждом «Сохранить».
fn saving_something_else_keeps_odd_values() {
    for (tag, odd) in [("odd-string", r#""true""#), ("odd-number", "1"), ("odd-null", "null")] {
        let e = Env::open(tag, &format!(r#""AllowIntraserviceWrite": {odd}, "AllowStatusWrite": {odd}"#));
        e.w().set_wip_limit("9".into());
        e.w().invoke_edited();
        e.save();
        let was: serde_json::Value = serde_json::from_str(odd).unwrap();
        assert_eq!(e.raw(), (was.clone(), was), "правили только лимит: {odd} остаётся как было");
        assert_eq!(e.file()["WipLimit"], 9);
    }
}

/// «Работать с Интрасервисом» выключено (в форме, ещё до «Сохранить») — раздела нет.
fn the_personal_mode_hides_the_section() {
    let e = Env::open("alone-form", ON);
    assert_eq!(e.shown(), [1, 1, 1, 1], "пока с Интрасервисом — раздел есть");
    e.w().set_use_intraservice(false);
    e.w().invoke_edited();
    slint::platform::update_timers_and_animations();
    assert_eq!(e.shown(), [0, 0, 0, 0], "сняли «Работать с Интрасервисом» — раздела нет");
    e.save();
    assert_eq!(e.raw(), (true.into(), true.into()), "сами выключатели не тронуты");

    e.show();
    assert_eq!(e.shown(), [0, 0, 0, 0], "открыли в своём режиме — раздела нет");
    e.w().set_use_intraservice(true);
    e.w().invoke_edited();
    slint::platform::update_timers_and_animations();
    assert_eq!(e.shown(), [1, 1, 1, 1], "вернули галочку — раздел появился");
    assert_eq!(e.boxes(), (true, true, true), "с прежними отметками");
}

// ---------- «Фразы для ответа» (1.18.0) ----------

const PHRASES: &str = "Фразы для ответа";
const PHRASES_NOTE: &str = "Фраза на строке: «Название: текст». Название — на кнопке в форме, текст встанет в ответ";
const USUAL_BUTTON: &str = "Вернуть обычные";
const TOO_MANY: &str = "Не больше 12 фраз";
const USUAL_LINES: &str = "Напомнить: Подскажите, пожалуйста, есть ли новости по заявке?\n\
Закрываем?: Ещё нужна какая-то помощь или могу закрывать заявку?\n\
Проверьте: Готово, проверьте, пожалуйста.\n\
Смотрю: Сейчас проверю.\n\
Пришлите: Пришлите, пожалуйста, отчёт с ошибкой или скриншот.\n\
Жду: Спасибо! Жду вашего ответа.";
const REPLY_ON: &str = r#""AllowIntraserviceWrite": true"#;
const OWN: &str = r#""AllowIntraserviceWrite": true, "ReplyPhrases": [{"Name": "Жду", "Text": "Спасибо"}, {"Name": "Ок", "Text": "Да"}]"#;

fn own() -> serde_json::Value {
    serde_json::json!([{"Name": "Жду", "Text": "Спасибо"}, {"Name": "Ок", "Text": "Да"}])
}

impl Env {
    /// Поле фраз — по имени; его может не быть.
    fn phrase_fields(&self) -> Vec<i_slint_backend_testing::ElementHandle> {
        slint::platform::update_timers_and_animations();
        look::find(self.w(), PHRASES, look::Role::TextInput)
    }

    #[track_caller]
    fn phrase_field(&self) -> i_slint_backend_testing::ElementHandle {
        let mut found = self.phrase_fields();
        assert_eq!(found.len(), 1, "в разделе одно поле «{PHRASES}»");
        found.remove(0)
    }

    #[track_caller]
    fn field(&self) -> String {
        let value = self.phrase_field().accessible_value().unwrap_or_default().to_string();
        value.replace("\r\n", "\n").trim_end().to_string()
    }

    /// Набрать в поле.
    #[track_caller]
    fn type_phrases(&self, text: &str) {
        self.phrase_field().set_accessible_value(text);
        slint::platform::update_timers_and_animations();
    }

    #[track_caller]
    fn usual_again(&self) {
        look::one(self.w(), USUAL_BUTTON, look::Role::Button).invoke_accessible_default_action();
        slint::platform::update_timers_and_animations();
    }

    fn says(&self, text: &str) -> bool {
        slint::platform::update_timers_and_animations();
        !look::texts_with(self.w(), text).is_empty()
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.dir.join("settings.json")).unwrap()
    }
}

fn the_phrases_are_shown_only_with_answers_on() {
    let e = Env::open("phr-hidden", "");
    let parts = |e: &Env| (e.phrase_fields().len(), e.says(PHRASES_NOTE), look::find(e.w(), USUAL_BUTTON, look::Role::Button).len());
    assert_eq!(parts(&e), (0, false, 0), "отвечать не разрешено — поля фраз нет");
    e.click(REPLY);
    assert_eq!(parts(&e), (1, true, 1), "отметили «{REPLY}» — поле, пояснение и «{USUAL_BUTTON}» сразу, до «Сохранить»");
    assert!(look::find(e.w(), PHRASES, look::Role::Text).len() == 1, "и подпись «{PHRASES}» над полем");
    e.click(REPLY);
    assert_eq!(parts(&e), (0, false, 0), "сняли — нет");
}

fn the_field_shows_the_usual_phrases_and_fits() {
    let e = Env::open("phr-place", REPLY_ON);
    assert_eq!(e.field(), USUAL_LINES, "свои не заданы — в поле обычные");
    let title = look::place(e.w(), SECTION, look::Role::Text);
    let field = look::rect(&e.phrase_field());
    let note = look::place(e.w(), PHRASES_NOTE, look::Role::Text);
    let button = look::place(e.w(), USUAL_BUTTON, look::Role::Button);
    let after = look::place(e.w(), AFTER, look::Role::Checkbox);
    assert!(title.y < field.y && field.bottom() <= note.y && note.y < after.y, "в разделе: {title:?} {field:?} {note:?} {after:?}");
    assert!(field.bottom() <= button.y && button.bottom() <= after.y, "«{USUAL_BUTTON}» под полем: {field:?} {button:?}");
    assert!(field.h >= 80.0 && field.w >= 300.0, "поле в несколько строк: {field:?}");
    assert!([field, note, button].iter().all(|r| r.x >= 0.0 && r.right() <= 560.0), "в ширине окна: {field:?} {note:?} {button:?}");
    assert!(!note.overlaps(&button) && !field.overlaps(&button), "не налезают: {note:?} {button:?} {field:?}");
    assert!(!e.says(TOO_MANY), "ошибки нет");
}

fn the_saved_phrases_are_shown() {
    let e = Env::open("phr-shown", OWN);
    assert_eq!(e.field(), "Жду: Спасибо\nОк: Да");
    let e = Env::open("phr-empty", r#""AllowIntraserviceWrite": true, "ReplyPhrases": []"#);
    assert_eq!(e.field(), "", "убрали все — поле пустое");
}

fn saved_phrases_go_to_the_file() {
    let e = Env::open("phr-save", REPLY_ON);
    let before = e.bytes();
    e.type_phrases("Жду: Спасибо\nОк: Да");
    assert_eq!(e.bytes(), before, "до «Сохранить» ничего не записано");
    e.save();
    assert_eq!(e.file()["ReplyPhrases"], own(), "записано в «ReplyPhrases»");
    assert_eq!(e.applied.borrow().len(), 1, "и применено сразу");
    e.show();
    assert_eq!(e.field(), "Жду: Спасибо\nОк: Да", "открыли снова");
    e.type_phrases("");
    e.save();
    assert_eq!(e.file()["ReplyPhrases"], serde_json::json!([]), "стёрли всё — пустой список записан");
    e.show();
    assert_eq!(e.field(), "");
    e.usual_again();
    assert_eq!(e.field(), USUAL_LINES, "«{USUAL_BUTTON}» заполняет поле");
    assert_eq!(e.file()["ReplyPhrases"], serde_json::json!([]), "а файл не трогает: сохраняет «Сохранить»");
    e.save();
    assert!(e.file().get("ReplyPhrases").is_none(), "обычные в файле не пишутся: {}", e.file());
}

fn cancel_forgets_the_phrases() {
    let e = Env::open("phr-cancel", OWN);
    let before = e.bytes();
    e.usual_again();
    assert_eq!(e.field(), USUAL_LINES);
    assert!(e.w().window().is_visible(), "окно не закрылось");
    e.w().invoke_cancel();
    assert_eq!(e.bytes(), before, "«Отмена» после «{USUAL_BUTTON}» ничего не пишет");
    e.show();
    assert_eq!(e.field(), "Жду: Спасибо\nОк: Да", "правка забыта");
}

fn thirteen_phrases_are_not_saved() {
    let e = Env::open("phr-many", OWN);
    let before = e.bytes();
    let thirteen: String = (1..=13).map(|i| format!("Ф{i}: слова\n")).collect();
    e.type_phrases(&thirteen);
    e.w().invoke_save();
    slint::platform::update_timers_and_animations();
    assert!(e.w().window().is_visible(), "окно не сохранено и не закрыто");
    assert_eq!(e.bytes(), before, "файл прежний");
    assert!(e.applied.borrow().is_empty(), "и ничего не применено");
    assert!(e.says(TOO_MANY), "сказано «{TOO_MANY}»");
    let error = look::place(e.w(), TOO_MANY, look::Role::Text);
    let field = look::rect(&e.phrase_field());
    assert!(error.y >= field.bottom() && error.y <= field.bottom() + 100.0 && error.right() <= 560.0, "под полем: {field:?} {error:?}");
    e.usual_again();
    assert!(!e.says(TOO_MANY), "«{USUAL_BUTTON}» — в поле шесть фраз, и ошибки больше нет");
    e.type_phrases(&thirteen);
    assert!(e.says(TOO_MANY), "ошибка видна сразу, как набрали тринадцатую");
    let twelve: String = (1..=12).map(|i| format!("Ф{i}: слова\n")).collect();
    e.type_phrases(&twelve);
    assert!(!e.says(TOO_MANY), "убрали лишнюю — ошибка ушла");
    e.save();
    assert_eq!(e.file()["ReplyPhrases"].as_array().map(Vec::len), Some(12));
}

/// Ошибочный список, а раздел спрятали: невидимое поле не держит окно и не пишется.
fn a_hidden_field_does_not_hold_the_window() {
    for (tag, personal) in [("phr-off", false), ("phr-alone", true)] {
        let e = Env::open(tag, OWN);
        e.type_phrases(&"Ф: слова\n".repeat(13));
        e.w().invoke_save();
        assert!(e.w().window().is_visible(), "проверка сама: с тринадцатью не сохраняется");
        if personal {
            e.w().set_use_intraservice(false);
            e.w().invoke_edited();
        } else {
            e.click(REPLY);
        }
        e.save();
        assert_eq!(e.file()["ReplyPhrases"], own(), "{tag}: список прежний");
    }
}

fn saving_something_else_keeps_the_phrases() {
    let long = r#""AllowIntraserviceWrite": true, "ReplyPhrases": [{"Name": "Очень длинное название фразы для кнопки", "Text": "Да"}]"#;
    let e = Env::open("phr-other", long);
    let was = e.file()["ReplyPhrases"].clone();
    e.w().set_wip_limit("9".into());
    e.w().invoke_edited();
    e.save();
    assert_eq!(e.file()["WipLimit"], 9, "проверка сама: сохранено");
    assert_eq!(e.file()["ReplyPhrases"], was, "правили только лимит: фразы — как были, и длинное название");
}

#[test]
fn the_write_switches_of_the_settings_window() {
    let (_windows, _jobs) = install();
    let sections: [(&str, fn()); 17] = [
        ("раздел на месте", the_section_is_in_its_place),
        ("из коробки выключено", both_are_off_by_default),
        ("сохранённое показано", the_saved_values_are_shown),
        ("вторая без первой серая", the_second_needs_the_first),
        ("«Сохранить»: записано и применено", save_writes_and_applies),
        ("выключили ответы — вторая в файле цела", switching_the_first_off_keeps_the_second_in_the_file),
        ("«Отмена»", cancel_writes_nothing),
        ("чужие значения при сохранении другого", saving_something_else_keeps_odd_values),
        ("свой режим", the_personal_mode_hides_the_section),
        ("фразы: видны, когда отвечать разрешено", the_phrases_are_shown_only_with_answers_on),
        ("фразы: обычные, на месте", the_field_shows_the_usual_phrases_and_fits),
        ("фразы: свои показаны", the_saved_phrases_are_shown),
        ("фразы: сохранение и «Вернуть обычные»", saved_phrases_go_to_the_file),
        ("фразы: «Отмена»", cancel_forgets_the_phrases),
        ("фразы: больше двенадцати", thirteen_phrases_are_not_saved),
        ("фразы: спрятанное поле", a_hidden_field_does_not_hold_the_window),
        ("фразы: сохраняют другое", saving_something_else_keeps_the_phrases),
    ];
    let mut failed: Vec<String> = Vec::new();
    for (name, run) in sections {
        if let Err(e) = catch_unwind(AssertUnwindSafe(run)) {
            let text = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            failed.push(format!("--- {name}\n{text}"));
        }
    }
    assert!(failed.is_empty(), "не прошли разделы:\n{}", failed.join("\n"));
}
