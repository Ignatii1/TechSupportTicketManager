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
