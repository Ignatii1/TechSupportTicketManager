//! Текст на снимках (1.12.0) — распознаванием Windows: без ключей и без сети, картинка не покидает компьютер.
// заготовка карточки O1 (docs/PLAN.md)

use std::path::Path;
use std::sync::Arc;

/// Почему не прочиталось: снимок негодный (другой раз будет то же) или само чтение не работает (снимок ни при чём — попробуем снова).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Picture(String),
    Reader(String),
}

/// Строки со снимка или почему он не прочитался.
pub type Lines = Result<Vec<String>, Failure>;

/// Чем читать снимки: в программе — распознавание Windows, в проверках — своё.
#[derive(Clone)]
pub struct Reader {
    pub ready: Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
    pub read: Arc<dyn Fn(&Path) -> Lines + Send + Sync>,
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Reader")
    }
}

impl Default for Reader {
    fn default() -> Reader {
        Reader { ready: Arc::new(ready), read: Arc::new(read) }
    }
}

/// Есть ли в Windows русское распознавание; нет — что поставить, словами настроек Windows.
pub fn ready() -> Result<(), String> {
    Err(String::new())
}

/// Строки со снимка, сверху вниз; пусто — текста на нём нет.
pub fn read(_path: &Path) -> Lines {
    Err(Failure::Reader(String::new()))
}

/// То же на другом языке («en-US»); `read` — это `read_in("ru", …)`.
pub fn read_in(_language: &str, _path: &Path) -> Lines {
    Err(Failure::Reader(String::new()))
}

/// Во сколько раз увеличить снимок перед чтением: мелкий шрифт читается заметно лучше. `limit` — наибольшая сторона, что берёт Windows.
pub fn scale(_width: u32, _height: u32, _limit: u32) -> f64 {
    0.0
}
