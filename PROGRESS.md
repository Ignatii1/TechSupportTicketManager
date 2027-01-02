# PROGRESS.md — state and open work

Read before starting, update before finishing. **Only what is true now**: the last release, the round in progress, what waits for the user, what is open. When a new release comes in, the former one leaves:
its reasons are in `docs/HISTORY.md`, its rules in `docs/map/`. What stood here up to 1.18.0 — `docs/PROGRESS-ARCHIVE.md`. Limit: 20 KB.

## State

- **Product:** the Rust app, `TicketBoard.exe`. Last release **`v1.24.0`** (2027-01-02, 22 852 096 bytes): words and numbers of attached tables; the day before `v1.23.0` (22 768 640): the report of the program about itself. The C# app is frozen at `v0.26.1`.
- **What it does now**, by version: 1.1 the base by itself (`OPEN.md`, `git push`) · 1.2 the search window · 1.3 the board's look · 1.4 `Ctrl+K` · 1.5 «База знаний» · 1.6 «Похожие решённые» · 1.7 the personal mode ·
  1.8 `Ctrl+K` in the base · 1.9 the agent's texts on the card · 1.10 whose turn, in `OPEN.md` · 1.11 silent tickets, a new version · 1.12 words on screenshots · 1.13 whose turn, on the board; notes in the ticket's file ·
  1.14 «Ответить…» — the write to Intraservice · 1.15 files and letters onto a card · 1.16 the marking system is asked · 1.17 the board by turn, «Вернуться…», «Напомнить» · 1.18 phrases · 1.21 queries for the console of 1C · 1.22 «Обновить», «Следующая» among the silent · 1.23 the report about itself (`TICKETBOARD.md`) · 1.24 words and numbers of attached tables.
- **Quality of the code — done**, three stages approved 2026-12-31 (`docs/ROADMAP.md` → «Качество кода», `docs/HISTORY.md`): a crash of a background job is an answer, one clock, the shape of the code held by a check (`tests/architecture.rs`), dependencies checked in CI (1.19.0); decisions apart from the window, short documents (1.20.0).
- **Nothing is in progress.** The plan of 2027-01-01 (`docs/ROADMAP.md` → «Дальше»: diagnostics, Excel) is done. Work from a chat as a ticket is put off: a new write to Intraservice needs the user's yes.
- The user is away from the work PC till about 2027-01-11: checks there are not waited for.

## Waits for the user

**On the work PC.** Newest first; each is a few minutes. The steps in full — `docs/PROGRESS-ARCHIVE.md` by the mark (`grep -n -A8 '1з'`). Send what is wrong, a picture of the window and `errors.log`.

| Mark | Version | What to look at |
|---|---|---|
| **1д** | 1.14.0 | **The first real write, together with the user**, into a test ticket that only colleagues see: «Настройки» → «Запись в Интрасервис» on; an answer «только сотрудники» without a status; an answer with a status; a ticket changed in the browser while the form is open → must not be sent. Until then no answer has ever gone to the live server from the program |
| **1ж** | 1.16.0 | «Маркировка»: «Проверить» in the settings; «Спросить» at an order, the numbers against Postman; an order that doesn't exist. No request has gone to the live system yet; better with a read-only account |
| 1о | 1.24.0 | 10–15 minutes after the start (the tables are read little by little): a ticket with an attached table → are its numbers in «Запросы 1С»; `Ctrl+K` by a number that stands only in a table; «Текст на скриншотах, в письмах и таблицах» at the bottom of the preview |
| 1н | 1.23.0 | «Настройки» → «Диагностика»: the line, «Скопировать отчёт» — paste it into the chat (is there anything that should not be there?). Turn the PC off and on: «Программа закрылась не сама» must not appear. `TICKETBOARD.md` in the base after the first pass |
| 1м | 1.22.0 | Put this one in place by hand; the next one — by «Обновить» on the strip (an antivirus or a policy may object: what does the strip say?). «Молчат» → a card → «Следующая · N» |
| **1л** | 1.21.0 | Unpack `queries/` (sent in the chat 2026-12-31) into the base; a card with a document's number → «Запросы 1С» → «Скопировать» → the console of the test 1C → «Вставить ответ». None of the seven queries has been run yet; the field `Наименование` in «Код — движения» and «Упаковка — движения» is a guess (`queries/_О запросах.md` says how to find out) |
| 1к | 1.19.0, 1.20.0 | Nothing special: work as usual. If a section ever says «сбой программы — подробности в errors.log» — send `errors.log`: that is a bug that used to close the whole program |
| 1и | 1.18.0 | «Ответить…» → a phrase button: greeting, name, words; the list of phrases in the settings. Which phrases are missing or not needed |
| 1з | 1.17.0 | `V`: are the tickets in «Мой ход» the right ones; dragging between «Мой ход» and «Ждём»; «Вернуться…» → tomorrow: the notification and its click; «Напомнить» |
| 1е | 1.15.0 | `Ctrl+V` of a screenshot on an open card, a drop of `.msg` from Explorer, the picture in the ticket's file, text pasted from Outlook keeps its lines |
| 1г | 1.13.0 | «ждём: …» on the cards: the numbers where it is wrong; a note appears in the ticket's file and leaves it |
| 1а, 1б | 1.11, 1.12 | are the marks «молчат N д» right (two or three against the conversation); `Ctrl+K` by a word that stood only on a screenshot |
| 0ц–0я | 1.2–1.10 | the look of the windows on the user's screen scale, `Ctrl+K`, similar tickets (is the first one the right one — the numbers in `src/similar.rs` were picked on invented tickets), `OPEN.md`. The program is in daily use, nothing has been reported against these |

**Decisions.**
- An idea: record finished work from a chat as a ticket (a new write to Intraservice — only with the user's yes).

## Open work

- **Rust: `chrono` is no longer maintained** (RUSTSEC-2026-0543, accepted in `rust/deny.toml`): Slint itself depends on it (checked up to 1.19.1), so it can go only when Slint drops it.
- **Rust: a hot key accepts fewer names than C#** (`hotkey::parse`: Escape, Back, PrintScreen, media and `Oem*` keys, numbers) — «Не понял хоткей» for such a one from C#'s `settings.json`. Only if somebody runs into it.
- **Rust: a backslash in the address of Intraservice**: .NET turns `\` into `/`; the form refuses `https://host\hd`, and lets `https:\\host` through while `has_api` calls it off. One rule for the form and the client, with a parity table.
- **Search for a person by tickets** (from 0.26.0): «Я» as executor doesn't narrow the request for people; the page of people is read again for each role.
- **C#, frozen — known and left:** the retry of a busy file isn't covered by a check; invisible signs outside the BMP stay in attachment names; a malformed `Location` drops the export. Rust has all three right.
- Not covered by any check: drag&drop itself, focus, the tray, rendering on Windows — the user's PC only.

## Known limits (deliberate)

- `errors.log` over 1 MB becomes `errors.old.log` at start, the former one is lost. A corrupt `settings.json` is set aside as `settings.json.corrupt-<ts>`, the app starts with defaults and says so.
- Two identical posts by one author within a second become one in the exported file (a safeguard against a server that ignores `page`).
- The exe is unsigned: SmartScreen and AppLocker can block it. The password is DPAPI-bound to the Windows user and machine.
- The pages of the releases 1.11–1.18 on GitHub carry the text of 1.10.0; the true texts are in `rust/RELEASE.md`, and since 1.19.0 a check holds its first entry to the version in `Cargo.toml`.
- Agents can't delete remote branches here: merged `claude/*` branches stay until the user deletes them.
