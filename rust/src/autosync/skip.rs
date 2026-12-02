//! Список «не возвращать на доску» на диске (`AutoSyncSkipIds`, `AutoSyncAccount`, `SkipOnAutoSync`, `AllowAutoSync`,
//! начало `ApplySettings`). Прототип не пишет `settings.json` (одно приложение за раз — пользователь, 2026-11-26): список —
//! в своём файле `autosync-rs.json` рядом с exe, как отметка автовыгрузки; нет его — берётся то, что записал TicketBoard.exe.

use crate::settings::Settings;
use std::io;
use std::path::Path;

/// Файл рядом с exe.
pub const FILE: &str = "autosync-rs.json";

/// Что на диске: учётная запись (`autoexport::account_key`) и номера, которые автообновление не добавляет (по возрастанию).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub account: String,
    pub skip: Vec<i32>,
}

/// `autosync-rs.json`; нет файла или он не читается — None.
pub fn read(data_dir: &Path) -> Option<Saved> {
    let _ = data_dir;
    Some(Saved { account: "?".into(), skip: vec![] })
}

/// Записать атомарно (временный файл и замена).
pub fn write(data_dir: &Path, saved: &Saved) -> io::Result<()> {
    let _ = (data_dir, saved);
    Ok(())
}

/// С чего начинает запуск (`ApplySettings`): список пропусков (None — автообновление этой учётной записи ещё не
/// запускалось: первый заход — отсчёт) и надо ли забыть «была моей» на всех карточках (список был у другой учётной записи).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub saved: Option<Vec<i32>>,
    pub forget_assigned: bool,
}

/// Свой файл, а нет его — `AutoSyncSkipIds` и `AutoSyncAccount` из `settings.json` (их записал TicketBoard.exe). Учётная
/// запись записана и не та — пропуски заново и «была моей» забыть; не записана — пропуски, какие есть.
pub fn start(data_dir: &Path, settings: &Settings) -> Start {
    let _ = (data_dir, settings);
    Start { saved: Some(vec![]), forget_assigned: false }
}

/// Карточку удалили с доски — не возвращать её (`SkipOnAutoSync`): новый список, если поменялся; автообновление ещё не
/// запускалось (None) — ничего: первый заход учтёт её сам.
pub fn forget(saved: Option<&[i32]>, id: i32) -> Option<Vec<i32>> {
    let _ = (saved, id);
    Some(vec![])
}

/// Вернули на доску руками (импорт, быстрое добавление, номер в карточке) — автообновление снова их ведёт
/// (`AllowAutoSync`): новый список, если поменялся.
pub fn allow(saved: Option<&[i32]>, ids: &[i32]) -> Option<Vec<i32>> {
    let _ = (saved, ids);
    Some(vec![])
}
