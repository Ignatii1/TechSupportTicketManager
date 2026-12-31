# The Rust app: the board, whose turn, auto-sync, the personal mode

The rules word for word as the rounds left them; where the code is now — `docs/map/rust.md` (since 1.20.0 the window's code is split finer than the sections say).

## 1.3.0: the board as in C# (`ui/board.slint`, `ui/common.slint`, `Board::place`, `board::neighbour_in`)

The oracle is the XAML (`MainWindow.xaml`, `TicketPanel.xaml`, `Themes/Styles.xaml`: sizes, gaps, colours); what departs from it on
purpose is listed in `docs/HISTORY.md` 2026-12-22 1.3.0.
- **Columns are placed by arithmetic, not by a layout** (`board.column-width`): a column's header depends on its width («тесно» — the
  overload as an icon, the hint as an eye), and inside a layout that is a binding loop. Widths and x are rounded to whole screen pixels.
- The scroll bar lives in the 12 px gap between columns (`Column.gap`), so the cards stay as wide as the header. ScrollView needs
  `x: 0px` there — without it Slint centres the wider child.
- **One `Panel` for both modes**: always at the right edge; from 1100 px the board gives way to it, below it lies over a scrim.
  Width 30 % of the window, 380–560 px. Its title stays put, the rest scrolls; empty fields have no row.
- `Card`: the title's height is capped by two measured lines (`two-lines`, a hidden Text in the column) — `max-height` alone doesn't
  cap a wrapped Text in a layout. Unread comments come first in the bottom row: a narrow card clips what stands after them.
- **Drop**: every card is a `DropArea` 4 px taller than itself on both sides (so the gaps belong to cards) and says «before» or
  «after» itself; the column takes the rest (header → first, below → last). `drop-card(data, column, place)`: the place among the
  visible cards, the carried one included → `Board::place`; its own place changes nothing and saves nothing.
- **Arrows** (`walk`): only while the board itself has the focus; the pick goes through `invoke_select`, as a click. `reveal` asks the
  column to scroll to the picked card; a timer does it — after a move the card is a new element without a place yet.
  A card held near the edge of a long column scrolls it (a timer in `Column`).
- **The board must always have the focus somewhere**: with no focused element Slint gives the window no keys at all, Esc included. So
  `forward-focus: keys` (keys from the very start), and the focus returns to `keys` when the panel or the question goes, when a note is
  deleted (`leave-field`) and on a click on the panel's empty place. For the same reason — and for the selected text — models are updated
  in place (`put` in `src/app.rs`), never by `set_vec`: that recreates every row on every auto-sync. `put` inserts and removes rows where
  they appeared and went, so a selection stays on its own comment when a newer one arrives above it; when another card is shown
  (`State::panel_of`) the notes and comments start empty — no selection inherited (`tests/panel_conversation.rs`, `board_panel.rs`).
- Under a question Enter is its main button, Esc — «Отмена»; opening it takes the focus from a field.
- Icon buttons, `SmallButton`, `PrimaryButton`, `Segment` are our own: a name for the screen reader (= the tooltip), Tab, Space, Enter.
  The card's ↗ is not a tab stop: Tab would walk through every card.
- **Finding things in window checks**: `tests/common/look.rs` over `i-slint-backend-testing` (`ElementHandle` by accessible name and
  role → place and size). It needs the names Slint drops by default: `build.rs` keeps them in debug builds only. An element scrolled
  out of view is not found.
- The line at the bottom shows only when there is something to say (`notice-shown`); version and numbers — `SettingsWindow.about`.
- Checks: `tests/board_look.rs` (places and sizes), `tests/board_panel.rs` (what fields, lists, colours and drops do), `tests/board.rs`
  (last four), `tests/repaint.rs` (the board at 110–175 %). **`tools/mutants.py` plants mistakes in Rust only**: for markup plant them by
  hand and look at these two. Hover and tooltips: by eye — `examples/shot.rs` (`board-*.png`, `drag.png`). No animations and no shadows: the software renderer draws
  no shadows, and an animated panel would redraw the whole window every step.

## 1.7.0: a personal tracker — the board without Intraservice, own names of the columns

- **The switch** `UseIntraservice` (`Settings::use_intraservice`, absent = on). Off means *no client*: `client_for` answers `OFF` before anything else, so
  auto-sync, import, F5, the export pass, quiet readings, sizes of attachments and Ctrl+K's server half stop where they already stop without a client. A new
  request needs nothing more than taking its client from `st.client`. `State::alone()` is the same switch for words and rules.
- **Work on its way** when it is turned off: the old client is closed (`Client::close`, last — after the exports got their stop flags) — F5 in the middle of the
  board, a pass, a file ask nothing more and end at once. Every answer carries the client that asked, and an answer of a closed one is never shown, even if
  Intraservice is on again by then: `receive` only takes «busy» off (`Imported`, `Refreshed`, `Synced`, `Base`; Ctrl+K's `Answer::Base`; `Failure::Cut` of a
  download), a quiet reading gives its freshness back, auto-sync gives its memory back. For the export engine a closed client is a stop (`Job::cancelled`), not a
  failure: nothing half-read is written into the base. A new kind of request with an answer needs the same line. The switch also forgets the shown
  conversation (else a key on the board marks unseen comments read), restarts the sizes of attachments, `Capture::set_alone` drops the title being asked, and the
  board gets its focus back.
- **What a window shows** — the global `Mode` (`ui/common.slint`): `alone`, `titles` (what the columns are called), `own` (the own name or empty). A Slint global
  is one per window, so `App::show_mode_of` tells each of them; it runs before the board and the panel are drawn. New markup that needs the server goes under
  `!Mode.alone`; a sentence with a column's usual name bends it («во «Входящие»»), an own name doesn't bend: `Mode.own[0] != "" ? … : …`, in Rust
  `Columns::within(status, usual)`.
- **Own names** (`ColumnTitles`, `board::Columns`): empty = the usual one. The number of columns and what they mean don't change: `tickets.json` knows them by
  `Status`. `Status::title()` is only for `Columns` — anything that shows a name takes it from `settings.columns()`.
- **A number without the server**: quick capture reads one only from a link to a ticket (`LinkParser::parse_link`: the pattern over the link itself); a number in words or
  in another link is text, and a bare link is its own title. «без номера» isn't written, so the board's search doesn't find it either (`Filter::alone`); Ctrl+K doesn't in
  both modes: its rows never show the caption (`Ticket::mentions`). The badge of new comments isn't shown: there is nowhere to read them.
- Checks: `tests/settings_own.rs`, `own_board.rs` (the mode: requests, what is left, words, back on), `own_switch.rs` (turned off in the middle of an export, a request to
  the agent, a download), `own_columns.rs` (names everywhere), `own_layout.rs`,
  `repaint_own.rs`; `tests/common/own_kit.rs` — `own` starts in the mode, `turn` switches it, `asks_nothing` counts requests.

## 1.11.0: silent tickets on the board, a notice about a new version (`src/app/silence.rs`, `src/update.rs`, `src/app/update.rs`)

- **Silent** (`InBase::silent_days`): a live, not outdated ticket whose last public word is `Me` or `Executor`; calendar days since it; `Settings.silent_days` (`SilentDays`,
  5) is the threshold. `OPEN.md` names them without day counts, so its text changes only when a ticket crosses the threshold.
- **From the pass to the board.** `open_part` reads each file once into a map — for `OPEN.md` and for `Report.known`. The window keeps it in `Silence { known, heard,
  generation }`; `CardData.silent` is computed when a card is drawn, so midnight and the threshold need no pass. A ticket the pass did not read keeps what was known;
  another folder, account, the personal mode or a pass that can't run any more (`open_can_run`) → `forget`, and the generation keeps out the answer of a pass begun before.
- **`heard`**: the newest public word of a person in any conversation the window took (`App::hear` stands next to every `conversations.take`). Newer than the file's last word by
  a minute or more → no mark until a pass reads a newer file. Compared by the record's own clock: the file keeps minutes and no zone. Its maximum, never less: an older
  page may answer later. ⟳ and F5 carry the account they asked under.
- **Redrawing**: `App::change_silence` redraws only the cards whose words changed (a card may be under the cursor); the columns are rebuilt only when the pressed toggle's set
  changed (`sync_silent`: the count, `Filter.silent`, self-release).
- **Room on a card**: `tight` → «12 д», `brief` next to an unread bubble → the same, `cramped` with a bubble → no mark: a clipped «1» of «12» would lie. The hints come from the
  column: a text that depends on the card's own width is a layout loop. The toolbar under 1120 px: the toggle is a clock and a number, «Найти везде» without words (`squeeze`).
- **The notice.** `update::check` — one `GET` to `api.github.com`, our two headers, 10 s, 256 KB, no redirect, no proxy; the page is accepted only if equal to the address composed from
  the tag. `app/update.rs`: once a day from the minute timer of `main.rs`, in a thread; `updates_applied` (from `apply_settings`) drops the strip and the answer on its way. The
  strip is at the bottom, so cards under the cursor don't move; `update-focused` gives the keyboard back to the board when it goes.
- **«Обновить»** (1.22.0, `src/update/install.rs`, `src/update/sha256.rs`). `Release.exe` — the asset `TicketBoard.exe` with its size and `digest`; described in any other way → None, and only the page is offered. `install`: download beside the running exe (`.new`), redirects only to
  `*.githubusercontent.com` over https (`trusted`), size and SHA-256 must match, then `swap`: running → `.old`, new → its place; the second rename failed → the first is taken back. A failure or a stop leaves the running exe where it was and no `.new`. The sum comes from the same account as the
  file: it proves the file is whole and the one published, not who published it.
  `app/update.rs`: `Stage` (offered, loading, ready, failed), a press for each step; ×, «Пропустить» and switching off stop the download (`Updates::leave`); a version in place stays `Ready` till the restart whatever happens to the strip: `.old` is the running image, Windows won't replace it, so the next version isn't offered. An unsent answer is named before the restart (`Replies::unsent`). «Перезапустить» quits as the tray does, and `main` starts the exe after the board is saved and the mutex is free. The path of the exe is
  taken at the start. Checks: `tests/update_install.rs` (also a really running exe — that one matters on Windows, CI), `tests/update_window.rs`, `work_board`.
- Tests that open a card: a reading pause of zero makes the panel read twice (the choice and the panel's opening) — use `READING` as `silent_board.rs` does.

## 1.13.0: whose turn it is on the board, notes in the ticket's file (`src/pages.rs`, `src/knowledge.rs`, `src/export/notes.rs`, `src/app/silence.rs`)

- **The named turn** (`pages::turn`): the last `**Ход:** …` of `answers/<n>.md` — not in a ``` fence, not in the properties, not between «`»; empty or «никто»/«нет» → cleared. `who` is for the card,
  `words` (one line, no markup) for the panel and `OPEN.md`, `ours` — «мы», «я», «владелец» or the user's surname. The agent invented the line; `SCHEMA.md` now asks for it.
- **How long it holds** (`Named::of`, `InBase::with_named`): from the answer file's time, but not after the end of the day named in the line. Any newer public word of **somebody else** cancels it —
  `InBase::others`, also when the user has already replied to it («thanks» after the answer: nobody is awaited); the user's own word moves the days, or ends the turn that was his.
  It counts for a ticket the user does not execute; never for a closed or an outdated one (`turned()` is the one place that decides).
- **One mark, three kinds** (`InBase::mark`): `Ours`, `Waits { who, days }`, `Silent { days }`; `marked_since` is what a word heard by the window is compared with. `Mark::silent()` — what «Молчат · N» counts.
- **Notes** (`export/notes.rs`): the section «Мои заметки» right before «## Переписка», only when there is a note. `put`/`read` work on the text as it lies in the file (`md` is already escaped and masked), so
  `put(put(x)) == put(x)` and a file without notes is byte for byte what it was; CRLF files get a CRLF section. `FORMAT_VERSION` is untouched: 3 500 files are not rewritten.
- **No export loses them**: `Job::former_notes` reads every former file of the ticket and `export_core` puts the notes into the new text; a former file that can't be read → `write_failed`, nothing is written over it.
  A new writer of ticket files must do the same.
- **`notes::sync`** (called by `open_part` after the export, before `OPEN.md`): all cards with a number, «Готово» too; `AutoExport::noted` remembers what this run has checked, and forgets a ticket whose
  file was written. `merged`: notes in the file older than the card belong to a former card and stay; everything else comes from the card — text typed into the section in Obsidian does not (the section says so).
- **A note starts a pass** 5 s after the last edit (`pass_after_notes`), again every 5 s while another pass or auto-sync runs. Tests that count requests and add notes need `KnowledgeOpenTickets: false`.
- **A worktree needs its own target folder**: two copies sharing one `CARGO_TARGET_DIR` can get the same crate hash, and one silently runs the other's library.

## 1.17.0: the board by whose turn it is, a day to come back (`src/turns.rs`, `src/app/turns.rs`, `src/knowledge.rs`, `src/app/silence.rs`)

- **One judge**: `turns::place(ticket, base, closed, today, threshold)` → the side (`Mine`, `Waiting`, `Silent`, `Done`), the mark and the order. The card, the column, the counters, the panel's line and `OPEN.md` all read the same `InBase`; nobody decides it a second time.
- **Four sources**, in `InBase`: the last word of the ticket's file; the answer's `**Ход:**` (`Named`); the turn named by hand (`Ticket::hand_turn` — `HandTurn` in `tickets.json`, ours, garbage in it → none; `with_hand`); the words the window has heard
  since (`with_heard`, per author the newest). Of the hand and the answer the later `Named::said` wins (never moved), then the word is judged: a newer one of somebody else cancels, the user's own moves `since` or ends «мой ход» (`InBase::ended` keeps an
  older hand turn from coming back).
- **A day** (`until`): before it — «Ждём», never silent; on it — `Due`, first in «Мой ход», until the user writes or somebody else does. A word before the day cancels it.
- **Nothing known** (no file, no number, outdated, another executor's) → the ticket's own status and column (`reply::column_after`); no mark.
- **The window doesn't know the view**: `State::shown` says who stands where, for drawing, arrows and redraw; `State::by_turn` is asked only in `src/app/turns.rs` and `card_data`. Every naming goes through `App::move_by_hand(Hand { … })`: saving, redraw, the pass (as after a note) and the offer
  of a status live there once.
- **A heard word** changes the mark at once when the user's name is known (`Report::me` of the last pass); before the first pass it only takes the mark away, as in 1.11.0.
- **The days in the card's corner** (`Place::age`) are of the turn in this view, and only «Мой ход» turns red. `Filter::{silent, mine}` hold card ids, not ticket numbers.
- **The row «Ход»** (`TurnRow`, the global `CardTurn` — the panel and the card's menu show and name the same): `turns::said` starts from the mark that `place` returned, so the line and the mark can't disagree. Days are offered from today when they are opened (`offer-days`), typed ones go
  through `turns::typed_day`.
- **The day has come**: `App::remind` in the minute tick, by the notification auto-sync uses, once per card and day in a run; a day cancelled by a word is not announced.
- **«Напомнить»** (`reply::{whom, first_name, reminder}`, `reminder_for`): the form of «Ответить…» with a phrase in it; the one send path is untouched (`tests/write.rs`). Whom: the one the named turn waits for, among the requester, the executors and the authors read, else the
  requester; two of the same surname, the user himself or not «Фамилия Имя Отчество» → no name. An untouched phrase (`Open::phrase`) is never a draft. The button follows the mark (`show_reply_button`, also from `change_silence`).
- **From one silent ticket to the next** (1.22.0; `turns::{Walk, Next}`, `Silence.walk`, `next_silent`, `show_next_silent`, `pass_silent`): the button «Следующая · N» stands beside «Напомнить» on a silent card and on one passed today; the longest silence first, each card once a day, only cards the
  filter shows. An answer sent into a silent card, or its turn named by hand, passes it (`pass_silent`, before the change), so the walk goes on from it when it is silent no more — also from «Готово», where there is no row «Ход». It only selects (`App::reveal`); nothing is sent.
- **Slint traps**: a `DropArea` whose `can-drop` refuses still gets the drop — disable it; a text that depends on the window's width is a binding loop — count it in `fit()`; `Segment`/`SmallButton` widths are rounded to device pixels, or a partial repaint loses a border at 125 %.

## Layer 5: the board's auto-sync (`src/autosync.rs`, `src/autosync/*.rs`, `src/app/autosync.rs`, `src/notify.rs`)

- A pass in three parts (`MainViewModel.AutoSync.cs`): `Snapshot::of(board, selected)` on the window thread →
  `read::fetch` on a worker thread (never touches the board) → `apply::apply` once on the window thread. The pass's
  `Memory` (who am I, the attempt queues, the failures already logged, «обновлено», the closed names) travels with the
  worker: `State.sync.memory` is `None` while a pass runs, so a second one doesn't start. Settings are read once at start:
  C#'s `StillCurrent`/`Dropped` doesn't exist here.
- `read.rs` (checks `tests/autosync_read.rs`, `LimitsAsync` ported): `recheck_queue` (not «Готово», not listed; by
  attempt, then «just dropped out of mine» on a complete list, then `last_sync_at`; ≤ 20), `comments_due` (the Changed is
  the list row's, else the re-read task's, else `Ticket.server_changed` — in memory, `#[serde(skip)]`, set by
  `sync::apply` and `new_card`; first sight is not due; the selected card first, then by attempt; ≤ 10), `fetch`
  (`Client::my_open_as` with the remembered user — «who am I» once per run; 4 requests at a time; a failed list stops).
- `apply.rs` (checks `tests/autosync_apply.rs`, `BoardCheck` 3–12б): the C# steps in order — listed cards `sync::apply` +
  `rules::track`; the «no Changed» log once per run (also on a cut list, as C#); skip and new cards on top of «Входящие»;
  re-reads, their failures logged once per ticket; closed news only when the status became closed and not during F5;
  lifecycle of the unlisted (a stub status decides nothing); comments (baselines, `rules::unread`, history failures
  logged once); reopened back to «Входящие», reassigned news; the requester's reply moves «Ждёт ответа» to «В работе»;
  outcome and memory. The board is the one at the end of the pass: a card deleted meanwhile isn't found, one moved by
  hand is judged by its column then. `newest_comment` + `mark_seen` = `MarkCommentsSeen`.
- `news.rs` (checks `tests/autosync_news.rs`, parity tables `autosync-one-line`, `autosync-who-now`): one notification per
  pass, sections and texts as `NotifyChanges`; `state_line` = `ShowAutoSyncState`. Deliberate difference: `one_line`
  drops a character that doesn't fit whole (C# cuts a surrogate pair in half).
- `skip.rs` (checks `tests/autosync_skip.rs`, `tests/autosync_app.rs` — the 18-row table of the old start's decisions,
  `tests/settings.rs` + table `settings-autosync`): the «don't bring back» list is settings.json's `AutoSyncSkipIds`
  (sorted; null = auto-sync never ran for this account) since rust-0.15.0. At start (`app/autosync.rs` `start_state`),
  in this order: a mark in settings.json under another account's stamp is forgotten first (it is that account's in any
  history of runs); `move_over` — the old own `autosync-rs.json` of this account is united with settings.json's list
  (stamp null or this account) and the stamp set; `apply_account` = C#'s `ApplySettings` rule (another stamp → skip
  null, mark forgotten, «была моей» cleared, stamp = this account); then `move_mark` (the old own mark is this account's
  — moved after the rule); export off → mark forgotten; one save if anything changed; the
  own files are deleted only with a URL and a save that worked or wasn't needed (else they stay: the next start
  retries). Nothing is moved or forgotten with no URL, an unread settings.json or a read-only board.
- The window (`src/app/autosync.rs`, checks `tests/autosync_app.rs` — one window test, 57 sections under `catch_unwind`;
  its fake server answers in parallel, `common::route_parallel`, so a held history reply doesn't stop the pass):
  `auto_every` (the timer exists when sync or export can run), `auto_tick` (sync, then — after its apply — the export;
  sync can't run or is busy → the export at once), `auto_sync_now`; the apply writes errors.log and settings.json (`save_skip`),
  redraws only the changed cards unless something moved, sets the title's `sync-state`; `changed()` recomputes the state
  line after every edit (moves, «Оставить», F5). The notification goes through `State.sync.notify` (main.rs:
  `notify::show`; checks: `use_notify`); its click = the last one's (`Click::MoveClosed` → the F5 question for those still
  to move, nothing during F5; `Click::Reveal` → select, panel, the cached conversation, «прочитано»). Panel
  conversation: the quiet read (400 ms) also reads the first lifetime page unless `State.lifetimes` has it < 2 min old
  (`COMMENT_CACHE`; ⟳, F5, quiet reads and passes fill it, F5 clears it); a quiet read whose history comes back after a
  newer one reached the cache (`QuietRead.asked`) drops it and marks nothing. «Прочитано» (`mark_seen`): the selected card's
  conversation is shown (`State.shown`, only after a successful read) in the open panel and a person acts — select, ⟳
  answered, the selection's quiet read arriving, any key in the board window (`acted`, from the root FocusScope's
  `capture-key-pressed`), the reveal click; a pass showing new comments never marks them. Skip hooks: delete →
  `skip::forget`; import, quick capture, «+ На доску» → `skip::allow`. Double click on a card → `open-card` →
  `State.opener` (http(s) only; checks: `use_opener`).
- `notify.rs` (checks `tests/notify.rs`; the Windows part by clippy for the Windows target and one `#[cfg(windows)]` check
  on CI): **ponytail** — Slint's `SystemTrayIcon` has no notifications, so the balloon goes on its own icon
  (`NIM_MODIFY` + `NIF_INFO` on the message-only window of class `SlintSystemTrayWindow` in this process, uID 1) and the
  click (`NIN_BALLOONUSERCLICK` in `WM_APP + 1`) is caught by a subclass of that window. Upgrading Slint → re-check those
  three constants (`i-slint-core/items/system_tray/windows.rs`); the CI check finds the window. Not found → no
  notification, one log line, the title still shows the state.
- Not verified headless: the timer itself, the real balloon and its click, focus. `tools/mutants.py` maps the new files
  to their checks (`CHECKS`).
