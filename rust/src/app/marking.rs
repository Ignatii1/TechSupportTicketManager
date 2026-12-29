//! Раздел «Маркировка» в панели (1.16.0): строка на каждый номер заявки, «Спросить», ход и сводка. Заготовка 1.16-M2: раздела ещё нет.

use super::*;
use crate::marking::Client;

impl App {
    /// Как собрать клиента системы маркировки из настроек (проверки — вместо DPAPI: на Linux пароль не расшифровать); Err — почему не собрался.
    pub fn use_marking(&self, _make: impl Fn(&Settings) -> Result<Client, String> + 'static) {}
}
