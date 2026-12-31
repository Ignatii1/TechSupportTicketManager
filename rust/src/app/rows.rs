//! Строки, из которых окно рисует доску и панель.

use super::*;

#[derive(Default)]
pub(super) struct Rows {
    pub cards: [Rc<VecModel<CardData>>; 4],
    pub columns: Rc<VecModel<ColumnData>>,
    pub notes: Rc<VecModel<NoteData>>,
    /// Строки переписки панели и глаз: записи без комментария видны, пока он открыт; живёт запуск (`ShowAllEvents`).
    pub comments: Rc<VecModel<CommentData>>,
    pub show_all_events: bool,
    /// Чьи заметки и переписка сейчас в панели: у другой карточки строки — новые элементы, без чужого выделения.
    pub panel_of: RefCell<String>,
}

/// Модель — по новым строкам, на месте: неизменившаяся строка остаётся своим элементом, даже когда над ней появились или ушли другие.
/// Заменить все разом (`set_vec`) — создать заново и то, что не менялось: на каждом обновлении терялись бы кнопка под мышью, выделенный
/// текст и фокус (а без него окно не слышит клавиш). Заменять по порядку — выделение перешло бы на слова соседней строки.
pub(super) fn put<T: Clone + PartialEq + 'static>(model: &VecModel<T>, new: Vec<T>) {
    for (i, row) in new.iter().enumerate() {
        let Some(old) = model.row_data(i) else {
            model.push(row.clone());
            continue;
        };
        if old == *row {
            continue;
        }
        if new[i..].contains(&old) {
            model.insert(i, row.clone());
        } else if let Some(n) = (i..model.row_count()).find(|&n| model.row_data(n).as_ref() == Some(row)) {
            (i..n).for_each(|_| drop(model.remove(i)));
        } else {
            model.set_row_data(i, row.clone());
        }
    }
    while model.row_count() > new.len() {
        model.remove(model.row_count() - 1);
    }
}

/// Номер на виду: у карточки без номера — «без номера», а Интрасервис выключен — ничего: своей задаче номер ни к чему.
pub(super) fn number_shown(t: &Ticket, settings: &Settings) -> SharedString {
    if t.intraservice_id.is_none() && !settings.use_intraservice { SharedString::new() } else { t.number().into() }
}

/// `by_turn` — доска стоит по ходу: дни в углу тогда о ходе, а не о колонке, где карточка могла простоять и месяц.
pub(super) fn card_data(t: &Ticket, today: chrono::NaiveDate, settings: &Settings, silence: &silence::Silence, by_turn: bool) -> CardData {
    let place = silence.place(t, today, settings);
    let (age, age_state) = match place.age(today, settings.rules()) {
        Some((days, state)) if by_turn => (age_label(days), state),
        None if by_turn && t.status != Status::Done => (String::new(), AgeState::Neutral),
        _ => (t.age_label(today), t.age_state(today, settings.rules())),
    };
    let mark = place.mark;
    // имя — отдельно от слов перед ним: на карточке обрезается только оно
    let (head, who) = match &mark {
        Some(Turn::Waits { who, .. } | Turn::Wrote { who }) => {
            let text = mark.as_ref().map_or_else(String::new, Turn::text);
            (text.strip_suffix(who.as_str()).unwrap_or_default().trim_end().to_string(), who.clone())
        }
        _ => Default::default(),
    };
    CardData {
        key: t.id.as_str().into(),
        number: number_shown(t, settings),
        has_number: t.intraservice_id.is_some(),
        title: (if t.title.trim().is_empty() { "без названия" } else { t.title.as_str() }).into(),
        context: t.context().into(),
        priority: t.priority.title().into(),
        priority_level: t.priority as i32,
        age: age.into(),
        age_state: match age_state {
            AgeState::Neutral => 0,
            AgeState::Warn => 1,
            AgeState::Overdue => 2,
        },
        // переписки без Интрасервиса не видно — и звать к ней незачем; включат — число на месте
        unread: if settings.use_intraservice { t.unread_comments } else { 0 },
        files: t.files.as_ref().map_or(0, Vec::len) as i32,
        notes: t.notes.len() as i32,
        has_link: !t.url.trim().is_empty(),
        mark: mark.as_ref().map_or_else(String::new, Turn::text).into(),
        mark_short: mark.as_ref().map_or_else(String::new, Turn::short).into(),
        mark_kind: match &mark {
            None => 0,
            Some(Turn::Ours | Turn::Due) => 1,
            Some(Turn::Wrote { .. }) => 4,
            Some(m) if m.silent() => 3,
            Some(_) => 2,
        },
        mark_head: head.into(),
        mark_who: who.into(),
    }
}

/// Полупрозрачная «карточка» под курсором, пока карточку тащат, — цветом акцента темы.
pub(super) fn drag_image((cr, cg, cb): (u8, u8, u8)) -> Image {
    let (w, h, r) = (200u32, 56u32, 8i64);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i as u32 % w) as i64, (i as u32 / w) as i64);
        // скруглённые углы: точка вне круга угла — прозрачная
        let cx = if x < r {
            r
        } else if x >= w as i64 - r {
            w as i64 - r - 1
        } else {
            x
        };
        let cy = if y < r {
            r
        } else if y >= h as i64 - r {
            h as i64 - r - 1
        } else {
            y
        };
        let inside = (x - cx).pow(2) + (y - cy).pow(2) <= r * r;
        let border =
            inside && (x < 2 || y < 2 || x >= w as i64 - 2 || y >= h as i64 - 2 || (x - cx).pow(2) + (y - cy).pow(2) > (r - 2).pow(2));
        *px = match (inside, border) {
            (false, _) => Rgba8Pixel { r: 0, g: 0, b: 0, a: 0 },
            (true, true) => Rgba8Pixel { r: cr, g: cg, b: cb, a: 0xff },
            (true, false) => Rgba8Pixel { r: cr, g: cg, b: cb, a: 0x40 },
        };
    }
    Image::from_rgba8(buf)
}
