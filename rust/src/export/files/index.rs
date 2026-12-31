//! Оглавления базы: по месяцу и корневое (`WriteIndexes`).

use super::*;

/// Знак, не требующий кодирования в адресе: A-Z a-z 0-9 - . _ ~ (`Uri.EscapeDataString`).
pub(super) fn escape_data(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
        out
    })
}

/// Файлы заявок месяца со свойствами — в порядке оглавления: по созданию, свежие сверху, при равном — по имени. Без свойств и
/// без номера в них — пропускается (`MonthEntries`).
pub(in crate::export) fn month_entries(folder: &Path) -> io::Result<Vec<(String, Props)>> {
    let mut entries: Vec<(String, Props)> = fs::read_dir(folder)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_ticket_name(n))
        .filter_map(|n| read_props(&folder.join(&n)).filter(|p| prop(p, "id").is_some()).map(|p| (n, p)))
        .collect();
    entries.sort_by(|a, b| {
        let created = |e: &(String, Props)| prop(&e.1, "created").unwrap_or("").to_string();
        let stem = |e: &(String, Props)| e.0.strip_suffix(".md").unwrap_or(&e.0).to_string();
        created(b).cmp(&created(a)).then_with(|| stem(a).cmp(&stem(b)))
    });
    Ok(entries)
}

/// Оглавление месяца: заявки по созданию, свежие сверху. Месяц опустел — оглавление и папка убираются (`WriteMonthIndex`).
pub(super) fn write_month_index(tickets_dir: &Path, shard: &str) -> io::Result<()> {
    let folder = tickets_dir.join(shard);
    if !folder.is_dir() {
        return Ok(());
    }
    let entries = month_entries(&folder)?;
    let index = folder.join(INDEX_FILE);
    if entries.is_empty() {
        // оглавление пустого месяца занято — удалится в другой заход
        let _ = fs::remove_file(&index);
        let _ = fs::remove_dir(&folder); // не пуста — останется
        return Ok(());
    }
    let mut sb = format!("# Заявки: {shard}\n\nЗаявок: {} · обновлено {}\n\n", entries.len(), crate::clock::now().format("%d.%m.%Y %H:%M"));
    for (file, props) in &entries {
        let name = file.strip_suffix(".md").unwrap_or(file);
        let created = prop(props, "created")
            .and_then(crate::intraservice::parse::date)
            .map_or_else(String::new, |c| format!(" · {}", c.format("%d.%m.%Y")));
        let status = prop(props, "status").filter(|s| !s.is_empty()).map_or_else(String::new, |s| format!(" · {}", md(s)));
        // имя прежнего файла с обратными кавычками или «%%» — текстом: код внутри [[…]] и комментарий Obsidian
        let entry = if name.contains('`') || name.contains("%%") { md(&name.replace('`', " ")) } else { format!("[[{name}]]") };
        sb.push_str(&format!("- {entry}{created}{status}\n"));
    }
    write_atomic(&index, &sb)
}

/// Папка месяца: сколько в ней файлов заявок и когда в ней что-то менялось последний раз (`MonthOnDisk`).
#[derive(Clone, Debug, PartialEq)]
pub struct MonthOnDisk {
    pub name: String,
    pub count: usize,
    pub newest: SystemTime,
}

/// Месяцы в tickets в порядке оглавления — свежие сверху, «без даты» в конце — одним обходом: сколько в каждом файлов заявок
/// и дата последней перемены (папки или файла заявки: добавили, удалили, переименовали) (`MonthsOnDisk`).
pub fn months_on_disk(tickets_dir: &Path) -> io::Result<Vec<MonthOnDisk>> {
    let mut names: Vec<String> = fs::read_dir(tickets_dir)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| is_shard(n))
        .collect();
    names.sort_by(|a, b| (a == NO_DATE_FOLDER).cmp(&(b == NO_DATE_FOLDER)).then_with(|| b.cmp(a)));
    names
        .into_iter()
        .map(|n| {
            let folder = tickets_dir.join(&n);
            let mut newest = fs::metadata(&folder)?.modified()?;
            let mut count = 0;
            for e in fs::read_dir(&folder)?.flatten() {
                if e.file_type().is_ok_and(|t| t.is_file()) && is_ticket_name(&e.file_name().to_string_lossy()) {
                    count += 1;
                    // файл пропал между обходом и датой (антивирус) — считается, без даты, как у C# (`FileInfo` не бросает):
                    // иначе одна пропажа отменила бы общее оглавление и таблицу
                    if let Ok(changed) = e.metadata().and_then(|m| m.modified()) {
                        newest = newest.max(changed);
                    }
                }
            }
            Ok(MonthOnDisk { name: n, count, newest })
        })
        .collect()
}

/// Общее оглавление: как читать файлы (для агента, что разбирает выгрузку) и месяцы со ссылками на их оглавления.
pub(super) fn write_root_index(dir: &Path, on_disk: &[MonthOnDisk]) -> io::Result<()> {
    let months: Vec<&MonthOnDisk> = on_disk.iter().filter(|m| m.count > 0).collect();
    let mut sb = String::from("# Заявки из Интрасервиса\n\n");
    sb.push_str(&format!(
        "Выгрузка TicketBoard для базы знаний — обновлено {}, заявок: {}.\n\n",
        crate::clock::now().format("%d.%m.%Y %H:%M"),
        months.iter().map(|m| m.count).sum::<usize>()
    ));
    sb.push_str(&format!(
        "Заявки лежат в папке `{TICKETS_FOLDER}`, по подпапкам — месяцам создания (`{TICKETS_FOLDER}/2026-08`): в каждой оглавление `{INDEX_FILE}` и по файлу на заявку. "
    ));
    sb.push_str("В начале файла свойства: номер, статус, даты (создана, изменена, решена, закрыта), сервис, тип, категории, оборудование, инициатор и его организация, ");
    sb.push_str("исполнители и их группа, участники, ваша роль, часы до первой реакции и до решения, сколько раз переоткрывали, сколько комментариев, ");
    sb.push_str("закрывающий комментарий, ссылка — что значит каждое, сказано в `SCHEMA.md`. ");
    sb.push_str(&format!(
        "Дальше описание заявки, её вложения (скриншоты и документы — в папке `{FILES_FOLDER}`, крупные — в `{LFS_FOLDER}`, ссылками из раздела «Вложения») "
    ));
    sb.push_str("и переписка по времени — от первой записи к последней; «(внутренний)» — комментарий, которого заявитель не видел, ");
    sb.push_str("«статус «…»» — на этой записи статус поменялся. Решение обычно в последних записях закрытой заявки. ");
    sb.push_str("Текст заявок — только текст: html, команды плагинов Obsidian и «%%» в нём записаны сущностями html — `&lt;` — это «<», `&#36;` — «$», `&#37;` — «%». ");
    sb.push_str("Телефоны и почта из карточек людей в выгрузку не попадают (в тексте заявок и комментариев — как написано); пароль после «пароль:» или «password=» заменён на «[скрыт]». ");
    sb.push_str("Файл переписывается при следующей выгрузке, если заявка менялась. ");
    sb.push_str("Все заявки строкой на заявку — таблица `tickets.csv`, её колонки — в `SCHEMA.md`.\n\n");
    sb.push_str("## По месяцам\n\n");
    for MonthOnDisk { name, count, .. } in months {
        sb.push_str(&format!("- [{name}]({TICKETS_FOLDER}/{}/{INDEX_FILE}) — заявок: {count}\n", escape_data(name)));
    }
    write_atomic(&dir.join(INDEX_FILE), &sb)
}

/// Оглавления: в каждой тронутой за выгрузку папке месяца — свой `_index.md` (и в тех, где его нет вовсе), в корне — общий;
/// потом таблица и описания базы. Месяц переписывается целиком, остальные не трогаются. Возвращает первую ошибку записи
/// («» — всё записано): не вышло с одним месяцем — остальные пишутся (`WriteIndexes`). `stop` — выгрузку остановили или
/// прервал выключатель (C# `Abort`): таблица тогда не собирается.
pub fn write_indexes(dir: &Path, shards: &[String], stop: &dyn Fn() -> bool, progress: &(dyn Fn(String) + Sync)) -> String {
    write_indexes_with(dir, shards, stop, progress, months_on_disk)
}

/// `write_indexes` с подменой обхода месяцев: папку, которую нельзя прочитать, на Linux от root не устроить.
pub(super) fn write_indexes_with(
    dir: &Path,
    shards: &[String],
    stop: &dyn Fn() -> bool,
    progress: &(dyn Fn(String) + Sync),
    list_months: impl FnOnce(&Path) -> io::Result<Vec<MonthOnDisk>>,
) -> String {
    let tickets_dir = dir.join(TICKETS_FOLDER);
    if !tickets_dir.is_dir() {
        return String::new();
    }
    let mut error = String::new();
    let mut first = |message: String| {
        if error.is_empty() {
            error = message;
        }
    };
    let mut need: Vec<String> = Vec::new();
    for s in shards {
        if !need.iter().any(|n| fold(n) == fold(s)) {
            need.push(s.clone());
        }
    }
    let mut months = Vec::new();
    match fs::read_dir(&tickets_dir) {
        Ok(entries) => {
            for e in entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
                let name = e.file_name().to_string_lossy().into_owned();
                if is_shard(&name) {
                    if !e.path().join(INDEX_FILE).exists() && !need.iter().any(|n| fold(n) == fold(&name)) {
                        need.push(name.clone());
                    }
                    months.push(name);
                }
            }
        }
        Err(e) => first(format!("Оглавление tickets не записано: {e}")),
    }
    // ничего не тронуто и всё оглавлено — оглавления не переписываем (прервавшаяся сразу выгрузка не должна плодить файлы)
    let indexes = !need.is_empty() || (!months.is_empty() && !dir.join(INDEX_FILE).exists());
    if indexes {
        for shard in &need {
            if let Err(e) = write_month_index(&tickets_dir, shard) {
                first(format!("Оглавление {shard}/{INDEX_FILE} не записано: {e}"));
            }
        }
    }
    // после оглавлений месяцев (опустевший месяц они убирают): один обход папок — и на общее оглавление, и на таблицу
    // не обошлись — ни общего оглавления, ни таблицы по пустому списку: они остаются прежними, догонит следующая выгрузка
    // (C# пишет их по пустому — прототип нет, как и в 4.2)
    let on_disk = match list_months(&tickets_dir) {
        Ok(on_disk) => on_disk,
        Err(e) => {
            first(format!("Оглавление tickets не записано: {e}"));
            return error;
        }
    };
    if indexes && let Err(e) = write_root_index(dir, &on_disk) {
        first(format!("Оглавление {INDEX_FILE} не записано: {e}"));
    }
    // таблица — и когда ничего не тронуто: её прошлая запись могла не удаться (файл был открыт в Excel); не отстала — не
    // пишется. Остановили — не собирается: прежняя цела, догонит следующая выгрузка
    if !on_disk.is_empty() || dir.join(table::TABLE_FILE).is_file() {
        match table::write(dir, &need, &on_disk, stop, progress) {
            Ok(note) => first(note), // пустое примечание ничего не меняет
            Err(e) => first(format!("Таблица {} не записана: {e}", table::TABLE_FILE)),
        }
    }
    if !on_disk.is_empty() {
        match table::write_guides(dir) {
            Ok(note) => first(note), // пустое примечание ничего не меняет
            Err(e) => first(format!("{} или {} не записан: {e}", table::SCHEMA_FILE, table::AGENT_FILE)),
        }
    }
    error
}
