//! Формы «Ответить…» в состоянии приложения: чья, на какой ступени, что в ней и что из этого показать. Окна здесь нет.

use super::*;

/// Куда ответ: карточка доски, номер заявки и чья это учётная запись — у другой под этим номером другая заявка.
#[derive(Clone)]
pub(in crate::app) struct To {
    pub(super) key: String,
    pub(super) number: i32,
    pub(super) account: String,
}

impl To {
    /// Та же заявка — и с другой карточки: номер на доске может повториться.
    pub(super) fn same(&self, to: &To) -> bool {
        (self.number, &self.account) == (to.number, &to.account)
    }

    /// Всё та же учётная запись, и карточка этой заявки на доске.
    pub(super) fn here(&self, st: &State) -> bool {
        self.ours(st) && st.board.find(&self.key).is_some_and(|t| t.intraservice_id == Some(self.number))
    }

    pub(super) fn ours(&self, st: &State) -> bool {
        account_key(&st.settings) == self.account
    }
}

#[derive(PartialEq)]
pub(super) enum Stage {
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

/// Карточку перенесли рукой — форма предлагает тот же шаг в Интрасервисе.
pub(super) struct Offer {
    pub(super) column: Status,
    /// Колонка, как она названа на доске.
    pub(super) title: String,
    /// Статус, назначенный ей в настройках; None — обычное правило.
    pub(super) named: Option<(i32, String)>,
    /// Что выбрано за человека.
    pub(super) chosen: Option<i32>,
    /// Черновик, каким он был до переноса.
    pub(super) draft: Form,
    /// В форме что-то набрали или выбрали сами.
    pub(super) touched: bool,
}

pub(super) struct Open {
    pub(super) id: u64,
    pub(super) to: To,
    pub(super) stage: Stage,
    pub(super) form: Form,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) status_id: Option<i32>,
    pub(super) directory: Vec<intraservice::Status>,
    /// Куда можно перевести — по правам и справочнику.
    pub(super) choices: Vec<intraservice::Status>,
    /// Переписка, что на экране: с ней и сверяют.
    pub(super) page: LifetimePage,
    /// Записи, что появились, пока писали.
    pub(super) fresh: Vec<Event>,
    pub(super) reads: i32,
    pub(super) hint: String,
    pub(super) note: String,
    pub(super) problem: bool,
    /// None — форму открыли кнопкой, а не переносом.
    pub(super) offer: Option<Offer>,
    /// Фраза, что вписала «Напомнить».
    pub(super) phrase: Option<String>,
}

impl Open {
    /// Перенесли, а форму ещё не трогали.
    pub(super) fn untouched_offer(&self) -> bool {
        self.offer.as_ref().is_some_and(|o| !o.touched)
    }

    /// Заявка прочитана: выбрать статус колонки, а нельзя — сказать почему (`OfferStatusCoreAsync` у C#). false — предлагать нечего: он уже стоит
    /// или на сервере такого нет, а в настройках его и не называли.
    pub(super) fn choose_offered(&mut self) -> bool {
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
    pub(super) fn drop_phrase(&mut self) {
        if self.phrase.as_ref() == Some(&self.form.text) {
            self.form.text.clear();
        }
    }

    /// Что из закрытой формы станет черновиком. После переноса: не трогали — черновик, каким был; трогали — слова и кто их увидит, но не
    /// предложенный статус: его выбрал не человек.
    pub(super) fn into_draft(mut self) -> Form {
        self.drop_phrase();
        match self.offer {
            None => self.form,
            Some(offer) if !offer.touched => offer.draft,
            Some(_) if self.form.words().is_empty() => Form::default(),
            Some(offer) => Form { status: self.form.status.filter(|s| offer.chosen != Some(s.id)), ..self.form },
        }
    }

    pub(super) fn on_its_way(&self) -> bool {
        matches!(self.stage, Stage::Sending | Stage::Lost(_))
    }

    pub(super) fn say(&mut self, note: &str) {
        (self.note, self.problem) = (note.to_string(), false);
    }

    pub(super) fn trouble(&mut self, why: String) {
        (self.note, self.problem) = (why, true);
    }

    /// Показать заявку такой, как она прочитана. Ответ — что стало новым и, если выбранного статуса больше нет, почему он снят.
    pub(super) fn take(&mut self, look: Look) -> (News, Option<String>) {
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
    pub(super) fn drop_gone_status(&mut self) -> Option<String> {
        let chosen = self.form.status.take()?;
        self.form.status = self.choices.iter().find(|s| s.id == chosen.id).cloned();
        self.form.status.is_none().then(|| match self.status_id == Some(chosen.id) {
            true => format!("заявка уже в статусе «{}»", chosen.name),
            false => format!("статус «{}» этой заявке сейчас недоступен", chosen.name),
        })
    }

    /// Все новые записи и до четырёх прежних, свежие первыми; голых смен статуса здесь нет.
    pub(super) fn records(&self) -> Vec<ReplyRecord> {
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
    pub(super) fn statuses(&self) -> Vec<intraservice::Status> {
        if self.directory.is_empty() { self.form.status.iter().cloned().collect() } else { self.choices.clone() }
    }

    pub(super) fn data(&self) -> ReplyData {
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

/// Все формы программы: та, что на экране, и те, чей ответ ещё в пути.
#[derive(Default)]
pub(in crate::app) struct Replies {
    pub(super) forms: Vec<Open>,
    pub(super) shown: Option<u64>,
    /// Набранное в закрытых формах — по номерам заявок этой учётной записи; живёт запуск.
    pub(super) drafts: HashMap<i32, Form>,
    pub(super) last_id: u64,
    pub(super) leave_wait: Option<Duration>,
    /// Программу закрывают: сказать человеку уже негде — остаётся errors.log.
    pub leaving: bool,
    pub(super) records: Rc<VecModel<ReplyRecord>>,
    pub(super) statuses: Rc<VecModel<SharedString>>,
    pub(super) phrases: Rc<VecModel<SharedString>>,
}

impl Replies {
    /// Есть набранный ответ, который ещё не ушёл: черновик или открытая форма со словами.
    pub(in crate::app) fn unsent(&self) -> bool {
        !self.drafts.is_empty() || self.forms.iter().any(|f| !f.form.words().is_empty())
    }

    pub(super) fn find(&mut self, id: u64) -> Option<&mut Open> {
        self.forms.iter_mut().find(|f| f.id == id)
    }

    /// Форма начинает работу — и получает новый номер: ответ прежней работы и сбой, что пришёл после ответа, её уже не найдут.
    pub(super) fn begin(&mut self, id: u64, stage: Stage, said: &str) -> Option<(u64, To)> {
        self.last_id += 1;
        let next = self.last_id;
        self.shown = self.shown.map(|shown| if shown == id { next } else { shown });
        let f = self.find(id)?;
        (f.id, f.stage) = (next, stage);
        f.say(said);
        Some((next, f.to.clone()))
    }

    pub(super) fn on_screen(&self) -> Option<&Open> {
        self.forms.iter().find(|f| self.shown == Some(f.id))
    }

    pub(super) fn on_screen_mut(&mut self) -> Option<&mut Open> {
        self.shown.and_then(|id| self.find(id))
    }

    pub(super) fn remove(&mut self, id: u64) -> Option<Open> {
        if self.shown == Some(id) {
            self.shown = None;
        }
        let at = self.forms.iter().position(|f| f.id == id)?;
        Some(self.forms.remove(at))
    }

    /// Набранное — в черновик; один вид («только сотрудники») без слов и статуса — не черновик.
    pub(super) fn keep(&mut self, number: i32, form: Form) {
        if !form.words().is_empty() || form.status.is_some() {
            self.drafts.insert(number, form);
        }
    }

    /// Форма ушла с экрана. Ответ в пути идёт дальше; сверка бросается — тогда в ответе та, что сверялась.
    pub(super) fn hide(&mut self) -> Option<To> {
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
