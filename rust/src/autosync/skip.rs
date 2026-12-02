//! Список «не возвращать на доску» на диске (`AutoSyncSkipIds`, `AutoSyncAccount`, `SkipOnAutoSync`, `AllowAutoSync`,
//! начало `ApplySettings`). Прототип не пишет `settings.json` (одно приложение за раз — пользователь, 2026-11-26): список —
//! в своём файле `autosync-rs.json` рядом с exe, как отметка автовыгрузки; нет его — берётся то, что записал TicketBoard.exe.

use crate::autoexport::account_key;
use crate::export::files::write_atomic;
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
    let text = std::fs::read_to_string(data_dir.join(FILE)).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    let skip = json.get("skip")?.as_array()?.iter().map(|n| n.as_i64().and_then(|n| i32::try_from(n).ok())).collect::<Option<Vec<_>>>()?;
    Some(Saved { account: json.get("account")?.as_str()?.to_string(), skip })
}

/// Записать атомарно (временный файл и замена).
pub fn write(data_dir: &Path, saved: &Saved) -> io::Result<()> {
    let json = serde_json::json!({"account": saved.account, "skip": saved.skip});
    write_atomic(&data_dir.join(FILE), &serde_json::to_string_pretty(&json).map_err(io::Error::other)?)
}

/// С чего начинает запуск (`ApplySettings`): список пропусков (None — автообновление этой учётной записи ещё не
/// запускалось: первый заход — отсчёт) и надо ли забыть «была моей» на всех карточках (список был у другой учётной записи).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub saved: Option<Vec<i32>>,
    pub forget_assigned: bool,
}

/// Свой файл, а нет его — `AutoSyncSkipIds` и `AutoSyncAccount` из `settings.json` (их записал TicketBoard.exe). Учётная
/// запись записана и не та — пропуски заново и «была моей» забыть; не записана — пропуски, какие есть. Свой файл другой
/// учётной записи, а TicketBoard.exe записал эту — он сменил её и «была моей» забыл сам (`ApplySettings`): снова не забываем.
pub fn start(data_dir: &Path, settings: &Settings) -> Start {
    let me = account_key(settings);
    // нет адреса (settings.json нет — пустые настройки): чей это список, неизвестно — ничего не читаем и не забываем
    if me.split('|').next().is_none_or(str::is_empty) {
        return Start { saved: None, forget_assigned: false };
    }
    let own = read(data_dir);
    // списки обоих приложений складываются: ходят по очереди, и удалённое в любом из них не должно вернуться
    let own_list = own.as_ref().filter(|o| o.account == me).map(|o| o.skip.as_slice());
    let exe_list = settings.auto_sync_skip_ids.as_deref().filter(|_| settings.auto_sync_account.as_ref().is_none_or(|a| *a == me));
    let saved = match (own_list, exe_list) {
        (None, None) => None,
        (None, Some(exe)) => Some(exe.to_vec()), // только запись TicketBoard.exe — как есть
        (a, b) => {
            let mut all = [a.unwrap_or_default(), b.unwrap_or_default()].concat();
            all.sort_unstable();
            all.dedup();
            Some(all)
        }
    };
    let forget_assigned = match &own {
        Some(o) => o.account != me && settings.auto_sync_account.as_ref() != Some(&me),
        None => settings.auto_sync_account.as_ref().is_some_and(|a| *a != me),
    };
    Start { saved, forget_assigned }
}

/// Карточку удалили с доски — не возвращать её (`SkipOnAutoSync`): новый список, если поменялся; автообновление ещё не
/// запускалось (None) — ничего: первый заход учтёт её сам.
pub fn forget(saved: Option<&[i32]>, id: i32) -> Option<Vec<i32>> {
    let mut list = saved?.to_vec();
    if list.contains(&id) {
        return None;
    }
    list.push(id);
    list.sort_unstable();
    Some(list)
}

/// Вернули на доску руками (импорт, быстрое добавление, номер в карточке) — автообновление снова их ведёт
/// (`AllowAutoSync`): новый список, если поменялся.
pub fn allow(saved: Option<&[i32]>, ids: &[i32]) -> Option<Vec<i32>> {
    let saved = saved?;
    let list: Vec<i32> = saved.iter().copied().filter(|n| !ids.contains(n)).collect();
    (list.len() != saved.len()).then_some(list)
}
