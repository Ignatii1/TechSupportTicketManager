# PROGRESS.md — state and open work

Read before starting, update before finishing. **Only what is true now**: the last release, the round in progress, what waits for the user, what is open. When a new release comes in, the former one leaves:
its reasons are in `docs/HISTORY.md`, its rules in `docs/map/`. What stood here up to 1.18.0 — `docs/PROGRESS-ARCHIVE.md`. Limit: 20 KB.

## State

- **Product:** the Rust app, `TicketBoard.exe`. Last release **`v1.19.0`** (2026-12-31, 32 736 768 bytes — unwinding costs 11.5 MB on MSVC; 1.20.0 gives most of it back): a crash of a background job is an answer of its section, not the end of the program. The C# app is frozen at `v0.26.1`.
- **What it does now**, by version: 1.1 the base by itself (`OPEN.md`, `git push`) · 1.2 the search window · 1.3 the board's look · 1.4 `Ctrl+K` · 1.5 «База знаний» · 1.6 «Похожие решённые» · 1.7 the personal mode ·
  1.8 `Ctrl+K` in the base · 1.9 the agent's texts on the card · 1.10 whose turn, in `OPEN.md` · 1.11 silent tickets, a new version · 1.12 words on screenshots · 1.13 whose turn, on the board; notes in the ticket's file ·
  1.14 «Ответить…» — the write to Intraservice · 1.15 files and letters onto a card · 1.16 the marking system is asked · 1.17 the board by turn, «Вернуться…», «Напомнить» · 1.18 phrases.
- **In progress: quality of the code**, three stages, approved by the user 2026-12-31 (`docs/ROADMAP.md` → «Качество кода»). No new features; a release after each stage.
  1. `1.19.0` — a crash of a background job is an answer, not the end of the program; one clock; the shape of the code held by a check; stricter compiler rules; safe and faster CI. **Released.**
  2. Decisions apart from the window: `State`, the long functions, `ui/board.slint` — one window at a time, nothing changes on the screen. **Checked, going out** (`v1.20.0`): no file over 1 000 lines, no function over 100, `State` 67 → 36 fields.
  3. Random broken data for the parsers (done early: `rust/tests/broken_input.rs`), shorter working documents (this file — done; the Rust map by areas — done; `docs/map/rust.md` says where things are).

## Waits for the user

**On the work PC.** Newest first; each is a few minutes. The steps in full — `docs/PROGRESS-ARCHIVE.md` by the mark (`grep -n -A8 '1з'`). Send what is wrong, a picture of the window and `errors.log`.

| Mark | Version | What to look at |
|---|---|---|
| **1д** | 1.14.0 | **The first real write, together with the user**, into a test ticket that only colleagues see: «Настройки» → «Запись в Интрасервис» on; an answer «только сотрудники» without a status; an answer with a status; a ticket changed in the browser while the form is open → must not be sent. Until then no answer has ever gone to the live server from the program |
| **1ж** | 1.16.0 | «Маркировка»: «Проверить» in the settings; «Спросить» at an order, the numbers against Postman; an order that doesn't exist. No request has gone to the live system yet; better with a read-only account |
| 1к | 1.19.0 | Nothing special: work as usual. If a section ever says «сбой программы — подробности в errors.log» — send `errors.log`: that is a bug that used to close the whole program |
| 1и | 1.18.0 | «Ответить…» → a phrase button: greeting, name, words; the list of phrases in the settings. Which phrases are missing or not needed |
| 1з | 1.17.0 | `V`: are the tickets in «Мой ход» the right ones; dragging between «Мой ход» and «Ждём»; «Вернуться…» → tomorrow: the notification and its click; «Напомнить» |
| 1е | 1.15.0 | `Ctrl+V` of a screenshot on an open card, a drop of `.msg` from Explorer, the picture in the ticket's file, text pasted from Outlook keeps its lines |
| 1г | 1.13.0 | «ждём: …» on the cards: the numbers where it is wrong; a note appears in the ticket's file and leaves it |
| 1а, 1б | 1.11, 1.12 | are the marks «молчат N д» right (two or three against the conversation); `Ctrl+K` by a word that stood only on a screenshot |
| 0ц–0я | 1.2–1.10 | the look of the windows on the user's screen scale, `Ctrl+K`, similar tickets (is the first one the right one — the numbers in `src/similar.rs` were picked on invented tickets), `OPEN.md`. The program is in daily use, nothing has been reported against these |

**Decisions.**
- The second question to the marking system — the state of codes: needs the request's body and an answer with invented codes.
- An idea: record finished work from a chat as a ticket (a new write to Intraservice — only with the user's yes).

## Open work

- **Rust: `chrono` is no longer maintained** (RUSTSEC-2026-0543, accepted in `rust/deny.toml` with a reason): replace with `jiff` or `time` — a round of its own, all dates go through it.
- **Rust: a hot key accepts fewer names than C#** (`hotkey::parse`: Escape, Back, PrintScreen, media and `Oem*` keys, numbers) — «Не понял хоткей» for such a one from C#'s `settings.json`. Only if somebody runs into it.
- **Rust: a backslash in the address of Intraservice**: .NET turns `\` into `/`; the form refuses `https://host\hd`, and lets `https:\\host` through while `has_api` calls it off. One rule for the form and the client, with a parity table.
- **Rust: checks that wait for «the window's queue has grown»** — `finder_copy.rs`, `finder_export.rs` (may pass before the answer: a blind spot), `autosync_app.rs`, `settings_window.rs` (may fail on a slow machine). Wait for the sign of the answer itself.
- **Search for a person by tickets** (from 0.26.0): «Я» as executor doesn't narrow the request for people; the page of people is read again for each role.
- **C#, frozen — known and left:** the retry of a busy file isn't covered by a check; invisible signs outside the BMP stay in attachment names; a malformed `Location` drops the export. Rust has all three right.
- Not covered by any check: drag&drop itself, focus, the tray, rendering on Windows — the user's PC only.

## Known limits (deliberate)

- `errors.log` is never rotated (one sample per failing method per run keeps it small). A corrupt `settings.json` is set aside as `settings.json.corrupt-<ts>`, the app starts with defaults and says so.
- Two identical posts by one author within a second become one in the exported file (a safeguard against a server that ignores `page`).
- The exe is unsigned: SmartScreen and AppLocker can block it. The password is DPAPI-bound to the Windows user and machine.
- The pages of the releases 1.11–1.18 on GitHub carry the text of 1.10.0; the true texts are in `rust/RELEASE.md`, and since 1.19.0 a check holds its first entry to the version in `Cargo.toml`.
- Agents can't delete remote branches here: merged `claude/*` branches stay until the user deletes them.
