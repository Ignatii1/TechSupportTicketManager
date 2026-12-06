//! Список «не возвращать на доску» (`AutoSyncSkipIds`, `AutoSyncAccount`, `SkipOnAutoSync`, `AllowAutoSync`, начало
//! `ApplySettings`). С А1-2 он лежит в `settings.json`, как у TicketBoard.exe; здесь — правила списка и однократный перенос
//! прежнего файла `autosync-rs.json` (его писала версия до А1-2) при запуске.

use crate::autoexport::{account_key, forget_mark};
use crate::settings::Settings;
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

/// Перенос прежнего файла в настройки (однократный, при запуске): его номера этой учётной записи складываются с
/// `AutoSyncSkipIds` и она становится `AutoSyncAccount`. Правило разбора — решения прежнего `start` (по строкам). Возвращает,
/// надо ли забыть «была моей»: файл другой учётной записи, а в настройках её нет — прежний запуск забывал, хотя C# при `null`
/// не забывает.
pub fn move_over(settings: &mut Settings, own: Option<&Saved>) -> bool {
    let me = account_key(settings);
    let Some(own) = own else { return false };
    if own.account != me {
        return settings.auto_sync_account.is_none();
    }
    // списки обоих приложений складываются: ходят по очереди, и удалённое в любом из них не должно вернуться; список
    // с чужой учётной записью не складывается — он забудется ниже
    let exe = settings.auto_sync_skip_ids.as_deref().filter(|_| settings.auto_sync_account.as_ref().is_none_or(|a| *a == me));
    let mut all = [own.skip.as_slice(), exe.unwrap_or_default()].concat();
    all.sort_unstable();
    all.dedup();
    settings.auto_sync_skip_ids = Some(all);
    settings.auto_sync_account = Some(me);
    false
}

/// Правило `ApplySettings`: учётная запись в настройках не эта — «была моей», пропуски и отметка выгрузки забываются, если
/// она была записана; потом записывается эта. Возвращает, надо ли забыть «была моей» у карточек.
pub fn apply_account(settings: &mut Settings) -> bool {
    let me = account_key(settings);
    if settings.auto_sync_account.as_ref() == Some(&me) {
        return false;
    }
    let forget = settings.auto_sync_account.is_some();
    if forget {
        settings.auto_sync_skip_ids = None;
        forget_mark(settings);
    }
    settings.auto_sync_account = Some(me);
    forget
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
/// (`AllowAutoSync`): новый список, если поменялся; по возрастанию, как пишет `SaveSkip` (`skip.Order()`), даже если
/// записанный был не по порядку (правили руками).
pub fn allow(saved: Option<&[i32]>, ids: &[i32]) -> Option<Vec<i32>> {
    let saved = saved?;
    let mut list: Vec<i32> = saved.iter().copied().filter(|n| !ids.contains(n)).collect();
    list.sort_unstable();
    (list.len() != saved.len()).then_some(list)
}
