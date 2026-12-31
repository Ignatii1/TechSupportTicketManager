//! Галочки списка: щелчок, Ctrl, Shift, пробел, «все строки».

use std::collections::HashSet;

/// Галочки списка: порядок — для «Копировать» и «В базу знаний», множество — чтобы строка отвечала «отмечена ли я» сразу, а не
/// обходом всех отмеченных.
#[derive(Default)]
pub(super) struct Selection {
    order: Vec<usize>,
    set: HashSet<usize>,
    /// От какой строки Shift отмечает подряд: последняя, по которой щёлкнули без Shift.
    pub(super) anchor: Option<usize>,
    /// Что добавил последний Shift: следующий от того же якоря это заменяет (диапазон можно и сузить), остальные галочки целы.
    span: Vec<usize>,
}

impl Selection {
    /// Щелчок по строке `index`, в просмотре — `shown`: без клавиш — только показать, галочки целы; Ctrl — добавить или убрать
    /// (первый — вместе с показанной: в Проводнике выбор начинается с неё), Shift — подряд от якоря, Ctrl+Shift — вдобавок к
    /// прежнему диапазону. Ответ — строка для просмотра; галочку сняли — последняя из отмеченных; None — их не осталось.
    pub(super) fn choose(&mut self, index: usize, ctrl: bool, shift: bool, shown: Option<usize>) -> Option<usize> {
        if shift {
            if !ctrl {
                for i in std::mem::take(&mut self.span) {
                    self.remove(i);
                }
            }
            self.add_range(index);
            return Some(index);
        }
        self.start_at(index);
        if !ctrl {
            return Some(index);
        }
        if self.order.is_empty()
            && let Some(shown) = shown.filter(|&i| i != index)
        {
            self.add(shown);
        }
        if self.remove(index) {
            self.order.last().copied()
        } else {
            self.add(index);
            Some(index)
        }
    }

    /// Галочка строки щелчком по ней (или пробелом): своя, просмотра не касается; с Shift — все от якоря до неё.
    pub(super) fn tick(&mut self, index: usize, shift: bool) {
        if shift {
            self.add_range(index);
        } else if !self.remove(index) {
            self.add(index);
        }
        self.start_at(index);
    }

    /// Галочка шапки: все из `n` строк, а отмечены все — ни одной.
    pub(super) fn tick_all(&mut self, n: usize) {
        if self.len() == n {
            *self = Selection::default();
        } else {
            self.add_all(n);
        }
    }

    pub(super) fn add_all(&mut self, n: usize) {
        (0..n).for_each(|i| {
            self.add(i);
        });
        self.span.clear();
    }

    pub(super) fn start_at(&mut self, index: usize) {
        self.anchor = Some(index);
        self.span.clear();
    }

    /// Подряд от якоря (нет его — одна строка) до `index`; запоминает, что добавил.
    pub(super) fn add_range(&mut self, index: usize) {
        let from = self.anchor.unwrap_or(index);
        for i in from.min(index)..=from.max(index) {
            if self.add(i) {
                self.span.push(i);
            }
        }
    }

    pub(super) fn add(&mut self, i: usize) -> bool {
        let new = self.set.insert(i);
        if new {
            self.order.push(i);
        }
        new
    }

    pub(super) fn remove(&mut self, i: usize) -> bool {
        let was = self.set.remove(&i);
        if was {
            self.order.retain(|&x| x != i);
        }
        was
    }

    pub(super) fn contains(&self, i: usize) -> bool {
        self.set.contains(&i)
    }

    pub(super) fn len(&self) -> usize {
        self.order.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Отмеченные в порядке выбора.
    pub(super) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.order.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::Selection;

    fn picked(s: &Selection) -> Vec<usize> {
        s.iter().collect()
    }

    #[test]
    fn a_click_only_shows_and_ctrl_ticks() {
        let mut s = Selection::default();
        assert_eq!((s.choose(2, false, false, None), s.is_empty()), (Some(2), true), "щелчок показывает, галочек не ставит");
        assert_eq!(s.choose(4, true, false, Some(2)), Some(4));
        assert_eq!(picked(&s), [2, 4], "первый Ctrl — вместе с показанной");
        assert_eq!(s.choose(1, false, false, Some(4)), Some(1));
        assert_eq!(picked(&s), [2, 4], "щелчок отмеченных не трогает");
        assert_eq!(s.choose(4, true, false, Some(1)), Some(2), "сняли — в просмотре последняя из оставшихся");
        assert_eq!(s.choose(2, true, false, Some(2)), None, "не осталось ни одной");
        assert!(s.is_empty() && !s.contains(2));
        assert_eq!(s.choose(3, true, false, Some(3)), Some(3));
        assert_eq!((picked(&s), s.len()), (vec![3], 1), "Ctrl по самой показанной — она одна");
    }

    #[test]
    fn shift_ticks_a_range_and_the_next_shift_replaces_it() {
        let mut s = Selection::default();
        assert_eq!(s.choose(5, false, true, None), Some(5), "без якоря — одна строка");
        assert_eq!(picked(&s), [5]);
        s.choose(1, false, false, None);
        assert_eq!(s.choose(3, false, true, Some(1)), Some(3));
        assert_eq!(picked(&s), [5, 1, 2, 3], "отмеченная раньше цела");
        assert_eq!(s.choose(2, false, true, Some(3)), Some(2));
        assert_eq!(picked(&s), [5, 1, 2], "диапазон сузился");
        s.choose(0, false, true, Some(2));
        assert_eq!(picked(&s), [5, 0, 1], "якорь не сдвинулся, диапазон — в обе стороны");
        s.choose(6, false, true, Some(0));
        assert_eq!(picked(&s), [5, 1, 2, 3, 4, 6], "5 была отмечена до диапазона — и не повторена");
        s.choose(1, false, true, Some(6));
        assert_eq!(picked(&s), [5, 1], "и с ним не снята");
    }

    #[test]
    fn ctrl_shift_adds_to_the_former_range() {
        let mut s = Selection::default();
        s.choose(4, false, false, None);
        s.choose(5, false, true, Some(4));
        assert_eq!(s.choose(2, true, true, Some(5)), Some(2));
        assert_eq!(picked(&s), [4, 5, 2, 3], "прежний диапазон цел, новые — по возрастанию, 4 не повторена");
    }

    #[test]
    fn a_tick_is_its_own_row_and_the_header_ticks_all_or_none() {
        let mut s = Selection::default();
        s.tick(3, false);
        s.tick(1, false);
        assert_eq!(picked(&s), [3, 1], "в порядке, в каком отмечали");
        s.tick(3, false);
        assert_eq!(picked(&s), [1], "второй раз — снята");
        s.tick(5, true);
        assert_eq!(picked(&s), [1, 3, 4, 5], "Shift — от последней тронутой (3) до этой");
        s.tick_all(6);
        assert_eq!(picked(&s), [1, 3, 4, 5, 0, 2], "шапка — все, прежний порядок цел");
        s.tick_all(6);
        assert!(s.is_empty(), "отмечены все — ни одной");
    }
}
