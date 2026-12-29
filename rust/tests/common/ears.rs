//! Что модели доски сказали окну: какие карточки перерисованы, какие встали, сколько ушло, тронуты ли сами колонки. Подключается
//! `#[path = "common/ears.rs"] mod ears;`. От слушателей в `silent_board.rs` и `turn_board.rs` отличается тем, что карточка названа в
//! ту минуту, когда о ней сказали: на доске по ходу строки переезжают, и номер строки потом — уже о другой.

#![allow(dead_code)]

// ponytail: слушатель модели — скрытый `private_unstable_api` Slint, как в `finder_rows.rs`: пропадёт — файл не соберётся и скажет об этом
use slint::private_unstable_api::re_exports::{ModelChangeListener, ModelChangeListenerContainer};
use slint::{Model, ModelRc};
use std::cell::RefCell;
use std::pin::Pin;
use std::rc::Rc;
use ticketboard::{CardData, MainWindow};

type Said = Rc<RefCell<Vec<String>>>;

#[derive(Default)]
struct Log {
    /// Колонка: её номер и карточки; None — это сам список колонок.
    column: Option<(usize, ModelRc<CardData>)>,
    said: Said,
}

impl Log {
    fn say(&self, row: Option<usize>, what: &str) {
        let line = match &self.column {
            None => "колонки".to_string(),
            Some((i, cards)) => match row {
                Some(row) => format!("{} {what} в {i}", cards.row_data(row).map(|c| c.number).unwrap_or_default()),
                None => format!("{what} из {i}"),
            },
        };
        self.said.borrow_mut().push(line);
    }
}

impl ModelChangeListener for Log {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.say(Some(row), "перерисована");
    }
    fn row_added(self: Pin<&Self>, row: usize, count: usize) {
        (row..row + count).for_each(|row| self.say(Some(row), "встала"));
    }
    fn row_removed(self: Pin<&Self>, _: usize, count: usize) {
        (0..count).for_each(|_| self.say(None, "ушла"));
    }
    fn reset(self: Pin<&Self>) {
        self.say(None, "все заново");
    }
}

pub struct Ears {
    said: Said,
    _logs: Vec<Pin<Box<ModelChangeListenerContainer<Log>>>>,
}

impl Ears {
    pub fn of(window: &MainWindow) -> Ears {
        let said = Said::default();
        let columns = window.get_columns();
        let mut logs = vec![listen(&columns, Log { column: None, said: said.clone() })];
        for (i, column) in columns.iter().enumerate() {
            logs.push(listen(&column.cards, Log { column: Some((i, column.cards.clone())), said: said.clone() }));
        }
        Ears { said, _logs: logs }
    }

    /// Всё, что сказано с прошлого раза: «#901 встала в 1», «ушла из 0», «#902 перерисована в 1», «колонки».
    pub fn take(&self) -> Vec<String> {
        let mut out = self.said.take();
        out.sort();
        out.dedup();
        out
    }

    /// То же, но только о карточках.
    pub fn cards(&self) -> Vec<String> {
        self.take().into_iter().filter(|line| line != "колонки").collect()
    }
}

fn listen<T>(model: &ModelRc<T>, log: Log) -> Pin<Box<ModelChangeListenerContainer<Log>>> {
    let log = Box::pin(ModelChangeListenerContainer::new(log));
    model.model_tracker().attach_peer(Pin::as_ref(&log).model_peer());
    log
}
