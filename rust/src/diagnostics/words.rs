//! Слова ошибки для отчёта. Отчёт уходит в базу, в GitHub и в буфер обмена, а ошибки приводят чужое: путь с названием заявки, имя вложения, ответ
//! сервера, учётные записи. Прятать лишнее по признакам — дыр всегда больше, чем правил, поэтому наоборот: в отчёт идёт только то, что программа
//! знает сама (`PHRASES`), и коды; остальное — «…». Целиком ошибка лежит в `errors.log`.
//!
//! Новая запись в журнал → её начало сюда: без него проверка (`tests/diagnostics.rs`) красная.

/// Столько слов ошибки смотрим: дальше — тело ответа.
const LOOKED: usize = 2_000;
/// Когда знакомого нет ничего.
pub const UNKNOWN: &str = "слова этой ошибки — только в errors.log";

/// Фразы программы, git, Windows и Rust — без подстановок.
const PHRASES: &[&str] = &[
    // начала записей журнала
    "Автовыгрузка",
    "Автообновление",
    "В базу знаний",
    "Не обновиться",
    "Не спросить о новой версии",
    "Не удалось сохранить",
    "Ответ в заявку",
    "Открытые заявки",
    "Отправка базы в GitHub",
    "Последняя ошибка",
    "Программа упала",
    "Сбой в фоне",
    "Файл к заявке",
    "Файл остался в базе знаний, хотя заметки с ним уже нет",
    "программу закрыли раньше, чем он лёг в базу знаний",
    "пропущена — не далась",
    "заходов подряд",
    "уведомление не показалось — значок в трее не найден; новости — в заголовке доски",
    "не прочитана",
    // Интрасервис
    "адрес Интрасервиса в настройках не годится",
    "API не настроен",
    "заявка не найдена",
    "Интрасервис выключен",
    "не ответил",
    "не разобран ответ сервера",
    "неверный логин или пароль",
    "непонятный ответ сервера",
    "нет доступа",
    "ответ не похож на API Интрасервиса",
    "ответ сервера больше",
    "ошибка сервера",
    "переадресация",
    "по этому адресу нет API",
    "похоже на страницу входа, а не на API",
    "сервер не вернул ни одного статуса заявок",
    "сервер не ответил",
    "сервер недоступен",
    "соединение оборвалось",
    "справочник статусов не прочитан",
    "страница вместо",
    "не отправлено",
    "не известно",
    "ни один статус не считается закрытым",
    // база и файлы
    "База знаний не прочиталась",
    "Выгрузка не начата",
    "Выгрузка прервана",
    "больше 50 МБ — не читается",
    "диск полон",
    "не выгружена",
    "не записан",
    "не прочитан",
    "нет места",
    "файл не записан",
    "папки базы знаний нет",
    "распознавание Windows не справилось",
    "слова не поместились",
    "таблица базы не прочиталась",
    "файл в базу не лёг",
    "settings.json",
    "tickets.json",
    "tickets.csv",
    "diagnostics.json",
    "base-index.tsv",
    "OPEN.md",
    "SCHEMA.md",
    "CLAUDE.md",
    "_index.md",
    ".gitignore",
    ".gitattributes",
    "index.lock",
    "TicketBoard.exe",
    "backups",
    "Отказано в доступе",
    "Не найден сетевой путь",
    "Процесс не может получить доступ к файлу",
    "Недостаточно места на диске",
    "Системе не удается найти указанный путь",
    "Не удается найти указанный файл",
    // клавиша, пароль, обновление
    "Хоткей",
    "занят другой программой",
    "Не понял хоткей",
    "глобальная клавиша не работает",
    "пароль в settings.json — не base64",
    "GitHub не отдаёт файл",
    "GitHub отказал",
    "ответ GitHub не разобран",
    "связь с GitHub оборвалась",
    "контрольная сумма",
    "сбой программы",
    // git
    "git add",
    "git commit",
    "git fetch",
    "git push",
    "git rebase",
    "git rev-list",
    "git status",
    "git не ответил",
    "git завершился с ошибкой",
    "у ветки нет ветки на сервере (upstream)",
    "Authentication failed",
    "CONFLICT",
    "Connection timed out",
    "Connection was reset",
    "Could not resolve host",
    "Could not resolve proxy",
    "Failed to connect",
    "File exists",
    "No space left on device",
    "Permission denied",
    "Permission to",
    "Repository not found",
    "SSL certificate problem",
    "The requested URL returned error",
    "Timed out",
    "could not read Username",
    "denied to",
    "dubious ownership",
    "exceeds GitHub's file size limit",
    "failed to push some refs",
    "fetch first",
    "non-fast-forward",
    "not a git repository",
    "rejected",
    "remote rejected",
    "schannel",
    "terminal prompts disabled",
    "unable to access",
    "unable to create",
    // паника
    "already borrowed",
    "already mutably borrowed",
    "assertion failed",
    "attempt to add with overflow",
    "attempt to divide by zero",
    "attempt to multiply with overflow",
    "attempt to subtract with overflow",
    "entered unreachable code",
    "index out of bounds",
    "is not a char boundary",
    "out of range for slice",
    "range end index",
    "range start index",
];

/// Что из слов ошибки можно показать: знакомые фразы и коды по порядку, между ними — «…» на месте чужого.
pub fn public(text: &str) -> String {
    let end = text.char_indices().nth(LOOKED).map_or(text.len(), |(at, _)| at);
    let text = &text[..end];
    let (mut said, mut foreign, mut signs, mut at) = (String::new(), false, String::new(), 0);
    while let Some(first) = text[at..].chars().next() {
        let edge = text[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        if let Some(length) = known(&text[at..]).filter(|_| edge) {
            if !said.is_empty() || foreign {
                said.push_str(if foreign { " … " } else { &signs });
            }
            said.push_str(&text[at..at + length]);
            (foreign, at) = (false, at + length);
            signs.clear();
            continue;
        }
        foreign |= first.is_alphanumeric();
        if matches!(first, ' ' | ':' | ',' | '.' | '(' | ')' | '—' | '#') {
            signs.push(first);
        } else if first.is_whitespace() {
            signs.push(' ');
        }
        at += first.len_utf8();
    }
    match (said.is_empty(), foreign) {
        (true, true) => UNKNOWN.into(),
        (true, false) => String::new(),
        (false, true) => said.trim_start().to_string() + " …",
        (false, false) => {
            said.trim_start().to_string()
                + if signs.starts_with(')') && said.matches('(').count() > said.matches(')').count() { ")" } else { "" }
        }
    }
}

/// Сколько байт с начала — знакомая фраза или код; длиннее — главнее.
fn known(text: &str) -> Option<usize> {
    let whole = |length: &usize| text[*length..].chars().next().is_none_or(|c| !c.is_alphanumeric());
    let phrase = PHRASES.iter().filter(|phrase| text.starts_with(**phrase)).map(|phrase| phrase.len()).filter(whole).max();
    phrase.max(code(text).filter(whole)).max(place(text))
}

/// «HTTP 500», «os error 5», «за 20 с», «#702180».
fn code(text: &str) -> Option<usize> {
    let number = |from: usize| {
        let digits = text[from..].bytes().take_while(u8::is_ascii_digit).count();
        (1..=9).contains(&digits).then_some(from + digits)
    };
    let start = ["HTTP ", "os error ", "#"].iter().find(|start| text.starts_with(**start));
    start.and_then(|start| number(start.len())).or_else(|| {
        let end = text.strip_prefix("за ").and_then(|_| number("за ".len()))?;
        text[end..].starts_with(" с").then_some(end + " с".len())
    })
}

/// Место в коде программы: «src/app/finder.rs:459».
fn place(text: &str) -> Option<usize> {
    let inside = text.strip_prefix("src/").or_else(|| text.strip_prefix("src\\"))?;
    let name = inside.bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'/' | b'\\')).count();
    let line = inside[name..].strip_prefix(".rs:")?;
    Some(4 + name + 4 + line.bytes().take_while(u8::is_ascii_digit).count())
}
