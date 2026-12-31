# PROGRESS-ARCHIVE.md — what `PROGRESS.md` said up to 1.18.0 (2026-12-30), word for word

Not needed for work: the present state is in `PROGRESS.md`, the reasons are in `docs/HISTORY.md`. Look here (`grep`, it is 160 KB) for the full text of an old check on the
work PC (the marks 0м–0я, 1а–1и), for what was confirmed on the live server and when, and for the state of the C# app at any of its versions. Nothing is added here any more.

## Current state (2026-12-29)

- **1.18.0 — the user's own phrases in «Ответить…»: `v1.18.0`** (full release, exe 21 211 136 bytes, +113 152 to 1.17.0). Buttons above the text of the form: a press puts a short phrase into the field, with a greeting by name where it is empty; the list is edited in the settings (`ReplyPhrases`), «Напомнить» takes its phrase from it. Nothing is sent by a press.
  `src/reply.rs`, `src/app/reply.rs` (`docs/map/rust.md` § 1.18.0). **Not verified on Windows by hand** (1и below). **Next:** what the user finds on the work PC (1д–1и); the state of marking codes — when its request and answer come; an idea for the user to decide: record finished work from a chat as a ticket (a new write).
- **1.17.0 — the board by whose turn it is, a day to come back, «Напомнить»: `v1.17.0`** (full release, exe 21 097 984 bytes, +533 504 to 1.16.0). A second view of the board (`V`): «Мой ход», «Ждём», «Молчат», «Готово», laid out by the program; the turn can be named by hand (a drop, ←/→, the row «Ход» of the card, its menu) and put off
  till a day — then the card comes back with a notification. «Напомнить» opens the reply form with a phrase in it. One judge for the card, the column, the panel and `OPEN.md`: `src/turns.rs` (`docs/map/rust.md` § 1.17.0). On a copy of the user's base (34 open tickets): 9 / 13 / 12 instead of 29 in «Входящие».
  **Not verified on Windows by hand** (1з below): the look, the notification and its click, dragging in the new view.
- **1.16.0 — asking the marking system from the card: `v1.16.0`** (full release, exe 20 564 480 bytes, +325 632 to 1.15.0). The orders and packages found in the ticket stand as rows with «Спросить»; one press is one `POST` that only reads (`"test": true`), the summary stands under the number and becomes a note. Settings: address, login, password, «Проверить».
  `src/marking.rs`, `src/app/marking.rs` (`docs/map/rust.md` § 1.16.0). On the user's own answer and a copy of the base: the codes are found (3 255 of 3 259 counted another way). **Not verified: no request has gone from the program to the live system yet** (1ж below); the read-only account is asked for by the user.
  **Next:** the second question (the state of codes) when the user has its request and answer.
- **1.15.0 — screenshots, files and letters onto a card: `v1.15.0`** (full release, exe 20 238 848 bytes, +300 544 to 1.14.0). `Ctrl+V` or a drop from Explorer on the open card puts a picture or files into the base next to the ticket's attachments, as a note; the note field grows and keeps the lines of a pasted
  letter. The words of `.msg`/`.eml` — also of those already in the base — go into `texts/` for `Ctrl+K` and the agent. `src/app/attach_note.rs`, `src/export/notes.rs`, `src/mail.rs`, `src/clipboard.rs` (`docs/map/rust.md` § 1.15.0). On a copy of the user's base: 31 letters of 31
  read, no former text changed. The clipboard (a screenshot as `CF_DIB`, PNG, files, text) is checked on Windows by CI. Not verified by hand: a real drop from Explorer, a picture from a real program, the hint while dragging. 
- **1.14.0 — answers to Intraservice from the card: `v1.14.0`** (full release, exe 19 938 304 bytes, +844 800 to 1.13.0). «Ответить…» (or `R`): the last records, the agent's hint, the words, a new status, who will see it — one `PUT` by the button that names what will happen, after a fresh look at the ticket; never
  repeated. A hand move into «Ждёт ответа» or «Готово» may offer the same form. **Both switches are off by default.** `src/reply.rs`, `src/app/reply.rs`, `src/intraservice/write.rs`, `ui/reply.slint` (`docs/map/rust.md` § 1.14.0). **Not verified on the live
  server at all**: the first answer is to be sent together with the user into a test ticket (1д below).
- **1.13.0 — whose turn on the board, notes in the ticket's file: `v1.13.0`** (full release). A card says «ваш ход», «ждём: Имя» or «молчат 12 д»; whom we wait for comes from the line `**Ход:** …` of the agent's
  answer and holds until somebody else writes in the ticket. «Мой ход · N» next to «Молчат · N». The card's notes go into the ticket's own file («Мои заметки», only when there are any), every export carries them over.
  Small: «скриншоты» instead of «снимки», the real state on the GitHub tile when another program sends the base, one git failure said once, `Tab` stays inside a question.
  `src/pages.rs`, `src/knowledge.rs`, `src/export/notes.rs`, `src/app/silence.rs` (`docs/map/rust.md` § 1.13.0). Not verified on Windows: rendering, a locked ticket file. **Next:** 1.14.0 — answers to
  Intraservice from the card (approved by the user 2026-12-28), then screenshots and mail into a card, then reading data from the marking system.
- **1.12.0 — words on screenshots: `v1.12.0`** (full release, exe 18 927 104 bytes, +162 304 to 1.11.0). Windows reads the pictures of the base on this PC, 300 a pass, into `texts/<month>/<ticket>.md`; `Ctrl+K` and the agent find a
  ticket by them. «База знаний» shows how many are read; `KnowledgeImageText` switches it off. `src/ocr.rs`, `src/export/{texts,texts_queue}.rs` (`docs/map/rust.md` § 1.12.0).
  The engine is checked on Windows in CI, in English only. **Not known: how well it reads real screenshots in Russian** — «the measure», 1в below.
- **1.11.0 — silent tickets on the board, a notice about a new version: `v1.11.0`** (full release, exe 18 764 800 bytes, +247 296 to 1.10.0). A card says «молчат 12 д» when nobody has answered after us for five
  days and longer (`SilentDays`), «Молчат · N» in the toolbar leaves only them, `OPEN.md` names them. Once a day one question to GitHub: «Вышла версия…» at the bottom of the board; never
  in the personal mode. `src/app/silence.rs`, `src/update.rs`, `src/app/update.rs` (`docs/map/rust.md` § 1.11.0). Checks and code by different
  agents, reviewed by the lead. Not verified on Windows: the real request to GitHub (TLS, the work network), rendering, focus. **Next:** 1.12.0.
- **1.10.0 — whose turn it is, in `OPEN.md`: `v1.10.0`** (full release, exe 18 517 504 bytes, +46 080 to 1.9.0). Under every open ticket — who had the last public word and how it begins; above — the tickets that wait
  for us, the oldest first, and those where someone else spoke last; the server status, a link to the agent's answer. `SCHEMA.md` names the robot, so no ticket file was
  rewritten; `tickets.csv` has `exported`. `src/knowledge.rs` (`docs/map/rust.md` § 1.10.0). **Next:** by need (`docs/ROADMAP.md` → «Агент над базой знаний»): a question to the agent from
  `Ctrl+K`, a morning summary.
- **1.9.0 — what the agent wrote, on the card: `v1.9.0`** (full release, exe 18 471 424 bytes, +283 648 to 1.8.1). «No AI in the program» is no longer a rule (the user, 2026-12-24); still no model is called: the agent
  works in the base's repository, the card shows its texts — the ticket's answer (`answers/<id>.md`, appears by itself while the card is open) and up to three articles of
  `Knowledge Base`. `tickets.csv` has `solution`, what really solved a ticket; «Похожие решённые» show it. `src/pages.rs`, `src/app/pages.rs`,
  `src/export/solution.rs` (`docs/map/rust.md` § 1.9.0). Reviews: correctness 6, tests 8, the lead's `/code-review high` 2 — all fixed, each with a red check. Not
  verified on Windows: rendering, reading the articles under an antivirus. **Next:** 1.10.0 (`docs/ROADMAP.md` → «Агент над базой знаний»): whose turn it is in `OPEN.md`, robot records marked.
- **1.8.1 — small repairs: `v1.8.1`** (full release, exe 18 187 776 bytes, +7 680 to 1.8.0). The keyboard no longer dies when a text of the panel that had the focus goes away (`Reading`
  in `ui/board.slint`); a card opened from the search window or a notification is scrolled into view; another card's panel starts from its top; the
  search window's header follows the settings. `build.yml` (the frozen C# app) is green again: it had failed on every push since 2026-12-06, because two
  parity tables were recorded on Linux. The lead's `/code-review high` 3 — all fixed, each with a red check. Not verified on Windows: a restored minimized board.
- **1.8.0 — the knowledge base in `Ctrl+K`: `v1.8.0`** (full release, exe 18 180 096 bytes, +128 000 to 1.7.0). Every exported ticket is found by the words of its title, description and
  correspondence, by a number, an address or an inventory code — without the server; the preview is the whole ticket with its correspondence. An index
  `base-index.tsv` next to `tickets.json`, one pass per search, nothing kept in memory: `src/export/index.rs`, `src/app/palette/base.rs`, `words::beginnings`
  (`docs/map/rust.md` § 1.8.0). Reviews: correctness 8, tests 8, the lead's `/code-review high` 7 — all fixed, each with a red check. Not verified on
  Windows: rendering, the first reading of a big base (antivirus, a network drive). **Next:** the three rounds of «one after another» are done; the
  user's Windows checks 0ц, 0ч, 0ш, 0щ, 0ы, 0ь, 0э, 0ю, 0я wait for a PC. The writes to Intraservice (layer 6) — only with the user at the PC.
- **1.7.0 — a personal tracker: the board without Intraservice, own names of the columns: `v1.7.0`** (full release, exe 18 052 096 bytes, +248 832 to 1.6.0). «Настройки» → «Работать с
  Интрасервисом» off: no request ever, nothing on the screen that needs the server, words about tasks; on again — everything is back. Four own column names,
  seen wherever a column is named, in both modes. `Settings::{use_intraservice, column_titles}`, `board::Columns`, the global `Mode` of the windows
  (`docs/map/rust.md` § 1.7.0). Reviews: correctness 8, tests 8, the lead's `/code-review high` 7 — all fixed, each with a red check. Not verified on Windows:
  rendering, the tray menu without the hidden items.
- **1.6.0 — «Похожие решённые» in the ticket panel: `v1.6.0`** (full release, exe 17 803 264 bytes, +320 512 to 1.5.0). An open card shows up to five solved tickets of the
  knowledge base that look like it and what closed them, from the base's own files: no server, no model, nothing leaves the PC. `src/similar.rs`,
  `src/words.rs`, `src/export/read.rs`, `src/app/similar.rs` (`docs/map/rust.md` § 1.6.0). Reviews: correctness 6, tests 10, the lead's
  `/code-review high` 5 — all fixed, each with a red check. The numbers of the ranking come from a made-up sample (`rust/tests/similar/`): real tickets
  may ask for others (0ы). Not verified on Windows: rendering, speed on the real base.
- **1.5.0 — the window «База знаний» (concept Б): `v1.5.0`** (full release, exe 17 482 752 bytes, +615 KB). One window about the base: tiles (tickets and
  size, open board tickets, GitHub, my closed), the open tickets with their state in the base and on GitHub, a journal of the passes, «Обновить
  базу» (`F5`), «Отправить в GitHub сейчас», the three switches. `src/centre.rs`, `src/app/centre.rs`, `ui/centre.slint`
  (`docs/map/rust.md` § 1.5.0). Reviews: correctness 6, tests 8, the lead's `/code-review high` 4 — all fixed, each with a red check;
  mutants: 307 of 322 caught, the rest got checks or simpler code (3 can't be staged). Not verified on Windows: rendering, a custom scale,
  raising a window, focus, git from the tray. The user has no Windows PC at hand (2026-12-23): the checks 0ц, 0ч, 0ш, 0щ, 0ы, 0ь wait.
- **1.4.0 — quick search over the board, Ctrl+K (concept C): `v1.4.0`** (full release, exe 16 867 328 bytes, +593 KB). One line over the board: matching
  cards at once, Intraservice tickets after 400 ms, base marks, a preview, a key for each action (open, to the board, to the base, ask the
  base, in Intraservice), typed conditions with `Tab`. `src/app/palette.rs`, `ui/palette.slint` (`docs/map/rust.md` § 1.4.0); the request and
  the reading are the search window's, the base commands are the panel's. Reviews: correctness 6, tests 8, the lead's `/code-review high`
  5 — all fixed, each with a red check; mutants: 239 of 254 caught, the rest got checks or simpler code. Not verified on Windows: rendering, focus and keys, a custom scale, a live
  server.
- **1.3.0 — the board as in C#: `v1.3.0`** (full release, exe 16 273 920 bytes, +663 KB — icons and the window's generated code, no new
  dependencies in the exe). The look from the XAML (toolbar with icon buttons, even
  columns with count pills, two-line titles, the red frame, the panel at the right edge, over the board below 1100 px), ↑/↓/Home/End,
  a card dropped where the line shows (within a column too), the status line only when there is something to say, version and numbers in
  the settings window. `ui/board.slint`, `Board::place`, `Board::neighbour` (`docs/map/rust.md` § 1.3.0). Reviews: tests, correctness and
  the lead's `/code-review high`, each fix with a red check; mutants: 53 of 55 caught, the other two were equivalent and are gone. Not verified on Windows: icons and tooltips, drag with
  the mouse, focus, a custom scale.
- **1.2.0 — the search window «как в почте» (concept A): `v1.2.0`** (full release, exe 15 610 880 bytes,
  +1.1 MB — the generated code of the new window, no new dependencies). One line with the conditions as chips and typed keys (`исп:`,
  `статус:`, …), a bare number opens the ticket, ready searches and «Запомнить этот поиск» (`SearchPresets`), a table
  with the base column (fresh / stale / missing), ticks apart from the shown row, a preview with tabs (conversation, what
  the agent sees, attachments), the actions below. `ui/search.slint`, `src/conditions.rs`, `src/app/finder/{line,base}.rs`
  (`docs/map/rust.md` § 1.2.0). Reviews: tests 12, correctness 6, the lead's `/code-review high` 4 — all fixed, each with
  a red check; mutants: 12 of 344 survived, 11 got checks, one is equivalent; lines that vanished at 125 % are kept
  (Slint's partial repaint). Not verified on Windows: rendering, focus
  and keys, the folder dialog, a custom scale such as 110 %.
- **1.1.0 — the knowledge base by itself: `v1.1.0`** (full release, exe 14 495 232 bytes, +81 KB). Open board tickets go into the knowledge base every
  auto pass, `OPEN.md` lists them for the agent, and the base folder is committed and pushed by the user's git — both
  on by default (`KnowledgeOpenTickets`, `KnowledgeGitPush`; settings window). Git touches only the folder's files,
  pushes the current branch only when the unpushed commits are the folder's, never forces or stashes, pushes a subfolder
  only of an Obsidian vault. Round with tester/builder/reviewers: 2 reviews (security 7, correctness 7 findings) and the
  lead's `/code-review high` (6) — 16 accepted, each with a red check (`docs/HISTORY.md`, 2026-12-19 1.1.0). Not verified
  on Windows: git and Credential Manager from the tray, `CREATE_NO_WINDOW`.
- **1.0.2 — a window restored from the taskbar is drawn whole: `v1.0.2`** (full release, exe 14 412 288 bytes, +4.5 KB). The user: after a restore from
  the taskbar the window sometimes stayed blank, elements appearing one by one under the mouse — A1's bug by another
  path. `src/app/repaint.rs`: a winit event filter bumps `repaint-epoch` after every `Resized` (`tests/shown_again.rs`).
  Not verified on Windows: the real minimize → restore. The user's other note — searching and downloading tickets
  feels raw — became 1.1.0 and 1.2.0.
- **1.0.1 — the exe's icon: `v1.0.1`** (full release, exe 14 407 680 bytes, +16 KB — the icon). The Rust exe had no icon resource (C# embedded `app.ico` by
  `<ApplicationIcon>`): `build.rs` now links `ui/app.ico` as a `.res` (`src/winres.rs`, byte-equal to `llvm-rc`'s,
  `tests/winres.rs`). Not verified on Windows: Explorer's icon cache after the exe is replaced in place.
- **1.0 — the Rust app is the product: `v1.0.0`** (full release, exe 14 391 296 bytes, +3 KB). `TicketBoard.exe` from `rust/` replaces
  the C# exe in the same folder (same files, same autostart value); «прототип» gone from the window title (C#'s «Заявки» /
  «Заявки · …»), message boxes, the status line; `rust.yml` makes `v*` tags full releases. C# frozen at v0.26.1 — the
  oracle (parity tables, SelfCheck). Not in 1.0: the writes to Intraservice and the Claude relay (their settings kept).
  Round В2 (hotkey names, a backslash in the address, reorder within a column, the appear animation, the panel over the
  board at < 1100 px) — backlog, done if the user hits one (`docs/HISTORY.md`, 2026-12-09 1.0). **Next:** the user's
  switch and Windows check (0х below).
- **Stage Р, round В1 — the tray icon with the count, board keys and empty states, quick capture and the search list:
  `rust-0.19.0`** (pre-release, exe 14 388 224 bytes, +190 KB). The tray icon drawn at run time (C#'s glyph by the taskbar theme, the
  «Входящие» count, the overload dot) and C#'s tooltip; Ctrl+F, Esc (a panel field no longer closes the panel), «Заявок
  пока нет», «Входящих нет», ↗ on cards, «перегруз»; the hotkey toggles quick capture; the search list scrolls (it didn't),
  takes keys, waits 250 ms before reading and caches texts as C#. Reviews (parity, tests, correctness) and the lead's
  `/code-review high` (`docs/HISTORY.md`, 2026-12-09 В1). Known limit: at 1100 px with the panel open, a card's row 3
  clips (round В2: C#'s sizes and the panel over the board). **Next:** the user's Windows check (0ф below), then round В2
  (hotkey names, the backslash address, reorder within a column, the appear animation, the panel over the board), then
  1.0.
- **Stage Р, round Б2 — the conversation as rows, «В базу знаний», «Спросить базу знаний»: `rust-0.18.0`** (pre-release,
  exe 14 194 176 bytes, +208 KB). The panel's conversation as C#'s rows (the eye for status-only records, «⟳ Обновить переписку», C#'s
  messages), notes as C#; «В базу знаний» — this ticket now with the search window's engine, no queue (C#'s busy text);
  «Спросить базу знаний» — the agent's request on the clipboard (C#'s text, where the file is in the base, the clipboard
  sequence check). Rules by C# parity tables; window checks from CardCheck. Reviews and the lead's `/code-review high`
  (`docs/HISTORY.md`, 2026-12-07 Б2). **Next:** the user's Windows check (0у below), then round В (board polish, the
  tray icon with the count, search window gaps), then 1.0.
- **Stage Р, round Б1 — attachments in the panel and the card menu: `rust-0.17.0`** (pre-release, exe 13 981 696 bytes, +164 KB).
  The panel's «Вложения»: rows from the card, sizes by `Range: bytes=0-0` one at a time, «Открыть» (a per-server cache
  in `%TEMP%`, files Windows would run only shown in Explorer, «из интернета» mark), «Сохранить…» (the Windows save
  dialog), retries and progress as C#; the card's right-click menu with C#'s items and «Копировать ссылку». Name rules —
  C# parity tables; the panel's checks — PanelCheck's scenarios ported. Reviews (security, parity, tests) and the lead's
  `/code-review high` (`docs/HISTORY.md`, 2026-12-07 Б1). **Next:** the user's Windows check (0т below), then round Б2
  («Переписка» as rows, «В базу знаний», «Спросить базу знаний» → rust-0.18.0).
- **Stage Р, round А2 — settings at run time, the tray, autostart: `rust-0.16.0`** (pre-release, exe 13 814 272 bytes, +497 KB). The
  settings window (C#'s fields, notes and texts without «Запись в Интрасервис» and «Claude»; errors under the fields;
  «Проверить подключение» with the form's values; the password field doesn't copy); settings applied live in
  `App.ApplySettings`' order (an account change forgets the old account's traces; a pass in flight is dropped as C#'s
  `StillCurrent`/`StillExporting`); C#'s tray menu; autostart (`HKCU\…\Run`, value `TicketBoard`, `--minimized`); the
  search window remembers its conditions and export folder, «Выбрать…» picks a folder. Reviews (correctness, tests,
  security) and the lead's `/code-review high`: 19 fixes, each with a red check where Linux can run it; mutants on the
  round's lines — survivors closed or named equivalent (`docs/HISTORY.md`, 2026-12-06 А2). **Next:** the user's Windows
  check (0с below), then round Б (panel attachments, conversation rows, «В базу знаний», «Спросить базу знаний», the
  card menu).
- **Stage Р, round А1 — the Rust app owns its files: `rust-0.15.0`** (pre-release, exe 13 305 856 bytes, +53 KB) (the user, 2026-12-06: the Rust app becomes the
  product after parity with C# 0.26.1 without the writes; `docs/ROADMAP.md` → «Р.»). A parity audit (two opus
  auditors) found ~50 differences; the stage is split into rounds А1 (this), А2 (settings window, live apply, autostart,
  tray items, remembered search and export folder), Б (panel: attachments, conversation rows, «В базу знаний», «Спросить
  базу знаний»; the card menu), В (board polish, the tray icon with the count, search window gaps), then 1.0. А1: the
  Rust app writes `settings.json` as C#'s `AppSettings` (all 25 fields, unknown ones kept, the password blob as read,
  C#'s load rules and texts, UTF-16 too); the auto-sync skip list, the account stamp and the auto-export mark live in
  `settings.json` as in C# (the old `autosync-rs.json` / `autoexport-rs.json` move over once and are deleted); a broken
  `tickets.json` is set aside as `.corrupt-<time>` and the board starts empty, an unreadable one is a message and an
  exit (logged); the data folder write probe; a second start exits quietly; also the user's bug — a window shown again
  after hiding stayed blank until hovered — fixed (`repaint-epoch`). Reviews (correctness, tests) and the lead's
  `/code-review high`: 10 fixes, each with a red check (`docs/HISTORY.md`, 2026-12-06).
- **Refactor and speed before the writes — `v0.26.1` (released, exe 71 373 911 bytes) and `rust-0.14.1` (pre-release,
  exe 13 252 608 bytes, +1.5 KB)** (the user: «перед переходом к пишущим этапам
  пройдись по кодовой базе … найди места для рефакторинга и оптимизации»). Five read-only auditors, then six cards: the
  gate 300 → ~50 s warm (Rust test programs and C# areas 4 at a time, `debug = 0`, dependencies at `opt-level = 1`);
  the prototype's window split by job (`app/{panel,refresh,dialog,conversations}.rs`, one hand-move path, one
  selection path), its client with one reader and the write's building blocks (for layer 6), its export without
  duplicated rules and reading only the head of files, the search window's rows updated in place; C# — one settings
  save, links through `FileShell`, one download-to-temp. Bugs fixed: C# — an unreadable `tickets.json` left a process
  without a window holding the mutex (now: the reason and exit), a DPAPI failure while saving settings failed the
  search, a large attachment without an LFS rule left a 50 MB `.tmp`; Rust — the ⟳ message of one card overwrote
  another's (and came back on a notification click), `Count` −1, a 3xx without `Location`, «ı»/«ſ» in file names.
  Reviews (correctness, tests) and the lead's `/code-review high`: all findings fixed or explained
  (`docs/HISTORY.md`, 2026-12-05). **Next:** the user's Windows check (0о, 0п below), then stage Р (`docs/ROADMAP.md`):
  the Rust app reaches C# 0.26.1 without the writes (settings window — it may write settings.json now, autostart,
  attachments in the panel, «В базу знаний», the card menu, «Спросить базу знаний» to the clipboard, the hidden-window
  repaint bug) and becomes the product (1.0); C# is deprecated. The writes (layer 6) are not needed for now (the user,
  2026-12-06).
- **Search: a service by part of its name, a person without the user directory — `v0.26.0` (released) and `rust-0.14.0`
  (pre-release, exe 13 251 072 bytes, +33 KB)** (the
  user, preparing a workload report: the executor «Романов Роман Сергеевич» gave «неверный логин или пароль (HTTP
  401)» — the server refuses his account the user directory, tickets are readable; «почему нет поля чтобы ввести часть
  названия сервиса?»). Both apps: a «часть названия» field narrows the service list (words in the name or its parents,
  ё = е; the chosen one stays; nothing is chosen by typing); a name whose directory lookup is refused (401/403) is
  looked for among the creators, executors and observers of the latest 1000 tickets under the form's other conditions
  («Фамилия И. О.» in tickets: start of the surname, the full name, initials), and the texts say so. Round: two cards +
  a fix card (tester + builder), three reviews (14 accepted), the lead's final check (4 code fixes). **Next:** the
  user's Windows check (0м below), then Rust layer 6 — the two writes.
- **Rust layer 5 `rust-0.13.0`** (pre-release, exe 13 217 792 bytes, +146 KB from 0.12.0): the board's auto-sync, as TicketBoard.exe does — every `AutoSyncMinutes`
  (first pass after 15 s, one timer with the auto-export) quietly: statuses and people on the cards, new tickets on me on
  top of «Входящие», closed ones → a Windows notification (click → the F5 question) and the title counter, reopened back
  from «Готово», handed over → «больше не на вас», foreign comments → badge + notification, «прочитано» only by a person's
  action, the requester's reply → «В работе»; the title says «обновлено ЧЧ:ММ» / «не удалось обновить». The panel reads
  the selected card's conversation (400 ms, cached 2 min). The «don't bring back» list in the prototype's own
  `autosync-rs.json` (united with settings.json's). A double click on a card opens its ticket in the browser. Round:
  three cards + wiring + a fix card (tester + builder), four reviews — 10 findings and 7 test gaps fixed with a red check
  each; the lead's final check: 4 of 5 fixed (one rejected as a deliberate difference); mutant gaps closed, the rest
  equivalent or Windows-only (`docs/HISTORY.md`, 2026-12-02).
  Slint's tray window is found on Windows CI (check 29); not verified: the real balloon and its click, the timer, focus.
  **Next:** the user's Windows check (0л below).
- **Rust layer 4.5 `rust-0.12.0`** (pre-release, exe 13 071 872 bytes, +150 KB from 0.11.0): the auto-export of closed tickets and the mirror, as
  TicketBoard.exe does — by its settings (on, «Какие», the auto-sync period; read once at start), on its own timer (15 s,
  then the period), one pass = one list page after the mark, current files free, 30 tickets with requests at most, «mine»
  by row or history, broken tickets given up after 5 passes and an hour; the state line in the tray tooltip, errors in
  errors.log once; the search window's export and the pass write in turn. **One app at a time** (the user): the mark lives
  in the prototype's own `autoexport-rs.json`, settings.json untouched. Round: three cards + a fix card (tester +
  builder), four reviews — 11 findings fixed with a red check each, mutant gaps closed; the lead's final check 4 of 4
  fixed (`docs/HISTORY.md`, 2026-11-26). «Спросить базу знаний» and the Claude relay are deferred indefinitely — not
  ported (the user, 2026-12-02; `docs/ROADMAP.md` → «Отложено»).
- **Rust layer 4.4 `rust-0.11.0`** (pre-release, exe 12 918 272 bytes, +67 KB from 0.10.0): the knowledge-base export (selected and found) downloads
  the tickets' attachments as TicketBoard.exe does — by its setting «Вложения в базу знаний» (read from settings.json the
  way .NET reads it), into `files/<месяц>/<заявка>/`, 50 MB and more into `files-lfs/` with the Git LFS rule in
  `.gitattributes`, through a temp file, retries (2, 5, 15 s), the busy-file wait, the vanish check; the summary and the
  progress line word for word; a ticket missing what the setting now downloads is re-read. Redirects are named, not
  followed: the path rule comes from a table a real HttpClient answered (`redirect-path`); HttpClient itself drops the
  login on a redirect. Round: two cards (tester + builder), four reviews, 17 findings fixed with a red check each, the
  lead's final check 4 of 6 fixed (`docs/HISTORY.md`, 2026-11-25).
- **Rust layer 4.3 `rust-0.10.0`** (pre-release, exe 12 849 664 bytes, +232 KB from 0.9.0): «Выгрузить найденные» — the whole search result into the knowledge
  base, as TicketBoard.exe: «Не больше, заявок» (500; 0 = all; part of the form), list pages of 200 with the second pass
  and the C# summary notes word for word, the question from 2000 (Enter / Esc), «Остановить»; after every export the
  base's table `tickets.csv` (byte for byte as C#; only touched or newer months re-read), `SCHEMA.md`, a starter
  `CLAUDE.md` (a user's own is never touched). Round: three cards (tester + builder; the window's code by the lead), four
  reviews, 7 findings fixed with a red check each, mutants: the survivors killed or equivalent; the lead's final check
  5 of 7 fixed (`docs/HISTORY.md`, 2026-11-24).
- **Rust `rust-0.9.1`** (pre-release; fixes from the Windows check of 0.9.0): Ctrl+V/C/X/A/Z/Y under the Russian layout
  in every field (Slint matched shortcuts by the key's text; `src/keys.rs`, the windows' root FocusScope); a folder part
  ending in a space or a dot is named instead of «The system cannot find the path specified»; **one app at a time** —
  the prototype doesn't start while TicketBoard.exe is open. Not reproduced: «Выгрузить выбранные (N)» not redrawn
  (`tests/repaint.rs` matches pixel for pixel) — asked the user for a hover test.
- **Rust layer 4.2 `rust-0.9.0`** (pre-release, exe 12 611 584 bytes, +212 KB; the user: «Great job! Keep going, let's move to the next step»):
  «Выгрузить выбранные» — the knowledge-base files, the same as TicketBoard.exe writes: multi-select in the search window
  (Ctrl, Shift), «Копировать (N)» up to 30, one file per ticket in month folders with indexes, unchanged tickets not
  read again, renamed ones without duplicates, attachments TicketBoard.exe already saved stay links, «Остановить»,
  «Открыть»; nothing while the board is read-only. Not yet: «Выгрузить найденное», `tickets.csv` / `SCHEMA.md` (4.3),
  downloading attachments, auto-export. Round: rules and the run by tester + builder (239 parity rows answered by C#),
  window checks by the tester before the lead's code, reviews «security», «parity», «tests», the lead's final check
  (5 of 6 fixed); mutants: the survivors are equivalent or Windows-only (`docs/HISTORY.md`, 2026-11-18).
- **Rust layer 4.1 `rust-0.8.0`** (pre-release, exe 12 395 008 bytes, +105 KB; the user: «Keep going, next stage»): the ticket's text as the agent gets it —
  the knowledge-base file text (format 8: masked passwords, history facts, inert Markdown) in the search window's preview
  and «Копировать» (one selected row). Layer 4 is cut into steps: 4.2 files of the knowledge base (+ multi-select), 4.3
  attachments, 4.4 auto-export and the mirror, then «В базу знаний» / «Спросить базу знаний» in the panel. Round: rules by
  tester + builder (371 parity rows answered by C#), window checks by a tester in its own worktree before the lead's code,
  reviews «parity» (it compiled both sides and ran all of Unicode: a password after rare signs stayed visible — fixed) and
  «tests»; mutants: rules 329 of 329 (after 49 rows; two equivalent ones removed from the code), client 9 of 9, window
  26 of 27 (the survivor equivalent).
- **Rust layer 3.3 `rust-0.7.0`** (pre-release, exe 12 288 000 bytes, +117 KB; the user: «Keep going»): the search window's directories — status «Любой»
  / «Закрытые» / «Открытые» and each server status, service with «С вложенными сервисами» (fallbacks when the full
  directory is refused: assigned services, then the latest tickets' services, with the C# notes), ticket type, saved
  filter. Read on the window's first show, all at once; a failed one is named and asked again next time. Not yet:
  remembered conditions (no `settings.json` writes), copy and export. Round: 3.3-1 tester + builder, 3.3-2 checks by the
  tester before the lead's code, reviews «parity» and «tests» (Opus), mutants: window 39 of 40 (the survivor: a reader
  thread's panic), client 56 of 56; one real bug found by the review (a late status failure undid a search's read).
- **Rust layer 3.2 `rust-0.6.0`** (pre-release, exe 12 168 192 bytes; the user: «Let's move on to the next stage of the
  development»; the release page still shows 0.5.1's text — the session can't edit releases, `rust/RELEASE.md` is fixed): the
  search window — «Поиск заявок» in the toolbar, the tray item and Enter in the board's search box (the words, search at
  once; the next open by the button brings back the conditions from before). Conditions: words, «Я» and part of a name
  for executor / observer, requester, status any / open / closed, three date periods, archived services; the list in
  pages of 50 with «Показать ещё», «1 000+», a warning when the server ignored a condition; the preview = description +
  conversation (as the panel); «+ На доску». Not yet (3.3): service, type, saved filter, one status; remembered
  conditions (the prototype doesn't write `settings.json`); copy and export — with the export layer. First round run by
  the team: rules by tester + builder (Sonnet), the window by the lead, reviews by Opus (`docs/HISTORY.md`, 2026-11-14).
- **How rounds run now — as a team** (2026-11-11; the user switched the session to the strongest model and asked for:
  the strongest plans and hands out tasks, cheaper models do and check, the strongest checks last). `/round <what>` is
  the playbook (`.claude/skills/round/`); roles in `.claude/agents/`: **tester** (sonnet — checks before code, seen
  red), **builder** (sonnet — code until green, never edits a check), **reviewer** (opus — one lens, blind, changes
  nothing); scripts first: `tools/gate.py` (every mechanical check, one command), `tools/mutants.py` (Rust mutants of
  the changed lines); the lead's final check is `/code-review high`. **Parity tables** (`rust/tests/parity/*.tsv`): the
  C# code writes the expected answers and both apps check the table — nobody derives a port's expected value by
  reading. `AGENTS.md` is now a 16 KB core (was 97 KB, loaded into every agent); the area rules moved word for word to
  `docs/map/*.md`. **Pilot:** card 3.2-1, the search form's dates (`rust/src/search.rs`, `parse_span`; 146 table rows,
  mutants 28 of 28) — the first piece of step 3.2, not released (no window uses it yet). What the pilot cost and what
  was tuned: `docs/HISTORY.md`, 2026-11-11 — in short, four agents ≈ 286 thousand tokens for a 60-line card and the
  subscription's 5-hour limit was hit once, so the whole team is for cards with something to read; small ones go solo
  with one reviewer. **Next:** step 3.2 proper — the search window (form → query → list), as team cards.
- **Rust `rust-0.5.1`** (pre-release; the user on 0.5.0's panel: «sidebar looks awkward, the description field has to fit a
  lot of text but currently its like 5 tiny lines that you have to scroll through»). The panel reads instead of scrolls:
  the description shown whole (borderless, as tall as its text, the panel scrolls as one), the title and link borderless
  as in C# (number and link under the title), «⟳ Обновить» under the Intraservice status, the panel 380–560 px (it grows on
  wide windows). Markup only; 117 cargo tests, screenshots at 1100 and 1900 px; Windows CI green; the exe is 11 549 184
  bytes (−49 KB). Next — step 3.2: the Intraservice search window.

- **Rust layer 3.1 `rust-0.5.0`** (pre-release; the user tested 0.4.0 on the work PC — F5, the top buttons and the tray
  work — and asked: «интерфейс кажется нужно отполировать… можешь переходить к следующему этапу»; layer 3 = search, step 1
  of 2). The toolbar like C#: «Поиск по номеру или названию» (`/`, or «.» — the same key on the Russian layout; Esc
  clears), the priority filter, the primary «+ Заявка», «Импорт моих», «Обновить (F5)», «Проверить подключение» sized to
  their text; `Matches` ported (words in title, description, number, url, notes; priority; the «Готово» hint toggles old
  cards: «скрыты >7 д» / «видны все»); counters and the WIP limit by what is shown; room for the scroll bar; the panel's
  title wraps (one line of text); the status line (board, read-only, a save failure in red) at the bottom; the startup
  time split by stage: «окно на экране через N мс (до main …, доска и окна …, окно …, трей и клавиша …, первый кадр …)» —
  the user's 0.4.0 screenshot said 4141 ms with no breakdown. 117 cargo tests; mutants: rules 24 of 24, then 3 of 3,
  startup 2 of 2, window 8 of 10, then 6 of 6; Windows CI green; the exe is **11,6 МБ** (11 599 360 bytes, +40,5 KB).
  Next — step 3.2: the Intraservice
  search window (Enter in the search box).

- **Rust layer 2.2 `rust-0.4.0`** (pre-release; the user: «Отлично! Продолжай следующий шаг — 2.2» — ROADMAP «П»; layer 2,
  the board and the panel, is done). **F5** «Обновить статусы» (button, key, tray): numbered cards outside «Готово» re-read
  4 at a time with the status directory alongside, `Apply`, the open card's conversation again, the C# summary; closed ones
  (the directory's flags + `ClosedStatusNames`) → «Перенести закрытые в «Готово»?» (up to ten, board order; «Перенести» /
  «Оставить» = `KeptOpenStatus`; Esc decides nothing). **«Импорт моих»** (button, tray): my open tickets to the end of
  «Входящие» as `NewCard`. **The open card is re-read quietly** 400 ms after a selection unless read in the last 2 minutes
  (`ApplyCard`, the status untouched; an answer from a replaced client is dropped). Busy header and disabled buttons; a
  read-only board says why; a window that arrives while another is open waits its turn. 114 cargo tests; mutants: rules
  33 of 34, then 8 of 8 after the review fixes, window 29 of 30 (the rest equivalent); Windows CI green; the exe is
  **11,6 МБ** (11 557 888 bytes, +71,5 KB). `settings.json` is still never written. Next — layer 3 (search) or the
  auto-sync layer: the user's numbers from the work PC decide.
- **Rust layer 2.1 `rust-0.3.0`** (pre-release; the user: «Пока не могу проверить. Продолжай следующий этап перехода на
  rust» — ROADMAP «П», layer 2 = the board and the panel, split in two steps). **The prototype now writes `tickets.json`**
  — only while it holds TicketBoard.exe's single-instance mutex (`Local\TicketBoard.SingleInstance`): then TicketBoard.exe
  doesn't start (it exits silently, as with a second copy of itself); if TicketBoard.exe runs first, or the file doesn't
  parse, the prototype is read-only, writes nothing and releases the mutex. The whole `Ticket` (unknown fields kept, the key
  order STJ writes — checked against the real `TicketStore.Load`/`Save`: same values, same order), the store like
  `TicketStore` (`.tmp` + rename, a daily copy, 30 kept), edits and board keys, the right panel, quick capture on the
  settings hotkey, ⟳ of a card with `Apply`, `errors.log`. `settings.json` is still never written (so a card deleted in the
  prototype isn't added to `AutoSyncSkipIds`). 108 cargo tests, mutants 364 of 374 (the rest equivalent or Windows-only),
  Windows CI green; the exe is **11,5 МБ** (11 484 672 bytes, +1,15 MB for the step — not measured what exactly; most
  likely the window: Slint compiles the markup into code).
- **Rust layer 1 `rust-0.2.0`** (pre-release; the user: «move further to the next step of the plan for moving to rust» —
  ROADMAP «П», layer 1 = the Intraservice client and rules). Ported with every C# sample as a cargo test: all of
  `.Parse.cs`, html → text (hand-written scanners with .NET's semantics, linear; no `regex`: +1.4 MB), entities, error
  texts (`Evidence`, `Brief`, `IsTransient`…), body charsets (BOM, 1251, KOI8-R), the read endpoints (card, lifetime page,
  current user, statuses, check, `TaskQuery` lists, «my open» as the import reads them), `AutoSyncRules`, the link parser
  (`regex-lite` for the user's pattern, +83 KB). The window: «Прочитать» shows the whole card and its conversation, a new
  «Проверить подключение» shows who I am, the closed statuses and how many of my open tickets are not on the board. Still
  writes nothing (the client's `Log` exists, not attached: `errors.log` comes with the board layer). 89 cargo tests,
  mutants 1123 of 1149 (the rest equivalent or Windows-only), Windows CI green; the exe is **10,3 МБ** (10 306 048 bytes,
  +188 KB for the whole layer). Next layer — the board and the panel — waits for
  the user's numbers from the work PC.
- **Rust prototype `rust-0.1.0`** (pre-release; the user asked whether the app can be rewritten in Rust — the reason is
  size, memory and speed; decided: a prototype first, numbers on the work PC, then whether to port layer by layer). Folder
  `rust/`, Slint 1.18 (Fluent style, software renderer): the board from the real `tickets.json` (read-only — moves live in
  memory until exit), drag & drop between columns, tray, its own hotkey `Ctrl+Alt+Shift+Space`, «Прочитать из
  Интрасервиса» for the selected card (`settings.json` + DPAPI, errors masked like `Redact`, the Windows proxy settings
  shown), a line of numbers (exe size, memory, time to the window). **Writes nothing.** `ticketboard-rs.exe` on Windows:
  **10,1 МБ** against 65,6 МБ of TicketBoard.exe. Memory and start time — to be measured by the user. `main` still releases
  the C# app; the prototype has its own workflow `rust.yml` and `rust-*` tags.
- **`v0.25.0` released**, `main` = the release (roadmap stage 8, step 2; the user: «переходим к следующему этапу»):
  **the status in Intraservice when a card is moved by hand**. Off by default («Предлагать сменить статус в Интрасервисе,
  когда переношу карточку» + a status per column, chosen from the server's directory in the settings, «не менять» by
  default). A hand move (drag, ←/→, card menu, the panel's column) into a column with a status, while the ticket's status
  differs, opens the window «Сменить статус заявки #N?»: the server's title, the current status, the three latest
  comments, the transitions the rights allow (`include=usertaskrights` — unverified live; absent → the whole directory,
  the server decides), the column's status proposed, a comment (required when `IsCommentRequired`; public by default).
  «Сменить статус» → `PUT` with `StatusId` (+ comment) and `Changed`, never retried; the card is re-read whatever
  happened; failures in a dialog. Auto-sync's and F5's moves and a reorder within a column never offer; windows go one at
  a time. **Unverified live** — with the user, tomorrow.
  Earlier: 0.24.0 (roadmap stage 8, step 1 — the first write to Intraservice; the user:
  «готов к следующему этапу»): **a comment into the ticket from the panel**. Off by default («Разрешить комментарии в
  заявки из панели», settings section «Запись в Интрасервис»); the field above «Переписка», internal by default, a draft
  per ticket (in memory). «Отправить…» re-reads the card and the conversation: rows not on screen → not sent, shown;
  then a preview with the whole text; then `PUT api/task/{id}` with `Comment`, `IsPrivateComment` and `Changed` as the
  card sent it (409 if the ticket changed while the preview was open), `Device-Name: TicketBoard`. Never retried: no
  answer or 5xx = «неизвестно, дошёл ли», the conversation re-read. Nothing else writes — the board's fake server counts
  any write as unexpected in every other check; the write goes through its own client without a connection pool (.NET
  would replay a request that failed on a pooled connection). **Unverified live** until the first write together with
  the user. Two `/code-review high` rounds and `/security-review` (no findings; the requester's title is folded in the
  preview anyway).
  Earlier: 0.23.0 (roadmap stage 4's «выгрузить эту заявку сейчас», the user's pick):
  the panel's **«В базу знаний»** puts the open ticket into the knowledge base now — the export engine, full history,
  attachments per «Вложения в базу знаний» — so the agent sees a file even for an open ticket no auto-export took, and
  «Спросить базу знаний» points to it; it doesn't queue behind another export (says so instead), shows the engine's notes,
  and the agent request now says when the base file is older than the ticket. The mirror's settings note (the user found
  «30 per pass» meant forever) now says the two steps: one full export from «Поиск заявок» («Сбросить» first) without
  portions, then the mirror takes only changes hourly. Two `/code-review high` rounds.
  Earlier: 0.22.0 (roadmap stage 7: the mirror of everything visible). The auto-export
  gets «Какие»: «Мои закрытые» (as before, every auto-sync pass), «Все закрытые» and «Все заявки, и открытые» — the
  mirror: every ticket the account sees, hourly (59 min from the start of a clean pass; cut by the portion or failed —
  the next auto-sync pass, «догоняю»), 30 tickets needing a request per pass, a list page of 500 rows, attachments only
  of my tickets (by the role in the file) whatever the setting but «не скачивать»; a wider reach starts over a week back,
  a narrower keeps the mark (`AutoExportMarkReach`). Rows whose file is already current cost nothing in every reach
  (`KnowledgeExport.Unchanged`, the export's own skip rule, read lazily) — after a full export from «Поиск заявок» the
  mirror catches its week up in a few passes; «Мои закрытые» no longer read strangers' histories when their files are
  there. The tray line shows the pass time without the wait for the search window's export. The search window says when
  an observer name meets executor «Я» (only my tickets with that observer). Two `/code-review high` rounds.
  Earlier: 0.21.0 (the user's request: tickets where I am an observer go to the knowledge
  base). Observers (`ObserverIds`, `Observers` — live list rows and cards carry them) make a ticket «mine»: the
  auto-export takes closed tickets I observe, `my_role` gains «наблюдатель» (after участник), so «Вложения: моих заявок»
  downloads their attachments; file format 8 — the next full export rewrites every file. The search window has a
  «Наблюдатель» condition ([Я] + part of a name → `ObserverIds`, a documented list filter unseen live; rows without the
  asked observer are skipped by the export and named in the window's warning). The board is unchanged (import = executor).
  Earlier: 0.20.0 (roadmap stage 5b: the panel). The panel shows the card's fields 2.3 —
  position and company under the creator, «service · type», categories, equipment — and the ticket's attachments: name,
  size (a one-byte `Range` request), «Открыть» (downloaded into `%TEMP%\TicketBoard\files\<server>\<ticket>\`, read-only,
  marked «из интернета», opened by Windows; what Windows runs — Outlook's level-1 blocked list, html/svg, and what
  `AssocIsDangerous` names — is shown in Explorer instead; `.url`/`.lnk`/`.library-ms`/themes get `_`, also in the
  knowledge base: Explorer parses them on display), «Сохранить» (the save dialog with the original name). The board card
  shows «service · company» and a paperclip with the count. The open card is re-read quietly 400 ms after opening when
  older than 2 min, at once when auto-sync sees it changed; F5 reads it once. Network failures and 5xx are retried, a file
  an antivirus holds is moved again. Plain-text letters (`.eml`/`.msg`, stage 5b's last line) are deferred: the roadmap
  ties them to the base's data — they need samples from the user's base. Two `/code-review high` rounds.
  Earlier: 0.19.0 (roadmap stage 5a: attachments in the knowledge base). Screenshots and
  documents of my tickets (setting «Вложения в базу знаний»: mine — default, all, none) go to
  `files/<month>/<ticket>/<file id> — <name>`; files from 50 MB to `files-lfs/` via Git LFS (TicketBoard writes the rule
  into `.gitattributes` before the first file; `git lfs install` once in the vault is the user's); the ticket file gets a
  «Вложения» section with Obsidian links (pictures embedded); file format 7 — the next full export rewrites every file
  and downloads the attachments of my tickets; a failed attachment leaves the file without `revision`, so the next export
  retries; an attachment removed from the ticket is removed from the folder; the summary says how much was downloaded
  and how big `files/` and `files-lfs/` are. Note-type attachments (`.md`, `.canvas`, `.base`) and `.tmp` get `_` at the end
  of the name (/security-review: Obsidian would run Templater or DataviewJS from an uploader's note); a redirect or an html
  page instead of a file is an error, not a file; any attachment failure is the ticket's own for the auto-export (retried a
  few passes, then skipped — never stalls the mark). Stage 5b (the panel: attachments list, open, save; card fields 2.3) is next.
  Earlier: 0.18.1, the user's request: one machine date format — front
  matter and `tickets.csv` both write `2026-10-16T09:45:39+03:00` (`MachineDate`: ISO 8601, the server's offset, whole
  seconds), so `created`/`changed` are the same string in a file and in the table; file format 6 — the next full export
  rewrites every file; an unchanged file is recognised to the second; a table with the old space dates is rebuilt.
  0.18.0: roadmap stage 3b + the board's search box. Files get format 5:
  `company`, `assets`, `files`, `closed` and what the lifetime shows — `participants`, `my_role`, `first_reaction_h`,
  `resolve_h`, `reopened`, `comments_public`/`_internal`, `closing_comment`; `tickets.csv` has 26 columns grouped
  что / кто просит / кто решает / когда / как / где (hours with a comma). Passwords («пароль: …», «password=…», also on the
  next line) become `[скрыт]` in the files, file names, the table, the agent request and the relay's answers; the panel
  shows text as is. The search box no longer clips the text's bottom and its «/» hint hides while typing or focused.
  The next full export rewrites every file (format changed); until then the new cells are empty.
  Earlier: 0.17.1: the open panel no longer keeps an old snapshot of its
  comments — the user's own comment written in the browser (never unread) now shows after an auto-sync pass, F5 and the
  card's ⟳; the open card is read first in a pass; an unchanged history doesn't rebuild the list. 0.17.0: roadmap stage 3a — after every export the knowledge base gets
  `tickets.csv` (a row per ticket from the files' front matter, Excel-ready: BOM, `;`, formulas guarded; rewritten month by
  month, a stale or touched month from its files, the rest copied), `SCHEMA.md` (layout and columns) and, once, a starter
  `CLAUDE.md` for the agent. Stage 3b (history fields, format 5, password masking with a security review) is next; the
  «as is» measurement is the user's, before installing 0.17.0. 0.16.1: the deferred full review of 0.16.0 — the clipboard isn't
  overwritten when the user copied something while the request was prepared, the title is one line outside the data block,
  an unreadable folder above the base = «проверить не удалось», the cut keeps a line that starts at the cut and its mark
  names only a file or link that exists, a card without a creation date is found in any month. 0.16.0: roadmap stage 4, taken before stage 3 by the user's choice — the
  panel's «Спросить базу знаний» puts a request for the agent over the knowledge base into the clipboard: number, link,
  the file in the base, the task and the whole ticket text fresh from the server in the base's format, marked as data, not
  instructions, between `<ticket>` tags. 0.15.2 = the sixth review of 0.15.1, deferred from it: html needs an
  opening tag before its closing one; comments, styles and `<pre>` handled in linear time; the limited second pass stops
  once it has read a page more than the limit and shows «найдено N». 0.15.1, after the live server's raw responses: plain ticket text keeps its
  `<`/`>` — `HtmlToText` used to take «< 5 шт, заказ >», `<почта>` or a marking code's `<…>` for an html tag and drop it;
  html is shown as a browser would (also error pages); board descriptions cut that way are repaired once; file format 4;
  an export with «Не больше, заявок» whose whole list fits the limit gets the second pass too, so the live «260 из 261»
  no longer promises «повторите позже» (it reads the list again by `Changed asc, Id asc`, the order the live server
  accepts, and exports the freshest finds that fit, saying how many didn't), and a ticket listed twice is named; html is
  recognised only by a whole element, `<br>` or `<img>` — marking codes and quotes carry lone «tags»; five
  `/code-review high` rounds). 0.15.0: **auto-export of closed tickets** — after each auto-sync pass,
  closed tickets where I am executor, initiator or participant go to the knowledge-base folder, one list request per
  pass; a ticket that fails for its own reason five passes over an hour is skipped and logged; roadmap stage 2; 32
  rounds of `/code-review high`, two `/security-review`; mutants 288 of 288). The list asks archived/inactive services too; the mark never moves back and skips
  rows before its minute (a time-zone-skewed server), a page entirely before it, full or older than any time-zone skew, = «сервер не применил условие по дате»;
  the first pass keeps its start mark at once; the folder is checked before any request; a ticket without a subject is
  «Заявка #N»; a truncated history counts as mine; ticket text in the files can't run Obsidian plugin commands or hide
  text (html, Templater `<%`, DataviewJS `$=`, `%%` and fences in quotes/lists are written as HTML entities; file format
  3 — the next «все» export rewrites every file). The search window remembers its folder only once an export's first
  ticket file lands, says «Не выгружены: N» with the first error, and its exports add `*.tmp` to a git folder's
  `.gitignore` too.
  0.14.0: the detail panel is its own component, `Views/TicketPanel.xaml` (stages 0 and 1). Tooling: SelfCheck by area, mutants in the repo (128 of
  128 caught by their own areas, rerun on the final runner rules), `coverage.py` (94%), a binding-aware `xamlcheck.py`,
  nullable warnings as build errors, LF pinned in `.gitattributes`. Board with drag&drop and keyboard; quick capture (hotkey, clipboard, bare
  ticket numbers); detail panel with notes and the ticket's Intraservice comments; the «Поиск заявок» window (any tickets by
  any filters, preview, copy, export — now also **all tickets the account can read**; Enter in the board's search box opens it); import of my open tickets; F5 refresh with an offer to move closed ones to «Готово»; API errors carry the server's
  own response; data next to the exe. Read-only towards Intraservice.
- **Claude via the clipboard (0.6.0):** the user has claude.ai **Pro only — no API key, ever**. Claude asks for data with a
  block of `TB …` lines, the user clicks Copy, TicketBoard answers into the clipboard, the user pastes. Off by default:
  Settings → Claude (+ «Скопировать инструкцию для Claude» for the claude.ai project). The 0.5.0 API-key chat page is gone.
- Confirmations and reports use the app's own dialog (`AskWindow`, 0.5.0) instead of the system MessageBox.
- **Auto-sync (0.7.0):** every 5 min (setting, 0 = off) the tray does what import and F5 do, without dialogs: new
  assignments → «Входящие» + notification, statuses → cards, closed → notification whose click asks the F5 question
  (once, when the status turns closed — also while the PC was off); the board title keeps counting closed cards not
  yet in «Готово». A new server URL or login restarts it as a first run.
  Adds only assignments made after its first run; never re-adds a card the user deleted (`AutoSyncSkipIds`).
- **Who's on the ticket (0.8.0):** the panel shows «Инициатор» and «Исполнители» (+ группа), refreshed by every sync;
  the relay's `TB ticket` includes them. The user asked for «Исполнители».
- **Unread comments (0.8.0):** auto-sync re-reads the comments of tickets whose `Changed` moved; comments by others
  after the last one the user saw light a badge on the card and raise a notification (click → the ticket). Seen = shown
  in the open panel of the active board window, or the user's own reply.
- **Ticket lifecycle (0.9.0):** a card in «Готово» whose ticket comes back into my open list (reopened, or given back to
  me) returns to «Входящие» with a notification; a ticket that leaves my list while still open → «больше не на вас»
  (card stays). Driven by `Ticket.AssignedToMe` + `AutoSyncRules.Track`; the account this memory belongs to is
  `AutoSyncAccount` in settings.json (a URL/login change, even by hand between runs, restarts it silently). The panel
  also shows the requester's phone and email under «Инициатор».
- **Export for the knowledge base (0.10.0):** the user is building a personal knowledge base (Obsidian vault in a private
  GitHub repo) to help solve tickets. One Markdown file per ticket (YAML properties, description, the whole conversation
  oldest-first) in `<folder>/tickets` + `_index.md`. Incremental: unchanged tickets are skipped without requests.
  Contacts are never exported. `Services/KnowledgeExport.cs`. 0.11.0: service, type, categories and group come from each
  changed ticket's card (`api/task/{id}`; the live list rows don't carry them), format 2.
- **Search any tickets (0.12.0):** the user expects read-only access to all tickets soon and asked for full search + download
  (2026-10-03). Window «Поиск заявок» (toolbar button, tray, Enter in the board's search box — the old search and export
  windows are gone): conditions (words, «я»/name of executor, requester name, status any/closed/open/one, service with
  children, task type, created/changed/closed periods, saved web filter, include archived/inactive services) → list of 50
  with «ещё» → preview of the exact Markdown an agent gets → «Копировать» (clipboard, ≤ 30 tickets) or files (found or
  selected, into the knowledge folder). Parameter names are from `IntraService_API_v5_51.pdf` pp. 14-20 (the user supplied
  the PDF 2026-10-03). Conditions are remembered in `settings.json` (`LastSearch`; the old `LastExport` is ignored).
  `Services/TaskQuery.cs`, `TicketSearch.cs`, `ViewModels/SearchViewModel.cs`. Not in the window, by decision: executor
  group (the API lists groups only per service), categories, priorities (the company doesn't fill them) — a saved filter
  from the web UI covers all of those.
- **Export of everything (0.13.0):** the user got read-only rights to all tickets specifically for a mass export and asked
  whether the program lets him pick tickets he isn't executor of (2026-10-07). Search always did (no conditions = every
  ticket the account sees); the export did not (cap 2000, 11 list pages, whole list in memory, one flat folder, one huge
  index). Now «Не больше, заявок» **0 = all**, no ceiling: list pages of 200 sorted `Created asc, Id asc` are exported page
  by page (memory = a page + file names), files go to `tickets/<yyyy-MM>/` with an index per month and one in the root, the
  old flat folder moves itself, a run of ≥ 2000 asks first, progress shows «Выгружено X из N · осталось ~…». Stop / crash /
  PC asleep → the next run with the same conditions skips what is current (that is the whole resume mechanism); failed
  requests are retried (2, 5, 15 s) and the run trips on 401, 30 network failures in a row, 25 refusals with no success,
  10 write failures in a row. A list page has 60 s instead of 10 (per-request timeouts now). Read the why in HISTORY.
- **Export of «my tickets» on the live server (2026-10-09) → 0.13.2:** the user saw «Найдено: 260», «По отбору — 259: новых
  файлов 259 … Список закончился раньше, чем обещал сервер (259 из 260)», and only 245 files on disk (also in a fresh
  Downloads folder). Code can't lose files in a fresh folder (unique names, no deletes), so the 14 are most likely removed
  after writing — antivirus quarantine is the suspect, unconfirmed. 0.13.2: every written file is checked a page later and
  at the end (after a 3 s wait), the summary names the vanished ones; a second list pass (Changed desc, only unseen
  tickets exported) runs when the first saw repeats at page boundaries, fell short of an exact count, or the count is
  «1 000+» (always then: a shift can't be seen otherwise). The missing 260th is either a boundary loss (fixed by the
  pass) or an inflated count (now said so).
- **First live run of the search window (2026-10-08) → 0.13.1:** the user reported «ошибка сервера (HTTP 400):
  {"errors":{"count":["The value 'all' is not valid."]},…}» on «Найти» and an empty «Сервис» list. The live server is an
  ASP.NET Core build that binds `count` as a bool (the PDF's `count=all` is refused). 0.13.1: the search uses the default
  count — a total of exactly 1000 (the doc's ceiling) shows as «1 000+», and the export button, its question and the
  progress don't invent a number then («Выгружено X · ~N в минуту»); export pages after the first ask `count=false` and go
  by `HasNextPage` (a 400 on that repeats the page with the count). Services: the full list refused **or empty** → the ones
  the user is assigned to → the services of the 1000 latest tickets (a transient error or 401 retries at the next open
  instead); the note under «Сервис» says which list it is and why (the actual reason on the user's server is still
  unknown); other lists' failures now show at the top of the conditions. An export whose list ends exactly at the counting
  ceiling without the server ever sending `HasNextPage` is reported unfinished with a note (likely cut by the server).
  `FakeIntraservice` refuses `count=all` like the live server.
- **Requester reply (0.11.0):** a new unread comment by the ticket's requester (matched by name) moves a «Ждёт ответа»
  card back to «В работе» with an «Ответ инициатора» notification — the user asked for it (2026-10-02). Not for closed
  or no-longer-mine tickets; a colleague's or the system's comment only lights the badge; a reply already read in the
  panel leaves the card where it is.
- **Verified by the user against the live server:** credentials, ticket title and status by number, comments
  (`api/tasklifetime`), import of my tickets and F5 refresh (0.6.0, 2026-09-24); 0.7.0 runs in the user's daily work
  (2026-09-26, no details yet). The 0.10.0 export runs on the live server (2026-10-02, sample: closed #692784 with 12
  lifetime records): list rows carry `Creator`, `Executors`, `Created`, `Changed`, `ResolutionDateFact`, `Description`;
  lifetime records — author, status changes and comments, oldest-first order right. The user's raw `api/task/692784`
  response (2026-10-02) confirmed the card's shape and names: `ServiceName`, `Type` (not `TypeName`), `Categories`,
  `ExecutorGroup`, `ResolutionDateFact`, `Changed`, `StatusName` — sample in `HttpIntraserviceClient.SelfCheck`
  (values replaced). Everything else under Open work below is built and compiled but not yet seen running.
  **Not confirmed against the live server:** `EditorId` (lifetime) — from the doc. For the export also: `search`
  combined with `ExecutorIds`/`StatusIds` in one query, `page=` on `api/tasklifetime` (the sample fit on one page).
  **0.12.0, all from the doc and unseen live:** the new list conditions (`CreatorIds`, `ServiceIds`, `TypeIds`, the date
  ones — sent as `yyyy-MM-dd HH:mm`, the doc's example format; a wrong format shows as the window's «сервер не применил
  условие по дате» warning, and the export drops such rows), ~~`count=all`~~ (refused live, 0.13.1), `include=status,service` and the
  `Services` block of a list (service names in the results), `archive=true&inactive=true`, `filterid` together with an
  explicit `fields=` list, and the reference lists `api/service`, `api/tasktype`, `api/filter?resource=task`,
  `api/user?search=` (response wrappers are guessed and tolerated: bare array, `{"Users": […]}`, `{"UserList": {…}}`).
- **Verification available to agents:** local `dotnet build` and `TicketBoard.SelfCheck` (every parser assert, and the
  Claude relay, the export, the search window and — since 2026-10-09 — the board's import, F5 and auto-sync passes with
  their limits, the card and panel by hand (quick capture, ⟳, comments, notes, filters, the actions behind the keys), the
  ticket store (backups, corrupt file, the file's field names) and the settings form end to end against a
  fake Intraservice on loopback, with the real view models) — see `docs/map/selfcheck.md`. CI builds on Windows and
  publishes releases. The WPF UI, the tray, notifications and their clicks, timers and the clipboard listener can only be
  checked by the user on Windows.

## Open work

- [ ] **1.18.0 на рабочем ПК** — 1и, две минуты. (1) «Ответить…» → «Проверьте»: в поле приветствие, верное имя и фраза; ещё раз — ничего не добавилось; закрыть, не отправляя. (2) «Настройки» → «Запись в Интрасервис» → «Фразы для ответа»: поправить строку, сохранить — кнопка в форме новая. **Прислать:** какие фразы лишние и каких не хватает.
- [ ] **1.17.0 на рабочем ПК** — 1з, пять минут. (1) `V` или «По ходу»: в «Мой ход» — правда те, где отвечать вам? Лишняя или пропущенная — номер заявки. (2) Перетащить карточку из «Мой ход» в «Ждём» и обратно; в «Молчат» не берёт. (3) Карточка → «Ход» → «Вернуться…» → завтра: встала в «Ждём» последней,
  на карточке «ждём до …»; назавтра утром — уведомление, щелчок открывает карточку, она первая в «Мой ход». (4) «Напомнить» под «Ходом» (если ответы включены): в форме фраза с именем; закрыть, не отправляя. **Прислать:** что не так, снимок окна и `errors.log`.
- [ ] **1.16.0 на рабочем ПК** — 1ж, пять минут, лучше с учётной записью только на чтение. (1) «Настройки» → «Маркировка»: адрес, логин, пароль, «Проверить» — «Адрес и пароль верны…». (2) Карточка с номером заказа: раздел «Маркировка», «Спросить», ответ под номером и заметкой. Сверить числа с Postman: артикулы, упаковки, коды.
  (3) Заказ, которого нет: слова сервера. (4) Заявка с упаковкой или кодом, о которых известно, есть ли они в заказе: «есть» / «нет» верны. **Прислать:** что разошлось с Postman (без самих кодов) и `errors.log`.
- [ ] **1.15.0 на рабочем ПК** — 1е, пять минут. (1) `Win+Shift+S`, открыть карточку, `Ctrl+V`: над полем «скриншот … — в заметках», щелчок по нему открывает картинку. (2) Перетащить из Проводника `.msg` и ещё файл: подсказка с номером заявки, одна заметка с двумя именами. (3) Через несколько секунд в файле заявки
  (`tickets/…`, «Мои заметки») — картинка и ссылки; после автообновления `Ctrl+K` находит заявку по слову из письма. (4) Удалить заметку: спросит, файлы из `files/…` уйдут. (5) Скопировать текст письма в Outlook и вставить в поле: строки целы. **Прислать:** что не так и `errors.log`.
- [ ] **1.14.0 на рабочем ПК — первая настоящая запись, вместе с пользователем** — 1д. Тестовая заявка, где видят только свои. (1) «Настройки» → «Запись в Интрасервис» → «Отвечать в заявки из программы». (2) «Ответить…»: название, статус и записи — как в Интрасервисе; в списке
  статусов — те, что даёт сам Интрасервис (права `usertaskrights` живьём не видели). (3) Ответ «только сотрудники», без статуса: в заявке одна запись, помечена внутренней, переводы строк на месте. (4) Ответ заявителю со статусом: одна запись, статус сменился, карточка встала в колонку. (5) Пока форма
  открыта, написать в заявку из браузера и нажать «Отправить»: не ушло, новое показано. **Прислать:** снимок заявки в Интрасервисе и `errors.log`.
- [ ] **1.13.0 на рабочем ПК** — 1г, пять минут. (1) Через минуту-две на карточках «ждём: …» у заявок, где агент назвал ход; «Мой ход · N» — нажать, `Esc`. (2) Написать заметку на карточке; секунд через десять
  она в файле заявки (`tickets/…`), раздел «Мои заметки»; удалить — раздела нет. (3) Окно «База знаний» с выключенным «В GitHub — сами»: плитка говорит, всё ли отправлено. (4) `Tab` в вопросе «Удалить заявку?».
  **Прислать:** номера, где отметка неверна.
- [ ] **1.2.0 на рабочем ПК** — 0ц. (1) «Поиск заявок»: строки, линии и фишки не пропадают под мышью и при прокрутке, на
  своём масштабе экрана. (2) `исп: я статус: открытые принтер` + Enter — две фишки и слово; × на фишке — новый поиск;
  номер заявки + Enter — сама заявка. (3) «Мои открытые», «Запомнить этот поиск», перезапуск — он на месте. (4) Галочки:
  щелчок по строке их не трогает, пробел и Shift отмечают; «В базу знаний» и «На доску» — по отмеченным. (5) Вкладка
  «Вложения» — открыть и сохранить. (6) «Сменить…» — выбор папки. **Прислать:** снимок окна, если что-то выглядит не так.
- [ ] **1.3.0 на рабочем ПК** — 0ч. (1) Доска: значки, подсказки под мышью, линии и рамки на своём масштабе экрана; окно помещается над
  панелью задач. (2) Мышью: карточка — между двумя другими в чужой и в своей колонке, видна линия; длинная колонка у края едет сама.
  (3) Сразу после запуска `↓` выбирает карточку; `↑` `↓` `Home` `End`, `Esc`, `Enter` под вопросом. (4) Панель: приоритет цветом, вложения,
  ⟳ и глаз; окно уже 1100 — панель поверх доски, щелчок рядом закрывает. (5) Выделить слово в переписке и дождаться автообновления —
  выделение на месте. (6) «Настройки», внизу — версия 1.3.0 и цифры. **Прислать:** снимок доски, если что-то выглядит не так.
- [ ] **1.4.0 на рабочем ПК** — 0ш. (1) `Ctrl+K` с доски и из поля, на русской раскладке; `Esc` — и доска слышит клавиши. (2) Слово: карточки
  сразу, заявки Интрасервиса — следом; `принтер исп: я статус: закрытые`, `Tab` дописывает. (3) Номер и сразу `Enter` — заявка в окне
  поиска. (4) `Ctrl+B`, `Ctrl+E`, `Ctrl+Enter`, `Ctrl+O` на найденной. (5) Строки и линии на своём масштабе экрана не пропадают, пока
  печатаешь и ходишь стрелками. **Прислать:** снимок, если что-то выглядит не так, и не слишком ли часто или редко ищет.
- [ ] **1.5.0 на рабочем ПК** — 0щ. (1) «База знаний» — кнопкой-цилиндром, из трея, щелчком по строке о базе в окне поиска; линии и строки
  не пропадают под мышью и при прокрутке на своём масштабе экрана. (2) Числа плиток похожи на правду (сколько заявок, когда отправляли).
  (3) `F5` — «Обновляю…», потом строки в журнале. (4) «Отправить в GitHub сейчас» — без чёрного окна консоли; коммит на GitHub появился.
  (5) Галочка внизу — то же в «Настройках», и наоборот. (6) Щелчок по строке — карточка на доске, доска вышла вперёд. **Прислать:** снимок окна
  и что в жёлтой полосе, если она есть.
- [ ] **1.6.0 на рабочем ПК** — 0ы. (1) Открыть 10–20 своих заявок, про которые помните похожие: в «Похожие решённые» первая — та ли? Записать номер,
  что ждали и что показано — по ним подбираются числа в `rust/src/similar.rs` (сейчас они подобраны по выдуманному образцу
  `rust/tests/similar/`). (2) Сколько ждать после щелчка по карточке, если база на сетевом диске. (3) Раскрыть строку: ответ, комментарии,
  «В окне поиска», «В браузере». **Прислать:** номера неудачных и снимок раздела.
- [x] **Мера 1.12.0: читаются ли настоящие снимки** — 1в, 2026-12-28: да. 36 случайных снимков из разных заявок (не только с ошибками: 29 экранов, 7 фотографий), слова выписаны глазами
  до чтения распознанного: оба слова главной строки нашлись у **32 из 36** (экраны — 27 из 29, фото — 5 из 7) при пороге 24 из 30 — оставлено как есть. Коды и номера дословно — 22 из 36:
  искать по номеру со снимка ненадёжно; сведение похожих букв (латинская K — русская К, O — 0) дало бы только 25. Прочитано 1 888 снимков, из них без текста 61, сбоев чтения 0.
- [ ] **1.12.0 на рабочем ПК** — 1б; 2026-12-28 подтверждено: запускается, версия и время на месте, снимки прочитаны все. Но слово «снимки» пользователь не понял и строку на плитке не заметил: в окнах писать «скриншоты». Осталось (2) и (3). (1) Окно «База знаний», плитка «В базе»: «снимки: N из M», растёт с каждым заходом. «Снимки не читаются» — там же написано, что поставить. (2)
  `Ctrl+K`, слово, которое было только на скриншоте: заявка находится, «слова на снимке», текст внизу просмотра. (3) Не тормозит ли компьютер, пока идёт заход (первые час-два). (4) Сказать агенту базы о
  папке `texts/` — текст в `docs/HISTORY.md` § 1.12.0.
- [ ] **1.11.0 на рабочем ПК** — 1а; 2026-12-28: отметки и число есть, верны ли они — не сверено. (1) Через минуту-другую после запуска на карточках «молчат N д»: сверить две-три с перепиской — после вас правда никто не писал?
  Пропущенные и лишние — номерами. (2) «Молчат · N» в верхней панели: нажать, поискать, перетащить карточку, `Esc`. (3) Открыть молчащую, где только что ответили: отметка уходит сразу. (4)
  Полосы «Вышла версия…» сейчас быть не должно; когда выйдет 1.12.0 — появится сама через минуту после запуска. Не появилась — строка о GitHub в `errors.log`.
- [ ] **1.10.0 на рабочем ПК** — 0я. После первого захода открыть `OPEN.md`: (1) «Ход за нами» — это правда они? Лишняя или пропущенная — номер заявки. (2) Своё последнее слово —
  «ваше». (3) У заявки с `answers/<номер>.md` — ссылка «разбор». (4) Второй заход без новостей не делает коммита. (5) Сказать агенту: «посмотри OPEN.md, начни с тех, где ход за нами».
- [ ] **1.9.0 на рабочем ПК** — 0ю. (1) Карточка заявки, у которой в базе есть `answers/<номер>.md`: «Разбор заявки» над «Похожими», щелчок — весь текст; таблицы и
  списки читаются. (2) 10–20 своих заявок: статья по теме — та? Лишние — номер заявки и название статьи. (3) «Спросить базу знаний» → агент кладёт ответ в `answers/` →
  Obsidian Git подтянул → на открытой карточке он появился сам. (4) «Похожие решённые»: у закрытых «заявка актуальна?» показано дело. (5) После первого захода в
  `tickets.csv` есть колонка `solution`, в `.gitignore` — `base-index.tsv*`. **Прислать:** снимок раздела и сколько секунд он появлялся.
- [ ] **1.8.0 на рабочем ПК** — 0э. (1) `Ctrl+K`, слово из старой закрытой заявки: сколько шло «читаю впервые» и сколько заявок в базе; второй раз — сразу ли. (2) Найти 5–10
  заявок, про которые помните только слова из переписки: нашлась ли, какой по счёту. (3) «ещё N в базе», просмотр с перепиской, прокрутка; `Enter`, `Ctrl+O`. (4) Выключить VPN: группа
  на месте, `Enter` открывает файл — в чём? (5) Размер `base-index.tsv`. **Прислать:** слова, по которым не нашлось, и снимок списка.
- [ ] **1.7.0 на рабочем ПК** — 0ь. (1) «Настройки» → снять «Работать с Интрасервисом», сохранить: на доске «+ Задача», в меню трея нет импорта, обновления статусов
  и поиска, в заголовке только «Заявки». (2) Быстрое добавление: «Позвонить 702180» — просто название. (3) Поставить галочку обратно: кнопки, переписка и
  автообновление на месте, пароль вводить не пришлось. (4) «Названия колонок»: свои слова — в шапке, в меню карточки, в уведомлении. **Прислать:** что мешает
  работать без Интрасервиса, чего не хватает (сроки? повторы?), и снимок, если что-то выглядит не так.
- [ ] **C#: повтор записи занятого файла не проверен** (найдено мутантами 4.2): `KnowledgeExport.WriteAtomic` повторяет
  запись временного и подмену после пауз `WriteRetryDelays`, но самопроверка ни разу не проходит по этой ветке (на
  Linux занятый файл не устроить). У Rust — шов `write_atomic_with` и шесть проверок; C# — тот же шов (запись и подмена
  делегатами) и те же шесть случаев.
- [ ] **C#: невидимые знаки вне BMP в именах вложений** (найдено сверкой 4.1): `Attachments.Visible` проверяет единицы
  UTF-16, и знаки-теги U+E0000… (невидимы человеку, читаемы агентом) остаются в «Вложениях» текста и в имени файла.
  Прототип их вырезает. Починить в C# отдельной правкой (проверка + `char.ConvertToUtf32` по парам).
- [ ] **C#: переадресация на кривой `Location` роняет выгрузку** (найдено таблицей `redirect-path`, 4.4): ответ 302 с
  `Location: https:/x` — HttpClient бросает `UriFormatException` из `DownloadFileAsync` (ловятся только
  `HttpRequestException`, `IOException` и отмена), и она уходит выше `DownloadAsync`. Живой сервер так не отвечает;
  починить отдельной правкой: ловить и её — «сервер переадресовал запрос файла на непонятный адрес».
- [ ] **0.26.0 на рабочем ПК (TicketBoard.exe)** — 0м. Окно поиска: «часть названия» над «Сервис» — набрать «солярис»
  или «маркировка»: в списке он и его родители, выбрать щелчком; «Исполнитель» — «Романов Роман Сергеевич» (или
  «Романов»): над списком «… (по заявкам — справочник сотрудников закрыт)», поиск идёт. Не нашёлся — текст скажет,
  сколько заявок просмотрено и что сделать. **Прислать:** текст над списком; если что-то не так — строки errors.log.
  Нигде не проверено: принимает ли живой сервер `fields=Id,Creator,CreatorId,Executors,ExecutorIds,Observers,
  ObserverIds` (не примет — текст «заявки не прочитались» с ответом сервера); порядок имён и номеров у двух исполнителей.
- [ ] **Поиск человека по заявкам — отложено с итоговой проверки 0.26.0:** «Я» у исполнителя не сужает запрос людей
  (при «Я» и заявителе по фамилии смотрятся последние 1000 заявок всех, а не мои); страница людей читается на каждую
  роль заново (три фамилии — три одинаковых запроса); с сохранённым фильтром запрос людей просит его поля (с описаниями).
- [ ] **0.26.1 на рабочем ПК (TicketBoard.exe)** — 0о. (1) Закрыть программу, `tickets.json` переименовать в
  `tickets.json.bak`, создать на его месте папку `tickets.json`, запустить: окно «tickets.json — папка, а не файл: …»,
  после «ОК» программа закрыта (в диспетчере задач её нет). Убрать папку, вернуть файл — запуск обычный. (2) Ссылки:
  «открыть ссылку» карточки, двойной щелчок в окне поиска / «Открыть в браузере» — заявка в браузере. (3) Поиск по
  доске: набор сужает карточки, как раньше. (4) Вложение из панели открывается и сохраняется. **Прислать:** снимок окна
  из (1); что не так в (2)–(4) — строки errors.log.
- [ ] **Rust: клавиша принимает меньше названий, чем C#** (найдено тестировщиком А2-1, 2026-12-06): `hotkey::parse`
  не знает 115 из 202 названий WPF `Key` (Escape, Back, Pause, CapsLock, PrintScreen, LWin/RWin, Num*-операции,
  NumLock, Scroll, Left/Right Shift/Ctrl/Alt, Browser*/Volume*/Media*/Launch*, все Oem*, Ime*, и числа — «65» = A);
  хоткей вроде Ctrl+Escape или Ctrl+OemTilde из settings.json C# — в Rust «Не понял хоткей». Расширить вместе с тем,
  что умеет `global_hotkey` (`Code`) — раунд В. Регулярка ссылки (`regex-lite`) не знает lookaround, обратных ссылок,
  `\p{…}` — сознательное отличие (ponytail в `link.rs`).
- [ ] **Rust: обратная косая в адресе Интрасервиса** (рецензия раунда А2, 2026-12-06): .NET для http(s) превращает
  `\` в `/` и принимает `https://host\hd`; форма Rust такой адрес отвергает, а `https:\\host` форма пропускает, но
  `has_api` (проверка начала строки) считает API выключенным. Редко; выровнять таблицей сверки (`settings-form-url` +
  строки с `\`) и одним правилом для формы и клиента.
- [ ] **Rust: проверки окна поиска ждут «очередь окна выросла»** (найдено при разборе неустойчивой проверки А2,
  2026-12-07): `finder_copy.rs` (~534, «поздние ответы») и `finder_export.rs` (`queued`) считают задачи в очереди окна —
  чужая задача там не роняет проверку, но может пропустить её раньше ответа (проверка «ничего не сделал» станет пустой).
  Ждать по признаку самого ответа, как `settings_apply` (`auto_sync_running`, `auto_export_running`): там такое ожидание
  уже прятало мутанта. То же ожидание ещё в `autosync_app.rs` (~1350) и `settings_window.rs` (~612, ~638) — там поздний
  ответ роняет проверку, а не делает её пустой (риск неустойчивости, не слепоты).
- [ ] **Отложено с рефакторинга 0.26.1** (`docs/HISTORY.md`, 2026-12-05): `Breaker` в выгрузке прототипа (счётчики
  сбоев одним значением) и общий `next_page` в `walk_found`; виртуальные часы окна в проверках; слияние 39 тестовых
  файлов. Слой 6 (запись в прототипе) не нужен сейчас (пользователь, 2026-12-06): если вернёмся — первой карточкой
  решения записи C# чистыми функциями, чтобы их проверки стали таблицами сверки.
- [ ] **Прототип на Rust** (`rust-0.19.0`, пре-релиз; слои 3, 4.1–4.5 и 5 — шапка, поиск по доске, окно поиска, его
  справочники, текст заявки для агента, файлы базы знаний, выгрузка найденного и таблица, вложения, автовыгрузка,
  автообновление доски) — на рабочем ПК.
  0х. 1.0 (переход). (1) Скопировать папку программы. Закрыть TicketBoard.exe 0.26.1 (трей → «Выход»), переименовать его в
     `TicketBoard-cs.exe`, положить новый `TicketBoard.exe` из v1.0.0 рядом. (2) Запустить: доска та же, заголовок окна
     «Заявки», в трее значок с числом; «Настройки» — адрес, логин и пароль на месте (пароль не просит заново).
     (3) Перезагрузить Windows (если автозапуск включён): программа стартует в трее. (4) Пункты 0ф — если ещё не
     проверены. **Прислать:** что не так; если не запустилась — текст окна ошибки и строки errors.log.
  0ф. 0.19.0 (трей, клавиши, быстрое добавление, окно поиска). (1) Трей: значок с числом «Входящих» (переносите
     карточки — число меняется; больше 9 — «9+»); лимит «В работе» 1 и две карточки там — оранжевая точка; подсказка
     «Заявки — входящих: N»; светлая и тёмная панель задач — глиф виден на обеих (переключить тему Windows). (2) Доска:
     Ctrl+F — в поиске; Esc в поле названия панели — панель остаётся; Esc ещё раз — закрылась; ещё раз — выбор снят; ↗ у
     карточки — её заявка в браузере; удалить все карточки (или новая папка) — «Заявок пока нет», «Добавить заявку».
     (3) Хоткей: открыл быстрое добавление, ещё раз — спрятал. (4) Окно поиска: найти много заявок — список
     прокручивается колесом и полосой; щёлкнуть строку, ↓↓↓ — выбор едет, список прокручивается за ним, просмотр
     появляется, когда остановились; Shift+↓, Ctrl+A, Home/End; двойной щелчок по строке — браузер. **Прислать:** снимок
     значка трея крупно (если цифра не читается), что не так в (2)–(4).
  0у. 0.18.0 (переписка, база знаний). (1) Заявка с комментариями: «Переписка» строками — время, автор, «внутр.» у
     внутренних, чип статуса там, где он сменился; «Показать все события (N)» показывает смены статуса без текста и
     остаётся включённым на другой карточке; «⟳ Обновить переписку» — новый комментарий из Интрасервиса появился сразу.
     (2) «В базу знаний» — строка «в базе знаний: tickets/…»; файл в папке базы; второй раз — «уже свежая»; пока окно
     поиска выгружает — «сейчас пишет другая выгрузка…». (3) «Спросить базу знаний» — «запрос агенту в буфере (N знаков)»;
     вставить в Блокнот: ссылка, где файл в базе, текст заявки между <ticket> и </ticket>; пароль в названии скрыт;
     скопировать что-то во время подготовки (большая заявка) — «скопировали другое — нажмите ещё раз». (4) Заметки: число,
     приписка, поле внизу панели. **Прислать:** что не так; строки errors.log, если есть.
  0т. 0.17.0 (вложения, меню карточки). (1) Открыть заявку с вложениями: раздел «Вложения» с числом, у файлов через
     секунду — размеры. (2) «Открыть» у .pdf или .png — открылся своей программой; второй раз — сразу; у .exe/.bat/.html
     — Проводник с выделенным файлом, в строке «такие файлы Windows запускает…». (3) «Сохранить…» — окно «Сохранить
     вложение» с именем файла, поверх доски; сохранить на диск C: — «сохранено: путь»; свойства файла — «Разблокировать»
     (пометка «из интернета»); на флешку FAT — «(без пометки «из интернета»…)»; сохранить поверх — Windows спросит о
     замене. (4) Правая кнопка по карточке: карточка выбрана, панель открыта, меню TicketBoard.exe; «Копировать ссылку»
     — вставить в Блокнот; «В работу» — карточка переехала; «Удалить» — тот же вопрос, что по Delete. (5) Длинное имя
     файла переносится, кнопки не уезжают. **Прислать:** что не так; строки errors.log, если есть.
  0с. 0.16.0 (настройки, трей, автозапуск). TicketBoard.exe закрыт. (1) Кнопка «Настройки» на доске: поля те же, что
     в настройках TicketBoard.exe; «Лимит "В работе"» поменять и «Сохранить» — подпись колонки сразу другая; набрать в
     лимит букву — ошибка под полем, «Сохранить» отказывает; «Проверить подключение» — «Подключение есть». (2) В поле
     пароля набрать что-нибудь, выделить, Ctrl+C и правая кнопка — в буфер не попало (вставить в Блокнот); «Отмена».
     Тёмная тема Windows: кнопки окна тёмные. (3) Поменять клавишу быстрого добавления (например Ctrl+Alt+N) и
     сохранить — новая работает сразу, старая нет; в меню трея «Быстрое добавление» — с новой клавишей. (4) Меню трея:
     все пункты TicketBoard.exe; «Открыть папку с данными» — Проводник; «Запускать вместе с Windows» — галочка;
     выйти из Windows и войти — программа в трее, окна нет; галочку снять (и проверить: после щелчка она та же, что в
     реестре). (5) Доску спрятать (крестик), в трее «Импорт моих заявок» — доска появляется с итогом. (6) Окно поиска:
     условия и папка выгрузки после перезапуска те же; «Выбрать…» — окно выбора папки. **Прислать:** что не так;
     строки errors.log, если есть.
  0р. 0.15.0 (свои файлы). Перед проверкой — копия папки программы (там `settings.json`, `tickets.json`). (1) Закрыть
     TicketBoard.exe, запустить прототип: доска и настройки те же; в папке нет `autosync-rs.json` и `autoexport-rs.json`
     (переехали в `settings.json`), в `settings.json` появились `AutoSyncAccount` и отметка выгрузки (`AutoExportSince`),
     а пароль, `LastSearch` и выключатели записи на месте — запустить TicketBoard.exe: он подключается, как раньше.
     (2) Свернуть окно доски в трей (крестик) и показать снова (значок или клавиша) — всё нарисовано сразу, без
     наведения; то же с окном поиска и быстрого добавления. (3) Запустить прототип второй раз — ничего не появляется
     (тихий выход). (4) Закрыть прототип, в копии папки испортить `tickets.json` (стереть `]` в конце) и запустить
     оттуда — доска пустая, рядом `tickets.json.corrupt-…` со старым содержимым. **Прислать:** что не так; строки
     errors.log, если есть.
  0п. 0.14.1 (рефакторинг, поведение то же): окно поиска — щелчок, Ctrl, Shift, «+ На доску», «Показать ещё» на 100+
     строках работают как раньше и быстро; прокрутка списка на масштабе 125 % — без следов-линий между строками.
     Доска: стрелки, «в колонку» и перетаскивание переносят карточку; ⟳ у одной карточки, выбрать другую — у неё под
     ⟳ пусто. Выгрузка в базу знаний второй раз — «без изменений». **Прислать:** снимок списка при прокрутке, если
     видны линии.
  0н. 0.14.0: то же, что 0м, в окне поиска прототипа («Поиск заявок»): «часть названия» и исполнитель по фамилии.
  0л. 0.13.0: TicketBoard.exe закрыт, в его настройках «Автообновление, мин» не 0. Запустить прототип: через 15 с в
     заголовке «обновлено ЧЧ:ММ». Назначить на себя новую заявку в Интрасервисе — за период она сверху «Входящих», над
     треем всплывает «Новая заявка …»; щелчок по нему — окно на экране, карточка выбрана, панель открыта. Закрыть заявку
     в Интрасервисе — уведомление и «закрыты в Интрасервисе: 1 — F5» в заголовке; щелчок — вопрос F5. Комментарий коллеги
     — значок на карточке и уведомление; выбрать карточку и нажать любую клавишу — значок гаснет. Удалить карточку с
     номером — следующий заход её не возвращает; рядом с exe — `autosync-rs.json`. Двойной щелчок по карточке со
     ссылкой — заявка в браузере. **Прислать:** снимок уведомления и заголовка, строки «Автообновление: …» из
     errors.log, если есть; не всплыло уведомление — строку о нём из errors.log.
  0к. 0.12.0: в TicketBoard.exe включить «Автовыгрузка закрытых» («мои закрытые»), папка — пустая тестовая; закрыть его и
     запустить прототип. Через полминуты — подсказка значка в трее: «база знаний: …, выгружено N» или «новых нет»; в
     папке — ваши заявки, закрытые за неделю; рядом с exe — `autoexport-rs.json`. Закрыть заявку в Интрасервисе — через
     период автообновления она в папке. Выключить автовыгрузку в TicketBoard.exe, запустить прототип — файл
     `autoexport-rs.json` удалён. **Прислать:** снимок подсказки трея, строки «Автовыгрузка: …» из errors.log, если есть.
  0и. 0.11.0: настройки TicketBoard.exe → «Вложения в базу знаний» — «моих заявок»; в прототипе поиск на 10–20 заявок с
     вложениями (картинки, документы, хотя бы одно с русским именем), «Выгрузить найденные» в пустую тестовую папку:
     файлы в `files/<месяц>/<заявка>/` открываются, в файле заявки — ссылки на них; итог — «Вложения: скачано N (…)» и
     «Вложения в базе: …». Ещё раз — «без изменений», ничего не качается. TicketBoard.exe той же кнопкой в ту же папку —
     вложения не качает снова. Удалить один файл вложения руками — следующая выгрузка прототипа скачивает только его.
     «Остановить» посреди большого файла — в папке нет `.tmp`. Если есть вложение от 50 МБ — оно в `files-lfs/`, в
     `.gitattributes` строка `files-lfs/**`. **Прислать:** итог выгрузки, снимок папки `files/` одной заявки, итог
     TicketBoard.exe на той же папке.
  0з. 0.10.0: «Выгрузить найденные» — поиск на 20–50 заявок, «Не больше» 0, в пустую тестовую папку; ещё раз — «без
     изменений»; TicketBoard.exe той же кнопкой в ту же папку — «без изменений», `tickets.csv` не переписан (время
     файла то же). `tickets.csv` в Excel — строки, русские буквы, колонки на месте; рядом `SCHEMA.md` и `CLAUDE.md`.
     Вопрос (поиск без условий): Enter — выгрузка, Esc и «Отмена» — «Выгрузка отменена.»; «Очистить» — в поле 500.
     Полоса прокрутки условий слева, когда над ними появляется строка о справочниках: не остаётся ли на ней тонкой
     полоски (на CI Windows так было в проверке перерисовки). **Прислать:** итог выгрузки и сколько минут шла, снимок
     вопроса, снимок полоски, если есть.
  0ж. 0.9.1: Ctrl+V, A, C, X, Z на русской раскладке — в поиске доски, в названии в панели, в поле папки окна поиска;
     при открытом TicketBoard.exe прототип не запускается — окно с текстом. Ctrl+щелчок по строкам: меняется ли число на
     «Выгрузить выбранные (N)»; если нет — навести на кнопку мышь: поменялось ли теперь. **Прислать:** снимок, если нет.
  0е. Файлы базы (0.9.0) — **проверено 2026-11-24**: выбор, «Копировать (N)», выгрузка в пустую папку, повтор и
     TicketBoard.exe на тех же файлах — «без изменений». Найденное — в rust-0.9.1 (`docs/HISTORY.md`, 2026-11-24);
     занятый файл — отложен пользователем. Для 0.9.1 **прислать:** какой путь был в поле папки при «The system cannot
     find the path specified» (текстом).
  0д. Текст для агента (0.8.0): окно поиска → щелчок по строке — справа текст заявки (свойства, описание, переписка);
     «Копировать» → вставить в Блокнот. То же в «Поиске заявок» TicketBoard.exe → «Копировать». **Прислать:** совпали ли
     тексты (кроме строки `exported:`); где разошлись — обе строки.
  0г. Справочники окна поиска (0.7.0): открыть окно кнопкой «Поиск заявок» — списки «Статус» (Любой, Закрытые, Открытые и
     статусы сервера), «Сервис», «Тип», «Сохранённый фильтр» заполнены; если что-то не загрузилось — строка «Не
     загрузились: …» сверху. Выбрать сервис с «С вложенными сервисами», «Найти» — заявки этого сервиса и вложенных; то же
     с типом и с сохранённым фильтром веб-интерфейса. **Прислать:** снимок окна с открытым списком сервисов и подпись под
     полем сервиса, если она есть.
  0в. Окно поиска (0.6.0): в поле поиска доски набрать слово и Enter — окно «Поиск в Интрасервисе» с этим словом, список
     сразу; «Показать ещё»; щелчок по строке — снизу описание и переписка; «+ На доску» — карточка наверху «Входящих»,
     строка стала «на доске»; ↗ — заявка в браузере. Кнопка «Поиск заявок» в шапке (или трей → «Поиск заявок…») —
     окно с «мои закрытые»; «Найти». Даты «с/по» (дд.мм.гггг), «Я» у наблюдателя, фамилия заявителя. **Прислать:** снимок
     окна и сколько секунд от Enter до списка — у прототипа и у TicketBoard.exe на тех же словах.
  0.4.0 проверен: F5, кнопки шапки, трей — работают. **Сначала копия папки** с `tickets.json`:
  0. **Прислать** снимок нижней строки сразу после запуска: «окно на экране через N мс (до main …, доска и окна …, окно …,
     трей и клавиша …, первый кадр …)» — у 0.4.0 было 4141 мс одним числом; второй запуск подряд — тоже.
  0б. Панель (0.5.1): длинное описание — целиком, без прокрутки внутри поля; название и ссылка без рамок (рамка — когда
     щёлкнули); на широком окне панель шире. Что ещё неудобно — снимком.
  0а. Шапка: поиск (`/` или «.» на русской раскладке; Esc — очистить), приоритет, «+ Заявка»; подпись «скрыты >7 д» в
     «Готово» — щелчок показывает старые; полоса прокрутки не ложится на карточки; длинное название в панели — в две
     строки. Что ещё режет глаз — снимком.
  1. Закрыть TicketBoard.exe (трей → «Выход»), положить `ticketboard-rs.exe` рядом, запустить: доска та же; в шапке —
     «пока открыт прототип, TicketBoard.exe не запустится». Внизу — цифры. **Прислать:** память и «окно на экране через …»
     и то же у TicketBoard.exe (Диспетчер задач, «Подробности»: «Рабочий набор», «Память (частный рабочий набор)»): с
     окном и в трее через минуту; запуск — первый после перезагрузки.
  2. Правки: перетащить карточку, ←/→, 1/2/3, название и описание в панели, заметка, удаление (Ctrl+Del — вопрос).
     «Выход» → запустить TicketBoard.exe: всё на месте, ничего не потерялось (в том числе поля, которых прототип не
     показывает — вложения, непрочитанные); `backups/` — копия за сегодня.
  3. Быстрое добавление: клавиша из настроек (Ctrl+Alt+Space) — окно поверх; ссылка из буфера уже в поле, название
     подтянулось; 1/2/3 — приоритет; Enter — карточка во «Входящих», панель открыта, поля с сервера. Щёлкнуть мимо окна —
     оно прячется.
  4. ⟳ в панели — статус, люди, сервис, переписка; ↗ — заявка в браузере. «Проверить подключение» — вы, закрытые статусы,
     мои открытые; **прислать** ответ с строкой «Сеть» (прокси Windows).
  5. TicketBoard.exe открыт → запустить прототип: «доска только для чтения», правки не принимаются, Ctrl+Alt+Shift+Space —
     показать доску. Прототип открыт → TicketBoard.exe не запускается (так задумано).
  6. Перетаскивание, прокрутка, размер окна, тёмная тема, масштаб 125/150 %: плавно ли, чёткий ли текст.
  7. «Импорт моих» (кнопка или трей): в шапке «Заявки — импорт…», итог «Добавлено: N, уже было: M»; новые — в конце
     «Входящих» с людьми и ссылкой; второй раз — «Добавлено: 0».
  8. F5 (клавиша, кнопка «Обновить статусы» или трей): в шапке «обновляю статусы…», итог; закрытые в Интрасервисе —
     вопрос со списком: «Оставить» — следующее F5 о них молчит; «Перенести» — наверх «Готово»; Esc — ничего не решено.
     **Прислать:** сколько карточек на доске и за сколько секунд прошло F5 у прототипа и у TicketBoard.exe.
  9. Старая карточка без людей и сервиса: щёлкнуть — через полсекунды в панели создатель и сервис, статус не тронут; та же
     карточка второй раз в течение двух минут не читается.
  10. Решить: переносим ли дальше (поиск, выгрузка, автообновление, запись) — и что важнее всего из цифр.

- [ ] **Не проверено на Windows и на живом сервере** (v0.25.0), статус при переносе карточки — **вместе**:
  1. Настройки → «Запись в Интрасервис»: пока «Предлагать сменить статус…» выключено, статусы не читаются (запроса нет).
     Включить — списки у колонок заполнились из Интрасервиса (или под ними сказано, почему нет). «Готово» → «Выполнена»
     (или как у вас называется), «Ждёт ответа» → «Ожидание ответа пользователя», «Сохранить»; открыть настройки снова —
     всё на месте.
  2. Тестовая заявка (своя): перетащить её карточку в «Готово» — окно: название, «Сейчас в Интрасервисе: …», последние
     комментарии, новый статус выбран, комментарий. «Только на доске» — карточка в «Готово», в Интрасервисе ничего.
  3. Перенести обратно и снова в «Готово», написать комментарий «тест TicketBoard», «Сменить статус». В браузере —
     статус и комментарий (публичный); на карточке — новый статус. **Прислать**, что видно в истории заявки, и
     `errors.log`, если в нём что-то появилось.
  4. «Ждёт ответа» на заявке, где «Ожидание ответа пользователя» требует комментарий: без комментария кнопка не нажимается.
  5. Перенести стрелкой `→` и выбором колонки в панели — окно тоже есть; перестановка внутри колонки — окна нет.
  6. Если в окне сказано «… недоступен — права не дают» или выбор пустой — прислать, что там: это первые живые права.
     Если окно с ошибкой «не изменён» — прислать текст.
  7. Вид окна: длинный комментарий, три записи переписки, узкий экран. `Esc` в открытом списке статусов закрывает список,
     а не окно; второй `Esc` — «Только на доске».

- [ ] **Не проверено на Windows и на живом сервере** (v0.24.0), комментарий из панели — **первая запись в Интрасервис,
  сделать вместе**:
  1. Без галочки панель как прежде: поля комментария нет.
  2. Настройки → «Запись в Интрасервис» → «Разрешить комментарии в заявки из панели» → «Сохранить». В панели над
     «Перепиской» — поле, «Внутренний» отмечен, кнопка «Отправить…».
  3. Тестовая заявка (своя, не заявителя): внутренний комментарий в две строки, «тест TicketBoard» → «Отправить…» →
     окно: номер, название, «Внутренний — увидят только сотрудники», текст → «Отправить». Под кнопкой «отправлено ДД.ММ в ЧЧ:ММ»,
     в «Переписке» — комментарий с плашкой «внутр.». В браузере: комментарий внутренний, обе строки на месте; в истории
     заявки — видно ли «TicketBoard». **Прислать**, что видно, и `errors.log`, если в нём что-то появилось.
  4. Пока открыто окно предпросмотра, написать в этой заявке комментарий в браузере → «Отправить» → «не отправлен:
     заявку изменили…». Если комментарий всё же ушёл — сказать: сервер `Changed` не проверяет.
  5. Пока пишете, ответить в этой заявке из браузера → «Отправить…» → «пока вы писали…», новая запись в переписке;
     нажать снова — уходит.
  6. «не отправлен» с непонятным текстом — прислать текст из-под кнопки.
  7. Вид: поле и кнопка в узкой панели; `Enter` в поле — новая строка (не закрывает панель).

- [ ] **Не проверено на Windows** (v0.23.0), «В базу знаний»:
  1. Открыть заявку в панели (лучше открытую, которой ещё нет в базе) → «В базу знаний»: под кнопками «в базе знаний:
     tickets/ГГГГ-ММ/<номер> — <название>.md»; файл открывается в Obsidian, переписка целиком; у вашей заявки — вложения в `files/`.
  2. Нажать ещё раз — «в базе знаний уже свежая: …».
  3. «Спросить базу знаний» — в запросе «В базе знаний: tickets/…»; заявка изменилась (новый комментарий) — там же
     «выгружена до последних изменений, свежий текст — ниже».
  4. Пока идёт выгрузка из «Поиска заявок», «В базу знаний» сразу говорит «сейчас пишет другая выгрузка…» и не ждёт.
  5. Настройки → «Какие» → «Все закрытые»: пояснение — два шага («Сначала один раз — полная выгрузка… «Сбросить»…»).
  Не проверено здесь: вид двух кнопок рядом в узкой панели (переносятся ли на вторую строку).

- [ ] **Не проверено на Windows** (v0.22.0), зеркало:
  1. Настройки → «Выгружать заявки в базу знаний», «Какие» → «Все закрытые — зеркало»; пояснение под выбором — «Раз в
     час все закрытые заявки…», с подсказкой, как выгрузить то, что раньше недели. Сохранить.
  2. Один раз — полная выгрузка из «Поиска заявок»: снять «Я» у исполнителя, статус «Закрытые», «Не больше, заявок» — 0
     (долго — можно на ночь). Итог — без ошибок.
  3. Через заход автообновления — подсказка трея «база знаний: ЧЧ:ММ, выгружено N за M с» (или «новых нет»); при
     «догоняю» — следующий заход через интервал автообновления. **Записать M и N** — это замер нагрузки на живом сервере.
  4. В базе — чужая закрытая заявка: файл есть, роли (`my_role`) нет, вложения — «не скачано»; у вашей — роль и
     скачанные вложения.
  5. Через час — снова заход (время в подсказке на час позже); `errors.log` без новых строк.
  6. «Все заявки, и открытые» — открытые заявки появляются в базе; комментарий в открытой — через час её файл
     обновлён. Если «не удалось» — прислать строку из `errors.log` (сервер не принял список без статусов?).
  7. Вернуть «Мои закрытые» — снова при каждом автообновлении, с того же места (не с недели назад).
  8. «Поиск заявок»: фамилия у наблюдателя при «Я» у исполнителя — над списком «только ваши заявки с этим наблюдателем».
  Не проверено здесь: нагрузка и длительность захода на живом сервере; список без `StatusIds` на живом сервере; объём
  базы со всеми заявками (git, Obsidian).

- [ ] **Не проверено на Windows** (v0.21.0), наблюдатель:
  1. «Поиск заявок»: «Наблюдатель: Я» (галочка «Я» у исполнителя снимется сама), статус «Закрытые» → «Найти»: в списке заявки, где вы
     наблюдатель. Если над списком предупреждение «Сервер вернул заявки без выбранного наблюдателя…» — сервер условие
     не понимает: прислать текст, выгрузка такие заявки всё равно пропустит.
  2. Полная выгрузка («все», «Не больше, заявок» 0) переписывает файлы (формат 8); у заявки, где вы только наблюдатель, в
     файле `my_role: "наблюдатель"`, и с «Вложения: моих заявок» её вложения скачаны.
  3. Автовыгрузка: закрыли заявку, где вы только наблюдатель, — через заход её файл в базе.
  Не проверено здесь: понимает ли живой сервер фильтр `ObserverIds` (по документации — да).

- [ ] **Не проверено на Windows** (v0.20.0), панель:
  1. Заявка со скриншотом и документом: открыть карточку — через полсекунды в панели «Вложения» с именами и размерами;
     «Сервис» (с типом), «Категории», «Оборудование»; под инициатором — должность и организация. На карточке доски —
     строка «сервис · организация» и скрепка с числом вложений.
  2. «Открыть» картинку — открылась; второй раз — сразу. В `%TEMP%\TicketBoard\files\…\<номер заявки>\` — файл
     «<номер файла> — <имя>»; в его свойствах — «Только чтение» и внизу «Этот файл получен с другого компьютера».
  3. «Открыть» документ Word или Excel — открылся в защищённом просмотре (жёлтая полоса); после «Разрешить
     редактирование» и правки Word на `Ctrl+S` предлагает «Сохранить как» (файл только для чтения).
  4. Вложение-программа или сценарий (`.exe`, `.bat`, `.js`) и ярлык (`.url`): не запускаются — Проводник с выделенным
     файлом, под вложением сказано почему; у ярлыка имя кончается на `_`, значок — обычный файл.
  5. «Сохранить» — окно «Сохранить как» с исходным именем; под вложением «сохранено: путь»; у сохранённого нет «Только
     чтение», есть пометка «получен с другого компьютера». Отмена окна — ничего.
  6. Крупный файл (десятки МБ) по VPN — «скачиваю N%» растёт; второй щелчок «Открыть» в это время ничего не делает.
  7. Бег стрелками по карточкам — панель не тормозит, лишних ошибок в `errors.log` нет.
  8. Заявитель добавил скриншот в открытую заявку — после захода автообновления он в панели без ⟳.
  9. Сохранить настройки (например, лимит) — размеры в панели остаются; сменить логин — карточка и размеры читаются заново.
  10. Вложение, удалённое на сервере, — «не скачалось: файл не найден (HTTP 404)».
  Не проверено здесь: понимает ли живой сервер `Range` (размер приходит и так, и так; без него сервер начинает слать
  файл — читается первый кусок и соединение закрывается), что `AssocIsDangerous` отвечает на рабочем ПК, пометка «из
  интернета» на диске `%TEMP%` (на NTFS — должна), вид раздела «Вложения», строки и скрепки на карточке.

- [ ] **Не проверено на Windows** (v0.19.0), вложения: в папке хранилища `git lfs version` отвечает и один раз выполнен
  `git lfs install`; Настройки → «Вложения в базу знаний» — «Моих заявок»; полная выгрузка из «Поиска заявок» (мои, «все»)
  переписывает файлы (формат 7), в итоге — «Вложения: скачано N (…)» и объём `files`/`files-lfs`; в
  `files\ГГГГ-ММ\<номер>\` — «<номер файла> — <имя>», открываются; в Obsidian у заявки со скриншотом — раздел «Вложения»,
  картинка видна в заметке, ссылка на документ открывает его; в `.gitattributes` корня — одна строка `files-lfs/** …`;
  Obsidian Git отправляет новые файлы (крупный, если найдётся, — на GitHub с пометкой «Stored with Git LFS»); вторая
  полная выгрузка сразу после — «без изменений» и ни одного скачивания. Не проверено здесь: живой `api/taskfile` на
  больших файлах (заголовки, скорость по VPN), **пускает ли он к файлам по логину и паролю API** (проверяли в браузере;
  не пускает — у каждого вложения будет «не скачалось: … переадресовал … страница входа» или 401 — прислать итог),
  имена нескольких вложений одной карточки (`FileNames` через `||` — по
  документации; живая карточка была с одним файлом: если файлы лягут под одними номерами, без имён, — прислать сырой
  ответ карточки), Obsidian и Obsidian Git с LFS.

- **0.18.0 confirmed by the user (2026-10-16):** the search box is fine; a full export took under a minute.
- **Live, 2026-10-16, resolved — not a bug:** the «table that didn't match and isn't recreated» was a stale
  `tickets/tickets.csv` (with `tickets/SCHEMA.md`, `_index.md`, `CLAUDE.md`) left from when the export folder was `tickets`
  itself; the live table is in the export root and is updated by every export. The user removed the leftovers. Checks for
  a deleted table being rebuilt stay in the `export` area.
- **0.18.1 on Windows (the user):** a full export («все» in the search window) rewrites every file (format 6); then for
  any ticket `created`/`changed` in the file and in `tickets.csv` are the same string; a second full export right after
  says «без изменений» for all (unchanged files are recognised to the second). Not verified here: a run on the live
  server (its microsecond dates are mirrored by the fake server).

- **The agreed plan is `docs/ROADMAP.md`** (updated 2026-10-10 with the user's answers; **work starts on his go-ahead**):
  0 — process (TDD made explicit, mutants into the repo, coverage, analyzers), 1 — the detail panel as its own component
  (0.14.0), R — raw responses (Monday; the URL list is in the plan), 2 — auto-export of closed tickets where I am
  executor, initiator or participant (0.15.0), 3 — the knowledge base made for the agent: `SCHEMA.md`, `tickets.csv`, a
  starter `CLAUDE.md`, a measured question set (0.16.0), 4 — «Спросить базу знаний» from the panel (0.16.x), 5 —
  attachments and the full card (0.17.0), 6 — enrichment by agents and local models, 7 — export of everything readable,
  8 — writes to Intraservice (1.0). The knowledge base is the user's private GitHub repo, worked on by agents (Claude Code
  in the cloud now; Claude Desktop and an RTX 3060 on his personal PC); ticket texts in the cloud are allowed.
- The user's answers (2026-10-10): Obsidian Git pushes the vault to GitHub every minute and the export folder is the
  repo root, so TicketBoard never runs git; attachments get no size cap (files from 50 MB go to Git LFS, stage 5);
  «participant» = any action of mine in the history. Monday: the raw responses (R) and tickets for the question set.
- Not covered by any check (from `coverage.py`, 2026-10-10): drag&drop of cards (`ColumnViewModel` as `IDropTarget`,
  half of the file) — the gong interfaces are stubbed, so a check can build an `IDropInfo` and drive `DragOver`/`Drop`;
  `AppSettings` load fallbacks and parts of the HTTP error paths. Candidates for checks when those areas are touched.
- 2026-10-10, the user: tray notifications of auto-sync do arrive; clicking them hasn't been tried yet (0.7.0 checklist).
- The board's logic in the items below (what a pass adds, notifies, moves or leaves; import; F5 and its question; quick
  capture, the panel's comments and people, filters and counters) is now checked by `BoardCheck` and `CardCheck` on every
  SelfCheck run. What stays for Windows is what only Windows shows: the 15 s / N-minute timers firing, tray notifications
  and whether their clicks arrive, rendering of the card badge and panel, focus and the input hooks that mark comments
  seen, the key mapping itself (`MainWindow.OnPreviewKeyDown`), drag&drop, the hotkey parser (on WPF types) and the
  password's DPAPI encryption in the settings window.
- [ ] **Не проверено на Windows** (v0.15.0), автовыгрузка закрытых: Настройки → галочка «Выгружать закрытые заявки в
  базу знаний» → «Сохранить»; под галочкой — путь к папке выгрузки; через ~15 с после сохранения (первый заход
  автообновления) в папке появились файлы закрытых за неделю, где вы исполнитель, инициатор или участник, а в подсказке
  значка в трее — «база знаний: ЧЧ:ММ, выгружено N»; закрыли заявку в Интрасервисе — файл через один заход; в корне
  хранилища с `.git` в `.gitignore` дописана строка `*.tmp` (одна; папка выгрузки — подпапка хранилища — строка в
  `.gitignore` самой папки); Obsidian Git отправляет новые файлы в GitHub; выключили галочку — строка из подсказки трея
  пропала, включили снова — первый заход снова берёт неделю (в errors.log ничего нового); автообновление 0 минут — строки
  в подсказке нет; сменили папку выгрузки в «Поиске заявок» — следующий заход кладёт неделю в новую папку; во время
  долгой выгрузки из «Поиска заявок» подсказка трея не меняется, пока та не кончится (автовыгрузка ждёт её), и окна с
  ошибкой не появляются. Если поймать заход автовыгрузки (секунды после закрытия своей заявки): выгрузка из «Поиска
  заявок» в другую папку пишет «Жду: сейчас пишет другая выгрузка…», потом «Начинаю…»; «Остановить», пока ждёт, —
  «Остановлено, пока ждали…», и папка выгрузки в настройках прежняя. В Obsidian: у заявки с «<b>» или «%%» в тексте
  (батник с `%%f`) — в режиме чтения видно «<b>» и «%%f», переписка ниже не пропала, ссылки `<https://…>` и
  `<почта@домен>` нажимаются; в свойствах файла и в коде такие знаки видны сущностями (`&lt;`) — так задумано.
- [x] **Сверено на живом сервере** (2026-10-12, сырые ответы пользователя; образцы — «Живые ответы» в
  `HttpIntraserviceClient.SelfCheck`): строки списка несут `CreatorId`, `ExecutorIds` («40620, 18621, 40536»), `Closed`,
  `ServiceId` (без названия), `Type`, даты без пояса с микросекундами — сдвига поясов нет; `EditorId` ваших записей
  истории = ваш номер (40800); `sort=Changed asc, Id asc` принят и соблюдён; `pagesize=500` отдаётся целиком; счёт
  упирается в 1000, `HasNextPage` при счёте — null; `ClosedMoreThan=гггг-мм-дд` работает; закрытые статусы — 28, 29, 30,
  55, 88 по признакам и 120 по названию; фильтры и статусы — голые массивы; `api/taskfile/<id>` отдаёт файл сразу;
  описания и комментарии — простой текст. **Непонятное значение фильтра сервер молча отбрасывает** (без ошибки — весь
  список). В карточке телефон подавшего может быть в `CreatorMobilePhone` (панель читает только `CreatorPhone`) — на потом.
- [x] **Сверено ещё** (2026-10-14, заявка 715007): `api/tasklifetime` с `lastcommentsontop=true&pagesize=50` отдаёт
  свежие сверху; комментарий со сменой статуса — в `Comments` той же записи, с её `StatusId`.
- [x] **Сверено ещё** (2026-10-12): `ChangedMoreThan` понимает минуты и секунды (`09:00:30` отсёк запись 09:00:18);
  `ExecutorIds=40800`, одна страница в 500 — `Count` 262 = `CountOnPage` 262: сервер не считает лишнего, «260 из 261»
  выгрузки с пределом — заявка, проскочившая на стыке страниц (или повтор в списке); 0.15.1 находит её вторым проходом
  либо называет повтор номером. Проверить на 0.15.1: выгрузка «моих» с теми же условиями — итог без «повторите позже».
- [ ] **Замер «как есть»** (пользователь, **до установки 0.17.0**, этап 3 в `docs/ROADMAP.md`): 10–20 закрытых заявок, для
  которых вы знаете похожие и решение, — в `evals/` репозитория базы (номер, какие похожие, как решали); для каждой —
  «Спросить базу знаний» → вставить в сессию агента на базе → записать, нашёл ли он похожие (сколько из ваших в его 3–5)
  и верно ли решение. После 0.17.0 — тот же прогон: таблица и `CLAUDE.md` должны дать не хуже.
- [ ] **Не проверено на Windows** (v0.17.1): открыть заявку в панели, в браузере написать в ней комментарий — через
  заход автообновления (минуты) он в панели без бейджа; то же сразу — F5 или ⟳ карточки.
- [ ] **Не проверено на Windows** (v0.17.0), таблица базы: после выгрузки в корне папки — `tickets.csv`, `SCHEMA.md`,
  `CLAUDE.md`; `tickets.csv` двойным щелчком открывается в Excel по колонкам, русский текст без «кракозябр», даты
  распознаны датами; название, начинающееся с «=» или «-», видно как текст с `'` впереди; открыть таблицу в Excel и
  выгрузить ещё — в итоге «Таблица tickets.csv не записана: …», закрыть Excel и выгрузить снова — таблица догнала;
  свой `CLAUDE.md` не перезаписан; Obsidian Git не отправляет `SCHEMA.md` при каждой выгрузке.
- [ ] **Не проверено на Windows** (v0.16.0), «Спросить базу знаний»: под статусом в панели кнопка; нажать — под ней
  «запрос агенту в буфере (N знаков)…»; вставить в Блокнот: «Заявка #… — …», ссылка, «В базе знаний: tickets/…» (или «её
  ещё нет»), задача, текст заявки между `<ticket>` и `</ticket>` с перепиской, без телефона и почты; вставить в сессию агента на базе — находит ли
  похожие (без `CLAUDE.md` базы, этап 3, — по подсказке в самом запросе). Карточка без номера — «у заявки нет номера».
  (0.16.1) Нажать на заявке с длинной перепиской и сразу скопировать что-то своё — буфер не затёрт, «нажмите ещё раз».
- [ ] **Сверить** (пользователь, с работы, при случае): принимает ли живой сервер `sort=Changed desc, Id desc` —
  `…/api/task?ExecutorIds=40800&sort=Changed%20desc,%20Id%20desc&pagesize=5&fields=Id,Changed` (по убыванию `Changed`,
  а не 400 и не весь список как попало). Тогда первый проход выгрузки с пределом читал бы список в постоянном порядке
  и при равных датах (пятое ревью 0.15.1).
- [ ] **Не проверено на Windows** (v0.14.0), панель деталей — теперь отдельный компонент, должна быть точно как раньше:
  открывается выбором карточки, `Enter` открывает и закрывает, `Esc` и крестик закрывают; выезд справа за 0,2 с —
  содержимое стоит на месте и открывается справа налево, как было (не «едет»); уже 1100 px — поверх доски с тенью и
  затемнением, щелчок по затемнению закрывает; название, ссылка и описание правятся; статус (список) и приоритет (кнопки) меняются; люди и
  контакты выделяются и копируются; заметка — `Enter`, крестик удаления при наведении; переписка — глаз и ⟳, чипы
  «внутр.» и статуса; обе темы.
- [ ] **Не проверено на Windows** (v0.13.3): первое открытие быстрого добавления после запуска (буфер без ссылки) — под
  полем подсказка «Ссылка вида …/Task/View/702180 или просто номер заявки» (до 0.13.3 там было пусто до первого ввода).
- [ ] **Не проверено на Windows** (v0.4.1):
  - поиск на сервере: `/` → слово → `Enter` открывает окно; слово, которое есть только в комментарии, находится;
  - ошибки API с настоящим ответом сервера — как выглядят, копируются ли;
  - переписка с акцентным рельсом — в обеих темах.
- [ ] **Не проверено на Windows** (v0.5.0):
  - `AskWindow`: удаление (`Ctrl+Del`, меню карточки) — окно по центру доски, красная «Удалить», `Enter`/`Esc`; из трея
    (доска скрыта) F5 и импорт — окно по центру экрана и не прячется за другими; длинный текст прокручивается и копируется.
- [ ] **Не проверено на Windows** (v0.6.0), Claude через буфер: галочка → «Сохранить»; инструкция копируется и
  вставляется в проект claude.ai; Claude пишет блок `TB …` → «Copy» → уведомление «Ответ для Claude — в буфере» →
  `Ctrl+V` вставляет ответ; обычное копирование (текст, файлы, картинки) ничего не вызывает; галочка снята — буфер
  не слушается. Дальше — как Claude справляется с протоколом на живых вопросах (правится `ClaudeRelay.Instructions`).
- [ ] **Не проверено на Windows** (v0.7.0), автообновление: через ~15 с после запуска в заголовке «обновлено ЧЧ:ММ»;
  первый запуск ничего не добавляет; новая заявка на вас → во «Входящих» + уведомление, щелчок открывает доску;
  закрыли заявку в Интрасервисе → уведомление, щелчок → вопрос «Перенести закрытые…»; удалённая карточка не
  возвращается; 0 в настройках — заголовок без «обновлено»; щелчок по уведомлению вообще доходит (Windows 10/11);
  закрытая, но не перенесённая карточка — «закрыты в Интрасервисе: 1 — F5» в заголовке, пропадает после переноса
  и после «Оставить» (и не возвращается после перезапуска);
  опечатка в settings.json → уведомление «Настройки не прочитаны» и файл `settings.json.corrupt-…`.
- [ ] **Не проверено на Windows** (v0.8.0): в панели «Инициатор» и «Исполнители» (+ «группа: …»), у старой карточки —
  после первого открытия; имена выделяются и копируются. Новые комментарии: кто-то пишет в заявку с доски → через ≤ 5 мин
  синий значок с числом на карточке + уведомление «Новый комментарий в #N» с началом текста; щелчок открывает заявку,
  значок гаснет; свой ответ в веб-интерфейсе значок гасит; доска в трее или за браузером — значок остаётся до открытия;
  карточка уже открыта в панели — новый комментарий появляется в переписке, значок гаснет от щелчка по доске;
  бейдж узкий, не на всю строку; `TB ticket` показывает инициатора и исполнителей.
- [ ] **Не проверено на Windows** (v0.9.0): заявку из «Готово» переоткрыли в Интрасервисе → через ≤ 5 мин карточка во
  «Входящих» сверху + уведомление «Заявку открыли снова»; вернул её в «Готово» руками — там и остаётся; сняли вас с
  заявки (открытой) → уведомление «Заявка больше не на вас» с новым исполнителем, карточка на месте; первый запуск
  0.9.0 таких уведомлений не шлёт; под «Инициатором» — телефон · почта (если заполнены), выделяются.
- [ ] **Не проверено на Windows** (v0.11.0): первая выгрузка после обновления переписывает все файлы, в них `service:` и
  `type:` (у #692784 — «Приложение Mobile Mark», «Запрос на обслуживание»), в шапке «Сервис: … · тип: …»; повторная —
  снова «без изменений». Карточка в «Ждёт ответа», инициатор ответил → через ≤ 5 мин она «В работе» сверху,
  уведомление «Ответ инициатора в #N» с его словами, щелчок открывает заявку; комментарий коллеги — только значок;
  «спасибо, можно закрывать» и заявку закрыли — карточка не переезжает «В работу».
- [ ] **Не проверено на Windows и на живом сервере** (v0.13.2): выгрузка «моих» ещё раз в пустую папку — что в итоге:
  «Записано, но уже нет на диске: N (#…)» (тогда в журнале антивируса — эти файлы; добавить папку в исключения) или нет;
  «Второй проход по списку нашёл заявок, которых не было в первом: 1…» или «Сервер насчитал 260, а разных заявок в списке
  259…» — прислать итог целиком. Сколько файлов на самом деле: «Проводник» → папка `tickets` → «Свойства» (минус по
  одному `_index.md` на месяц) или корневой `_index.md` («заявок: N»).
- [ ] **Не проверено на Windows и на живом сервере** (v0.13.1, после отказа сервера на `count=all`): «Найти» без ошибки;
  «Найдено» — точное число или «1 000+» (сказать, какое: так видно, считает ли сервер по умолчанию только до тысячи);
  под «Сервис» — подпись: нет её — пришёл весь справочник; «…здесь те, на которые вы назначены» / «…здесь сервисы последних
  N заявок» / «Список сервисов не загрузился: …» — прислать текст (и `errors.log`); выгрузка всех идёт дальше второй
  страницы (`count=false`; если в итоге «Сервер не принял список без счёта» — тоже прислать), ход «Выгружено X из N ·
  осталось ~…» или «Выгружено X · ~N в минуту»; вопрос перед выгрузкой «1 000+» — «Выгрузить все найденные заявки?».
- [ ] **Не проверено на Windows и на живом сервере** (v0.13.0), выгрузка всех: «Сбросить» → «Найти» — над списком «Условий
  нет: ищу среди всех заявок…», «Найдено» — ожидаемое число или «1 000+» (первая страница списка — 60 с на ответ); «Не больше, заявок» `0` → на кнопке «Выгрузить найденные (N)» → вопрос (от 2000) с
  числами; идёт: «Выгружено X из N · осталось ~…» (оценка по последним полуминутам — после запуска появляется не сразу),
  файлы в `tickets\ГГГГ-ММ\`, оглавления месяцев и общее; «Остановить» → повторная выгрузка с теми же условиями идёт
  быстро по готовому (только страницы списка) и продолжает; старая плоская `tickets\` переезжает по месяцам
  (в итоге «Файлы прежней раскладки переложены…»); **сервер принял сортировку `Created asc, Id asc`** (иначе в итоге
  «Сервер не принял сортировку…» — прислать, что окно пишет, и ответ сервера из `errors.log`) и действительно отдаёт по
  возрастанию создания (иначе «отдал список не по дате создания»); сколько заявок в секунду на живом сервере (от этого
  зависит «часы»); как ведут себя Проводник и Obsidian на сотнях тысяч файлов; память приложения на очень большой папке
  (имена всех файлов держатся в словаре). Ушло ли что-то в `errors.log`.
- [ ] Выгрузка всех — `tickets.csv`: этап 3 в `docs/ROADMAP.md`. Пропуск запроса карточки, если когда-нибудь строки
  списка начнут нести сервис, тип, категории и дату решения (сейчас по ним не отличить «нет» от «не прислали»).
- [x] **Сырые ответы получены** (2026-10-12): список, фильтры, карточка с вложениями, `ClosedMoreThan`, текущий
  пользователь и история, файл, статусы — см. «Сверено на живом сервере» выше; этап R в `docs/ROADMAP.md`.
- [ ] **Не проверено на Windows** (v0.12.0), окно «Поиск заявок» (кнопка «документ с лупой» на доске, трей, `Enter` в поле
  поиска на доске): открывается без ошибки (иначе — ключ ресурса, см. `xamlcheck.py`); списки сервисов, типов, сохранённых
  фильтров и статусов заполняются, запомненные условия на месте после перезапуска; поиск «Я + Закрытые» даёт то же, что
  выгрузка 0.11.0; слова, фамилия исполнителя и заявителя (несколько Ивановых — над списком написано, кого нашли),
  сервис с вложенными, тип, периоды дат (граница «по» включает последний день), сохранённый фильтр; найдено N (или
  «1 000+») — и N верное; «Показать ещё»; у строк сервис · тип; множественный выбор `Ctrl`/`Shift`; просмотр под списком —
  текст как в файле; «Копировать» → вставить в чат Claude (выбрано 1–30); «Выгрузить выбранные» и «найденные» в папку
  Obsidian, повторная — «без изменений»; поменял условие после поиска — «найденные» выключено до нового «Найти»; «Остановить»;
  Esc прячет окно, выгрузка идёт дальше (а при открытом выпадающем списке — закрывает список, не окно); двойной клик по
  строке — браузер, «+ На доску» (карточка с названием сразу); поиск с доски не меняет «привычные» условия; на кнопке
  «Выгрузить найденные» видно «500 из 1200», когда найдено больше потолка; Enter в тексте о не загрузившихся справочниках
  не запускает поиск. Если после ввода дат висит
  жёлтое «сервер не применил условие по дате» — формат даты в запросе не тот: прислать, что окно пишет, и ответ сервера
  из `errors.log`.
- [ ] База знаний (план пользователя — модель с базой знаний разбирает новые заявки), автовыгрузка закрытых, пункты
  `API-IDEAS.md` (2.1 сроки и 2.2 приоритеты сняты — в компании не заполняются), панель деталей отдельным компонентом —
  этапы 1–6 в `docs/ROADMAP.md`; там же «потом / на решение пользователя» (запись в Интрасервис, Claude Desktop + MCP,
  база целиком в проекте claude.ai). Если копировать-вставлять станет утомительно — расширение браузера, которое по
  кнопке вставляет ответ TicketBoard в поле чата (тот же протокол `TB`, без автоотправки).

Known limitations (deliberate, revisit only if they cause problems):
- `errors.log` is never rotated (one sample per failing method per run keeps it small).
- A corrupt `settings.json` is moved aside to `settings.json.corrupt-<ts>` (0.7.0; it used to be overwritten with
  defaults at once, URL and password included); the app starts with defaults and says so in a tray warning + errors.log.
- Lifetime records are de-duplicated by (date, author, status, comment) in the export (a safeguard against a server that
  ignores `page`): two identical posts by one author within a second become one in the file.
- The exe is unsigned, so SmartScreen and AppLocker can block it (documented in the README).
- The password is DPAPI-bound to the Windows user and machine; after moving to another PC it has to be re-entered.
- Claude relay: no persistent data, but anything Claude asks for is pasted into claude.ai by the user — same exposure as
  pasting tickets by hand (README says so).
- Agents can't delete remote branches here (the permission is refused), so merged `claude/*` branches stay until the
  user deletes them on GitHub.
